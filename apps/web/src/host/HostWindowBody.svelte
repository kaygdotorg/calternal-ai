<script lang="ts">
  /**
   * Renders the body of one `Canvas` window (`collection` or `item`: records transcript vs item page).
   * Separated from `HostApp.svelte` so shell layout and window content stay cleanly modular.
   */
  import type { Win } from "@calternal/canvas-shell";
  import type { ReplyPart } from "@calternal/ui";
  import type { PluginReview } from "./approvals.svelte";
  import { hostCall } from "./client";
  import {
    kindHasRecords,
    resolveComposerSlot,
    resolvePickerSlot,
    resolveReadPositionStateKey,
    type DerivedAction,
  } from "./format";
  import HostCollection from "./HostCollection.svelte";
  import HostItemPage from "./HostItemPage.svelte";
  import HostRecords from "./HostRecords.svelte";
  import type { ItemRunState, PendingSend } from "./hostRuns";
  import type {
    CollectionDecl,
    ItemDetail,
    KindDecl,
    PluginDecl,
    QueryWindowResult,
    RecordData,
    RowData,
    SessionInfo,
  } from "./types";

  let {
    win,
    session,
    plugins,
    selectedId,
    collectionResults,
    collectionSearch,
    collectionErrors,
    itemsById,
    itemDetails,
    recordsByItem,
    itemErrors,
    runsByItem,
    pendingSends,
    entryKeys,
    replyParts,
    reviews,
    onreview,
    findCollection,
    findKind,
    onsearch,
    onopen,
    onadd,
    onaction,
    onmoveField,
    oneditItem,
    onremoveItem,
    onsend,
    onstoprun,
    onretryrun,
    ondismissrun,
    oneditRecord,
    onremoveRecord,
  }: {
    win: Win;
    session: SessionInfo;
    plugins: PluginDecl[];
    selectedId: string | null;
    collectionResults: Record<string, QueryWindowResult>;
    collectionSearch: Record<string, string>;
    collectionErrors: Record<string, string>;
    itemsById: Record<string, RowData>;
    itemDetails: Record<string, ItemDetail>;
    recordsByItem: Record<string, RecordData[]>;
    itemErrors: Record<string, string>;
    runsByItem: Record<string, ItemRunState>;
    pendingSends: PendingSend[];
    entryKeys: Record<string, string>;
    replyParts: Record<string, ReplyPart[]>;
    reviews: PluginReview[];
    onreview: (plugin: string) => void;
    findCollection: (qualified: string) => CollectionDecl | null;
    findKind: (qualified: string) => KindDecl | null;
    onsearch: (cid: string, query: string) => void;
    onopen: (row: RowData) => void;
    onadd: (kind: KindDecl) => void;
    onaction: (row: RowData, action: DerivedAction) => void;
    onmoveField: (row: RowData, field: string, value: string | boolean | null) => void;
    oneditItem: (row: RowData, detail: ItemDetail | null, kind: KindDecl) => void;
    onremoveItem: (row: RowData, kind: KindDecl) => void;
    onsend: (row: RowData, kind: KindDecl, body: string, quote: string | undefined, filler: string | null, key: string) => Promise<void>;
    onstoprun: (itemId: string) => void;
    onretryrun: (itemId: string) => void;
    ondismissrun: (itemId: string) => void;
    oneditRecord: (itemId: string, rec: RecordData) => void;
    onremoveRecord: (itemId: string, rec: RecordData) => void;
  } = $props();

  const EMPTY_QUERY_RESULT: QueryWindowResult = {
    rows: [],
    groups: [],
    totals: {},
    namedTotals: {},
    namedTotalErrors: {},
  };
</script>

{#if win.kind === "collection"}
  {@const col = findCollection(win.ref)}
  {@const kind = col ? findKind(col.from) : null}
  {#if collectionErrors[win.ref]}
    <p class="err" role="alert">{collectionErrors[win.ref]}</p>
  {:else if col}
    <HostCollection
      collection={col}
      {kind}
      result={collectionResults[win.ref] ?? EMPTY_QUERY_RESULT}
      {selectedId}
      searchQuery={collectionSearch[win.ref] ?? ""}
      onsearch={(q) => onsearch(win.ref, q)}
      {onopen}
      {onadd}
      {onaction}
      {onmoveField}
    />
  {/if}
{:else if win.kind === "item"}
  {@const row = itemsById[win.ref]}
  {@const kind = row ? findKind(row.kind) : null}
  {@const plugin = kind ? plugins.find((p) => p.id === kind.plugin) ?? null : null}
  {@const comp = plugin && kind ? resolveComposerSlot(plugin, kind) : null}
  {@const picker = plugin ? resolvePickerSlot(plugin, comp?.slot.name) : null}
  {@const readStateKey = kind ? resolveReadPositionStateKey(kind) : null}
  {#if itemErrors[win.ref]}
    <p class="err" role="alert">{itemErrors[win.ref]}</p>
  {:else if row && kind}
    {#if kindHasRecords(kind)}
      {#key row.id}
        <HostRecords
          {row}
          {kind}
          {plugins}
          records={recordsByItem[row.id]}
          viewer={{ account: session.account, name: session.name }}
          composer={comp}
          pickerSlot={picker}
          run={runsByItem[row.id] ?? null}
          pending={pendingSends.filter((p) => p.itemId === row.id)}
          {replyParts}
          {entryKeys}
          {reviews}
          {onreview}
          onsend={(body, quote, filler, key) => onsend(row, kind, body, quote, filler, key)}
          onstoprun={() => onstoprun(row.id)}
          onretryrun={() => onretryrun(row.id)}
          ondismissrun={() => ondismissrun(row.id)}
          onmarkread={readStateKey
            ? (anchor) => {
                if (row.state?.[readStateKey] === anchor) return;
                void hostCall(session, "s.state", { op: "set", item: row.id, key: readStateKey, value: anchor }).catch(() => {});
              }
            : undefined}
          oneditrecord={(rec) => oneditRecord(row.id, rec)}
          onremoverecord={(rec) => onremoveRecord(row.id, rec)}
        />
      {/key}
    {:else}
      <HostItemPage
        {row}
        detail={itemDetails[row.id] ?? null}
        {kind}
        {onaction}
        onedit={oneditItem}
        onremove={onremoveItem}
      />
    {/if}
  {/if}
{/if}

<style>
  .err { margin: auto; padding: var(--s-6); color: var(--danger); }
</style>
