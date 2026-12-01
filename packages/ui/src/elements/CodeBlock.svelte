<script lang="ts">
  // A block of code inside an entry. It scrolls sideways, never wraps, and fades on the side where there is more. Code is never spell-checked, translated or underlined.
  import { scrollCue } from "../lib/scroll-cue";
  let { code, lang = "" }: { code: string; lang?: string } = $props();
</script>

<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<pre class="c" use:scrollCue={"x"} tabindex="0" spellcheck="false" translate="no" aria-label={lang ? `Code, ${lang}` : "Code"}><code>{code}</code></pre>

<style>
  .c { margin: 0; align-self: flex-start; max-width: 100%; min-width: 0; box-sizing: border-box; padding: var(--s-4) var(--s-5); border-radius: var(--r-select); background: rgb(var(--ink-rgb) / 0.08); overflow-x: auto; overscroll-behavior-x: contain; touch-action: pan-x pan-y; font-size: var(--text-label); line-height: 1.45; text-decoration: none; }
  .c code { font-family: var(--font-mono); }
  .c:global([data-more-end]) { -webkit-mask-image: linear-gradient(to right, #000 calc(100% - var(--s-8)), transparent); mask-image: linear-gradient(to right, #000 calc(100% - var(--s-8)), transparent); }
  .c:global([data-more-start]) { -webkit-mask-image: linear-gradient(to left, #000 calc(100% - var(--s-8)), transparent); mask-image: linear-gradient(to left, #000 calc(100% - var(--s-8)), transparent); }
  .c:global([data-more-start][data-more-end]) { -webkit-mask-image: linear-gradient(to right, transparent, #000 var(--s-8), #000 calc(100% - var(--s-8)), transparent); mask-image: linear-gradient(to right, transparent, #000 var(--s-8), #000 calc(100% - var(--s-8)), transparent); }
</style>
