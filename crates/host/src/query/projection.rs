//! Serialize authorized query rows, pagination and aggregate evidence.
use super::{Budget, QueryInput, record_projection, typed_projection};
use crate::clock::Clock;
use crate::declarations::catalogue::surfaces;
use crate::declarations::{
    self, Kind,
    catalogue::actions::{self, Target},
    wire,
};
use crate::records::Record;
use crate::space::{Row, Space};
use calternal_format as format;
use calternal_types::{Error, Result};
use serde_json::{Value, json};
use uuid::Uuid;

pub(super) fn page(
    kind: &Kind<'_>,
    collection: &declarations::Collection,
    rows: &[&Row],
    inputs: &[QueryInput],
    record_rows: Option<(&Space, &calternal_types::Actor, &[Vec<Record>])>,
    result: format::QueryResult,
    cursor: Option<Uuid>,
    limit: usize,
    clock: &Clock,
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
    let grouping = typed_projection::groups(kind.compiled, collection, &result.groups, budget)?;
    let ordered_totals = typed_projection::totals(
        kind.compiled,
        collection,
        &result.totals,
        Some((&result.named_totals, &result.named_total_errors)),
        budget,
    )?;
    let mut boards = Vec::new();
    let mut lane_ids = std::collections::BTreeMap::new();
    for view in collection
        .compiled_views
        .iter()
        .filter(|view| view.kind == "board")
    {
        let mut node = Vec::new();
        let mut ids = std::collections::HashMap::new();
        for lane in surfaces::lanes(view, Some(kind.compiled)) {
            let count = result
                .board_counts
                .get(&view.id)
                .and_then(|counts| counts.get(&lane.key))
                .copied()
                .unwrap_or(0);
            let lane_node = lane.project(Some(count));
            budget.json("lane", &lane_node)?;
            ids.insert(lane.key, lane.id);
            node.push(lane_node);
        }
        lane_ids.insert(view.id.as_str(), ids);
        boards.push(json!({"id":view.id,"lanes":node}));
    }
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
    let mut record_projection =
        record_rows.map(|(space, actor, _)| record_projection::Projection::new(space, actor));
    let rows = page
        .rows
        .into_iter()
        .map(|selected| {
            let source = rows[selected.index];
            let mut row = row(
                kind,
                collection,
                source,
                &inputs[selected.index],
                &selected.computed,
                clock,
                budget,
            )?;
            if let Some((space, _, records)) = record_rows {
                let record_views = if kind.records.is_empty() {
                    Vec::new()
                } else {
                    let bytes = super::load_record_file(space, source, budget)?;
                    record_projection
                        .as_mut()
                        .expect("record projection")
                        .records(source, &bytes, &records[selected.index], kind, budget)?
                };
                row["records"] = Value::Array(record_views);
            }
            let group_ids = Value::Array(
                selected
                    .groups
                    .iter()
                    .map(|key| Value::String(typed_projection::group_id(key)))
                    .collect(),
            );
            budget.json("groupIds", &group_ids)?;
            row["groupIds"] = group_ids;
            row["cells"] = typed_projection::cells(collection, &selected.cells, budget)?;
            let lane_ids = Value::Object(
                selected
                    .board_keys
                    .iter()
                    .filter_map(|(view, key)| {
                        let lane = lane_ids.get(view.as_str())?.get(key)?;
                        Some((view.clone(), Value::String(lane.clone())))
                    })
                    .collect(),
            );
            budget.json("laneIds", &lane_ids)?;
            row["laneIds"] = lane_ids;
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
        ("grouping".into(), grouping),
        ("orderedTotals".into(), ordered_totals),
        ("boards".into(), Value::Array(boards)),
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
    collection: &declarations::Collection,
    row: &Row,
    input: &QueryInput,
    computed: &format::Fields,
    clock: &Clock,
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
        state: input.state.as_ref(),
        records: &records,
        record_positions: input.state.as_ref().map(|_| &input.record_positions),
        ..clock.context()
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
    let computed_values = Value::Object(
        computed
            .iter()
            .chain(&input.added_computed)
            .map(|(key, value)| {
                let field = collection.fields.get(key).or_else(|| kind.fields.get(key));
                (
                    key.clone(),
                    wire::encode(field.and_then(format::Field::result_type), value),
                )
            })
            .collect(),
    );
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
    let mut state_values = serde_json::Map::new();
    if let Some(values) = &input.state {
        for (key, field) in &kind.state {
            let value = values.get(key).unwrap_or(&format::Value::Empty);
            budget.format(key, value)?;
            state.insert(key.clone(), declarations::as_json(value));
            state_values.insert(key.clone(), wire::encode(field.result_type(), value));
        }
    }
    let mut result = base(kind, row, budget)?;
    let state_values = Value::Object(state_values);
    budget.json("computedValues", &computed_values)?;
    budget.json("stateValues", &state_values)?;
    result["computedValues"] = computed_values;
    result["stateValues"] = state_values;
    result["stateRevisions"] = json!(input.state_revisions);
    for (key, value) in &input.added {
        let encoded = wire::tagged(value);
        budget.json(key, &encoded)?;
        result["values"][key] = encoded;
    }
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
    result["applicability"] = actions::applicability(
        kind.id,
        kind.compiled,
        Target::Item,
        &when,
        input.can_write,
        input.has_code,
    );
    result["when"] = json!(when);
    Ok(result)
}

pub(super) fn base(kind: &Kind<'_>, row: &Row, budget: &mut Budget) -> Result<Value> {
    let mut fields = serde_json::Map::new();
    for (key, value) in row.fields.iter().filter(|(key, _)| !key.contains('.')) {
        budget.json(key, value)?;
        fields.insert(key.clone(), value.clone());
    }
    let values = Value::Object(wire::project_fields(&kind.fields, &row.fields)?);
    budget.json("values", &values)?;
    Ok(
        json!({"id":row.head.id,"kind":row.head.kind,"fields":fields,"values":values,
        "version":row.head.version,"edited":row.head.edited}),
    )
}
