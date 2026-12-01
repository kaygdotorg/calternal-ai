<script lang="ts">
  // The tool-call card: a run of an agent's tool steps, one line each (the tool's glyph, its name, what it did, and where it stands: a spinner while it runs, "failed", "stopped", or the size of what came back).
  // While any step runs the card is open; when the last one ends it folds to "Used 3 tools", with the glyphs in a small overlapping deck, and a press opens it again (the reader's own choice then stays). Folding is the
  // row height and opacity over `--dur-base` on `--ease-out`, reversible half way; a step arrives with a short rise. Taken from the app's earlier thread view (Steps.svelte), which the owner reviewed.
  import { untrack } from "svelte";
  import Icon from "../components/Icon.svelte";
  import Spinner from "../components/Spinner.svelte";
  import type { IconName } from "../icons";
  import type { ToolCallData } from "./types";
  let { calls }: { calls: ToolCallData[] } = $props();
  /** The glyph of a tool, by the names the providers report; an unknown tool is drawn as a command. */
  const ICON: Record<string, IconName> = { Read: "file", Write: "edit", Edit: "edit", NotebookEdit: "edit", Bash: "terminal", Grep: "search", Glob: "search", WebSearch: "search", WebFetch: "external", Agent: "branch", Task: "branch" };
  const icon = (name: string): IconName => ICON[name] ?? "terminal";
  const running = $derived(calls.some((c) => c.state === "running"));
  const failed = $derived(calls.filter((c) => c.state === "failed").length);
  let choice = $state<boolean | null>(null);
  // A run that starts a new step is shown again, whatever the reader chose for the finished card.
  $effect(() => { if (running) untrack(() => (choice = null)); });
  const open = $derived(choice ?? running);
  const deck = $derived([...new Set(calls.map((c) => icon(c.name)))].slice(0, 3));
  const count = $derived(`${calls.length} ${calls.length === 1 ? "tool" : "tools"}`);
  const size = (n: number) => (n < 1024 ? `${n} B` : n < 1048576 ? `${(n / 1024).toFixed(1)} KB` : `${(n / 1048576).toFixed(1)} MB`);
  const uid = $props.id();
</script>

<div class="steps" class:open data-tool-calls data-running={running ? "true" : "false"}>
  <button type="button" class="head" aria-expanded={open} aria-controls="{uid}-list" onclick={() => (choice = !open)}>
    <span class="chips" aria-hidden="true">{#each deck as d, i (d)}<span class="chip" style:--i={i}><Icon name={d} inline /></span>{/each}</span>
    <span class="sum">{running ? `Using ${count}` : `Used ${count}`}{failed ? `, ${failed} failed` : ""}</span>
    <span class="chev"><Icon name="chevron" inline /></span>
  </button>
  <div class="list" id="{uid}-list" inert={!open}>
    <ol>
      {#each calls as c (c.id)}
        <li class="step" data-tool-call={c.name} data-tool-state={c.state}>
          <span class="ic"><Icon name={icon(c.name)} inline /></span>
          <span class="n">{c.name}</span>
          <span class="s" title={c.summary}>{c.summary}</span>
          <span class="end">
            {#if c.state === "running"}<Spinner /><span class="visually-hidden">running</span>
            {:else if c.state === "failed"}<span class="bad">failed</span>
            {:else if c.state === "stopped"}stopped
            {:else if c.bytes !== undefined}{size(c.bytes)}
            {:else}<Icon name="check" inline /><span class="visually-hidden">done</span>{/if}
          </span>
        </li>
      {/each}
    </ol>
  </div>
</div>

<style>
  .steps { display: grid; grid-template-columns: minmax(0, 1fr); align-self: stretch; min-width: min(19rem, 100%); border-radius: var(--r-select); background: rgb(var(--ink-rgb) / 0.05); overflow: clip; font-size: var(--text-label); line-height: 1.25; }
  .head { position: relative; display: flex; align-items: center; gap: var(--s-4); width: 100%; min-height: calc(var(--s-9) + var(--s-1)); padding: 0 var(--s-4) 0 var(--s-3); color: var(--ink-2); text-align: start; transition: background-color var(--dur-fast) var(--ease-out); }
  .head:focus-visible { outline: 2px solid var(--accent); outline-offset: -2px; }
  @media (pointer: coarse) { .head { min-height: 44px; } }
  .chips { display: flex; }
  .chip { position: relative; display: grid; place-items: center; width: var(--s-7); height: var(--s-7); margin-left: calc(var(--s-2) * -1); border-radius: 50%; background: var(--paper); box-shadow: 0 0 0 var(--s-1) rgb(var(--tint) / 0.9), inset 0 0 0 1px var(--line); color: var(--ink-3); z-index: calc(3 - var(--i)); transition: margin-left var(--dur-base) var(--ease-out); }
  .chip:first-child { margin-left: 0; }
  .sum { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-variant-numeric: tabular-nums; }
  .chev { display: grid; transition: rotate var(--dur-base) var(--ease-out); }
  .open .chev { rotate: 90deg; }
  .list { display: grid; grid-template-columns: minmax(0, 1fr); grid-template-rows: 0fr; opacity: 0; transition: grid-template-rows var(--dur-base) var(--ease-out), opacity var(--dur-base) var(--ease-out); }
  .open .list { grid-template-rows: 1fr; opacity: 1; }
  ol { display: grid; grid-template-columns: minmax(0, 1fr); min-height: 0; overflow: clip; margin: 0; padding: 0; list-style: none; }
  .step { display: flex; align-items: center; gap: var(--s-4); min-width: 0; min-height: var(--s-9); padding: 0 var(--s-4) 0 var(--s-3); color: var(--ink-2); animation: arrive var(--dur-base) var(--ease-out); }
  .open .step:last-child { margin-bottom: var(--s-2); }
  @keyframes arrive { from { opacity: 0; translate: 0 6px; } }
  .ic { display: grid; flex: none; width: var(--s-7); place-items: center; color: var(--ink-3); }
  .n { flex: none; max-width: 40%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-weight: var(--strong-weight); color: var(--ink); }
  .s { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--ink-3); }
  .end { display: grid; flex: none; place-items: center; min-width: var(--glyph-inline); color: var(--ink-3); font-variant-numeric: tabular-nums; }
  .bad { color: var(--danger); font-weight: var(--strong-weight); }
  @media (hover: hover) and (pointer: fine) { .head:hover { background: var(--hover); } .head:hover .chip:not(:first-child) { margin-left: var(--s-2); } }
</style>
