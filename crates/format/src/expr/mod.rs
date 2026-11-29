//! Bounded formulas and conditions.

pub(crate) mod eval;
pub(crate) mod functions;
pub(crate) mod math;
pub(crate) mod parse;
mod result_type;

pub use eval::{EvalContext, QueryRowContext, Row, evaluate, evaluate_bounded};
pub use parse::parse_expression;

use crate::{Diagnostic, Value, lines::Site};

/// A compiled formula, reusable across items and queries.
#[derive(Clone, Debug)]
pub struct Expression {
    pub(crate) root: Node,
}

impl Expression {
    /// Return the proven result schema for a presentation expression, where static.
    pub fn result_type(
        &self,
        field: impl Fn(&str) -> Option<crate::FieldType>,
    ) -> Option<crate::FieldType> {
        result_type::infer(&self.root, &field, &mut 4_096)
    }

    pub(crate) fn direct_field(&self) -> Option<&str> {
        match &self.root.kind {
            NodeKind::Name(name) => Some(name),
            NodeKind::Member(base, name) if matches!(&base.kind, NodeKind::Name(scope) if scope == "this") => {
                Some(name)
            }
            _ => None,
        }
    }

    /// Return whether the formula can be evaluated with only stored or
    /// computed row fields and a clock. The caller supplies the available
    /// field names and must also check every computed formula it evaluates.
    pub fn uses_only_row_and_clock(&self, field: impl Fn(&str) -> bool) -> bool {
        fn local(node: &Node, field: &impl Fn(&str) -> bool) -> bool {
            match &node.kind {
                NodeKind::Value(_) => true,
                NodeKind::Name(name) => {
                    !matches!(
                        name.as_str(),
                        "this" | "item" | "open item" | "records" | "state" | "settings" | "period"
                    ) && field(name)
                }
                NodeKind::Member(base, name) => {
                    matches!(&base.kind,
                    NodeKind::Name(scope) if scope == "this")
                        && field(name)
                }
                NodeKind::Call(name, args) => {
                    !matches!(
                        name.as_str(),
                        "from" | "all" | "previous" | "links to" | "records after"
                    ) && args.iter().all(|arg| local(arg, field))
                }
                NodeKind::List(values) => values.iter().all(|value| local(value, field)),
                NodeKind::Unary(_, value) => local(value, field),
                NodeKind::Binary(_, left, right) => local(left, field) && local(right, field),
            }
        }
        local(&self.root, &field)
    }

    /// Whether evaluation asks the host for cross-row lookups, historical
    /// snapshots, settings or a selected item. A local-row host can refuse
    /// these formulas during installation before they project empty values.
    pub fn requires_query_lookups(&self) -> bool {
        fn external(node: &Node) -> bool {
            match &node.kind {
                NodeKind::Name(name) => matches!(name.as_str(), "settings" | "open item" | "item"),
                NodeKind::Call(name, args) => {
                    matches!(name.as_str(), "from" | "all" | "previous" | "links to")
                        || args.iter().any(external)
                }
                NodeKind::Member(base, _) | NodeKind::Unary(_, base) => external(base),
                NodeKind::List(values) => values.iter().any(external),
                NodeKind::Binary(_, left, right) => external(left) || external(right),
                NodeKind::Value(_) => false,
            }
        }
        external(&self.root)
    }

    /// Return the contextual default name for the built-in clock expressions.
    pub fn clock_default(&self) -> Option<&str> {
        match &self.root.kind {
            NodeKind::Call(name, args)
                if args.is_empty() && matches!(name.as_str(), "today" | "now") =>
            {
                Some(name)
            }
            _ => None,
        }
    }

    /// Borrow the value when the expression is a single literal. No evaluation
    /// or context lookup is performed.
    pub fn literal(&self) -> Option<&Value> {
        match &self.root.kind {
            NodeKind::Value(value) => Some(value),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Node {
    pub kind: NodeKind,
    pub site: Site,
}

#[derive(Clone, Debug)]
pub(crate) enum NodeKind {
    Value(Value),
    Name(String),
    Member(Box<Node>, String),
    Call(String, Vec<Node>),
    List(Vec<Node>),
    Unary(Op, Box<Node>),
    Binary(Op, Box<Node>, Box<Node>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Op {
    Or,
    And,
    Not,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    In,
    Add,
    Sub,
    Mul,
    Div,
}

pub(crate) fn formula_scope(
    expression: &Expression,
    per: bool,
    totals: bool,
) -> Result<(), Diagnostic> {
    walk(&expression.root, &mut |node| {
        let invalid = |message| Err(node.site.error(message));
        match &node.kind {
            NodeKind::Call(name, _) if name == "all" && !totals => {
                invalid("Use all() only in a named total")
            }
            NodeKind::Call(name, _) if name == "previous" && !per => {
                invalid("Use previous() only in a per-period formula")
            }
            NodeKind::Name(name) if name == "period" && !per => {
                invalid("Use period only in a per-period formula")
            }
            _ => Ok(()),
        }
    })
}

pub(crate) fn walk(
    node: &Node,
    check: &mut impl FnMut(&Node) -> Result<(), Diagnostic>,
) -> Result<(), Diagnostic> {
    check(node)?;
    match &node.kind {
        NodeKind::Call(_, nodes) | NodeKind::List(nodes) => {
            for node in nodes {
                walk(node, check)?;
            }
        }
        NodeKind::Binary(_, a, b) => {
            walk(a, check)?;
            walk(b, check)?;
        }
        NodeKind::Member(base, _) | NodeKind::Unary(_, base) => walk(base, check)?,
        NodeKind::Name(_) | NodeKind::Value(_) => {}
    }
    Ok(())
}
