//! Durable terminal outcomes for runs whose process and pipes are host-owned.

use super::{Run, log::Replies};
use crate::space::{Receipt, Space};
use crate::{Host, internal, reactions::Observations, worker_calls::Chain};
use calternal_machine::protocol::ExitInfo;
use calternal_types::{AccountId, Actor, ErrorCode, Result};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use std::sync::Arc;
use uuid::Uuid;

/// Ledger state for the accepted run and its terminal outcome.
pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS run_lifecycle (
    id TEXT PRIMARY KEY, account TEXT NOT NULL, target TEXT NOT NULL,
    at INTEGER NOT NULL, outcome TEXT, notice TEXT
);
CREATE INDEX IF NOT EXISTS run_lifecycle_age ON run_lifecycle(at);
";

const MESSAGE: &str = "The host restarted and stopped this agent run.";
const LIMIT: i64 = 32;

/// Durable process and reply status served after the in-memory log is gone.
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Outcome {
    pub(super) exit: ExitInfo,
    pub(super) replies: Replies,
}

pub(super) fn save_start(
    storage: &mut Space,
    run: &Run,
    receipt: &Receipt,
    result: &Value,
) -> Result<()> {
    let now = calternal_types::now_ms();
    let tx = storage.db.transaction().map_err(internal)?;
    tx.execute(
        "DELETE FROM run_lifecycle WHERE outcome IS NOT NULL AND at<?1",
        [now - storage.retention_ms],
    )
    .map_err(internal)?;
    let retained: i64 = tx
        .query_row("SELECT count(*) FROM run_lifecycle", [], |row| row.get(0))
        .map_err(internal)?;
    if retained >= 4096 {
        return Err(calternal_types::Error::unavailable(
            "The space has too many run receipts.",
        ));
    }
    tx.execute(
        "INSERT INTO run_lifecycle VALUES (?1,?2,?3,?4,NULL,NULL)",
        params![
            run.grant.id.to_string(),
            run.actor.account.to_string(),
            run.grant.item.to_string(),
            now
        ],
    )
    .map_err(internal)?;
    receipt.store(&tx, result, now)?;
    tx.commit().map_err(internal)
}

/// Find a dormant space with interrupted work without opening its item files.
pub(crate) fn pending_account(db: &Connection) -> Result<Option<AccountId>> {
    let exists: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='run_lifecycle')",
            [],
            |row| row.get(0),
        )
        .map_err(internal)?;
    if !exists {
        return Ok(None);
    }
    let account: Option<String> = db
        .query_row(
            "SELECT account FROM run_lifecycle WHERE outcome IS NULL LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(internal)?;
    account
        .map(|id| AccountId::parse(&id).map_err(internal))
        .transpose()
}

/// Close orphaned runs while holding the space lock on first open.
pub(crate) fn recover(space: &mut Space, owner: AccountId) -> Result<()> {
    space.runs.recovery_waits = false;
    let pending = space
        .db
        .prepare_cached(
            "SELECT id,target FROM run_lifecycle WHERE account=?1 AND outcome IS NULL LIMIT ?2",
        )
        .map_err(internal)?
        .query_map(params![owner.to_string(), LIMIT], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(internal)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(internal)?;
    for (id, item) in pending {
        let id = Uuid::parse_str(&id).map_err(internal)?;
        let item = Uuid::parse_str(&item).map_err(internal)?;
        if space.runs.find(id).is_ok() {
            continue;
        }
        match notice(space, owner, id, item) {
            Ok(()) => (),
            Err(error)
                if matches!(
                    error.code,
                    ErrorCode::NotFound
                        | ErrorCode::Conflict
                        | ErrorCode::TooLarge
                        | ErrorCode::Forbidden
                ) =>
            {
                // If the target was deleted, externally changed or full, report
                // the stopped run through its log and retain the notice error.
                record_interruption(&space.db, id, &format!("{:?}", error.code))?;
            }
            Err(error) if error.code == ErrorCode::Unavailable => {
                space.runs.recovery_waits = true;
                break;
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn notice(space: &mut Space, owner: AccountId, id: Uuid, item: Uuid) -> Result<()> {
    let head = space.row(item)?.head.clone();
    let plugin = head
        .kind
        .split_once('.')
        .ok_or_else(|| internal("unqualified kind"))?
        .0;
    let actor = Actor::plugin(owner, plugin);
    let input = crate::decode(serde_json::json!({"body": MESSAGE}))?;
    let observations = Observations::new(space, &actor, &Chain::default());
    #[cfg(target_os = "linux")]
    crate::records::append(
        space,
        &actor,
        head,
        input,
        calternal_types::now_ms(),
        None,
        observations,
        Some(id),
    )?;
    #[cfg(not(target_os = "linux"))]
    {
        let _unused = (input, observations, id);
        return Err(calternal_types::Error::unavailable(
            "Run recovery requires the Linux host.",
        ));
    }
    #[cfg(target_os = "linux")]
    Ok(())
}

/// Finish recovery atomically with the notice, or record an unavailable target.
pub(crate) fn record_interruption(db: &Connection, id: Uuid, notice: &str) -> Result<()> {
    store_exit(
        db,
        id,
        &Outcome {
            exit: ExitInfo {
                error: Some(MESSAGE.into()),
                ..ExitInfo::default()
            },
            replies: Replies::default(),
        },
        Some(notice),
    )
}

fn store_exit(db: &Connection, id: Uuid, outcome: &Outcome, notice: Option<&str>) -> Result<()> {
    db.execute(
        "UPDATE run_lifecycle SET outcome=?2,notice=?3 WHERE id=?1 AND outcome IS NULL",
        params![
            id.to_string(),
            serde_json::to_string(outcome).map_err(internal)?,
            notice
        ],
    )
    .map_err(internal)?;
    Ok(())
}

pub(super) async fn finish(
    host: &Arc<Host>,
    run: &Run,
    exit: ExitInfo,
    replies: Replies,
) -> Result<()> {
    let id = run.grant.id;
    host.run_storage(run.actor.clone(), run.grant.space, move |space| {
        store_exit(&space.db, id, &Outcome { exit, replies }, None)
    })
    .await
}

pub(super) fn outcome(space: &Space, actor: &Actor, id: Uuid) -> Result<Option<Outcome>> {
    let entry: Option<(String, String)> = space.db.query_row(
        "SELECT target,outcome FROM run_lifecycle WHERE id=?1 AND account=?2 AND outcome IS NOT NULL",
        params![id.to_string(), actor.account.to_string()],
        |row| Ok((row.get(0)?, row.get(1)?)),
    ).optional().map_err(internal)?;
    let Some((target, raw)) = entry else {
        return Ok(None);
    };
    let target = Uuid::parse_str(&target).map_err(internal)?;
    space.permits(actor, &space.row(target)?.head.kind, false)?;
    serde_json::from_str(&raw).map(Some).map_err(internal)
}
