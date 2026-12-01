/**
 * Agent run log decoder, the reply it builds, and session persistence for mid-run reloads. The host's `run_log` stdout frames carry the provider adapter's NDJSON events (docs/provider-protocol.md): reply text, tool steps,
 * errors and the turn's outcome. Lines are buffered with a bound and offsets are saved only at line ends, so a multi-byte character split across chunks is never lost on reload.
 */
import type { ReplyPart, ToolCallData, ToolState } from "@calternal/ui";
import type { RunLogChunk } from "./types";

const MAX_PENDING_BYTES = 256 * 1024;
/** The most tool steps one reply keeps, the adapter's own bound on pending steps. */
const MAX_TOOL_CALLS = 128;
const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

/** Where a run stands for the person watching it. */
export type RunUiState = "starting" | "streaming" | "stopping" | "stopped" | "failed" | "lost";

const RESUMABLE_STATUSES = new Set<RunUiState>(["starting", "streaming", "stopping"]);

/** Whether a run in this state is still going. */
export const runIsActive = (status: RunUiState): boolean => RESUMABLE_STATUSES.has(status);

/** One decoded adapter event that changes what the person sees. */
export type RunEvent =
  | { type: "text"; text: string }
  | { type: "tool"; id: string; name: string; summary: string; state?: ToolState; bytes?: number }
  | { type: "error"; message: string }
  | { type: "done"; outcome: string };

/** Run state persisted across page reloads so an active run resumes from its last line-safe offset. */
export interface PersistedRun {
  id: string;
  itemId: string;
  label: string;
  slot: string;
  filler: string;
  fillerOp: string;
  offset: number;
  parts: ReplyPart[];
  status: RunUiState;
  promptLink?: string;
}

/** Result of feeding one `run_log` batch into [`RunLogParser`]. */
export interface ParsedRunBatch {
  /** The events on the lines this batch completed, in order. */
  events: RunEvent[];
  /** Last chunk offset at a completed line boundary (safe to persist and resume from). */
  safeOffset: number;
  /** True once an `exit` chunk has been observed. */
  exited: boolean;
  exitCode: number | null;
}

/** Reads one adapter event object into a [`RunEvent`], or nothing for an event the conversation does not show. */
function runEvent(value: unknown): RunEvent | null {
  if (!value || typeof value !== "object") return null;
  const e = value as Record<string, unknown>;
  const text = (key: string) => (typeof e[key] === "string" ? (e[key] as string) : null);
  switch (e.type) {
    case "text_delta": {
      const t = text("text");
      return t === null ? null : { type: "text", text: t };
    }
    case "tool_started":
    case "tool_output":
    case "tool_finished": {
      const id = text("id");
      const name = text("name");
      if (!id || !name) return null;
      return {
        type: "tool",
        id,
        name,
        summary: text("summary") ?? "",
        ...(e.type === "tool_started" ? { state: "running" as const } : {}),
        ...(e.type === "tool_finished" ? { state: e.failed === true ? ("failed" as const) : ("done" as const) } : {}),
        ...(e.type === "tool_output" && typeof e.bytes === "number" ? { bytes: e.bytes } : {}),
      };
    }
    case "error":
      return { type: "error", message: text("message") ?? "The agent reported an error." };
    case "done":
      return { type: "done", outcome: text("outcome") ?? "outcome_unknown" };
    default:
      return null;
  }
}

/**
 * Stateful byte-buffered NDJSON parser for `run_log` stdout chunks.
 * - Buffers raw bytes (not decoded strings) so UTF-8 code points split across chunks decode intact.
 * - Caps any single unterminated line at `MAX_PENDING_BYTES` and discards through the next `\n`.
 * - Tracks `safeOffset` only at completed line boundaries so reload replays any partial trailing line.
 */
export class RunLogParser {
  private readonly decoder = new TextDecoder("utf-8", { fatal: false });
  private pending = new Uint8Array(0);
  private discarding = false;
  private safeOffset: number;

  constructor(initialSafeOffset = 0) {
    this.safeOffset = initialSafeOffset;
  }

  /** Feed one batch of `run_log` chunks and return the decoded events plus the latest line-safe offset. */
  feed(chunks: RunLogChunk[]): ParsedRunBatch {
    const events: RunEvent[] = [];
    let exited = false;
    let exitCode: number | null = null;

    for (const chunk of chunks) {
      if (chunk.event === "exit") {
        exited = true;
        exitCode = chunk.code ?? null;
        this.pending = new Uint8Array(0);
        this.discarding = false;
        this.safeOffset = chunk.offset;
        continue;
      }
      if (chunk.event !== "data" || chunk.stream !== "stdout") {
        if (this.pending.length === 0 && !this.discarding) {
          this.safeOffset = chunk.offset;
        }
        continue;
      }

      let bytes: Uint8Array;
      try {
        const bin = atob(chunk.bytes);
        bytes = new Uint8Array(bin.length);
        for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
      } catch {
        continue;
      }

      let start = 0;
      if (this.discarding) {
        const nl = bytes.indexOf(0x0a);
        if (nl < 0) continue;
        this.discarding = false;
        start = nl + 1;
      }

      while (start < bytes.length) {
        const nl = bytes.indexOf(0x0a, start);
        if (nl < 0) {
          const tail = bytes.subarray(start);
          if (this.pending.length + tail.length > MAX_PENDING_BYTES) {
            this.pending = new Uint8Array(0);
            this.discarding = true;
          } else {
            const merged = new Uint8Array(this.pending.length + tail.length);
            merged.set(this.pending, 0);
            merged.set(tail, this.pending.length);
            this.pending = merged;
          }
          break;
        }

        const slice = bytes.subarray(start, nl);
        let lineBytes: Uint8Array;
        if (this.pending.length > 0) {
          if (this.pending.length + slice.length > MAX_PENDING_BYTES) {
            this.pending = new Uint8Array(0);
            start = nl + 1;
            continue;
          }
          lineBytes = new Uint8Array(this.pending.length + slice.length);
          lineBytes.set(this.pending, 0);
          lineBytes.set(slice, this.pending.length);
          this.pending = new Uint8Array(0);
        } else {
          lineBytes = slice;
        }

        const line = this.decoder.decode(lineBytes).trim();
        if (line) {
          try {
            const event = runEvent((JSON.parse(line) as { event?: unknown }).event);
            if (event) events.push(event);
          } catch {
            // Ignore non-JSON stdout lines.
          }
        }
        start = nl + 1;
      }

      if (this.pending.length === 0 && !this.discarding) {
        this.safeOffset = chunk.offset;
      }
    }

    return { events, safeOffset: this.safeOffset, exited, exitCode };
  }
}

/**
 * Adds decoded events to a reply: text joins the last text part, consecutive tool steps share one part, and a later event about a step updates it where it stands. Returns the same array when nothing changed.
 * Cost: linear in the parts for each tool event; text is appended to the last part.
 */
export function applyRunEvents(parts: ReplyPart[], events: RunEvent[]): ReplyPart[] {
  let next = parts;
  const own = () => (next === parts ? (next = parts.slice()) : next);
  for (const e of events) {
    if (e.type === "text") {
      if (!e.text) continue;
      const list = own();
      const last = list[list.length - 1];
      if (last?.kind === "text") list[list.length - 1] = { kind: "text", text: last.text + e.text };
      else list.push({ kind: "text", text: e.text });
    } else if (e.type === "tool") {
      const at = next.findIndex((p) => p.kind === "tools" && p.calls.some((c) => c.id === e.id));
      const { type: _type, ...change } = e;
      if (at >= 0) {
        const list = own();
        const part = list[at] as Extract<ReplyPart, { kind: "tools" }>;
        list[at] = { kind: "tools", calls: part.calls.map((c) => (c.id === e.id ? { ...c, ...change } : c)) };
      } else {
        if (next.reduce((n, p) => n + (p.kind === "tools" ? p.calls.length : 0), 0) >= MAX_TOOL_CALLS) continue;
        const call: ToolCallData = { state: "running", ...change };
        const list = own();
        const last = list[list.length - 1];
        if (last?.kind === "tools") list[list.length - 1] = { kind: "tools", calls: [...last.calls, call] };
        else list.push({ kind: "tools", calls: [call] });
      }
    }
  }
  return next;
}

/** Marks every step still running as stopped: its run ended before the step reported a result. */
export function stopRunningTools(parts: ReplyPart[]): ReplyPart[] {
  if (!parts.some((p) => p.kind === "tools" && p.calls.some((c) => c.state === "running"))) return parts;
  return parts.map((p) =>
    p.kind === "tools" ? { kind: "tools", calls: p.calls.map((c) => (c.state === "running" ? { ...c, state: "stopped" as const } : c)) } : p,
  );
}

/** The reply's written text, as the host stores it: every text part in order. */
export const replyText = (parts: ReplyPart[]): string => parts.map((p) => (p.kind === "text" ? p.text : "")).join("");

const runStorageKey = (space: string, itemId: string) => `calternal.host.run.${space}.${itemId}`;
const openItemKey = (space: string) => `calternal.host.open.${space}`;

const TOOL_STATES = new Set<ToolState>(["running", "done", "failed", "stopped"]);

function validPart(raw: unknown): raw is ReplyPart {
  if (!raw || typeof raw !== "object") return false;
  const p = raw as Record<string, unknown>;
  if (p.kind === "text") return typeof p.text === "string";
  return (
    p.kind === "tools" &&
    Array.isArray(p.calls) &&
    p.calls.every((c: Record<string, unknown>) =>
      !!c && typeof c.id === "string" && typeof c.name === "string" && typeof c.summary === "string" && TOOL_STATES.has(c.state as ToolState),
    )
  );
}

/** Validate a stored [`PersistedRun`] against the expected item ID before resuming. */
export function validatePersistedRun(raw: unknown, expectedItemId: string): PersistedRun | null {
  if (!raw || typeof raw !== "object") return null;
  const r = raw as Record<string, unknown>;
  if (typeof r.id !== "string" || !UUID_RE.test(r.id)) return null;
  if (r.itemId !== expectedItemId) return null;
  if (typeof r.offset !== "number" || !Number.isInteger(r.offset) || r.offset < 0) return null;
  if (!Array.isArray(r.parts) || !r.parts.every(validPart)) return null;
  if (typeof r.label !== "string" || !r.label.trim()) return null;
  if (typeof r.slot !== "string" || typeof r.filler !== "string" || typeof r.fillerOp !== "string") return null;
  if (typeof r.status !== "string" || !RESUMABLE_STATUSES.has(r.status as RunUiState)) return null;
  if (r.promptLink !== undefined && typeof r.promptLink !== "string") return null;
  return {
    id: r.id,
    itemId: r.itemId,
    label: r.label,
    slot: r.slot,
    filler: r.filler,
    fillerOp: r.fillerOp,
    offset: r.offset,
    parts: r.parts as ReplyPart[],
    status: r.status as RunUiState,
    promptLink: r.promptLink as string | undefined,
  };
}

/** Load and validate a persisted in-flight run for `itemId` from `sessionStorage`. */
export function loadPersistedRun(space: string, itemId: string): PersistedRun | null {
  try {
    const raw = sessionStorage.getItem(runStorageKey(space, itemId));
    if (!raw) return null;
    const validated = validatePersistedRun(JSON.parse(raw), itemId);
    if (!validated) clearPersistedRun(space, itemId);
    return validated;
  } catch {
    clearPersistedRun(space, itemId);
    return null;
  }
}

/** Save a line-safe in-flight run checkpoint to `sessionStorage` so reload resumes cleanly. */
export function savePersistedRun(space: string, run: PersistedRun): void {
  try {
    sessionStorage.setItem(runStorageKey(space, run.itemId), JSON.stringify(run));
  } catch {
    // ignore storage errors
  }
}

/** Remove any persisted run state for `itemId`. */
export function clearPersistedRun(space: string, itemId: string): void {
  try {
    sessionStorage.removeItem(runStorageKey(space, itemId));
  } catch {
    // ignore storage errors
  }
}

/** Remember the currently open item ID across page reloads. */
export function saveLastOpenItem(space: string, itemId: string | null): void {
  try {
    if (itemId) sessionStorage.setItem(openItemKey(space), itemId);
    else sessionStorage.removeItem(openItemKey(space));
  } catch {
    // ignore storage errors
  }
}

/** Load the last open item ID for `space` from `sessionStorage`. */
export function loadLastOpenItem(space: string): string | null {
  try {
    const id = sessionStorage.getItem(openItemKey(space));
    return id && UUID_RE.test(id) ? id : null;
  } catch {
    return null;
  }
}
