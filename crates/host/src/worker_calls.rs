//! Dispatches installed code through the same authorized route as session calls.
mod delivery;
mod extensions;

use crate::declarations::{Plugin, apply_fields};
use crate::space::Space;
use crate::{Call, Host, SlotSelection, internal};
use calternal_format::Operation;
use calternal_plugin_host::operations::{
    Delivery, Event, EventKind, Operations, Person, Registrations,
};
use calternal_types::{Actor, Error, Result, SpaceId, Via};
use rusqlite::OptionalExtension;
use serde_json::Value;
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use uuid::Uuid;

pub(crate) struct InstalledCode {
    source: Vec<u8>,
    pub(crate) registration: Registrations,
    pub(crate) endpoint: Option<Arc<Operations>>,
}

impl InstalledCode {
    pub(crate) fn new(source: Vec<u8>, registration: Registrations) -> Self {
        Self {
            source,
            registration,
            endpoint: None,
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct Chain {
    pub(crate) plugins: Vec<String>,
    /// Event that keeps receipts alive until its acknowledgment.
    pub(crate) change_event: Option<String>,
    pub(crate) request: Option<String>,
    pub(crate) session_item: Option<Uuid>,
    pub(crate) run: Option<crate::runs::RunScopeGrant>,
    pub(crate) reply_written: Option<Arc<std::sync::atomic::AtomicBool>>,
    pub(crate) session: Option<crate::Session>,
    selection: Option<SlotGrant>,
}

impl Chain {
    pub(crate) fn for_session(session: crate::Session) -> Self {
        Self {
            session: Some(session),
            ..Self::default()
        }
    }
}

#[derive(Clone)]
struct SlotGrant {
    owner: String,
    operation: String,
    slot: String,
}

struct Invocation {
    plugin: String,
    selector: String,
    canonical: String,
    item: Option<Uuid>,
}

struct Target<'a> {
    plugin: &'a str,
    owner: &'a str,
    definition: &'a calternal_format::Kind,
    operation: &'a Operation,
    extension: Option<&'a calternal_format::KindExtension>,
    manifest: Option<&'a calternal_format::Manifest>,
}

impl Space {
    fn target(&self, name: &str) -> Result<Target<'_>> {
        let denied = || Error::forbidden("The coded operation is undeclared or unavailable.");
        let (plugin, rest) = name.split_once('.').ok_or_else(denied)?;
        let (kind, name) = rest.split_once('.').ok_or_else(denied)?;
        let installed = self.plugins.get(plugin).ok_or_else(denied)?;
        let definition = installed.kinds.get(kind).ok_or_else(denied)?;
        let owner = installed.manifest.id.as_str();
        if name.contains('.') {
            return self.added_coded(owner, definition, name).ok_or_else(denied);
        }
        let operation = definition
            .operations
            .get(name)
            .filter(|op| op.is_coded())
            .ok_or_else(denied)?;
        Ok(Target {
            plugin: owner,
            owner,
            definition,
            operation,
            extension: None,
            manifest: None,
        })
    }

    fn select_filler(&self, owner: &str, selection: &SlotSelection) -> Result<SlotGrant> {
        let denied =
            || Error::forbidden("That plugin does not fill this person-picked operation slot.");
        self.plugins
            .get(owner)
            .and_then(|plugin| plugin.manifest.slots.get(&selection.slot))
            .filter(|slot| !slot.picked_by_space)
            .ok_or_else(denied)?;
        let operation = self
            .plugins
            .get(&selection.filler)
            .and_then(|plugin| plugin.manifest.operation_fill(owner, &selection.slot))
            .ok_or_else(denied)?;
        // Fills use local declaration references, which may omit the kind.
        // Resolve against the installed registrations before entering the
        // route's exclusively qualified operation lookup.
        let operation = if operation.contains('.') {
            operation
        } else {
            let mut matches = self
                .code
                .get(&selection.filler)
                .ok_or_else(denied)?
                .registration
                .calls
                .iter()
                .filter(|selector| {
                    selector
                        .rsplit_once('.')
                        .is_some_and(|(_, name)| name == operation)
                });
            let qualified = matches.next().ok_or_else(denied)?;
            if matches.next().is_some() {
                return Err(denied());
            }
            qualified
        };
        let target = self.target(&format!("{}.{operation}", selection.filler))?;
        Ok(SlotGrant {
            owner: owner.into(),
            slot: selection.slot.clone(),
            operation: format!(
                "{}.{}.{}",
                target.plugin, target.definition.id, target.operation.name
            ),
        })
    }

    fn validate_designations(
        &self,
        actor: &Actor,
        value: &Value,
        scope: Option<Uuid>,
    ) -> Result<()> {
        match value {
            Value::Object(object) => {
                for value in object.values() {
                    self.validate_designations(actor, value, scope)?;
                }
            }
            Value::Array(values) => {
                for value in values {
                    self.validate_designations(actor, value, scope)?;
                }
            }
            Value::String(value) => {
                if let Ok(id) = Uuid::parse_str(value) {
                    if let Some(row) = self.rows.get(&id) {
                        if scope.is_some_and(|item| item != id) {
                            return Err(Error::forbidden(
                                "The item is outside this run's session.",
                            ));
                        }
                        self.permits(actor, &row.head.kind, false)?;
                    }
                } else if let Some(anchor) = value
                    .split_once("](<")
                    .and_then(|(_, path)| {
                        path.strip_suffix(">)")?
                            .rsplit_once("#^")
                            .map(|(_, anchor)| anchor)
                    })
                    .filter(|anchor| crate::records::valid_anchor(anchor))
                {
                    let id: Option<String> = self
                        .db
                        .query_row(
                            "SELECT item FROM records WHERE anchor=?1 AND (?2 IS NULL OR item=?2)",
                            rusqlite::params![anchor, scope.map(|item| item.to_string())],
                            |row| row.get(0),
                        )
                        .optional()
                        .map_err(internal)?;
                    let id = id.and_then(|id| Uuid::parse_str(&id).ok()).ok_or_else(|| {
                        if scope.is_some() {
                            Error::forbidden("The record link is outside this run's session.")
                        } else {
                            Error::not_found("Record link was not found.")
                        }
                    })?;
                    self.permits(actor, &self.row(id)?.head.kind, false)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn redact_rows(&self, actor: &Actor, value: &mut Value) {
        match value {
            Value::Object(object) => {
                if let Some(id) = object.get("id").and_then(Value::as_str)
                    && let Ok(uuid) = Uuid::parse_str(id)
                    && let Some(row) = self.rows.get(&uuid)
                    && self.permits(actor, &row.head.kind, false).is_err()
                {
                    *value = Value::String(id.to_owned());
                } else {
                    for value in object.values_mut() {
                        self.redact_rows(actor, value);
                    }
                }
            }
            Value::Array(values) => {
                for value in values {
                    self.redact_rows(actor, value);
                }
            }
            _ => {}
        }
    }

    pub(crate) fn coded(&self, name: &str) -> Result<()> {
        self.target(name).map(|_| ())
    }

    fn invocation(&self, actor: &Actor, name: &str, input: &Value) -> Result<Invocation> {
        let target = self.target(name)?;
        let kind = format!("{}.{}", target.owner, target.definition.id);
        let selector = if target.extension.is_some() {
            format!("{kind}.{}", target.operation.name)
        } else {
            format!("{}.{}", target.definition.id, target.operation.name)
        };
        if target.extension.is_none() && target.operation.condition.is_some() {
            return Err(Error::forbidden(
                "Conditional coded operations are outside this host slice.",
            ));
        }
        if !target.operation.inputs.is_empty() {
            let fields = serde_json::from_value(input.clone())
                .map_err(|_| Error::invalid_input("Expected the operation's declared inputs."))?;
            let mut normalized = serde_json::Map::new();
            apply_fields(&target.operation.inputs, &mut normalized, fields, false)?;
        }
        let item = if target.operation.inputs.contains_key("item") {
            let id = input
                .get("item")
                .and_then(Value::as_str)
                .and_then(|raw| Uuid::parse_str(raw).ok())
                .ok_or_else(|| Error::invalid_input("Supply the target item UUID under item."))?;
            let row = self.row(id)?;
            if row.head.kind != kind {
                return Err(Error::not_found("Item was not found."));
            }
            self.permits(actor, &row.head.kind, false)?;
            extensions::checked_input(&target, row, input)?;
            Some(id)
        } else {
            None
        };
        Ok(Invocation {
            plugin: target.plugin.into(),
            selector,
            canonical: name.to_owned(),
            item,
        })
    }
}

pub(crate) fn validate_registrations(
    plugin: &Plugin,
    installed: &BTreeMap<String, Plugin>,
    registration: &Registrations,
) -> Result<()> {
    let expected = plugin
        .kinds
        .iter()
        .flat_map(|(kind, definition)| {
            definition
                .operations
                .values()
                .filter(|op| op.is_coded())
                .map(move |op| format!("{kind}.{}", op.name))
        })
        .chain(extensions::selectors(plugin))
        .collect::<std::collections::BTreeSet<_>>();
    let actual = registration
        .calls
        .iter()
        .cloned()
        .collect::<std::collections::BTreeSet<_>>();
    if expected != actual || actual.len() != registration.calls.len() {
        return Err(Error::invalid_input(
            "Worker exports do not match the declared coded operations.",
        ));
    }
    let mut seen = std::collections::BTreeSet::new();
    for change in &registration.changes {
        let Some((target, kind)) = crate::reactions::resolve_selector(plugin, installed, change)
        else {
            return Err(Error::invalid_input(
                "Worker change selector is not a readable kind or collection.",
            ));
        };
        if !seen.insert(target.unwrap_or(kind)) {
            return Err(Error::invalid_input(
                "Worker change selector is registered more than once.",
            ));
        }
    }
    Ok(())
}

enum Dispatch {
    Open(Value),
    Code {
        invocation: Invocation,
        endpoint: Arc<Operations>,
        key: String,
        input: Value,
        selection: Option<SlotGrant>,
    },
}

type Outcome = Pin<Box<dyn Future<Output = Result<Value>> + Send>>;

impl Host {
    pub(crate) fn dispatch(
        self: Arc<Self>,
        actor: Actor,
        space: SpaceId,
        call: Call,
        chain: Chain,
    ) -> Outcome {
        Box::pin(async move {
            if let Some(grant) = &chain.run {
                grant.check(&actor, space, &call)?;
            }
            match call.call.as_str() {
                "s.plugins.list" | "s.plugins.inspect" | "s.plugins.apply" => {
                    tokio::task::spawn_blocking(move || {
                        self.plugin_call(&actor, space, call, chain.session.as_ref())
                    })
                    .await
                    .map_err(internal)?
                }

                "s.run.send" | "s.run.stop" if call.slot_selection.is_none() => {
                    if call.call == "s.run.send" {
                        self.run_send(
                            actor,
                            space,
                            call.input,
                            call.idempotency_key,
                            chain.session,
                        )
                        .await
                    } else {
                        self.run_stop(actor, space, call.input, chain.session).await
                    }
                }
                "s.write" if self.workers.is_some() && call.slot_selection.is_none() => {
                    self.write_and_notify(actor, space, call, chain).await
                }
                "s.declarations" | "s.query" | "s.read" | "s.write" | "s.state" | "s.me"
                | "s.space" | "s.refusals.set" | "index.rebuild" => {
                    tokio::task::spawn_blocking(move || {
                        self.call_scoped(actor, space, call, &chain)
                    })
                    .await
                    .map_err(internal)?
                }
                _ => self.dispatch_code(actor, space, call, chain).await,
            }
        })
    }

    async fn dispatch_code(
        self: Arc<Self>,
        actor: Actor,
        space: SpaceId,
        mut call: Call,
        mut chain: Chain,
    ) -> Result<Value> {
        if let Some(grant) = &chain.run {
            grant.check(&actor, space, &call)?;
        }
        let host = self.clone();
        let who = actor.clone();
        let caller_grant = chain.selection.take();
        let run = chain.run;
        let scope = run.map(|grant| grant.item);
        let ancestry = chain.plugins.clone();
        let session = chain.session.clone();
        let change_event = chain.change_event.clone();
        let ready = tokio::task::spawn_blocking(move || {
            host.with_space(&who, space, |storage| {
                let _admission = host.admit_session_blocking(session.as_ref())?;
                storage.runs.admit(run.as_ref())?;
                if call.slot_selection.is_none()
                    && let Some(output) =
                        crate::query::open_extension(storage, &who, &call.call, &call.input)?
                {
                    return Ok(Dispatch::Open(output));
                }
                let invocation = storage.invocation(&who, &call.call, &call.input)?;
                if scope.is_some() && scope != invocation.item {
                    return Err(Error::forbidden(
                        "The operation is outside this run's session.",
                    ));
                }
                if let Some(Via::Plugin { plugin } | Via::Run { plugin, .. }) = &who.via {
                    let canonical = &invocation.canonical;
                    let declared = storage.plugins.get(plugin).is_some_and(|declaration| {
                        declaration
                            .manifest
                            .calls
                            .iter()
                            .any(|name| name == canonical)
                    });
                    let selected = caller_grant.as_ref().is_some_and(|grant| {
                        grant.owner == *plugin && &grant.operation == canonical
                    });
                    if !declared && !selected {
                        return Err(Error::forbidden(
                            "The operation was not declared or selected by the person.",
                        ));
                    }
                    storage.validate_designations(&who, &call.input, scope)?;
                }
                let selection = call
                    .slot_selection
                    .as_ref()
                    .map(|selection| {
                        if who.via.is_some() {
                            return Err(Error::forbidden(
                                "Only a person can select a slot filler.",
                            ));
                        }
                        storage.select_filler(&invocation.plugin, selection)
                    })
                    .transpose()?;
                if ancestry.len() >= 8 || ancestry.contains(&invocation.plugin) {
                    return Err(Error::forbidden(
                        "The coded operation would repeat or exceed call depth.",
                    ));
                }
                let keyed = call.idempotency_key.is_some();
                if !keyed
                    && session.is_some()
                    && who.via.is_none()
                    && storage.plugins[&invocation.plugin]
                        .manifest
                        .slots
                        .values()
                        .any(|slot| {
                            slot.composer.is_some()
                                && slot.input_operation.as_deref()
                                    == Some(invocation.selector.as_str())
                        })
                {
                    return Err(Error::invalid_input("A composer send needs a request key."));
                }
                let original = call
                    .idempotency_key
                    .take()
                    .unwrap_or_else(|| Uuid::now_v7().to_string());
                if original.is_empty()
                    || original.len() > 128
                    || original.chars().any(char::is_control)
                {
                    return Err(Error::invalid_input("Invalid idempotency key."));
                }
                let key = blake3::Hash::from_bytes(
                    storage.hash(
                        &serde_json::to_vec(&(
                            &who,
                            &invocation.plugin,
                            &invocation.selector,
                            &original,
                        ))
                        .map_err(internal)?,
                    ),
                )
                .to_hex()
                .to_string();
                let called = storage.target(&invocation.canonical)?;
                if called.extension.is_none() {
                    let row = invocation.item.map(|item| storage.row(item)).transpose()?;
                    storage.check_refusals(
                        called.owner,
                        called.definition,
                        &called.operation.name,
                        row.map(|row| &row.fields),
                        call.input.as_object().unwrap_or(&serde_json::Map::new()),
                        None,
                    )?;
                }
                let endpoint = host.endpoint(storage, &invocation.plugin)?;
                if keyed {
                    let actor_key = format!("coded-gesture:{}", who.account);
                    let selected = selection
                        .as_ref()
                        .map(|grant| (&grant.slot, &grant.operation));
                    let fingerprint =
                        serde_json::to_vec(&(&call.input, selected)).map_err(internal)?;
                    let receipt = storage
                        .receipt_for_effect(
                            &actor_key,
                            Some(&key),
                            &fingerprint,
                            change_event.as_deref(),
                        )?
                        .expect("coded gesture key");
                    if receipt.replay.is_none() {
                        let tx = storage.db.transaction().map_err(internal)?;
                        // Bind before delivery. Matching retries may still need to finish
                        // effects whose own receipts are independent of this binding.
                        receipt.store(&tx, &Value::Null, calternal_types::now_ms())?;
                        tx.commit().map_err(internal)?;
                    }
                }
                Ok(Dispatch::Code {
                    invocation,
                    endpoint,
                    key,
                    input: call.input,
                    selection,
                })
            })
        })
        .await
        .map_err(internal)??;
        let (invocation, endpoint, key, input, selection) = match ready {
            Dispatch::Open(value) => return Ok(value),
            Dispatch::Code {
                invocation,
                endpoint,
                key,
                input,
                selection,
            } => (invocation, endpoint, key, input, selection),
        };
        let selected_operation = selection.as_ref().map(|grant| grant.operation.clone());
        if chain.session_item.is_none() {
            chain.session_item = invocation.item;
        }
        chain.selection = selection;
        chain.plugins.push(invocation.plugin.clone());
        let request = chain.request.get_or_insert_with(|| key.clone()).clone();
        let durable = chain.change_event.is_some();
        self.deliver(
            endpoint,
            match &chain.run {
                Some(grant) => Actor::run(actor.account, &invocation.plugin, grant.id),
                None => Actor::plugin(actor.account, &invocation.plugin),
            },
            chain,
            Delivery {
                selector: invocation.selector,
                input,
                me: Person {
                    id: actor.account,
                    role: "owner".into(),
                },
                space,
                event: Event {
                    kind: EventKind::Call,
                    durable,
                    key,
                    item: invocation.item,
                    before: None,
                    request: Some(request),
                    selected_operation,
                },
            },
        )
        .await
    }

    pub(crate) fn endpoint(&self, storage: &mut Space, plugin: &str) -> Result<Arc<Operations>> {
        let unavailable =
            || Error::unavailable("Install this coded plugin with an isolated worker configured.");
        let runtime = self.workers.as_ref().ok_or_else(unavailable)?;
        let code = storage.code.get_mut(plugin).ok_or_else(unavailable)?;
        if code.endpoint.is_none() {
            code.endpoint = Some(runtime.endpoint(
                storage.id,
                &code.source,
                &code.registration,
                storage.worker_processes.clone(),
            )?);
        }
        Ok(code
            .endpoint
            .as_ref()
            .expect("initialized worker endpoint")
            .clone())
    }
}
