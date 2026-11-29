//! Per-space ledger, declaration cache and publication recovery.
use crate::declarations::{self, Collection, Fields, Kind, Plugin};
use crate::worker_calls::InstalledCode;
use crate::{Call, decode, identity, internal};
use calternal_fsio::DataLock;
use calternal_fsio::beneath::Folder;
use calternal_types::{AccountId, Actor, Error, ErrorCode, Result, SpaceId};
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::OnceLock;
use uuid::Uuid;

mod maintenance;
pub(crate) use maintenance::Receipt;

pub(crate) const TRASH_MS: i64 = 30 * 86_400_000;
/// Maximum indexed items and retained Trash entries in one space.
pub(crate) const SPACE_ITEMS: usize = 10_000;
pub(crate) const ITEM_BYTES: usize = 32 * 1024 * 1024;

const VIEWER_STATE_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS viewer_state (
  plugin TEXT NOT NULL, item TEXT NOT NULL, name TEXT NOT NULL, value TEXT NOT NULL, ordinal INTEGER,
  account TEXT NOT NULL, PRIMARY KEY(plugin,account,item,name)
);
";

const SCHEMA: &str = "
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
  run_writer TEXT, PRIMARY KEY (item,anchor)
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

// Retire unpromoted seal receipts on the first open of an earlier ledger.
fn retire_seal_receipts(db: &mut Connection) -> Result<()> {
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

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Head {
    pub(crate) id: Uuid,
    pub(crate) path: String,
    pub(crate) kind: String,
    pub(crate) author: String,
    pub(crate) version: u64,
    pub(crate) edited: i64,
    pub(crate) prefix: u64,
    pub(crate) length: u64,
    pub(crate) hash: [u8; 32],
}

#[derive(Clone)]
pub(crate) struct Row {
    pub(crate) head: Head,
    pub(crate) fields: Fields,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Placement {
    pub(crate) destination: String,
    pub(crate) before: Option<[u8; 32]>,
    pub(crate) after: Option<[u8; 32]>,
    pub(crate) stage: Option<String>,
}

pub(crate) struct Space {
    pub(crate) db: Connection,
    pub(crate) files: Folder,
    pub(crate) pending_dir: Folder,
    pub(crate) rows: BTreeMap<Uuid, Row>,
    pub(crate) plugins: BTreeMap<String, Plugin>,
    pub(crate) refusal_policy: declarations::refusals::Policy,
    pub(crate) browser_catalog: OnceLock<Value>,
    pub(crate) live: crate::live::Hub,
    pub(crate) runs: crate::runs::Runs,
    pub(crate) code: BTreeMap<String, InstalledCode>,
    pub(crate) worker_processes: std::sync::Arc<tokio::sync::Semaphore>,
    pub(crate) retention_ms: i64,
    pub(crate) key: [u8; 32],
    pub(crate) storage_owner: u32,
    pub(crate) seen: BTreeMap<Uuid, crate::records::Signature>,
    pub(crate) id: SpaceId,
    pub(crate) owner_display: Option<(AccountId, String)>,
    pub(crate) recovery_needed: bool,
    pub(crate) next_trash_check: i64,
    pub(crate) zones: crate::clock::Zones,
    _lock: DataLock,
}

impl Space {
    pub(crate) fn open(root: &Path, id: SpaceId, retention_ms: i64) -> Result<Self> {
        calternal_fsio::create_dir_all_durable(root).map_err(internal)?;
        let metadata = std::fs::symlink_metadata(root).map_err(internal)?;
        if !metadata.is_dir() || metadata.mode() & 0o022 != 0 {
            return Err(Error::forbidden(
                "The host storage base must be a real directory writable only by its owner.",
            ));
        }
        // Only the operator path starts with a pathname lookup. Every space
        // component is opened relative to that pinned directory, without links.
        let base = Folder::open_existing(root).map_err(internal)?;
        let owner = metadata.uid();
        let id_text = id.to_string();
        let spaces = storage_child(&base, root, "spaces", owner)?;
        let files = storage_child(&spaces, &root.join("spaces"), &id_text, owner)?;
        let state = storage_child(&base, root, "state", owner)?;
        let private = root.join("state").join(&id_text);
        storage_child(&state, &root.join("state"), &id_text, owner)?;
        calternal_fsio::private::directory(&private).map_err(internal)?;
        let pending = private.join("pending");
        calternal_fsio::private::directory(&pending).map_err(internal)?;
        let private_handle = std::fs::File::open(&private).map_err(internal)?;
        let lock = DataLock::acquire_at(&private_handle, &private).map_err(internal)?;
        let ledger = private.join("ledger.sqlite3");
        calternal_fsio::private::file(&ledger).map_err(internal)?;
        let mut db = Connection::open(ledger).map_err(internal)?;
        db.execute_batch(SCHEMA).map_err(internal)?;
        crate::installation::ensure_sequence(&mut db)?;
        retire_seal_receipts(&mut db)?;
        let has_writer = db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('records') WHERE name='run_writer')",
                [],
                |row| row.get::<_, bool>(0),
            )
            .map_err(internal)?;
        if !has_writer {
            db.execute("ALTER TABLE records ADD COLUMN run_writer TEXT", [])
                .map_err(internal)?;
        }
        db.execute_batch(VIEWER_STATE_SCHEMA).map_err(internal)?;
        let key: Option<Vec<u8>> = db
            .query_row("SELECT key FROM key_material WHERE id=1", [], |row| {
                row.get(0)
            })
            .optional()
            .map_err(internal)?;
        let key = match key {
            Some(bytes) => bytes
                .try_into()
                .map_err(|_| internal("invalid ledger key"))?,
            None => {
                let mut bytes = [0; 32];
                getrandom::fill(&mut bytes).map_err(internal)?;
                db.execute("INSERT INTO key_material VALUES(1,?1)", [&bytes[..]])
                    .map_err(internal)?;
                bytes
            }
        };
        let mut space = Self {
            refusal_policy: declarations::refusals::Policy::open(&db)?,
            zones: crate::clock::Zones::open(&db)?,
            db,
            files,
            pending_dir: Folder::open_existing(&pending).map_err(internal)?,
            rows: BTreeMap::new(),
            plugins: BTreeMap::new(),
            browser_catalog: OnceLock::new(),
            live: crate::live::Hub::default(),
            runs: crate::runs::Runs::default(),
            code: BTreeMap::new(),
            worker_processes: std::sync::Arc::new(tokio::sync::Semaphore::new(
                crate::worker_runtime::SPACE_WORKER_PROCESSES,
            )),
            retention_ms,
            key,
            storage_owner: owner,
            seen: BTreeMap::new(),
            id,
            owner_display: None,
            recovery_needed: true,
            next_trash_check: 0,
            _lock: lock,
        };
        space.recover()?;
        Ok(space)
    }

    // Assign rows written by the earlier personal-only schema to the
    // verified sole viewer. A single atomic conversion preserves drafts and anchors.
    pub(crate) fn scope_existing_viewer_state(&mut self, owner: AccountId) -> Result<()> {
        let scoped: bool = self.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('viewer_state') WHERE name='account')",
            [],
            |row| row.get(0),
        ).map_err(internal)?;
        if scoped {
            return Ok(());
        }
        let tx = self.db.transaction().map_err(internal)?;
        tx.execute_batch("ALTER TABLE viewer_state RENAME TO personal_viewer_state;")
            .map_err(internal)?;
        tx.execute_batch(VIEWER_STATE_SCHEMA).map_err(internal)?;
        tx.execute(
            "INSERT INTO viewer_state SELECT plugin,item,name,value,ordinal,?1 FROM personal_viewer_state",
            [owner.to_string()],
        ).map_err(internal)?;
        tx.execute_batch("DROP TABLE personal_viewer_state;")
            .map_err(internal)?;
        tx.commit().map_err(internal)
    }

    pub(crate) fn recover(&mut self) -> Result<()> {
        if !self.recovery_needed {
            return Ok(());
        }
        // A failed append finalization may have left the connection in
        // WAL NORMAL. Re-establish FULL before replaying a pending write.
        self.db
            .pragma_update(None, "synchronous", "FULL")
            .map_err(internal)?;
        self.db
            .pragma_update(None, "wal_autocheckpoint", 1_000)
            .map_err(internal)?;
        let pending: Option<String> = self
            .db
            .query_row("SELECT data FROM publication WHERE id=1", [], |row| {
                row.get(0)
            })
            .optional()
            .map_err(internal)?;
        if let Some(pending) = pending {
            self.publish(&serde_json::from_str::<Vec<Placement>>(&pending).map_err(internal)?)?;
        }
        for name in self.pending_dir.entry_names(3_100).map_err(internal)? {
            self.pending_dir.remove(&name).map_err(internal)?;
        }
        crate::records::recover_pending(self)?;
        self.load_plugins()?;
        self.rebuild()?;
        self.recovery_needed = false;
        Ok(())
    }

    pub(crate) fn hash(&self, bytes: &[u8]) -> [u8; 32] {
        *blake3::keyed_hash(&self.key, bytes).as_bytes()
    }

    pub(crate) fn read_optional(&self, relative: &str) -> Result<Option<Vec<u8>>> {
        match self.open_regular(relative) {
            Ok(file) => bounded_read(file, ITEM_BYTES).map(Some),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(internal(err)),
        }
    }

    pub(crate) fn open_folder(&self, relative: &str, create: bool) -> std::io::Result<Folder> {
        let mut parts = calternal_fsio::beneath::plain_parts(relative)?.into_iter();
        let mut current = self
            .files
            .child(parts.next().expect("nonempty path"), create)?;
        for component in parts {
            current = current.child(component, create)?;
        }
        Ok(current)
    }

    pub(crate) fn open_regular(&self, relative: &str) -> std::io::Result<std::fs::File> {
        let (parent, name) = relative
            .rsplit_once('/')
            .ok_or(std::io::ErrorKind::InvalidInput)?;
        let file = self.open_folder(parent, false)?.open_file(name)?;
        if file.metadata()?.nlink() != 1 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "linked file",
            ));
        }
        Ok(file)
    }

    pub(crate) fn read_item(&self, head: &Head) -> Result<Vec<u8>> {
        self.read_optional(&head.path)?
            .ok_or_else(|| Error::conflict("The item file is missing from disk."))
    }

    pub(crate) fn kind<'a>(&'a self, qualified: &'a str) -> Result<Kind<'a>> {
        qualified
            .split_once('.')
            .and_then(|(plugin, id)| {
                declarations::view_kind(qualified, self.plugins.get(plugin)?, id)
            })
            .ok_or_else(|| Error::not_found("Kind was not found."))
    }

    pub(crate) fn collection(&self, qualified: &str) -> Result<&Collection> {
        self.collection_with_owner(qualified)
            .map(|(_, collection)| collection)
    }

    pub(crate) fn collection_with_owner<'a, 'b>(
        &'a self,
        qualified: &'b str,
    ) -> Result<(&'b str, &'a Collection)> {
        qualified
            .split_once(":collections/")
            .or_else(|| qualified.split_once('.'))
            .and_then(|(plugin, id)| Some((plugin, self.plugins.get(plugin)?.collections.get(id)?)))
            .ok_or_else(|| Error::not_found("Collection was not found."))
    }

    pub(crate) fn row(&self, id: Uuid) -> Result<&Row> {
        self.rows
            .get(&id)
            .ok_or_else(|| Error::not_found("Item was not found."))
    }

    pub(crate) fn permits(&self, actor: &Actor, kind: &str, write: bool) -> Result<()> {
        let (plugin, _) = identity(actor);
        let owning_plugin = kind.split_once('.').map(|(owner, _)| owner);
        if actor.via.is_none()
            || owning_plugin == Some(plugin)
            || (!write
                && self
                    .plugins
                    .get(plugin)
                    .is_some_and(|decl| decl.manifest.reads.iter().any(|id| id == kind)))
        {
            Ok(())
        } else {
            Err(Error::not_found("Item or kind was not found."))
        }
    }

    fn check_actor(&self, actor: &Actor) -> Result<()> {
        if let Some(
            calternal_types::Via::Plugin { plugin } | calternal_types::Via::Run { plugin, .. },
        ) = &actor.via
            && !self.plugins.contains_key(plugin)
        {
            return Err(Error::forbidden("The calling plugin is unavailable."));
        }
        Ok(())
    }

    pub(crate) fn prepare_write(
        &self,
        actor: &Actor,
        call: Call,
    ) -> Result<crate::write::PreparedWrite> {
        self.check_actor(actor)?;
        crate::write::prepare(self, actor, decode(call.input)?, call.idempotency_key)
    }

    pub(crate) fn write_call(
        &mut self,
        actor: &Actor,
        call: Call,
    ) -> Result<crate::write::Written> {
        let prepared = self.prepare_write(actor, call)?;
        crate::write::write(self, actor, prepared)
    }

    pub(crate) fn call(&mut self, actor: &Actor, call: Call) -> Result<Value> {
        if call.call == "s.write" {
            return Ok(self.write_call(actor, call)?.value);
        }
        self.check_actor(actor)?;
        match call.call.as_str() {
            "s.me" => Ok(json!({"id":actor.account,"role":"owner"})),
            "s.space" => Ok(json!({"id":self.id})),
            "s.declarations" => Ok(if actor.via.is_none() {
                self.browser_catalog
                    .get_or_init(|| declarations::browser::describe(self, actor))
                    .clone()
            } else {
                declarations::browser::describe(self, actor)
            }),
            "s.refusals.set" => self.set_refusal(actor, call.input),
            "s.query" => crate::query::query(self, actor, decode(call.input)?),
            "s.read" => crate::query::read(self, actor, decode(call.input)?),
            "s.state" => {
                crate::query::state(self, actor, decode(call.input)?, call.idempotency_key)
            }
            "index.rebuild" if actor.via.is_none() => {
                self.rebuild()?;
                Ok(json!({"items":self.rows.len()}))
            }
            name if self.coded(name).is_ok() => Err(Error::unavailable(
                "Coded operations require an isolated asynchronous worker.",
            )),
            name => crate::query::open_extension(self, actor, name, &call.input)?
                .ok_or_else(|| Error::forbidden("Call is unavailable.")),
        }
    }

    pub(crate) fn rebuild(&mut self) -> Result<()> {
        let mut indexed = BTreeMap::new();
        let heads = {
            let mut stmt = self
                .db
                .prepare_cached("SELECT data FROM head")
                .map_err(internal)?;
            stmt.query_map([], |row| row.get::<_, String>(0))
                .map_err(internal)?
                .collect::<std::result::Result<Vec<_>, _>>()
                .map_err(internal)?
        };
        for encoded in heads {
            let head: Head = serde_json::from_str(&encoded).map_err(internal)?;
            let file = self.open_regular(&head.path).map_err(internal)?;
            let bytes = bounded_read(file, ITEM_BYTES)?;
            let prefix = bytes
                .get(..head.prefix as usize)
                .ok_or_else(|| Error::conflict("Item file was shortened on disk."))?;
            if self.hash(prefix) != head.hash {
                return Err(Error::conflict(
                    "Item frontmatter or body was altered on disk.",
                ));
            }
            let (fields, _) =
                declarations::parse_item(std::str::from_utf8(prefix).map_err(internal)?)?;
            indexed.insert(head.id, Row { head, fields });
        }
        self.rows = indexed;
        self.seen.clear();
        Ok(())
    }

    pub(crate) fn stage(
        &self,
        path: String,
        before: Option<[u8; 32]>,
        after: Option<&[u8]>,
    ) -> Result<Placement> {
        let stage = if let Some(bytes) = after {
            let mut file = self.pending_dir.create_temp("write").map_err(internal)?;
            file.file().write_all(bytes).map_err(internal)?;
            let name = Uuid::now_v7().to_string();
            Some(
                file.persist(|i| (i == 1).then(|| name.clone()))
                    .map_err(internal)?,
            )
        } else {
            None
        };
        Ok(Placement {
            destination: path,
            before,
            after: after.map(|value| self.hash(value)),
            stage,
        })
    }

    pub(crate) fn finish(&mut self, placements: &[Placement]) -> Result<()> {
        self.publish(placements)?;
        for placement in placements {
            if let Some(stage) = &placement.stage {
                self.pending_dir.remove(stage).map_err(internal)?;
            }
        }
        self.pending_dir.sync().map_err(internal)?;
        self.recovery_needed = false;
        Ok(())
    }

    fn publish(&self, placements: &[Placement]) -> Result<()> {
        for p in placements {
            let existing = self
                .read_optional(&p.destination)?
                .map(|bytes| self.hash(&bytes));
            if existing == p.after {
                continue;
            }
            if existing != p.before {
                return Err(Error::conflict("A pending destination changed on disk."));
            }
            let (parent, name) = p
                .destination
                .rsplit_once('/')
                .ok_or_else(|| internal("placement has no directory"))?;
            let folder = self
                .open_folder(parent, p.after.is_some())
                .map_err(internal)?;
            if let Some(stage) = &p.stage {
                let bytes = bounded_read(
                    self.pending_dir.open_file(stage).map_err(internal)?,
                    ITEM_BYTES,
                )?;
                if Some(self.hash(&bytes)) != p.after {
                    return Err(internal("staged publication changed"));
                }
                let temporary_name = format!("{}{}", calternal_fsio::TEMP_PREFIX, stage);
                let mut temp = match folder.create_temp(&temporary_name) {
                    Ok(temp) => temp,
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                        folder.remove(&temporary_name).map_err(internal)?;
                        folder.create_temp(&temporary_name).map_err(internal)?
                    }
                    Err(error) => return Err(internal(error)),
                };
                temp.file().write_all(&bytes).map_err(internal)?;
                if p.before.is_some() {
                    temp.replace(name).map_err(internal)?;
                } else {
                    temp.persist(|i| (i == 1).then(|| name.to_owned()))
                        .map_err(internal)?;
                }
            } else {
                folder.remove(name).map_err(internal)?;
                folder.sync().map_err(internal)?;
            }
        }
        self.db
            .execute("DELETE FROM publication WHERE id=1", [])
            .map_err(internal)?;
        Ok(())
    }
}

fn storage_child(parent: &Folder, path: &Path, name: &str, owner: u32) -> Result<Folder> {
    let child = parent.child(name, true).map_err(internal)?;
    // Every caller has verified that this parent excludes outside writers
    // before walking into it, so only the host identity can swap this entry.
    let metadata = std::fs::symlink_metadata(path.join(name)).map_err(internal)?;
    if !metadata.is_dir() || metadata.uid() != owner || metadata.mode() & 0o022 != 0 {
        return Err(Error::forbidden(
            "The host storage tree must be writable only by its owner.",
        ));
    }
    Ok(child)
}

pub(crate) fn bounded_read(file: std::fs::File, limit: usize) -> Result<Vec<u8>> {
    let mut content = Vec::new();
    file.take((limit + 1) as u64)
        .read_to_end(&mut content)
        .map_err(internal)?;
    if content.len() > limit {
        return Err(Error::new(
            ErrorCode::TooLarge,
            "File exceeds its byte limit.",
        ));
    }
    Ok(content)
}

#[cfg(test)]
mod root_tests {
    use super::*;

    #[test]
    fn linked_space_directory_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();
        let id = SpaceId::new();
        let spaces = root.path().join("spaces");
        std::fs::create_dir(&spaces).unwrap();
        std::os::unix::fs::symlink(target.path(), spaces.join(id.to_string())).unwrap();
        assert!(Space::open(root.path(), id, 86_400_000).is_err());
        assert!(!root.path().join("state").exists());
        assert_eq!(std::fs::read_dir(target.path()).unwrap().count(), 0);
    }
}
