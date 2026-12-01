//! Admission and input validation for installed coded operations.

use super::{Invocation, extensions};
use crate::{declarations::apply_fields, space::Space};
use calternal_types::{Actor, Error, Result};
use serde_json::Value;
use std::borrow::Cow;
use uuid::Uuid;

impl Space {
    /// Resolve the installed route, admit its item and check declared inputs.
    pub(super) fn invocation<'a>(
        &self,
        actor: &Actor,
        name: &str,
        input: &'a Value,
    ) -> Result<(Invocation, Cow<'a, Value>)> {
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
            Some(row)
        } else {
            None
        };
        let input = crate::declarations::composer::checked_input(
            self,
            actor,
            target.owner,
            name,
            target.operation,
            item,
            input,
        )?;
        if !target.operation.inputs.is_empty() {
            let fields = serde_json::from_value(input.as_ref().clone())
                .map_err(|_| Error::invalid_input("Expected the operation's declared inputs."))?;
            let mut normalized = serde_json::Map::new();
            apply_fields(&target.operation.inputs, &mut normalized, fields, false)?;
        }
        Ok((
            Invocation {
                plugin: target.plugin.into(),
                selector,
                canonical: name.to_owned(),
                item: item.map(|row| row.head.id),
            },
            input,
        ))
    }
}
