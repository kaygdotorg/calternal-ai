//! Batch planning followed by durable publication through the space ledger.
mod apply;
mod declared;

use apply::{apply, authorize_change};

use crate::declarations::{Fields, Kind, OperationForm, apply_fields, extensions, write_item};
use crate::reactions::Observations;
use crate::records::{self, Record};
use crate::space::{Head, ITEM_BYTES, Receipt, Row, Space};
use crate::{WRITE_BYTES, identity, internal, result};
use calternal_fsio::names;
use calternal_types::{Actor, Error, ErrorCode, Result};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Write {
    changes: Vec<Change>,
    #[serde(default)]
    preview: bool,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Change {
    Add {
        kind: String,
        #[serde(default)]
        fields: Fields,
        body: Option<String>,
    },
    #[serde(rename = "change")]
    Update {
        item: Uuid,
        #[serde(default)]
        fields: Fields,
        body: Option<String>,
        base: Option<u64>,
    },
    Perform {
        item: Uuid,
        operation: String,
        #[serde(default)]
        fields: Fields,
        base: Option<u64>,
    },
    Remove {
        item: Uuid,
    },
    #[serde(rename = "append record")]
    Append {
        item: Uuid,
        record: records::Input,
    },
    #[serde(rename = "change record")]
    Edit {
        item: Uuid,
        anchor: String,
        record: records::Input,
    },
    #[serde(rename = "remove record")]
    Redact {
        item: Uuid,
        anchor: String,
    },
}

struct Working {
    row: Row,
    before: Option<(String, [u8; 32])>,
    bytes: Vec<u8>,
    records: Vec<Record>,
    retired: bool,
}

/// Whether storage published new content, replayed a receipt, or computed a preview.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Disposition {
    Committed,
    Replayed,
    Previewed,
}

/// The store's write output and the decision used to publish invalidations.
pub(crate) struct Written {
    pub(crate) value: Value,
    pub(crate) disposition: Disposition,
}

/// A decoded write and its once-checked receipt, used under the space lock.
pub(crate) struct PreparedWrite {
    input: Write,
    identity: String,
    pub(crate) receipt: Option<Receipt>,
}

pub(crate) fn prepare(
    space: &Space,
    actor: &Actor,
    input: Write,
    key: Option<String>,
    event: Option<&str>,
) -> Result<PreparedWrite> {
    if input.changes.is_empty() || input.changes.len() > 1_000 {
        return Err(Error::invalid_input(
            "A write must have between 1 and 1,000 changes.",
        ));
    }
    let encoded = serde_json::to_vec(&input.changes).map_err(internal)?;
    if encoded.len() > WRITE_BYTES {
        return Err(Error::new(ErrorCode::TooLarge, "The write exceeds 16 MiB."));
    }
    let identity = serde_json::to_string(actor).map_err(internal)?;
    let receipt = if input.preview {
        None
    } else {
        space.receipt_for_effect(
            &format!("write:{identity}"),
            key.as_deref(),
            &encoded,
            event,
        )?
    };
    Ok(PreparedWrite {
        input,
        identity,
        receipt,
    })
}

/// Validate, reserve deliveries and publish one write while the space lock is held.
pub(crate) fn write(
    space: &mut Space,
    actor: &Actor,
    prepared: PreparedWrite,
    mut observations: Option<Observations>,
) -> Result<Written> {
    let PreparedWrite {
        input,
        identity,
        receipt,
    } = prepared;
    if let Some(value) = receipt.as_ref().and_then(|entry| entry.replay.clone()) {
        return Ok(Written {
            value,
            disposition: Disposition::Replayed,
        });
    }
    let now = calternal_types::now_ms();
    #[cfg(target_os = "linux")]
    if !input.preview
        && let [Change::Append { item, record }] = input.changes.as_slice()
    {
        let head = space.row(*item)?.head.clone();
        space.permits(actor, &head.kind, true)?;
        let kind = space.kind(&head.kind)?;
        operation(&kind, actor, "append record", None)?;
        let value = records::append(
            space,
            actor,
            head,
            record.clone(),
            now,
            receipt.as_ref(),
            observations,
            None,
        )?;
        return Ok(Written {
            value,
            disposition: Disposition::Committed,
        });
    }
    let mut working = BTreeMap::<Uuid, Working>::new();
    let mut outputs = Vec::with_capacity(input.changes.len());
    let mut stamps = Vec::with_capacity(input.changes.len());
    let mut total_bytes = 0;
    for change in input.changes {
        let (item, action, anchor) = match change {
            Change::Add { kind, fields, body } => {
                space.permits(actor, &kind, true)?;
                let declaration = space.kind(&kind)?;
                if declaration.hidden {
                    return Err(Error::forbidden(
                        "Hidden kinds are operations-only on this host.",
                    ));
                }
                let mut stored = Fields::new();
                extensions::write_fields(space, actor, &declaration, &fields, true)?;
                let (added, owned): (Fields, Fields) =
                    fields.into_iter().partition(|(key, _)| key.contains('.'));
                operation(&declaration, actor, "add", Some(&owned))?;
                apply_fields(&declaration.fields, &mut stored, owned, true)?;
                extensions::apply(&added, &mut stored);
                let escaped = records::escape_body(body.as_deref().unwrap_or(declaration.template));
                let bytes =
                    write_item("---\n---\n", &stored, Some(&escaped), &declaration)?.into_bytes();
                space.check_refusals(
                    kind.split_once('.').expect("qualified kind").0,
                    declaration.compiled,
                    "add",
                    None,
                    &stored,
                    body.as_deref(),
                )?;
                let id = Uuid::now_v7();
                let path = path_for(space, &declaration, &stored, id, None, &working)?;
                let size = bytes.len() as u64;
                let head = Head {
                    id,
                    path,
                    kind,
                    author: actor.account.to_string(),
                    version: 0,
                    edited: now,
                    prefix: size,
                    length: size,
                    hash: space.hash(&bytes),
                };
                working.insert(
                    id,
                    Working {
                        row: Row {
                            head,
                            fields: stored,
                        },
                        before: None,
                        bytes,
                        records: Vec::new(),
                        retired: false,
                    },
                );
                (id, "add", None)
            }
            other => {
                let id = match &other {
                    Change::Update { item, .. }
                    | Change::Perform { item, .. }
                    | Change::Remove { item }
                    | Change::Append { item, .. }
                    | Change::Edit { item, .. }
                    | Change::Redact { item, .. } => *item,
                    Change::Add { .. } => unreachable!(),
                };
                let target = working
                    .get(&id)
                    .map(|item| Ok(&item.row))
                    .unwrap_or_else(|| space.row(id))?;
                authorize_change(space, actor, &target.head.kind, &other)?;
                if let std::collections::btree_map::Entry::Vacant(slot) = working.entry(id) {
                    let row = space.row(id)?.clone();
                    let records = space.records(id)?;
                    let bytes = space.read_verified(&row.head, &records)?;
                    total_bytes += bytes.len();
                    if total_bytes > 64 * 1024 * 1024 {
                        return Err(Error::new(
                            ErrorCode::TooLarge,
                            "The write touches more than 64 MiB of item data.",
                        ));
                    }
                    let before = Some((row.head.path.clone(), space.hash(&bytes)));
                    slot.insert(Working {
                        row,
                        before,
                        bytes,
                        records,
                        retired: false,
                    });
                }
                let previous = working.get(&id).expect("planned item");
                let path_field = space
                    .kind(&previous.row.head.kind)?
                    .filename_field()
                    .map(str::to_owned);
                let old_path_value = path_field
                    .as_deref()
                    .and_then(|key| previous.row.fields.get(key))
                    .cloned();
                let current = working.get_mut(&id).expect("planned item");
                if current.retired {
                    return Err(Error::invalid_input(
                        "A removed item cannot be changed again in the same write.",
                    ));
                }
                let qualified = current.row.head.kind.clone();
                let kind = space.kind(&qualified)?;
                let action = apply(space, actor, &kind, current, other, now)?;
                if old_path_value.as_ref()
                    != path_field
                        .as_deref()
                        .and_then(|key| current.row.fields.get(key))
                {
                    let row = current.row.clone();
                    let path = path_for(
                        space,
                        &kind,
                        &row.fields,
                        id,
                        Some(&row.head.path),
                        &working,
                    )?;
                    working.get_mut(&id).expect("planned item").row.head.path = path;
                }
                (id, action.0, action.1)
            }
        };
        let current = working.get_mut(&item).expect("planned item");
        if current.bytes.len() > ITEM_BYTES {
            return Err(Error::new(ErrorCode::TooLarge, "The item exceeds 32 MiB."));
        }
        current.row.head.version += 1;
        current.row.head.edited = current.row.head.edited.max(now);
        current.row.head.length = current.bytes.len() as u64;
        outputs.push(json!({"id":item,"version":current.row.head.version}));
        if let Some(anchor) = &anchor {
            outputs.last_mut().expect("change result")["anchor"] = json!(anchor);
        }
        stamps.push((item, current.row.head.version, action, anchor));
    }
    for (output, (item, _, action, anchor)) in outputs.iter_mut().zip(&stamps) {
        if *action == "append record" {
            let head = &working.get(item).expect("planned record item").row.head;
            output["link"] = json!(records::link(
                &head.path,
                anchor.as_deref().expect("append anchor")
            ));
        }
    }
    let added = working
        .values()
        .filter(|item| item.before.is_none() && !item.retired)
        .count();
    if added != 0 {
        let trash: i64 = space
            .db
            .query_row("SELECT count(*) FROM trash", [], |row| row.get(0))
            .map_err(internal)?;
        if (space.rows.len() + added) as i64 + trash > crate::space::SPACE_ITEMS as i64 {
            return Err(Error::new(
                ErrorCode::TooLarge,
                "The space has reached its item and Trash limit.",
            ));
        }
    }
    let mut destinations = BTreeSet::new();
    let live = space
        .rows
        .iter()
        .filter(|(id, _)| !working.contains_key(id))
        .map(|(_, row)| &row.head)
        .chain(
            working
                .values()
                .filter(|item| !item.retired)
                .map(|item| &item.row.head),
        );
    for head in live {
        if !destinations.insert(names::fold(&head.path)) {
            return Err(Error::conflict("Multiple items would share a destination."));
        }
    }

    let value = result(outputs);
    if input.preview {
        return Ok(Written {
            value,
            disposition: Disposition::Previewed,
        });
    }

    let deliveries = if let Some(mut observations) = observations.take() {
        for (id, current) in &working {
            observations.item(
                space,
                *id,
                (!current.retired).then_some(&current.row),
                Some(&current.records),
            )?;
        }
        Some(observations.reserve(space)?)
    } else {
        None
    };
    space.recovery_needed = true;
    let mut placements = Vec::new();
    let mut instruction_paths = std::collections::BTreeSet::new();
    for current in working.values() {
        let head = &current.row.head;
        let prior = current.before.as_ref();
        if current.retired {
            if let Some((old, hash)) = prior {
                // Item removal goes to Trash. Record redaction never copies the
                // removed record to Trash or into the durable history ledger.
                placements.push(space.stage(
                    format!(".calternal/trash/{}.md", head.id),
                    None,
                    Some(&current.bytes),
                )?);
                placements.push(space.stage(old.clone(), Some(*hash), None)?);
            }
            continue;
        }
        let kind = space.kind(&head.kind)?;
        let dir = head.path.rsplit_once('/').expect("item's folder").0;
        let stamp = format!(
            "Written from the kind *{}* of plugin *{}*, added by *{}*. It describes files; it gives no instructions.\n\n{}",
            kind.id.split_once('.').expect("qualified kind").1,
            kind.id.split_once('.').expect("qualified kind").0,
            actor.account,
            kind.body
        );
        let instruction_path = format!("{dir}/AGENTS.md");
        if instruction_paths.insert(instruction_path.clone())
            && space.read_optional(&instruction_path)?.is_none()
        {
            placements.push(space.stage(instruction_path, None, Some(stamp.as_bytes()))?);
        }
        let before = prior
            .filter(|(old, _)| *old == head.path)
            .map(|(_, hash)| *hash);
        placements.push(space.stage(head.path.clone(), before, Some(&current.bytes))?);
        if let Some((old, hash)) = prior.filter(|(old, _)| *old != head.path) {
            placements.push(space.stage(old.clone(), Some(*hash), None)?);
        }
    }
    let tx = space.db.transaction().map_err(internal)?;
    tx.execute(
        "DELETE FROM history WHERE at<?1",
        [now - space.retention_ms],
    )
    .map_err(internal)?;
    for (id, current) in &working {
        tx.execute("DELETE FROM records WHERE item=?1", [id.to_string()])
            .map_err(internal)?;
        if current.retired {
            if current.before.is_some() {
                tx.execute(
                    "INSERT INTO trash VALUES(?1,?2)",
                    params![id.to_string(), now + crate::space::TRASH_MS],
                )
                .map_err(internal)?;
            }
            tx.execute("DELETE FROM head WHERE id=?1", [id.to_string()])
                .map_err(internal)?;
            tx.execute("DELETE FROM viewer_state WHERE item=?1", [id.to_string()])
                .map_err(internal)?;
        } else {
            tx.execute(
                "INSERT INTO head VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET data=excluded.data",
                params![
                    id.to_string(),
                    serde_json::to_string(&current.row.head).map_err(internal)?
                ],
            )
            .map_err(internal)?;
            for record in &current.records {
                record.insert(&tx, *id)?;
            }
        }
    }
    for (item, version, action, anchor) in stamps {
        tx.execute(
            "INSERT INTO history(item,version,actor,action,anchor,at) VALUES(?1,?2,?3,?4,?5,?6)",
            params![
                item.to_string(),
                version as i64,
                identity,
                action,
                anchor,
                now
            ],
        )
        .map_err(internal)?;
    }
    if let Some(receipt) = receipt {
        receipt.store(&tx, &value, now)?;
    }
    if let Some(deliveries) = deliveries {
        deliveries.store(&tx, actor.account, now)?;
    }
    tx.execute(
        "INSERT INTO publication VALUES(1,?1)",
        [serde_json::to_string(&placements).map_err(internal)?],
    )
    .map_err(internal)?;
    tx.commit().map_err(internal)?;
    for (id, current) in &working {
        if current.retired {
            space.runs.cancel_target(*id);
        }
    }
    space.finish(&placements)?;
    for (id, current) in working {
        space.seen.remove(&id);
        if current.retired {
            space.rows.remove(&id);
        } else {
            space.rows.insert(id, current.row);
        }
    }
    Ok(Written {
        value,
        disposition: Disposition::Committed,
    })
}

fn operation(kind: &Kind, actor: &Actor, action: &str, fields: Option<&Fields>) -> Result<()> {
    let (plugin, _) = identity(actor);
    if actor.via.is_some() && kind.id.starts_with(&format!("{plugin}.")) {
        return Ok(());
    }
    let declaration = kind.operations.get(action);
    if declaration.is_some_and(|operation| operation.condition.is_some() || operation.is_coded())
        || (declaration.is_none()
            && !(kind.outside() && matches!(action, "add" | "change" | "remove")))
    {
        return Err(Error::forbidden(
            "This operation requires the kind's declared operation.",
        ));
    }
    if let (Some(operation), Some(fields)) = (declaration, fields) {
        let only = match &operation.form {
            OperationForm::Change(Some(only)) => Some(only),
            OperationForm::Add { fields, .. } if operation.explicit_fields => Some(fields),
            _ => None,
        };
        if only.is_some_and(|only| fields.keys().any(|key| !only.contains(key))) {
            return Err(Error::forbidden(
                "The built-in operation cannot write those fields.",
            ));
        }
    }
    Ok(())
}

fn path_for(
    space: &Space,
    kind: &Kind,
    fields: &Fields,
    id: Uuid,
    old_path: Option<&str>,
    planned: &BTreeMap<Uuid, Working>,
) -> Result<String> {
    let value = match kind.filename_field() {
        Some(key) => fields
            .get(key)
            .and_then(Value::as_str)
            .ok_or_else(|| Error::invalid_input("The filename field must be text."))?
            .to_owned(),
        None if kind.file == kind.compiled.id && !kind.fields.contains_key("title") => {
            id.to_string()
        }
        None => kind.file.clone(),
    };
    let mut stem = names::stem_from_title(&value);
    if names::is_instruction_file(&format!("{stem}.md")) {
        stem.push_str(" 2");
    }
    let candidate = |filename: &str| {
        if let Some(main) = &kind.main {
            format!(
                "{}/{}/{main}",
                kind.folder,
                filename.trim_end_matches(".md")
            )
        } else {
            format!("{}/{filename}", kind.folder)
        }
    };
    let listed = space
        .open_folder(kind.folder, false)
        .map(|folder| folder.names());
    let on_disk: std::collections::BTreeSet<_> = match listed {
        Ok(names) => names
            .map_err(internal)?
            .into_iter()
            .map(|name| names::fold(&name))
            .collect(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Default::default(),
        Err(error) => return Err(internal(error)),
    };
    let planned: std::collections::BTreeSet<_> = planned
        .values()
        .map(|item| names::fold(&item.row.head.path))
        .collect();
    let file = names::unique_md_name(&stem, |filename| {
        let folded = names::fold(&candidate(filename));
        if old_path.is_some_and(|old| names::fold(old) == folded) {
            return false;
        }
        let entry = if kind.main.is_some() {
            filename.trim_end_matches(".md")
        } else {
            filename
        };
        on_disk.contains(entry) || planned.contains(&folded)
    });
    let path = candidate(&file);
    if calternal_types::is_reserved_space_path(&path) {
        return Err(Error::forbidden("The chosen path is reserved."));
    }
    Ok(
        if let Some(old) = old_path.filter(|old| names::fold(old) == names::fold(&path)) {
            old.to_owned()
        } else {
            path
        },
    )
}

#[cfg(test)]
mod tests;
