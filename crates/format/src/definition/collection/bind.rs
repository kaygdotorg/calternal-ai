use std::collections::BTreeMap;

use crate::{Diagnostic, FieldType, Kind, OperationForm, Plugin, Source, Value};

use super::{Collection, ColumnSource};

pub(in crate::definition) fn views(
    collection: &mut Collection,
    owner: &str,
    kinds: &BTreeMap<String, Kind>,
    installed: &[Plugin],
) -> Result<(), Diagnostic> {
    let sources: Vec<_> = collection
        .sources
        .iter()
        .filter_map(|source| {
            let Source::Kind(reference) = source else {
                return None;
            };
            let (plugin, kind) = reference.split_once('.').unwrap_or((owner, reference));
            let kinds = if plugin == owner {
                kinds
            } else {
                &installed
                    .iter()
                    .find(|entry| entry.manifest.id == plugin)?
                    .kinds
            };
            Some((plugin, kinds.get(kind)?))
        })
        .collect();
    let field_schema = |name: &str| {
        if let Some(field) = collection.fields.get(name) {
            return field.result_type().cloned();
        }
        match name {
            "id" | "kind" => return Some(FieldType::Text),
            "created" | "edited" | "at" => return Some(FieldType::Time),
            "image" | "preview" => return Some(FieldType::File),
            _ => {}
        }
        let mut relevant = sources.iter();
        let (_, first) = relevant.next()?;
        let schema = first.fields.get(name)?.result_type().cloned()?;
        relevant
            .all(|(_, kind)| {
                kind.fields
                    .get(name)
                    .and_then(|field| field.result_type().cloned())
                    .as_ref()
                    == Some(&schema)
            })
            .then_some(schema)
    };
    collection.group_type = collection
        .group
        .as_ref()
        .and_then(|group| group.result_type(field_schema))
        .map(|schema| match schema {
            FieldType::List(inner) => *inner,
            schema => schema,
        });
    for view in &mut collection.compiled_views {
        for column in &mut view.columns {
            column.value_type = match &column.source {
                ColumnSource::Field(name) => field_schema(name),
                ColumnSource::Formula { expression, .. } => expression.result_type(field_schema),
                ColumnSource::Parameter(_) => None,
            };
        }
        if view.moves.is_empty() {
            continue;
        }
        let column = &view.columns[0];
        let ColumnSource::Field(field) = &column.source else {
            unreachable!("the board move parser checks for one field");
        };
        let Some(schema @ (FieldType::Choice(_) | FieldType::Bool)) = &column.value_type else {
            return Err(view
                .site
                .error("Board moves require a declared choice or yes/no field"));
        };
        for movement in &mut view.moves {
            let error = |message| movement.site.error(message);
            let candidates: Vec<_> = sources
                .iter()
                .filter_map(|(owner, kind)| {
                    let local = movement
                        .operation
                        .strip_prefix(&format!("{}.", kind.id))
                        .or_else(|| {
                            movement
                                .operation
                                .strip_prefix(&format!("{owner}.{}.", kind.id))
                        })
                        .unwrap_or(&movement.operation);
                    let action = kind.operations.get(local)?;
                    Some((owner, kind, action))
                })
                .collect();
            let [(owner, kind, action)] = candidates.as_slice() else {
                return Err(error("Name one declared operation of a board source kind"));
            };
            let input_schema = match &action.form {
                OperationForm::Set(sets) if sets.iter().all(|set| !set.state) => {
                    movement.input.as_ref().and_then(|name| {
                        let set = sets
                            .iter()
                            .find(|set| set.target == *name && set.value.is_none())?;
                        kind.fields.get(&set.target)
                    })
                }
                OperationForm::Code
                    if action.inputs.contains_key("item")
                        && !action.inputs.contains_key("record") =>
                {
                    movement
                        .input
                        .as_ref()
                        .and_then(|input| action.inputs.get(input).filter(|_| input != "item"))
                }
                OperationForm::Change(fields) => movement.input.as_ref().and_then(|input| {
                    if fields
                        .as_ref()
                        .is_some_and(|fields| !fields.contains(input))
                    {
                        return None;
                    }
                    kind.fields.get(input)
                }),
                _ => {
                    return Err(error(
                        "A board move requires an operation targeting an item",
                    ));
                }
            };
            let required = kind.fields.get(field).is_some_and(|field| field.required);
            if !accepts(schema, required, &movement.key) {
                return Err(error("The destination is outside the board lane schema"));
            }
            if movement.input.is_some()
                && !input_schema.is_some_and(|input| {
                    input
                        .field_type
                        .as_ref()
                        .is_some_and(|schema| accepts(schema, input.required, &movement.key))
                })
            {
                return Err(error(
                    "The board input must accept the destination lane value",
                ));
            }
            movement.operation = format!("{owner}.{}.{}", kind.id, action.name);
        }
    }
    Ok(())
}

fn accepts(schema: &FieldType, required: bool, value: &Value) -> bool {
    match (schema, value) {
        (_, Value::Empty) => !required,
        (FieldType::Choice(choices), Value::Text(value)) => {
            choices.iter().any(|choice| choice.value == *value)
        }
        (FieldType::Bool, Value::Bool(_)) => true,
        _ => false,
    }
}
