/**
 * What `HostApp` has under way in a conversation: sends the host has not shown back yet, and live agent runs (run-log subscriptions, mid-run persistence, Stop, Retry) with the reply each one builds.
 * A reply's tool steps are only in the run log, not in the stored record, so they are kept in memory for the runs this page watched (`replyParts`).
 */
import type { ReplyPart } from "@calternal/ui";
import { hostCall, LiveClient } from "./client";
import { resolveComposerSlot, resolvePickerSlot } from "./format";
import { matchPending } from "./conversation";
import {
  applyRunEvents,
  clearPersistedRun,
  loadPersistedRun,
  replyText,
  runIsActive,
  RunLogParser,
  savePersistedRun,
  stopRunningTools,
  type RunUiState,
} from "./runs";
import type { KindDecl, PluginDecl, RecordData, RowData, RunTerminal, SessionInfo } from "./types";

/** The most finished replies whose tool steps the page keeps. */
const MAX_KEPT_REPLIES = 64;

/** Per-item run state tracked by `HostApp`. */
export interface ItemRunState {
  /** The live entry's key, kept by the stored reply that replaces it. */
  key: string;
  id: string;
  itemId: string;
  label: string;
  slot: string;
  filler: string;
  fillerOp: string;
  offset: number;
  /** The reply so far: text and tool steps in the order they happened. */
  parts: ReplyPart[];
  status: RunUiState;
  /** When this page began watching the run, for grouping its entry. */
  startedAt: number;
  /** The turn's outcome once the adapter has reported it. */
  outcome?: string;
  /** True once the stored reply is among the records: the record is drawn instead, while the log is read to its end. */
  replied?: boolean;
  error?: string;
  canRetry?: boolean;
  promptLink?: string;
}

/** A message handed to the host that has not come back as a record yet. */
export interface PendingSend {
  /** The gesture's request key. */
  key: string;
  itemId: string;
  text: string;
  /** The quoted record's anchor. */
  quote?: string;
  /** The last record's anchor when the send began: only a later record can be this message. */
  after: string | null;
  at: number;
  /** True once the host has accepted the call. */
  accepted: boolean;
  /** The stored record's anchor, when the host's answer named it. */
  anchor?: string;
}

/** Reactive host state callbacks passed into [`createRunController`]. */
export interface RunControllerHost {
  getSession: () => SessionInfo | null;
  getLive: () => LiveClient | null;
  getPlugins: () => PluginDecl[];
  getRuns: () => Record<string, ItemRunState>;
  setRuns: (next: Record<string, ItemRunState>) => void;
  getPending: () => PendingSend[];
  setPending: (next: PendingSend[]) => void;
  /** Entry keys that records took over from the sends and live replies they came from, by anchor. */
  getEntryKeys: () => Record<string, string>;
  setEntryKeys: (next: Record<string, string>) => void;
  /** Tool steps and text of finished replies, by run. */
  getReplyParts: () => Record<string, ReplyPart[]>;
  setReplyParts: (next: Record<string, ReplyPart[]>) => void;
  getRecords: (itemId: string) => RecordData[];
}

/** Controller managing sends, run-log subscriptions, stop, retry and restore. */
export interface RunController {
  detachRunSub: (itemId: string) => void;
  clearItemRun: (itemId: string) => void;
  onRecords: (itemId: string, recs: RecordData[]) => void;
  stopActiveRun: (itemId: string) => Promise<void>;
  retryRunStart: (itemId: string) => Promise<void>;
  restorePersistedRunForItem: (itemId: string) => void;
  sendRecord: (
    item: RowData,
    kind: KindDecl,
    body: string,
    quoteAnchor: string | undefined,
    selectedFiller: string | null,
    requestKey: string,
  ) => Promise<void>;
  cleanup: () => void;
}

/** Create a run lifecycle controller bound to `HostApp`'s reactive stores. */
export function createRunController(h: RunControllerHost): RunController {
  const runSubs = new Map<string, () => void>();

  function detachRunSub(itemId: string) {
    const unsub = runSubs.get(itemId);
    if (unsub) {
      unsub();
      runSubs.delete(itemId);
    }
  }

  const setRun = (run: ItemRunState) => h.setRuns({ ...h.getRuns(), [run.itemId]: run });

  /** Keeps a finished reply's parts, oldest dropped first. */
  function keepReply(run: ItemRunState) {
    if (!run.id || !run.parts.some((p) => p.kind === "tools")) return;
    const entries = Object.entries(h.getReplyParts()).filter(([id]) => id !== run.id);
    entries.push([run.id, stopRunningTools(run.parts)]);
    h.setReplyParts(Object.fromEntries(entries.slice(-MAX_KEPT_REPLIES)));
  }

  function clearItemRun(itemId: string) {
    detachRunSub(itemId);
    const session = h.getSession();
    if (session) clearPersistedRun(session.space, itemId);
    const runs = h.getRuns();
    const run = runs[itemId];
    if (run) {
      if (run.replied) keepReply(run);
      const next = { ...runs };
      delete next[itemId];
      h.setRuns(next);
    }
  }

  function persistRunState(run: ItemRunState) {
    const session = h.getSession();
    if (!session) return;
    if (runIsActive(run.status) && !run.replied && run.id) {
      savePersistedRun(session.space, {
        id: run.id,
        itemId: run.itemId,
        label: run.label,
        slot: run.slot,
        filler: run.filler,
        fillerOp: run.fillerOp,
        offset: run.offset,
        parts: run.parts,
        status: run.status,
        promptLink: run.promptLink,
      });
    } else {
      clearPersistedRun(session.space, run.itemId);
    }
  }

  /** Takes off the waiting list every send that `recs` now shows, and lets each record keep that send's entry. */
  function settlePending(itemId: string, recs: RecordData[]) {
    const session = h.getSession();
    const waiting = h.getPending().filter((p) => p.itemId === itemId);
    if (!session || !waiting.length) return;
    const found = matchPending(waiting, recs, session.account);
    if (!found.size) return;
    h.setEntryKeys({ ...h.getEntryKeys(), ...Object.fromEntries([...found].map(([key, anchor]) => [anchor, key])) });
    h.setPending(h.getPending().filter((p) => !found.has(p.key)));
  }

  function onRecords(itemId: string, recs: RecordData[]) {
    settlePending(itemId, recs);
    const run = h.getRuns()[itemId];
    if (!run || !run.id || run.replied || !runIsActive(run.status)) return;
    const reply = recs.find((r) => r.run === run.id);
    if (!reply) return;
    h.setEntryKeys({ ...h.getEntryKeys(), [reply.anchor]: run.key });
    // The stored reply takes the live entry's place; the log is still read to its end for the last tool results.
    if (!runSubs.has(itemId)) {
      keepReply(run);
      clearItemRun(itemId);
      return;
    }
    const replied = { ...run, replied: true };
    keepReply(replied);
    setRun(replied);
    persistRunState(replied);
  }

  /** How a run whose log has ended stands, when no stored reply has replaced it. */
  function ended(run: ItemRunState, terminal: RunTerminal | null): Pick<ItemRunState, "status" | "error"> {
    if (run.status === "stopping" || run.outcome === "cancelled") return { status: "stopped" };
    if (run.outcome === undefined) return { status: "lost" };
    if (run.outcome !== "done") return { status: "failed", error: run.error || "The agent did not finish its reply." };
    if (terminal && terminal.replies.failed > 0) return { status: "failed", error: "The reply could not be saved." };
    if (terminal && terminal.replies.stored === 0 && !replyText(run.parts).trim()) {
      return { status: "failed", error: "The agent finished without writing a reply." };
    }
    return { status: "streaming" }; // the stored reply is on its way
  }

  function attachRunLog(itemId: string, initial: ItemRunState) {
    const live = h.getLive();
    if (!live || !initial.id) return;
    const earlier = h.getRuns()[itemId];
    if (earlier && earlier.id !== initial.id) keepReply(earlier);
    detachRunSub(itemId);
    const parser = new RunLogParser(initial.offset);
    setRun(initial);
    persistRunState(initial);

    const unsub = live.subscribeRunLog(
      initial.id,
      {
        onBatch: (chunks, _offset, stopped, terminal) => {
          const cur = h.getRuns()[itemId];
          if (!cur || cur.id !== initial.id) return;
          const parsed = parser.feed(chunks);
          let next: ItemRunState = { ...cur, parts: applyRunEvents(cur.parts, parsed.events), offset: parsed.safeOffset };
          for (const e of parsed.events) {
            if (e.type === "done") next.outcome = e.outcome;
            if (e.type === "error") next.error = e.message;
          }
          if (next.status === "starting" && next.parts.length) next.status = "streaming";
          if (stopped || parsed.exited) {
            detachRunSub(itemId);
            next.parts = stopRunningTools(next.parts);
            if (next.replied || h.getRecords(itemId).some((r) => r.run === next.id)) {
              next = { ...next, replied: true };
              setRun(next);
              clearItemRun(itemId);
              return;
            }
            next = { ...next, ...ended(next, terminal) };
            next.canRetry = (next.status === "stopped" || next.status === "failed") && Boolean(next.fillerOp && next.promptLink);
          }
          setRun(next);
          if (next.replied) keepReply(next);
          persistRunState(next);
        },
        onError: (code, message) => {
          const cur = h.getRuns()[itemId];
          if (!cur || cur.id !== initial.id) return;
          detachRunSub(itemId);
          if (cur.replied) {
            clearItemRun(itemId);
            return;
          }
          const updated: ItemRunState = {
            ...cur,
            parts: stopRunningTools(cur.parts),
            status: code === "not-found" || code === "conflict" ? "lost" : "failed",
            error: message,
            canRetry: false,
          };
          setRun(updated);
          persistRunState(updated);
        },
      },
      initial.offset,
    );
    runSubs.set(itemId, unsub);
  }

  async function stopActiveRun(itemId: string) {
    const session = h.getSession();
    const cur = h.getRuns()[itemId];
    if (!session || !cur || !cur.id || cur.status === "stopping") return;
    const updated: ItemRunState = { ...cur, status: "stopping" };
    setRun(updated);
    persistRunState(updated);
    try {
      await LiveClient.stopRun(session, cur.id);
    } catch (err) {
      const msg = err instanceof Error ? err.message : "Could not stop run.";
      const latest = h.getRuns()[itemId];
      if (latest && latest.id === cur.id && latest.status === "stopping") {
        setRun({ ...latest, status: "failed", error: msg, canRetry: false });
      }
    }
  }

  async function retryRunStart(itemId: string) {
    const session = h.getSession();
    const cur = h.getRuns()[itemId];
    if (!session || !cur || !cur.fillerOp || !cur.promptLink) return;
    const starting: ItemRunState = {
      ...cur,
      key: `reply:${crypto.randomUUID()}`,
      id: "",
      parts: [],
      offset: 0,
      status: "starting",
      startedAt: Date.now(),
      outcome: undefined,
      replied: false,
      error: undefined,
      canRetry: false,
    };
    setRun(starting);
    const [fillerPid, fillerKid, fillerOpName] = cur.fillerOp.split(".");
    const fillerOpDecl = h.getPlugins().find((p) => p.id === fillerPid)?.kinds[fillerKid!]?.operations[fillerOpName!];
    const opInputs = Object.values(fillerOpDecl?.inputs ?? {});
    const itemKey =
      opInputs.find((f) => f.type.startsWith("link(") && !f.type.includes("records"))?.name ?? "item";
    const promptKey =
      opInputs.find((f) => f.type.startsWith("link(") && f.type.includes("records"))?.name ?? "prompt";
    try {
      const run = await hostCall<{ id: string; status: string }>(
        session,
        cur.fillerOp,
        { [itemKey]: itemId, [promptKey]: cur.promptLink },
        `retry-${crypto.randomUUID()}`,
      );
      if (run?.id) {
        attachRunLog(itemId, { ...starting, id: run.id, status: run.status === "stopped" ? "lost" : "starting" });
      }
    } catch (err) {
      const msg = err instanceof Error ? err.message : "Could not start the run.";
      setRun({ ...starting, status: "failed", error: msg, canRetry: true });
    }
  }

  function restorePersistedRunForItem(itemId: string) {
    const session = h.getSession();
    const live = h.getLive();
    if (!session || !live || runSubs.has(itemId) || h.getRuns()[itemId]) return;
    const saved = loadPersistedRun(session.space, itemId);
    if (!saved || !saved.id) return;
    attachRunLog(itemId, {
      ...saved,
      key: `reply:${saved.id}`,
      status: saved.parts.length ? "streaming" : "starting",
      startedAt: Date.now(),
    });
  }

  async function sendRecord(
    item: RowData,
    kind: KindDecl,
    body: string,
    quoteAnchor: string | undefined,
    selectedFiller: string | null,
    requestKey: string,
  ) {
    const session = h.getSession();
    const plugin = h.getPlugins().find((p) => p.id === kind.plugin);
    const comp = plugin ? resolveComposerSlot(plugin, kind) : null;
    const picker = plugin ? resolvePickerSlot(plugin, comp?.slot.name) : null;
    if (!session || !comp) return;
    const qualifiedOp = `${kind.plugin}.${kind.id}.${comp.operation.name}`;
    const input: Record<string, unknown> = { item: item.id, [comp.textInput]: body };
    if (quoteAnchor && comp.quoteInput) input[comp.quoteInput] = quoteAnchor;
    const fillerObj = selectedFiller && picker ? picker.fillers.find((f) => f.plugin === selectedFiller) ?? null : null;
    const slotSelection = fillerObj && picker ? { slot: picker.slot.name, filler: fillerObj.plugin } : undefined;
    const fillerOp = fillerObj ? `${fillerObj.plugin}.${fillerObj.target}` : "";
    const curRecs = h.getRecords(item.id);
    const lastAnchorBefore = curRecs.length ? curRecs[curRecs.length - 1]!.anchor : null;
    const key = requestKey || `send-${crypto.randomUUID()}`;

    h.setPending([
      ...h.getPending().filter((p) => p.key !== key),
      { key, itemId: item.id, text: body, quote: quoteAnchor, after: lastAnchorBefore, at: Date.now(), accepted: false },
    ]);
    const dropPending = () => h.setPending(h.getPending().filter((p) => p.key !== key));

    /** The run entry for this send, in the state given. */
    const replyKey = `reply:${key}`;
    const startedAt = Date.now();
    const runState = (over: Partial<ItemRunState>): ItemRunState => ({
      key: replyKey,
      id: "",
      itemId: item.id,
      label: fillerObj!.label,
      slot: picker!.slot.name,
      filler: fillerObj!.plugin,
      fillerOp,
      offset: 0,
      parts: [],
      status: "starting",
      startedAt,
      ...over,
    });

    if (fillerObj && picker) {
      const earlier = h.getRuns()[item.id];
      if (earlier) keepReply(earlier);
      detachRunSub(item.id);
      setRun(runState({}));
    }

    try {
      const res = await hostCall<{ changes?: { link?: string; anchor?: string }[]; run?: { id: string; status: string } }>(
        session,
        qualifiedOp,
        input,
        key,
        slotSelection,
      );
      const anchor = res?.changes?.[0]?.anchor;
      h.setPending(h.getPending().map((p) => (p.key === key ? { ...p, accepted: true, anchor } : p)));
      settlePending(item.id, h.getRecords(item.id));
      if (fillerObj && picker && res?.run?.id) {
        const promptLink = res.changes?.[0]?.link;
        if (res.run.status === "stopped") {
          setRun(runState({ id: res.run.id, status: "lost", promptLink }));
        } else {
          attachRunLog(item.id, runState({ id: res.run.id, promptLink }));
        }
      }
    } catch (err) {
      dropPending();
      if (fillerObj && picker) {
        const msg = err instanceof Error ? err.message : "Could not start the run.";
        const latestRecs = h.getRecords(item.id);
        const latestAnchor = latestRecs.length ? latestRecs[latestRecs.length - 1]!.anchor : null;
        const messageWasAppended = latestAnchor !== null && latestAnchor !== lastAnchorBefore;
        setRun(
          runState({
            status: "failed",
            error: msg,
            canRetry: messageWasAppended,
            promptLink: messageWasAppended ? `[Record](<#^${latestAnchor}>)` : undefined,
          }),
        );
        if (messageWasAppended) return;
      }
      throw err;
    }
  }

  function cleanup() {
    for (const unsub of runSubs.values()) unsub();
    runSubs.clear();
    h.setRuns({});
    h.setPending([]);
    h.setEntryKeys({});
    h.setReplyParts({});
  }

  return {
    detachRunSub,
    clearItemRun,
    onRecords,
    stopActiveRun,
    retryRunStart,
    restorePersistedRunForItem,
    sendRecord,
    cleanup,
  };
}
