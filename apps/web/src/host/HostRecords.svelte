<script lang="ts">
  /**
   * The conversation of a records item, drawn with the app's elements from `s.declarations` alone: day chips, entries grouped by author, quotes, waiting sends, the live agent reply with its tool steps, outside
   * changes (no words, no Quote), the jump to the latest with what arrived meanwhile, read-position updates and the composer. Lines are built in `conversation.ts`; the caller keys this component by item.
   */
  import { untrack } from "svelte";
  import { DateChip, Entry, MessageText, toast, Transcript, type MenuItem, type ReplyPart } from "@calternal/ui";
  import type { PluginReview } from "./approvals.svelte";
  import { conversationLines, type Line } from "./conversation";
  import { canQuoteRecord, formatClock, isOutsideRecord, plainExcerpt, type ResolvedComposer, type ResolvedPickerSlot } from "./format";
  import HostComposer, { type ComposerQuote } from "./HostComposer.svelte";
  import HostReply from "./HostReply.svelte";
  import type { ItemRunState, PendingSend } from "./hostRuns";
  import { runIsActive, type RunUiState } from "./runs";
  import type { KindDecl, PluginDecl, RecordData, RowData } from "./types";

  let {
    row,
    kind,
    plugins = [],
    records,
    viewer,
    composer,
    pickerSlot,
    run = null,
    pending = [],
    replyParts = {},
    entryKeys = {},
    reviews = [],
    onreview,
    onsend,
    onstoprun,
    onretryrun,
    ondismissrun,
    onmarkread,
    oneditrecord,
    onremoverecord,
  }: {
    row: RowData;
    kind: KindDecl;
    plugins?: PluginDecl[];
    /** The item's records, or nothing while the first snapshot is on its way. */
    records: RecordData[] | undefined;
    viewer: { account: string; name: string };
    composer: ResolvedComposer | null;
    pickerSlot: ResolvedPickerSlot | null;
    run?: ItemRunState | null;
    pending?: PendingSend[];
    replyParts?: Record<string, ReplyPart[]>;
    entryKeys?: Record<string, string>;
    /** Approvals waiting for the space's Owner. */
    reviews?: PluginReview[];
    onreview?: (plugin: string) => void;
    onsend: (body: string, quoteAnchor: string | undefined, selectedFiller: string | null, requestKey: string) => Promise<void>;
    onstoprun?: () => void;
    onretryrun?: () => void;
    ondismissrun?: () => void;
    onmarkread?: (anchor: string) => void;
    oneditrecord: (rec: RecordData) => void;
    onremoverecord: (rec: RecordData) => void;
  } = $props();

  const RUN_STATE: Record<RunUiState, string> = {
    starting: "Starting…",
    streaming: "Replying…",
    stopping: "Stopping…",
    stopped: "Stopped by you",
    failed: "Failed",
    lost: "Run lost after restart",
  };

  const canQuote = $derived(Boolean(composer?.quoteInput && composer.quoteInput in kind.records));
  const canEdit = $derived("change record" in kind.operations);
  const canRemove = $derived("remove record" in kind.operations);
  const active = $derived(!!run && !run.replied && runIsActive(run.status));

  // A streamed word changes only the live entry: the lines are built again when the run's place in them changes, never for each word. The live entry reads `run` itself.
  const runPlace = $derived(run ? `${run.key} ${run.id} ${run.replied ?? false}` : "");
  const lines = $derived.by(() => {
    void runPlace;
    return conversationLines({ records: records ?? [], pending, run: untrack(() => run), replyParts, entryKeys, viewer, plugins });
  });

  // What was there when the conversation was first drawn arrives with no motion.
  let baseline: Set<string> | null = null;
  const fresh = (key: string) => baseline !== null && !baseline.has(key);
  $effect(() => {
    if (baseline === null && records !== undefined) baseline = new Set(lines.map((l) => l.key));
  });

  let quoting = $state<ComposerQuote | null>(null);
  let transcript = $state<ReturnType<typeof Transcript>>();
  let atEnd = $state(true);

  const shown = $derived((records ?? []).filter((r) => !r.redacted));
  const tail = $derived(shown.length ? shown[shown.length - 1]!.anchor : "");
  /** The last record the reader has had in view at the end. */
  let seenTail = $state("");
  $effect(() => {
    if (atEnd) seenTail = tail;
  });
  /** Entries from others that arrived while the reader was away from the end. */
  const unseen = $derived.by(() => {
    if (atEnd) return 0;
    const at = shown.findIndex((r) => r.anchor === seenTail);
    if (at < 0) return 0;
    return shown.slice(at + 1).filter((r) => r.writer?.type !== "person" || r.writer.account !== viewer.account).length;
  });

  // A message the reader sends, or an agent they ask, is brought into view.
  let sends = 0;
  $effect(() => {
    const count = pending.length;
    if (count > sends) transcript?.toEnd(true);
    sends = count;
  });

  function actionsFor(r: RecordData): { items: () => MenuItem[]; onpick: (id: string) => void } | undefined {
    const mine = !isOutsideRecord(r) && (r.writer ? r.writer.type === "person" && r.writer.account === viewer.account : !r.run && r.author === viewer.account);
    const items: MenuItem[] = [];
    if (canQuoteRecord(r, canQuote)) items.push({ id: "quote", label: "Quote", icon: "quote" });
    if (!isOutsideRecord(r) && r.body) items.push({ id: "copy", label: "Copy", icon: "copy" });
    if (canEdit && mine) items.push({ id: "edit", label: "Edit", icon: "edit" });
    if (canRemove && mine) items.push({ id: "remove", label: "Remove", icon: "trash", danger: true });
    if (!items.length) return undefined;
    return {
      items: () => items,
      onpick: (id) => {
        if (id === "quote" && canQuoteRecord(r, canQuote) && r.body !== null) {
          const author = lines.find((l) => l.t === "entry" && l.source === "record" && l.record.anchor === r.anchor);
          quoting = { anchor: r.anchor, author: author?.t === "entry" ? author.author.name : "", excerpt: plainExcerpt(r.body) };
        } else if (id === "copy" && r.body !== null) {
          void navigator.clipboard.writeText(r.body).then(
            () => toast("Copied"),
            () => toast("Could not copy"),
          );
        } else if (id === "edit") oneditrecord(r);
        else if (id === "remove") onremoverecord(r);
      },
    };
  }

  const jumpTo = (anchor: string) => transcript?.reveal(`[data-record-anchor="${anchor}"]`);

  let lastMarked = "";
  function markTail() {
    if (!onmarkread || !tail || tail === lastMarked || document.visibilityState !== "visible") return;
    lastMarked = tail;
    onmarkread(tail);
  }
  $effect(() => {
    if (!atEnd || !tail) return;
    const timer = setTimeout(markTail, 350);
    return () => clearTimeout(timer);
  });
  $effect(() => {
    const seen = () => { if (atEnd) markTail(); };
    document.addEventListener("visibilitychange", seen);
    return () => document.removeEventListener("visibilitychange", seen);
  });

  /** The state said beside the time of a stored or a waiting entry. */
  function stateOf(l: Extract<Line, { t: "entry" }>): string {
    return l.source === "pending" && !l.pending.accepted ? "Sending…" : "";
  }
</script>

<section class="cv" data-chat-page aria-label="Conversation">
  <Transcript bind:this={transcript} bind:atEnd {unseen}>
    {#if records !== undefined && !lines.length}
      <p class="empty">No messages yet.</p>
    {/if}
    {#each lines as l (l.key)}
      {#if l.t === "day"}
        <DateChip text={l.text} />
      {:else}
        {@const record = l.source === "record" ? l.record : null}
        {@const liveRun = l.source === "run" ? (run ?? l.run) : null}
        {@const quote = l.source === "run" ? undefined : l.quote}
        <Entry
          author={l.author}
          own={l.own}
          first={l.first}
          last={l.last}
          time={l.source === "run" ? "" : formatClock(l.at)}
          edited={record?.edited ?? false}
          state={liveRun ? RUN_STATE[liveRun.status] : stateOf(l)}
          queued={l.source === "pending" && !l.pending.accepted}
          fresh={fresh(l.key)}
          {quote}
          onquote={quote ? () => jumpTo(quote.anchor) : undefined}
          actions={record ? actionsFor(record) : undefined}
          data-record-anchor={record?.anchor}
          data-outside-record={record && isOutsideRecord(record) ? "true" : undefined}
          data-pending-entry={l.source === "pending" ? l.pending.key : undefined}
          data-stream-run={liveRun?.id}
          data-run-state={liveRun?.status}
          aria-busy={liveRun ? runIsActive(liveRun.status) : undefined}
        >
          {#if l.source === "pending"}
            <MessageText text={l.pending.text} />
          {:else if liveRun}
            <HostReply parts={liveRun.parts} run={liveRun} onretry={onretryrun} ondismiss={ondismissrun} />
          {:else if l.source === "record"}
            {#if l.record.body === null}
              <p class="outside">Outside change (unverified)</p>
            {:else if l.parts}
              <HostReply parts={l.parts} />
            {:else}
              <MessageText text={l.record.body} />
            {/if}
          {/if}
        </Entry>
      {/if}
    {/each}
  </Transcript>

  {#if composer}
    <HostComposer
      {row}
      {composer}
      {pickerSlot}
      {plugins}
      {reviews}
      {onreview}
      bind:quoting
      runIsActive={active}
      stopDisabled={run?.status === "stopping" || !run?.id}
      {onsend}
      {onstoprun}
    />
  {/if}
</section>

<style>
  .cv {
    /* the composer rests where the app's design puts it: a window's page padding plus its own margin above the card's edge */
    --chat-foot: calc(var(--s-5) + var(--s-6));
    position: relative;
    display: flex;
    flex-direction: column;
    flex: 1;
    min-height: 0;
    height: 100%;
    overflow: hidden;
  }
  .empty { margin: auto; color: var(--ink-2); font-size: var(--text-ui); text-align: center; }
  .outside { margin: 0; color: var(--ink-2); font-style: italic; font-size: var(--text-ui); line-height: 1.45; }
  @media (max-width: 719px) { .cv { --chat-foot: var(--s-4); } }
</style>
