//! Schedule committed events and acknowledge attempts under the space lock.

use super::{Observation, outbox, resolve_selector};
use crate::worker_calls::Chain;
use crate::{Call, Host, internal};
use calternal_plugin_host::operations::{Delivery, Event, EventKind, Person};
use calternal_types::{AccountId, Actor, Error, Result, SpaceId};
use serde_json::Value;
use std::sync::Arc;

impl Host {
    /// Publish the write with its exact deliveries, then try ready work.
    pub(crate) async fn write_and_notify(
        self: Arc<Self>,
        actor: Actor,
        space: SpaceId,
        call: Call,
        chain: Chain,
    ) -> Result<Value> {
        let host = self.clone();
        let who = actor.clone();
        let (result, observed) = tokio::task::spawn_blocking(move || {
            host.with_space(&who, space, |storage| {
                let _admission = host.admit_session_blocking(chain.session.as_ref())?;
                storage.runs.admit(chain.run.as_ref())?;
                let (written, observed) = storage.write_observed(&who, call, &chain)?;
                Ok((written.value, observed))
            })
        })
        .await
        .map_err(internal)??;
        if observed && let Err(error) = self.drain_observations(space, actor.account).await {
            internal(error);
        }
        Ok(result)
    }

    /// Run due work in one space. A single drainer prevents concurrent delivery.
    pub(crate) async fn drain_observations(
        self: &Arc<Self>,
        space: SpaceId,
        account: AccountId,
    ) -> Result<()> {
        let slot = self.space_slot(space)?;
        let Ok(_drain) = slot.observing.try_lock() else {
            return Ok(());
        };
        let actor = Actor::account(account);
        for _ in 0..super::OUTBOX_EVENTS {
            let host = self.clone();
            let owner = actor.clone();
            let begin = tokio::task::spawn_blocking(move || {
                host.with_space(&owner, space, |storage| {
                    if host.workers.is_some() {
                        outbox::begin(&mut storage.db)
                    } else {
                        Ok(None)
                    }
                })
            })
            .await
            .map_err(internal)??;
            let Some(event) = begin else { break };
            let key = event.key.clone();
            let error = self
                .deliver_observation(space, event)
                .await
                .err()
                .map(|error| error.code);
            let host = self.clone();
            let owner = actor.clone();
            tokio::task::spawn_blocking(move || {
                host.with_space(&owner, space, |storage| {
                    outbox::complete(&mut storage.db, &key, error)?;
                    if storage.runs.recovery_ready() {
                        crate::runs::recovery::recover(storage, owner.account)?;
                    }
                    Ok(())
                })
            })
            .await
            .map_err(internal)??;
        }
        Ok(())
    }

    async fn deliver_observation(
        self: &Arc<Self>,
        space: SpaceId,
        observation: Observation,
    ) -> Result<Value> {
        let Observation {
            authority,
            plugin,
            selector,
            item,
            key,
            before,
            after,
        } = observation;
        let account = authority.actor.account;
        let watcher = match authority.run {
            Some(grant) => Actor::run(account, &plugin, grant.id),
            None => Actor::plugin(account, &plugin),
        };
        let session = authority
            .installation
            .map(|id| self.restore_session(account, id))
            .transpose()?;
        let mut chain = Chain::default();
        chain.plugins = authority.ancestry;
        chain.change_event = Some(key.clone());
        chain.request = Some(authority.request.unwrap_or_else(|| key.clone()));
        chain.session = session;
        chain.run = authority.run;
        chain.plugins.push(plugin.clone());
        let host = self.clone();
        let checked = watcher.clone();
        let session = chain.session.clone();
        let run = chain.run;
        let checked_selector = selector.clone();
        let kind = before.as_ref().unwrap_or(&after)["kind"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let endpoint = tokio::task::spawn_blocking(move || {
            host.with_space(&checked, space, |storage| {
                let _admission = host.admit_session_blocking(session.as_ref())?;
                storage.runs.admit(run.as_ref())?;
                let matches = storage
                    .plugins
                    .get(&plugin)
                    .and_then(|source| {
                        resolve_selector(source, &storage.plugins, &checked_selector)
                    })
                    .is_some_and(|(_, resolved)| resolved == kind);
                if !matches {
                    return Err(Error::forbidden(
                        "The observer can no longer read this change.",
                    ));
                }
                host.endpoint(storage, &plugin)
            })
        })
        .await
        .map_err(internal)??;
        self.clone()
            .deliver(
                endpoint,
                watcher,
                chain.clone(),
                Delivery {
                    selector,
                    input: after,
                    me: Person {
                        id: account,
                        role: "owner".into(),
                    },
                    space,
                    event: Event {
                        kind: EventKind::Change,
                        durable: true,
                        key,
                        item: Some(item),
                        before,
                        request: chain.request,
                        selected_operation: None,
                    },
                },
            )
            .await
    }
}
