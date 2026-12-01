//! Per-viewer values and checked state actions.

mod revision;

use super::{Budget, query_input};
use crate::declarations::{self, FieldType, Fields, Kind};
use crate::internal;
use crate::space::Space;
use calternal_format::{self as format, OperationForm};
use calternal_types::{Actor, Error, ErrorCode, Result};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
pub(crate) enum State {
    Get {
        item: Uuid,
        key: String,
    },
    Set {
        item: Uuid,
        key: String,
        value: Value,
        base: Option<i64>,
    },
    Perform {
        item: Uuid,
        operation: String,
        #[serde(default)]
        fields: Fields,
    },
}

pub(crate) fn state(
    space: &mut Space,
    actor: &Actor,
    input: State,
    key: Option<String>,
    event: Option<&str>,
) -> Result<Value> {
    let (item, name, set, base) = match input {
        State::Get { item, key } => (item, key, None, None),
        State::Set {
            item,
            key,
            value,
            base,
        } => (item, key, Some(value), base),
        State::Perform {
            item,
            operation,
            fields,
        } => {
            let (key, value) = plan(space, actor, item, &operation, &fields)?;
            (item, key, Some(value), None)
        }
    };
    let row = space.row(item)?;
    space.permits(actor, &row.head.kind, true)?;
    let kind = space.kind(&row.head.kind)?;
    let field = kind
        .state
        .get(&name)
        .ok_or_else(|| Error::invalid_input("State key is undeclared."))?;
    let owner = row
        .head
        .kind
        .split_once('.')
        .expect("qualified kind")
        .0
        .to_owned();
    let account = actor.account.to_string();
    let draft =
        crate::declarations::composer::is_draft(&space.plugins[&owner].manifest, kind.id, &name);
    let cursor = kind.read_position.as_deref() == Some(name.as_str());
    let current = (draft || cursor)
        .then(|| revision::stored(space, &owner, item, &name, &account))
        .transpose()?
        .flatten();
    let version = current
        .as_ref()
        .and_then(|(_, ordinal)| *ordinal)
        .unwrap_or(0);
    let Some(value) = set else {
        if draft || cursor {
            let value = current
                .map(|(value, _)| value)
                .unwrap_or(declarations::field_default(field)?.unwrap_or_default());
            return Ok(if draft {
                json!({"value":value,"revision":version})
            } else {
                json!({"value":value})
            });
        }
        return Ok(json!({"value":state_value(space, actor, &kind, item, &name)?}));
    };
    if !value.is_null()
        && !field
            .field_type
            .as_ref()
            .is_some_and(|field| declarations::accepts(field, &value))
    {
        return Err(Error::invalid_input("State value has the wrong type."));
    }
    let effective = if value.is_null() {
        declarations::field_default(field)?.unwrap_or_default()
    } else {
        value.clone()
    };
    let mut response = json!({"value":effective});
    let serialized = value.to_string();
    if serialized.len() > 65_536 {
        return Err(Error::new(
            ErrorCode::TooLarge,
            "Viewer state exceeds 64 KiB for this plugin.",
        ));
    }
    let receipt = space.receipt_for_effect(
        &format!("state:{}", serde_json::to_string(actor).map_err(internal)?),
        key.as_deref(),
        &serde_json::to_vec(&(item, &name, &value, base)).map_err(internal)?,
        event,
    )?;
    if let Some(replay) = receipt.as_ref().and_then(|receipt| receipt.replay.clone()) {
        return Ok(replay);
    }
    let mut sequence = None;
    if draft {
        if base != Some(version) {
            return Err(Error::conflict(
                "The draft changed. Keep the local edit and reload the current draft.",
            ));
        }
        let next = version
            .checked_add(1)
            .ok_or_else(|| internal("draft revision overflow"))?;
        sequence = Some(next);
        response["revision"] = json!(next);
    }
    if cursor {
        let anchor = value
            .as_str()
            .ok_or_else(|| Error::invalid_input("Report a readable record anchor."))?;
        let record = space
            .linked_record(&row.head, &kind, anchor, crate::WRITE_BYTES)
            .map_err(|_| Error::not_found("Record anchor was not found on this item."))?;
        if version >= record.ordinal {
            let value = current.map(|(value, _)| value).unwrap_or_default();
            return Ok(json!({"value":value,"advanced":false}));
        }
        sequence = Some(record.ordinal);
        response["advanced"] = json!(true);
    }
    let is_anchor = field.field_type == Some(FieldType::Anchor);
    let tx = space.db.transaction().map_err(internal)?;
    let ordinal = if let Some(sequence) = sequence {
        Some(sequence)
    } else if is_anchor && !value.is_null() {
        let ordinal: Option<i64> = tx
            .query_row(
                "SELECT ordinal FROM records WHERE item=?1 AND anchor=?2",
                params![item.to_string(), value.as_str()],
                |row| row.get(0),
            )
            .optional()
            .map_err(internal)?;
        Some(ordinal.ok_or_else(|| Error::not_found("Record anchor was not found on this item."))?)
    } else {
        None
    };
    if value.is_null() && !draft {
        tx.execute(
            "DELETE FROM viewer_state WHERE plugin=?1 AND item=?2 AND name=?3 AND account=?4",
            params![owner, item.to_string(), name, account],
        )
        .map_err(internal)?;
    } else {
        let size: i64 = tx.query_row("SELECT COALESCE(SUM(length(CAST(value AS BLOB)) + length(CAST(name AS BLOB)) + length(item)),0)
            FROM viewer_state WHERE plugin=?1 AND account=?4 AND NOT(item=?2 AND name=?3)",
            params![owner, item.to_string(), name, account], |row| row.get(0)).map_err(internal)?;
        if size as usize + serialized.len() + name.len() + 36 > 65_536 {
            return Err(Error::new(
                ErrorCode::TooLarge,
                "Viewer state exceeds 64 KiB for this plugin.",
            ));
        }
        tx.execute(
            "INSERT INTO viewer_state VALUES(?1,?2,?3,?4,?5,?6)
            ON CONFLICT DO UPDATE SET value=excluded.value, ordinal=excluded.ordinal",
            params![owner, item.to_string(), name, serialized, ordinal, account],
        )
        .map_err(internal)?;
    }
    if let Some(receipt) = receipt {
        receipt.store(&tx, &response, calternal_types::now_ms())?;
    }
    tx.commit().map_err(internal)?;
    Ok(response)
}

fn plan(
    space: &Space,
    actor: &Actor,
    item: Uuid,
    operation: &str,
    fields: &Fields,
) -> Result<(String, Value)> {
    let row = space.row(item)?;
    space.permits(actor, &row.head.kind, true)?;
    let kind = space.kind(&row.head.kind)?;
    let prefix = format!("{}.", kind.id);
    let operation = operation.strip_prefix(&prefix).unwrap_or(operation);
    let action = kind
        .operations
        .get(operation)
        .ok_or_else(|| Error::invalid_input("Name a declared viewer-state operation."))?;
    let OperationForm::Set(assignments) = &action.form else {
        return Err(Error::invalid_input(
            "This route takes viewer-state assignments.",
        ));
    };
    let [assignment] = assignments.as_slice() else {
        return Err(Error::invalid_input(
            "This route takes a single viewer-state assignment.",
        ));
    };
    if !assignment.state
        || fields
            .keys()
            .any(|key| *key != assignment.target || assignment.value.is_some())
    {
        return Err(Error::invalid_input(
            "Supply only the declared viewer-state input.",
        ));
    }
    let mut budget = Budget::default();
    budget.row(row)?;
    let records = if kind.records.is_empty() {
        Vec::new()
    } else {
        budget.records(space, item)?
    };
    let clock = space.zones.get(actor.account).civil(jiff::Timestamp::now());
    let input = query_input(space, actor, &kind, row, &records, &clock, &mut budget)?;
    let empty = format::Fields::new();
    let records: Vec<_> = input
        .records
        .iter()
        .map(|metadata| format::Row {
            fields: &empty,
            metadata,
        })
        .collect();
    let context = format::EvalContext {
        state: input.state.as_ref(),
        records: &records,
        record_positions: Some(&input.record_positions),
        ..clock.context()
    };
    let input = format::OperationInput {
        item: Some(format::Row {
            fields: &input.fields,
            metadata: &input.metadata,
        }),
        fields: &declarations::as_fields(fields)?,
        record: None,
    };
    let changes = format::apply_operation(kind.compiled, operation, &input, &context)
        .map_err(declarations::invalid)?;
    let [format::Change::State(changes)] = changes.as_slice() else {
        return Err(internal("state action did not return state"));
    };
    let value = changes
        .get(&assignment.target)
        .ok_or_else(|| internal("state value was not planned"))?;
    let owner = kind.id.split_once('.').expect("qualified kind").0;
    space.check_refusals(
        owner,
        kind.compiled,
        operation,
        Some(&row.fields),
        fields,
        None,
    )?;
    let field_type = kind.state[&assignment.target].field_type.as_ref();
    Ok((
        assignment.target.clone(),
        declarations::wire::encode(field_type, value),
    ))
}

fn state_value(space: &Space, actor: &Actor, kind: &Kind, item: Uuid, name: &str) -> Result<Value> {
    let field = kind
        .state
        .get(name)
        .ok_or_else(|| Error::invalid_input("State key is undeclared."))?;
    let owner = kind.id.split_once('.').expect("qualified kind").0;
    let stored: Option<String> = space
        .db
        .query_row(
            "SELECT value FROM viewer_state WHERE plugin=?1 AND item=?2 AND name=?3 AND account=?4",
            params![owner, item.to_string(), name, actor.account.to_string()],
            |row| row.get(0),
        )
        .optional()
        .map_err(internal)?;
    stored
        .map(|raw| serde_json::from_str(&raw).map_err(internal))
        .unwrap_or_else(|| Ok(declarations::field_default(field)?.unwrap_or_default()))
}
