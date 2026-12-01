//! Select authorized rows and supply viewer context to the pure format engine.
mod ad_hoc;
mod state;
pub(crate) use state::state;
mod budget;
mod projection;
mod record_projection;
mod search;
mod typed_projection;

#[cfg(test)]
mod tests;

use crate::clock::{ClientClock, Clock};
use crate::declarations::catalogue::actions::{self, Target};
use crate::declarations::{self, Collection, Kind};
use crate::internal;
use crate::records::Record;
use crate::space::{Row, Space};
use ad_hoc::ad_hoc;
use budget::Budget;
use calternal_format as format;
use calternal_types::{Actor, Error, Result, Via};
use rusqlite::params;
use serde::Deserialize;
use serde_json::Value;
use std::borrow::Cow;
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Query {
    clock: Option<ClientClock>,
    from: Option<String>,
    collection: Option<String>,
    #[serde(rename = "where")]
    filter: Option<String>,
    #[serde(default)]
    sort: Vec<String>,
    search: Option<String>,
    cursor: Option<String>,
    limit: Option<usize>,
    #[serde(default)]
    records: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Read {
    item: Uuid,
    clock: Option<ClientClock>,
}

pub(crate) fn query(space: &mut Space, actor: &Actor, input: Query) -> Result<Value> {
    live_query(space, actor, input, false)
}

pub(crate) fn live_query(
    space: &mut Space,
    actor: &Actor,
    input: Query,
    refresh: bool,
) -> Result<Value> {
    let clock = space.civil_clock(actor, input.clock.as_ref(), refresh)?;
    select(space, actor, input, &clock, None)
}

pub(crate) fn open_extension(
    space: &Space,
    actor: &Actor,
    name: &str,
    input: &Value,
) -> Result<Option<Value>> {
    let Some((owner, rest)) = name.split_once('.') else {
        return Ok(None);
    };
    let Some((kind, operation)) = rest.split_once('.') else {
        return Ok(None);
    };
    if !operation.contains('.') {
        return Ok(None);
    }
    let qualified = format!("{owner}.{kind}");
    let Ok(kind) = space.kind(&qualified) else {
        return Ok(None);
    };
    let Some((binding, name)) = space.extension_operation(actor, &kind, operation) else {
        return Ok(None);
    };
    if !matches!(
        binding.extension.operations[&name].form,
        format::OperationForm::Open(_)
    ) {
        return Ok(None);
    }
    if actor.via.is_some() {
        return Err(Error::forbidden("Only a person can open this view."));
    }
    if input.as_object().is_none_or(|input| !input.is_empty()) {
        return Err(Error::invalid_input("This open operation takes no inputs."));
    }
    let query = crate::decode(serde_json::json!({ "from": &qualified }))?;
    let clock = space.zones.get(actor.account).civil(jiff::Timestamp::now());
    select(space, actor, query, &clock, Some((binding, name))).map(Some)
}

fn select(
    space: &Space,
    actor: &Actor,
    input: Query,
    clock: &Clock,
    open: Option<(declarations::extensions::Binding<'_>, String)>,
) -> Result<Value> {
    let (from, collection) = match (&input.from, &input.collection) {
        (Some(from), None) => (
            from.to_owned(),
            Cow::Owned(ad_hoc(input.filter.as_deref(), &input.sort)?),
        ),
        (None, Some(id)) if input.filter.is_none() && input.sort.is_empty() => {
            let (owner, collection) = space.collection_with_owner(id)?;
            if collection.share_source == format::ShareSource::Shared {
                return Err(Error::forbidden(
                    "Shared collections are outside this host slice.",
                ));
            }
            let [format::Source::Kind(from)] = collection.sources.as_slice() else {
                return Err(Error::invalid_input("A collection must select one kind."));
            };
            let from = if from.contains('.') {
                from.clone()
            } else {
                format!("{owner}.{from}")
            };
            (from, Cow::Borrowed(collection))
        }
        _ => return Err(Error::invalid_input("Select one kind or one collection.")),
    };
    space.permits(actor, &from, false)?;
    let kind = space.kind(&from)?;
    let limit = input.limit.unwrap_or(200);
    if !(1..=200).contains(&limit) {
        return Err(Error::invalid_input("A query page holds up to 200 rows."));
    }
    for sort in &collection.sort {
        if !matches!(sort.field.as_str(), "manual" | "edited" | "id" | "kind")
            && !kind.fields.contains_key(&sort.field)
            && !collection.fields.contains_key(&sort.field)
            && !space
                .extensions(actor, kind.id, kind.compiled)
                .any(|binding| binding.field(&sort.field).is_some())
        {
            return Err(Error::invalid_input("Unknown sort field."));
        }
    }
    let cursor = input
        .cursor
        .as_deref()
        .map(Uuid::parse_str)
        .transpose()
        .map_err(|_| Error::invalid_input("Invalid query cursor."))?;
    let mut budget = Budget::default();
    let mut search = search::Search::new(input.search.as_deref(), &kind.search)?;
    let mut rows = Vec::new();
    let mut inputs = Vec::new();
    let mut record_rows = Vec::new();
    for row in space.rows.values().filter(|row| row.head.kind == from) {
        budget.row(row)?;
        let records = if kind.records.is_empty() {
            Vec::new()
        } else {
            budget.records(space, row.head.id)?
        };
        let candidate = query_input(space, actor, &kind, row, &records, clock, &mut budget)?;
        if let Some((binding, operation)) = &open {
            let context = format::EvalContext { ..clock.context() };
            let visible = budget.work(|steps| {
                binding.extension.open_matches(
                    &binding.manifest.id,
                    kind.compiled,
                    operation,
                    format::Row {
                        fields: &candidate.fields,
                        metadata: &candidate.metadata,
                    },
                    &context,
                    steps,
                )
            })?;
            if !visible {
                continue;
            }
        }
        inputs.push(candidate);
        if input.records {
            record_rows.push(records);
        }
        search.index_body(space, row)?;
        rows.push(row);
    }
    let result = execute(
        &collection,
        &kind,
        &inputs,
        format::Page {
            offset: 0,
            limit: rows.len(),
        },
        clock,
        &|index, row| search.matches(index, row),
        &mut budget,
    )?;
    let mut result = projection::page(
        &kind,
        &collection,
        &rows,
        &inputs,
        input
            .records
            .then_some((space, actor, record_rows.as_slice())),
        result,
        cursor,
        limit,
        clock,
        &mut budget,
    )?;
    let write = space.permits(actor, kind.id, true).is_ok();
    let code = kind
        .id
        .split_once('.')
        .is_some_and(|(owner, _)| space.code.contains_key(owner));
    result["creationApplicability"] = actions::applicability(
        kind.id,
        kind.compiled,
        Target::Creation,
        &BTreeMap::new(),
        write,
        code,
    );
    Ok(result)
}

pub(crate) fn read(space: &mut Space, actor: &Actor, input: Read) -> Result<Value> {
    let clock = space.civil_clock(actor, input.clock.as_ref(), false)?;
    let row = space.row(input.item)?;
    space.permits(actor, &row.head.kind, false)?;
    let kind = space.kind(&row.head.kind)?;
    let mut budget = Budget::default();
    let records = budget.records(space, input.item)?;
    let bytes = load_record_file(space, row, &mut budget)?;
    let views = record_projection::Projection::new(space, actor).records(
        row,
        &bytes,
        &records,
        &kind,
        &mut budget,
    )?;
    let prefix = bytes
        .get(..row.head.prefix as usize)
        .ok_or_else(|| Error::conflict("The item file changed outside the host."))?;
    let prefix = std::str::from_utf8(prefix).map_err(internal)?;
    let body = declarations::item_body(prefix)?;
    let mut result = if matches!(actor.via, Some(Via::Run { .. })) {
        projection::base(&kind, row, &mut budget)?
    } else {
        let mut collection = ad_hoc(None, &[])?;
        collection.ignoring_default = true;
        let input = query_input(space, actor, &kind, row, &records, &clock, &mut budget)?;
        let result = execute(
            &collection,
            &kind,
            std::slice::from_ref(&input),
            format::Page {
                offset: 0,
                limit: 1,
            },
            &clock,
            &|_, _| true,
            &mut budget,
        )?;
        projection::row(
            &kind,
            &collection,
            row,
            &input,
            &result.rows[0].computed,
            &clock,
            &mut budget,
        )?
    };
    result["body"] = Value::String(body.to_owned());
    result["records"] = Value::Array(views);
    Ok(result)
}

fn load_record_file(space: &Space, row: &Row, budget: &mut Budget) -> Result<Vec<u8>> {
    let file = space.open_regular(&row.head.path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            Error::conflict("The item file is missing from disk.")
        } else {
            internal(error)
        }
    })?;
    let bytes = crate::space::bounded_read(file, budget.limit())?;
    // The parser and projected values can each own a copy of the source.
    budget.bytes(bytes.len().saturating_mul(3) as u64)?;
    Ok(bytes)
}

struct QueryInput {
    fields: format::Fields,
    added: format::Fields,
    added_computed: format::Fields,
    metadata: format::Fields,
    state: Option<format::Fields>,
    records: Vec<format::Fields>,
    record_positions: BTreeMap<String, usize>,
    state_revisions: BTreeMap<String, i64>,
    can_write: bool,
    has_code: bool,
}

fn query_input(
    space: &Space,
    actor: &Actor,
    kind: &Kind<'_>,
    row: &Row,
    records: &[Record],
    clock: &Clock,
    budget: &mut Budget,
) -> Result<QueryInput> {
    let owner = kind.id.split_once('.').expect("qualified kind").0;
    let state_allowed = match &actor.via {
        None => true,
        Some(Via::Plugin { plugin }) => plugin == owner,
        _ => false,
    };
    let mut state = state_allowed.then(format::Fields::new);
    let mut record_positions = BTreeMap::new();
    let mut state_revisions = BTreeMap::new();
    if let Some(state) = &mut state
        && !kind.state.is_empty()
    {
        let mut stmt = space
            .db
            .prepare_cached(
                "SELECT name,value,ordinal FROM viewer_state WHERE plugin=?1 AND item=?2 AND account=?3",
            )
            .map_err(internal)?;
        let mut rows = stmt
            .query(params![
                owner,
                row.head.id.to_string(),
                actor.account.to_string()
            ])
            .map_err(internal)?;
        while let Some(entry) = rows.next().map_err(internal)? {
            let key = entry
                .get_ref(0)
                .map_err(internal)?
                .as_str()
                .map_err(internal)?;
            let raw = entry
                .get_ref(1)
                .map_err(internal)?
                .as_str()
                .map_err(internal)?;
            let position: Option<i64> = entry.get(2).map_err(internal)?;
            budget.bytes((key.len() + 64 + raw.len().saturating_mul(2)) as u64)?;
            let Some(field) = kind.state.get(key) else {
                continue;
            };
            let value: Value = serde_json::from_str(raw).map_err(internal)?;
            if let Some(position) = position
                && field.field_type == Some(format::FieldType::Anchor)
            {
                let anchor = value
                    .as_str()
                    .ok_or_else(|| internal("invalid stored anchor"))?;
                record_positions.insert(
                    anchor.to_owned(),
                    records.partition_point(|row| row.ordinal as i64 <= position),
                );
            }
            if crate::declarations::composer::is_draft(&space.plugins[owner].manifest, kind.id, key)
            {
                state_revisions.insert(key.to_owned(), position.unwrap_or(0));
            }
            let schema = field.field_type.as_ref().expect("typed state field");
            let value = declarations::wire::decode(schema, &value)?;
            state.insert(key.to_owned(), value);
        }
        let empty = format::Fields::new();
        let row = format::Row {
            fields: &empty,
            metadata: &empty,
        };
        let context = format::EvalContext { ..clock.context() };
        for (name, field) in &kind.state {
            if crate::declarations::composer::is_draft(
                &space.plugins[owner].manifest,
                kind.id,
                name,
            ) {
                state_revisions.entry(name.clone()).or_default();
            }
            if !state.contains_key(name)
                && let Some(default) = &field.default
            {
                budget.bytes((name.len() + 64) as u64)?;
                let value =
                    budget.work(|steps| format::evaluate_bounded(default, row, &context, steps))?;
                state.insert(name.clone(), value);
            }
        }
    }

    let at = |milliseconds| -> Result<format::Value> {
        let stamp =
            time::OffsetDateTime::from_unix_timestamp_nanos(i128::from(milliseconds) * 1_000_000)
                .map_err(internal)?
                .format(&time::format_description::well_known::Rfc3339)
                .map_err(internal)?;
        Ok(format::Value::Time(stamp))
    };
    let stamps = records
        .iter()
        .map(|record| {
            Ok(format::Fields::from([
                ("anchor".into(), format::Value::Text(record.anchor.clone())),
                ("author".into(), format::Value::Text(record.author.clone())),
                ("at".into(), at(record.at)?),
            ]))
        })
        .collect::<Result<Vec<_>>>()?;
    let metadata = format::Fields::from([
        ("id".into(), format::Value::Text(row.head.id.to_string())),
        ("kind".into(), format::Value::Text(row.head.kind.clone())),
        ("edited".into(), at(row.head.edited)?),
    ]);
    let mut fields = format::Fields::new();
    for (key, value) in row.fields.iter().filter(|(key, _)| !key.contains('.')) {
        budget.json(key, value)?;
        fields.insert(key.clone(), declarations::as_format(value)?);
    }
    let mut added = format::Fields::new();
    let mut added_computed = format::Fields::new();
    let context = format::EvalContext { ..clock.context() };
    for binding in space.extensions(actor, kind.id, kind.compiled) {
        let stored = declarations::extensions::values(&binding, &row.fields)?;
        let mut scoped = fields.clone();
        scoped.extend(stored.clone());
        for (key, value) in &stored {
            budget.format(key, value)?;
        }
        added.extend(stored);
        added_computed.extend(budget.work(|steps| {
            binding.extension.compute_fields_bounded(
                &binding.manifest.id,
                owner,
                kind.compiled,
                format::Row {
                    fields: &scoped,
                    metadata: &metadata,
                },
                &context,
                steps,
            )
        })?);
    }
    fields.extend(
        added
            .iter()
            .chain(&added_computed)
            .map(|(key, value)| (key.clone(), value.clone())),
    );
    Ok(QueryInput {
        fields,
        added,
        added_computed,
        metadata,
        state,
        records: stamps,
        record_positions,
        state_revisions,
        can_write: space.permits(actor, kind.id, true).is_ok(),
        has_code: space.code.contains_key(owner),
    })
}

/// Test one row against a collection, optionally using staged record metadata.
pub(crate) fn contains(
    space: &Space,
    actor: &Actor,
    collection: &Collection,
    row: &Row,
    staged: Option<&[Record]>,
) -> Result<bool> {
    let kind = space.kind(&row.head.kind)?;
    let mut budget = Budget::default();
    budget.row(row)?;
    let loaded;
    let records = if kind.records.is_empty() {
        &[][..]
    } else if let Some(staged) = staged {
        staged
    } else {
        loaded = budget.records(space, row.head.id)?;
        &loaded
    };
    let clock = space.zones.get(actor.account).civil(jiff::Timestamp::now());
    let input = query_input(space, actor, &kind, row, records, &clock, &mut budget)?;
    let page = format::Page {
        offset: 0,
        limit: 1,
    };
    Ok(!execute(
        collection,
        &kind,
        &[input],
        page,
        &clock,
        &|_, _| true,
        &mut budget,
    )?
    .rows
    .is_empty())
}

fn execute(
    collection: &Collection,
    kind: &Kind<'_>,
    inputs: &[QueryInput],
    page: format::Page,
    clock: &Clock,
    matches_row: &dyn Fn(usize, format::Row<'_>) -> bool,
    budget: &mut Budget,
) -> Result<format::QueryResult> {
    let empty = format::Fields::new();
    let rows = inputs
        .iter()
        .map(|input| format::Row {
            fields: &input.fields,
            metadata: &input.metadata,
        })
        .collect::<Vec<_>>();
    let records_by_item = inputs
        .iter()
        .map(|input| {
            input
                .records
                .iter()
                .map(|record| format::Row {
                    fields: &empty,
                    metadata: record,
                })
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let contexts = inputs
        .iter()
        .zip(&records_by_item)
        .map(|(input, records)| {
            let format::Value::Text(id) = &input.metadata["id"] else {
                unreachable!("host item ID")
            };
            (
                id.clone(),
                format::QueryRowContext {
                    state: input.state.as_ref(),
                    records,
                    record_positions: input.state.as_ref().map(|_| &input.record_positions),
                    ..format::QueryRowContext::default()
                },
            )
        })
        .collect::<BTreeMap<_, _>>();
    let context = format::EvalContext {
        rows: Some(&contexts),
        ..clock.context()
    };
    budget.work(|steps| {
        format::evaluate_query_bounded(
            collection,
            kind.compiled,
            &rows,
            page,
            &context,
            matches_row,
            steps,
        )
    })
}
