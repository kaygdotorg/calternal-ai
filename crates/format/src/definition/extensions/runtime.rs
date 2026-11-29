//! Evaluate a compiled contribution against a row the host has authorized.
use super::{Kind, KindExtension, KindSelector};
use crate::{
    Change, Diagnostic, EvalContext, Fields, OperationInput, Row, Value, operation::typed_fields,
    query::computed_values,
};

impl KindExtension {
    /// Resolve a local added name to its flat storage key.
    pub fn storage_key(&self, plugin: &str, name: &str) -> Option<String> {
        self.fields
            .contains_key(name)
            .then(|| format!("{plugin}.{name}"))
    }

    /// Compute the extension's columns from an authorized item.
    /// Returns the added computed values under their qualified names.
    pub fn compute_fields(
        &self,
        plugin: &str,
        owner: &str,
        kind: &Kind,
        row: Row<'_>,
        context: &EvalContext<'_>,
    ) -> Result<Fields, Diagnostic> {
        self.compute_fields_bounded(plugin, owner, kind, row, context, &mut 50_000)
    }

    /// Compute the contribution with the caller's remaining query budget.
    pub fn compute_fields_bounded(
        &self,
        plugin: &str,
        owner: &str,
        kind: &Kind,
        row: Row<'_>,
        context: &EvalContext<'_>,
        steps: &mut usize,
    ) -> Result<Fields, Diagnostic> {
        self.verify_kind(&self.target, owner, kind)?;
        let fields = self.scoped_fields(plugin, kind, row.fields)?;
        let fields = computed_values(
            fields,
            row.metadata,
            &self.fields,
            &self.computed,
            context,
            steps,
        )?;
        Ok(self
            .computed
            .iter()
            .map(|key| (format!("{plugin}.{key}"), fields[key].clone()))
            .collect())
    }

    /// Evaluate an extension operation on an already-authorized target.
    /// Field updates use qualified keys. Code dispatch and open plans still
    /// need the host's ordinary authorization, lookup and persistence checks.
    pub fn plan_operation(
        &self,
        plugin: &str,
        owner: &str,
        kind: &Kind,
        name: &str,
        input: &OperationInput<'_>,
        context: &EvalContext<'_>,
    ) -> Result<Vec<Change>, Diagnostic> {
        self.verify_kind(&self.target, owner, kind)?;
        let operation = self
            .operations
            .get(name)
            .ok_or_else(|| self.site.error("Name a declared extension operation"))?;
        let row = input
            .item
            .ok_or_else(|| self.site.error("Supply the authorized item to extend"))?;
        let stored = self.scoped_fields(plugin, kind, row.fields)?;
        let fields = computed_values(
            stored,
            row.metadata,
            &self.fields,
            &self.computed,
            context,
            &mut 50_000,
        )?;
        let row = Row {
            fields: &fields,
            metadata: row.metadata,
        };
        crate::operation::plan_extension(
            operation,
            &self.fields,
            plugin,
            row,
            input.fields,
            context,
        )
    }

    /// Test an open filter on one authorized candidate using the query budget.
    pub fn open_matches(
        &self,
        plugin: &str,
        kind: &Kind,
        operation: &str,
        row: Row<'_>,
        context: &EvalContext<'_>,
        steps: &mut usize,
    ) -> Result<bool, Diagnostic> {
        let Some(crate::OperationForm::Open(filter)) =
            self.operations.get(operation).map(|op| &op.form)
        else {
            return Err(self.site.error("Choose an open operation."));
        };
        let stored = self.scoped_fields(plugin, kind, row.fields)?;
        let fields = computed_values(
            stored,
            row.metadata,
            &self.fields,
            &self.computed,
            context,
            steps,
        )?;
        crate::evaluate_bounded(
            filter,
            Row {
                fields: &fields,
                metadata: row.metadata,
            },
            context,
            steps,
        )
        .map(|value| value.truth())
    }

    fn scoped_fields(
        &self,
        plugin: &str,
        kind: &Kind,
        values: &Fields,
    ) -> Result<Fields, Diagnostic> {
        let mut visible = typed_fields(&kind.fields, values, |_| self.site, true)?;
        for (name, field) in &self.fields {
            let key = format!("{plugin}.{name}");
            let raw = values.get(&key).unwrap_or(&Value::Empty);
            let value = match &field.field_type {
                Some(ty) => crate::field::coerce(ty, raw, field.site)?,
                None => Value::Empty,
            };
            visible.insert(name.clone(), value);
        }
        Ok(visible)
    }

    pub(super) fn verify_kind(
        &self,
        selector: &KindSelector,
        owner: &str,
        kind: &Kind,
    ) -> Result<(), Diagnostic> {
        if !selector.matches(owner, kind) {
            return Err(self
                .site
                .error("The extension does not match this visible kind"));
        }
        self.verify_presentation(kind)
    }

    fn verify_presentation(&self, kind: &Kind) -> Result<(), Diagnostic> {
        for name in self
            .row
            .iter()
            .chain(self.page.iter().flat_map(|page| &page.fields))
        {
            if !self.fields.contains_key(name) {
                if kind.protected.contains(name) {
                    return Err(self
                        .site
                        .error(format!("An extension cannot cover protected field {name}")));
                }
                if !kind.fields.contains_key(name) {
                    return Err(self
                        .site
                        .error(format!("Unknown extension presentation field {name}")));
                }
            }
        }
        Ok(())
    }
}
