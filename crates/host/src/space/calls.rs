//! Checked call dispatch and write request preparation for one space.

use super::Space;
use crate::{Call, declarations, decode};
use calternal_types::{Actor, Error, Result};
use serde_json::{Value, json};

impl Space {
    fn check_actor(&self, actor: &Actor) -> Result<()> {
        if let Some(
            calternal_types::Via::Plugin { plugin } | calternal_types::Via::Run { plugin, .. },
        ) = &actor.via
            && !self.plugins.contains_key(plugin)
        {
            return Err(Error::forbidden("The calling plugin is unavailable."));
        }
        Ok(())
    }

    /// Validate and prepare a write, optionally scoped to a reaction event.
    pub(crate) fn prepare_write(
        &self,
        actor: &Actor,
        call: Call,
        event: Option<&str>,
    ) -> Result<crate::write::PreparedWrite> {
        self.check_actor(actor)?;
        crate::write::prepare(
            self,
            actor,
            decode(call.input)?,
            call.idempotency_key,
            event,
        )
    }

    /// Execute a write without a reaction event.
    pub(crate) fn write_call(
        &mut self,
        actor: &Actor,
        call: Call,
    ) -> Result<crate::write::Written> {
        let prepared = self.prepare_write(actor, call, None)?;
        crate::write::write(self, actor, prepared, None)
    }

    /// Dispatch a synchronous space call with its optional reaction event.
    pub(crate) fn call(&mut self, actor: &Actor, call: Call, event: Option<&str>) -> Result<Value> {
        if call.call == "s.write" {
            return Ok(self.write_call(actor, call)?.value);
        }
        self.check_actor(actor)?;
        match call.call.as_str() {
            "s.me" => Ok(json!({"id":actor.account,"role":"owner"})),
            "s.space" => Ok(json!({"id":self.id})),
            "s.declarations" => Ok(if actor.via.is_none() {
                self.browser_catalog
                    .get_or_init(|| declarations::browser::describe(self, actor))
                    .clone()
            } else {
                declarations::browser::describe(self, actor)
            }),
            "s.refusals.set" => self.set_refusal(actor, call.input),
            "s.query" => crate::query::query(self, actor, decode(call.input)?),
            "s.read" => crate::query::read(self, actor, decode(call.input)?),
            "s.state" => crate::query::state(
                self,
                actor,
                decode(call.input)?,
                call.idempotency_key,
                event,
            ),
            "index.rebuild" if actor.via.is_none() => {
                self.rebuild()?;
                Ok(json!({"items":self.rows.len()}))
            }
            name if self.coded(name).is_ok() => Err(Error::unavailable(
                "Coded operations require an isolated asynchronous worker.",
            )),
            name => crate::query::open_extension(self, actor, name, &call.input)?
                .ok_or_else(|| Error::forbidden("Call is unavailable.")),
        }
    }
}
