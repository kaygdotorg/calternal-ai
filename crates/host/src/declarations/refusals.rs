//! Evaluate owner-approved conditions before the authorized operation takes effect.
use crate::declarations::{Fields, Plugin, as_fields, invalid};
use crate::space::Space;
use crate::{decode, internal};
use calternal_format::{Kind, OperationForm, RefusalCall, evaluate_refusals};
use calternal_types::{Actor, Error, Result};
use rusqlite::{Connection, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// Resident refusal settings for the space’s owner.
pub(crate) struct Policy {
    disabled: BTreeMap<String, BTreeSet<usize>>,
    by_operation: BTreeMap<String, Vec<(String, usize)>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    plugin: String,
    index: usize,
    enabled: bool,
}

impl Policy {
    /// Load the space owner’s saved selections once when the ledger opens.
    pub(crate) fn open(db: &Connection) -> Result<Self> {
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS disabled_refusals (
                plugin TEXT NOT NULL, rule INTEGER NOT NULL, PRIMARY KEY(plugin,rule)
            );",
        )
        .map_err(internal)?;
        let mut stmt = db
            .prepare("SELECT plugin,rule FROM disabled_refusals")
            .map_err(internal)?;
        let mut rows = stmt.query([]).map_err(internal)?;
        let mut disabled = BTreeMap::<String, BTreeSet<usize>>::new();
        while let Some(row) = rows.next().map_err(internal)? {
            let plugin = row.get(0).map_err(internal)?;
            let index =
                usize::try_from(row.get::<_, i64>(1).map_err(internal)?).map_err(internal)?;
            disabled.entry(plugin).or_default().insert(index);
        }
        Ok(Self {
            disabled,
            by_operation: BTreeMap::new(),
        })
    }

    /// Rebuild the per-space candidate index after a full catalogue load.
    pub(crate) fn reload<'a>(
        &mut self,
        manifests: impl Iterator<Item = &'a calternal_format::Manifest>,
    ) {
        self.by_operation.clear();
        for manifest in manifests {
            self.index(manifest);
        }
    }

    /// Index a newly installed manifest. Rule settings remain independent.
    pub(crate) fn index(&mut self, manifest: &calternal_format::Manifest) {
        for (position, rule) in manifest.refusals.iter().enumerate() {
            self.by_operation
                .entry(rule.operation().to_owned())
                .or_default()
                .push((manifest.id.clone(), position));
        }
    }

    fn candidates(&self, owner: &str, kind: &str, action: &str) -> &[(String, usize)] {
        if self.by_operation.is_empty() {
            return &[];
        }
        self.by_operation
            .get(&format!("{owner}.{kind}.{action}"))
            .map_or(&[], Vec::as_slice)
    }

    /// Return whether the owner enabled an installed rule.
    pub(crate) fn enabled(&self, plugin: &str, index: usize) -> bool {
        !self
            .disabled
            .get(plugin)
            .is_some_and(|rules| rules.contains(&index))
    }
}

// The state call sets a key directly and cannot carry a named operation.
pub(super) fn check_targets(plugin: &Plugin, installed: &[Plugin]) -> Result<()> {
    if plugin.manifest.refusals.is_empty() {
        return Ok(());
    }
    for provider in installed {
        for kind in provider.kinds.values() {
            for op in kind.operations.values() {
                if matches!(&op.form, OperationForm::Set(sets) if sets.iter().any(|set| set.state))
                    && plugin
                        .manifest
                        .refusals
                        .iter()
                        .any(|refusal| refusal.matches(&provider.manifest.id, &kind.id, &op.name))
                {
                    return Err(Error::forbidden(
                        "A refusal cannot target a viewer state action on this host.",
                    ));
                }
            }
        }
    }
    Ok(())
}

impl Space {
    fn applicable_refusals<'a>(
        &'a self,
        kind: &'a Kind,
        owner: &'a str,
        operation: &'a str,
    ) -> impl Iterator<
        Item = (
            &'a calternal_format::Manifest,
            &'a calternal_format::Refusal,
        ),
    > {
        self.refusal_policy
            .candidates(owner, &kind.id, operation)
            .iter()
            .filter_map(|(id, index)| {
                let manifest = &self.plugins[id].manifest;
                self.refusal_policy
                    .enabled(id, *index)
                    .then_some((manifest, &manifest.refusals[*index]))
            })
    }

    /// Test for a matching enabled rule without converting any item data.
    pub(crate) fn has_refusals(&self, kind: &Kind, owner: &str, operation: &str) -> bool {
        self.applicable_refusals(kind, owner, operation)
            .next()
            .is_some()
    }

    /// Check installed refusals against admitted operation inputs before effects.
    /// Both the rule set and owner selections are resident. No storage is read.
    pub(crate) fn check_refusals(
        &self,
        owner: &str,
        kind: &Kind,
        operation: &str,
        target: Option<&Fields>,
        inputs: &Fields,
        body: Option<&str>,
    ) -> Result<()> {
        let enabled = self
            .applicable_refusals(kind, owner, operation)
            .collect::<Vec<_>>();
        if enabled.is_empty() {
            return Ok(());
        }
        let target = target.map(as_fields).transpose()?;
        let mut inputs = as_fields(inputs)?;
        if let Some(body) = body {
            inputs.insert("body".into(), calternal_format::Value::Text(body.into()));
        }
        match evaluate_refusals(
            &enabled,
            &RefusalCall {
                owner,
                kind,
                operation,
                target: target.as_ref(),
                inputs: &inputs,
                own_removal: false,
            },
        )
        .map_err(invalid)?
        {
            Some(rule) => Err(Error::forbidden(format!(
                "{}: \"{}\"",
                rule.plugin_name, rule.message
            ))),
            None => Ok(()),
        }
    }

    /// Set one installed condition as the space owner, with one commit on change.
    pub(crate) fn set_refusal(&mut self, actor: &Actor, input: Value) -> Result<Value> {
        if actor.via.is_some()
            || self.owner_display.as_ref().map(|(id, _)| *id) != Some(actor.account)
        {
            return Err(Error::forbidden(
                "Only the space owner can change refusal rules.",
            ));
        }
        let Selection {
            plugin,
            index,
            enabled,
        } = decode(input)?;
        self.plugins
            .get(&plugin)
            .and_then(|bundle| bundle.manifest.refusals.get(index))
            .ok_or_else(|| Error::not_found("Refusal rule was not found."))?;
        if self.refusal_policy.enabled(&plugin, index) != enabled {
            let stored_index = i64::try_from(index).map_err(internal)?;
            if enabled {
                self.db
                    .execute(
                        "DELETE FROM disabled_refusals WHERE plugin=?1 AND rule=?2",
                        params![plugin, stored_index],
                    )
                    .map_err(internal)?;
                self.refusal_policy
                    .disabled
                    .get_mut(&plugin)
                    .expect("disabled rule")
                    .remove(&index);
            } else {
                self.db
                    .execute(
                        "INSERT INTO disabled_refusals VALUES(?1,?2)",
                        params![plugin, stored_index],
                    )
                    .map_err(internal)?;
                self.refusal_policy
                    .disabled
                    .entry(plugin)
                    .or_default()
                    .insert(index);
            }
            self.browser_catalog.take();
        }
        Ok(json!({"enabled":enabled}))
    }
}
