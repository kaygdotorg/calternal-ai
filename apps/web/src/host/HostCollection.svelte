<script lang="ts">
  /**
   * Generic declaration-driven collection view rendered inside `Canvas.svelte`.
   * Supports `list` / `compact`, `board` (via `HostBoardView`), and `table` (via `TableShell`)
   * with a view switcher when multiple views are declared, typed multi-group sections,
   * totals and named-total diagnostics, inline primary actions, and live search.
   * Zero hardcoded app, kind, or field names.
   */
  import { Av, Icon, IconButton, ListRow, Menu, type MenuItem } from "@calternal/ui";
  import { TableShell, type TableColumn } from "@calternal/canvas-shell";
  import {
    formatCollectionTotals,
    formatFieldValue,
    formatRelativeTime,
    groupKeyLabel,
    humanize,
    itemMenuActions,
    itemPrimaryActions,
    kindHasRecords,
    readRowValue,
    rowBadge,
    rowHeadingField,
    rowTitle,
    typedGroupKey,
    type DerivedAction,
  } from "./format";
  import HostBoardView from "./HostBoardView.svelte";
  import type { CollectionDecl, KindDecl, QueryWindowResult, RowData } from "./types";

  let {
    collection,
    kind,
    result,
    selectedId,
    searchQuery = "",
    onsearch,
    onopen,
    onadd,
    onaction,
    onmoveField,
  }: {
    collection: CollectionDecl;
    kind: KindDecl | null;
    result: QueryWindowResult;
    selectedId: string | null;
    searchQuery?: string;
    onsearch?: (q: string) => void;
    onopen: (row: RowData) => void;
    onadd: (kind: KindDecl) => void;
    onaction: (row: RowData, action: DerivedAction) => void;
    onmoveField?: (row: RowData, field: string, value: string | boolean | null) => void;
  } = $props();

  let viewIndex = $state(0);
  $effect(() => {
    void collection.qualified;
    viewIndex = 0;
  });

  const fallbackCols = $derived(
    kind?.row?.length ? kind.row : Object.keys(kind?.fields ?? {}),
  );
  const views = $derived(
    collection.views.length ? collection.views : [{ type: "list" as const, columns: fallbackCols }],
  );
  const activeView = $derived(views[Math.min(viewIndex, views.length - 1)]!);
  const rows = $derived(result.rows);
  const totals = $derived(formatCollectionTotals(collection, result));
  const canSearch = $derived(Boolean(kind?.search?.length && onsearch));
  const isRecordsKind = $derived(Boolean(kind && kindHasRecords(kind)));

  // Exact declared columns for table and secondary metadata for list/board cards.
  const displayCols = $derived(activeView.columns.length ? activeView.columns : fallbackCols);
  const headingCol = $derived(rowHeadingField(kind ?? undefined));
  const secondaryCols = $derived(
    displayCols.filter((c) => c !== headingCol && !kind?.fields[c]?.badge),
  );

  // Multi-membership grouped list sections keyed by typed group keys (`false` !== `"false"`).
  const groupedSections = $derived.by(() => {
    if (!collection.grouped || !result.groups.length) return null;
    return result.groups.map((g) => {
      const id = typedGroupKey(g.key);
      const rawKey = g.key === null || g.key === undefined ? "" : String(g.key);
      const groupRows = rows.filter((r) =>
        (r.groups ?? []).some((rk) => typedGroupKey(rk) === id),
      );
      return {
        id,
        rawKey,
        label: groupKeyLabel(g.key),
        matched: g.matched,
        rows: groupRows,
      };
    });
  });

  const boardField = $derived(activeView.type === "board" ? activeView.columns[0] ?? "" : "");

  // Exact declared table columns without replacing any column with a row heading.
  const tableColumns = $derived<TableColumn[]>(
    displayCols.map((c) => ({
      key: c,
      label: humanize(c),
      align: kind?.fields[c]?.type === "number" || kind?.fields[c]?.type?.startsWith("money") ? "end" : "start",
      sortable: false,
    })),
  );

  let menuRow = $state<RowData | null>(null);
  let menuEl = $state<HTMLElement | null>(null);
  let actions = $state<DerivedAction[]>([]);
  const menuItems = $derived<MenuItem[]>(
    actions.map((a) => ({ id: a.id, label: a.label, danger: a.danger })),
  );

  function openMenu(row: RowData, el: HTMLElement) {
    if (!kind) return;
    actions = itemMenuActions(row, kind);
    if (!actions.length) return;
    menuRow = row;
    menuEl = el;
  }

  function handleMenuPick(id: string) {
    const r = menuRow;
    const act = actions.find((a) => a.id === id);
    menuRow = null;
    if (r && act) onaction(r, act);
  }

  function secondaryText(row: RowData): string {
    const parts: string[] = [];
    for (const col of secondaryCols) {
      const decl = kind?.fields[col];
      const v = formatFieldValue(readRowValue(row, col), decl);
      if (v) parts.push(v);
    }
    return parts.join(" · ");
  }
</script>

{#snippet conversationRow(row: RowData)}
  {@const title = rowTitle(row, kind ?? undefined)}
  {@const badge = rowBadge(row, kind ?? undefined)}
  <div
    class="conv"
    data-row={row.id}
    role="listitem"
    oncontextmenu={(e) => {
      e.preventDefault();
      openMenu(row, e.currentTarget as HTMLElement);
    }}
  >
    <ListRow
      {title}
      sub={secondaryText(row) || undefined}
      inline
      big
      selected={selectedId === row.id}
      time={row.edited ? formatRelativeTime(row.edited) : undefined}
      count={badge?.value}
      countLabel={badge?.name}
      item={row.id}
      onclick={() => onopen(row)}
    >
      {#snippet lead()}<Av name={title} />{/snippet}
    </ListRow>
    <span class="conv-more">
      <IconButton icon="more" small label={`Actions for ${title}`} onclick={(e: MouseEvent) => openMenu(row, e.currentTarget as HTMLElement)} />
    </span>
  </div>
{/snippet}

{#snippet rowCard(row: RowData)}
  {#if isRecordsKind}
    {@render conversationRow(row)}
  {:else}
    {@render itemRow(row)}
  {/if}
{/snippet}

{#snippet itemRow(row: RowData)}
  {@const title = rowTitle(row, kind ?? undefined)}
  {@const badge = rowBadge(row, kind ?? undefined)}
  {@const sub = secondaryText(row)}
  {@const primaries = kind ? itemPrimaryActions(row, kind) : []}
  {@const sel = selectedId === row.id}
  <div
    class="row-wrap"
    data-row={row.id}
    oncontextmenu={(e) => {
      e.preventDefault();
      openMenu(row, e.currentTarget as HTMLElement);
    }}
  >
    <button
      type="button"
      class="irow"
      class:sel
      aria-current={sel ? "true" : undefined}
      data-item-id={row.id}
      onclick={() => onopen(row)}
    >
      <span class="mid">
        <span class="row-title">{title}</span>
        {#if sub}<span class="row-sub">{sub}</span>{/if}
      </span>
      {#if badge}
        <span class="badge" aria-label={`${badge.value} ${badge.name}`}>{badge.value}</span>
      {/if}
    </button>
    {#if primaries.length}
      <span class="primaries">
        {#each primaries as act (act.id)}
          <button
            type="button"
            class="prim-btn"
            data-primary-op={act.operation.name}
            onclick={() => onaction(row, act)}
          >
            {act.label}
          </button>
        {/each}
      </span>
    {/if}
    {#if kind}
      <button
        type="button"
        class="more"
        aria-label={`Actions for ${title}`}
        onclick={(e) => {
          e.stopPropagation();
          openMenu(row, e.currentTarget as HTMLElement);
        }}
      >
        <Icon name="more" inline />
      </button>
    {/if}
  </div>
{/snippet}

<section class="col-view" aria-label={collection.title} data-collection-view={activeView.type}>
  <div class="bar">
    <div class="bar-left">
      {#if views.length > 1}
        <div class="vswitch" role="tablist" aria-label="View">
          {#each views as v, i (v.type + i)}
            <button
              type="button"
              role="tab"
              class="vtab"
              class:on={viewIndex === i}
              aria-selected={viewIndex === i}
              data-view-tab={v.type}
              onclick={() => (viewIndex = i)}
            >
              {humanize(v.type)}
            </button>
          {/each}
        </div>
      {/if}
      {#if totals.length}
        <div class="totals" data-collection-totals>
          {#each totals as t (t.key)}
            {#if t.error}
              <span class="tot tot-err" data-total-error={t.key} title={t.error}>
                <em>{t.label}</em> <strong role="status">{t.error}</strong>
              </span>
            {:else}
              <span class="tot"><em>{t.label}</em> <strong>{t.value}</strong></span>
            {/if}
          {/each}
        </div>
      {/if}
    </div>
    <div class="bar-right">
      {#if canSearch}
        <label class="search-box">
          <Icon name="search" inline />
          <input
            type="search"
            value={searchQuery}
            placeholder="Search"
            aria-label={`Search ${collection.title}`}
            oninput={(e) => onsearch?.((e.currentTarget as HTMLInputElement).value)}
          />
        </label>
      {/if}
      {#if kind?.operations.add}
        <button type="button" class="add-btn" onclick={() => onadd(kind)}>
          <Icon name="plus" inline />
          <span>New {kind.name}</span>
        </button>
      {/if}
    </div>
  </div>

  {#if activeView.type === "board" && kind && boardField}
    <HostBoardView
      {kind}
      {boardField}
      {rows}
      {secondaryText}
      {onopen}
      {onaction}
      {onmoveField}
    />
  {:else if activeView.type === "table"}
    <div class="table-wrap">
      <TableShell columns={tableColumns} {rows} {onopen}>
        {#snippet renderCell(row, col)}
          {@const val = formatFieldValue(readRowValue(row, col.key), kind?.fields[col.key])}
          <span class={col.key === headingCol ? "row-title" : "tval"}>{val}</span>
        {/snippet}
      </TableShell>
    </div>
  {:else}
    <div class="list" role="list">
      {#if !rows.length}
        <p class="empty">Nothing here yet.</p>
      {:else if groupedSections}
        {#each groupedSections as sec (sec.id)}
          <div class="grp" data-group={sec.rawKey} data-group-key={sec.id}>
            <header class="gh">
              <strong>{sec.label}</strong>
              <span class="gn">{sec.matched}</span>
            </header>
            {#each sec.rows as row (`${sec.id}:${row.id}`)}
              {@render rowCard(row)}
            {/each}
          </div>
        {/each}
      {:else}
        {#each rows as row (row.id)}
          {@render rowCard(row)}
        {/each}
      {/if}
    </div>
  {/if}
</section>

<Menu
  open={menuRow !== null}
  items={menuItems}
  label="Item actions"
  onpick={handleMenuPick}
  onclose={() => (menuRow = null)}
  trigger={menuEl}
/>

<style>
  .col-view {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
    padding: var(--s-2) var(--s-5) var(--s-5);
    gap: var(--s-3);
    box-sizing: border-box;
  }
  .bar {
    flex: none;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--s-3);
    flex-wrap: wrap;
    padding: 0 var(--s-2);
  }
  .bar-left, .bar-right {
    display: inline-flex;
    align-items: center;
    gap: var(--s-3);
    flex-wrap: wrap;
  }
  .vswitch {
    display: inline-flex;
    padding: 2px;
    border-radius: var(--r-pill);
    background: rgb(var(--ink-rgb) / 0.06);
  }
  .vtab {
    min-height: 28px;
    padding: 0 var(--s-4);
    border: 0;
    border-radius: var(--r-pill);
    background: transparent;
    color: var(--ink-2);
    font: inherit;
    font-size: var(--text-label);
    font-weight: var(--strong-weight);
    cursor: pointer;
    transition: background-color var(--dur-fast) var(--ease-out), color var(--dur-fast) var(--ease-out);
  }
  .vtab.on { background: var(--paper, #fff); color: var(--ink); box-shadow: 0 1px 2px rgb(0 0 0 / 0.1); }
  :global(html[data-scheme="dark"]) .vtab.on { background: rgb(var(--ink-rgb) / 0.16); }
  .totals { display: inline-flex; align-items: center; flex-wrap: wrap; gap: var(--s-3); font-size: var(--text-label); color: var(--ink-2); font-variant-numeric: tabular-nums; }
  .tot em { font-style: normal; color: var(--ink-3); }
  .tot strong { color: var(--ink); font-weight: var(--strong-weight); }
  .tot-err strong { color: var(--danger); }
  .search-box {
    display: inline-flex;
    align-items: center;
    gap: var(--s-2);
    min-height: 32px;
    padding: 0 var(--s-3);
    border-radius: var(--r-pill);
    background: rgb(var(--ink-rgb) / 0.06);
    color: var(--ink-2);
  }
  .search-box input {
    width: 10rem;
    border: 0;
    outline: 0;
    background: none;
    color: var(--ink);
    font: inherit;
    font-size: var(--text-label);
  }
  .add-btn {
    display: inline-flex;
    align-items: center;
    gap: var(--s-2);
    min-height: 32px;
    padding: 0 var(--s-4);
    border: 0;
    border-radius: var(--r-pill);
    background: var(--accent-soft);
    color: var(--accent);
    font: inherit;
    font-size: var(--text-label);
    font-weight: var(--strong-weight);
    cursor: pointer;
    transition: background-color var(--dur-fast) var(--ease-out), scale var(--dur-fast) var(--ease-out);
  }
  .add-btn:hover { background: color-mix(in oklab, var(--accent) 18%, transparent); }
  .add-btn:active { scale: var(--press-scale); }
  .add-btn:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }

  .table-wrap { flex: 1; min-height: 0; overflow: auto; }
  .list {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .grp { display: flex; flex-direction: column; gap: 2px; margin-bottom: var(--s-3); }
  .gh {
    display: flex;
    align-items: center;
    gap: var(--s-3);
    padding: var(--s-2) var(--s-4);
    font-size: var(--text-label);
    color: var(--ink-2);
  }
  .gh strong { font-weight: var(--strong-weight); }
  .gn {
    min-width: 18px;
    padding: 0 var(--s-2);
    border-radius: var(--r-pill);
    background: rgb(var(--ink-rgb) / 0.08);
    color: var(--ink-2);
    font-size: var(--text-label);
    font-variant-numeric: tabular-nums;
    text-align: center;
  }
  .empty {
    margin: auto;
    color: var(--ink-2);
    font-size: var(--text-ui);
    text-align: center;
  }
  /* a conversation's row is the shared one; its menu button follows it */
  .conv { display: flex; align-items: center; min-width: 0; }
  .conv :global(.irow) { flex: 1; min-width: 0; }
  .conv-more { flex: none; display: grid; opacity: 0; transition: opacity var(--dur-fast) var(--ease-out); }
  .conv:hover .conv-more, .conv:focus-within .conv-more { opacity: 1; }
  @media (hover: none) { .conv-more { opacity: 1; } }
  .row-wrap {
    position: relative;
    display: flex;
    align-items: center;
    gap: var(--s-2);
    border-radius: var(--r-select);
  }
  .row-wrap:hover { background: var(--hover); }
  .irow {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: var(--s-4);
    min-height: 48px;
    padding: var(--s-2) var(--s-4);
    border: 0;
    border-radius: var(--r-select);
    background: transparent;
    color: var(--ink);
    font: inherit;
    text-align: start;
    cursor: pointer;
    transition: background-color var(--dur-fast) var(--ease-out), scale var(--dur-fast) var(--ease-out);
  }
  .irow:active { scale: var(--press-scale); }
  .irow.sel { background: var(--accent-soft); }
  .irow:focus-visible { outline: 2px solid var(--accent); outline-offset: -2px; }
  .mid {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 2px;
  }
  .row-title {
    width: 100%;
    font-size: var(--text-ui);
    font-weight: var(--strong-weight);
    color: var(--ink);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .row-sub {
    width: 100%;
    font-size: var(--text-label);
    color: var(--ink-2);
    font-variant-numeric: tabular-nums;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .badge {
    flex: none;
    min-width: 20px;
    height: 20px;
    padding: 0 6px;
    border-radius: var(--r-pill);
    display: grid;
    place-items: center;
    background: var(--badge-bg, var(--accent-base));
    color: #fff;
    font-size: var(--text-label);
    font-weight: var(--strong-weight);
    font-variant-numeric: tabular-nums;
  }
  .primaries { flex: none; display: inline-flex; align-items: center; gap: var(--s-2); }
  .prim-btn {
    min-height: 28px;
    padding: 0 var(--s-3);
    border: 0;
    border-radius: var(--r-pill);
    background: var(--accent-soft);
    color: var(--accent);
    font: inherit;
    font-size: var(--text-label);
    font-weight: var(--strong-weight);
    cursor: pointer;
    transition: background-color var(--dur-fast) var(--ease-out), scale var(--dur-fast) var(--ease-out);
  }
  .prim-btn:hover { background: color-mix(in oklab, var(--accent) 18%, transparent); }
  .prim-btn:active { scale: var(--press-scale); }
  .more {
    flex: none;
    width: 30px;
    height: 30px;
    margin-inline-end: var(--s-2);
    border: 0;
    border-radius: 50%;
    display: grid;
    place-items: center;
    background: transparent;
    color: var(--ink-2);
    cursor: pointer;
    opacity: 0;
    transition: opacity var(--dur-fast) var(--ease-out), background-color var(--dur-fast) var(--ease-out);
  }
  .row-wrap:hover .more, .more:focus-visible { opacity: 1; }
  .more:hover { background: rgb(var(--ink-rgb) / 0.08); color: var(--ink); }
  .more:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
  @media (hover: none) { .more { opacity: 1; } }
  .tval { color: var(--ink-2); font-size: var(--text-label); }
</style>
