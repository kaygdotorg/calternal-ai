//! SQLite queue stored with the same transaction as the publication.

use super::{Batch, Observation};
use crate::internal;
use calternal_types::{AccountId, Error, ErrorCode, Result};
use rusqlite::{Connection, OptionalExtension, params};

pub(super) const OUTBOX_BYTES: usize = 8 * 1024 * 1024;
pub(super) const OUTBOX_EVENTS: usize = 128;
const OUTBOX_REQUESTS: i64 = 32;
const ATTEMPTS: i64 = 6;
const FAILED_LIMIT: i64 = 128;

/// Tables shared by publication and the startup queue scanner.
pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS change_deliveries (
    event TEXT PRIMARY KEY, batch TEXT NOT NULL, account TEXT NOT NULL,
    due INTEGER NOT NULL, attempts INTEGER NOT NULL, data TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS change_deliveries_due ON change_deliveries(due);
CREATE TABLE IF NOT EXISTS change_receipt_pins (
    event TEXT NOT NULL, actor TEXT NOT NULL, gesture BLOB NOT NULL,
    PRIMARY KEY(event,actor,gesture)
);
CREATE INDEX IF NOT EXISTS change_receipts_by_gesture ON change_receipt_pins(actor,gesture);
CREATE TRIGGER IF NOT EXISTS change_delivery_unpin AFTER DELETE ON change_deliveries BEGIN
    DELETE FROM change_receipt_pins WHERE event=OLD.event;
END;
CREATE TABLE IF NOT EXISTS change_delivery_failures (
    seq INTEGER PRIMARY KEY, event TEXT NOT NULL, at INTEGER NOT NULL,
    attempts INTEGER NOT NULL, reason TEXT NOT NULL,
    plugin TEXT NOT NULL, selector TEXT NOT NULL, item TEXT NOT NULL
);
";

impl Batch {
    /// Verify capacity under the publishing space lock.
    pub(super) fn reserve(&self, db: &Connection) -> Result<()> {
        let count: i64 = db
            .query_row(
                "SELECT count(DISTINCT batch) FROM change_deliveries",
                [],
                |row| row.get(0),
            )
            .map_err(internal)?;
        if count >= OUTBOX_REQUESTS {
            return Err(Error::unavailable(
                "Too many change deliveries are awaiting retry.",
            ));
        }
        Ok(())
    }

    /// Install the reserved queue entries inside the publication transaction.
    pub(crate) fn store(&self, tx: &Connection, account: AccountId, now: i64) -> Result<()> {
        let Some((batch, _)) = self.events.first() else {
            return Ok(());
        };
        let mut insert = tx
            .prepare_cached("INSERT INTO change_deliveries VALUES (?1,?2,?3,?4,0,?5)")
            .map_err(internal)?;
        for (event, data) in &self.events {
            insert
                .execute(params![event, batch, account.to_string(), now, data])
                .map_err(internal)?;
        }
        Ok(())
    }
}

/// Count both previous queue tables without reading or altering their payloads.
pub(crate) fn previous_outbox_rows(db: &Connection) -> Result<i64> {
    let mut count = 0;
    for (table, query) in [
        (
            "pending_observations",
            "SELECT count(*) FROM pending_observations",
        ),
        (
            "prepared_observations",
            "SELECT count(*) FROM prepared_observations",
        ),
    ] {
        let exists: bool = db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?1)",
                [table],
                |row| row.get(0),
            )
            .map_err(internal)?;
        if exists {
            count += db
                .query_row(query, [], |row| row.get::<_, i64>(0))
                .map_err(internal)?;
        }
    }
    Ok(count)
}

/// Find the account of one ready delivery without opening item files or workers.
pub(crate) fn next_observation(db: &Connection) -> Result<Option<AccountId>> {
    let exists: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='change_deliveries')",
            [],
            |row| row.get(0),
        )
        .map_err(internal)?;
    if !exists {
        return Ok(None);
    }
    let account: Option<String> = db
        .query_row(
            "SELECT account FROM change_deliveries WHERE due<=?1 ORDER BY due,rowid LIMIT 1",
            [calternal_types::now_ms()],
            |row| row.get(0),
        )
        .optional()
        .map_err(internal)?;
    let account = match account {
        Some(account) => Some(account),
        None => db
            .query_row(
                "SELECT json_extract(data,'$.actor.account') FROM pending_append
             WHERE json_type(data,'$.deliveries.events[0]') IS NOT NULL",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(internal)?,
    };
    account
        .map(|id| AccountId::parse(&id).map_err(internal))
        .transpose()
}

/// Spend one attempt durably before handing the delivery to the worker.
pub(super) fn begin(db: &mut Connection) -> Result<Option<Observation>> {
    let now = calternal_types::now_ms();
    let tx = db.transaction().map_err(internal)?;
    let row: Option<(String, i64, String)> = tx.query_row(
        "SELECT event,attempts,data FROM change_deliveries WHERE due<=?1 ORDER BY due,rowid LIMIT 1",
        [now],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    ).optional().map_err(internal)?;
    let Some((key, attempts, data)) = row else {
        return Ok(None);
    };
    if attempts == ATTEMPTS {
        fail(&tx, &key, attempts, "Interrupted without acknowledgment")?;
        tx.commit().map_err(internal)?;
        return Ok(None);
    }
    // Record entry into the attempt before invoking code. A process stop
    // consumes the attempt and leaves the exact event for the next retry.
    let delay = 500i64 << attempts;
    tx.execute(
        "UPDATE change_deliveries SET attempts=attempts+1,due=?2 WHERE event=?1",
        params![key, now + delay],
    )
    .map_err(internal)?;
    tx.commit().map_err(internal)?;
    serde_json::from_str(&data).map(Some).map_err(internal)
}

/// Acknowledge success or persist the next retry or terminal failure.
pub(super) fn complete(db: &mut Connection, key: &str, error: Option<ErrorCode>) -> Result<()> {
    match error {
        None => {
            db.execute("DELETE FROM change_deliveries WHERE event=?1", [key])
                .map_err(internal)?;
        }
        Some(error) => {
            let tx = db.transaction().map_err(internal)?;
            let attempts: i64 = tx
                .query_row(
                    "SELECT attempts FROM change_deliveries WHERE event=?1",
                    [key],
                    |row| row.get(0),
                )
                .map_err(internal)?;
            if attempts == ATTEMPTS {
                fail(&tx, key, attempts, &format!("{error:?}"))?;
            } else {
                tx.execute(
                    "UPDATE change_deliveries SET due=?2 WHERE event=?1",
                    params![key, calternal_types::now_ms() + (500i64 << (attempts - 1))],
                )
                .map_err(internal)?;
            }
            tx.commit().map_err(internal)?;
        }
    }
    Ok(())
}

fn fail(tx: &Connection, key: &str, attempts: i64, reason: &str) -> Result<()> {
    tx.execute(
        "INSERT INTO change_delivery_failures(event,at,attempts,reason,plugin,selector,item)
         SELECT event,?2,?3,?4,json_extract(data,'$.plugin'),json_extract(data,'$.selector'),
            json_extract(data,'$.item') FROM change_deliveries WHERE event=?1",
        params![key, calternal_types::now_ms(), attempts, reason],
    )
    .map_err(internal)?;
    tx.execute(
        "DELETE FROM change_delivery_failures WHERE seq <= (
            SELECT seq FROM change_delivery_failures ORDER BY seq DESC LIMIT 1 OFFSET ?1
        )",
        [FAILED_LIMIT],
    )
    .map_err(internal)?;
    tx.execute("DELETE FROM change_deliveries WHERE event=?1", [key])
        .map_err(internal)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reactions::Authority;
    use calternal_types::Actor;
    use uuid::Uuid;

    #[test]
    fn failures_back_off_and_release_capacity_after_six_attempts() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch(SCHEMA).unwrap();
        let actor = Actor::account(AccountId::new());
        let event = Observation {
            authority: Authority {
                actor: actor.clone(),
                ancestry: Vec::new(),
                request: None,
                installation: None,
                run: None,
            },
            plugin: "observer".into(),
            selector: "test.kind".into(),
            item: Uuid::now_v7(),
            key: "test-event".into(),
            before: None,
            after: serde_json::Value::Null,
        };
        Batch {
            events: vec![(event.key.clone(), serde_json::to_string(&event).unwrap())],
        }
        .store(&db, actor.account, 0)
        .unwrap();
        for attempt in 1..=ATTEMPTS {
            let claimed = begin(&mut db).unwrap().unwrap();
            assert_eq!(claimed.key, event.key);
            complete(&mut db, &event.key, Some(ErrorCode::InvalidInput)).unwrap();
            assert!(begin(&mut db).unwrap().is_none());
            if attempt < ATTEMPTS {
                assert_eq!(
                    db.execute("UPDATE change_deliveries SET due=0", [])
                        .unwrap(),
                    1
                );
            }
        }
        assert_eq!(
            db.query_row(
                "SELECT attempts, reason FROM change_delivery_failures",
                [],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            )
            .unwrap(),
            (ATTEMPTS, "InvalidInput".into())
        );
        assert_eq!(
            db.query_row("SELECT count(*) FROM change_deliveries", [], |row| row
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }
}
