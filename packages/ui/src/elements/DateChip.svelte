<script lang="ts">
  // The centred chip that names the day the entries under it were written.
  let { text }: { text: string } = $props();
</script>

<div class="mk"><time>{text}</time></div>

<style>
  .mk { align-self: center; flex: none; margin-block: var(--s-4) var(--s-2); color: var(--ink-2); font-size: var(--text-label); line-height: 1.25; }
  .mk time { display: inline-block; padding: var(--s-2) var(--s-5); border-radius: var(--r-pill); background: rgb(var(--ink-rgb) / 0.07); }
</style>
