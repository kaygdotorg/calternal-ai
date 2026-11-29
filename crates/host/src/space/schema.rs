//! Per-space SQL schema and journal settings.
use crate::internal;
use calternal_types::Result;
use rusqlite::Connection;

/// Viewer state is scoped to one account and plugin.
pub(super) const VIEWER_STATE_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS viewer_state (
  plugin TEXT NOT NULL, item TEXT NOT NULL, name TEXT NOT NULL, value TEXT NOT NULL, ordinal INTEGER,
  account TEXT NOT NULL, PRIMARY KEY(plugin,account,item,name)
);
";

/// Tables, indexes and durability settings for the content ledger.
pub(super) const SCHEMA: &str = "
PRAGMA journal_mode=WAL;
PRAGMA synchronous=FULL;
PRAGMA secure_delete=ON;
CREATE TABLE IF NOT EXISTS key_material (id INTEGER PRIMARY KEY CHECK(id=1), key BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS head (id TEXT PRIMARY KEY, data TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS worker_registrations (plugin TEXT PRIMARY KEY, data TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS trash (item TEXT PRIMARY KEY, until INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS trash_expiry ON trash(until);
CREATE TABLE IF NOT EXISTS history (
  seq INTEGER PRIMARY KEY, item TEXT NOT NULL, version INTEGER NOT NULL,
  actor TEXT NOT NULL, action TEXT NOT NULL, anchor TEXT, at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS history_age ON history(at);
CREATE UNIQUE INDEX IF NOT EXISTS outside_stamp ON history(item,anchor) WHERE action='outside record';
CREATE TABLE IF NOT EXISTS records (
  item TEXT NOT NULL, anchor TEXT NOT NULL, offset INTEGER NOT NULL, length INTEGER NOT NULL,
  author TEXT NOT NULL, at INTEGER NOT NULL, hash BLOB NOT NULL, ordinal INTEGER NOT NULL,
  PRIMARY KEY (item,anchor)
);
CREATE UNIQUE INDEX IF NOT EXISTS record_anchor ON records(anchor);
CREATE INDEX IF NOT EXISTS records_ordinal ON records(item, ordinal);
CREATE TABLE IF NOT EXISTS receipts (
  actor TEXT NOT NULL, gesture BLOB NOT NULL, fingerprint BLOB NOT NULL,
  result TEXT NOT NULL, at INTEGER NOT NULL, PRIMARY KEY (actor, gesture)
);
CREATE INDEX IF NOT EXISTS receipts_age ON receipts(at);
CREATE TABLE IF NOT EXISTS receipt_usage (
  id INTEGER PRIMARY KEY CHECK(id=1), total INTEGER NOT NULL
);
INSERT INTO receipt_usage SELECT 1,
  (SELECT count(*) FROM receipts)
  WHERE NOT EXISTS (SELECT 1 FROM receipt_usage WHERE id=1);
CREATE TRIGGER IF NOT EXISTS receipt_added AFTER INSERT ON receipts
  BEGIN UPDATE receipt_usage SET total=total+1 WHERE id=1; END;
CREATE TRIGGER IF NOT EXISTS receipt_removed AFTER DELETE ON receipts
  BEGIN UPDATE receipt_usage SET total=total-1 WHERE id=1; END;
CREATE TABLE IF NOT EXISTS pending_append (
  id INTEGER PRIMARY KEY CHECK(id=1), data TEXT NOT NULL, bytes BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS publication (
  id INTEGER PRIMARY KEY CHECK(id=1), data TEXT NOT NULL
);
";

/// Retire unpromoted seal receipts on the first open of an earlier ledger.
pub(super) fn retire_seal_receipts(db: &mut Connection) -> Result<()> {
    let existing = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='recovered_appends')",
        [],
        |row| row.get::<_, bool>(0),
    ).map_err(internal)?;
    if existing {
        let tx = db.transaction().map_err(internal)?;
        tx.execute_batch(
            "DROP TABLE recovered_appends;
             UPDATE receipt_usage SET total=(SELECT count(*) FROM receipts) WHERE id=1;",
        )
        .map_err(internal)?;
        tx.commit().map_err(internal)?;
    }
    Ok(())
}
