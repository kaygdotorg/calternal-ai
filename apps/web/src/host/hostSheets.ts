/**
 * Sheet configuration builders and item/record write actions for `HostApp`.
 * Derives add, edit, remove, board-move, and declared operation payloads strictly
 * from `s.declarations` with zero hardcoded app, kind, or field names.
 */
import { hostCall } from "./client";
import {
  canDirectChangeField,
  humanize,
  isStateSetOperation,
  needsVersion,
  operationFormFields,
  resolveBoardMoveOperation,
  rowTitle,
  valuesEqual,
  type DerivedAction,
} from "./format";
import type { FormFieldSpec } from "./HostFormSheet.svelte";
import type { ItemDetail, KindDecl, RecordData, RowData, SessionInfo } from "./types";

/** Configuration object rendered by [`HostFormSheet`]. */
export interface SheetConfig {
  title: string;
  submitLabel: string;
  fields?: FormFieldSpec[];
  omitEmptyOptional?: boolean;
  confirmText?: string;
  danger?: boolean;
  onsubmit: (values: Record<string, unknown>) => Promise<void>;
}

/** Build an add-item sheet from `kind.operations.add.fields`, preserving empty add forms. */
export function buildAddSheet(
  session: SessionInfo,
  kind: KindDecl,
  onCreated: (row: RowData) => void,
): SheetConfig | null {
  const addOp = kind.operations.add;
  if (!addOp) return null;
  const fields: FormFieldSpec[] = addOp.fields.map((name) => {
    const fdecl = kind.fields[name];
    return {
      name,
      label: humanize(name),
      type: fdecl?.type ?? "text",
      required: Boolean(fdecl?.required),
      choices: fdecl?.choices,
      itemType: fdecl?.itemType,
      value: fdecl?.default,
    };
  });
  return {
    title: `New ${kind.name}`,
    submitLabel: `Create ${kind.name}`,
    fields,
    omitEmptyOptional: true,
    onsubmit: async (vals) => {
      const res = await hostCall<{ changes: { id: string; version: number }[] }>(
        session,
        "s.write",
        { changes: [{ op: "add", kind: kind.qualified, fields: vals }] },
        `add-${crypto.randomUUID()}`,
      );
      const createdId = res.changes?.[0]?.id;
      if (createdId) {
        onCreated({
          id: createdId,
          kind: kind.qualified,
          fields: vals,
          computed: {},
          version: res.changes[0]?.version ?? 0,
        });
      }
    },
  };
}

/**
 * Build an edit-item sheet from the loaded `detail` and `kind.operations.change`.
 * Sends only changed writable fields, sends `body` only when explicitly edited,
 * and always submits `base: detail.version` so stale edits are detected.
 */
export function buildEditItemSheet(
  session: SessionInfo,
  row: RowData,
  detail: ItemDetail,
  kind: KindDecl,
  onSaved: () => void,
): SheetConfig {
  const changeOp = kind.operations.change;
  const restricted = changeOp && changeOp.fields.length > 0 ? new Set(changeOp.fields) : null;

  const editableFields: FormFieldSpec[] = Object.values(kind.fields)
    .filter((f) => !f.computed && (!restricted || restricted.has(f.name)))
    .map((f) => ({
      name: f.name,
      label: humanize(f.name),
      type: f.type,
      required: Boolean(f.required),
      choices: f.choices,
      itemType: f.itemType,
      value: detail.fields[f.name],
    }));

  const canEditBody =
    kind.page.some((p) => p.kind === "body") &&
    (!restricted || restricted.has("body"));
  const baseBody = detail.body ?? "";
  if (canEditBody) {
    editableFields.push({
      name: "__body__",
      label: "Notes",
      type: "long text",
      required: false,
      value: baseBody,
    });
  }

  const baseFields = detail.fields;
  const baseVersion = detail.version;

  return {
    title: `Edit ${kind.name}`,
    submitLabel: "Save",
    fields: editableFields,
    omitEmptyOptional: false,
    onsubmit: async (vals) => {
      const changedFields: Record<string, unknown> = {};
      let bodyVal: string | undefined;
      for (const [k, v] of Object.entries(vals)) {
        if (k === "__body__") {
          bodyVal = typeof v === "string" ? v : "";
        } else if (!valuesEqual(v, baseFields[k])) {
          changedFields[k] = v;
        }
      }
      const bodyChanged = canEditBody && bodyVal !== undefined && bodyVal !== baseBody;
      if (!Object.keys(changedFields).length && !bodyChanged) return;

      const change: Record<string, unknown> = {
        op: "change",
        item: row.id,
        fields: changedFields,
        base: baseVersion,
      };
      if (bodyChanged) change.body = bodyVal;
      await hostCall(session, "s.write", { changes: [change] }, `edit-${crypto.randomUUID()}`);
      onSaved();
    },
  };
}

/** Build a confirmation sheet to move an item to Trash. */
export function buildRemoveItemSheet(
  session: SessionInfo,
  row: RowData,
  kind: KindDecl,
  onRemoved: () => void,
): SheetConfig {
  const title = rowTitle(row, kind);
  return {
    title: `Trash ${kind.name}`,
    submitLabel: "Move to Trash",
    confirmText: `Move "${title}" to Trash?`,
    danger: true,
    onsubmit: async () => {
      await hostCall(session, "s.write", { changes: [{ op: "remove", item: row.id }] }, `rm-${crypto.randomUUID()}`);
      onRemoved();
    },
  };
}

/** Build a sheet to edit a verified record's body text. */
export function buildEditRecordSheet(session: SessionInfo, itemId: string, rec: RecordData): SheetConfig {
  return {
    title: "Edit record",
    submitLabel: "Save",
    fields: [{ name: "body", label: "Text", type: "long text", required: true, value: rec.body ?? "" }],
    onsubmit: async (vals) => {
      await hostCall(session, "s.write", {
        changes: [{ op: "change record", item: itemId, anchor: rec.anchor, record: { body: vals.body } }],
      });
    },
  };
}

/** Build a confirmation sheet to redact a record. */
export function buildRemoveRecordSheet(session: SessionInfo, itemId: string, rec: RecordData): SheetConfig {
  return {
    title: "Remove record",
    submitLabel: "Remove",
    confirmText: "Remove this record? It will be redacted from the view.",
    danger: true,
    onsubmit: async () => {
      await hostCall(session, "s.write", {
        changes: [{ op: "remove record", item: itemId, anchor: rec.anchor }],
      });
    },
  };
}

/**
 * Move an item across board lanes. Prefers a declared `set` operation matching
 * `field = value` (so multi-field transitions such as timestamps run intact),
 * falling back to direct `change` only when `field` is writable on `kind`.
 */
export async function moveItemField(
  session: SessionInfo,
  row: RowData,
  kind: KindDecl | null,
  field: string,
  value: string | boolean | null,
): Promise<void> {
  if (!kind) return;
  const declaredOp = resolveBoardMoveOperation(row, kind, field, value);
  if (declaredOp) {
    const assigns = declaredOp.assignments ?? (declaredOp.target ? [{ target: declaredOp.target }] : []);
    const targets = assigns.map((a) => a.target);
    const change: Record<string, unknown> = {
      op: "perform",
      item: row.id,
      operation: declaredOp.name,
      fields: {},
    };
    if (needsVersion(kind, targets)) change.base = row.version;
    await hostCall(session, "s.write", { changes: [change] }, `move-${crypto.randomUUID()}`);
    return;
  }
  if (!canDirectChangeField(kind, field)) return;
  const change: Record<string, unknown> = { op: "change", item: row.id, fields: { [field]: value } };
  if (needsVersion(kind, [field])) change.base = row.version;
  await hostCall(session, "s.write", { changes: [change] }, `move-${crypto.randomUUID()}`);
}

/** Execute a declared menu or primary action on `row`, opening a sheet when inputs or confirmation are needed. */
export async function runItemAction(
  session: SessionInfo,
  row: RowData,
  action: DerivedAction,
  openSheet: (config: SheetConfig) => void,
  onRemoved: () => void,
): Promise<void> {
  const op = action.operation;
  if (op.form === "remove") {
    openSheet(buildRemoveItemSheet(session, row, action.kind, onRemoved));
    return;
  }
  if (op.form === "set") {
    if (isStateSetOperation(op) && op.target) {
      const key = op.target.slice("state.".length);
      await hostCall(session, "s.state", { op: "set", item: row.id, key, value: op.value });
      return;
    }
    const assigns = op.assignments ?? (op.target ? [{ target: op.target, value: op.value, ask: op.value === "ask" }] : []);
    const targetFields = assigns.map((a) => a.target);
    const includeBase = needsVersion(action.kind, targetFields);
    const askEntries = assigns.filter((a) => a.ask);
    if (askEntries.length) {
      const fields: FormFieldSpec[] = askEntries.map((a) => {
        const fdecl = action.kind.fields[a.target];
        return {
          name: a.target,
          label: humanize(a.target),
          type: fdecl?.type ?? "text",
          required: true,
          choices: fdecl?.choices,
          itemType: fdecl?.itemType,
          value: row.fields[a.target],
        };
      });
      openSheet({
        title: action.label,
        submitLabel: action.label,
        fields,
        onsubmit: async (vals) => {
          const change: Record<string, unknown> = {
            op: "perform",
            item: row.id,
            operation: op.name,
            fields: vals,
          };
          if (includeBase) change.base = row.version;
          await hostCall(session, "s.write", { changes: [change] }, `perf-${crypto.randomUUID()}`);
        },
      });
      return;
    }
    const change: Record<string, unknown> = {
      op: "perform",
      item: row.id,
      operation: op.name,
      fields: {},
    };
    if (includeBase) change.base = row.version;
    await hostCall(session, "s.write", { changes: [change] }, `perf-${crypto.randomUUID()}`);
    return;
  }
  if (op.form === "change" && op.target) {
    const change: Record<string, unknown> = { op: "change", item: row.id, fields: { [op.target]: op.value } };
    if (needsVersion(action.kind, [op.target])) change.base = row.version;
    await hostCall(session, "s.write", { changes: [change] });
    return;
  }
  if (op.form === "code") {
    const fields = operationFormFields(op, row);
    const qualifiedOp = `${action.kind.plugin}.${action.kind.id}.${op.name}`;
    if (!fields.length) {
      await hostCall(session, qualifiedOp, { item: row.id }, `op-${crypto.randomUUID()}`);
      return;
    }
    openSheet({
      title: action.label,
      submitLabel: action.label,
      fields,
      onsubmit: async (vals) => {
        await hostCall(session, qualifiedOp, { item: row.id, ...vals }, `op-${crypto.randomUUID()}`);
      },
    });
  }
}
