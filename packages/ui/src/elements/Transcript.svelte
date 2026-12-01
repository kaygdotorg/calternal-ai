<script lang="ts">
  // The conversation's scroller: entries stack from the top, oldest first. While the reader is at the end it stays at the end as the content grows or the room shrinks (a new entry, a streamed word, a composer that took a line);
  // once the reader scrolls up nothing moves under them, and a round button brings them back, with the number of entries that arrived meanwhile. `children` are the entries; `jumps` adds buttons above that one. `bag`
  // (long press, right click and the menu key on a pressable entry) is armed once for the whole list. `startAt` names an element the view opens at instead of the end (where reading resumes).
  // `toEnd()` goes to the end: smoothly when asked, and a wheel or a finger stops the glide at once. Cost: one passive scroll listener, one ResizeObserver on two boxes.
  import { onMount, tick, type Snippet } from "svelte";
  import Icon from "../components/Icon.svelte";
  import JumpButton from "./JumpButton.svelte";
  import { pressRows } from "../lib/press";
  let {
    label = "Messages",
    unseen = 0,
    atEnd = $bindable(true),
    startAt,
    children,
    jumps,
  }: { label?: string; unseen?: number; atEnd?: boolean; startAt?: string; children: Snippet; jumps?: Snippet } = $props();
  /** How near the end still counts as at the end, px. */
  const NEAR = 40;
  let scroller = $state<HTMLElement>(), inner = $state<HTMLElement>();
  let gliding = false;
  const away = () => (scroller ? scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight : 0);
  function measure() {
    if (!scroller) return;
    if (gliding) { if (away() < 2) gliding = false; else return; }
    atEnd = away() < NEAR;
  }
  const interrupt = () => { if (gliding) { gliding = false; measure(); } };
  /** Goes to the latest entry; `smooth` glides there unless motion is reduced. */
  export function toEnd(smooth = false) {
    if (!scroller) return;
    atEnd = true;
    const glide = smooth && !matchMedia("(prefers-reduced-motion: reduce)").matches && away() > 1;
    gliding = glide;
    scroller.scrollTo({ top: scroller.scrollHeight, behavior: glide ? "smooth" : "instant" });
  }
  /** Brings the element matching `selector` inside the list to the middle of the view. */
  export function reveal(selector: string) {
    const el = scroller?.querySelector<HTMLElement>(selector);
    if (!el) return;
    gliding = false;
    el.scrollIntoView({ block: "center", behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "instant" : "smooth" });
  }
  onMount(() => {
    let disposed = false;
    let observer: ResizeObserver | undefined;
    void tick().then(() => {
      if (disposed || !scroller || !inner) return;
      const start = startAt ? scroller.querySelector<HTMLElement>(startAt) : null;
      if (start) scroller.scrollTop = Math.max(0, start.offsetTop - 96);
      else scroller.scrollTop = scroller.scrollHeight;
      measure();
      observer = new ResizeObserver(() => {
        if (!scroller) return;
        if (atEnd && !gliding) scroller.scrollTop = scroller.scrollHeight;
        else if (gliding) scroller.scrollTo({ top: scroller.scrollHeight, behavior: "smooth" });
        else measure();
      });
      observer.observe(scroller);
      observer.observe(inner);
    });
    return () => { disposed = true; observer?.disconnect(); };
  });
</script>

<div class="trw">
  <div class="tr" bind:this={scroller} onscroll={measure} onwheel={interrupt} ontouchstart={interrupt} onpointerdown={interrupt} role="log" aria-label={label} use:pressRows>
    <div class="in" bind:this={inner}>{@render children()}</div>
  </div>
  <div class="jumps">
    {@render jumps?.()}
    <!-- the row folds away with the button, so the buttons above it come down to the corner -->
    <div class="latest" class:away={atEnd}>
      <JumpButton shown={!atEnd} label={unseen > 0 ? `Jump to the latest, ${unseen} new` : "Jump to the latest"} count={unseen} onclick={() => toEnd(true)}><Icon name="down" inline /></JumpButton>
    </div>
  </div>
</div>

<style>
  .trw { position: relative; flex: 1; min-height: 0; display: flex; flex-direction: column; }
  /* the padding at the end keeps the last entry clear of the jump button (36), its offset and the count badge that overhangs its top */
  .tr { flex: 1; min-height: 0; overflow-x: hidden; overflow-y: auto; overscroll-behavior: contain; display: flex; flex-direction: column; padding: 0 var(--chat-pad, var(--s-6)) var(--chat-end, calc(36px + var(--s-3) + 12px)); scroll-padding-block: var(--s-6); }
  .in { flex: 1 0 auto; display: flex; flex-direction: column; }
  .jumps { position: absolute; right: var(--chat-pad, var(--s-6)); bottom: var(--s-3); display: flex; flex-direction: column; align-items: flex-end; gap: var(--s-3); pointer-events: none; }
  .jumps > :global(*) { pointer-events: auto; }
  .latest { display: grid; grid-template-rows: 36px; transition: grid-template-rows var(--dur-base) var(--ease-out), margin-top var(--dur-base) var(--ease-out); }
  .latest.away { grid-template-rows: 0px; margin-top: calc(var(--s-3) * -1); pointer-events: none; }
</style>
