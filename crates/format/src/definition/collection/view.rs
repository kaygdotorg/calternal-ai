use crate::{
    Diagnostic, Expression, FieldType, Value,
    definition::{Section, places::quoted, sections},
    lines::{self, Site},
};

/// One ordered view of a collection.
#[derive(Clone, Debug)]
pub struct CollectionView {
    /// ID scoped to the collection.
    pub id: String,
    /// Declared view type, including the chart style where present.
    pub kind: String,
    /// Ordered view parameters. Table and row parameters are compiled columns.
    pub columns: Vec<ViewColumn>,
    /// Destination actions for single-field boards.
    pub moves: Vec<BoardMove>,
    pub(crate) site: Site,
}

/// A view-scoped column with an install-time source binding.
#[derive(Clone, Debug)]
pub struct ViewColumn {
    /// ID scoped to this view.
    pub id: String,
    /// Header label.
    pub label: String,
    /// Field name, compiled expression, or view-specific parameter.
    pub source: ColumnSource,
    /// Statically known result schema.
    pub value_type: Option<FieldType>,
}

/// The source of a view column or parameter.
#[derive(Clone, Debug)]
pub enum ColumnSource {
    /// Read this declared or built-in field.
    Field(String),
    /// Evaluate this checked formula on each admitted row.
    Formula {
        /// Formula text for display and inspection.
        text: String,
        /// Expression compiled once during installation.
        expression: Expression,
    },
    /// An argument of a non-tabular view that has its own grammar.
    Parameter(String),
}

impl ViewColumn {
    /// Original column argument for presentation clients from before revision 11.
    pub fn argument(&self) -> &str {
        match &self.source {
            ColumnSource::Field(text)
            | ColumnSource::Formula { text, .. }
            | ColumnSource::Parameter(text) => text,
        }
    }
}

/// A drop destination bound to a declared item operation.
#[derive(Clone, Debug)]
pub struct BoardMove {
    /// Destination key, as choice code, Boolean, or empty.
    pub key: Value,
    /// Operation name until a source kind qualifies it during installation.
    pub operation: String,
    /// Input bound to the destination key, when the move supplies one.
    pub input: Option<String>,
    pub(crate) site: Site,
}

pub(super) fn parse(view: &Section<'_>) -> Result<CollectionView, Diagnostic> {
    let columns = view.line.parts(view.value)?;
    if !matches!(
        view.key,
        "list"
            | "table"
            | "board"
            | "gallery"
            | "calendar"
            | "timeline"
            | "chart"
            | "chart line"
            | "chart bar"
            | "map"
            | "folders"
            | "compact"
            | "strip"
    ) {
        return Err(view
            .site
            .error(format!("Unknown collection view {}", view.key)));
    }
    if view.key != "board" {
        view.alone()?;
    }
    if view.value.is_empty()
        || (columns.is_empty() && !matches!(view.key, "list" | "table" | "compact" | "strip"))
    {
        return Err(view.site.error("Give the view its columns or fields"));
    }
    let columns = columns
        .into_iter()
        .enumerate()
        .map(|(index, (value, site))| {
            let (argument, label) = if matches!(
                view.key,
                "board" | "calendar" | "timeline" | "chart" | "chart line" | "chart bar"
            ) {
                (value, value.into())
            } else {
                match value
                    .rsplit_once(" as ")
                    .filter(|(_, label)| label.starts_with('"'))
                {
                    Some((argument, label)) => {
                        (argument, quoted(label, site.after(argument).after(" as "))?)
                    }
                    None => (value, value.into()),
                }
            };
            let (source, value_type) = match view.key {
                "calendar" | "timeline" | "chart" | "chart line" | "chart bar" => {
                    (ColumnSource::Parameter(value.into()), None)
                }
                _ => {
                    let expression = view.expression(argument)?;
                    if let Some(name) = expression.direct_field() {
                        (ColumnSource::Field(name.into()), None)
                    } else {
                        let value_type = expression.result_type(|_| None);
                        (
                            ColumnSource::Formula {
                                text: argument.into(),
                                expression,
                            },
                            value_type,
                        )
                    }
                }
            };
            Ok(ViewColumn {
                id: format!("c{}", index + 1),
                label,
                source,
                value_type,
            })
        })
        .collect::<Result<Vec<_>, Diagnostic>>()?;
    let mut moves = Vec::new();
    for binding in sections(view.children, view.line.depth + 1)? {
        binding.alone()?;
        let key = binding.key.strip_prefix("move ").ok_or_else(|| {
            binding
                .site
                .error("Use move <lane> for a board destination")
        })?;
        let key = match key {
            "yes" => Value::Bool(true),
            "no" => Value::Bool(false),
            "empty" => Value::Empty,
            text if text.starts_with('"') => Value::Text(lines::unquote(text, binding.site)?),
            _ => {
                return Err(binding
                    .site
                    .error("Show a quoted choice code, yes, no or empty"));
            }
        };
        if moves.iter().any(|binding: &BoardMove| binding.key == key) {
            return Err(binding.site.error("Bind a board destination once"));
        }
        let parts = binding.line.parts(binding.value)?;
        let [(operation, site), rest @ ..] = parts.as_slice() else {
            return Err(binding
                .site
                .error("Name an item operation for the board destination"));
        };
        let name = operation
            .rsplit_once('.')
            .map_or(*operation, |(_, name)| name);
        lines::operation_name(name, *site)?;
        let input = match rest {
            [] => None,
            [(clause, site)] if clause.starts_with("input ") => {
                let input = &clause[6..];
                lines::field_name(input, site.after("input "))?;
                Some(input.into())
            }
            _ => {
                return Err(binding
                    .site
                    .error("Use at most one input binding for a board destination"));
            }
        };
        moves.push(BoardMove {
            key,
            operation: (*operation).into(),
            input,
            site: binding.site,
        });
    }
    if !moves.is_empty()
        && !matches!(
            columns.as_slice(),
            [ViewColumn {
                source: ColumnSource::Field(_),
                ..
            }]
        )
    {
        return Err(view
            .site
            .error("Board moves require a single choice or yes/no field"));
    }
    Ok(CollectionView {
        id: format!("{}-1", view.key.replace(' ', "-")),
        kind: view.key.into(),
        columns,
        moves,
        site: view.site,
    })
}
