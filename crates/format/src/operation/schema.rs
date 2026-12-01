//! Checked operation schemas and built-ins.

use std::collections::BTreeMap;

use super::{Operation, OperationForm, parser::parse_operation};
use crate::{Diagnostic, Field, FieldType, Kind, lines::Site};

impl Operation {
    /// Coded inputs in declaration order. Sorting is bounded by schema size.
    pub fn ordered_inputs(&self) -> impl Iterator<Item = (&String, &Field)> {
        crate::field::ordered(&self.inputs)
    }

    /// Whether the operation requires the server's plugin process.
    pub fn is_coded(&self) -> bool {
        matches!(self.form, OperationForm::Code)
    }

    pub(crate) fn refusal_input<'a>(&'a self, kind: &'a Kind, name: &str) -> Option<&'a FieldType> {
        let schema = match &self.form {
            OperationForm::Code => return self.inputs.get(name)?.field_type.as_ref(),
            OperationForm::Add { .. } => &kind.fields,
            OperationForm::Change(only)
                if only
                    .as_ref()
                    .is_none_or(|fields| fields.iter().any(|field| field == name)) =>
            {
                &kind.fields
            }
            OperationForm::AppendRecord(fields) | OperationForm::ChangeRecord { fields, .. }
                if fields.iter().any(|field| field == name) =>
            {
                &kind.records
            }
            OperationForm::Set(assignments)
                if assignments.iter().any(|assignment| {
                    assignment.target == name && assignment.value.is_none() && !assignment.state
                }) =>
            {
                &kind.fields
            }
            _ => return None,
        };
        target_field(schema, name, self.site)
            .ok()
            .map(|ty| ty.unwrap_or(&FieldType::LongText))
    }

    pub(crate) fn verify(
        &self,
        fields: &BTreeMap<String, Field>,
        state: &BTreeMap<String, Field>,
        records: &BTreeMap<String, Field>,
        unique: bool,
    ) -> Result<(), Diagnostic> {
        let names = match &self.form {
            OperationForm::Duplicate if unique => {
                return Err(self.site.error("A unique kind cannot declare duplicate"));
            }
            OperationForm::Add { fields: names, .. } | OperationForm::Change(Some(names)) => {
                Some((names, fields))
            }
            OperationForm::AppendRecord(names)
            | OperationForm::ChangeRecord { fields: names, .. } => Some((names, records)),
            OperationForm::Set(assignments) => {
                for assign in assignments {
                    target_field(
                        if assign.state { state } else { fields },
                        &assign.target,
                        assign.site,
                    )?;
                }
                None
            }
            _ => None,
        };
        if let Some((names, schema)) = names {
            for name in names {
                target_field(schema, name, self.site)?;
            }
        }
        Ok(())
    }
}

impl Kind {
    /// Declared operations in source order. Implicit operations are separate.
    pub fn ordered_operations(&self) -> impl Iterator<Item = &Operation> {
        let mut operations: Vec<_> = self.operations.values().collect();
        operations.sort_by_key(|operation| operation.site.line);
        operations.into_iter()
    }

    /// Default add, change and remove actions absent from an outside-editable
    /// kind's explicit operation list. These reuse the format's operation parser.
    pub fn implicit_operations(&self) -> impl Iterator<Item = Operation> + '_ {
        ["add", "change", "remove"]
            .into_iter()
            .filter(|name| !self.operations.contains_key(*name))
            .filter_map(|name| implicit_operation(self, name))
    }
}

pub(crate) fn implicit_operation(kind: &Kind, name: &str) -> Option<Operation> {
    if kind.editable == crate::Editability::Outside && matches!(name, "add" | "change" | "remove") {
        return parse_operation(name, "", kind.site).ok();
    }
    None
}

pub(super) fn target_field<'a>(
    schema: &'a BTreeMap<String, Field>,
    name: &str,
    site: Site,
) -> Result<Option<&'a FieldType>, Diagnostic> {
    if name == "body" {
        return Ok(None);
    }
    match schema
        .get(name)
        .and_then(|field| field.field_type.as_ref().filter(|_| !field.from_metadata))
    {
        Some(FieldType::Data) => {
            Err(site.error(format!("Only declared plugin code may change {name}")))
        }
        Some(kind) => Ok(Some(kind)),
        None => Err(site.error(format!("Name a writable declared field instead of {name}"))),
    }
}
