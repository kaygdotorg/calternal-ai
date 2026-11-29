<script lang="ts" module>
  /** Real agent run lifecycle states rendered with motion in the transcript. */
  export type RunUiState = "starting" | "streaming" | "stopping" | "stopped" | "failed" | "lost";

  /** Active or recently-terminated run state drawn in the records view. */
  export interface ActiveStreamRun {
    id: string;
    label: string;
    text: string;
    status: RunUiState;
    error?: string;
    canRetry?: boolean;
  }
</script>

<script lang="ts">
  /**
   * Growing streamed reply bubble for an active, stopped, failed, or lost run.
   * Uses the shared motion tokens (`--dur-base`, `--dur-fast`, `--ease-out`, `--press-scale`)
   * and honours `prefers-reduced-motion`.
   */
  let {
    activeRun,
    onretryrun,
    ondismissrun,
  }: {
    activeRun: ActiveStreamRun;
    onretryrun?: () => void;
    ondismissrun?: () => void;
  } = $props();

  const runIsActive = $derived(
    activeRun.status === "starting" || activeRun.status === "streaming" || activeRun.status === "stopping",
  );

  const runStatusText = $derived.by(() => {
    switch (activeRun.status) {
      case "starting":
        return "Starting…";
      case "streaming":
        return "Replying…";
      case "stopping":
        return "Stopping…";
      case "stopped":
        return "Stopped by you";
      case "failed":
        return "Failed to start";
      case "lost":
        return "Run lost after restart";
    }
  });
</script>

<article
  class="e first last streaming"
  class:run-failed={activeRun.status === "failed"}
  class:run-lost={activeRun.status === "lost"}
  class:run-stopped={activeRun.status === "stopped"}
  data-stream-run={activeRun.id}
  data-run-state={activeRun.status}
  aria-label={`${activeRun.label}, ${runStatusText}`}
  aria-busy={runIsActive ? "true" : "false"}
>
  <header class="eh">
    <span class="pulse-dot" class:idle={!runIsActive} aria-hidden="true"></span>
    <span class="nm">{activeRun.label}</span>
    <span class="stream-state">{runStatusText}</span>
  </header>
  <div class="bub stream-bub">
    {#if activeRun.text}
      <p class="body">{activeRun.text}</p>
    {:else if activeRun.status === "failed"}
      <p class="body run-note">{activeRun.error || "Could not start the run."}</p>
    {:else if activeRun.status === "lost"}
      <p class="body run-note">The host restarted before this reply finished.</p>
    {:else if activeRun.status === "stopped"}
      <p class="body run-note">Stopped before any reply was written.</p>
    {:else}
      <p class="body">…</p>
    {/if}
    {#if !runIsActive}
      <div class="run-actions">
        {#if (activeRun.status === "failed" || activeRun.status === "stopped") && activeRun.canRetry && onretryrun}
          <button type="button" class="run-act primary" onclick={onretryrun}>Retry</button>
        {/if}
        {#if ondismissrun}
          <button type="button" class="run-act" onclick={ondismissrun}>Dismiss</button>
        {/if}
      </div>
    {/if}
  </div>
</article>

<style>
  .e {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: var(--s-1);
    margin-top: var(--s-5);
    max-width: min(82%, 38rem);
    position: relative;
    animation: rise var(--dur-base) var(--ease-out);
  }
  .eh {
    display: flex;
    align-items: center;
    gap: var(--s-3);
    padding-inline: var(--s-3);
    font-size: var(--text-label);
    color: var(--ink-2);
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
  .stream-bub {
    border: 1px solid color-mix(in oklab, var(--accent) 28%, transparent);
    transition: height var(--dur-fast) var(--ease-out), opacity var(--dur-fast) var(--ease-out), border-color var(--dur-base) var(--ease-out);
  }
  .run-failed .stream-bub { border-color: color-mix(in oklab, var(--danger) 45%, transparent); }
  .run-lost .stream-bub, .run-stopped .stream-bub { border-color: rgb(var(--ink-rgb) / 0.16); }
  .pulse-dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--accent);
    animation: pulse var(--dur-pulse, 1800ms) var(--ease-out) infinite;
  }
  .pulse-dot.idle { animation: none; opacity: 0.45; }
  .run-failed .pulse-dot { background: var(--danger); opacity: 0.85; }
  .stream-state { color: var(--ink-2); font-size: var(--text-label); }
  .body {
    margin: 0;
    font-size: var(--text-ui);
    line-height: 1.45;
    color: var(--ink);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .run-note { color: var(--ink-2); font-style: italic; }
  .run-actions { display: flex; gap: var(--s-3); margin-top: var(--s-2); }
  .run-act {
    min-height: 28px;
    padding: 0 var(--s-4);
    border: 0;
    border-radius: var(--r-pill);
    background: var(--hover);
    color: var(--ink);
    font: inherit;
    font-size: var(--text-label);
    font-weight: var(--strong-weight);
    cursor: pointer;
    transition: background-color var(--dur-fast) var(--ease-out), scale var(--dur-fast) var(--ease-out);
  }
  .run-act.primary { background: var(--accent-soft); color: var(--accent); }
  .run-act:hover { background: rgb(var(--ink-rgb) / 0.12); }
  .run-act:active { scale: var(--press-scale); }
  .run-act:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
  @keyframes rise {
    from { opacity: 0; translate: 0 6px; }
  }
  @keyframes pulse {
    0%, 100% { opacity: 1; scale: 1; }
    50% { opacity: 0.4; scale: 0.85; }
  }
  @media (prefers-reduced-motion: reduce) {
    .e, .pulse-dot { animation: none; }
    .stream-bub { transition: none; }
  }
  @media (max-width: 759px) {
    .e { max-width: 88%; }
  }
</style>
