//! Bounded plugin bundle reads, validation and durable installation.
mod approval;
mod update;

use crate::declarations;
use crate::internal;
use crate::space::{Space, bounded_read};
use crate::worker_calls::{InstalledCode, validate_registrations};
use calternal_fsio::beneath::Folder;
use calternal_plugin_host::operations::Registrations;
use calternal_types::{Error, Result};
use rusqlite::{Connection, params};
use std::collections::BTreeMap;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

const PLUGIN_BYTES: usize = 16 * 1024 * 1024;
const PLUGIN_FILES: usize = 256;
const SPACE_INSTALLATIONS: usize = 32;

const INSTALLATIONS: &str = "CREATE TABLE IF NOT EXISTS installations (
    sequence INTEGER PRIMARY KEY, plugin TEXT NOT NULL UNIQUE, digest BLOB NOT NULL
);";

/// Open the installation and approval tables. Preserve the installation
/// order when the original sequence schema needs conversion.
pub(crate) fn ensure_schema(db: &mut Connection) -> Result<()> {
    db.execute_batch(INSTALLATIONS).map_err(internal)?;
    let sequenced = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('installations') WHERE name='sequence')",
            [],
            |row| row.get::<_, bool>(0),
        )
        .map_err(internal)?;
    if !sequenced {
        let tx = db.transaction().map_err(internal)?;
        tx.execute_batch("ALTER TABLE installations RENAME TO unsequenced_installations;")
            .map_err(internal)?;
        tx.execute_batch(INSTALLATIONS).map_err(internal)?;
        tx.execute_batch(
            "INSERT INTO installations(sequence,plugin,digest)
             SELECT rowid, plugin, digest FROM unsequenced_installations ORDER BY rowid;
             DROP TABLE unsequenced_installations;",
        )
        .map_err(internal)?;
        tx.commit().map_err(internal)?;
    }
    db.execute_batch(approval::SCHEMA).map_err(internal)
}

pub(crate) fn requires_approval(manifest: &calternal_format::Manifest) -> bool {
    !manifest.programs.is_empty() || !manifest.destinations.is_empty()
}

impl Space {
    pub(crate) fn load_plugins(&mut self) -> Result<()> {
        let mut plugins = Vec::new();
        let mut code = BTreeMap::new();
        let mut stmt = self
            .db
            .prepare_cached("SELECT i.plugin,i.digest,r.data FROM installations AS i LEFT JOIN worker_registrations AS r ON r.plugin=i.plugin ORDER BY i.sequence")
            .map_err(internal)?;
        let trusted = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Vec<u8>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ))
            })
            .map_err(internal)?;
        for row in trusted {
            let (name, digest, registration) = row.map_err(internal)?;
            let installed = self
                .open_folder(&format!(".calternal/plugins/{name}"), false)
                .map_err(internal)?;
            let files = bundle_from(&installed)?;
            if digest != self.bundle_digest(&files) {
                return Err(Error::conflict("An installed plugin was altered on disk."));
            }
            let plugin = declarations::parse_plugin(&files, true, Some(&name), &plugins)?;
            check_save_context(&plugin)?;
            self.set_program_permissions(&plugin, files.keys())?;
            if let Some(registration) = registration {
                let registration = serde_json::from_str(&registration).map_err(internal)?;
                let source = files
                    .get("operations.ts")
                    .ok_or_else(|| internal("registered source missing"))?;
                let mut installed = InstalledCode::new(source.clone(), registration);
                installed.endpoint = self
                    .code
                    .get(&name)
                    .and_then(|existing| existing.endpoint.clone());
                code.insert(name.clone(), installed);
            }
            plugins.push(plugin);
        }
        self.browser_catalog.take();
        self.plugins = plugins
            .into_iter()
            .map(|plugin| (plugin.manifest.id.clone(), plugin))
            .collect();
        self.refusal_policy
            .reload(self.plugins.values().map(|plugin| &plugin.manifest));
        self.code = code;
        Ok(())
    }

    fn set_program_permissions<'a>(
        &self,
        plugin: &declarations::Plugin,
        paths: impl Iterator<Item = &'a String>,
    ) -> Result<()> {
        use std::os::unix::fs::PermissionsExt;
        for path in paths.filter(|path| {
            path.starts_with("bin/")
                || plugin
                    .manifest
                    .programs
                    .values()
                    .any(|program| !program.image && program.path.as_ref() == Some(path))
        }) {
            let file = self
                .open_regular(&format!(".calternal/plugins/{}/{path}", plugin.manifest.id))
                .map_err(internal)?;
            let mut permissions = file.metadata().map_err(internal)?.permissions();
            permissions.set_mode(0o555);
            file.set_permissions(permissions).map_err(internal)?;
        }
        Ok(())
    }

    pub(crate) fn bundle_digest(&self, files: &BTreeMap<String, Vec<u8>>) -> [u8; 32] {
        let mut digest = blake3::Hasher::new_keyed(&self.key);
        for (path, content) in files {
            digest.update(&(path.len() as u64).to_le_bytes());
            digest.update(path.as_bytes());
            digest.update(&(content.len() as u64).to_le_bytes());
            digest.update(content);
        }
        *digest.finalize().as_bytes()
    }

    #[cfg(test)]
    pub(crate) fn install(
        &mut self,
        files: BTreeMap<String, Vec<u8>>,
        official: bool,
        registration: Option<Registrations>,
    ) -> Result<()> {
        let declaration = self.candidate(&files, official, None)?;
        if requires_approval(&declaration.manifest) {
            return Err(Error::forbidden(
                "The space Owner must review and approve this plugin.",
            ));
        }
        let digest = self.bundle_digest(&files);
        self.install_candidate(files, declaration, digest, registration, None)
    }

    pub(crate) fn candidate(
        &self,
        files: &BTreeMap<String, Vec<u8>>,
        official: bool,
        id: Option<&str>,
    ) -> Result<declarations::Plugin> {
        let installed = self
            .plugins
            .iter()
            .filter(|(name, _)| Some(name.as_str()) != id)
            .map(|(_, plugin)| plugin.clone())
            .collect::<Vec<_>>();
        let declaration = declarations::parse_plugin(files, official, id, &installed)?;
        check_save_context(&declaration)?;
        Ok(declaration)
    }

    pub(crate) fn install_candidate(
        &mut self,
        files: BTreeMap<String, Vec<u8>>,
        declaration: declarations::Plugin,
        digest: [u8; 32],
        registration: Option<Registrations>,
        image: Option<&str>,
    ) -> Result<()> {
        if self.plugins.len() >= SPACE_INSTALLATIONS {
            return Err(Error::new(
                calternal_types::ErrorCode::TooLarge,
                "The space has reached its installed plugin limit.",
            ));
        }
        if self.plugins.contains_key(&declaration.manifest.id) {
            return Err(Error::conflict(
                "A plugin with that ID is already installed.",
            ));
        }
        let base = format!(".calternal/plugins/{}", declaration.manifest.id);
        match self.open_folder(&base, false) {
            Ok(_) => {
                return Err(Error::conflict(
                    "The plugin destination is already occupied.",
                ));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(internal(error)),
        }
        let code = registration
            .map(|registration| {
                validate_registrations(&declaration, &self.plugins, &registration)?;
                let source = files
                    .get("operations.ts")
                    .ok_or_else(|| internal("probed source missing"))?;
                Ok::<_, Error>(InstalledCode::new(source.clone(), registration))
            })
            .transpose()?;
        self.recovery_needed = true;
        let placements = files
            .iter()
            .map(|(path, data)| self.stage(format!("{base}/{path}"), None, Some(data)))
            .collect::<Result<Vec<_>>>()?;
        let tx = self.db.transaction().map_err(internal)?;
        tx.execute(
            "INSERT INTO installations(plugin,digest) VALUES(?1,?2)",
            params![declaration.manifest.id, &digest[..]],
        )
        .map_err(internal)?;
        if requires_approval(&declaration.manifest) {
            approval::store(&tx, &declaration.manifest, image)?;
        }
        if let Some(code) = &code {
            tx.execute(
                "INSERT INTO worker_registrations VALUES(?1,?2)",
                params![
                    declaration.manifest.id,
                    serde_json::to_string(&code.registration).map_err(internal)?
                ],
            )
            .map_err(internal)?;
        }
        tx.execute(
            "INSERT INTO publication VALUES(1,?1)",
            [serde_json::to_string(&placements).map_err(internal)?],
        )
        .map_err(internal)?;
        tx.commit().map_err(internal)?;
        self.finish(&placements)?;
        self.recovery_needed = true;
        self.set_program_permissions(&declaration, files.keys())?;
        self.recovery_needed = false;
        if let Some(code) = code {
            self.code.insert(declaration.manifest.id.clone(), code);
        }
        self.browser_catalog.take();
        self.refusal_policy.index(&declaration.manifest);
        self.plugins
            .insert(declaration.manifest.id.clone(), declaration);
        Ok(())
    }
}

// The shared add/change renderer checks the final typed item for every
// caller. Reject dependencies its clock-only evaluation cannot resolve.
fn check_save_context(plugin: &declarations::Plugin) -> Result<()> {
    for kind in plugin.kinds.values().filter(|kind| !kind.checks.is_empty()) {
        let field = |name: &str| {
            !matches!(
                name,
                "id" | "kind" | "created" | "edited" | "at" | "author" | "anchor"
            ) && kind
                .fields
                .get(name)
                .is_some_and(|decl| !decl.from_metadata && decl.sidecar.is_none() && !decl.heading)
        };
        let checks = kind.checks.iter().map(|(check, _)| check);
        let computed = kind
            .fields
            .values()
            .filter_map(|field| field.expression.as_ref());
        if checks
            .chain(computed)
            .any(|expr| !expr.uses_only_row_and_clock(field))
        {
            return Err(Error::forbidden(
                "The kind's save checks require unavailable context.",
            ));
        }
    }
    Ok(())
}

fn visit(
    dir: &Folder,
    parent: &str,
    remaining: &mut usize,
    out: &mut BTreeMap<String, Vec<u8>>,
) -> Result<()> {
    for name in dir.entry_names(PLUGIN_FILES).map_err(internal)? {
        let path = format!("{parent}{name}");
        if out.len() >= PLUGIN_FILES || name.starts_with('.') || name.chars().any(char::is_control)
        {
            return Err(Error::invalid_input(
                "Plugin has too many entries or contains an invalid name.",
            ));
        }
        if parent.is_empty() && matches!(name.as_str(), "test" | "README.md") {
            continue;
        }
        if parent.is_empty()
            && matches!(
                name.as_str(),
                "kinds" | "collections" | "sidebars" | "templates" | "programs" | "bin"
            )
        {
            visit(
                &dir.child(&name, false).map_err(internal)?,
                &format!("{path}/"),
                remaining,
                out,
            )?;
        } else {
            let definition = if parent.is_empty() {
                matches!(name.as_str(), "plugin.md" | "operations.ts")
            } else if matches!(
                parent,
                "kinds/" | "collections/" | "sidebars/" | "templates/"
            ) {
                name.ends_with(".md")
            } else {
                matches!(parent, "programs/" | "bin/")
            };
            if !definition {
                return Err(Error::forbidden(
                    "Plugin assets and frames are outside this host slice.",
                ));
            }
            let file = dir.open_file(&name).map_err(internal)?;
            if file.metadata().map_err(internal)?.nlink() != 1 {
                return Err(Error::invalid_input("Plugin contains a hard-linked file."));
            }
            let data = bounded_read(file, *remaining)?;
            *remaining -= data.len();
            out.insert(path, data);
        }
    }
    Ok(())
}
pub(crate) fn bundle(path: &Path) -> Result<BTreeMap<String, Vec<u8>>> {
    bundle_from(&Folder::open_existing(path).map_err(internal)?)
}

fn bundle_from(dir: &Folder) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut files = BTreeMap::new();
    let mut remaining = PLUGIN_BYTES;
    visit(dir, "", &mut remaining, &mut files)?;
    Ok(files)
}

#[cfg(test)]
mod tests {
    #[test]
    fn installation_sequence_is_persisted_in_insertion_order() {
        let root = tempfile::tempdir().unwrap();
        let id = calternal_types::SpaceId::new();
        let mut space = super::Space::open(root.path(), id, 86_400_000).unwrap();
        for plugin in ["z-first", "a-last"] {
            let files = [("plugin.md".into(), format!(
                "---\nplugin: {plugin}\nname: {plugin}\nversion: 1.0.0\nformat: 1\nsends out: nothing\n---\nInstalled.\n"
            ).into_bytes())].into_iter().collect();
            space.install(files, false, None).unwrap();
        }
        drop(space);
        let mut opened = super::Space::open(root.path(), id, 86_400_000).unwrap();
        opened
            .db
            .execute_batch("PRAGMA reverse_unordered_selects=ON; VACUUM;")
            .unwrap();
        let sequence: (i64, i64) = opened
            .db
            .query_row(
                "SELECT (SELECT sequence FROM installations WHERE plugin='z-first'),
                    (SELECT sequence FROM installations WHERE plugin='a-last')",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert!(sequence.0 < sequence.1);
        opened.load_plugins().unwrap();
        assert_eq!(opened.plugins.len(), 2);
    }

    #[test]
    fn earlier_installations_are_upgraded_to_explicit_sequence_once() {
        let root = tempfile::tempdir().unwrap();
        let id = calternal_types::SpaceId::new();
        let mut space = super::Space::open(root.path(), id, 86_400_000).unwrap();
        for plugin in ["z-first", "a-last"] {
            let files = [(
                "plugin.md".into(),
                format!("---\nplugin: {plugin}\nname: {plugin}\nversion: 1.0.0\nformat: 1\n---\n")
                    .into_bytes(),
            )]
            .into_iter()
            .collect();
            space.install(files, false, None).unwrap();
        }
        space
            .db
            .execute_batch(
                "ALTER TABLE installations RENAME TO current_installations;
             CREATE TABLE installations(plugin TEXT PRIMARY KEY, digest BLOB NOT NULL);
             INSERT INTO installations(plugin,digest)
                SELECT plugin,digest FROM current_installations ORDER BY sequence;
             DROP TABLE current_installations;",
            )
            .unwrap();
        drop(space);
        for _ in 0..2 {
            let opened = super::Space::open(root.path(), id, 86_400_000).unwrap();
            let mut rows = opened
                .db
                .prepare("SELECT plugin FROM installations ORDER BY sequence")
                .unwrap();
            let plugins = rows
                .query_map([], |row| row.get::<_, String>(0))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
            assert_eq!(plugins, ["z-first", "a-last"]);
        }
    }

    #[test]
    fn extensions_do_not_authorize_unclassified_assets() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("image.png"), b"<svg/>").unwrap();
        let error = super::bundle(root.path()).unwrap_err();
        assert_eq!(error.code, calternal_types::ErrorCode::Forbidden);
    }
}
