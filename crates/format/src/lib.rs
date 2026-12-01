//! In-memory parsing and evaluation for Calternal plugin definitions and items.
#![deny(missing_docs)]
#![forbid(unsafe_code)]

mod dates;
mod definition;
mod expr;
mod field;
mod item;
mod lines;
mod note_lines;
mod operation;
mod outbound;
mod period;
mod query;
mod repeat;
mod value;

pub use definition::{
    AgentRule, AgentRules, BoardMove, ChangeRight, CheckboxMapping, Collection, CollectionView,
    ColumnSource, ComposerBindings, DavComponent, DavMapping, DavProperty, Directive, Editability,
    Extension, ExtensionPage, Fill, FillBinding, InstallOptions, ItemForm, Kind, KindExtension,
    KindSelector, LineClaim, LineForm, Manifest, PageEntry, Plugin, PluginFile, ProfileNavigation,
    Program, ReadAudience, RecordSection, Refusal, RefusalCall, RefusalMatch, Rights, RowEntry,
    RowRole, ShareSource, Sidebar, SidebarDynamic, SidebarEntry, SidebarExtension, Slot, Sort,
    Source, Total, TotalEntry, ViewColumn, evaluate_refusals, parse_agent_rules, parse_plugin,
    parse_profile_navigation, same_program_update_surface,
};
pub use expr::{
    EvalContext, Expression, QueryRowContext, Row, evaluate, evaluate_bounded, parse_expression,
};
pub use field::{Choice, Field, FieldType, ordered as ordered_fields};
pub use item::{Item, Record, parse_item, parse_records, write_item};
pub use note_lines::{LineItem, NoteLine, scan_note_lines};
pub use operation::{
    Assignment, Change, Operation, OperationForm, OperationInput, apply_operation, check_item,
    operation_conditions, operation_conditions_bounded,
};
pub use outbound::outbound_dns_name;
pub use period::{KindRows, Period, PeriodSnapshot, evaluate_period_field};
pub use query::{
    CalendarOccurrence, CalendarSeries, Page, QueryGroup, QueryResult, QueryRow, evaluate_query,
    evaluate_query_bounded, evaluate_query_matching, expand_calendar_window,
};
pub use repeat::{
    Occurrence, OccurrenceOverride, RepeatRule, expand_repeat, next_occurrence, parse_repeat,
};
pub use value::{Decimal, Fields, InvalidDecimal, Value};

/// A plain-language refusal with a position in the source text.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Diagnostic {
    /// Plugin-relative path when the input came from a plugin folder.
    pub path: Option<String>,
    /// One-based physical line.
    pub line: usize,
    /// One-based column measured in Unicode scalar values.
    pub column: usize,
    /// Plain-language explanation of the refusal.
    pub message: String,
}

impl Diagnostic {
    fn at(line: usize, column: usize, message: impl Into<String>) -> Self {
        Self {
            path: None,
            line,
            column,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(path) = &self.path {
            write!(f, "{path}:")?;
        }
        write!(f, "{}:{}: {}", self.line, self.column, self.message)
    }
}

impl std::error::Error for Diagnostic {}
