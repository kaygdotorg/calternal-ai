<script lang="ts" module>
  /** The quoted record held in the composer until the send succeeds or the quote is taken off. */
  export interface ComposerQuote {
    anchor: string;
    author: string;
    excerpt: string;
  }
</script>

<script lang="ts">
  /**
   * The state behind the Composer element for one records item: the draft (kept in this browser when the composer's binding names a draft state), the chosen agent (for one gesture: a sent message clears it, since a
   * remembered agent would decide where later text goes), the quote, and the request key that stays the same across retries of a failed send. A failed send puts the words, the quote and the choice back.
   * The agents waiting for the Owner's approval that this composer's picker could use are offered beside the installed ones. The caller keys this component by item.
   */
  import { Composer } from "@calternal/ui";
  import { reviewNeed, type PluginReview, type ReviewNeed } from "./approvals.svelte";
  import { humanize, type ResolvedComposer, type ResolvedPickerSlot } from "./format";
  import type { PluginDecl, RowData } from "./types";

  let {
    row,
    composer,
    pickerSlot,
    plugins = [],
    reviews = [],
    onreview,
    quoting = $bindable<ComposerQuote | null>(null),
    runIsActive = false,
    stopDisabled = false,
    onsend,
    onstoprun,
  }: {
    row: RowData;
    composer: ResolvedComposer;
    pickerSlot: ResolvedPickerSlot | null;
    plugins?: PluginDecl[];
    reviews?: PluginReview[];
    onreview?: (plugin: string) => void;
    quoting?: ComposerQuote | null;
    runIsActive?: boolean;
    stopDisabled?: boolean;
    onsend: (body: string, quoteAnchor: string | undefined, selectedFiller: string | null, requestKey: string) => Promise<void>;
    onstoprun?: () => void;
  } = $props();

  const HINT: Record<ReviewNeed, string> = { new: "Needs your approval", image: "Its image changed", update: "An update waits" };
  /** The waiting reviews of this picker's own agents. */
  const waiting = $derived(
    pickerSlot
      ? reviews.filter((r) => r.plugin === pickerSlot.slot.recommended || pickerSlot.fillers.some((f) => f.plugin === r.plugin))
      : [],
  );
  const agents = $derived(
    pickerSlot
      ? {
          slot: pickerSlot.slot.name,
          label: pickerSlot.label,
          // An agent whose image changed cannot start, so only its review is offered.
          options: pickerSlot.fillers
            .filter((f) => !waiting.some((r) => r.plugin === f.plugin && reviewNeed(r) === "image"))
            .map((f) => ({ id: f.plugin, label: f.label, icon: plugins.find((p) => p.id === f.plugin)?.icon })),
          reviews: waiting.map((r) => ({ id: r.plugin, label: r.name, hint: HINT[reviewNeed(r)!] })),
        }
      : undefined,
  );

  /** The stored draft: this browser's copy first, else the item's draft state. */
  function storedDraft(): string {
    if (!composer.draftState) return "";
    try {
      const stored = localStorage.getItem(`calternal.host.${composer.draftState}.${row.id}`);
      const state = row.state?.[composer.draftState];
      return stored ?? (typeof state === "string" ? state : "");
    } catch {
      return "";
    }
  }

  let draft = $state(storedDraft());
  let picked = $state<string | null>(null);
  let sending = $state(false);
  let sendError = $state("");
  // One idempotency key per send gesture; preserved across retries until the send succeeds or the gesture changes.
  let gesture: { key: string; text: string; quoteAnchor?: string; filler: string | null } | null = null;

  function saveDraft() {
    if (!composer.draftState) return;
    const key = `calternal.host.${composer.draftState}.${row.id}`;
    try {
      if (draft) localStorage.setItem(key, draft);
      else localStorage.removeItem(key);
    } catch {
      // ignore storage errors
    }
  }

  async function send() {
    const text = draft.trim();
    if (!text || sending) return;
    sending = true;
    sendError = "";
    const quote = quoting;
    const filler = picked;
    if (!gesture || gesture.text !== text || gesture.quoteAnchor !== quote?.anchor || gesture.filler !== filler) {
      gesture = { key: `send-${crypto.randomUUID()}`, text, quoteAnchor: quote?.anchor, filler };
    }
    const requestKey = gesture.key;
    draft = "";
    quoting = null;
    picked = null;
    saveDraft();
    try {
      await onsend(text, quote?.anchor, filler, requestKey);
      gesture = null;
    } catch (err) {
      draft = draft ? `${text}\n${draft}` : text;
      quoting = quoting ?? quote;
      picked = picked ?? filler;
      saveDraft();
      sendError = err instanceof Error ? err.message : "Could not send.";
    } finally {
      sending = false;
    }
  }
</script>

<Composer
  bind:value={draft}
  bind:picked
  label={composer.label || "Write"}
  sendLabel={humanize(composer.operation.name)}
  {agents}
  quote={quoting ? { id: quoting.anchor, author: quoting.author, text: quoting.excerpt } : null}
  onclearquote={() => (quoting = null)}
  error={sendError}
  busy={sending}
  running={runIsActive}
  {stopDisabled}
  onsend={send}
  onstop={onstoprun}
  {onreview}
  oninput={saveDraft}
/>
