//! Drives one installed plugin's coded operations through a private child pipe.
//!
//! The registry supplies one endpoint per plugin and space. The endpoint
//! serializes deliveries, and the call route owns authorization, durable
//! receipts and change delivery. A trusted launcher provides isolation.
mod wire;

use std::future::Future;
use std::pin::Pin;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use calternal_types::{AccountId, Error, SpaceId};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncReadExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, oneshot};
use uuid::Uuid;

pub use wire::{Code, Method};

/// Supported ways to deliver work to a plugin worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    /// An authorized, declared coded operation.
    Call,
    /// A post-commit change matching a registered kind or collection.
    Change,
}

/// Current acting person and role resolved by the host at delivery.
#[derive(Serialize)]
pub struct Person {
    /// Identifier of the verified person.
    pub id: AccountId,
    /// Current space role for this delivery.
    pub role: String,
}

/// Host-issued context carried across retries of one logical delivery.
#[derive(Serialize)]
pub struct Event {
    /// Selects the event registration used for this delivery.
    pub kind: EventKind,
    /// Require named effects because the host may redeliver this invocation.
    #[serde(skip_serializing_if = "is_false")]
    pub durable: bool,
    /// Opaque, stable key from the host's call or committed change.
    pub key: String,
    /// Item addressed by this delivery, if there is one.
    pub item: Option<Uuid>,
    /// Authorized pre-change data, when available.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<Value>,
    /// Host request identifier, when available for this event.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request: Option<String>,
    /// Qualified operation of the filler selected on this host request.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected_operation: Option<String>,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// A host-admitted event and its caller-visible input.
pub struct Delivery {
    /// Declared operation, or subscribed kind or collection.
    pub selector: String,
    /// Form input for a call, or the authorized changed item.
    pub input: Value,
    /// Current actor checked by the call route.
    pub me: Person,
    /// Space containing the installed plugin.
    pub space: SpaceId,
    /// Host-owned event context for this delivery.
    pub event: Event,
}

/// A callback to the single host route, using the delivery's trusted context.
pub struct Call {
    /// The wire method, drawn from the slice's fixed method table.
    pub method: Method,
    /// Method-specific JSON for the route to validate before applying effects.
    pub input: Value,
    /// Stable per-effect key for a write, nested call, run start or run input. The route
    /// scopes receipts and uses a nested call key as the callee event key.
    pub idempotency_key: Option<String>,
}

type RouteFuture = Pin<Box<dyn Future<Output = Result<Value, Error>> + Send>>;
type Route = Box<dyn FnMut(Call) -> RouteFuture + Send>;
type Declaration = Box<dyn Fn(EventKind, &str) -> bool + Send + Sync>;

struct Job {
    delivery: Delivery,
    route: Route,
    result: oneshot::Sender<Result<Value, Error>>,
    // Held while an invocation can send callbacks. It forbids a cycle from
    // waiting on an occupied worker, including through a different plugin.
    _permit: OwnedSemaphorePermit,
}

/// Exported selectors reported by the isolated install probe.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Registrations {
    /// Coded operation selectors exported by the module.
    pub calls: Vec<String>,
    /// Change event selectors exported by the module.
    pub changes: Vec<String>,
}

/// Run a trusted, isolated launcher in registration-only mode. The launcher
/// must exit after emitting one bounded selector catalogue, with no event,
/// verified actor or host callbacks exposed. A process slot is held through
/// exit. Costs one cold process start.
pub async fn probe(
    command: Command,
    deadline: Duration,
    processes: Arc<Semaphore>,
) -> Result<Registrations, Error> {
    const LIMIT: u64 = 64 * 1024;
    let mut worker = tokio::task::spawn_blocking(move || Worker::spawn(command, processes))
        .await
        .map_err(|_| wire::disconnected())??;
    drop(worker.input);
    let outcome = tokio::time::timeout(deadline, async {
        let mut bytes = Vec::new();
        worker
            .output
            .take(LIMIT + 1)
            .read_to_end(&mut bytes)
            .await
            .map_err(|_| wire::disconnected())?;
        if bytes.len() as u64 > LIMIT {
            return Err(wire::oversized());
        }
        let status = worker
            .child
            .wait()
            .await
            .map_err(|_| wire::disconnected())?;
        if !status.success() || !bytes.ends_with(b"\n") {
            return Err(wire::disconnected());
        }
        wire::codec(move || {
            crate::strict_json::parse(&bytes).map_err(|_| {
                Code::Invalid.error(
                    "The operation registrations are invalid.",
                    "Check operations.ts.",
                )
            })
        })
        .await
    })
    .await;
    match outcome {
        Ok(Ok(result)) => Ok(result),
        Ok(Err(error)) => {
            let _ = worker.child.kill().await;
            Err(error)
        }
        Err(_) => {
            let _ = worker.child.kill().await;
            Err(Code::Timeout.error(
                "The installation probe did not finish.",
                "Check operations.ts.",
            ))
        }
    }
}

/// On-demand operation worker for one registered plugin in one space.
///
/// Construct inside a Tokio runtime. A disabled installation has no endpoint.
/// The internal task owns the process and its pipes, with no locks across I/O.
pub struct Operations {
    space: SpaceId,
    declared: Declaration,
    jobs: mpsc::Sender<Job>,
    permit: Arc<Semaphore>,
}

impl Operations {
    /// Register an endpoint without starting the child. The registry must
    /// allocate only one endpoint per installation. The launcher must return
    /// promptly and configure an isolated worker from a verified installation.
    /// Its own process boundary must deny ambient filesystem, network and
    /// credentials and terminate descendants when the supervisor exits.
    /// The supervisor clears inherited environment and owns all three pipes.
    /// All endpoints and probes in a space share the supplied process budget.
    /// A child holds one slot through its exit, including while it is idle.
    /// Construction creates one idle task and starts no child.
    pub fn new(
        space: SpaceId,
        declared: impl Fn(EventKind, &str) -> bool + Send + Sync + 'static,
        launch: impl Fn() -> Command + Send + Sync + 'static,
        idle: Duration,
        deadline: Duration,
        processes: Arc<Semaphore>,
    ) -> Self {
        let (jobs, pending) = mpsc::channel(1);
        tokio::spawn(serve(pending, launch, idle, deadline, processes));
        Self {
            space,
            declared: Box::new(declared),
            jobs,
            permit: Arc::new(Semaphore::new(1)),
        }
    }

    /// Deliver an event and forward its callbacks through the supplied route.
    /// The route captures the verified actor, plugin, run context and call
    /// ancestry, and rechecks authority before each effect. A busy endpoint
    /// returns `limit`; a trusted scheduler can retry outside an active chain.
    /// Dropping this future closes the invocation and terminates its worker.
    /// Cost is one queue handoff and one pipe exchange per callback.
    pub async fn invoke<F, Fut>(&self, delivery: Delivery, mut route: F) -> Result<Value, Error>
    where
        F: FnMut(Call) -> Fut + Send + 'static,
        Fut: Future<Output = Result<Value, Error>> + Send + 'static,
    {
        if delivery.space != self.space || delivery.event.key.is_empty() {
            return Err(Code::Invalid.error(
                "The plugin delivery context is invalid.",
                "Retry from the host.",
            ));
        }
        if !(self.declared)(delivery.event.kind, &delivery.selector) {
            return Err(Code::NotAllowed.error(
                "The plugin did not declare this operation or event.",
                "Choose a declared operation.",
            ));
        }
        let permit = self.permit.clone().try_acquire_owned().map_err(|_| {
            Code::Limit.error(
                "The plugin is already handling an event.",
                "Retry the operation.",
            )
        })?;
        let (result, reply) = oneshot::channel();
        self.jobs
            .try_send(Job {
                delivery,
                route: Box::new(move |call| Box::pin(route(call))),
                result,
                _permit: permit,
            })
            .map_err(|_| wire::disconnected())?;
        reply.await.map_err(|_| wire::disconnected())?
    }
}

async fn serve(
    mut jobs: mpsc::Receiver<Job>,
    launch: impl Fn() -> Command + Send + Sync + 'static,
    idle: Duration,
    deadline: Duration,
    processes: Arc<Semaphore>,
) {
    let launch = Arc::new(launch);
    let mut worker: Option<Worker> = None;
    loop {
        let pending = if let Some(running) = worker.as_mut() {
            tokio::select! {
                biased;
                _ = running.child.wait() => {
                    worker = None;
                    continue;
                }
                pending = jobs.recv() => pending,
                _ = tokio::time::sleep(idle) => {
                    stop(&mut worker).await;
                    continue;
                }
            }
        } else {
            jobs.recv().await
        };
        let Some(Job {
            delivery,
            mut route,
            mut result,
            _permit,
        }) = pending
        else {
            stop(&mut worker).await;
            return;
        };
        if result.is_closed() {
            continue;
        }
        let invocation = Uuid::new_v4();
        let encoded =
            wire::codec(move || Ok((wire::invoke(invocation, &delivery)?, delivery.event))).await;
        let (first, event) = match encoded {
            Ok(first) => first,
            Err(error) => {
                drop(_permit);
                let _ = result.send(Err(error));
                continue;
            }
        };
        if worker.is_none() {
            let launcher = Arc::clone(&launch);
            let capacity = Arc::clone(&processes);
            match tokio::task::spawn_blocking(move || Worker::spawn(launcher(), capacity)).await {
                Ok(Ok(running)) => worker = Some(running),
                failure => {
                    let error = match failure {
                        Ok(Err(error)) => error,
                        _ => wire::disconnected(),
                    };
                    drop(_permit);
                    let _ = result.send(Err(error));
                    continue;
                }
            }
        }
        let running = worker.as_mut().expect("worker started");
        let work = exchange(
            &mut running.input,
            &mut running.output,
            invocation,
            &first,
            &event,
            &mut route,
        );
        let outcome = tokio::select! {
            biased;
            _ = result.closed() => None,
            _ = running.child.wait() => Some(Err(wire::disconnected())),
            outcome = tokio::time::timeout(deadline, work) => Some(outcome.unwrap_or_else(|_| {
                Err(Code::Timeout.error("The plugin worker did not finish.", "Retry the operation."))
            })),
        };
        if !matches!(outcome, Some(Ok(_))) {
            stop(&mut worker).await;
        }
        drop(_permit);
        if let Some(outcome) = outcome {
            let _ = result.send(outcome.and_then(|answer| answer));
        }
    }
}

async fn stop(worker: &mut Option<Worker>) {
    if let Some(mut running) = worker.take() {
        let _ = running.child.kill().await;
    }
}

struct Worker {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    _space_slot: OwnedSemaphorePermit,
}

impl Worker {
    fn spawn(mut command: Command, processes: Arc<Semaphore>) -> Result<Self, Error> {
        let slot = processes.try_acquire_owned().map_err(|_| {
            Code::Limit.error(
                "This space has too many active plugin workers.",
                "Retry after another worker exits.",
            )
        })?;
        let mut child = command
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|_| wire::disconnected())?;
        let input = child.stdin.take().expect("child stdin was piped");
        let output = BufReader::new(child.stdout.take().expect("child stdout was piped"));
        Ok(Self {
            child,
            input,
            output,
            _space_slot: slot,
        })
    }
}

async fn exchange(
    input: &mut ChildStdin,
    output: &mut BufReader<ChildStdout>,
    invocation: Uuid,
    first: &[u8],
    event: &Event,
    route: &mut Route,
) -> Result<Result<Value, Error>, Error> {
    wire::send(input, first).await?;
    const MAX_CALLBACKS: u32 = 64;
    // Charge the encoded arguments and replies against one invocation budget.
    let mut remaining = wire::MAX_FRAME;
    let mut id = 1u32;
    let mut writes = 0u32;
    let mut states = 0u32;
    let mut calls = 0u32;
    let mut runs = 0u32;
    let mut run_inputs = 0u32;
    loop {
        let (message, bytes) = wire::receive(output, invocation, id, remaining).await?;
        remaining -= bytes;
        let (received, method, mut args) = match message {
            wire::Message::Call { id, method, input } => (id, method, input),
            wire::Message::Complete(result) => {
                return Ok(result.map(|value| match event.kind {
                    EventKind::Call => value,
                    EventKind::Change => Value::Null,
                }));
            }
        };
        if id > MAX_CALLBACKS {
            return Err(Code::Limit.error(
                "The operation exceeded its callback budget.",
                "Reduce the callbacks used by one operation.",
            ));
        }
        let ordinal = match method {
            Method::Write if args.get("preview").and_then(Value::as_bool) != Some(true) => {
                Some(("write", &mut writes))
            }
            Method::State if args.get("op").and_then(Value::as_str) == Some("set") => {
                Some(("state", &mut states))
            }
            Method::Call => Some(("call", &mut calls)),
            Method::Run => Some(("run", &mut runs)),
            Method::RunSend => Some(("run-send", &mut run_inputs)),
            _ => None,
        };
        let label = args
            .as_object_mut()
            .and_then(|args| args.remove("effect_key"));
        let key = match (ordinal, label) {
            (Some((effect, _)), Some(Value::String(label)))
                if !label.is_empty()
                    && label.len() <= 40
                    && label
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte)) =>
            {
                Ok(Some(format!("{}:{effect}:named:{label}", event.key)))
            }
            (Some((effect, count)), None) if !event.durable && event.kind != EventKind::Change => {
                let key = format!("{}:{effect}:{count}", event.key);
                *count += 1;
                Ok(Some(key))
            }
            (None, None) => Ok(None),
            _ => Err(Code::Invalid.error(
                "This effect needs a stable effect key.",
                "Supply a key of up to 40 letters, digits, hyphens or underscores.",
            )),
        };
        let result = match key {
            _ if (event.durable || event.kind == EventKind::Change)
                && matches!(method, Method::Run | Method::RunSend | Method::RunStop) =>
            {
                Err(Code::NotAllowed.error(
                    "A change event cannot control a run.",
                    "Start or control the run from an explicit operation.",
                ))
            }
            Err(error) => Err(error),
            Ok(idempotency_key) => {
                route(Call {
                    method,
                    input: args,
                    idempotency_key,
                })
                .await
            }
        };
        let reply = wire::codec(move || {
            wire::reply(invocation, received, &result, remaining)
                .or_else(|error| wire::reply(invocation, received, &Err(error), remaining))
        })
        .await?;
        remaining -= reply.len().saturating_sub(1); // The wire newline is outside the JSON budget.
        wire::send(input, &reply).await?;
        id += 1;
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[tokio::test]
    async fn invocation_stops_before_dispatching_the_sixty_fifth_callback() {
        let space = SpaceId::new();
        let worker = Operations::new(
            space,
            |_, _| true,
            || {
                let mut command = Command::new("/bin/sh");
                command.arg("-c").arg(r#"
                    IFS= read -r request
                    invocation=${request#*'"invocation":"'}
                    invocation=${invocation%%'"'*}
                    id=1
                    while [ "$id" -le 65 ]; do
                        printf '{"v":1,"invocation":"%s","type":"call","id":%s,"call":"s.query","input":{}}\n' "$invocation" "$id"
                        IFS= read -r reply || exit 0
                        id=$((id+1))
                    done
                    printf '{"v":1,"invocation":"%s","type":"complete","result":null}\n' "$invocation"
                "#);
                command
            },
            Duration::from_secs(1),
            Duration::from_secs(5),
            Arc::new(Semaphore::new(1)),
        );
        let callbacks = Arc::new(AtomicUsize::new(0));
        let recorded = callbacks.clone();
        let result = worker
            .invoke(
                Delivery {
                    selector: "items.probe".into(),
                    input: Value::Null,
                    me: Person {
                        id: AccountId::new(),
                        role: "owner".into(),
                    },
                    space,
                    event: Event {
                        kind: EventKind::Call,
                        durable: false,
                        key: "fixture".into(),
                        item: None,
                        before: None,
                        request: None,
                        selected_operation: None,
                    },
                },
                move |_| {
                    recorded.fetch_add(1, Ordering::Relaxed);
                    async { Ok(Value::Null) }
                },
            )
            .await;
        assert_eq!(Code::from_error(&result.unwrap_err()), Code::Limit);
        assert_eq!(callbacks.load(Ordering::Relaxed), 64);
    }
}
