<script lang="ts" module>
  /** Selected quote preview held in the composer until the gesture succeeds or is cleared. */
  export interface ComposerQuote {
    anchor: string;
    author: string;
    excerpt: string;
  }
</script>

<script lang="ts">
  /**
   * Generic declaration-driven record composer with draft persistence, quote bar,
   * secondary slot filler picker, Send/Stop button, and gesture-scoped request keys.
   * Keeps the same request key and selected quote across retries of a failed send.
   */
  import { Icon, Menu, type MenuItem } from "@calternal/ui";
  import { humanize, type ResolvedComposer, type ResolvedPickerSlot } from "./format";
  import type { RowData } from "./types";

  let {
    row,
    composer,
    pickerSlot,
    quoting = $bindable<ComposerQuote | null>(null),
    runIsActive = false,
    stopDisabled = false,
    onsend,
    onstoprun,
  }: {
    row: RowData;
    composer: ResolvedComposer;
    pickerSlot: ResolvedPickerSlot | null;
    quoting?: ComposerQuote | null;
    runIsActive?: boolean;
    stopDisabled?: boolean;
    onsend: (body: string, quoteAnchor: string | undefined, selectedFiller: string | null, requestKey: string) => Promise<void>;
    onstoprun?: () => void;
  } = $props();

  const sendLabel = $derived(humanize(composer.operation.name));
  const composerLabel = $derived(composer.label || "Write");

  let selectedFiller = $state<string | null>(null);
  let pickerEl = $state<HTMLElement | null>(null);
  let pickerOpen = $state(false);
  const selectedFillerObj = $derived(
    pickerSlot?.fillers.find((f) => f.plugin === selectedFiller) ?? null,
  );
  const pickerItems = $derived<MenuItem[]>(
    pickerSlot
      ? [
          ...pickerSlot.fillers.map((f) => ({ id: f.plugin, label: f.label })),
          ...(selectedFiller ? [{ id: "__none__", label: "None" }] : []),
        ]
      : [],
  );

  let draft = $state("");
  let sending = $state(false);
  let sendError = $state("");
  // One idempotency key per send gesture; preserved across retries until the send succeeds or the gesture changes.
  let pendingGesture: { key: string; text: string; quoteAnchor?: string; filler: string | null } | null = null;

  const draftKey = $derived(
    composer.draftState ? `calternal.host.${composer.draftState}.${row.id}` : null,
  );
  let lastItemId: string | null = null;
  $effect(() => {
    const id = row.id;
    if (id === lastItemId) return;
    lastItemId = id;
    pendingGesture = null;
    if (!draftKey) {
      draft = "";
    } else {
      try {
        const stored = localStorage.getItem(draftKey);
        const stateDraft = composer.draftState ? row.state?.[composer.draftState] : undefined;
        draft = stored ?? (typeof stateDraft === "string" ? stateDraft : "");
      } catch {
        draft = "";
      }
    }
    quoting = null;
    sendError = "";
  });

  function saveDraft() {
    if (!draftKey) return;
    try {
      if (draft) localStorage.setItem(draftKey, draft);
      else localStorage.removeItem(draftKey);
    } catch {
      // ignore storage errors
    }
  }

  async function submitComposer(e: Event) {
    e.preventDefault();
    const text = draft.trim();
    if (!text || sending) return;
    sending = true;
    sendError = "";
    const savedQuote = quoting;
    const quoteAnchor = savedQuote?.anchor;
    const filler = selectedFiller;
    if (
      !pendingGesture ||
      pendingGesture.text !== text ||
      pendingGesture.quoteAnchor !== quoteAnchor ||
      pendingGesture.filler !== filler
    ) {
      pendingGesture = { key: `send-${crypto.randomUUID()}`, text, quoteAnchor, filler };
    }
    const requestKey = pendingGesture.key;
    draft = "";
    quoting = null;
    saveDraft();
    try {
      await onsend(text, quoteAnchor, filler, requestKey);
      pendingGesture = null;
    } catch (err) {
      draft = text;
      quoting = savedQuote;
      saveDraft();
      sendError = err instanceof Error ? err.message : "Could not send.";
    } finally {
      sending = false;
    }
  }
</script>

<form class="cp" onsubmit={submitComposer} aria-label="Composer">
  {#if quoting}
    <div class="q" data-composer-quote={quoting.anchor}>
      <span class="qa">{quoting.author}</span>
      <span class="qx">{quoting.excerpt}</span>
      <button
        type="button"
        class="x"
        aria-label="Remove quote"
        onclick={() => {
          quoting = null;
          pendingGesture = null;
        }}
      >
        <Icon name="close" inline />
      </button>
    </div>
  {/if}
  {#if sendError}
    <p class="cerr" role="alert">{sendError}</p>
  {/if}
  <div class="crow">
    <textarea
      rows="1"
      bind:value={draft}
      oninput={saveDraft}
      placeholder={composerLabel}
      aria-label={composerLabel}
      onkeydown={(e) => {
        if (e.key === "Enter" && !e.shiftKey) void submitComposer(e);
      }}
    ></textarea>
    {#if pickerSlot}
      {@const slotLabel = pickerSlot.label}
      <button
        type="button"
        class="slot-btn"
        class:picked={!!selectedFillerObj}
        bind:this={pickerEl}
        data-slot-picker={pickerSlot.slot.name}
        data-selected-filler={selectedFillerObj?.plugin ?? ""}
        aria-label={selectedFillerObj
          ? `${slotLabel}: ${selectedFillerObj.label}`
          : slotLabel}
        aria-expanded={pickerOpen}
        onclick={() => (pickerOpen = !pickerOpen)}
      >
        <Icon name="spark" inline />
        <span class="slot-lbl">
          {selectedFillerObj ? selectedFillerObj.label : slotLabel}
        </span>
      </button>
    {/if}
    {#if runIsActive && onstoprun}
      <button
        type="button"
        class="stop"
        disabled={stopDisabled}
        aria-label="Stop"
        onclick={onstoprun}
      >
        <Icon name="stop-round" inline />
      </button>
    {:else}
      <button
        type="submit"
        class="send"
        disabled={!draft.trim() || sending}
        aria-label={sendLabel}
      >
        <Icon name="send" inline />
      </button>
    {/if}
  </div>
</form>

{#if pickerSlot}
  <Menu
    open={pickerOpen}
    items={pickerItems}
    label={humanize(pickerSlot.slot.name)}
    onpick={(id) => {
      pickerOpen = false;
      selectedFiller = id === "__none__" ? null : id;
    }}
    onclose={() => (pickerOpen = false)}
    trigger={pickerEl}
  />
{/if}

<style>
  .cp {
    flex: none;
    display: grid;
    gap: var(--s-3);
    margin: 0 var(--s-5) var(--s-5);
    padding: var(--s-3);
    border-radius: var(--r-card);
    background: rgb(var(--ink-rgb) / 0.07);
  }
  .q {
    position: relative;
    display: grid;
    gap: 2px;
    padding: var(--s-2) var(--s-8) var(--s-2) var(--s-5);
    background: color-mix(in oklab, var(--accent) 12%, transparent);
    border-radius: 0 var(--r-select) var(--r-select) 0;
  }
  .q::before {
    content: "";
    position: absolute;
    inset-block: 0;
    left: 0;
    width: 3px;
    background: var(--accent);
  }
  .qa { font-weight: var(--strong-weight); font-size: var(--text-label); color: var(--accent); }
  .qx {
    color: var(--ink-2);
    font-size: var(--text-label);
    line-height: 1.3;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }
  .x {
    position: absolute;
    right: var(--s-2);
    top: 50%;
    translate: 0 -50%;
    width: 24px;
    height: 24px;
    border: 0;
    border-radius: 50%;
    background: transparent;
    color: var(--ink-2);
    display: grid;
    place-items: center;
    cursor: pointer;
  }
  .cerr { margin: 0 var(--s-3); color: var(--danger); font-size: var(--text-label); }
  .crow { display: flex; align-items: flex-end; gap: var(--s-3); }
  .slot-btn {
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: var(--s-2);
    min-height: 34px;
    padding: 0 var(--s-4);
    border: 0;
    border-radius: var(--r-pill);
    background: var(--hover);
    color: var(--ink-2);
    font: inherit;
    font-size: var(--text-label);
    font-weight: var(--strong-weight);
    cursor: pointer;
    transition: background-color var(--dur-fast) var(--ease-out), scale var(--dur-fast) var(--ease-out), color var(--dur-fast) var(--ease-out);
  }
  .slot-btn:hover { background: rgb(var(--ink-rgb) / 0.12); color: var(--ink); }
  .slot-btn:active { scale: var(--press-scale); }
  .slot-btn:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
  .slot-btn.picked { background: var(--accent-soft); color: var(--accent); }
  @media (max-width: 520px) {
    .slot-btn:not(.picked) { width: 34px; padding: 0; justify-content: center; }
    .slot-btn:not(.picked) .slot-lbl { display: none; }
  }
  textarea {
    flex: 1;
    min-width: 0;
    min-height: 34px;
    max-height: 8rem;
    padding: var(--s-3) var(--s-3);
    border: 0;
    outline: 0;
    resize: none;
    background: none;
    color: var(--ink);
    font: inherit;
    font-size: var(--text-ui);
    line-height: 1.35;
  }
  .send, .stop {
    flex: none;
    display: grid;
    place-items: center;
    width: 34px;
    height: 34px;
    border: 0;
    border-radius: 50%;
    cursor: pointer;
    transition: scale var(--dur-fast) var(--ease-out), opacity var(--dur-fast) var(--ease-out);
  }
  .send { background: var(--accent-base); color: #fff; }
  .stop { background: var(--danger); color: #fff; }
  .send:active, .stop:active { scale: var(--press-scale); }
  .send:disabled, .stop:disabled { opacity: 0.4; cursor: default; }
  .send:focus-visible, .stop:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
  @media (max-width: 759px) {
    .cp { margin: 0 var(--s-4) var(--s-4); }
    .send, .stop { width: 40px; height: 40px; }
    .slot-btn { min-height: 40px; padding: 0 var(--s-3); }
    .slot-lbl { max-width: 7rem; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  }
</style>
