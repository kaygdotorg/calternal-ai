//! Resolve a person-picked filler against the invoked composer declaration.

use std::borrow::Cow;

use calternal_format::{FieldType, Manifest, Operation};
use calternal_types::{Actor, Error, Result};
use serde_json::Value;

use crate::{
    records,
    space::{Row, Space},
};

/// Check the exact invoked route and return the selected composer’s picker.
pub(crate) fn picker<'a>(
    manifest: &'a Manifest,
    invoked: &str,
    selection: &'a str,
) -> Result<&'a str> {
    let denied = || Error::forbidden("The selected picker does not belong to this operation.");
    if let Some((owner, id)) = selection.split_once(':') {
        if owner != manifest.id {
            return Err(denied());
        }
        let slot = manifest.slots.get(id).ok_or_else(denied)?;
        if slot.resolved_operation.as_deref() != Some(invoked) {
            return Err(denied());
        }
        let binding = slot.composer.as_ref().ok_or_else(denied)?;
        return binding.picker.as_deref().ok_or_else(denied);
    }
    // The current browser names the picker itself. Bind it to the same
    // checked operation whenever a composer declares that picker.
    let mut composers = manifest
        .slots
        .values()
        .filter(|slot| slot.composer.is_some())
        .peekable();
    if composers.peek().is_some()
        && !composers.any(|slot| {
            slot.resolved_operation.as_deref() == Some(invoked)
                && slot
                    .composer
                    .as_ref()
                    .and_then(|binding| binding.picker.as_deref())
                    == Some(selection)
        })
    {
        return Err(denied());
    }
    Ok(selection)
}

/// Return whether the key is the declared cross-device draft for this kind.
pub(crate) fn is_draft(manifest: &Manifest, kind: &str, key: &str) -> bool {
    manifest.slots.values().any(|slot| {
        slot.target_kind.as_deref() == Some(kind)
            && slot
                .composer
                .as_ref()
                .and_then(|binding| binding.draft.as_deref())
                == Some(key)
    })
}

/// Admit declared composer quotes and normalize the old browser's local anchor.
pub(crate) fn checked_input<'a>(
    space: &Space,
    actor: &Actor,
    owner: &str,
    invoked: &str,
    operation: &Operation,
    item: Option<&Row>,
    input: &'a Value,
) -> Result<Cow<'a, Value>> {
    let unavailable = || Error::not_found("The quoted record is unavailable.");
    let manifest = &space.plugins[owner].manifest;
    let mut input = Cow::Borrowed(input);
    for slot in manifest
        .slots
        .values()
        .filter(|slot| slot.resolved_operation.as_deref() == Some(invoked))
    {
        let Some(quote) = slot
            .composer
            .as_ref()
            .and_then(|binding| binding.quote.as_deref())
        else {
            continue;
        };
        let Some(link) = input[quote].as_str() else {
            continue;
        };
        let (row, anchor, legacy) = if let Some((path, anchor)) = records::split_link(link) {
            let row = item
                .filter(|row| row.head.path == path)
                .or_else(|| space.rows.values().find(|row| row.head.path == path))
                .ok_or_else(unavailable)?;
            (row, anchor, false)
        } else if actor.via.is_none() && records::valid_anchor(link) {
            (item.ok_or_else(unavailable)?, link, true)
        } else {
            return Err(unavailable());
        };
        let schema = operation.inputs[quote].field_type.as_ref();
        let Some(FieldType::Link(target)) = schema else {
            return Err(unavailable());
        };
        let reference = target.strip_suffix(" records").ok_or_else(unavailable)?;
        let qualified = if reference.contains('.') {
            reference.into()
        } else {
            format!("{owner}.{reference}")
        };
        let canonical = records::link(&row.head.path, anchor);
        if (reference != "any" && row.head.kind != qualified)
            || (!legacy && canonical != link)
            || space.permits(actor, &row.head.kind, false).is_err()
        {
            return Err(unavailable());
        }
        let kind = space.kind(&row.head.kind).map_err(|_| unavailable())?;
        space
            .linked_record(&row.head, &kind, anchor, crate::WRITE_BYTES)
            .map_err(|_| unavailable())?;
        if legacy {
            input.to_mut()[quote] = Value::String(canonical);
        }
    }
    Ok(input)
}

#[cfg(test)]
mod tests {
    use calternal_format::{InstallOptions, PluginFile, parse_plugin};

    use super::picker;

    #[test]
    fn exact_composers_reject_same_named_operations_and_unrelated_pickers() {
        let manifest = r#"---
plugin: example
name: Example
version: 1.0.0
format: 1
slots:
  first: single, gives text message, pick first-pick, picked by person, inputs notes.send
  second: single, gives text message, pick second-pick, picked by person, inputs other.send
  first-pick: single, gives "agent", picked by person
  second-pick: single, gives "agent", picked by person
  spare: single, gives "another operation", picked by person
---
"#;
        let kind = |id: &str, folder: &str| {
            format!(
                "---\nkind: {id}\nname: Message\nformat: 1\nfolder: {folder}\neditable: operations\nfields:\n  title: text, required\noperations:\n  send: code\n    inputs:\n      item: link({id}), required\n      message: long text, required\n---\nMessages.\n"
            )
        };
        let notes = kind("notes", "Notes");
        let other = kind("other", "Other");
        let plugin = parse_plugin(
            &[
                PluginFile {
                    path: "plugin.md",
                    text: Some(manifest),
                },
                PluginFile {
                    path: "kinds/notes.md",
                    text: Some(&notes),
                },
                PluginFile {
                    path: "kinds/other.md",
                    text: Some(&other),
                },
                PluginFile {
                    path: "operations.ts",
                    text: None,
                },
            ],
            &InstallOptions::default(),
        )
        .unwrap();
        let manifest = &plugin.manifest;
        assert_eq!(
            picker(manifest, "example.notes.send", "example:first").unwrap(),
            "first-pick"
        );
        assert_eq!(
            picker(manifest, "example.other.send", "example:second").unwrap(),
            "second-pick"
        );
        assert!(picker(manifest, "example.other.send", "example:first").is_err());
        assert!(picker(manifest, "example.notes.send", "spare").is_err());
        assert!(picker(manifest, "example.notes.send", "second-pick").is_err());
    }
}
