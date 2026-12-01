use std::collections::{BTreeMap, BTreeSet};

use super::{Assignment, Operation, OperationForm};
use crate::{
    Diagnostic, dates,
    expr::parse as expression,
    field,
    lines::{self, Line, Site},
};

pub(crate) fn parse(
    lines: &[Line],
    depth: usize,
) -> Result<BTreeMap<String, Operation>, Diagnostic> {
    let mut operations = BTreeMap::new();
    let mut at = 0;
    while let Some(line) = lines.get(at) {
        if line.depth != depth {
            return Err(line
                .site
                .error("Indent an operation one step under operations"));
        }
        let (name, value, site) = match line.entry()? {
            Some(entry) => entry,
            None => (line.content()?, "", line.site),
        };
        let mut operation = parse_operation(name, value, site)?;
        at += 1;
        let start = at;
        while lines.get(at).is_some_and(|line| line.depth > depth) {
            at += 1;
        }
        for section in crate::definition::sections(&lines[start..at], depth + 1)? {
            match section.key {
                "label" => {
                    section.alone()?;
                    operation.label = Some(crate::definition::places::quoted(
                        section.value,
                        section.site,
                    )?);
                }
                "icon" => {
                    section.alone()?;
                    operation.icon = Some(crate::definition::icon(section.value, section.site)?);
                }
                "inputs" if operation.is_coded() => {
                    section.block()?;
                    if section.children.is_empty() {
                        return Err(section.site.error("Declare at least one input field"));
                    }
                    parse_inputs(&mut operation, section.children, depth + 2)?;
                }
                _ => {
                    return Err(section
                        .site
                        .error("Use label, icon or coded operation inputs"));
                }
            }
        }
        if operations.insert(name.into(), operation).is_some() {
            return Err(line
                .site
                .error(format!("The operation {name} is written twice")));
        }
    }
    for operation in operations.values() {
        if let OperationForm::Timer { after, .. } = &operation.form
            && !operations.contains_key(after)
        {
            return Err(operation
                .site
                .error(format!("Declare the timer operation {after}")));
        }
    }
    Ok(operations)
}

fn parse_inputs(operation: &mut Operation, lines: &[Line], depth: usize) -> Result<(), Diagnostic> {
    for input in crate::definition::sections(lines, depth)? {
        input.alone()?;
        if !matches!(input.key, "item" | "record") {
            lines::field_name(input.key, input.line.site)?;
        }
        let field = field::declaration(input.value, input.site, input.line)?;
        if field.is_badge()
            || field.field_type.is_none()
            || field.heading
            || field.sidecar.is_some()
            || field.from_metadata
            || field.per_person
        {
            return Err(input
                .site
                .error("An operation input must declare a stored type"));
        }
        operation.inputs.insert(input.key.into(), field);
    }
    Ok(())
}

pub(super) fn parse_operation(
    name: &str,
    value: &str,
    site: Site,
) -> Result<Operation, Diagnostic> {
    let builtin = matches!(
        name,
        "add"
            | "change"
            | "remove"
            | "duplicate"
            | "append record"
            | "change record"
            | "remove record"
    );
    if !builtin {
        lines::operation_name(name, site)?
    }
    let mut condition = None;
    let mut placements = Vec::new();
    let mut within = None;
    let mut phrases = false;
    let explicit_empty = value == "[]" || value.starts_with("[], ");
    if explicit_empty && !matches!(name, "add" | "append record" | "change record") {
        return Err(site.error("An explicit empty input list requires a creation or record form"));
    }
    let (arguments, site) = match value.strip_prefix("[], ") {
        Some(arguments) => (arguments, site.after("[], ")),
        None => (value, site),
    };
    let parts = lines::parts(arguments, site)?;
    let mut terms = Vec::new();
    for (part, site) in parts {
        match part {
            "swipe" | "menu" | "primary" => {
                if placements.iter().any(|p| p == part) {
                    return Err(site.error("List each operation placement once"));
                }
                placements.push(part.to_owned());
            }
            "phrases" if name == "add" && !phrases => phrases = true,
            _ if part.starts_with("when ") && condition.is_none() => {
                condition = Some(expression::ordinary(&part[5..], site.after("when "))?)
            }
            _ if part.starts_with("within ") && within.is_none() && name == "change record" => {
                let duration = dates::duration(&part[7..])
                    .filter(|_| !part[7..].starts_with('-'))
                    .ok_or_else(|| {
                        site.error("Use a nonnegative record change window such as 48h")
                    })?;
                within = Some(duration);
            }
            _ => terms.push((part, site)),
        }
    }
    let names = |strip_only| -> Result<Vec<String>, Diagnostic> {
        terms
            .iter()
            .enumerate()
            .map(|(index, (name, site))| {
                let name = if index == 0 && strip_only {
                    name.strip_prefix("only ")
                        .ok_or_else(|| site.error("Start a restricted change with only"))?
                } else {
                    name
                };
                lines::field_name(name, *site)?;
                Ok(name.into())
            })
            .collect()
    };
    let code = terms.len() == 1 && terms[0].0 == "code";
    let explicit_fields = explicit_empty || !terms.is_empty();
    let form = match name {
        "add" | "change" | "remove" | "duplicate" if code => OperationForm::Code,
        "add" => OperationForm::Add {
            fields: names(false)?,
            phrases,
        },
        "change" => OperationForm::Change(if terms.is_empty() {
            None
        } else {
            Some(names(true)?)
        }),
        "remove" if terms.is_empty() => OperationForm::Remove,
        "duplicate" if terms.is_empty() => OperationForm::Duplicate,
        "append record" => OperationForm::AppendRecord(names(false)?),
        "change record" => OperationForm::ChangeRecord {
            fields: names(false)?,
            within,
        },
        "remove record" if terms.is_empty() => OperationForm::RemoveRecord,
        _ if builtin => return Err(site.error("Unknown modifier for the built-in operation")),
        _ if code => OperationForm::Code,
        _ if terms
            .first()
            .is_some_and(|(value, _)| value.starts_with("set ")) =>
        {
            let assignments = terms
                .into_iter()
                .map(|(value, site)| assignment(value, site))
                .collect::<Result<Vec<_>, _>>()?;
            let mut targets = BTreeSet::new();
            if assignments
                .iter()
                .any(|assign| !targets.insert((assign.state, &assign.target)))
            {
                return Err(site.error("Set each target only once in an operation"));
            }
            OperationForm::Set(assignments)
        }
        _ if terms.len() == 1 && terms[0].0.starts_with("open where ") => OperationForm::Open(
            expression::ordinary(&terms[0].0[11..], terms[0].1.after("open where "))?,
        ),
        _ if terms.len() == 2
            && terms[0].0.starts_with("timer ")
            && terms[1].0.starts_with("after ") =>
        {
            let delay = expression::ordinary(&terms[0].0[6..], terms[0].1.after("timer "))?;
            let after = terms[1].0[6..].to_owned();
            OperationForm::Timer { delay, after }
        }
        _ => return Err(site.error("Use set, open where, timer or code for a named operation")),
    };
    Ok(Operation {
        name: name.into(),
        form,
        condition,
        placements,
        inputs: BTreeMap::new(),
        label: None,
        icon: None,
        explicit_fields,
        site,
    })
}

pub(crate) fn assignment(value: &str, site: Site) -> Result<Assignment, Diagnostic> {
    let (target, formula) = value
        .strip_prefix("set ")
        .and_then(|value| value.split_once(" = "))
        .ok_or_else(|| site.error("Write a set line as set <field> = <value>"))?;
    let (state, name) = target
        .strip_prefix("state.")
        .map_or((false, target), |name| (true, name));
    let name = name
        .strip_prefix('[')
        .and_then(|name| name.strip_suffix(']'))
        .unwrap_or(name);
    let site = site.after("set ");
    lines::field_name(name, site)?;
    let value = if formula == "ask" {
        None
    } else {
        Some(expression::ordinary(
            formula,
            site.after(target).after(" = "),
        )?)
    };
    Ok(Assignment {
        target: name.into(),
        state,
        value,
        site,
    })
}
