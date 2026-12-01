<script lang="ts">
  // The composer at the foot of a conversation: a text field, "Ask an agent" with the installed agents (and, for the space's Owner, those waiting for approval, which `onreview` opens), and the one round button. The field grows with its text up to 8 rem. Return sends where there is a hardware
  // keyboard (Shift+Return starts a line); on a touch screen Return starts a line and the button sends. A chosen agent is named on a line above the field, with a control to take it off; the quoted passage sits there too.
  // While a run is going and there is nothing that may be sent (the field is empty, or an agent is chosen, which would start a second run) the round button is Stop: the same circle turned to the ink with a solid rounded
  // square, the two glyphs crossing over `--dur-fast`. The element holds no request state: the caller gives `busy` while a send is under way and decides what a send does.
  import { tick, type Snippet } from "svelte";
  import Icon from "../components/Icon.svelte";
  import Menu, { type MenuItem } from "../components/Menu.svelte";
  import { ICONS, type IconName } from "../icons";
  import { textField } from "../lib/textfield";
  import Mark from "./Mark.svelte";
  import Reveal from "./Reveal.svelte";
  import { agentMark } from "./provider";
  import type { AgentOption, AgentReview, QuoteData } from "./types";
  let {
    value = $bindable(""),
    picked = $bindable<string | null>(null),
    label,
    sendLabel = "Send",
    agents,
    quote,
    onclearquote,
    error = "",
    busy = false,
    running = false,
    stopDisabled = false,
    onsend,
    onstop,
    onreview,
    oninput,
    leading,
  }: {
    value?: string;
    picked?: string | null;
    label: string;
    sendLabel?: string;
    /** The agents that can be asked, and those waiting for approval; `slot` is the stable name of the choice. */
    agents?: { slot: string; label: string; options: AgentOption[]; reviews?: AgentReview[] };
    quote?: (QuoteData & { id: string }) | null;
    onclearquote?: () => void;
    error?: string;
    busy?: boolean;
    running?: boolean;
    stopDisabled?: boolean;
    onsend: () => void;
    onstop?: () => void;
    onreview?: (id: string) => void;
    oninput?: () => void;
    leading?: Snippet;
  } = $props();

  const chosen = $derived(agents?.options.find((o) => o.id === picked) ?? null);
  const sendable = $derived(!!value.trim() && !busy && !(running && !!chosen));
  const stops = $derived(running && !!onstop && !sendable);
  // What the closing strips still show.
  let lastAgent = $state<AgentOption | null>(null), lastQuote = $state<(QuoteData & { id: string }) | null>(null);
  $effect.pre(() => { if (chosen) lastAgent = chosen; if (quote) lastQuote = quote; });
  const REVIEW = "review:";
  const items = $derived<MenuItem[]>([
    ...(agents?.options ?? []).map((o) => ({ id: o.id, label: o.label, icon: o.icon && o.icon in ICONS ? (o.icon as IconName) : undefined })),
    ...(agents?.reviews ?? []).map((r) => ({ id: `${REVIEW}${r.id}`, label: `Review ${r.label}`, sub: r.hint, icon: "shield" as const })),
  ]);
  function pick(id: string) {
    askOpen = false;
    if (id.startsWith(REVIEW)) return onreview?.(id.slice(REVIEW.length));
    picked = id;
    field?.focus();
  }
  let askOpen = $state(false), askEl = $state<HTMLElement | null>(null), field = $state<HTMLTextAreaElement>();

  /** Fits the field's height to its text. */
  function fit() {
    if (!field) return;
    field.style.height = "auto";
    field.style.height = `${field.scrollHeight}px`;
  }
  $effect(() => { void value; void tick().then(fit); });
  function watch(node: HTMLTextAreaElement) {
    let width = node.clientWidth;
    const ro = new ResizeObserver(() => { if (node.clientWidth !== width) { width = node.clientWidth; fit(); } });
    ro.observe(node);
    return { destroy: () => ro.disconnect() };
  }
  function submit(e: Event) {
    e.preventDefault();
    if (sendable) onsend();
  }
  function key(e: KeyboardEvent) {
    if (e.key !== "Enter" || e.shiftKey || e.isComposing || matchMedia("(pointer: coarse)").matches) return;
    submit(e);
  }
</script>

<form class="compose" onsubmit={submit} aria-label="Composer">
  <Reveal open={!!chosen}>
    {#if lastAgent}
      <div class="who" data-asking={chosen?.id ?? ""}><Mark {...agentMark(lastAgent.icon)} size="18px" /><span class="wl">Ask {lastAgent.label}</span><button type="button" class="x" aria-label="Do not ask an agent" onclick={() => { picked = null; field?.focus(); }}><Icon name="close" inline /></button></div>
    {/if}
  </Reveal>
  <Reveal open={!!quote}>
    {#if lastQuote}
      <div class="q" data-composer-quote={quote?.id}><span class="qa">{lastQuote.author}</span><span class="qx">{lastQuote.text}</span><button type="button" class="x" aria-label="Remove quote" onclick={() => { onclearquote?.(); field?.focus(); }}><Icon name="close" inline /></button></div>
    {/if}
  </Reveal>
  {#if error}<p class="cerr" role="alert">{error}</p>{/if}
  <div class="row">
    {@render leading?.()}
    <textarea bind:this={field} rows="1" bind:value use:textField use:watch placeholder={label} aria-label={label} {oninput} onkeydown={key}></textarea>
    {#if agents && items.length}
      <button type="button" class="ask-b" bind:this={askEl} aria-haspopup="menu" aria-expanded={askOpen} aria-label={agents.label} data-slot-picker={agents.slot} data-selected-filler={chosen?.id ?? ""} onclick={() => (askOpen = !askOpen)}><Icon name="spark" inline /><span class="lbl">{agents.label}</span></button>
    {/if}
    <button type={stops ? "button" : "submit"} class="send" class:stop={stops} disabled={stops ? stopDisabled : !sendable} aria-label={stops ? "Stop" : sendLabel} onclick={stops ? (e) => { e.preventDefault(); onstop?.(); } : undefined}>
      <span class="g go" aria-hidden="true"><Icon name="send" inline /></span>
      <span class="g halt" aria-hidden="true"><Icon name="stop-round" solid inline /></span>
    </button>
  </div>
  {#if agents}
    <Menu open={askOpen} {items} label={agents.label} onpick={pick} onclose={() => (askOpen = false)} trigger={askEl} />
  {/if}
</form>

<style>
  /* not `.cp`: the shell has a global rule of that name */
  .compose { flex: none; display: flex; flex-direction: column; margin: 0 var(--s-5) var(--chat-foot, var(--s-5)); padding: var(--s-3); border-radius: var(--r-card); background: rgb(var(--ink-rgb) / 0.07); }
  .row { display: flex; align-items: flex-end; gap: var(--s-3); }
  textarea { flex: 1 1 0; width: 0; min-width: 0; height: 34px; min-height: 34px; max-height: 8rem; padding: var(--s-4) var(--s-3); border: 0; outline: 0; resize: none; background: none; color: var(--ink); font: inherit; font-size: var(--text-ui); line-height: 1.3; }
  .ask-b { display: inline-flex; flex: none; align-items: center; justify-content: center; gap: var(--s-3); min-height: 34px; padding: 0 var(--s-5); border-radius: var(--r-pill); background: var(--hover); font-size: var(--text-label); transition: background-color var(--dur-fast) var(--ease-out), scale var(--dur-fast) var(--ease-out); }
  .ask-b:active { scale: var(--press-scale); }
  .send { position: relative; flex: none; display: grid; place-items: center; width: 34px; height: 34px; border-radius: 50%; background: var(--badge-bg); color: #fff; transition: scale var(--dur-fast) var(--ease-out), opacity var(--dur-fast) var(--ease-out), background-color var(--dur-fast) var(--ease-out), color var(--dur-fast) var(--ease-out); }
  .send:active:not(:disabled) { scale: var(--press-scale); }
  .send:disabled { opacity: 0.4; }
  .send.stop { background: var(--ink); color: var(--paper); }
  .g { grid-area: 1 / 1; display: grid; transition: opacity var(--dur-fast) var(--ease-out), scale var(--dur-fast) var(--ease-out); }
  .halt, .stop .go { opacity: 0; scale: var(--enter-scale); }
  .stop .halt { opacity: 1; scale: 1; }
  .ask-b:focus-visible, .send:focus-visible, .x:focus-visible { outline: 2px solid var(--accent); outline-offset: 1px; }
  @media (hover: hover) and (pointer: fine) { .ask-b:hover { background: rgb(var(--ink-rgb) / 0.12); } .x:hover { background: var(--hover); color: var(--ink); } }
  .who { display: flex; align-items: center; gap: var(--s-3); padding: 0 var(--s-3) var(--s-3); font-size: var(--text-label); color: var(--ink-2); }
  .wl { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .x { display: grid; flex: none; place-items: center; width: 22px; height: 22px; border-radius: 50%; color: var(--ink-2); transition: background-color var(--dur-fast) var(--ease-out), scale var(--dur-fast) var(--ease-out); }
  .x:active { scale: var(--press-scale); }
  /* the quoted passage, with the same straight bar as in the conversation */
  .q { position: relative; display: grid; gap: 2px; margin-bottom: var(--s-3); padding: var(--s-2) calc(var(--s-4) + 28px) var(--s-2) var(--s-5); border-radius: 0 var(--r-select) var(--r-select) 0; background: color-mix(in oklab, var(--accent) 12%, transparent); }
  .q::before { content: ""; position: absolute; inset-block: 0; inset-inline-start: 0; width: 3px; background: var(--accent); }
  .q .x { position: absolute; inset-inline-end: var(--s-2); top: 50%; translate: 0 -50%; }
  .qa { font-weight: var(--strong-weight); font-size: var(--text-label); line-height: 1.25; }
  .qx { color: var(--ink-2); font-size: var(--text-label); line-height: 1.3; overflow-wrap: anywhere; display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; }
  .cerr { margin: 0 var(--s-3) var(--s-3); color: var(--danger); font-size: var(--text-label); }
  @media (max-width: 719px) { .lbl { display: none; } .ask-b { padding: 0; width: 34px; } .compose { margin: 0 var(--s-4) var(--chat-foot, var(--s-4)); } }
  @media (hover: none) { .ask-b, .send { min-width: 44px; min-height: 44px; } .x { width: 44px; height: 44px; } textarea { min-height: 44px; } }
</style>
