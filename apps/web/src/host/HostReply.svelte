<script lang="ts">
  /**
   * The content of an agent's entry: its written text and tool steps in the order they happened. With `run` it is the live reply, which also says that it is working before anything arrives, why it ended when
   * it ended without a stored reply, and offers Retry and Dismiss. The same element draws the stored reply, so the live one turns into it in place.
   */
  import { MessageText, ToolCalls, type ReplyPart } from "@calternal/ui";
  import type { ItemRunState } from "./hostRuns";
  import { runIsActive } from "./runs";

  let {
    parts,
    run = null,
    onretry,
    ondismiss,
  }: { parts: ReplyPart[]; run?: ItemRunState | null; onretry?: () => void; ondismiss?: () => void } = $props();

  const active = $derived(!!run && runIsActive(run.status));
  const writing = $derived(active && run?.status !== "stopping");
  /** What the entry says when the run has ended and there is no reply to show for it. */
  const note = $derived.by(() => {
    if (!run || active) return "";
    if (run.status === "failed") return run.error || "Could not start the run.";
    if (run.status === "lost") return "The host restarted before this reply finished.";
    return parts.length ? "" : "Stopped before any reply was written.";
  });
</script>

{#each parts as part, i (i)}
  {#if part.kind === "tools"}
    <ToolCalls calls={part.calls} />
  {:else}
    <MessageText text={part.text} caret={writing && i === parts.length - 1} />
  {/if}
{/each}
{#if active && !parts.length}
  <p class="working" role="status"><span class="pulse">Working…</span></p>
{/if}
{#if note}
  <p class="note">{note}</p>
{/if}
{#if run && !active}
  <div class="acts">
    {#if run.canRetry && onretry}<button type="button" class="act primary" onclick={onretry}>Retry</button>{/if}
    {#if ondismiss}<button type="button" class="act" onclick={ondismiss}>Dismiss</button>{/if}
  </div>
{/if}

<style>
  .working { margin: 0; color: var(--ink-2); font-size: var(--text-ui); line-height: 1.45; }
  .note { margin: 0; color: var(--ink-2); font-style: italic; font-size: var(--text-ui); line-height: 1.45; overflow-wrap: anywhere; }
  .acts { display: flex; gap: var(--s-3); }
  .act { min-height: 28px; padding: 0 var(--s-5); border-radius: var(--r-pill); background: var(--hover); color: var(--ink); font-size: var(--text-label); font-weight: var(--strong-weight); transition: background-color var(--dur-fast) var(--ease-out), scale var(--dur-fast) var(--ease-out); }
  .act.primary { background: var(--accent-soft); color: var(--accent); }
  .act:active { scale: var(--press-scale); }
  .act:focus-visible { outline: 2px solid var(--accent); outline-offset: 1px; }
  @media (hover: hover) and (pointer: fine) { .act:not(.primary):hover { background: rgb(var(--ink-rgb) / 0.12); } }
  @media (hover: none) { .act { min-height: 44px; } }
</style>
