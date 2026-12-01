//! Apply approved program changes through the existing publication intent.

use super::{approval, bundle_from};
use crate::{internal, space::Space};
use calternal_format::{Plugin, same_program_update_surface};
use calternal_types::{Error, Result};
use rusqlite::params;
use std::collections::{BTreeMap, BTreeSet};

impl Space {
    pub(super) fn update_programs(
        &mut self,
        files: BTreeMap<String, Vec<u8>>,
        next: Plugin,
        digest: [u8; 32],
        image: Option<&str>,
    ) -> Result<()> {
        if self.runs.is_active() {
            return Err(Error::conflict(
                "Stop the space's runs before updating a plugin.",
            ));
        }
        let id = &next.manifest.id;
        let base = format!(".calternal/plugins/{id}");
        let prior = bundle_from(&self.open_folder(&base, false).map_err(internal)?)?;
        let expected: Vec<u8> = self
            .db
            .query_row(
                "SELECT digest FROM installations WHERE plugin=?1",
                [id],
                |row| row.get(0),
            )
            .map_err(internal)?;
        if expected != self.bundle_digest(&prior) {
            return Err(Error::conflict("The installed plugin was altered on disk."));
        }

        let manifest = |files: &BTreeMap<String, Vec<u8>>| {
            String::from_utf8(files["plugin.md"].clone()).map_err(internal)
        };
        let surface_matches = same_program_update_surface(&manifest(&prior)?, &manifest(&files)?)
            .map_err(crate::declarations::invalid)?;
        let paths: BTreeSet<_> = prior.keys().chain(files.keys()).collect();
        let changed: Vec<_> = paths
            .into_iter()
            .filter(|path| prior.get(*path) != files.get(*path))
            .collect();
        if !surface_matches
            || changed.iter().any(|path| {
                path.as_str() != "plugin.md"
                    && !path.starts_with("programs/")
                    && !path.starts_with("bin/")
            })
        {
            return Err(Error::forbidden(
                "This host can update only plugin programs, destinations and version.",
            ));
        }
        self.recovery_needed = true;
        let placements = changed
            .into_iter()
            .map(|path| {
                self.stage(
                    format!("{base}/{path}"),
                    prior.get(path).map(|data| self.hash(data)),
                    files.get(path).map(Vec::as_slice),
                )
            })
            .collect::<Result<Vec<_>>>()?;
        let tx = self.db.transaction().map_err(internal)?;
        tx.execute(
            "UPDATE installations SET digest=?1 WHERE plugin=?2",
            params![&digest[..], id],
        )
        .map_err(internal)?;
        approval::store(&tx, &next.manifest, image)?;
        tx.execute(
            "INSERT INTO publication VALUES(1,?1)",
            [serde_json::to_string(&placements).map_err(internal)?],
        )
        .map_err(internal)?;
        tx.commit().map_err(internal)?;
        self.finish(&placements)?;
        self.recovery_needed = true;
        self.set_program_permissions(&next, files.keys())?;
        self.recovery_needed = false;
        self.browser_catalog.take();
        self.plugins.insert(id.clone(), next);
        Ok(())
    }
}
