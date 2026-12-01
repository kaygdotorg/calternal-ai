<script lang="ts">
  // A strip that opens and closes in place: its height gathers and it fades over `--dur-base` on `--ease-out`, reversible half way; while closed it takes no focus and is hidden from assistive tech. The caller keeps the
  // content's last value while it closes, so the strip never empties before it is gone.
  import type { Snippet } from "svelte";
  let { open, children }: { open: boolean; children: Snippet } = $props();
</script>

<div class="rv" class:open inert={!open} aria-hidden={!open}>
  <div class="in">{@render children()}</div>
</div>

<style>
  .rv { display: grid; grid-template-columns: minmax(0, 1fr); grid-template-rows: 0fr; opacity: 0; visibility: hidden; transition: grid-template-rows var(--dur-base) var(--ease-out), opacity var(--dur-base) var(--ease-out), visibility 0s linear var(--dur-base); }
  .rv.open { grid-template-rows: 1fr; opacity: 1; visibility: visible; transition: grid-template-rows var(--dur-base) var(--ease-out), opacity var(--dur-base) var(--ease-out); }
  .in { min-height: 0; min-width: 0; overflow: clip; }
</style>
