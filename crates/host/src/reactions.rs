//! Plan and deliver exact post-commit observations.
mod dispatch;
mod outbox;

use crate::declarations::Plugin;
use crate::records::Record;
use crate::space::{Row, Space};
use crate::worker_calls::Chain;
use crate::{identity, internal};
use calternal_format::Source;
use calternal_types::{Actor, Error, ErrorCode, InstallationId, Result, Via};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use uuid::Uuid;

use outbox::{OUTBOX_BYTES, OUTBOX_EVENTS};
pub(crate) use outbox::{SCHEMA, next_observation, previous_outbox_rows};

// A qualified kind is the default selector. Prefix a collection with
// collection: if it shares a name with a kind.
pub(crate) fn resolve_selector(
    plugin: &Plugin,
    installed: &BTreeMap<String, Plugin>,
    selector: &str,
) -> Option<(Option<String>, String)> {
    let explicit_collection = selector.starts_with("collection:");
    let selector = selector.strip_prefix("collection:").unwrap_or(selector);
    let id = &plugin.manifest.id;
    let (owner, name) = selector.split_once('.').unwrap_or((id, selector));
    let source = if owner == id {
        plugin
    } else {
        installed.get(owner)?
    };
    let kind = if !explicit_collection && source.kinds.contains_key(name) {
        format!("{owner}.{name}")
    } else {
        let collection = source.collections.get(name)?;
        let [Source::Kind(kind)] = collection.sources.as_slice() else {
            return None;
        };
        let kind = if kind.contains('.') {
            kind.to_owned()
        } else {
            format!("{owner}.{kind}")
        };
        if collection.share_source == calternal_format::ShareSource::Shared
            || !(kind.starts_with(&format!("{id}.")) || plugin.manifest.reads.contains(&kind))
        {
            return None;
        }
        return Some((Some(format!("{owner}.{name}")), kind));
    };
    (owner == id || plugin.manifest.reads.contains(&kind)).then_some((None, kind))
}

struct Listener {
    plugin: String,
    selector: String,
    collection: Option<String>,
    kind: String,
}

/// Authority that travels with an owed delivery. Admission rechecks it on dispatch.
#[derive(Clone, Serialize, Deserialize)]
struct Authority {
    actor: Actor,
    ancestry: Vec<String>,
    request: Option<String>,
    installation: Option<InstallationId>,
    run: Option<crate::runs::RunScopeGrant>,
}

#[derive(Serialize, Deserialize)]
struct Observation {
    authority: Authority,
    plugin: String,
    selector: String,
    item: Uuid,
    key: String,
    before: Option<Value>,
    after: Value,
}

/// Collect observations from the before and planned rows under the space lock.
pub(crate) struct Observations {
    authority: Authority,
    key: Uuid,
    listeners: Vec<Listener>,
    bytes: usize,
    batch: Batch,
}

/// Encoded deliveries with their reserved per-write event and byte budget.
#[derive(Default, Serialize, Deserialize)]
pub(crate) struct Batch {
    events: Vec<(String, String)>,
}

impl Observations {
    /// Freeze the subscriber list and originating authority for one write.
    pub(crate) fn new(space: &Space, actor: &Actor, chain: &Chain) -> Option<Self> {
        if chain.plugins.len() >= 8 {
            return None;
        }
        let caller = identity(actor).0;
        let listeners: Vec<_> = space
            .code
            .iter()
            .filter(|(id, _)| id.as_str() != caller && !chain.plugins.contains(id))
            .flat_map(|(id, installed)| {
                installed
                    .registration
                    .changes
                    .iter()
                    .filter_map(move |selector| {
                        let (collection, kind) =
                            resolve_selector(&space.plugins[id], &space.plugins, selector)?;
                        Some(Listener {
                            plugin: id.clone(),
                            selector: selector.clone(),
                            collection,
                            kind,
                        })
                    })
            })
            .collect();
        (!listeners.is_empty()).then(|| Self {
            authority: Authority {
                actor: actor.clone(),
                ancestry: chain.plugins.clone(),
                request: chain.request.clone(),
                installation: chain.session.as_ref().map(crate::Session::installation),
                run: chain.run,
            },
            key: Uuid::now_v7(),
            listeners,
            bytes: 0,
            batch: Batch::default(),
        })
    }

    /// Charge and encode the observations for one changed item before publication.
    /// Planned record rows let collection queries see an append before it is on disk.
    pub(crate) fn item(
        &mut self,
        space: &Space,
        id: Uuid,
        after: Option<&Row>,
        records: Option<&[Record]>,
    ) -> Result<()> {
        let before = space.rows.get(&id);
        let Some(row) = after.or(before) else {
            return Ok(());
        };
        let mut snapshots = None;
        for listener in self
            .listeners
            .iter()
            .filter(|listener| listener.kind == row.head.kind)
        {
            let before_member = before
                .map(|row| self.matches(space, listener, row, None))
                .transpose()?
                .unwrap_or(false);
            let after_member = after
                .map(|row| self.matches(space, listener, row, records))
                .transpose()?
                .unwrap_or(false);
            if !before_member && !after_member {
                continue;
            }
            let bytes = before
                .map_or(0, |row| row.head.prefix as usize)
                .saturating_add(after.map_or(0, |row| row.head.prefix as usize));
            let remaining = OUTBOX_BYTES - self.bytes;
            if self.batch.events.len() == OUTBOX_EVENTS || bytes > remaining {
                return Err(observation_limit());
            }
            let (before, after) = snapshots.get_or_insert_with(|| {
                (
                    before.map(snapshot),
                    after.map(snapshot).unwrap_or_default(),
                )
            });
            let key = blake3::Hash::from_bytes(
                space.hash(
                    &serde_json::to_vec(&(self.key, id, &listener.plugin, &listener.selector))
                        .map_err(internal)?,
                ),
            )
            .to_hex()
            .to_string();
            let event = Observation {
                authority: self.authority.clone(),
                plugin: listener.plugin.clone(),
                selector: listener.selector.clone(),
                item: id,
                key: key.clone(),
                before: before.clone(),
                after: after.clone(),
            };
            let encoded = calternal_plugin_host::bounded_json(&event, remaining)
                .map_err(|_| observation_limit())?;
            self.bytes += bytes.max(encoded.len());
            self.batch
                .events
                .push((key, String::from_utf8(encoded).map_err(internal)?));
        }
        Ok(())
    }

    /// Plan an append without reading its item file or changing the live row.
    pub(crate) fn append(
        mut self,
        space: &Space,
        next: &crate::space::Head,
        record: &Record,
    ) -> Result<Batch> {
        let mut after = space.row(next.id)?.clone();
        after.head = next.clone();
        let mut records = if self
            .listeners
            .iter()
            .any(|listener| listener.kind == next.kind && listener.collection.is_some())
        {
            space.records(next.id)?
        } else {
            Vec::new()
        };
        records.push(record.clone());
        self.item(space, next.id, Some(&after), Some(&records))?;
        self.reserve(space)
    }

    /// Check queue capacity while the publishing write still holds the space lock.
    pub(crate) fn reserve(self, space: &Space) -> Result<Batch> {
        if !self.batch.events.is_empty() {
            self.batch.reserve(&space.db)?;
        }
        Ok(self.batch)
    }

    fn matches(
        &self,
        space: &Space,
        listener: &Listener,
        row: &Row,
        records: Option<&[Record]>,
    ) -> Result<bool> {
        let account = self.authority.actor.account;
        let viewer = match self.authority.actor.via {
            Some(Via::Run { id, .. }) => Actor::run(account, &listener.plugin, id),
            _ => Actor::plugin(account, &listener.plugin),
        };
        match &listener.collection {
            None => Ok(true),
            Some(id) => crate::query::contains(space, &viewer, space.collection(id)?, row, records),
        }
    }
}

impl Space {
    /// Publish exact deliveries through either host call entry point.
    pub(crate) fn write_observed(
        &mut self,
        actor: &Actor,
        call: crate::Call,
        chain: &Chain,
    ) -> Result<(crate::write::Written, bool)> {
        let mut write = self.prepare_write(actor, call, chain.change_event.as_deref())?;
        if let Some(reply) = &chain.reply {
            write.attach_reply(reply);
        }
        let observations = Observations::new(self, actor, chain);
        let observed = observations.is_some();
        let written = crate::write::write(self, actor, write, observations)?;
        if let Some(reply) = &chain.reply
            && written.disposition != crate::write::Disposition::Previewed
            && written.value["changes"]
                .as_array()
                .is_some_and(|changes| changes.iter().any(|change| change["link"].is_string()))
        {
            reply
                .written
                .store(true, std::sync::atomic::Ordering::Release);
        }
        if written.disposition == crate::write::Disposition::Committed {
            self.live.notify(None);
        }
        Ok((written, observed))
    }
}

fn observation_limit() -> Error {
    Error::new(
        ErrorCode::TooLarge,
        "Change deliveries exceed the observation budget.",
    )
}

fn snapshot(row: &Row) -> Value {
    let fields: serde_json::Map<_, _> = row
        .fields
        .iter()
        .filter(|(key, _)| !key.contains('.'))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    json!({"id":row.head.id,"kind":row.head.kind,"fields":fields,"version":row.head.version})
}

#[cfg(test)]
mod tests;
