//! Static result schemas for presentation expressions.

use crate::{FieldType as T, Value};

use super::{Node, NodeKind, Op};

pub(super) fn infer(
    node: &Node,
    field: &impl Fn(&str) -> Option<T>,
    budget: &mut usize,
) -> Option<T> {
    *budget = budget.checked_sub(1)?;
    let boolean = || Some(T::Bool);
    let number = || Some(T::Number(Vec::new()));
    match &node.kind {
        NodeKind::Value(value) => literal(value, budget),
        NodeKind::Name(name) => field(name).or_else(|| match name.as_str() {
            "created" | "edited" | "at" => Some(T::Time),
            "id" | "kind" => Some(T::Text),
            _ => None,
        }),
        NodeKind::Member(base, name) if matches!(&base.kind, NodeKind::Name(scope) if scope == "this") => {
            field(name)
        }
        NodeKind::Unary(Op::Not, _) => boolean(),
        NodeKind::Unary(Op::Sub, value) => infer(value, field, budget),
        NodeKind::Binary(
            Op::Or | Op::And | Op::Eq | Op::Ne | Op::Lt | Op::Le | Op::Gt | Op::Ge | Op::In,
            _,
            _,
        ) => boolean(),
        NodeKind::Binary(op, left, right) => {
            let left = infer(left, field, budget)?;
            let right = infer(right, field, budget)?;
            match (&left, &right, op) {
                (T::Number(_), T::Number(_), _) => Some(left),
                (T::Date | T::Time | T::When, T::Duration, Op::Add | Op::Sub) => Some(left),
                (T::Date | T::Time | T::When, T::Date | T::Time | T::When, Op::Sub) => {
                    Some(T::Duration)
                }
                (T::Money(_), T::Number(_), Op::Mul | Op::Div) => Some(left),
                (T::Money(_), T::Money(_), Op::Add | Op::Sub) => merge(left, right),
                _ => None,
            }
        }
        NodeKind::List(items) => {
            let value = common(items, field, budget)?;
            Some(T::List(Box::new(value)))
        }
        NodeKind::Call(name, values) => match name.as_str() {
            "domain" => Some(T::Text),
            "today" | "date" => Some(T::Date),
            "now" => Some(T::Time),
            "count" | "streak" | "days" => number(),
            "round" => infer(values.first()?, field, budget),
            "if" => common(values.get(1..)?, field, budget),
            "first" | "last" | "min" | "max" | "sum" | "average" => {
                match common(values, field, budget)? {
                    T::List(element) => Some(*element),
                    scalar => Some(scalar),
                }
            }
            "next" => Some(T::When),
            _ => None,
        },
        _ => None,
    }
}

fn common(values: &[Node], field: &impl Fn(&str) -> Option<T>, budget: &mut usize) -> Option<T> {
    let mut values = values
        .iter()
        .filter(|node| !matches!(node.kind, NodeKind::Value(Value::Empty)));
    let first = infer(values.next()?, field, budget)?;
    values.try_fold(first, |result, node| {
        merge(result, infer(node, field, budget)?)
    })
}

fn merge(left: T, right: T) -> Option<T> {
    if left == right {
        return Some(left);
    }
    match (left, right) {
        (T::Date | T::Time | T::When, T::Date | T::Time | T::When) => Some(T::When),
        (T::Number(a), T::Number(b)) if a.is_empty() => Some(T::Number(b)),
        (T::Number(a), T::Number(b)) if b.is_empty() => Some(T::Number(a)),
        (T::Money(_), T::Money(_)) => Some(T::Money(None)),
        _ => None,
    }
}

fn literal(value: &Value, budget: &mut usize) -> Option<T> {
    *budget = budget.checked_sub(1)?;
    Some(match value {
        Value::Empty => return None,
        Value::Bool(_) => T::Bool,
        Value::Number(_) => T::Number(Vec::new()),
        Value::Money { currency, .. } => T::Money(Some(currency.clone())),
        Value::Text(_) => T::Text,
        Value::Date(_) => T::Date,
        Value::Time(_) => T::Time,
        Value::Duration { .. } => T::Duration,
        Value::List(items) => {
            let mut items = items.iter().filter(|item| **item != Value::Empty);
            let first = literal(items.next()?, budget)?;
            T::List(Box::new(items.try_fold(first, |result, value| {
                merge(result, literal(value, budget)?)
            })?))
        }
        Value::Map(_) => T::Data,
    })
}
