//! Lifecycle and authority for session-scoped harness programs.
mod log;
mod output;
pub(crate) use output::ReplyCommit;
pub(crate) mod recovery;
mod send;
mod start;

#[cfg(test)]
mod tests;

use crate::{Call, Host, decode, internal};
use calternal_machine::{
    run_service::{RunAuthorizer, RunError, RunEvent, RunScope, RunService},
    sandbox::{BoxFuture, podman::PodmanBackend},
};
use calternal_types::{Actor, Error, ErrorCode, Result, SpaceId, Via};
use log::Log;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::sync::{Mutex as AsyncMutex, broadcast, watch};
use uuid::Uuid;

const MAX_RUNS_PER_SPACE: usize = 32;

pub(crate) use log::Batch as LogBatch;

pub(crate) struct Runs {
    pub(crate) start: Arc<AsyncMutex<()>>,
    entries: VecDeque<Arc<Run>>,
    pub(crate) logs: broadcast::Sender<()>,
    recovery_waits: bool,
}

impl Runs {
    /// Check if an orphan notice is waiting on queue capacity and start is idle.
    pub(crate) fn recovery_ready(&self) -> bool {
        self.recovery_waits && Arc::strong_count(&self.start) == 1
    }

    fn find(&self, id: Uuid) -> Result<&Arc<Run>> {
        self.entries
            .iter()
            .find(|run| run.grant.id == id)
            .ok_or_else(|| Error::not_found("Run was not found."))
    }

    /// Resolve the starting harness from the admitted run published after its start receipt.
    pub(crate) fn writer_plugin(
        &self,
        id: Uuid,
        account: calternal_types::AccountId,
    ) -> Result<&str> {
        let run = self.find(id)?;
        match &run.actor.via {
            Some(Via::Plugin { plugin }) if run.actor.account == account => Ok(plugin),
            _ => Err(Error::forbidden("The run writer has no starting harness.")),
        }
    }

    /// Publish a fixture run without launching a program.
    #[cfg(test)]
    pub(crate) fn insert_test_run(
        &mut self,
        id: Uuid,
        space: SpaceId,
        item: Uuid,
        actor: Actor,
        kind: String,
    ) {
        let grant = RunScopeGrant { id, space, item };
        self.entries.push_back(Arc::new(Run {
            grant,
            actor,
            target_kind: kind,
            cancelled: watch::channel(false).0,
            log: Log::default(),
            notify: self.logs.clone(),
            stopped: AtomicBool::new(false),
            sends: AsyncMutex::default(),
        }));
    }

    // This runs under the same per-space lock as Stop and persistent writes.
    pub(crate) fn admit(&self, grant: Option<&RunScopeGrant>) -> Result<()> {
        if let Some(grant) = grant {
            self.find(grant.id)?.admit_callback()?;
        }
        Ok(())
    }

    pub(crate) fn cancel_target(&self, item: Uuid) {
        for run in &self.entries {
            if run.grant.item == item && !run.stopped.load(Ordering::Acquire) {
                run.cancelled.send_replace(true);
            }
        }
    }

    pub(crate) fn is_active(&self) -> bool {
        self.entries
            .iter()
            .any(|run| !run.stopped.load(Ordering::Acquire))
            || Arc::strong_count(&self.start) > 1
    }
}

impl Default for Runs {
    fn default() -> Self {
        Self {
            start: Arc::default(),
            entries: VecDeque::new(),
            logs: broadcast::channel(32).0,
            recovery_waits: false,
        }
    }
}

struct Run {
    grant: RunScopeGrant,
    actor: Actor,
    target_kind: String,
    cancelled: watch::Sender<bool>,
    log: Log,
    notify: broadcast::Sender<()>,
    stopped: AtomicBool,
    sends: AsyncMutex<HashMap<String, blake3::Hash>>,
}

impl Run {
    fn admit_callback(&self) -> Result<()> {
        if *self.cancelled.borrow() || self.stopped.load(Ordering::Acquire) {
            return Err(Error::not_found("Run has stopped."));
        }
        Ok(())
    }

    async fn wait_cancelled(&self) {
        let _ = self
            .cancelled
            .subscribe()
            .wait_for(|cancelled| *cancelled)
            .await;
    }

    fn publish(&self, event: RunEvent) {
        self.log.publish(event);
        let _ = self.notify.send(());
    }

    fn finish(
        &self,
        offset: u64,
        exit: calternal_machine::protocol::ExitInfo,
        replies: log::Replies,
    ) {
        self.stopped.store(true, Ordering::Release);
        self.log.finish(offset, exit, replies);
        let _ = self.notify.send(());
    }
}

#[derive(Clone, Copy, Deserialize, serde::Serialize)]
pub(crate) struct RunScopeGrant {
    pub(crate) id: Uuid,
    space: SpaceId,
    pub(crate) item: Uuid,
}

impl RunScopeGrant {
    pub(crate) fn check(&self, actor: &Actor, space: SpaceId, call: &Call) -> Result<()> {
        let is_item = |value: &Value| {
            value
                .get("item")
                .and_then(Value::as_str)
                .and_then(|raw| Uuid::parse_str(raw).ok())
                == Some(self.item)
        };
        let allowed = match call.call.as_str() {
            "s.me" | "s.space" => true,
            "s.read" | "s.state" => is_item(&call.input),
            "s.write" => call
                .input
                .get("changes")
                .and_then(Value::as_array)
                .is_some_and(|changes| {
                    changes
                        .iter()
                        .all(|change| is_item(change) && change["op"] == "append record")
                        && changes.len() == 1
                }),
            name if !name.starts_with("s.") && name != "index.rebuild" => is_item(&call.input),
            _ => false,
        };
        if space != self.space
            || !allowed
            || !matches!(actor.via, Some(Via::Run { id, .. }) if id == self.id)
        {
            return Err(Error::forbidden("The call is outside this run's session."));
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StartInput {
    program: String,
    scope: String,
    targets: Vec<Uuid>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StopInput {
    id: Uuid,
}

struct HostRunAuthorizer(Weak<Host>);

impl RunAuthorizer for HostRunAuthorizer {
    fn may_read<'a>(
        &'a self,
        caller: &'a Actor,
        space: SpaceId,
        _scope: RunScope,
        targets: &'a [Uuid],
    ) -> BoxFuture<'a, bool> {
        Box::pin(async move {
            let Some(host) = self.0.upgrade() else {
                return false;
            };
            let [item] = targets else { return false };
            host.check_run_access(space, caller.clone(), *item)
                .await
                .is_ok()
        })
    }
}

impl Host {
    /// Attach the operator-configured Podman runner. Takes no process or storage action.
    pub fn with_podman_runs(
        self: Arc<Self>,
        backend: Arc<PodmanBackend>,
        image: impl Into<String>,
    ) -> Arc<Self> {
        let service = RunService::new(
            backend,
            image,
            Arc::new(HostRunAuthorizer(Arc::downgrade(&self))),
        );
        *self.runs.lock().expect("run configuration lock") = Some(Arc::new(service));
        self
    }

    /// Stop the configured runner and wait for its sign-in write-back and teardown.
    pub async fn drain_runs(&self) -> Result<()> {
        self.run_service()?.drain().await.map_err(run_error)
    }

    pub(crate) async fn run_stop(
        self: Arc<Self>,
        actor: Actor,
        space: SpaceId,
        input: Value,
        installation: Option<crate::Session>,
    ) -> Result<Value> {
        let input: StopInput = decode(input)?;
        let host = self.clone();
        let run = self
            .run_storage(actor.clone(), space, move |storage| {
                let run = storage.runs.find(input.id)?;
                storage.permits(&actor, &run.target_kind, false)?;
                let _admission = host.admit_session_blocking(installation.as_ref())?;
                run.cancelled.send_replace(true);
                Ok(Arc::clone(run))
            })
            .await?;
        if !run.stopped.load(Ordering::Acquire) {
            match self.run_service()?.terminate(run.grant.id).await {
                Ok(()) | Err(RunError::NotActive) => run.stopped.store(true, Ordering::Release),
                Err(error) => return Err(run_error(error)),
            }
        }
        Ok(Value::Null)
    }

    pub(crate) async fn run_log(
        self: &Arc<Self>,
        actor: Actor,
        space: SpaceId,
        id: Uuid,
        offset: Option<u64>,
    ) -> Result<LogBatch> {
        self.run_storage(actor.clone(), space, move |storage| {
            if let Ok(run) = storage.runs.find(id) {
                storage.permits(&actor, &storage.row(run.grant.item)?.head.kind, false)?;
                return run.log.after(id, offset);
            }
            let outcome = recovery::outcome(storage, &actor, id)?
                .ok_or_else(|| Error::not_found("Run was not found."))?;
            Ok(LogBatch::stored_exit(id, offset, outcome))
        })
        .await
    }

    /// Read the configured machine service for approval and launch.
    pub(crate) fn run_service(&self) -> Result<Arc<RunService>> {
        self.runs
            .lock()
            .map_err(internal)?
            .clone()
            .ok_or_else(|| Error::unavailable("The run service is not configured."))
    }

    async fn check_run_access(
        self: &Arc<Self>,
        space: SpaceId,
        actor: Actor,
        item: Uuid,
    ) -> Result<()> {
        self.run_storage(actor.clone(), space, move |storage| {
            storage.permits(&actor, &storage.row(item)?.head.kind, false)
        })
        .await
    }

    async fn find_run(
        self: &Arc<Self>,
        actor: Actor,
        space: SpaceId,
        id: Uuid,
    ) -> Result<Arc<Run>> {
        self.run_storage(actor.clone(), space, move |storage| {
            let run = storage.runs.find(id)?;
            storage.permits(&actor, &storage.row(run.grant.item)?.head.kind, false)?;
            Ok(Arc::clone(run))
        })
        .await
    }

    async fn run_storage<T: Send + 'static>(
        self: &Arc<Self>,
        actor: Actor,
        space: SpaceId,
        f: impl FnOnce(&mut crate::space::Space) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let host = Arc::clone(self);
        tokio::task::spawn_blocking(move || host.with_space(&actor, space, f))
            .await
            .map_err(internal)?
    }
}

fn check_start_target(storage: &crate::space::Space, run: &Run) -> Result<()> {
    let kind = &storage.row(run.grant.item)?.head.kind;
    if *kind != run.target_kind {
        return Err(Error::conflict(
            "The run target changed kind during launch.",
        ));
    }
    storage.permits(&run.actor, kind, false)
}

fn run_error(error: RunError) -> Error {
    match error {
        RunError::InputActor | RunError::StopNotAllowed => {
            Error::forbidden("The run request is not allowed.")
        }
        RunError::InvalidProgram | RunError::InvalidScope | RunError::ProgramPath => {
            Error::invalid_input("The run declaration or scope is invalid.")
        }
        RunError::InputTooLarge => {
            Error::new(ErrorCode::TooLarge, "Run input exceeds the frame limit.")
        }
        RunError::NotActive => Error::not_found("Run has stopped."),
        error => {
            eprintln!("calternal-host: run service: {error}");
            Error::unavailable("The run service could not complete the request.")
        }
    }
}
