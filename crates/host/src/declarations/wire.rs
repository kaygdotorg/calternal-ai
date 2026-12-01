//! Revision 11 codecs for checked schemas and exact values.

use calternal_format::{Field, FieldType, Value as FormatValue};
use calternal_types::{AccountId, Error, Result};
use serde_json::{Value, json};

use super::{Fields, as_format, as_json, invalid};

pub(crate) fn decode(schema: &FieldType, wire: &Value) -> Result<FormatValue> {
    use FieldType as T;
    if wire.is_null() {
        return Ok(FormatValue::Empty);
    }
    let invalid_value = || Error::invalid_input("Field value has the wrong type.");
    let value = match schema {
        T::Number(_) => match wire {
            Value::String(raw) if decimal(raw) => as_format(wire)?,
            // Existing browser and plugin calls send a JSON number.
            Value::Number(_) => as_format(wire)?,
            _ => return Err(invalid_value()),
        },
        T::Bool if wire.is_boolean() => as_format(wire)?,
        T::Person if wire.as_str().is_some_and(|id| AccountId::parse(id).is_ok()) => {
            as_format(wire)?
        }
        T::Place => {
            let place = wire.as_object().ok_or_else(invalid_value)?;
            let coordinates = ["lat", "lon"].into_iter().map(|name| {
                let value = place.get(name).ok_or_else(invalid_value)?;
                Ok((name.to_owned(), decode(&T::Number(Vec::new()), value)?))
            });
            let mut values = coordinates.collect::<Result<calternal_format::Fields>>()?;
            if let Some(name) = place.get("name") {
                values.insert("name".into(), decode(&T::Text, name)?);
            }
            FormatValue::Map(values)
        }
        T::List(item) => {
            let values = wire.as_array().ok_or_else(invalid_value)?;
            return Ok(FormatValue::List(
                values
                    .iter()
                    .map(|value| {
                        if value.is_null() {
                            Err(invalid_value())
                        } else {
                            decode(item, value)
                        }
                    })
                    .collect::<Result<_>>()?,
            ));
        }
        T::Records(fields) => {
            let values = wire.as_array().ok_or_else(invalid_value)?;
            return Ok(FormatValue::List(
                values
                    .iter()
                    .map(|value| {
                        let values = value.as_object().ok_or_else(invalid_value)?;
                        let values = values
                            .iter()
                            .map(|(id, value)| {
                                Ok((
                                    id.clone(),
                                    decode(fields.get(id).ok_or_else(invalid_value)?, value)?,
                                ))
                            })
                            .collect::<Result<_>>()?;
                        Ok(FormatValue::Map(values))
                    })
                    .collect::<Result<_>>()?,
            ));
        }
        T::Tags if wire.is_array() => as_format(wire)?,
        T::Data if wire.is_object() => as_format(wire)?,
        T::Money(_)
            if wire
                .as_str()
                .and_then(|raw| raw.split_once(' '))
                .is_some_and(|(amount, _)| decimal(amount)) =>
        {
            as_format(wire)?
        }
        T::Text
        | T::LongText
        | T::Date
        | T::Time
        | T::When
        | T::Duration
        | T::Choice(_)
        | T::Url
        | T::Link(_)
        | T::Repeat
        | T::File
        | T::Colour
        | T::Anchor
            if wire.is_string() =>
        {
            as_format(wire)?
        }
        _ => return Err(invalid_value()),
    };
    schema.coerce_value(&value).map_err(invalid)
}

pub(crate) fn encode(schema: Option<&FieldType>, value: &FormatValue) -> Value {
    use FormatValue as F;
    let Some(schema) = schema else {
        return tagged(value);
    };
    match (schema, value) {
        (_, F::Empty) => Value::Null,
        (_, F::Number(number)) => Value::String(number.to_string()),
        (_, F::Duration { months: 0, seconds }) => Value::String(format!("{seconds}s")),
        (_, F::Duration { months, seconds: 0 }) => Value::String(format!("{months}mo")),
        (_, F::Duration { months, seconds }) => Value::String(format!("P{months}MT{seconds}S")),
        (FieldType::List(item), F::List(values)) => Value::Array(
            values
                .iter()
                .map(|value| encode(Some(item), value))
                .collect(),
        ),
        (FieldType::Records(fields), F::List(records)) => Value::Array(
            records
                .iter()
                .filter_map(|value| {
                    let F::Map(values) = value else { return None };
                    Some(Value::Object(
                        values
                            .iter()
                            .filter_map(|(id, value)| {
                                Some((id.clone(), encode(Some(fields.get(id)?), value)))
                            })
                            .collect(),
                    ))
                })
                .collect(),
        ),
        (FieldType::Place, F::Map(values)) => Value::Object(
            values
                .iter()
                .map(|(id, value)| {
                    let value = match value {
                        F::Number(number) => Value::String(number.to_string()),
                        _ => as_json(value),
                    };
                    (id.clone(), value)
                })
                .collect(),
        ),
        _ => as_json(value),
    }
}

pub(crate) fn tagged(value: &FormatValue) -> Value {
    use FormatValue as F;
    let (kind, encoded) = match value {
        F::Empty => ("empty", Value::Null),
        F::Bool(_) => ("yes/no", as_json(value)),
        F::Text(_) => ("text", as_json(value)),
        F::Date(_) => ("date", as_json(value)),
        F::Time(_) => ("time", as_json(value)),
        F::Number(_) => (
            "number",
            encode(Some(&FieldType::Number(Vec::new())), value),
        ),
        F::Money { .. } => ("money", as_json(value)),
        F::Duration { .. } => ("duration", encode(Some(&FieldType::Duration), value)),
        F::List(values) => ("list", Value::Array(values.iter().map(tagged).collect())),
        F::Map(values) => (
            "map",
            Value::Object(
                values
                    .iter()
                    .map(|(id, value)| (id.clone(), tagged(value)))
                    .collect(),
            ),
        ),
    };
    json!({"type":kind,"value":encoded})
}

pub(crate) fn project_fields(
    schema: &std::collections::BTreeMap<String, Field>,
    stored: &Fields,
) -> Result<Fields> {
    stored
        .iter()
        .filter_map(|(id, value)| {
            let field = schema.get(id)?;
            let kind = field.result_type();
            Some(as_format(value).and_then(|value| {
                let value = match kind {
                    Some(kind) => kind.coerce_value(&value).map_err(invalid)?,
                    None => value,
                };
                Ok((id.clone(), encode(kind, &value)))
            }))
        })
        .collect()
}

fn decimal(raw: &str) -> bool {
    let raw = raw.strip_prefix('-').unwrap_or(raw);
    let (whole, fraction) = raw
        .split_once('.')
        .map_or((raw, None), |(a, b)| (a, Some(b)));
    let digits = |value: &str| !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit());
    digits(whole) && fraction.is_none_or(digits)
}
