//! Select authorized rows and supply viewer context to the pure format engine.
mod ad_hoc;
mod state;
pub(crate) use state::state;
mod budget;
mod clock;
pub(crate) use clock::Civil;
use clock::Clock;
mod projection;
mod search;
mod typed_projection;

#[cfg(test)]
mod tests;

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
    from: Option<String>,
    collection: Option<String>,
    #[serde(rename = "where")]
    filter: Option<String>,
    #[serde(default)]
    sort: Vec<String>,
    search: Option<String>,
    civil: Option<Civil>,
    cursor: Option<String>,
    limit: Option<usize>,
    #[serde(default)]
    records: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Read {
    item: Uuid,
    civil: Option<Civil>,
}

pub(crate) fn query(space: &Space, actor: &Actor, input: Query) -> Result<Value> {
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
    let clock = Clock::new(input.civil.as_ref())?;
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
        inputs.push(query_input(
            space,
            actor,
            &kind,
            row,
            &records,
            &clock,
            &mut budget,
        )?);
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
        &clock,
        &|index, row| search.matches(index, row),
        &mut budget,
    )?;
    let mut result = projection::page(
        &kind,
        &collection,
        &rows,
        &inputs,
        input.records.then_some((space, record_rows.as_slice())),
        result,
        cursor,
        limit,
        &clock,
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

pub(crate) fn read(space: &Space, actor: &Actor, input: Read) -> Result<Value> {
    let row = space.row(input.item)?;
    space.permits(actor, &row.head.kind, false)?;
    let kind = space.kind(&row.head.kind)?;
    let mut budget = Budget::default();
    let records = budget.records(space, input.item)?;
    let bytes = load_record_file(space, row, &mut budget)?;
    let views = record_views(space, row, &bytes, &records, &kind, &mut budget)?;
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
        let clock = Clock::new(input.civil.as_ref())?;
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

fn record_views(
    space: &Space,
    row: &Row,
    bytes: &[u8],
    records: &[Record],
    kind: &Kind,
    budget: &mut Budget,
) -> Result<Vec<Value>> {
    let mut views = space.record_views(&row.head, bytes, records, kind)?;
    for record in &mut views {
        budget.json("writer", &record["writer"])?;
        if let Some(fields) = record["fields"].as_object() {
            let values = Value::Object(declarations::wire::project_fields(&kind.records, fields)?);
            budget.json("values", &values)?;
            record["values"] = values;
        }
    }
    Ok(views)
}

struct QueryInput {
    fields: format::Fields,
    metadata: format::Fields,
    state: Option<format::Fields>,
    records: Vec<format::Fields>,
    record_positions: BTreeMap<String, usize>,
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
            if let Some(position) = position {
                let anchor = value
                    .as_str()
                    .ok_or_else(|| internal("invalid stored anchor"))?;
                record_positions.insert(
                    anchor.to_owned(),
                    records.partition_point(|row| row.ordinal as i64 <= position),
                );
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
        let context = format::EvalContext {
            today: Some(&clock.today),
            now: Some(&clock.now),
            offset_seconds: Some(clock.offset),
            ..format::EvalContext::default()
        };
        for (name, field) in &kind.state {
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
    for (key, value) in &row.fields {
        budget.json(key, value)?;
    }
    Ok(QueryInput {
        fields: declarations::as_fields(&row.fields)?,
        metadata: format::Fields::from([
            ("id".into(), format::Value::Text(row.head.id.to_string())),
            ("kind".into(), format::Value::Text(row.head.kind.clone())),
            ("edited".into(), at(row.head.edited)?),
        ]),
        state,
        records: stamps,
        record_positions,
        can_write: space.permits(actor, kind.id, true).is_ok(),
        has_code: space.code.contains_key(owner),
    })
}

pub(crate) fn contains(
    space: &Space,
    actor: &Actor,
    collection: &Collection,
    row: &Row,
) -> Result<bool> {
    let kind = space.kind(&row.head.kind)?;
    let mut budget = Budget::default();
    budget.row(row)?;
    let records = if kind.records.is_empty() {
        Vec::new()
    } else {
        budget.records(space, row.head.id)?
    };
    let clock = Clock::new(None)?;
    let input = query_input(space, actor, &kind, row, &records, &clock, &mut budget)?;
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
        today: Some(&clock.today),
        now: Some(&clock.now),
        offset_seconds: Some(clock.offset),
        rows: Some(&contexts),
        ..format::EvalContext::default()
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
