/**
 * Live agent run lifecycle controller for `HostApp`: run-log subscriptions,
 * mid-run persistence, Stop, Retry, and composer send with caller-supplied
 * gesture idempotency keys.
 */
import { hostCall, LiveClient } from "./client";
import { resolveComposerSlot, resolvePickerSlot } from "./format";
import type { ActiveStreamRun } from "./HostStreamBubble.svelte";
import {
  clearPersistedRun,
  loadPersistedRun,
  RunLogParser,
  savePersistedRun,
  type PersistedRun,
} from "./runs";
import type { KindDecl, PluginDecl, RecordData, RowData, SessionInfo } from "./types";

/** Per-item streaming run state tracked by `HostApp`. */
export interface ItemRunState extends ActiveStreamRun {
  itemId: string;
  slot: string;
  filler: string;
  fillerOp: string;
  offset: number;
  turnDone: boolean;
  promptLink?: string;
  lastAnchorBefore?: string | null;
}

/** Reactive host state callbacks passed into [`createRunController`]. */
export interface RunControllerHost {
  getSession: () => SessionInfo | null;
  getLive: () => LiveClient | null;
  getPlugins: () => PluginDecl[];
  getRuns: () => Record<string, ItemRunState>;
  setRuns: (next: Record<string, ItemRunState>) => void;
  getRecords: (itemId: string) => RecordData[];
}

/** Controller managing run-log subscriptions, stop, retry, restore, and send. */
export interface RunController {
  detachRunSub: (itemId: string) => void;
  clearItemRun: (itemId: string) => void;
  maybeClearCompletedRun: (itemId: string, recs: RecordData[]) => void;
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

  function clearItemRun(itemId: string) {
    detachRunSub(itemId);
    const session = h.getSession();
    if (session) clearPersistedRun(session.space, itemId);
    const runs = h.getRuns();
    if (itemId in runs) {
      const next = { ...runs };
      delete next[itemId];
      h.setRuns(next);
    }
  }

  function persistRunState(run: ItemRunState) {
    const session = h.getSession();
    if (!session) return;
    if (run.status === "starting" || run.status === "streaming" || run.status === "stopping") {
      const payload: PersistedRun = {
        id: run.id,
        itemId: run.itemId,
        label: run.label,
        slot: run.slot,
        filler: run.filler,
        fillerOp: run.fillerOp,
        offset: run.offset,
        text: run.text,
        status: run.status,
        promptLink: run.promptLink,
      };
      savePersistedRun(session.space, payload);
    } else {
      clearPersistedRun(session.space, run.itemId);
    }
  }

  function maybeClearCompletedRun(itemId: string, recs: RecordData[]) {
    const run = h.getRuns()[itemId];
    if (!run || !run.id) return;
    if (run.status !== "streaming" && run.status !== "starting") return;
    if (recs.some((r) => r.run === run.id)) {
      clearItemRun(itemId);
    }
  }

  function attachRunLog(itemId: string, initial: ItemRunState) {
    const live = h.getLive();
    if (!live || !initial.id) return;
    detachRunSub(itemId);
    const parser = new RunLogParser(initial.offset);
    h.setRuns({ ...h.getRuns(), [itemId]: initial });
    persistRunState(initial);

    const unsub = live.subscribeRunLog(
      initial.id,
      {
        onBatch: (chunks, _offset, stopped) => {
          const cur = h.getRuns()[itemId];
          if (!cur || cur.id !== initial.id) return;
          const parsed = parser.feed(chunks);
          const nextText = parsed.textDelta ? cur.text + parsed.textDelta : cur.text;
          const turnDone = cur.turnDone || parsed.turnDone;
          let nextStatus = cur.status;
          if (parsed.textDelta && cur.status === "starting") {
            nextStatus = "streaming";
          }
          if (stopped || parsed.exited) {
            detachRunSub(itemId);
            if (cur.status === "stopping") {
              nextStatus = "stopped";
            } else if (turnDone) {
              const recs = h.getRecords(itemId);
              if (recs.some((r) => r.run === cur.id)) {
                clearItemRun(itemId);
                return;
              }
              nextStatus = "streaming";
            } else {
              nextStatus = "lost";
            }
          }
          const updated: ItemRunState = {
            ...cur,
            text: nextText,
            offset: parsed.safeOffset,
            turnDone,
            status: nextStatus,
            canRetry: nextStatus === "stopped" ? Boolean(cur.fillerOp && cur.promptLink) : cur.canRetry,
          };
          h.setRuns({ ...h.getRuns(), [itemId]: updated });
          persistRunState(updated);
        },
        onError: (code, message) => {
          const cur = h.getRuns()[itemId];
          if (!cur || cur.id !== initial.id) return;
          detachRunSub(itemId);
          const updated: ItemRunState = {
            ...cur,
            status: code === "not-found" || code === "conflict" ? "lost" : "failed",
            error: message,
            canRetry: false,
          };
          h.setRuns({ ...h.getRuns(), [itemId]: updated });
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
    h.setRuns({ ...h.getRuns(), [itemId]: updated });
    persistRunState(updated);
    try {
      await LiveClient.stopRun(session, cur.id);
    } catch (err) {
      const msg = err instanceof Error ? err.message : "Could not stop run.";
      const latest = h.getRuns()[itemId];
      if (latest && latest.id === cur.id && latest.status === "stopping") {
        h.setRuns({ ...h.getRuns(), [itemId]: { ...latest, status: "failed", error: msg, canRetry: false } });
      }
    }
  }

  async function retryRunStart(itemId: string) {
    const session = h.getSession();
    const cur = h.getRuns()[itemId];
    if (!session || !cur || !cur.fillerOp || !cur.promptLink) return;
    const starting: ItemRunState = {
      ...cur,
      id: "",
      text: "",
      offset: 0,
      turnDone: false,
      status: "starting",
      error: undefined,
      canRetry: false,
    };
    h.setRuns({ ...h.getRuns(), [itemId]: starting });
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
      h.setRuns({
        ...h.getRuns(),
        [itemId]: { ...starting, status: "failed", error: msg, canRetry: true },
      });
    }
  }

  function restorePersistedRunForItem(itemId: string) {
    const session = h.getSession();
    const live = h.getLive();
    if (!session || !live || runSubs.has(itemId) || h.getRuns()[itemId]) return;
    const saved = loadPersistedRun(session.space, itemId);
    if (!saved || !saved.id) return;
    attachRunLog(itemId, {
      id: saved.id,
      itemId: saved.itemId,
      label: saved.label,
      slot: saved.slot,
      filler: saved.filler,
      fillerOp: saved.fillerOp,
      offset: saved.offset,
      text: saved.text,
      status: saved.text ? "streaming" : "starting",
      turnDone: false,
      promptLink: saved.promptLink,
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

    if (fillerObj && picker) {
      h.setRuns({
        ...h.getRuns(),
        [item.id]: {
          id: "",
          itemId: item.id,
          label: fillerObj.label,
          slot: picker.slot.name,
          filler: fillerObj.plugin,
          fillerOp,
          offset: 0,
          text: "",
          status: "starting",
          turnDone: false,
          lastAnchorBefore,
        },
      });
    }

    try {
      const res = await hostCall<{ changes?: { link?: string; anchor?: string }[]; run?: { id: string; status: string } }>(
        session,
        qualifiedOp,
        input,
        requestKey || `send-${crypto.randomUUID()}`,
        slotSelection,
      );
      if (fillerObj && picker && res?.run?.id) {
        const promptLink = res.changes?.[0]?.link;
        const promptAnchor = res.changes?.[0]?.anchor ?? lastAnchorBefore;
        if (res.run.status === "stopped") {
          h.setRuns({
            ...h.getRuns(),
            [item.id]: {
              id: res.run.id,
              itemId: item.id,
              label: fillerObj.label,
              slot: picker.slot.name,
              filler: fillerObj.plugin,
              fillerOp,
              offset: 0,
              text: "",
              status: "lost",
              turnDone: false,
              promptLink,
              lastAnchorBefore: promptAnchor,
            },
          });
        } else {
          attachRunLog(item.id, {
            id: res.run.id,
            itemId: item.id,
            label: fillerObj.label,
            slot: picker.slot.name,
            filler: fillerObj.plugin,
            fillerOp,
            offset: 0,
            text: "",
            status: "starting",
            turnDone: false,
            promptLink,
            lastAnchorBefore: promptAnchor,
          });
        }
      }
    } catch (err) {
      if (fillerObj && picker) {
        const msg = err instanceof Error ? err.message : "Could not start the run.";
        const latestRecs = h.getRecords(item.id);
        const latestAnchor = latestRecs.length ? latestRecs[latestRecs.length - 1]!.anchor : null;
        const messageWasAppended = latestAnchor !== null && latestAnchor !== lastAnchorBefore;
        h.setRuns({
          ...h.getRuns(),
          [item.id]: {
            id: "",
            itemId: item.id,
            label: fillerObj.label,
            slot: picker.slot.name,
            filler: fillerObj.plugin,
            fillerOp,
            offset: 0,
            text: "",
            status: "failed",
            turnDone: false,
            error: msg,
            canRetry: messageWasAppended,
            promptLink: messageWasAppended ? `[Record](<#^${latestAnchor}>)` : undefined,
            lastAnchorBefore: latestAnchor,
          },
        });
        if (messageWasAppended) return;
      }
      throw err;
    }
  }

  function cleanup() {
    for (const unsub of runSubs.values()) unsub();
    runSubs.clear();
    h.setRuns({});
  }

  return {
    detachRunSub,
    clearItemRun,
    maybeClearCompletedRun,
    stopActiveRun,
    retryRunStart,
    restorePersistedRunForItem,
    sendRecord,
    cleanup,
  };
}
