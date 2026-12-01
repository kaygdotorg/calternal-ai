/**
 * Generic formatting, server-evaluated `when` filtering, computed field lookup,
 * slot filler resolution, typed group keys, board transition resolution, and
 * form/action derivation from `s.declarations`.
 * Contains zero hardcoded knowledge of any specific plugin, kind, or field name.
 */
import { parse, type Inline } from "@calternal/ui";
import type {
  CollectionDecl,
  FieldDecl,
  KindDecl,
  OperationDecl,
  OutsideRecordData,
  PluginDecl,
  QueryWindowResult,
  RecordData,
  RowData,
  SlotDecl,
} from "./types";

/** Convert a declaration identifier (`mark read`, `read through`) into a sentence-case label. */
export function humanize(name: string): string {
  const clean = name.replace(/[_-]+/g, " ").trim();
  if (!clean) return "";
  return clean[0]!.toUpperCase() + clean.slice(1);
}

/** Format an ISO timestamp or epoch milliseconds into a locale-aware clock time (12h or 24h per browser locale). */
export function formatClock(at: string | number | null | undefined): string {
  if (at === null || at === undefined || at === "") return "";
  const d = typeof at === "number" ? new Date(at) : new Date(at);
  if (Number.isNaN(d.getTime())) return "";
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}

/**
 * Format an ISO timestamp or epoch milliseconds into a compact relative label for sidebar/list rows
 * (`"now"`, `"5m"`, `"11h"`, `"Yesterday"`, `"3d"`, or a short locale date like `"23 Oct"`).
 */
export function formatRelativeTime(at: string | number | null | undefined): string {
  if (at === null || at === undefined || at === "") return "";
  const d = typeof at === "number" ? new Date(at) : new Date(at);
  if (Number.isNaN(d.getTime())) return "";
  const now = new Date();
  const diffMs = Math.max(0, now.getTime() - d.getTime());
  const diffMin = Math.floor(diffMs / 60_000);
  if (diffMin < 1) return "now";
  if (diffMin < 60) return `${diffMin}m`;
  const diffHr = Math.floor(diffMin / 60);
  const today = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  const target = new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  const diffDays = Math.round((today - target) / 86_400_000);
  if (diffHr < 24 && diffDays === 0) return `${diffHr}h`;
  if (diffDays === 1) return "Yesterday";
  if (diffDays > 1 && diffDays < 7) return `${diffDays}d`;
  return new Intl.DateTimeFormat(undefined, { day: "numeric", month: "short" }).format(d);
}

/** Calendar day key (`YYYY-MM-DD`) in the viewer's local timezone for grouping records. */
export function dayKey(at: string | number | null | undefined): string {
  if (at === null || at === undefined || at === "") return "";
  const d = typeof at === "number" ? new Date(at) : new Date(at);
  if (Number.isNaN(d.getTime())) return "";
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

const WEEKDAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/** A day as a page names it: the whole date (`Thursday 19 November`), with the year when it is not this one. */
export function dayLabel(at: string | number | null | undefined): string {
  if (at === null || at === undefined || at === "") return "";
  const d = typeof at === "number" ? new Date(at) : new Date(at);
  if (Number.isNaN(d.getTime())) return "";
  const year = d.getFullYear() === new Date().getFullYear() ? "" : ` ${d.getFullYear()}`;
  return `${WEEKDAYS[d.getDay()]} ${d.getDate()} ${MONTHS[d.getMonth()]}${year}`;
}

/** A message's words without their Markdown marks, on one run of text, for a quote. */
export function plainExcerpt(body: string): string {
  const words = (runs: Inline[]) => runs.map((r) => r.v).join("");
  return parse(body)
    .map((b) => (b.t === "ul" || b.t === "ol" ? b.v.map(words).join(" ") : b.t === "code" ? b.v : b.t === "img" ? b.alt : words(b.v)))
    .join(" ")
    .replace(/\s+/g, " ")
    .trim();
}

/** Read a field value from a row's `fields`, `computed`, or `state`. */
export function readRowValue(row: RowData, key: string): unknown {
  if (key.startsWith("state.")) {
    const k = key.slice("state.".length);
    return row.state?.[k] ?? row.computed?.[key];
  }
  if (key in row.fields) return row.fields[key];
  if (key in row.computed) return row.computed[key];
  return undefined;
}

/**
 * Check whether `operationName` is currently permitted on `row` according to the
 * host's server-evaluated `row.when` map.
 */
export function isOperationAllowed(operationName: string, row: RowData): boolean {
  if (row.when && operationName in row.when) {
    return Boolean(row.when[operationName]);
  }
  return true;
}

/**
 * Resolve the primary heading field name for `kind` from its declared `row:` list
 * (or first declared text field). Never falls back to hardcoded field names.
 */
export function rowHeadingField(kind?: KindDecl): string | null {
  if (!kind) return null;
  if (kind.row.length) {
    for (const col of kind.row) {
      const decl = kind.fields[col];
      if (!decl || decl.type === "text" || decl.type === "long text") return col;
    }
    return kind.row[0] ?? null;
  }
  for (const field of Object.values(kind.fields)) {
    if (field.type === "text" || field.type === "long text") return field.name;
  }
  return Object.keys(kind.fields)[0] ?? null;
}

/** Pick the primary display heading of a row from `kind.row` or declared text fields, with a neutral fallback. */
export function rowTitle(row: RowData, kind?: KindDecl): string {
  if (kind?.row.length) {
    for (const col of kind.row) {
      const decl = kind.fields[col];
      if (decl && decl.type !== "text" && decl.type !== "long text") continue;
      const v = readRowValue(row, col);
      if (typeof v === "string" && v.trim()) return v.trim();
    }
    for (const col of kind.row) {
      const decl = kind.fields[col];
      const formatted = formatFieldValue(readRowValue(row, col), decl);
      if (formatted) return formatted;
    }
  }
  if (kind) {
    for (const field of Object.values(kind.fields)) {
      if (field.type !== "text" && field.type !== "long text") continue;
      const v = readRowValue(row, field.name);
      if (typeof v === "string" && v.trim()) return v.trim();
    }
  }
  return "Untitled";
}

/** Extract a numeric badge from fields explicitly flagged `badge: true` in `s.declarations`. */
export function rowBadge(row: RowData, kind?: KindDecl): { value: number; name: string } | null {
  if (!kind) return null;
  for (const col of kind.row) {
    const decl = kind.fields[col];
    if (decl?.badge) {
      const v = readRowValue(row, col);
      if (typeof v === "number" && v > 0) return { value: v, name: col };
    }
  }
  return null;
}

/** Return a collision-free typed key for a group value (`false` vs `"false"`, `1` vs `"1"`, `null` vs `""`). */
export function typedGroupKey(key: unknown): string {
  if (key === null || key === undefined) return "null:";
  if (typeof key === "boolean") return `bool:${key}`;
  if (typeof key === "number") return `num:${key}`;
  if (typeof key === "string") return `str:${key}`;
  return `json:${JSON.stringify(key)}`;
}

/** Format a typed group key into a human-readable section heading. */
export function groupKeyLabel(key: unknown): string {
  if (key === null || key === undefined || key === "") return "Other";
  if (typeof key === "boolean") return key ? "Yes" : "No";
  if (typeof key === "number") return key.toLocaleString();
  if (typeof key === "string") return humanize(key);
  return formatFieldValue(key) || "Other";
}

/** Return true when `r` is an unverified outside-authored record. */
export function isOutsideRecord(r: RecordData): r is OutsideRecordData {
  return r.writer?.type === "outside" || r.body === null;
}

/** Return true only when `r` has a valid anchor and non-empty verified body text for quoting. */
export function canQuoteRecord(r: RecordData, composerSupportsQuote: boolean): boolean {
  if (!composerSupportsQuote) return false;
  if (isOutsideRecord(r)) return false;
  return Boolean(r.anchor && r.anchor.trim() && typeof r.body === "string" && r.body.trim().length > 0);
}

/** Deep value equality for comparing edited field values against their loaded snapshot. */
export function valuesEqual(a: unknown, b: unknown): boolean {
  const normA = a === undefined ? null : a;
  const normB = b === undefined ? null : b;
  if (normA === normB) return true;
  if (Array.isArray(normA) && Array.isArray(normB)) {
    return normA.length === normB.length && normA.every((v, i) => valuesEqual(v, normB[i]));
  }
  if (normA && normB && typeof normA === "object" && typeof normB === "object") {
    const ka = Object.keys(normA as Record<string, unknown>);
    const kb = Object.keys(normB as Record<string, unknown>);
    if (ka.length !== kb.length) return false;
    return ka.every((k) =>
      valuesEqual((normA as Record<string, unknown>)[k], (normB as Record<string, unknown>)[k]),
    );
  }
  return false;
}

/** Return whether updating any field in `fieldNames` requires supplying `base` (the loaded item version). */
export function needsVersion(kind: KindDecl, fieldNames: string[]): boolean {
  if (!kind.together?.length) return false;
  return kind.together.some((grp) => grp.some((f) => fieldNames.includes(f)));
}

/** Derived UI action ready to be rendered in a menu or toolbar. */
export interface DerivedAction {
  id: string;
  label: string;
  operation: OperationDecl;
  kind: KindDecl;
  danger?: boolean;
}

/** Return the menu/item operations applicable to `row` according to `kind.operations` and `row.when`. */
export function itemMenuActions(row: RowData, kind: KindDecl): DerivedAction[] {
  const out: DerivedAction[] = [];
  for (const op of Object.values(kind.operations)) {
    if (op.form === "add" || op.form === "change_record" || op.form === "remove_record" || op.form === "append_record") {
      continue;
    }
    if (op.form === "code" && !op.placement.includes("menu") && !op.placement.includes("primary")) continue;
    if (op.form === "set" && !op.placement.includes("menu") && !op.placement.includes("primary")) continue;
    if (!isOperationAllowed(op.name, row)) continue;
    if (op.form === "change") {
      for (const field of op.fields) {
        const fdecl = kind.fields[field];
        if (fdecl?.type === "yes/no") {
          const cur = Boolean(row.fields[field]);
          out.push({
            id: `change:${field}:${cur ? "no" : "yes"}`,
            label: cur ? `Un${field}` : humanize(field),
            operation: { ...op, target: field, value: !cur },
            kind,
          });
        }
      }
      continue;
    }
    out.push({
      id: op.name,
      label: humanize(op.name),
      operation: op,
      kind,
      danger: op.form === "remove",
    });
  }
  return out;
}

/** One form field derived strictly from `OperationDecl.inputs` or `KindDecl.fields`. */
export interface DerivedFormField {
  name: string;
  label: string;
  type: string;
  required: boolean;
  choices?: string[];
  itemType?: string;
  value?: unknown;
}

/**
 * Derive user-facing form fields from a coded operation's `inputs` declaration,
 * preserving `choices`, `itemType`, and current/default values.
 * Automatically omits the `item` target link (which is always supplied as `{ item: row.id }`).
 */
export function operationFormFields(op: OperationDecl, row?: RowData): DerivedFormField[] {
  const out: DerivedFormField[] = [];
  for (const [name, decl] of Object.entries<FieldDecl>(op.inputs ?? {})) {
    if (name === "item") continue;
    const raw = row && name in row.fields ? row.fields[name] : decl.default;
    out.push({
      name,
      label: humanize(name),
      type: decl.type || "text",
      required: Boolean(decl.required),
      choices: decl.choices,
      itemType: decl.itemType,
      value: raw,
    });
  }
  return out;
}

/** Resolved composer slot metadata from `s.declarations` (r10 `slot.composer` bindings). */
export interface ResolvedComposer {
  slot: SlotDecl;
  operation: OperationDecl;
  label: string;
  textInput: string;
  draftState: string | null;
  quoteInput: string | null;
}

/** Resolved person-picked secondary slot (e.g. a runner/harness slot) and its installed fillers. */
export interface ResolvedPickerSlot {
  slot: SlotDecl;
  label: string;
  fillers: { plugin: string; label: string; target: string }[];
}

/**
 * Find the composer operation for `kind` from `plugin.slots` using the host's
 * checked `slot.composer` bindings (r10). Zero heuristics or hardcoded names.
 */
export function resolveComposerSlot(plugin: PluginDecl, kind: KindDecl): ResolvedComposer | null {
  for (const slot of Object.values(plugin.slots)) {
    if (slot.cardinality !== "single" || !slot.composer) continue;
    const filler =
      slot.fillers.find((f) => f.plugin === slot.recommended && f.kind === "operation") ??
      slot.fillers.find((f) => f.kind === "operation");
    if (!filler) continue;
    const opName = filler.target.includes(".") ? filler.target.split(".").pop()! : filler.target;
    const op = kind.operations[opName];
    if (!op) continue;
    return {
      slot,
      operation: op,
      label: slot.label?.trim() || humanize(slot.name),
      textInput: slot.composer.text,
      draftState: slot.composer.draft,
      quoteInput: slot.composer.quote,
    };
  }
  return null;
}

/**
 * Find any other person-picked single slot on `plugin` that has installed operation fillers,
 * using the slot's declared `label` and each filler's declared `as` `label`.
 */
export function resolvePickerSlot(
  plugin: PluginDecl,
  excludeSlotName?: string,
): ResolvedPickerSlot | null {
  for (const slot of Object.values(plugin.slots)) {
    if (slot.name === excludeSlotName) continue;
    if (slot.cardinality !== "single" || slot.pickedBy !== "person") continue;
    const opFillers = slot.fillers.filter((f) => f.kind === "operation");
    // A slot with a recommended plugin is offered with no filler yet: the Owner may still have that plugin to approve.
    if (!opFillers.length && !slot.recommended) continue;
    return {
      slot,
      label: slot.label?.trim() || humanize(slot.name),
      fillers: opFillers.map((f) => ({
        plugin: f.plugin,
        label: f.label?.trim() || f.plugin,
        target: f.target,
      })),
    };
  }
  return null;
}

/**
 * Find the unambiguous viewer-state read-position binding on `kind`: a `set` operation with a
 * single `ask` assignment targeting `state.<key>` whose declared type is `"record anchor"`.
 * Returns `null` if none or more than one exists (never matches on operation or field names).
 */
export function resolveReadPositionStateKey(kind: KindDecl): string | null {
  const keys = new Set<string>();
  for (const op of Object.values(kind.operations)) {
    if (op.form !== "set") continue;
    const assigns = op.assignments ?? (op.target ? [{ target: op.target, value: op.value, ask: op.value === "ask" }] : []);
    if (assigns.length !== 1) continue;
    const a = assigns[0]!;
    if (!a.ask || !a.target.startsWith("state.")) continue;
    const key = a.target.slice("state.".length);
    if (kind.state[key]?.type === "record anchor") {
      keys.add(key);
    }
  }
  return keys.size === 1 ? [...keys][0]! : null;
}

/** Return whether `kind` declares records (so its item window mounts the records view). */
export function kindHasRecords(kind: KindDecl): boolean {
  return Object.keys(kind.records ?? {}).length > 0 || kind.page.some((p) => p.kind === "records");
}

/** Format any declared field or computed value into a concise human string. */
export function formatFieldValue(val: unknown, decl?: FieldDecl): string {
  if (val === null || val === undefined || val === "") return "";
  if (typeof val === "boolean") return val ? "Yes" : "No";
  if (Array.isArray(val)) return val.map((v) => formatFieldValue(v)).filter(Boolean).join(", ");
  if (typeof val === "number") return val.toLocaleString();
  if (typeof val === "string") {
    if (decl?.type === "date" || decl?.type === "when") {
      if (/^\d{4}-\d{2}-\d{2}$/.test(val)) {
        const d = new Date(`${val}T12:00:00Z`);
        if (!Number.isNaN(d.getTime())) {
          return new Intl.DateTimeFormat(undefined, { day: "numeric", month: "short", timeZone: "UTC" }).format(d);
        }
      }
      if (/^\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}/.test(val)) {
        const d = new Date(val.includes("T") ? val : val.replace(" ", "T"));
        if (!Number.isNaN(d.getTime())) {
          return new Intl.DateTimeFormat(undefined, { day: "numeric", month: "short", hour: "numeric", minute: "2-digit" }).format(d);
        }
      }
    }
    if (decl?.type === "time") {
      const d = new Date(val);
      if (!Number.isNaN(d.getTime())) {
        return new Intl.DateTimeFormat(undefined, { day: "numeric", month: "short", hour: "numeric", minute: "2-digit" }).format(d);
      }
    }
    if (decl?.choices?.length) return humanize(val);
    return val;
  }
  return String(val);
}

/** True when a `set` operation targets viewer `state.*` keys only (sent via `s.state`). */
export function isStateSetOperation(op: OperationDecl): boolean {
  if (op.form !== "set") return false;
  const assigns = op.assignments ?? (op.target ? [{ target: op.target, value: op.value }] : []);
  return assigns.length > 0 && assigns.every((a) => a.target.startsWith("state."));
}

/** Return the inline primary/swipe actions permitted on `row` according to `row.when` and `placement`. */
export function itemPrimaryActions(row: RowData, kind: KindDecl): DerivedAction[] {
  const out: DerivedAction[] = [];
  for (const op of Object.values(kind.operations)) {
    if (op.form !== "set" && op.form !== "code") continue;
    if (!op.placement.includes("primary") && !op.placement.includes("swipe")) continue;
    if (!isOperationAllowed(op.name, row)) continue;
    out.push({
      id: op.name,
      label: humanize(op.name),
      operation: op,
      kind,
    });
  }
  return out;
}

/** One board lane derived strictly from a `yes/no` or `choice` field schema. */
export interface BoardLane {
  id: string;
  label: string;
  value: string | boolean | null;
}

/** Derive board lanes and their order strictly from `kind.fields[fieldName]`. */
export function boardLanes(kind: KindDecl, fieldName: string): BoardLane[] {
  const decl = kind.fields[fieldName];
  if (!decl) return [];
  if (decl.type === "yes/no") {
    return [
      { id: "false", label: "No", value: false },
      { id: "true", label: "Yes", value: true },
    ];
  }
  if (decl.choices?.length) {
    return decl.choices.map((c) => ({ id: c, label: humanize(c), value: c }));
  }
  return [];
}

/**
 * Find a declared `set` operation on `kind` that transitions `field` to `targetValue`
 * and is currently permitted on `row` without requiring interactive `ask` inputs.
 */
export function resolveBoardMoveOperation(
  row: RowData,
  kind: KindDecl,
  field: string,
  targetValue: string | boolean | null,
): OperationDecl | null {
  for (const op of Object.values(kind.operations)) {
    if (op.form !== "set" || isStateSetOperation(op)) continue;
    if (!isOperationAllowed(op.name, row)) continue;
    const assigns =
      op.assignments ??
      (op.target ? [{ target: op.target, value: op.value, ask: op.value === "ask" }] : []);
    if (!assigns.length || assigns.some((a) => a.ask)) continue;
    const match = assigns.find((a) => a.target === field && !a.computed && valuesEqual(a.value, targetValue));
    if (match) return op;
  }
  return null;
}

/** Return true if `field` can be modified directly via `change` on `kind`. */
export function canDirectChangeField(kind: KindDecl, field: string): boolean {
  const decl = kind.fields[field];
  if (!decl || decl.computed) return false;
  const changeOp = kind.operations.change;
  if (changeOp) {
    return changeOp.fields.length === 0 || changeOp.fields.includes(field);
  }
  return kind.editable === "outside";
}

/** Formatted collection total entry, carrying an optional evaluation diagnostic. */
export interface FormattedTotal {
  key: string;
  label: string;
  value: string;
  error?: string;
}

/** Format declared collection totals and named-total diagnostics from `QueryWindowResult`. */
export function formatCollectionTotals(collection: CollectionDecl, result: QueryWindowResult): FormattedTotal[] {
  const out: FormattedTotal[] = [];
  const totalsArr = Array.isArray(result.totals) ? result.totals : [];
  if (collection.totals?.length && totalsArr.length) {
    collection.totals.forEach((t, i) => {
      const v = totalsArr[i];
      if (v === undefined || v === null) return;
      const label = t.field ? `${humanize(t.function)} ${humanize(t.field)}` : humanize(t.function);
      out.push({ key: `t:${i}:${t.function}:${t.field ?? ""}`, label, value: formatFieldValue(v) });
    });
  }
  const seenNamed = new Set<string>();
  const errors = result.namedTotalErrors ?? {};
  for (const name of collection.namedTotals ?? []) {
    seenNamed.add(name);
    const err = errors[name];
    if (err) {
      out.push({ key: name, label: humanize(name), value: "", error: err });
      continue;
    }
    const v = result.namedTotals?.[name];
    if (v !== undefined && v !== null) {
      out.push({ key: name, label: humanize(name), value: formatFieldValue(v) });
    }
  }
  for (const [name, err] of Object.entries(errors)) {
    if (seenNamed.has(name) || !err) continue;
    out.push({ key: name, label: humanize(name), value: "", error: err });
  }
  return out;
}

/** Validate an RFC 5545 RRULE string (`FREQ=...` plus optional standard parameters). */
export function validateRrule(raw: string): string | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;
  const parts = trimmed.split(";").filter(Boolean);
  let hasFreq = false;
  for (const part of parts) {
    const eq = part.indexOf("=");
    if (eq <= 0) return "Use KEY=VALUE pairs separated by semicolons (for example FREQ=WEEKLY;INTERVAL=1).";
    const key = part.slice(0, eq).toUpperCase();
    const val = part.slice(eq + 1).toUpperCase();
    if (key === "FREQ") {
      if (!["DAILY", "WEEKLY", "MONTHLY", "YEARLY"].includes(val)) {
        return "FREQ must be DAILY, WEEKLY, MONTHLY, or YEARLY.";
      }
      hasFreq = true;
    } else if (key === "INTERVAL" || key === "COUNT") {
      if (!/^[1-9]\d*$/.test(val)) return `${key} must be a positive whole number.`;
    } else if (key === "BYDAY") {
      if (!/^([+-]?\d?(MO|TU|WE|TH|FR|SA|SU))(,[+-]?\d?(MO|TU|WE|TH|FR|SA|SU))*$/.test(val)) {
        return "BYDAY must list weekday codes such as MO,WE,FR.";
      }
    } else if (key === "BYMONTHDAY") {
      if (!/^([+-]?([1-9]|[12]\d|3[01]))(,[+-]?([1-9]|[12]\d|3[01]))*$/.test(val)) {
        return "BYMONTHDAY must list day numbers between 1 and 31.";
      }
    } else if (key === "UNTIL") {
      if (!/^\d{8}(T\d{6}Z?)?$/.test(val)) return "UNTIL must use YYYYMMDD or YYYYMMDDTHHMMSSZ.";
    }
  }
  return hasFreq ? null : "Repeat rule must include FREQ=DAILY, WEEKLY, MONTHLY, or YEARLY.";
}
