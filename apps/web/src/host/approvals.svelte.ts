/**
 * The Owner's review of the programs a plugin asks to run, over the host's `s.plugins.list`, `s.plugins.inspect` and `s.plugins.apply` (crates/host/README.md, "Owner approval"). The host answers these only for the
 * space's Owner, so a person it refuses is offered nothing. Only the plugins a composer's picker could use are looked at; nothing here names one.
 */
import { hostCall } from "./client";
import type { PluginDecl, SessionInfo, SlotDecl } from "./types";

/** One program a plugin asks to run. */
export interface ReviewedProgram {
  id: string;
  /** A program already inside the runner image, or an executable shipped in the plugin's bundle. */
  kind: "image" | "executable";
  path: string | null;
}

/** What a plugin may do: its programs, where its server code may send data, and the image its programs run in. */
export interface ReviewedAuthority {
  programs: ReviewedProgram[];
  destinations: string[];
  reads: string[];
  writes: string[];
  /** Other operations the run can request, subject to its session grant. */
  calls: string[];
  slots: string[];
  /** Immutable ID of the runner image; null without programs or without a configured runner. */
  runnerImage: string | null;
}

/** The host's answer to `s.plugins.inspect`. */
export interface PluginReview {
  plugin: string;
  name: string;
  version: string;
  /** The declaration's own words about the plugin. */
  description: string;
  /** The installed authority, or null for a plugin that is not installed. */
  current: ReviewedAuthority | null;
  requested: ReviewedAuthority;
  currentFingerprint: string | null;
  requestedFingerprint: string;
  approvalRequired: boolean;
  /** Binds the reviewed bundle, image and installation; `apply` accepts exactly this. */
  approval: string;
}

/** Why a review waits: never approved, the runner image differs (its programs cannot start), or the bundle has changed (the installed one still runs). */
export type ReviewNeed = "new" | "image" | "update";

/** Whether `review` waits for the Owner, and why. */
export function reviewNeed(review: PluginReview): ReviewNeed | null {
  if (!review.approvalRequired) return null;
  if (!review.current) return "new";
  if (review.current.runnerImage !== review.requested.runnerImage) return "image";
  return review.currentFingerprint === review.requestedFingerprint ? null : "update";
}

/** The plugins that fill, or are recommended for, a slot the person picks from. */
export function reviewCandidates(plugins: PluginDecl[]): Set<string> {
  const ids = new Set<string>();
  const picked = (slot: SlotDecl) => slot.cardinality === "single" && slot.pickedBy === "person" && !slot.composer;
  for (const slot of plugins.flatMap((p) => Object.values(p.slots)).filter(picked)) {
    if (slot.recommended) ids.add(slot.recommended);
    for (const filler of slot.fillers) ids.add(filler.plugin);
  }
  return ids;
}

/** A fresh review of one plugin. */
export const inspectPlugin = (session: SessionInfo, plugin: string): Promise<PluginReview> =>
  hostCall<PluginReview>(session, "s.plugins.inspect", { plugin });

/** Applies exactly the reviewed bundle; the host refuses a review that has expired with `conflict`. */
export const applyReview = (session: SessionInfo, review: PluginReview): Promise<unknown> =>
  hostCall(session, "s.plugins.apply", { plugin: review.plugin, approval: review.approval });

/** The reviews waiting among `candidates`; empty for someone the host does not let review. Cost: one list call and one inspect per candidate the operator supplies. */
async function waitingReviews(session: SessionInfo, candidates: Set<string>): Promise<PluginReview[]> {
  try {
    const listed = await hostCall<{ plugins: { id: string }[] }>(session, "s.plugins.list", {});
    const reviews = await Promise.all(
      listed.plugins.filter((p) => candidates.has(p.id)).map((p) => inspectPlugin(session, p.id)),
    );
    return reviews.filter((r) => reviewNeed(r) !== null);
  } catch {
    return [];
  }
}

/** The waiting reviews and the one open on screen, for `HostApp`. */
export function createApprovals(host: { getSession: () => SessionInfo | null; getPlugins: () => PluginDecl[] }) {
  let waiting = $state<PluginReview[]>([]);
  let open = $state<string | null>(null);
  let generation = 0;
  return {
    /** Reviews waiting for the Owner. */
    get waiting() {
      return waiting;
    },
    /** The plugin whose review is on screen. */
    get open() {
      return open;
    },
    /** Looks again at what is waiting; a later call replaces an earlier one still under way. */
    async load() {
      const session = host.getSession();
      const mine = ++generation;
      if (!session?.mayApprovePrograms) {
        waiting = [];
        open = null;
        return;
      }
      const next = await waitingReviews(session, reviewCandidates(host.getPlugins()));
      if (mine === generation) waiting = next;
    },
    show(plugin: string) {
      if (host.getSession()?.mayApprovePrograms) open = plugin;
    },
    close() {
      open = null;
    },
    /** Forgets everything, at sign-out. */
    clear() {
      generation++;
      waiting = [];
      open = null;
    },
  };
}
