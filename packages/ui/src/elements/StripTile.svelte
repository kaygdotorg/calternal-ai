<script lang="ts">
  // A tile of a pinned strip: a round picture with the unread count on its shoulder, ringed in the accent while its conversation is open. `label` is its accessible name. With `round` off the content is drawn as it is
  // (a page or a square tile that carries its own caption).
  import type { Snippet } from "svelte";
  let { label, selected = false, count, countLabel, round = true, kind, item, onclick, children }: { label: string; selected?: boolean; count?: number; countLabel?: string; round?: boolean; kind?: string; item?: string; onclick?: () => void; children: Snippet } = $props();
</script>

<button type="button" class="tile" class:sel={selected} aria-label={count ? `${label}, ${count} ${countLabel ?? "unread"}` : label} aria-current={selected ? "true" : undefined} data-kind={kind} data-item={item} {onclick}>
  {#if round}<span class="av">{@render children()}{#if count}<span class="badge" aria-hidden="true">{count}</span>{/if}</span>
  {:else}{@render children()}{/if}
</button>

<style>
  .tile { flex: none; display: grid; justify-items: center; align-content: start; gap: var(--s-2); width: 56px; border-radius: var(--r-menu); color: var(--ink); transition: scale var(--dur-fast) var(--ease-out); } .tile:active { scale: var(--press-scale); }
  .tile:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
  .tile.sel .av { box-shadow: 0 0 0 2px var(--accent); border-radius: 50%; }
  .av { position: relative; display: inline-grid; padding: 2px; border-radius: 50%; }
  .badge { position: absolute; top: -2px; right: -2px; min-width: 18px; height: 18px; padding: 0 var(--s-3); box-sizing: border-box; border-radius: var(--r-pill); background: var(--badge-bg); color: #fff; font-size: var(--text-label); display: grid; place-items: center; }
</style>
