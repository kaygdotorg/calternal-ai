//! Private viewer state and its bounded, idempotent writes.
use crate::declarations::{self, FieldType, Kind};
use crate::internal;
use crate::space::Space;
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
    },
}

pub(crate) fn state(
    space: &mut Space,
    actor: &Actor,
    input: State,
    key: Option<String>,
    event: Option<&str>,
) -> Result<Value> {
    let (item, name, set) = match input {
        State::Get { item, key } => (item, key, None),
        State::Set { item, key, value } => (item, key, Some(value)),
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
    let Some(value) = set else {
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
    let response = json!({"value":effective});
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
        &serde_json::to_vec(&(item, &name, &value)).map_err(internal)?,
        event,
    )?;
    if let Some(replay) = receipt.as_ref().and_then(|receipt| receipt.replay.clone()) {
        return Ok(replay);
    }
    let account = actor.account.to_string();
    let is_anchor = field.field_type == Some(FieldType::Anchor);
    let tx = space.db.transaction().map_err(internal)?;
    let ordinal = if is_anchor && !value.is_null() {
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
    if value.is_null() {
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
