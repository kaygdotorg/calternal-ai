<script lang="ts" module>
  export type { ActiveStreamRun, RunUiState } from "./HostStreamBubble.svelte";
</script>

<script lang="ts">
  /**
   * Generic records transcript view rendered from `s.declarations`.
   * Handles verified records, explicit unverified outside records (no Quote when
   * no valid link or excerpt exists), jump-to-latest, and read-position updates.
   * Composer and streaming reply bubble live in `HostComposer.svelte` and `HostStreamBubble.svelte`.
   */
  import { onMount, tick } from "svelte";
  import { Icon, Menu, type MenuItem } from "@calternal/ui";
  import { AppIcon } from "@calternal/canvas-shell";
  import {
    canQuoteRecord,
    dayKey,
    dayLabel,
    formatClock,
    initials,
    isOutsideRecord,
    type ResolvedComposer,
    type ResolvedPickerSlot,
  } from "./format";
  import HostComposer, { type ComposerQuote } from "./HostComposer.svelte";
  import HostStreamBubble, { type ActiveStreamRun } from "./HostStreamBubble.svelte";
  import type { KindDecl, PluginDecl, RecordData, RowData } from "./types";

  let {
    row,
    kind,
    plugins = [],
    records,
    viewerId,
    composer,
    pickerSlot,
    activeRun = null,
    onsend,
    onstoprun,
    onretryrun,
    ondismissrun,
    onmarkread,
    oneditrecord,
    onremoverecord,
  }: {
    row: RowData;
    kind: KindDecl;
    plugins?: PluginDecl[];
    records: RecordData[];
    viewerId: string;
    composer: ResolvedComposer | null;
    pickerSlot: ResolvedPickerSlot | null;
    activeRun?: ActiveStreamRun | null;
    onsend: (body: string, quoteAnchor: string | undefined, selectedFiller: string | null, requestKey: string) => Promise<void>;
    onstoprun?: () => void;
    onretryrun?: () => void;
    ondismissrun?: () => void;
    onmarkread?: (anchor: string) => void;
    oneditrecord: (rec: RecordData) => void;
    onremoverecord: (rec: RecordData) => void;
  } = $props();

  const canQuote = $derived(Boolean(composer?.quoteInput && composer.quoteInput in kind.records));
  const canEdit = $derived("change record" in kind.operations);
  const canRemove = $derived("remove record" in kind.operations);
  const runIsActive = $derived(
    activeRun !== null &&
      (activeRun.status === "starting" || activeRun.status === "streaming" || activeRun.status === "stopping"),
  );

  const pluginById = $derived(new Map(plugins.map((p) => [p.id, p])));

  const own = (r: RecordData) =>
    r.writer
      ? r.writer.type === "person" && r.writer.account === viewerId
      : !r.run && r.author === viewerId;

  function writerInfo(r: RecordData): { name: string; icon: string | null } {
    if (r.writer) {
      if (r.writer.type === "person") {
        return { name: r.writer.name || r.author_name || r.writer.account, icon: null };
      }
      if (r.writer.type === "run") {
        const p = r.writer.plugin ? pluginById.get(r.writer.plugin) : undefined;
        if (p) return { name: p.name, icon: p.icon || null };
        return { name: "Agent", icon: null };
      }
      return { name: "Outside", icon: null };
    }
    return { name: r.author_name || (r.run ? "Agent" : r.author), icon: null };
  }

  const displayName = (r: RecordData) => writerInfo(r).name;

  function writerKey(r: RecordData): string {
    if (r.writer) {
      if (r.writer.type === "person") return `person:${r.writer.account}`;
      if (r.writer.type === "run") return `run:${r.writer.plugin ?? r.writer.id}`;
      return "outside";
    }
    return r.run ? `run:${r.run}` : `author:${r.author}`;
  }

  type Line =
    | { t: "day"; key: string; text: string }
    | { t: "rec"; key: string; r: RecordData; first: boolean; last: boolean };

  const lines = $derived.by(() => {
    const out: Line[] = [];
    const shown = records.filter((r) => !r.redacted);
    let prevDay = "";
    shown.forEach((r, i) => {
      const d = dayKey(r.at);
      const p = shown[i - 1];
      const n = shown[i + 1];
      if (d && d !== prevDay) {
        out.push({ t: "day", key: `d:${d}`, text: dayLabel(r.at) });
        prevDay = d;
      }
      const near = (a?: RecordData, b?: RecordData) =>
        !!a &&
        !!b &&
        !isOutsideRecord(a) &&
        !isOutsideRecord(b) &&
        writerKey(a) === writerKey(b) &&
        dayKey(a.at) === dayKey(b.at) &&
        Math.abs(Date.parse(b.at) - Date.parse(a.at)) < 300_000;
      out.push({
        t: "rec",
        key: r.anchor || `outside:${i}`,
        r,
        first: !near(p, r),
        last: !near(r, n),
      });
    });
    return out;
  });

  const byAnchor = $derived(new Map(records.map((r) => [r.anchor, r])));

  let menu = $state<{ r: RecordData; el: HTMLElement } | null>(null);
  const menuItems = $derived.by<MenuItem[]>(() => {
    if (!menu) return [];
    const items: MenuItem[] = [];
    if (canQuoteRecord(menu.r, canQuote)) items.push({ id: "quote", label: "Quote", icon: "quote" });
    if (canEdit && own(menu.r) && !isOutsideRecord(menu.r)) items.push({ id: "edit", label: "Edit" });
    if (canRemove && own(menu.r) && !isOutsideRecord(menu.r)) {
      items.push({ id: "remove", label: "Remove", icon: "trash", danger: true });
    }
    return items;
  });

  function hasRecordActions(r: RecordData): boolean {
    if (canQuoteRecord(r, canQuote)) return true;
    return !isOutsideRecord(r) && own(r) && (canEdit || canRemove);
  }

  let quoting = $state<ComposerQuote | null>(null);
  let scroller = $state<HTMLElement>();
  let atEnd = $state(true);

  function pickRecordAction(id: string) {
    const cur = menu;
    menu = null;
    if (!cur) return;
    if (id === "quote") {
      if (!canQuoteRecord(cur.r, canQuote) || cur.r.body === null) return;
      quoting = {
        anchor: cur.r.anchor,
        author: displayName(cur.r),
        excerpt: cur.r.body.split("\n")[0] ?? "",
      };
      return;
    }
    if (id === "edit" && !isOutsideRecord(cur.r)) oneditrecord(cur.r);
    if (id === "remove" && !isOutsideRecord(cur.r)) onremoverecord(cur.r);
  }

  function updateAtEnd() {
    if (!scroller) return;
    atEnd = scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 48;
  }

  function scrollToEnd(instant = false) {
    if (!scroller) return;
    const reduce = typeof matchMedia !== "undefined" && matchMedia("(prefers-reduced-motion: reduce)").matches;
    scroller.scrollTo({
      top: scroller.scrollHeight,
      behavior: instant || reduce ? "auto" : "smooth",
    });
  }

  let prevLen = 0;
  let prevStreamLen = 0;
  $effect(() => {
    const len = records.length;
    const sLen = activeRun?.text.length ?? 0;
    if ((len > prevLen || sLen > prevStreamLen) && atEnd) {
      void tick().then(() => scrollToEnd(prevLen === 0 && prevStreamLen === 0));
    }
    prevLen = len;
    prevStreamLen = sLen;
  });

  let lastMarkedAnchor = "";
  let markTimer: ReturnType<typeof setTimeout> | null = null;
  $effect(() => {
    void row.id;
    lastMarkedAnchor = "";
  });
  $effect(() => {
    if (!onmarkread || !atEnd) return;
    if (typeof document !== "undefined" && document.visibilityState !== "visible") return;
    const shown = records.filter((r) => !r.redacted);
    const tail = shown.length ? shown[shown.length - 1]!.anchor : "";
    if (!tail || tail === lastMarkedAnchor) return;
    if (markTimer) clearTimeout(markTimer);
    markTimer = setTimeout(() => {
      if (typeof document !== "undefined" && document.visibilityState !== "visible") return;
      lastMarkedAnchor = tail;
      onmarkread(tail);
    }, 350);
    return () => {
      if (markTimer) { clearTimeout(markTimer); markTimer = null; }
    };
  });

  onMount(() => {
    void tick().then(() => {
      scrollToEnd(true);
      updateAtEnd();
    });
    const onVis = () => {
      if (document.visibilityState === "visible" && atEnd && onmarkread) {
        const shown = records.filter((r) => !r.redacted);
        const tail = shown.length ? shown[shown.length - 1]!.anchor : "";
        if (tail && tail !== lastMarkedAnchor) {
          lastMarkedAnchor = tail;
          onmarkread(tail);
        }
      }
    };
    document.addEventListener("visibilitychange", onVis);
    return () => document.removeEventListener("visibilitychange", onVis);
  });
</script>

<section class="cv" aria-label="Records">
  <div
    class="tr"
    bind:this={scroller}
    onscroll={updateAtEnd}
    role="log"
    aria-live="polite"
    aria-label="Records"
  >
    {#if !lines.length && !activeRun}
      <p class="empty">No records yet.</p>
    {/if}
    {#each lines as l (l.key)}
      {#if l.t === "day"}
        <div class="mk"><time>{l.text}</time></div>
      {:else}
        {@const r = l.r}
        {@const outside = isOutsideRecord(r)}
        {@const quoteRef = typeof r.fields?.quote === "string" ? byAnchor.get(r.fields.quote) : undefined}
        {@const clock = formatClock(r.at)}
        <article
          class="e"
          class:own={own(r)}
          class:outside
          class:first={l.first}
          class:last={l.last}
          data-record-anchor={r.anchor}
          data-outside-record={outside ? "true" : undefined}
          aria-label={clock ? `${displayName(r)}, ${clock}` : displayName(r)}
          oncontextmenu={(e) => {
            if (!hasRecordActions(r)) return;
            e.preventDefault();
            menu = { r, el: e.currentTarget as HTMLElement };
          }}
        >
          {#if l.first && !own(r)}
            {@const w = writerInfo(r)}
            <header class="eh">
              <span class="av" aria-hidden="true">
                {#if w.icon}
                  <AppIcon name={w.icon} inline />
                {:else}
                  {initials(w.name)}
                {/if}
              </span>
              <span class="nm">{w.name}</span>
            </header>
          {/if}
          <div class="bub">
            {#if quoteRef && !isOutsideRecord(quoteRef)}
              <button
                type="button"
                class="qt"
                onclick={() =>
                  scroller
                    ?.querySelector(`[data-record-anchor="${quoteRef.anchor}"]`)
                    ?.scrollIntoView({ block: "center", behavior: "smooth" })}
              >
                <span class="qa">{displayName(quoteRef)}</span>
                <span class="qx">{quoteRef.body}</span>
              </button>
            {/if}
            {#if outside}
              <p class="body outside-note">Outside change (unverified)</p>
            {:else}
              <p class="body">{r.body}</p>
            {/if}
            {#if clock || r.edited}
              <span class="meta">
                {#if r.edited}<span class="ed">edited</span>{/if}
                {#if clock}<time>{clock}</time>{/if}
              </span>
            {/if}
          </div>
          {#if hasRecordActions(r)}
            <button
              type="button"
              class="more"
              aria-label="Record actions"
              onclick={(e) => (menu = { r, el: e.currentTarget as HTMLElement })}
            >
              <Icon name="more" inline />
            </button>
          {/if}
        </article>
      {/if}
    {/each}

    {#if activeRun}
      <HostStreamBubble {activeRun} {onretryrun} {ondismissrun} />
    {/if}
  </div>

  {#if !atEnd}
    <button
      type="button"
      class="jb"
      aria-label="Jump to latest"
      onclick={() => scrollToEnd(false)}
    >
      <Icon name="down" inline />
    </button>
  {/if}

  {#if composer}
    <HostComposer
      {row}
      {composer}
      {pickerSlot}
      bind:quoting
      {runIsActive}
      stopDisabled={activeRun?.status === "stopping" || !activeRun?.id}
      {onsend}
      {onstoprun}
    />
  {/if}

  <Menu
    open={menu !== null}
    items={menuItems}
    label="Record actions"
    onpick={pickRecordAction}
    onclose={() => (menu = null)}
    trigger={menu?.el ?? null}
  />
</section>

<style>
  .cv {
    position: relative;
    display: flex;
    flex-direction: column;
    flex: 1;
    min-height: 0;
    height: 100%;
    overflow: hidden;
  }
  .tr {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    overflow-x: hidden;
    display: flex;
    flex-direction: column;
    padding: var(--s-2) var(--s-6) var(--s-4);
  }
  .empty { margin: auto; color: var(--ink-2); font-size: var(--text-ui); text-align: center; }
  .mk { align-self: center; margin-block: var(--s-4) var(--s-2); color: var(--ink-2); font-size: var(--text-label); }
  .mk time { display: inline-block; padding: var(--s-2) var(--s-5); border-radius: var(--r-pill); background: rgb(var(--ink-rgb) / 0.07); }
  .e {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: var(--s-1);
    margin-top: var(--s-1);
    max-width: min(82%, 38rem);
    position: relative;
    animation: rise var(--dur-base) var(--ease-out);
  }
  .e.first { margin-top: var(--s-5); }
  .e.own { align-self: flex-end; align-items: flex-end; }
  @keyframes rise {
    from { opacity: 0; translate: 0 6px; }
  }
  @media (prefers-reduced-motion: reduce) {
    .e { animation: none; }
  }
  .eh { display: flex; align-items: center; gap: var(--s-3); padding-inline: var(--s-3); font-size: var(--text-label); color: var(--ink-2); }
  .av {
    width: 18px;
    height: 18px;
    border-radius: 50%;
    display: inline-grid;
    place-items: center;
    background: color-mix(in oklab, var(--accent-base) 20%, transparent);
    color: var(--accent);
    font-size: 9px;
    font-weight: var(--strong-weight);
  }
  .nm { font-weight: var(--strong-weight); color: var(--ink); }
  .bub {
    position: relative;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: var(--s-3);
    padding: var(--s-4) var(--s-5) var(--s-6);
    border-radius: var(--r-card);
    background: rgb(var(--ink-rgb) / 0.07);
    min-width: 7rem;
    max-width: 100%;
    box-sizing: border-box;
  }
  .e.outside .bub { border: 1px dashed rgb(var(--ink-rgb) / 0.2); }
  .e:not(.own):not(.first) .bub { border-top-left-radius: var(--r-select); }
  .e:not(.own):not(.last) .bub { border-bottom-left-radius: var(--r-select); }
  .e.own .bub { background: var(--accent-soft); }
  .e.own:not(.first) .bub { border-top-right-radius: var(--r-select); }
  .e.own:not(.last) .bub { border-bottom-right-radius: var(--r-select); }
  .body { margin: 0; font-size: var(--text-ui); line-height: 1.45; color: var(--ink); white-space: pre-wrap; overflow-wrap: anywhere; }
  .outside-note { color: var(--ink-2); font-style: italic; }
  .qt {
    position: relative;
    display: grid;
    gap: 2px;
    align-self: stretch;
    border: 0;
    text-align: start;
    padding: var(--s-2) var(--s-4) var(--s-2) var(--s-5);
    border-radius: 0 var(--r-select) var(--r-select) 0;
    background: color-mix(in oklab, var(--accent) 12%, transparent);
    cursor: pointer;
  }
  .qt::before { content: ""; position: absolute; inset-block: 0; inset-inline-start: 0; width: 3px; background: var(--accent); }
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
  .meta {
    position: absolute;
    right: var(--s-5);
    bottom: var(--s-2);
    display: inline-flex;
    gap: var(--s-3);
    color: var(--ink-2);
    font-size: var(--text-label);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .ed { font-style: italic; }
  .more {
    position: absolute;
    top: 50%;
    translate: 0 -50%;
    inset-inline-end: -32px;
    width: 28px;
    height: 28px;
    border: 0;
    display: grid;
    place-items: center;
    border-radius: 50%;
    background: transparent;
    color: var(--ink-2);
    opacity: 0;
    cursor: pointer;
    transition: opacity var(--dur-fast) var(--ease-out), background-color var(--dur-fast) var(--ease-out);
  }
  .e.own .more { inset-inline-end: auto; inset-inline-start: -32px; }
  .e:hover .more, .more:focus-visible { opacity: 1; }
  .more:hover { background: var(--hover); color: var(--ink); }
  .more:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
  @media (hover: none) { .more { display: none; } }
  .jb {
    position: absolute;
    right: var(--s-6);
    bottom: 92px;
    width: 36px;
    height: 36px;
    border: 0;
    display: grid;
    place-items: center;
    border-radius: 50%;
    background: var(--paper);
    color: var(--ink);
    box-shadow: var(--shadow-float);
    cursor: pointer;
    transition: scale var(--dur-fast) var(--ease-out);
  }
  .jb:active { scale: var(--press-scale); }
  .jb:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
  @media (max-width: 759px) {
    .tr { padding-inline: var(--s-4); }
    .e { max-width: 88%; }
  }
</style>
