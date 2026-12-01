<script lang="ts">
  // One entry of a conversation. Entries by one author within a run are grouped: the name and mark sit above the first (never above your own), and the corners between neighbours are tight. Your own entries sit at the end in
  // the accent tint, others at the start; an agent's carries its provider's mark and who asked. Inside the bubble: the quoted passage (a straight square-ended bar), the content (`children`), and the line at the end with
  // "edited", the state ("Sending…", "Replying…") and the time. `queued` draws an entry still being sent outlined, not faded, so its text keeps its contrast. `fresh` plays the arrival (a short rise over `--dur-base`); an
  // entry that was already there, or one that takes the place of the streamed one, arrives with no motion. `actions` gives the entry a menu: the button beside it, a right click, the menu key, and a hold on a touch screen
  // (the list arms the press; the hold takes the place of text selection there, so the menu should offer Copy). Other attributes go to the article.
  import type { Snippet } from "svelte";
  import type { HTMLAttributes } from "svelte/elements";
  import Icon from "../components/Icon.svelte";
  import Menu from "../components/Menu.svelte";
  import { pressRow, type PressBag } from "../lib/press";
  import Av from "./Av.svelte";
  import Mark from "./Mark.svelte";
  import { agentMark } from "./provider";
  import type { EntryAuthor, QuoteData } from "./types";
  let {
    author,
    own = false,
    first = true,
    last = true,
    time = "",
    edited = false,
    state: status = "",
    queued = false,
    fresh = false,
    quote,
    onquote,
    actions,
    children,
    ...rest
  }: {
    author: EntryAuthor;
    own?: boolean;
    first?: boolean;
    last?: boolean;
    time?: string;
    edited?: boolean;
    state?: string;
    queued?: boolean;
    fresh?: boolean;
    quote?: QuoteData;
    onquote?: () => void;
    actions?: Pick<PressBag, "items" | "onpick">;
    children: Snippet;
  } & Omit<HTMLAttributes<HTMLElement>, "children"> = $props();

  const name = $derived([author.name, time, author.askedBy ? `asked by ${author.askedBy}` : "", status].filter(Boolean).join(", "));
  const has = $derived(!!actions && actions.items().length > 0);
  let menu = $state(false), more = $state<HTMLElement | null>(null);
  /** Arms the press on the bubble only while the entry has something to offer. A right click on a link, or on words already selected, keeps the browser's own menu. */
  function pressable(node: HTMLElement, bag: (() => PressBag) | null) {
    let held = bag ? pressRow(node, bag) : null;
    // Read before the click can select a word by itself, as it does on a Mac.
    let selected = false;
    const before = (e: PointerEvent) => { if (e.button === 2) selected = !getSelection()?.isCollapsed; };
    const own = (e: MouseEvent) => { if (selected || (e.target as Element).closest("a")) e.stopPropagation(); selected = false; };
    node.addEventListener("pointerdown", before);
    node.addEventListener("contextmenu", own);
    return {
      update(next: (() => PressBag) | null) {
        if (next && held) held.update(next);
        else if (next) held = pressRow(node, next);
        else if (held) { held.destroy(); held = null; node.removeAttribute("data-press"); }
      },
      destroy() { held?.destroy(); node.removeEventListener("pointerdown", before); node.removeEventListener("contextmenu", own); },
    };
  }
  const bag = $derived(has ? () => ({ label: "Message actions", items: actions!.items, onpick: actions!.onpick }) : null);
</script>

<article class="e" class:own class:first class:last class:queued class:fresh class:outside={author.kind === "outside"} aria-label={name} {...rest}>
  {#if first && !own}
    <header class="eh">
      {#if author.kind === "agent"}<Mark {...agentMark(author.icon)} size="18px" />{:else}<Av name={author.name} size="18px" />{/if}
      <span class="nm">{author.name}</span>{#if author.askedBy}<span class="ask">asked by {author.askedBy}</span>{/if}
    </header>
  {/if}
  <div class="line">
    <div class="bub" use:pressable={bag}>
      {#if quote}
        {#if onquote}
          <button type="button" class="qt" data-quote onclick={onquote}><span class="qa">{quote.author}</span><span class="qx">{quote.text}</span></button>
        {:else}
          <div class="qt" data-quote><span class="qa">{quote.author}</span><span class="qx">{quote.text}</span></div>
        {/if}
      {/if}
      {@render children()}
      {#if edited || status || time}
        <span class="meta">{#if edited}<span class="ed">edited</span>{/if}{#if status}<span class="sd" data-entry-state>{status}</span>{/if}{#if time}<time>{time}</time>{/if}</span>
      {/if}
    </div>
    {#if has}
      <button type="button" class="more" bind:this={more} aria-label="Message actions" aria-haspopup="menu" onclick={() => (menu = true)}><Icon name="more" inline /></button>
    {/if}
  </div>
</article>

{#if has}
  <Menu open={menu} items={menu ? actions!.items() : []} label="Message actions" onpick={(id) => { menu = false; actions!.onpick(id); }} onclose={() => (menu = false)} trigger={more} />
{/if}

<style>
  .e { display: flex; flex-direction: column; align-items: flex-start; flex: none; gap: var(--s-1); margin-top: var(--s-1); max-width: min(82%, 38rem); min-width: 0; position: relative; }
  .e.first { margin-top: var(--s-5); }
  .e.own { align-self: flex-end; align-items: flex-end; }
  .e.fresh { animation: arrive var(--dur-base) var(--ease-out); }
  @keyframes arrive { from { opacity: 0; translate: 0 6px; } }
  .eh { display: flex; align-items: center; gap: var(--s-3); max-width: 100%; align-self: flex-start; padding: 1px var(--s-4); margin-inline-start: var(--s-2); border-radius: var(--r-pill); background: rgb(var(--tint) / 0.7); font-size: var(--text-label); line-height: 1.25; }
  .nm { font-weight: var(--strong-weight); color: var(--ink); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .ask { color: var(--ink-2); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .line { position: relative; display: flex; max-width: 100%; min-width: 0; }
  .bub { position: relative; display: flex; flex-direction: column; align-items: flex-start; gap: var(--s-3); padding: var(--s-4) var(--s-5) var(--s-2); border-radius: var(--r-card); background: rgb(var(--ink-rgb) / 0.07); min-width: 7rem; max-width: 100%; overflow: clip;
    transition: background-color var(--dur-base) var(--ease-out), outline-color var(--dur-base) var(--ease-out); outline: 1px dashed transparent; outline-offset: -1px; }
  .e:not(.own):not(.first) .bub { border-top-left-radius: var(--r-select); } .e:not(.own) .bub { border-bottom-left-radius: var(--r-select); }
  .e.own .bub { background: var(--accent-soft); } .e.own:not(.first) .bub { border-top-right-radius: var(--r-select); } .e.own:not(.last) .bub, .e.own.last .bub { border-bottom-right-radius: var(--r-select); }
  .e.queued .bub { background: rgb(var(--ink-rgb) / 0.04); outline-color: rgb(var(--ink-rgb) / 0.3); }
  .e.outside .bub { outline-color: rgb(var(--ink-rgb) / 0.2); }
  /* the quote's leading bar is a straight, square-ended strip, never a rounded border */
  .qt { position: relative; display: grid; gap: 2px; align-self: stretch; padding: var(--s-2) var(--s-4) var(--s-2) var(--s-5); border-radius: 0 var(--r-select) var(--r-select) 0; background: color-mix(in oklab, var(--accent) 12%, transparent); text-align: start; }
  .qt::before { content: ""; position: absolute; inset-block: 0; inset-inline-start: 0; width: 3px; background: var(--accent); }
  button.qt { transition: scale var(--dur-fast) var(--ease-out); } button.qt:active { scale: var(--press-scale); }
  .qa { font-weight: var(--strong-weight); font-size: var(--text-label); color: var(--ink); line-height: 1.25; }
  .qx { color: var(--ink-2); font-size: var(--text-label); line-height: 1.3; overflow-wrap: anywhere; display: -webkit-box; -webkit-line-clamp: 3; line-clamp: 3; -webkit-box-orient: vertical; overflow: hidden; }
  /* the last line sits close under the content, at the end of the bubble: from the content to the bubble's edge is `--s-6` plus `--s-2` whatever the type size. It is in the flow, so a bubble is never narrower than it */
  .meta { align-self: flex-end; display: inline-flex; align-items: baseline; gap: var(--s-3); margin-top: calc(var(--s-6) - var(--s-3) - 1.25em); color: var(--ink-2); font-size: var(--text-label); line-height: 1.25; font-variant-numeric: tabular-nums; white-space: nowrap; }
  .ed, .sd { font-style: italic; }
  .more { position: absolute; top: 50%; translate: 0 -50%; inset-inline-start: calc(100% + var(--s-2)); display: grid; place-items: center; width: 28px; height: 28px; border-radius: 50%; color: var(--ink-2); opacity: 0; transition: opacity var(--dur-fast) var(--ease-out), background-color var(--dur-fast) var(--ease-out), scale var(--dur-fast) var(--ease-out); }
  .e.own .more { inset-inline-start: auto; inset-inline-end: calc(100% + var(--s-2)); }
  .e:hover .more, .more:focus-visible, .more[aria-expanded="true"] { opacity: 1; }
  .more:active { scale: var(--press-scale); }
  .more:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
  @media (hover: hover) and (pointer: fine) { .more:hover { background: var(--hover); color: var(--ink); } }
  /* on a touch screen the menu opens from a hold on the bubble */
  @media (hover: none) { .more { display: none; } }
</style>
