<script lang="ts">
  // A round button floating over the conversation's end, with an optional count on its shoulder. It grows in from `--enter-scale` and fades over `--dur-base`, leaves over `--dur-fast`, and can be reversed half way; while
  // away it takes no press and is hidden from assistive tech. `label` is its accessible name.
  import type { Snippet } from "svelte";
  let { label, count = 0, shown = true, onclick, children }: { label: string; count?: number; shown?: boolean; onclick: () => void; children: Snippet } = $props();
</script>

<button type="button" class="jb" class:away={!shown} aria-label={label} aria-hidden={!shown} tabindex={shown ? 0 : -1} {onclick}>
  {@render children()}
  {#if count > 0}<span class="bd" aria-hidden="true">{count > 99 ? "99+" : count}</span>{/if}
</button>

<style>
  .jb { position: relative; display: grid; place-items: center; width: 36px; height: 36px; border-radius: 50%; background: var(--paper); color: var(--ink); box-shadow: 0 1px 2px rgb(0 0 0 / 0.14), 0 4px 14px rgb(0 0 0 / 0.12); transition: scale var(--dur-base) var(--ease-out), opacity var(--dur-base) var(--ease-out), box-shadow var(--dur-fast) var(--ease-out), visibility 0s; }
  .jb:active { scale: var(--press-scale); }
  .jb.away { opacity: 0; scale: var(--enter-scale); visibility: hidden; pointer-events: none; transition: scale var(--dur-fast) var(--ease-out), opacity var(--dur-fast) var(--ease-out), visibility 0s linear var(--dur-fast); }
  /* in the dark the button lifts off the card as a lighter disc, as the mockup draws it */
  :global(html[data-scheme="dark"]) .jb { background: #3a3a3d; }
  .jb:focus-visible { outline: 2px solid var(--accent); outline-offset: 1px; }
  @media (hover: hover) and (pointer: fine) { .jb:hover { box-shadow: 0 1px 2px rgb(0 0 0 / 0.18), 0 6px 18px rgb(0 0 0 / 0.16); } }
  .bd { position: absolute; top: -6px; right: -6px; min-width: 18px; height: 18px; padding: 0 var(--s-3); box-sizing: border-box; border-radius: var(--r-pill); display: grid; place-items: center; background: var(--badge-bg); color: #fff; font-size: var(--text-label); font-variant-numeric: tabular-nums; }
</style>
