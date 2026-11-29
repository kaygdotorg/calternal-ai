//! Apply changes to a staged item before its durable publication.
use super::*;

pub(super) fn apply(
    space: &Space,
    actor: &Actor,
    kind: &Kind,
    item: &mut Working,
    change: Change,
    now: i64,
) -> Result<(&'static str, Option<String>)> {
    let owner = kind.id.split_once('.').expect("qualified kind").0;
    let head = &mut item.row.head;
    match change {
        Change::Update {
            fields, body, base, ..
        } => {
            extensions::write_fields(space, actor, kind, &fields, base.is_some())?;
            let owned: Fields = fields
                .iter()
                .filter(|(key, _)| !key.contains('.'))
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect();
            let calls_owner = fields.is_empty() || !owned.is_empty() || body.is_some();
            if calls_owner {
                operation(kind, actor, "change", Some(&owned))?;
            }
            if body.is_some()
                && actor.via.is_none()
                && kind
                    .operations
                    .get("change")
                    .is_some_and(|operation| matches!(&operation.form, OperationForm::Change(Some(only)) if !only.iter().any(|field| field == "body")))
            {
                return Err(Error::forbidden(
                    "The built-in operation cannot change the body.",
                ));
            }
            declared::update(
                space,
                kind,
                item,
                fields,
                owned,
                body.as_deref(),
                base,
                calls_owner,
            )?;
            Ok(("change", None))
        }
        Change::Perform {
            operation,
            fields,
            base,
            ..
        } => {
            if let Some((binding, name)) = space.extension_operation(actor, kind, &operation) {
                declared::perform_extension(space, kind, item, binding, &name, &fields, base)?;
            } else {
                declared::perform(space, kind, item, &operation, &fields, base)?;
            }
            Ok(("perform", None))
        }
        Change::Remove { .. } => {
            if head.author != actor.account.to_string() {
                operation(kind, actor, "remove", None)?;
                space.check_refusals(
                    owner,
                    kind.compiled,
                    "remove",
                    Some(&item.row.fields),
                    &Fields::new(),
                    None,
                )?;
            }
            item.retired = true;
            Ok(("remove", None))
        }
        Change::Append { record, .. } => {
            operation(kind, actor, "append record", None)?;
            let inputs = space
                .has_refusals(kind.compiled, owner, "append record")
                .then(|| record.refusal_inputs());
            let (row, bytes) = records::encode(
                space,
                kind,
                actor,
                record,
                None,
                (item.bytes.len() as u64, head.version + 1),
                now,
            )?;
            if let Some((inputs, body)) = inputs {
                space.check_refusals(
                    owner,
                    kind.compiled,
                    "append record",
                    Some(&item.row.fields),
                    &inputs,
                    body.as_deref(),
                )?;
            }
            let anchor = row.anchor.clone();
            item.records.push(row);
            item.bytes.extend_from_slice(&bytes);
            Ok(("append record", Some(anchor)))
        }
        Change::Edit { anchor, record, .. } => {
            operation(kind, actor, "change record", None)?;
            let index = record_index(&item.records, &anchor)?;
            let previous = &item.records[index];
            records::can_edit(kind, actor, previous, now)?;
            let inputs = space
                .has_refusals(kind.compiled, owner, "change record")
                .then(|| record.refusal_inputs());
            let (row, bytes) = records::encode(
                space,
                kind,
                actor,
                record,
                Some((
                    previous,
                    previous
                        .bytes(&item.bytes)
                        .ok_or_else(|| internal("record bytes are missing"))?,
                )),
                (previous.offset, previous.ordinal),
                now,
            )?;
            if let Some((inputs, body)) = inputs {
                space.check_refusals(
                    owner,
                    kind.compiled,
                    "change record",
                    Some(&item.row.fields),
                    &inputs,
                    body.as_deref(),
                )?;
            }
            replace_record(item, index, &bytes);
            item.records[index] = row;
            Ok(("change record", Some(anchor)))
        }
        Change::Redact { anchor, .. } => {
            let index = record_index(&item.records, &anchor)?;
            if item.records[index].author != actor.account.to_string() {
                return Err(Error::forbidden(
                    "Only the record's author can remove it in this slice.",
                ));
            }
            replace_record(item, index, &[]);
            item.records.remove(index);
            Ok(("remove record", Some(anchor)))
        }
        Change::Add { .. } => unreachable!(),
    }
}

fn record_index(records: &[Record], anchor: &str) -> Result<usize> {
    records
        .iter()
        .position(|record| record.anchor == anchor)
        .ok_or_else(|| Error::not_found("Record was not found."))
}

fn replace_record(item: &mut Working, index: usize, bytes: &[u8]) {
    let row = &item.records[index];
    let start = row.offset as usize;
    let end = start + row.length as usize;
    item.bytes.splice(start..end, bytes.iter().copied());
    for row in &mut item.records[index + 1..] {
        row.offset = row.offset - (end - start) as u64 + bytes.len() as u64;
    }
}

pub(super) fn authorize_change(
    space: &Space,
    actor: &Actor,
    qualified: &str,
    change: &Change,
) -> Result<()> {
    let Err(denied) = space.permits(actor, qualified, true) else {
        return Ok(());
    };
    space.permits(actor, qualified, false)?;
    let kind = space.kind(qualified)?;
    match change {
        Change::Update {
            fields,
            body: None,
            base,
            ..
        } if !fields.is_empty() && fields.keys().all(|key| key.contains('.')) => {
            extensions::write_fields(space, actor, &kind, fields, base.is_some())
        }
        Change::Perform { operation, .. }
            if space.extension_operation(actor, &kind, operation).is_some() =>
        {
            Ok(())
        }
        _ => Err(denied),
    }
}
