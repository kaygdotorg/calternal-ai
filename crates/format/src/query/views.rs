//! Project visible row cells and board memberships from one evaluation context.

use std::collections::BTreeMap;

use crate::{
    Collection, ColumnSource, Diagnostic, EvalContext, FieldType, Fields, Row,
    expr::eval::evaluate_in,
};

use super::charged_copy;

pub(super) struct Values {
    pub(super) cells: BTreeMap<String, Fields>,
    pub(super) boards: Fields,
}

pub(super) fn project(
    collection: &Collection,
    row: Row<'_>,
    context: &EvalContext<'_>,
    steps: &mut usize,
) -> Result<Values, Diagnostic> {
    let mut output = Values {
        cells: BTreeMap::new(),
        boards: Fields::new(),
    };
    for view in &collection.compiled_views {
        if view.kind == "board" {
            if let [column] = view.columns.as_slice()
                && let ColumnSource::Field(field) = &column.source
                && matches!(
                    column.value_type,
                    Some(FieldType::Choice(_) | FieldType::Bool)
                )
            {
                let value = charged_copy(row.get(field), steps, collection.site)?;
                output.boards.insert(view.id.clone(), value);
            }
        } else if matches!(view.kind.as_str(), "list" | "table" | "compact" | "strip") {
            let mut cells = Fields::new();
            for column in &view.columns {
                super::charge_copy(64 + column.id.len(), steps, collection.site)?;
                let value = match &column.source {
                    ColumnSource::Field(field) => {
                        charged_copy(row.get(field), steps, collection.site)?
                    }
                    ColumnSource::Formula { expression, .. } => {
                        evaluate_in(expression, row, context, steps)?
                    }
                    ColumnSource::Parameter(_) => continue,
                };
                cells.insert(column.id.clone(), value);
            }
            output.cells.insert(view.id.clone(), cells);
        }
    }
    Ok(output)
}
