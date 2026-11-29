//! Bind coded contributions to the declared kind and the contributing worker.
use super::Target;
use crate::declarations::{as_fields, clock, extensions, invalid};
use crate::internal;
use crate::space::{Row, Space};
use calternal_format::{self as format, EvalContext, KindSelector, OperationInput};
use calternal_types::{Error, Result};
use serde_json::Value;

impl Space {
    pub(super) fn added_coded<'a>(
        &'a self,
        owner: &'a str,
        definition: &'a format::Kind,
        name: &str,
    ) -> Option<Target<'a>> {
        let (provider, name) = name.split_once('.')?;
        let plugin = self.plugins.get(provider)?;
        let extension = plugin
            .manifest
            .extensions
            .iter()
            .find_map(|entry| match entry {
                format::Extension::Kind(ext)
                    if ext.target.matches(owner, definition)
                        && ext
                            .operations
                            .get(name)
                            .is_some_and(format::Operation::is_coded) =>
                {
                    Some(ext)
                }
                _ => None,
            })?;
        Some(Target {
            plugin: &plugin.manifest.id,
            owner,
            definition,
            operation: &extension.operations[name],
            extension: Some(extension),
            manifest: Some(&plugin.manifest),
        })
    }
}

pub(super) fn selectors(plugin: &format::Plugin) -> impl Iterator<Item = String> + '_ {
    plugin.manifest.extensions.iter().flat_map(|entry| {
        let named = match entry {
            format::Extension::Kind(ext) => match &ext.target {
                KindSelector::Named { plugin, kind } => Some((plugin, kind, ext)),
                _ => None,
            },
            _ => None,
        };
        named.into_iter().flat_map(|(owner, kind, ext)| {
            ext.operations
                .values()
                .filter(|op| op.is_coded())
                .map(move |op| format!("{owner}.{kind}.{}", op.name))
        })
    })
}

pub(super) fn checked_input(target: &Target<'_>, row: &Row, input: &Value) -> Result<()> {
    let Some(extension) = target.extension else {
        return Ok(());
    };
    let binding = extensions::Binding {
        manifest: target.manifest.expect("contribution manifest"),
        extension,
    };
    let fields = row
        .fields
        .iter()
        .filter(|(key, _)| !key.contains('.'))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    let mut fields = as_fields(&fields)?;
    fields.extend(extensions::values(&binding, &row.fields)?);
    let input = input
        .as_object()
        .ok_or_else(|| Error::invalid_input("Supply the declared inputs."))?;
    let inputs = as_fields(input)?;
    let (today, now) = clock()?;
    let metadata = format::Fields::new();
    let plan = extension
        .plan_operation(
            target.plugin,
            target.owner,
            target.definition,
            &target.operation.name,
            &OperationInput {
                item: Some(format::Row {
                    fields: &fields,
                    metadata: &metadata,
                }),
                fields: &inputs,
                record: None,
            },
            &EvalContext {
                today: Some(&today),
                now: Some(&now),
                offset_seconds: Some(0),
                ..EvalContext::default()
            },
        )
        .map_err(invalid)?;
    if !matches!(plan.as_slice(), [format::Change::Dispatch { .. }]) {
        return Err(internal("coded extension did not plan a dispatch"));
    }
    Ok(())
}
