//! Viewer-state revisions for a bound draft or automatic read cursor.

use calternal_types::Result;
use rusqlite::{OptionalExtension, params};
use serde_json::Value;
use uuid::Uuid;

use crate::{internal, space::Space};

pub(super) fn stored(
    space: &Space,
    owner: &str,
    item: Uuid,
    name: &str,
    account: &str,
) -> Result<Option<(Value, Option<i64>)>> {
    let row: Option<(String, Option<i64>)> = space.db
        .prepare_cached("SELECT value,ordinal FROM viewer_state WHERE plugin=?1 AND item=?2 AND name=?3 AND account=?4")
        .map_err(internal)?
        .query_row(params![owner, item.to_string(), name, account], |row| {
            Ok((row.get(0)?, row.get(1)?))
        }).optional().map_err(internal)?;
    row.map(|(value, ordinal)| Ok((serde_json::from_str(&value).map_err(internal)?, ordinal)))
        .transpose()
}
