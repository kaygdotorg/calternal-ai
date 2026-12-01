import { describe, expect, it } from "vitest";
import { applyRunEvents, replyText, RunLogParser, stopRunningTools, validatePersistedRun } from "./runs";
import type { RunLogChunk } from "./types";

const chunk = (offset: number, text: string): RunLogChunk => ({
  offset,
  event: "data",
  stream: "stdout",
  bytes: btoa(String.fromCharCode(...new TextEncoder().encode(text))),
});
const line = (event: Record<string, unknown>) => `${JSON.stringify({ version: 1, seq: 1, event })}\n`;

describe("RunLogParser", () => {
  it("reads text, tool steps, errors and the outcome in order, across split chunks", () => {
    const all =
      line({ type: "text_delta", text: "Héllo " }) +
      line({ type: "reasoning_delta", text: "hidden" }) +
      line({ type: "tool_started", id: "a", name: "Read", summary: "Read notes.md" }) +
      line({ type: "tool_output", id: "a", name: "Read", summary: "Read notes.md", bytes: 11 }) +
      line({ type: "tool_finished", id: "a", name: "Read", summary: "Read notes.md", failed: false, detail: "done" }) +
      line({ type: "error", code: "rate_limit", class: "usage_limit", message: "Limit reached." }) +
      line({ type: "done", outcome: "failed" });
    const bytes = new TextEncoder().encode(all);
    const raw = (from: number, to: number, offset: number): RunLogChunk => ({
      offset,
      event: "data",
      stream: "stdout",
      bytes: btoa(String.fromCharCode(...bytes.subarray(from, to))),
    });
    // The first cut falls inside the two bytes of "é".
    const cut = all.indexOf("é") + 20;
    const parser = new RunLogParser();
    const first = parser.feed([raw(0, 5, 1)]);
    expect(first).toMatchObject({ events: [], safeOffset: 0 });
    const rest = parser.feed([raw(5, cut, 2), raw(cut, bytes.length, 3)]);
    expect(rest.safeOffset).toBe(3);
    expect(rest.events.map((e) => e.type)).toEqual(["text", "tool", "tool", "tool", "error", "done"]);
    expect(rest.events[0]).toEqual({ type: "text", text: "Héllo " });
    expect(rest.events.at(-1)).toEqual({ type: "done", outcome: "failed" });
  });

  it("ignores lines that are not events", () => {
    expect(new RunLogParser().feed([chunk(1, "not json\n{\"host_call\":{}}\n")]).events).toEqual([]);
  });
});

describe("applyRunEvents", () => {
  it("joins text, groups consecutive steps and updates a step where it stands", () => {
    const parts = applyRunEvents([], [
      { type: "text", text: "Looking. " },
      { type: "text", text: "Now.\n\n" },
      { type: "tool", id: "a", name: "Read", summary: "Read x", state: "running" },
      { type: "tool", id: "b", name: "Bash", summary: "Run npm", state: "running" },
      { type: "tool", id: "a", name: "Read", summary: "Read x", bytes: 4 },
      { type: "tool", id: "a", name: "Read", summary: "Read x", state: "done" },
      { type: "text", text: "Done." },
    ]);
    expect(parts.map((p) => p.kind)).toEqual(["text", "tools", "text"]);
    expect(parts[1]).toEqual({
      kind: "tools",
      calls: [
        { id: "a", name: "Read", summary: "Read x", state: "done", bytes: 4 },
        { id: "b", name: "Bash", summary: "Run npm", state: "running" },
      ],
    });
    expect(replyText(parts)).toBe("Looking. Now.\n\nDone.");
    const stopped = stopRunningTools(parts);
    expect(stopped[1]).toMatchObject({ calls: [{ state: "done" }, { state: "stopped" }] });
    expect(stopRunningTools(stopped)).toBe(stopped);
  });

  it("keeps the same array when nothing changes and bounds the steps", () => {
    const parts = applyRunEvents([], [{ type: "text", text: "a" }]);
    expect(applyRunEvents(parts, [{ type: "done", outcome: "done" }])).toBe(parts);
    const many = applyRunEvents([], Array.from({ length: 200 }, (_, i) => ({ type: "tool" as const, id: `t${i}`, name: "Read", summary: "" })));
    expect(many[0]).toMatchObject({ kind: "tools" });
    expect(many[0]!.kind === "tools" && many[0]!.calls.length).toBe(128);
  });
});

describe("validatePersistedRun", () => {
  const run = {
    id: "00000000-0000-7000-8000-000000000001",
    itemId: "item",
    label: "Claude Code",
    slot: "harness",
    filler: "f",
    fillerOp: "f.runs.start",
    offset: 3,
    parts: [{ kind: "text", text: "a" }],
    status: "streaming",
  };
  it("accepts a stored checkpoint and refuses a damaged or finished one", () => {
    expect(validatePersistedRun(run, "item")).toMatchObject({ offset: 3 });
    expect(validatePersistedRun(run, "other")).toBeNull();
    expect(validatePersistedRun({ ...run, status: "stopped" }, "item")).toBeNull();
    expect(validatePersistedRun({ ...run, parts: [{ kind: "tools", calls: [{ id: 1 }] }] }, "item")).toBeNull();
    expect(validatePersistedRun({ ...run, parts: undefined, text: "a" }, "item")).toBeNull();
  });
});
