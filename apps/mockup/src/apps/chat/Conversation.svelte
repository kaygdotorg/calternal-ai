<script lang="ts">
  // The Chat conversation view, as built for the Chat interface and drawn here from fixtures only (nothing is sent). It shows: a date chip; entries grouped by author within five minutes (one name above a run; your own to the end in the accent tint, others to the
  // start); an agent entry with its provider's mark and "asked by"; a quote with a straight square-ended bar; "3 unread messages" where reading resumes (the view opens there); inline code and a code block; an attachment chip; the edited mark and the sending
  // state (dimmed, "Sending…"); the jump buttons (to the latest with the unread count, and to the next mention); and the composer (a text field, Attach, "Ask an agent" with the installed providers, Send). Scroll anchoring, read marking and the host's live
  // exchange are the real renderer's; here the unread line, the jump counters and the buttons are drawn and work on the fixture.
  import { Composer, DateChip, Entry, Icon, IconButton, JumpButton, MessageText, Transcript } from "@calternal/ui";
  import type { Item } from "../../data/collections";
  let { item }: { item?: Item } = $props();
  type Prov = "claude" | "codex";
  interface Msg { id: string; kind: "msg"; who: string; own?: boolean; agent?: Prov; asked?: string; t: string; text?: string; quote?: { who: string; text: string }; code?: string; file?: string; edited?: boolean; sending?: boolean; mention?: boolean }
  type Row = { id: string; kind: "date"; text: string } | { id: string; kind: "unread"; n: number } | Msg;
  /** The agent that answers in this thread: the thread's own provider (a Claude thread is answered by Claude). */
  const A: Prov = $derived(item?.provider === "claude" ? "claude" : "codex"), AN = $derived(A === "claude" ? "Claude" : "Codex");
  const rows: Row[] = $derived([
    { id: "d1", kind: "date", text: "Thursday 19 November" },
    { id: "m1", kind: "msg", who: "Ivo Novak", t: "09:02", text: "Morning! Did the dependency audit finish overnight?" },
    { id: "m2", kind: "msg", who: "Ivo Novak", t: "09:03", text: "I would like to ship the update today if it is clean." },
    { id: "m3", kind: "msg", own: true, who: "You", t: "09:10", text: "It finished at 6. Three advisories, all in dev dependencies, none reachable from the app." },
    { id: "m4", kind: "msg", who: "Hana Sato", t: "09:12", text: "Can someone summarise them for the release notes?" },
    { id: "m5", kind: "msg", own: true, who: "You", t: "09:14", text: `On it: I will ask ${AN} to write them up and check \`npm audit\` again.`, quote: { who: "Hana Sato", text: "Can someone summarise them for the release notes?" } },
    { id: "u", kind: "unread", n: 3 },
    { id: "m6", kind: "msg", agent: A, who: AN, asked: "Ada", t: "09:16", text: "All three are in `eslint-plugin-x` and its test helpers. The fixed version is 4.1.2:", code: "npm install --save-dev eslint-plugin-x@4.1.2\nnpm audit --omit=dev   # found 0 vulnerabilities", file: "audit-2026-11-19.txt · 18 KB" },
    { id: "m7", kind: "msg", who: "Hana Sato", t: "09:20", text: "Great, thank you @Ada. That goes straight into the notes.", mention: true, edited: true },
    { id: "m8", kind: "msg", own: true, who: "You", t: "09:24", text: "Merging the fix now.", sending: true },
  ]);
  const title = $derived(item?.title ?? "Dependency audit");
  const group = (i: number) => { const r = rows[i] as Msg, p = rows[i - 1] as Msg | undefined; const first = !(p && p.kind === "msg" && p.who === r.who && !!p.own === !!r.own); const n = rows[i + 1] as Msg | undefined; const last = !(n && n.kind === "msg" && n.who === r.who && !!n.own === !!r.own); return { first, last }; };
  // The conversation, its entries and the composer are the kit's elements (packages/ui/src/elements, docs/ui-elements.md), the same ones the real client draws with; what only the mockup shows (the unread line, the
  // mention jump, an attachment chip, Attach) is passed into them or drawn here.
  let transcript = $state<ReturnType<typeof Transcript>>(), atEnd = $state(false), draft = $state(""), picked = $state<string | null>(null), mentionAt = $state(0);
  const unread = 3, mentions = $derived(rows.filter((r) => r.kind === "msg" && (r as Msg).mention));
  const toMention = () => { const m = mentions[mentionAt % mentions.length]; mentionAt++; transcript?.reveal(`[data-msg="${m!.id}"]`); };
  const agents = { slot: "agent", label: "Ask an agent", options: [{ id: "claude", label: "Claude", icon: "claude" }, { id: "codex", label: "Codex", icon: "codex" }] };
  /** A fixture message's words and code as one Markdown text. */
  const body = (r: Msg) => [r.text, r.code ? "```\n" + r.code + "\n```" : ""].filter(Boolean).join("\n\n");
  const send = () => { draft = ""; picked = null; };
</script>

<section class="cv" data-chat-page aria-label={title}>
  <Transcript bind:this={transcript} bind:atEnd unseen={unread} startAt="[data-unread]">
    {#each rows as r, i (r.id)}
      {#if r.kind === "date"}<DateChip text={r.text} />
      {:else if r.kind === "unread"}<div class="un" data-unread role="separator"><span>{r.n} unread messages</span></div>
      {:else}
        {@const g = group(i)}
        <Entry author={{ kind: r.agent ? "agent" : "person", name: r.who, icon: r.agent, askedBy: r.asked }} own={r.own} first={g.first} last={g.last} time={r.t} edited={r.edited} queued={r.sending} state={r.sending ? "Sending…" : ""} quote={r.quote && { author: r.quote.who, text: r.quote.text }} data-msg={r.id}>
          {#if body(r)}<MessageText text={body(r)} mentions={r.mention ? ["Ada"] : []} />{/if}
          {#if r.file}<div class="att" role="group" aria-label={r.file}><Icon name="paperclip" inline /><span>{r.file}</span></div>{/if}
        </Entry>
      {/if}
    {/each}
    {#snippet jumps()}
      {#if mentions.length}<JumpButton label="Next mention" count={mentions.length} onclick={toMention}><span class="at">@</span></JumpButton>{/if}
    {/snippet}
  </Transcript>
  <Composer bind:value={draft} bind:picked label="Message" {agents} onsend={send}>
    {#snippet leading()}<IconButton icon="paperclip" label="Attach" onclick={() => {}} />{/snippet}
  </Composer>
</section>

<style>
  .cv { --chat-end: calc(2 * 36px + 2 * var(--s-3) + 12px); /* room for both jump buttons (36 each), their gap and offset, and the count badge that overhangs the top */ position: relative; display: flex; flex-direction: column; flex: 1; min-height: 0; margin: 0 calc(var(--s-6) * -1); }
  .un { display: flex; align-items: center; gap: var(--s-4); margin-block: var(--s-5) var(--s-2); color: var(--accent); font-size: var(--text-label); font-weight: var(--strong-weight); line-height: 1.25; } .un::before, .un::after { content: ""; flex: 1; height: 1px; background: color-mix(in oklab, var(--accent) 40%, transparent); }
  .att { display: inline-flex; align-items: center; gap: var(--s-3); padding: var(--s-2) var(--s-4); border-radius: var(--r-pill); background: rgb(var(--ink-rgb) / 0.08); width: fit-content; max-width: 100%; font-size: var(--text-label); line-height: 1.25; } .att span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .at { font-weight: var(--strong-weight); }
</style>
