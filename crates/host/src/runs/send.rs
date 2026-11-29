//! Request receipts for input queued to a live run.
use super::{
    Actor, Arc, Error, ErrorCode, Host, Result, RunError, SpaceId, Uuid, Value, decode, internal,
    json, output, run_error,
};
use calternal_types::MAX_FRAME_BYTES;
use serde::Deserialize;

const MAX_SEND_RECEIPTS: usize = 128;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SendInput {
    id: Uuid,
    input: Value,
}

impl Host {
    /// Queue input once for this running process. An exact retry returns its admission.
    pub(crate) async fn run_send(
        self: Arc<Self>,
        actor: Actor,
        space: SpaceId,
        input: Value,
        key: Option<String>,
        installation: Option<crate::Session>,
    ) -> Result<Value> {
        if installation.is_some() && key.is_none() {
            return Err(Error::invalid_input("Send needs a request key."));
        }
        if key.as_ref().is_some_and(|key| {
            key.is_empty() || key.len() > 128 || key.chars().any(char::is_control)
        }) {
            return Err(Error::invalid_input("Invalid idempotency key."));
        }
        let (input, digest) = tokio::task::spawn_blocking(move || {
            let input: SendInput = decode(input)?;
            let digest = blake3::hash(&encode_run_input(&input.input)?);
            Ok::<_, Error>((input, digest))
        })
        .await
        .map_err(internal)??;
        let run = self
            .find_run(actor.clone(), space, input.id)
            .await
            .map_err(|error| {
                if error.code == ErrorCode::NotFound {
                    Error::forbidden("The caller cannot send to this run.")
                } else {
                    error
                }
            })?;
        if run.actor.account != actor.account || (actor.via.is_some() && actor != run.actor) {
            return Err(Error::forbidden(
                "Only the starting person may send to this run.",
            ));
        }
        let mut sends = run.sends.lock().await;
        if let Some(previous) = key.as_ref().and_then(|key| sends.get(key)) {
            let _admission = self.admit_session(installation.as_ref()).await?;
            return if previous == &digest {
                Ok(json!({"status":"queued"}))
            } else {
                Err(Error::request_reused())
            };
        }
        run.admit_callback()?;
        if key.is_some() && sends.len() >= MAX_SEND_RECEIPTS {
            return Err(Error::unavailable("This run has too many input receipts."));
        }
        let value = output::resolve_prompt(&self, &run, input.input).await?;
        let bytes = tokio::task::spawn_blocking(move || {
            let mut bytes = encode_run_input(&value)?;
            bytes.push(b'\n');
            Ok::<_, Error>(bytes)
        })
        .await
        .map_err(internal)??;
        let _admission = self.admit_session(installation.as_ref()).await?;
        run.admit_callback()?;
        self.run_service()?
            .send_input(input.id, &run.actor, bytes)
            .await
            .map_err(run_error)?;
        if let Some(key) = key {
            sends.insert(key, digest);
        }
        Ok(json!({"status":"queued"}))
    }
}
fn encode_run_input(value: &Value) -> Result<Vec<u8>> {
    calternal_plugin_host::bounded_json(value, MAX_FRAME_BYTES)
        .map_err(|_| run_error(RunError::InputTooLarge))
}
