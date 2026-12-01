<script lang="ts">
  // The words of an entry: the Markdown subset of lib/markdown.ts, keeping the writer's line ends, with inline code and code blocks. Nothing in a message can inject markup, and nothing in a message makes the browser
  // fetch anything: a picture is drawn as a link. `caret` marks the end of a text that is still being written. `mentions` are names to pick out where the text says "@name". A text that only grew is parsed from its last
  // finished block (`parseMore`), so a streaming reply costs its last block per update.
  import { parseMore, type Inline, type Parsed } from "../lib/markdown";
  import CodeBlock from "./CodeBlock.svelte";
  let { text, caret = false, mentions = [] }: { text: string; caret?: boolean; mentions?: string[] } = $props();
  let kept: Parsed | undefined;
  const blocks = $derived((kept = parseMore(kept, text, { breaks: true })).blocks);
  /** Splits plain words around the named mentions. */
  function split(v: string): { v: string; at: boolean }[] {
    if (!mentions.length) return [{ v, at: false }];
    const names = mentions.map((n) => `@${n}`);
    const pattern = new RegExp(`(${names.map((n) => n.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).join("|")})`);
    return v.split(pattern).map((part) => ({ v: part, at: names.includes(part) }));
  }
</script>

{#snippet inline(xs: Inline[])}{#each xs as x, i (i)}{#if x.t === "text"}{#each split(x.v) as s, k (k)}{#if s.at}<span class="mn">{s.v}</span>{:else}{s.v}{/if}{/each}{:else if x.t === "code"}<code class="ic" spellcheck="false" translate="no">{x.v}</code>{:else if x.t === "b"}<strong>{x.v}</strong>{:else if x.t === "i"}<em>{x.v}</em>{:else}<a href={x.href} target="_blank" rel="noopener noreferrer">{x.v}</a>{/if}{/each}{/snippet}

<div class="md selectable" data-entry-text>
  {#each blocks as b, i (i)}
    {@const end = caret && i === blocks.length - 1}
    {#if b.t === "p"}<p class="t">{@render inline(b.v)}{#if end}<span class="caret" aria-hidden="true"></span>{/if}</p>
    {:else if b.t === "h"}<p class="t h" role="heading" aria-level="3">{@render inline(b.v)}</p>
    {:else if b.t === "ul"}<ul>{#each b.v as li, k (k)}<li>{@render inline(li)}</li>{/each}</ul>
    {:else if b.t === "ol"}<ol>{#each b.v as li, k (k)}<li>{@render inline(li)}</li>{/each}</ol>
    {:else if b.t === "img"}<p class="t"><a href={b.src.startsWith("http") ? b.src : undefined} target="_blank" rel="noopener noreferrer">{b.alt || "Picture"}</a></p>
    {:else}<CodeBlock code={b.v} lang={b.lang} />{/if}
  {/each}
  {#if caret && blocks.at(-1)?.t !== "p"}<span class="caret" aria-hidden="true"></span>{/if}
</div>

<style>
  .md { display: flex; flex-direction: column; align-items: flex-start; gap: var(--s-3); max-width: 100%; min-width: 0; font-family: var(--font-chat, var(--font-ui)); font-size: var(--text-ui); line-height: 1.45; overflow-wrap: anywhere; }
  .t { margin: 0; white-space: pre-wrap; max-width: 100%; }
  .h { font-weight: var(--strong-weight); }
  ul, ol { display: grid; gap: var(--s-1); margin: 0; padding-inline-start: var(--s-7); max-width: 100%; }
  ul { list-style: disc; } ol { list-style: decimal; }
  li::marker { color: var(--ink-3); }
  .ic { font-family: var(--font-mono); font-size: var(--text-label); padding: 0 var(--s-1); border-radius: var(--r-select); background: rgb(var(--ink-rgb) / 0.08); }
  .mn { color: var(--ink); font-weight: var(--strong-weight); background: color-mix(in oklab, var(--accent-base) 16%, transparent); border-radius: var(--r-select); padding: 0 var(--s-2); }
  strong { font-weight: var(--strong-weight); }
  a { color: var(--accent); text-decoration: underline; text-underline-offset: 2px; }
  .caret { display: inline-block; width: 0.5em; height: 1.05em; margin-left: 2px; vertical-align: -0.15em; border-radius: 2px; background: var(--accent); animation: blink 1s steps(2, start) infinite; }
  @keyframes blink { to { visibility: hidden; } }
  @media (prefers-reduced-motion: reduce) { .caret { animation: none; } }
</style>
