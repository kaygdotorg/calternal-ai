<script lang="ts">
  /**
   * Generic declaration-driven board view built on `@calternal/canvas-shell`'s `BoardShell`.
   * Keeps empty values distinct from `No`/`false`, renders primary actions using their declared
   * labels, and routes lane moves through declared operations or allowed field changes.
   * Zero hardcoded app, kind, or field names.
   */
  import { BoardShell, type BoardColumn } from "@calternal/canvas-shell";
  import {
    boardLanes,
    canDirectChangeField,
    itemPrimaryActions,
    readRowValue,
    resolveBoardMoveOperation,
    rowTitle,
    type BoardLane,
    type DerivedAction,
  } from "./format";
  import type { KindDecl, RowData } from "./types";

  let {
    kind,
    boardField,
    rows,
    secondaryText,
    onopen,
    onaction,
    onmoveField,
  }: {
    kind: KindDecl;
    boardField: string;
    rows: RowData[];
    secondaryText: (row: RowData) => string;
    onopen: (row: RowData) => void;
    onaction: (row: RowData, action: DerivedAction) => void;
    onmoveField?: (row: RowData, field: string, value: string | boolean | null) => void;
  } = $props();

  const EMPTY_LANE_ID = "__empty__";

  const baseLanes = $derived(boardLanes(kind, boardField));

  const emptyRows = $derived(
    rows.filter((r) => {
      const v = readRowValue(r, boardField);
      return v === null || v === undefined || v === "";
    }),
  );

  const lanes = $derived<BoardLane[]>(
    emptyRows.length
      ? [{ id: EMPTY_LANE_ID, label: "Unset", value: null }, ...baseLanes]
      : baseLanes,
  );

  const boardColumns = $derived<BoardColumn<RowData>[]>(
    lanes.map((lane) => ({
      id: lane.id,
      label: lane.label,
      items:
        lane.id === EMPTY_LANE_ID
          ? emptyRows
          : rows.filter((r) => {
              const v = readRowValue(r, boardField);
              if (v === null || v === undefined || v === "") return false;
              return v === lane.value;
            }),
    })),
  );

  const canDrag = $derived.by(() => {
    if (!onmoveField || !boardField) return false;
    if (canDirectChangeField(kind, boardField)) return true;
    return rows.some((r) => lanes.some((l) => resolveBoardMoveOperation(r, kind, boardField, l.value) !== null));
  });

  function handleBoardMove(row: RowData, toColId: string) {
    if (!onmoveField || !boardField) return;
    const lane = lanes.find((l) => l.id === toColId);
    if (!lane) return;
    onmoveField(row, boardField, lane.value);
  }
</script>

{#if boardColumns.length}
  <div class="board-wrap">
    <BoardShell
      columns={boardColumns}
      emptyText="None"
      {canDrag}
      onmove={handleBoardMove}
    >
      {#snippet renderCard(row, quiet)}
        {@const title = rowTitle(row, kind)}
        {@const sub = secondaryText(row)}
        {@const primaries = itemPrimaryActions(row, kind)}
        <div class="bcard" data-row={row.id}>
          <button
            type="button"
            class="bcard-main"
            onclick={() => { if (!quiet) onopen(row); }}
          >
            <strong class="btitle">{title}</strong>
            {#if sub}<span class="bsub">{sub}</span>{/if}
          </button>
          {#if primaries.length}
            <div class="bacts">
              {#each primaries as act (act.id)}
                <button
                  type="button"
                  class="prim-btn"
                  data-primary-op={act.operation.name}
                  onclick={(e) => { e.stopPropagation(); onaction(row, act); }}
                >
                  {act.label}
                </button>
              {/each}
            </div>
          {/if}
        </div>
      {/snippet}
    </BoardShell>
  </div>
{/if}

<style>
  .board-wrap { flex: 1; min-height: 0; }
  .bcard {
    display: grid;
    gap: var(--s-2);
    padding: var(--s-4);
    border-radius: var(--r-menu);
    background: var(--paper, #fff);
    box-shadow: 0 1px 2px rgb(0 0 0 / 0.08);
  }
  :global(html[data-scheme="dark"]) .bcard { background: rgb(var(--tint) / 0.9); }
  .bcard-main {
    display: grid;
    gap: var(--s-1);
    text-align: start;
    color: var(--ink);
    cursor: pointer;
  }
  .btitle { font-size: var(--text-ui); font-weight: var(--strong-weight); overflow-wrap: anywhere; }
  .bsub { font-size: var(--text-label); color: var(--ink-2); }
  .bacts { display: flex; flex-wrap: wrap; gap: var(--s-2); }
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
  .prim-btn:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
</style>
