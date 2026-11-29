//! Admit the exact approved program and publish its launch receipt.

use super::*;
use crate::space::Receipt;
use calternal_machine::run_service::{ProgramBinding, StartRun};

const MAX_RUNS_PER_SPACE: usize = 32;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StartInput {
    program: String,
    scope: String,
    targets: Vec<Uuid>,
}

impl Host {
    pub(crate) async fn run_start(
        self: Arc<Self>,
        actor: Actor,
        space: SpaceId,
        input: Value,
        key: Option<String>,
        gesture: Option<String>,
        session: Option<Uuid>,
        installation: Option<crate::Session>,
    ) -> Result<Value> {
        // Cancellation of a worker invocation cannot abandon a partially launched sandbox.
        tokio::spawn(self.start_run(actor, space, input, key, gesture, session, installation))
            .await
            .map_err(internal)?
    }

    async fn start_run(
        self: Arc<Self>,
        actor: Actor,
        space: SpaceId,
        input: Value,
        key: Option<String>,
        gesture: Option<String>,
        session: Option<Uuid>,
        installation: Option<crate::Session>,
    ) -> Result<Value> {
        let actor_key = format!("run-start:{}", actor.account);
        let gesture =
            gesture.ok_or_else(|| Error::invalid_input("A run start needs a gesture key."))?;
        let fingerprint = serde_json::to_vec(&(&actor.via, &key, &input)).map_err(internal)?;
        let input: StartInput = decode(input)?;
        let item = session
            .filter(|item| input.targets.as_slice() == [*item])
            .ok_or_else(|| Error::forbidden("A run may target only the current session."))?;
        if input.scope != "session" {
            return Err(Error::forbidden("Only session scope is available."));
        }
        let Some(Via::Plugin { plugin }) = &actor.via else {
            return Err(Error::forbidden(
                "Only an installed plugin can start a run.",
            ));
        };
        let plugin = plugin.clone();
        if key.is_none() {
            return Err(Error::invalid_input("A run start needs a request key."));
        }
        let gate = self
            .run_storage(actor.clone(), space, |storage| {
                Ok(Arc::clone(&storage.runs.start))
            })
            .await?;
        // Serialize start receipt lookup and process launch within one space.
        let _start = gate.lock().await;
        let service = self.run_service();
        let image = service
            .as_ref()
            .ok()
            .map(|service| service.image().to_owned());
        let caller = actor.clone();
        let bundle_root = self.root.join("spaces").join(space.to_string());
        let (binding, receipt, notify) = self
            .run_storage(actor.clone(), space, move |storage| {
                let actor = caller;
                let kind = storage.row(item)?.head.kind.clone();
                storage.permits(&actor, &kind, false)?;
                let receipt = storage
                    .receipt(&actor_key, Some(&gesture), &fingerprint)?
                    .expect("start receipt key");
                if receipt.replay.is_some() {
                    return Ok((None, receipt, storage.runs.logs.clone()));
                }
                if storage.runs.entries.len() >= MAX_RUNS_PER_SPACE {
                    let Some(index) = storage
                        .runs
                        .entries
                        .iter()
                        .position(|run| run.stopped.load(Ordering::Acquire))
                    else {
                        return Err(Error::unavailable("This space has too many active runs."));
                    };
                    storage.runs.entries.remove(index);
                }
                let manifest = &storage
                    .plugins
                    .get(&plugin)
                    .ok_or_else(|| Error::forbidden("The harness plugin is unavailable."))?
                    .manifest;
                let declaration = manifest.programs.get(&input.program).ok_or_else(|| {
                    Error::forbidden("The program is not declared by the harness.")
                })?;
                let path = declaration
                    .path
                    .as_deref()
                    .ok_or_else(|| Error::invalid_input("The program needs a bundle path."))?;
                if let Some(image) = &image
                    && storage.approved_image(&plugin)?.as_deref() != Some(image.as_str())
                {
                    return Err(Error::forbidden(
                        "The Owner must approve this plugin and runner image.",
                    ));
                }
                let program = ProgramBinding::new(
                    plugin.clone(),
                    input.program,
                    bundle_root.join(".calternal/plugins").join(&plugin),
                    path,
                    declaration.image,
                    manifest.destinations.iter().map(String::as_str),
                )
                .map_err(run_error)?;
                let reply = manifest.replies.get(&kind).cloned();
                Ok((
                    Some((program, reply, kind)),
                    receipt,
                    storage.runs.logs.clone(),
                ))
            })
            .await?;
        let Some((program, reply, target_kind)) = binding else {
            drop(self.admit_session(installation.as_ref()).await?);
            let mut result = receipt.replay.expect("replayed start receipt");
            let id: StopInput = decode(json!({"id":result["id"]}))?;
            result["status"] = json!(if self
                .find_run(actor, space, id.id)
                .await
                .is_ok_and(|run| !run.stopped.load(Ordering::Acquire))
            {
                "running"
            } else {
                "stopped"
            });
            return Ok(result);
        };
        let service = service?;
        // The launched run uses the account and fixed session target only.
        // A revoked browser cannot publish a run that was still starting.
        drop(self.admit_session(installation.as_ref()).await?);
        let handle = service
            .start(StartRun {
                program,
                space,
                scope: RunScope::Session,
                targets: vec![item],
                actor: actor.clone(),
            })
            .await
            .map_err(run_error)?;
        let id = handle.id;
        let run = Arc::new(Run {
            grant: RunScopeGrant { id, space, item },
            actor: actor.clone(),
            target_kind,
            cancelled: watch::channel(false).0,
            log: Log::default(),
            notify,
            stopped: AtomicBool::new(false),
            sends: AsyncMutex::default(),
        });
        let publish = Arc::clone(&run);
        let result = json!({"id":id,"status":"running"});
        let stored = result.clone();
        let host = self.clone();
        if let Err(error) = self
            .run_storage(actor.clone(), space, move |storage| {
                let _admission = host.admit_session_blocking(installation.as_ref())?;
                let kind = &storage.row(item)?.head.kind;
                if *kind != publish.target_kind {
                    return Err(Error::conflict(
                        "The run target changed kind during launch.",
                    ));
                }
                storage.permits(&publish.actor, kind, false)?;
                save_start(storage, &receipt, &stored)?;
                storage.runs.entries.push_back(publish);
                Ok(())
            })
            .await
        {
            if let Err(error) = service.terminate(id).await
                && !matches!(error, RunError::NotActive)
            {
                eprintln!("calternal-host: provisional run {id} termination: {error}");
            }
            return Err(error);
        }
        let exit = handle.wait_exit();
        let cancel = Arc::clone(&run);
        tokio::spawn(async move {
            tokio::select! {
                _ = exit => {}
                _ = cancel.wait_cancelled() => {
                    if let Err(error) = service.terminate(id).await
                        && !matches!(error, RunError::NotActive)
                    {
                        eprintln!("calternal-host: cancelled run {id} termination: {error}");
                    }
                }
            }
        });
        tokio::spawn(output::monitor(Arc::downgrade(&self), run, handle, reply));
        Ok(result)
    }
}

fn save_start(storage: &mut crate::space::Space, receipt: &Receipt, result: &Value) -> Result<()> {
    let tx = storage.db.transaction().map_err(internal)?;
    receipt.store(&tx, result, calternal_types::now_ms())?;
    tx.commit().map_err(internal)
}
