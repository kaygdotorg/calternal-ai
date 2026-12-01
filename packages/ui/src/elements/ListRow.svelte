<script lang="ts">
  // A row of a list of conversations (or of anything else drawn in one line): a mark in the leading slot, the title, then what trails it: the time, a total and the unread count (quiet when the conversation is muted).
  // `sub` is a second text: beside the title (`inline`) or under it in a two-line row. `trailing` replaces the trailing content; `aside` adds a control after the row. The leading slot and the touch height come from the
  // shell's rows.css, so every title starts at one edge.
  import type { Snippet } from "svelte";
  let {
    title,
    sub,
    inline = false,
    two = false,
    big = false,
    selected = false,
    strong = false,
    time,
    total,
    count,
    countLabel,
    quiet = false,
    lead,
    trailing,
    aside,
    kind,
    item,
    onclick,
    oncontextmenu,
  }: {
    title: string;
    sub?: string;
    inline?: boolean;
    two?: boolean;
    big?: boolean;
    selected?: boolean;
    strong?: boolean;
    time?: string;
    total?: string;
    count?: number;
    /** Says what the count counts, for assistive tech. */
    countLabel?: string;
    quiet?: boolean;
    lead: Snippet;
    trailing?: Snippet;
    aside?: Snippet;
    kind?: string;
    item?: string;
    onclick?: (e: MouseEvent) => void;
    oncontextmenu?: (e: MouseEvent) => void;
  } = $props();
</script>

<span class="irow" class:big class:two class:sel={selected} data-kind={kind} data-item={item}>
  <button type="button" class="ib" aria-current={selected ? "true" : undefined} {onclick} {oncontextmenu}>
    <span class="lead">{@render lead()}</span>
    <span class="txt"><span class="t" class:b={strong} {title}>{title}</span>{#if sub && inline}<span class="s1" title={sub}>{sub}</span>{/if}{#if sub && two}<span class="s">{sub}</span>{/if}</span>
    <span class="tr">
      {#if trailing}{@render trailing()}
      {:else}{#if time}<span class="tm">{time}</span>{/if}{#if total}<span class="tm">{total}</span>{/if}{#if count}<span class="cn" class:q={quiet} aria-label={countLabel ? `${count} ${countLabel}` : undefined}>{count}</span>{/if}{/if}
    </span>
  </button>
  {@render aside?.()}
</span>

<style>
  button { text-align: start; color: var(--ink); }
  .irow { position: relative; display: flex; align-items: center; width: 100%; border-radius: var(--r-select); transition: background-color var(--dur-fast) var(--ease-out); }
  .ib { flex: 1; min-width: 0; max-width: 100%; display: flex; align-items: center; gap: var(--s-4); min-height: var(--row-h); padding: 0 var(--s-5); border-radius: var(--r-select); font-size: var(--text-ui); line-height: 1.25; transition: scale var(--dur-fast) var(--ease-out); }
  .irow.two .ib { min-height: var(--row-h-settings); } .ib:active { scale: var(--press-scale); }
  @media (hover: hover) and (pointer: fine) { .irow:not(.sel):hover { background: var(--hover); } }
  .irow.sel { background: var(--accent-soft); }
  .ib:focus-visible { outline: 2px solid var(--accent); outline-offset: -2px; }
  .lead { flex: none; display: grid; place-items: center; width: 22px; }
  .txt { flex: 1; min-width: 0; display: flex; align-items: baseline; gap: var(--s-3); } .irow.two .txt { display: grid; gap: 0; } .t, .s1, .s { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; } .t { flex: 0 1 auto; font-weight: var(--ui-weight); } .t.b { font-weight: var(--strong-weight); } .s1, .s { color: var(--ink-3); font-size: var(--text-label); font-weight: var(--ui-weight); } .s1 { flex: 1 1 0; min-width: 0; }
  .tr { flex: none; display: inline-flex; align-items: center; gap: var(--s-3); } .tm { flex: none; white-space: nowrap; color: var(--ink-3); font-size: var(--text-label); font-variant-numeric: tabular-nums; }
  .cn { min-width: 20px; height: 20px; padding: 0 var(--s-3); box-sizing: border-box; border-radius: var(--r-select); display: inline-grid; place-items: center; font-size: var(--text-label); font-weight: var(--strong-weight); font-variant-numeric: tabular-nums; background: var(--badge-bg); color: #fff; } .cn.q { background: rgb(var(--ink-rgb) / 0.22); color: var(--ink); }
</style>
