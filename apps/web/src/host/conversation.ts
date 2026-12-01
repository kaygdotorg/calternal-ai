/**
 * Turns a records item's records, waiting sends and live run into the lines its conversation draws: day chips and entries grouped by author. Pure: `HostRecords` draws the result with the app's elements.
 * Nothing here names a plugin, a kind or a field beyond what the composer's checked bindings give.
 */
import type { EntryAuthor, QuoteData, ReplyPart } from "@calternal/ui";
import { dayKey, dayLabel, isOutsideRecord, plainExcerpt } from "./format";
import type { ItemRunState, PendingSend } from "./hostRuns";
import { replyText } from "./runs";
import type { PluginDecl, RecordData } from "./types";

/** Entries by one author within this long of each other are one group, ms. */
const GROUP_MS = 5 * 60_000;

/** One line of a conversation. */
export type Line =
  | { t: "day"; key: string; text: string }
  | ({ t: "entry"; key: string; author: EntryAuthor; own: boolean; first: boolean; last: boolean; at: number | null } & (
      | { source: "record"; record: RecordData; parts: ReplyPart[] | null; quote?: QuoteData & { anchor: string } }
      | { source: "pending"; pending: PendingSend; quote?: QuoteData & { anchor: string } }
      | { source: "run"; run: ItemRunState }
    ));

/** What a conversation is built from. */
export interface ConversationInput {
  records: RecordData[];
  pending: PendingSend[];
  run: ItemRunState | null;
  /** Kept parts of finished replies, by run. */
  replyParts: Record<string, ReplyPart[]>;
  /** Entry keys records took over from sends and live replies, by anchor. */
  entryKeys: Record<string, string>;
  viewer: { account: string; name: string };
  plugins: PluginDecl[];
}

/** Whether the viewer wrote `r` themselves (a run's record is the agent's, whoever started it). */
export function isOwnRecord(r: RecordData, account: string): boolean {
  return r.writer ? r.writer.type === "person" && r.writer.account === account : !r.run && r.author === account;
}

/**
 * The waiting sends that `records` now shows, as send key to record anchor: the record the host's answer named, else the viewer's first later record with the same words. Each record answers one send.
 * Cost: the records after each send's starting point, once per waiting send.
 */
export function matchPending(pending: PendingSend[], records: RecordData[], account: string): Map<string, string> {
  const found = new Map<string, string>();
  const taken = new Set<string>();
  for (const p of pending) {
    const from = p.after === null ? 0 : records.findIndex((r) => r.anchor === p.after) + 1;
    const hit =
      (p.anchor ? records.find((r) => r.anchor === p.anchor) : undefined) ??
      records.slice(from).find((r) => !taken.has(r.anchor) && isOwnRecord(r, account) && r.body === p.text);
    if (hit && !taken.has(hit.anchor)) {
      found.set(p.key, hit.anchor);
      taken.add(hit.anchor);
    }
  }
  return found;
}

/** Who a record is from, and the identity that groups it with its neighbours. */
export function recordAuthor(r: RecordData, plugins: Map<string, PluginDecl>): { author: EntryAuthor; group: string } {
  const writer = r.writer;
  if (writer?.type === "person") {
    return { author: { kind: "person", name: writer.name || r.author_name || writer.account }, group: `person:${writer.account}` };
  }
  if (writer?.type === "run") {
    const plugin = writer.plugin ? plugins.get(writer.plugin) : undefined;
    return {
      author: { kind: "agent", name: plugin?.name ?? "Agent", icon: plugin?.icon, askedBy: writer.starter.name ?? undefined },
      group: `run:${writer.plugin ?? writer.id}:${writer.starter.account}`,
    };
  }
  if (writer?.type === "outside") return { author: { kind: "outside", name: "Outside" }, group: "outside" };
  const name = r.author_name || (r.run ? "Agent" : r.author);
  return { author: { kind: r.run ? "agent" : "person", name }, group: r.run ? `run:${r.run}` : `author:${r.author}` };
}

/** The reply parts to draw for a record: those kept for its run, as long as their words are still the record's. */
function partsFor(r: RecordData, input: ConversationInput): ReplyPart[] | null {
  if (!r.run || r.body === null) return null;
  const kept = input.run?.id === r.run ? input.run.parts : input.replyParts[r.run];
  if (!kept?.some((p) => p.kind === "tools")) return null;
  if (replyText(kept).trim() === r.body.trim()) return kept;
  // The words differ (an edit, or a log read from part way): the steps stand before the stored words.
  const calls = kept.flatMap((p) => (p.kind === "tools" ? p.calls : []));
  return [{ kind: "tools", calls }, { kind: "text", text: r.body }];
}

/** Builds the conversation's lines. Cost: one pass over the records. */
export function conversationLines(input: ConversationInput): Line[] {
  const plugins = new Map(input.plugins.map((p) => [p.id, p]));
  const shown = input.records.filter((r) => !r.redacted);
  const byAnchor = new Map(shown.map((r) => [r.anchor, r]));
  const quoteOf = (anchor: unknown): (QuoteData & { anchor: string }) | undefined => {
    const q = typeof anchor === "string" ? byAnchor.get(anchor) : undefined;
    if (!q || isOutsideRecord(q)) return undefined;
    return { anchor: q.anchor, author: recordAuthor(q, plugins).author.name, text: plainExcerpt(q.body) };
  };

  type Draft = Extract<Line, { t: "entry" }> & { group: string };
  const entries: Draft[] = [];
  const runsSeen = new Set<string>();
  shown.forEach((r, i) => {
    const { author, group } = recordAuthor(r, plugins);
    if (r.run) runsSeen.add(r.run);
    entries.push({
      t: "entry",
      source: "record",
      // A record keeps the key of the waiting or live entry it replaced, so it stays the same element.
      key: input.entryKeys[r.anchor] ?? (r.anchor || `outside:${i}`),
      record: r,
      parts: partsFor(r, input),
      quote: quoteOf(r.fields?.quote),
      author,
      group,
      own: isOwnRecord(r, input.viewer.account),
      at: r.at,
      first: true,
      last: true,
    });
  });

  const answered = matchPending(input.pending, shown, input.viewer.account);
  for (const p of input.pending) {
    if (answered.has(p.key)) continue;
    entries.push({
      t: "entry",
      source: "pending",
      key: p.key,
      pending: p,
      quote: quoteOf(p.quote),
      author: { kind: "person", name: input.viewer.name },
      group: `person:${input.viewer.account}`,
      own: true,
      at: p.at,
      first: true,
      last: true,
    });
  }

  const run = input.run;
  if (run && !run.replied && !(run.id && runsSeen.has(run.id))) {
    const plugin = plugins.get(run.filler);
    entries.push({
      t: "entry",
      source: "run",
      key: run.key,
      run,
      author: { kind: "agent", name: run.label, icon: plugin?.icon, askedBy: input.viewer.name },
      group: `run:${run.filler}:${input.viewer.account}`,
      own: false,
      at: run.startedAt,
      first: true,
      last: true,
    });
  }

  const near = (a: Draft | undefined, b: Draft | undefined) =>
    !!a && !!b && a.group === b.group && a.author.kind !== "outside" && a.at !== null && b.at !== null &&
    dayKey(a.at) === dayKey(b.at) && Math.abs(b.at - a.at) < GROUP_MS;

  const lines: Line[] = [];
  let day = "";
  entries.forEach((e, i) => {
    const d = e.at === null ? "" : dayKey(e.at);
    if (d && d !== day) {
      lines.push({ t: "day", key: `day:${d}`, text: dayLabel(e.at) });
      day = d;
    }
    const { group: _group, ...line } = e;
    lines.push({ ...line, first: !near(entries[i - 1], e), last: !near(e, entries[i + 1]) });
  });
  return lines;
}
