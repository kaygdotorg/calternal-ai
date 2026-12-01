//! Owner review of a specific local bundle and runner image.

use super::{bundle, requires_approval};
use crate::{Actor, Call, Host, Result, Session, SpaceId, decode, internal, space::Space};
use calternal_format::Manifest;
use calternal_types::Error;
use rusqlite::OptionalExtension;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub(super) const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS plugin_approvals (
    plugin TEXT PRIMARY KEY REFERENCES installations(plugin), revision INTEGER NOT NULL, image TEXT
);";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    plugin: String,
    approval: Option<String>,
}

impl Host {
    /// Configure the operator's catalog of local bundles, indexed by plugin ID.
    /// The Owner can inspect and apply only sources in this catalog.
    pub fn with_plugin_sources(
        mut self,
        sources: impl IntoIterator<Item = (String, std::path::PathBuf)>,
    ) -> Self {
        self.plugin_sources.extend(sources);
        self
    }

    pub(crate) fn plugin_call(
        &self,
        actor: &Actor,
        space_id: SpaceId,
        call: Call,
        session: Option<&Session>,
    ) -> Result<Value> {
        let admit_approval = || {
            let admission = self.admit_session_blocking(session)?;
            if actor.via.is_some()
                || !self
                    .auth
                    .spaces()
                    .may_approve_programs(actor.account, space_id)
                    .map_err(internal)?
            {
                return Err(Error::forbidden(
                    "Only the space Owner can approve a plugin.",
                ));
            }
            Ok(admission)
        };
        drop(admit_approval()?);
        if call.slot_selection.is_some() || call.idempotency_key.is_some() {
            return Err(Error::invalid_input(
                "Plugin review accepts only its input arguments.",
            ));
        }
        if call.call == "s.plugins.list" {
            if !call.input.is_null() && call.input != json!({}) {
                return Err(Error::invalid_input("Plugin listing takes no arguments."));
            }
            return self.with_space(actor, space_id, |space| {
                let _admission = admit_approval()?;
                Ok(
                    json!({"plugins":self.plugin_sources.iter().map(|(id, _)| json!({
                    "id": id,
                    "installed": space.plugins.contains_key(id),
                })).collect::<Vec<_>>() }),
                )
            });
        }
        let request: Request = decode(call.input)?;
        let source = self
            .plugin_sources
            .iter()
            .find_map(|(id, path)| (id == &request.plugin).then_some(path))
            .ok_or_else(|| Error::not_found("The operator has not supplied this plugin."))?;
        let runner = self.run_service().ok();
        let image = runner.as_ref().map(|runner| runner.image());
        if call.call == "s.plugins.inspect" && request.approval.is_none() {
            return self.with_space(actor, space_id, |space| {
                let _admission = admit_approval()?;
                let files = bundle(source)?;
                let next = space.candidate(&files, true, Some(&request.plugin))?;
                let previous = space.plugins.get(&request.plugin);
                let state = space.approval_state(&request.plugin)?;
                let digest = space.bundle_digest(&files);
                let approval = token(state.as_ref(), space, digest, image)?;
                let current_image = state.as_ref().and_then(|state| state.image.as_deref());
                Ok(json!({
                    "plugin": next.manifest.id,
                    "name": next.manifest.name,
                    "version": next.manifest.version,
                    "description": next.manifest.body,
                    "source": "operator",
                    "current": previous.map(|plugin| review(plugin, current_image)),
                    "requested": review(&next, image),
                    "currentFingerprint": state.as_ref().map(|state| state.digest.to_hex().to_string()),
                    "requestedFingerprint": blake3::Hash::from_bytes(digest).to_hex().to_string(),
                    "approvalRequired": requires_approval(&next.manifest)
                        || previous.is_some_and(|plugin| requires_approval(&plugin.manifest)),
                    "approval": approval,
                }))
            });
        }
        if call.call != "s.plugins.apply" {
            return Err(Error::invalid_input("Inspect does not accept an approval."));
        }
        let approved = request.approval.as_deref();
        let check = |space: &Space, digest| {
            let state = space.approval_state(&request.plugin)?;
            if Some(token(state.as_ref(), space, digest, image)?.as_str()) != approved {
                return Err(Error::conflict(
                    "Review this plugin again before applying it.",
                ));
            }
            Ok(())
        };
        let (files, digest, processes, already_installed) =
            self.with_space(actor, space_id, |space| {
                let _admission = admit_approval()?;
                let files = bundle(source)?;
                let digest = space.bundle_digest(&files);
                check(space, digest)?;
                Ok((
                    files,
                    digest,
                    space.worker_processes.clone(),
                    space.plugins.contains_key(&request.plugin),
                ))
            })?;
        let registration = if already_installed {
            None
        } else {
            self.probe_plugin(&files, processes)?
        };
        self.with_space(actor, space_id, |space| {
            let _admission = admit_approval()?;
            check(space, digest)?;
            let next = space.candidate(&files, true, Some(&request.plugin))?;
            // The token binds the snapshot used for both probing and applying.
            if already_installed {
                space.update_programs(files, next, digest, image)?;
            } else {
                space.install_candidate(files, next, digest, registration, image)?;
            }
            space.live.notify(None);
            Ok(json!({"plugin": request.plugin}))
        })
    }
}

fn review(plugin: &calternal_format::Plugin, image: Option<&str>) -> Value {
    let manifest = &plugin.manifest;
    let programs: Vec<_> = manifest
        .programs
        .iter()
        .map(|(id, program)| {
            json!({
                "id": id,
                "kind": if program.image { "image" } else { "executable" },
                "path": program.path,
            })
        })
        .collect();
    let reads = manifest
        .reads
        .iter()
        .cloned()
        .chain(
            plugin
                .kinds
                .keys()
                .map(|kind| format!("{}.{kind}", manifest.id)),
        )
        .collect::<BTreeSet<_>>();
    let writes = plugin
        .kinds
        .values()
        .filter(|kind| !kind.records.is_empty())
        .map(|kind| format!("{}.{}.append record", manifest.id, kind.id))
        .chain(manifest.replies.values().cloned())
        .collect::<BTreeSet<_>>();
    let calls = manifest
        .calls
        .iter()
        .filter(|call| !writes.contains(*call))
        .collect::<Vec<_>>();
    let slots = manifest
        .fills()
        .filter(|fill| fill.slot.is_some())
        .map(|fill| fill.place.as_str())
        .collect::<BTreeSet<_>>();
    json!({
        "programs": programs,
        "destinations": manifest.destinations,
        "reads": reads,
        "writes": writes,
        "calls": calls,
        "slots": slots,
        "runnerImage": if programs.is_empty() { None } else { image },
    })
}

struct ApprovedState {
    digest: blake3::Hash,
    revision: Option<i64>,
    image: Option<String>,
}

fn token(
    state: Option<&ApprovedState>,
    space: &Space,
    digest: [u8; 32],
    image: Option<&str>,
) -> Result<String> {
    let prior = state.map(|state| (state.digest.as_bytes(), state.revision));
    let input = serde_json::to_vec(&("plugin approval", digest, prior, image)).map_err(internal)?;
    Ok(blake3::Hash::from(space.hash(&input)).to_hex().to_string())
}

impl Space {
    fn approval_state(&self, plugin: &str) -> Result<Option<ApprovedState>> {
        self.db
            .query_row(
                "SELECT i.digest, a.revision, a.image FROM installations i
             LEFT JOIN plugin_approvals a ON a.plugin=i.plugin WHERE i.plugin=?1",
                [plugin],
                |row| {
                    Ok(ApprovedState {
                        digest: blake3::Hash::from_bytes(row.get(0)?),
                        revision: row.get(1)?,
                        image: row.get(2)?,
                    })
                },
            )
            .optional()
            .map_err(internal)
    }

    pub(crate) fn approved_image(&self, plugin: &str) -> Result<Option<String>> {
        self.db
            .query_row(
                "SELECT image FROM plugin_approvals WHERE plugin=?1",
                [plugin],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()
            .map(Option::flatten)
            .map_err(internal)
    }
}

pub(super) fn store(
    tx: &rusqlite::Transaction<'_>,
    manifest: &Manifest,
    image: Option<&str>,
) -> Result<()> {
    tx.execute(
        "INSERT INTO plugin_approvals(plugin,revision,image) VALUES(?1,1,?2)
         ON CONFLICT(plugin) DO UPDATE SET revision=revision+1, image=excluded.image",
        rusqlite::params![manifest.id, image.filter(|_| !manifest.programs.is_empty())],
    )
    .map_err(internal)?;
    Ok(())
}
