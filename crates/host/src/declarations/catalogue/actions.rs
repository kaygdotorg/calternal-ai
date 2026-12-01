//! Action form descriptions derived from the compiled operation.

use calternal_format::{self as format, Field, FieldType, Kind, Operation, OperationForm};
use serde_json::{Value, json};

use super::{available, schema, unavailable};

/// Which admitted data supplies an action's target.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Target {
    /// No stored row is required.
    Creation,
    /// An authorized item is required.
    Item,
    /// An admitted item and a verified record are required.
    Record,
}

impl Target {
    fn name(self) -> &'static str {
        match self {
            Self::Creation => "creation",
            Self::Item => "item",
            Self::Record => "record",
        }
    }
}

/// Resolve the same target scope used by the action transport.
pub(crate) fn target(operation: &Operation) -> Target {
    use OperationForm::*;
    match &operation.form {
        Add { .. } => Target::Creation,
        ChangeRecord { .. } | RemoveRecord => Target::Record,
        Code if operation.inputs.contains_key("record") => Target::Record,
        Code if !operation.inputs.contains_key("item") => Target::Creation,
        _ => Target::Item,
    }
}

/// Whether the current host admits this checked operation form.
pub(crate) fn supported(operation: &Operation, code: bool) -> bool {
    match &operation.form {
        OperationForm::Open(_) | OperationForm::Timer { .. } | OperationForm::Duplicate => false,
        OperationForm::Code => {
            code && operation.condition.is_none() && !operation.inputs.contains_key("record")
        }
        _ => true,
    }
}

pub(super) fn action(
    owner: &str,
    id: &str,
    kind: &Kind,
    operation: &Operation,
    code: bool,
    readable: impl Fn(&str) -> bool,
) -> Value {
    use OperationForm::*;
    let target = target(operation);
    let qualified = format!("{id}.{}", operation.name);
    let binding = binding(kind, operation);
    let inputs: Vec<_> = binding
        .inputs
        .iter()
        .filter(|(id, _, _)| *id != "body")
        .filter(|(_, field, _)| schema::type_visible(field.result_type(), &readable))
        .map(|(id, field, prefill)| {
            let mut view = schema::field(owner, id, field, field.result_type());
            if let Some(source) = prefill {
                view["prefill"] = json!({"type":"field","id":source});
            }
            view
        })
        .collect();
    let icon = operation.icon.as_deref();
    let label = operation.label.as_deref().unwrap_or(&operation.name);
    let placements = if operation.placements.is_empty() {
        match operation.form {
            Add { .. } => json!(["add"]),
            AppendRecord(_) => json!(["append"]),
            Change(_) | Remove | Duplicate | ChangeRecord { .. } | RemoveRecord => json!(["menu"]),
            _ => json!([]),
        }
    } else {
        json!(operation.placements)
    };
    let availability = if supported(operation, code) {
        available()
    } else {
        unavailable("The declared operation cannot run on this host.")
    };
    let mut invocation = json!({
        "transport":binding.transport,"route":binding.route,
        "kind":(target == Target::Creation).then_some(id),
        "item":(target != Target::Creation).then_some("item"),
        "record":(target == Target::Record).then_some(if operation.is_coded() {"record"} else {"anchor"}),
        "body":binding.body,"base":binding.base,
        "writable":binding.writable,
    });
    if operation.is_coded() || matches!(operation.form, Set(_) | Open(_) | Timer { .. }) {
        invocation["operation"] = json!(qualified);
    }
    json!({"id":qualified,"label":label,"icon":icon,"placements":placements,
        "inputs":inputs,"scope":target.name(),"invocation":invocation,"availability":availability})
}

struct Binding<'a> {
    transport: &'static str,
    route: &'static str,
    base: &'static str,
    body: Option<&'static str>,
    writable: Vec<&'a str>,
    inputs: Vec<(&'a str, &'a Field, Option<&'a str>)>,
}

fn binding<'a>(kind: &'a Kind, operation: &'a Operation) -> Binding<'a> {
    use OperationForm::*;
    let mut binding = Binding {
        transport: "s.write",
        route: "",
        base: "none",
        body: None,
        writable: Vec::new(),
        inputs: Vec::new(),
    };
    match &operation.form {
        Add { fields, .. } => {
            binding.route = "add";
            binding.body = Some("body");
            binding.inputs = selected(
                &kind.fields,
                operation.explicit_fields.then_some(fields.as_slice()),
                false,
            );
        }
        Change(fields) => {
            binding.route = "change";
            binding.body = fields
                .as_ref()
                .is_none_or(|fields| fields.iter().any(|field| field == "body"))
                .then_some("body");
            binding.inputs = selected(&kind.fields, fields.as_deref(), true);
            binding.base = "loaded";
        }
        Remove => binding.route = "remove",
        Duplicate => binding.route = "duplicate",
        AppendRecord(fields) => {
            binding.route = "append record";
            binding.body = Some("record.body");
            binding.inputs = selected(
                &kind.records,
                operation.explicit_fields.then_some(fields.as_slice()),
                false,
            );
        }
        ChangeRecord { fields, .. } => {
            binding.route = "change record";
            binding.body = Some("record.body");
            binding.inputs = selected(
                &kind.records,
                operation.explicit_fields.then_some(fields.as_slice()),
                true,
            );
        }
        RemoveRecord => binding.route = "remove record",
        Set(assignments) => {
            let state = assignments.iter().all(|assignment| assignment.state);
            if state {
                binding.transport = "s.state";
            }
            binding.route = "perform";
            binding.writable = assignments
                .iter()
                .map(|assignment| assignment.target.as_str())
                .collect();
            binding.inputs = assignments
                .iter()
                .filter(|assignment| assignment.value.is_none())
                .filter_map(|assignment| {
                    let id = assignment.target.as_str();
                    let schema = if assignment.state {
                        &kind.state
                    } else {
                        &kind.fields
                    };
                    Some((id, schema.get(id)?, None))
                })
                .collect();
            if !state
                && kind
                    .together
                    .iter()
                    .flatten()
                    .any(|field| binding.writable.contains(&field.as_str()))
            {
                binding.base = "required";
            }
        }
        Code => {
            binding.transport = "s.call";
            binding.route = "operation";
            binding.inputs = operation
                .ordered_inputs()
                .filter(|(id, _)| !matches!(id.as_str(), "item" | "record"))
                .map(|(id, input)| (id.as_str(), input, None))
                .collect();
        }
        Open(_) => {
            binding.transport = "s.open";
            binding.route = "open";
        }
        Timer { .. } => {
            binding.transport = "timer";
            binding.route = "trigger";
        }
    }
    if matches!(
        operation.form,
        Add { .. } | Change(_) | AppendRecord(_) | ChangeRecord { .. }
    ) {
        binding.writable = binding.inputs.iter().map(|(id, _, _)| *id).collect();
    }
    binding
}

fn selected<'a>(
    schema: &'a std::collections::BTreeMap<String, Field>,
    requested: Option<&'a [String]>,
    prefill: bool,
) -> Vec<(&'a str, &'a Field, Option<&'a str>)> {
    let fields = match requested {
        Some(requested) => requested
            .iter()
            .filter_map(|id| Some((id, schema.get(id)?)))
            .collect(),
        None => format::ordered_fields(schema).collect::<Vec<_>>(),
    };
    fields
        .into_iter()
        .filter(|(_, field)| {
            field
                .field_type
                .as_ref()
                .is_some_and(|kind| *kind != FieldType::Data)
                && !field.from_metadata
                && field.sidecar.is_none()
        })
        .map(|(id, field)| (id.as_str(), field, prefill.then_some(id.as_str())))
        .collect()
}

/// Build applicability for one known target scope from checked row conditions.
pub(crate) fn applicability(
    id: &str,
    kind: &Kind,
    target_scope: Target,
    conditions: &std::collections::BTreeMap<String, bool>,
    can_write: bool,
    code: bool,
) -> Value {
    let mut entries = serde_json::Map::new();
    if can_write {
        let mut insert = |operation: &Operation| {
            if target(operation) != target_scope || !supported(operation, code) {
                return;
            }
            if operation.condition.is_some() && !conditions.contains_key(&operation.name) {
                return;
            }
            let allowed = conditions.get(&operation.name).copied().unwrap_or(true);
            entries.insert(
                format!("{id}.{}", operation.name),
                json!({"allowed":allowed}),
            );
        };
        kind.operations.values().for_each(&mut insert);
        kind.implicit_operations()
            .for_each(|operation| insert(&operation));
    }
    Value::Object(entries)
}
