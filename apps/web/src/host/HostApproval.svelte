<script lang="ts">
  /**
   * The Owner's approval screen for a plugin that asks to run a program: what it is, the program, the image it runs in and what it can reach, with Approve and Decline. It is the host's own screen: no plugin
   * draws or restyles it. The review is read when the screen opens and Approve applies exactly that review; if it has expired the screen reads it again and asks again. Decline applies nothing.
   */
  import { Button, Callout, Sheet } from "@calternal/ui";
  import { onMount } from "svelte";
  import { applyReview, inspectPlugin, reviewNeed, type PluginReview } from "./approvals.svelte";
  import { HostCallError } from "./client";
  import { plainExcerpt } from "./format";
  import type { SessionInfo } from "./types";

  let {
    session,
    plugin,
    onapproved,
    onclose,
  }: { session: SessionInfo; plugin: string; onapproved: (name: string) => void; onclose: () => void } = $props();

  let review = $state<PluginReview | null>(null);
  let busy = $state(false);
  let error = $state("");
  let notice = $state("");

  const need = $derived(review ? reviewNeed(review) : null);
  const title = $derived(review ? (need === "new" ? `Approve ${review.name}?` : `Approve the change to ${review.name}?`) : "Approval");
  const imageChanged = $derived(!!review?.current && review.current.runnerImage !== review.requested.runnerImage);
  const bundleChanged = $derived(!!review?.current && review.currentFingerprint !== review.requestedFingerprint);
  const short = (fingerprint: string) => fingerprint.slice(0, 16);
  const narrow = typeof matchMedia !== "undefined" && matchMedia("(max-width: 719px)").matches;

  async function read() {
    try {
      review = await inspectPlugin(session, plugin);
    } catch (err) {
      review = null;
      error = err instanceof Error ? err.message : "Could not read what is asked.";
    }
  }
  onMount(() => void read());

  async function approve() {
    if (!review || busy) return;
    busy = true;
    error = "";
    notice = "";
    try {
      await applyReview(session, review);
      onapproved(review.name);
    } catch (err) {
      if (err instanceof HostCallError && err.code === "conflict") {
        await read();
        notice = err.message;
      } else {
        error = err instanceof Error ? err.message : "Could not approve.";
      }
    } finally {
      busy = false;
    }
  }
</script>

<Sheet open label={title} {onclose} side={narrow ? "bottom" : "center"}>
  <div class="ap" data-approval={plugin}>
    <header>
      <h2>{title}</h2>
      {#if review}<p class="ver">Version {review.version}</p>{/if}
    </header>
    {#if review}
      <p class="desc">{plainExcerpt(review.description)}</p>
      <Callout tone="warn" message={notice} />
      <section>
        <h3>{review.requested.programs.length === 1 ? "Program" : "Programs"}</h3>
        {#each review.requested.programs as program (program.id)}
          <div class="card" data-approval-program={program.id}>
            <code>{program.id}</code>
            <span>{program.kind === "image" ? "Already inside the image" : "Shipped with the plugin"}{#if program.path}: <code>{program.path}</code>{/if}</span>
          </div>
        {:else}
          <p>No program.</p>
        {/each}
      </section>
      {#if review.requested.programs.length}
        <section>
          <h3>Image it runs in</h3>
          {#if review.requested.runnerImage}
            <div class="card" data-approval-image><code>{review.requested.runnerImage}</code></div>
          {:else}
            <p data-approval-image>This server has no image set, so the program cannot start.</p>
          {/if}
          {#if imageChanged}<p class="was">Approved before: <code>{review.current?.runnerImage ?? "none"}</code></p>{/if}
        </section>
      {/if}
      <section data-approval-reach>
        <h3>What it can reach</h3>
        <ul>
          {#if review.requested.programs.length}
            <li>The running program can connect to any public internet address over HTTPS, through this server's proxy. Private and local networks are blocked.</li>
          {/if}
          <li>
            {#if review.requested.destinations.length}
              The plugin's code on the server sends data to: {review.requested.destinations.join(", ")}.
            {:else}
              The plugin's code on the server sends data nowhere.
            {/if}
          </li>
          <li>Reads in the session: {review.requested.reads.join(", ") || "none"}.</li>
          <li>Writes in the session: {review.requested.writes.join(", ") || "none"}.</li>
          {#if review.requested.calls.length}
            <li>Can also call: {review.requested.calls.join(", ")}.</li>
          {/if}
          <li>Fills: {review.requested.slots.join(", ") || "no slots"}.</li>
        </ul>
      </section>
      <p class="was">
        Bundle {short(review.requestedFingerprint)}{#if bundleChanged && review.currentFingerprint}, changed from {short(review.currentFingerprint)}{/if}
      </p>
    {:else if !error}
      <p role="status">Reading what is asked…</p>
    {/if}
    {#if error}<p class="err" role="alert">{error}</p>{/if}
    <div class="btns">
      <Button text="Decline" variant="quiet" onclick={onclose} />
      <Button text="Approve" variant="primary" {busy} disabled={!review} onclick={approve} />
    </div>
  </div>
</Sheet>

<style>
  .ap { display: grid; grid-template-columns: minmax(0, 1fr); gap: var(--s-5); padding: var(--s-6); user-select: text; }
  header { display: grid; gap: var(--s-1); }
  h2 { margin: 0; font-size: var(--text-heading); font-weight: var(--strong-weight); color: var(--ink); overflow-wrap: anywhere; }
  h3 { margin: 0 0 var(--s-3); font-size: var(--text-label); font-weight: var(--strong-weight); color: var(--ink-2); }
  p { margin: 0; font-size: var(--text-ui); line-height: 1.45; color: var(--ink); }
  .ver, .was { font-size: var(--text-label); color: var(--ink-2); }
  section { min-width: 0; }
  .card { display: grid; gap: var(--s-1); padding: var(--s-4) var(--s-5); border-radius: var(--r-menu); background: rgb(var(--ink-rgb) / 0.06); font-size: var(--text-label); color: var(--ink-2); }
  .card + .card { margin-top: var(--s-2); }
  code { font-family: var(--font-mono); font-size: var(--text-label); color: var(--ink); overflow-wrap: anywhere; }
  ul { display: grid; gap: var(--s-2); margin: 0; padding-inline-start: var(--s-7); list-style: disc; }
  li { font-size: var(--text-ui); line-height: 1.45; color: var(--ink); overflow-wrap: anywhere; }
  .err { color: var(--danger); font-size: var(--text-label); }
  .btns { display: flex; justify-content: flex-end; gap: var(--s-3); }
  @media (max-width: 719px) { .btns > :global(*) { flex: 1; } }
</style>
