//! Serialize authorized query rows, pagination and aggregate evidence.
use super::{Budget, QueryInput};
use crate::declarations::{self, Kind};
use crate::records::Record;
use crate::space::{Row, Space};
use calternal_format as format;
use calternal_types::{Error, Result};
use serde_json::{Value, json};
use uuid::Uuid;

pub(super) fn page(
    kind: &Kind<'_>,
    rows: &[&Row],
    inputs: &[QueryInput],
    record_rows: Option<(&Space, &[Vec<Record>])>,
    result: format::QueryResult,
    cursor: Option<Uuid>,
    limit: usize,
    clock: &(String, String),
    budget: &mut Budget,
) -> Result<Value> {
    let start = cursor
        .map(|cursor| {
            result
                .rows
                .iter()
                .position(|selected| rows[selected.index].head.id == cursor)
                .map(|position| position + 1)
                .ok_or_else(|| Error::conflict("The query cursor is no longer present."))
        })
        .transpose()?
        .unwrap_or(0);
    let page = calternal_types::Page::from_lookahead(
        result
            .rows
            .into_iter()
            .skip(start)
            .take(limit + 1)
            .collect(),
        limit,
        |selected| rows[selected.index].head.id,
    );
    let totals = list(result.totals, budget)?;
    let totals = if totals.as_array().is_some_and(Vec::is_empty) {
        Value::Object(Default::default())
    } else {
        totals
    };
    let groups = result
        .groups
        .into_iter()
        .map(|group| {
            budget.format("key", &group.key)?;
            let key = declarations::as_json(&group.key);
            let totals = list(group.totals, budget)?;
            Ok(Value::Object(serde_json::Map::from_iter([
                ("key".into(), key),
                ("matched".into(), json!(group.matched)),
                ("totals".into(), totals),
            ])))
        })
        .collect::<Result<Vec<_>>>()?;
    let rows = page
        .rows
        .into_iter()
        .map(|selected| {
            let source = rows[selected.index];
            let mut row = row(
                kind,
                source,
                &inputs[selected.index],
                &selected.computed,
                clock,
                budget,
            )?;
            if let Some((space, records)) = record_rows {
                let record_views = if kind.records.is_empty() {
                    Vec::new()
                } else {
                    let bytes = super::load_record_file(space, source, budget)?;
                    super::record_views(
                        space,
                        source,
                        &bytes,
                        &records[selected.index],
                        kind,
                        budget,
                    )?
                };
                row["records"] = Value::Array(record_views);
            }
            if !selected.groups.is_empty() {
                row["groups"] = list(selected.groups, budget)?;
            }
            Ok(row)
        })
        .collect::<Result<Vec<_>>>()?;
    let mut page = serde_json::Map::from_iter([
        ("rows".into(), Value::Array(rows)),
        ("totals".into(), totals),
        ("groups".into(), Value::Array(groups)),
        ("namedTotals".into(), map(&result.named_totals, budget)?),
        ("cursor".into(), json!(page.next)),
    ]);
    if !result.named_total_errors.is_empty() {
        let mut errors = serde_json::Map::new();
        for (name, diagnostic) in result.named_total_errors {
            let message = diagnostic.to_string();
            budget.bytes(name.len().saturating_add(message.len()).saturating_add(64) as u64)?;
            errors.insert(name, Value::String(message));
        }
        page.insert("namedTotalErrors".into(), Value::Object(errors));
    }
    Ok(Value::Object(page))
}

fn list(values: Vec<format::Value>, budget: &mut Budget) -> Result<Value> {
    for value in &values {
        budget.format("", value)?;
    }
    Ok(Value::Array(
        values.iter().map(declarations::as_json).collect(),
    ))
}

fn map(values: &format::Fields, budget: &mut Budget) -> Result<Value> {
    for (key, value) in values {
        budget.format(key, value)?;
    }
    Ok(Value::Object(
        values
            .iter()
            .map(|(key, value)| (key.clone(), declarations::as_json(value)))
            .collect(),
    ))
}

pub(super) fn row(
    kind: &Kind<'_>,
    row: &Row,
    input: &QueryInput,
    computed: &format::Fields,
    clock: &(String, String),
    budget: &mut Budget,
) -> Result<Value> {
    let empty = format::Fields::new();
    let records = input
        .records
        .iter()
        .map(|metadata| format::Row {
            fields: &empty,
            metadata,
        })
        .collect::<Vec<_>>();
    let context = format::EvalContext {
        today: Some(&clock.0),
        now: Some(&clock.1),
        offset_seconds: Some(0),
        state: input.state.as_ref(),
        records: &records,
        record_positions: input.state.as_ref().map(|_| &input.record_positions),
        ..format::EvalContext::default()
    };
    let when = budget.work(|steps| {
        format::operation_conditions_bounded(
            kind.compiled,
            format::Row {
                fields: &input.fields,
                metadata: &input.metadata,
            },
            computed,
            &context,
            steps,
        )
    })?;
    let mut computed = map(computed, budget)?;
    computed
        .as_object_mut()
        .expect("computed field map")
        .extend(
            map(&input.added_computed, budget)?
                .as_object()
                .expect("added field map")
                .clone(),
        );
    let mut state = serde_json::Map::new();
    if let Some(values) = &input.state {
        for key in kind.state.keys() {
            let value = values.get(key).unwrap_or(&format::Value::Empty);
            budget.format(key, value)?;
            state.insert(key.clone(), declarations::as_json(value));
        }
    }
    let mut result = base(row, budget)?;
    result["fields"]
        .as_object_mut()
        .expect("stored field map")
        .extend(
            map(&input.added, budget)?
                .as_object()
                .expect("added field map")
                .clone(),
        );
    result["computed"] = computed;
    result["state"] = Value::Object(state);
    result["when"] = json!(when);
    Ok(result)
}

pub(super) fn base(row: &Row, budget: &mut Budget) -> Result<Value> {
    let mut fields = serde_json::Map::new();
    for (key, value) in row.fields.iter().filter(|(key, _)| !key.contains('.')) {
        budget.json(key, value)?;
        fields.insert(key.clone(), value.clone());
    }
    Ok(
        json!({"id":row.head.id,"kind":row.head.kind,"fields":fields,
        "version":row.head.version,"edited":row.head.edited}),
    )
}
