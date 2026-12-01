import { describe, expect, it } from "vitest";
import { conversationLines, matchPending, type ConversationInput, type Line } from "./conversation";
import type { ItemRunState, PendingSend } from "./hostRuns";
import type { PluginDecl, RecordData } from "./types";

const ME = "me";
const at = (minute: number) => new Date(2026, 10, 19, 9, minute).getTime();
const mine = (anchor: string, minute: number, body: string, fields: Record<string, unknown> = {}): RecordData => ({
  anchor,
  author: ME,
  writer: { type: "person", account: ME, name: "Ada" },
  at: at(minute),
  body,
  fields,
});
const agent = (anchor: string, minute: number, body: string, run: string): RecordData => ({
  anchor,
  author: "run",
  writer: { type: "run", id: run, plugin: "harness", starter: { account: ME, name: "Ada" } },
  at: at(minute),
  body,
  fields: {},
  run,
});
const harness = { id: "harness", name: "Claude Code", icon: "claude" } as PluginDecl;
const input = (over: Partial<ConversationInput>): ConversationInput => ({
  records: [],
  pending: [],
  run: null,
  replyParts: {},
  entryKeys: {},
  viewer: { account: ME, name: "Ada" },
  plugins: [harness],
  ...over,
});
const entries = (lines: Line[]) => lines.filter((l) => l.t === "entry");
const pending = (key: string, text: string, after: string | null): PendingSend => ({ key, itemId: "i", text, after, at: at(3), accepted: false });
const running = (over: Partial<ItemRunState>): ItemRunState => ({
  key: "reply:k",
  id: "r1",
  itemId: "i",
  label: "Claude Code",
  slot: "harness",
  filler: "harness",
  fillerOp: "harness.runs.start",
  offset: 0,
  parts: [],
  status: "streaming",
  startedAt: at(4),
  ...over,
});

describe("conversationLines", () => {
  it("names each day once and groups one author's entries within five minutes", () => {
    const lines = conversationLines(input({ records: [mine("a", 0, "one"), mine("b", 4, "two"), mine("c", 20, "later")] }));
    expect(lines[0]).toMatchObject({ t: "day", text: "Thursday 19 November" });
    expect(entries(lines).map((l) => [l.first, l.last])).toEqual([[true, false], [false, true], [true, true]]);
  });

  it("draws an agent's record with its plugin's mark, who asked, and the kept tool steps", () => {
    const parts = [
      { kind: "tools" as const, calls: [{ id: "t", name: "Read", summary: "Read x", state: "done" as const }] },
      { kind: "text" as const, text: "Answer" },
    ];
    const [line] = entries(conversationLines(input({ records: [agent("a", 0, "Answer", "r1")], replyParts: { r1: parts } })));
    expect(line!.author).toMatchObject({ kind: "agent", name: "Claude Code", icon: "claude", askedBy: "Ada" });
    expect(line!.source === "record" && line!.parts).toBe(parts);
    // Edited words: the steps stand before what the record now says.
    const [edited] = entries(conversationLines(input({ records: [agent("a", 0, "Changed", "r1")], replyParts: { r1: parts } })));
    expect(edited!.source === "record" && edited!.parts?.at(-1)).toEqual({ kind: "text", text: "Changed" });
  });

  it("carries a quote with the quoted author's name", () => {
    const lines = conversationLines(input({ records: [mine("a", 0, "first"), mine("b", 1, "answer", { quote: "a" })] }));
    const second = entries(lines)[1]!;
    expect(second.source === "record" && second.quote).toEqual({ anchor: "a", author: "Ada", text: "first" });
  });

  it("quotes the words without their marks", () => {
    const lines = conversationLines(input({ records: [mine("a", 0, "Run `npm test`, **now**:\n\n```sh\nnpm test\n```"), mine("b", 1, "ok", { quote: "a" })] }));
    const second = entries(lines)[1]!;
    expect(second.source === "record" && second.quote?.text).toBe("Run npm test, now: npm test");
  });

  it("shows a waiting send until its record arrives, which keeps its key", () => {
    const wait = pending("send-1", "hello", null);
    const before = entries(conversationLines(input({ pending: [wait] })));
    expect(before.map((l) => [l.key, l.source, l.own])).toEqual([["send-1", "pending", true]]);
    const after = entries(conversationLines(input({ records: [mine("a", 3, "hello")], pending: [wait] })));
    expect(after.map((l) => l.source)).toEqual(["record"]);
    const settled = entries(conversationLines(input({ records: [mine("a", 3, "hello")], entryKeys: { a: "send-1" } })));
    expect(settled[0]!.key).toBe("send-1");
  });

  it("draws a live run until its reply is a record", () => {
    const live = entries(conversationLines(input({ run: running({}) })));
    expect(live.map((l) => [l.key, l.source])).toEqual([["reply:k", "run"]]);
    const replied = entries(conversationLines(input({ run: running({}), records: [agent("a", 4, "done", "r1")], entryKeys: { a: "reply:k" } })));
    expect(replied.map((l) => [l.key, l.source])).toEqual([["reply:k", "record"]]);
  });
});

describe("matchPending", () => {
  it("answers each send with one later record of the viewer's, or the one the host named", () => {
    const records = [mine("a", 0, "yes"), mine("b", 1, "yes"), mine("c", 2, "yes")];
    expect([...matchPending([pending("1", "yes", "a"), pending("2", "yes", "a")], records, ME)]).toEqual([["1", "b"], ["2", "c"]]);
    expect([...matchPending([{ ...pending("1", "other words", null), anchor: "c" }], records, ME)]).toEqual([["1", "c"]]);
    expect(matchPending([pending("1", "yes", "c")], records, ME).size).toBe(0);
    expect(matchPending([pending("1", "yes", null)], [agent("a", 0, "yes", "r")], ME).size).toBe(0);
  });
});
