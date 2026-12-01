import { describe, expect, it } from "vitest";
import { reviewCandidates, reviewNeed, type PluginReview } from "./approvals.svelte";
import type { PluginDecl } from "./types";

const authority = (runnerImage: string | null) => ({ programs: [{ id: "p", kind: "executable" as const, path: "programs/p" }], destinations: [], reads: [], writes: [], calls: [], slots: [], runnerImage });
const review = (over: Partial<PluginReview>): PluginReview => ({
  plugin: "harness",
  name: "Harness",
  version: "1.0.0",
  description: "Runs.",
  current: authority("image-a"),
  requested: authority("image-a"),
  currentFingerprint: "one",
  requestedFingerprint: "one",
  approvalRequired: true,
  approval: "token",
  ...over,
});

describe("reviewNeed", () => {
  it("waits for a new program, a different image or changed program files, and for nothing else", () => {
    expect(reviewNeed(review({ current: null, currentFingerprint: null }))).toBe("new");
    expect(reviewNeed(review({ requested: authority("image-b") }))).toBe("image");
    expect(reviewNeed(review({ current: authority(null) }))).toBe("image");
    expect(reviewNeed(review({ requestedFingerprint: "two" }))).toBe("update");
    expect(reviewNeed(review({}))).toBeNull();
    expect(reviewNeed(review({ current: null, approvalRequired: false }))).toBeNull();
  });
});

describe("reviewCandidates", () => {
  it("looks only at what a person's picker could use", () => {
    const plugin = {
      slots: {
        composer: { name: "composer", cardinality: "single", pickedBy: "person", composer: { text: "text" }, recommended: "chat", fillers: [] },
        harness: { name: "harness", cardinality: "single", pickedBy: "person", recommended: "one", fillers: [{ plugin: "two" }] },
        frames: { name: "frames", cardinality: "many", pickedBy: "space", recommended: "three", fillers: [] },
      },
    } as unknown as PluginDecl;
    expect([...reviewCandidates([plugin])].sort()).toEqual(["one", "two"]);
  });
});
