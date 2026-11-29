//! Ordered view data, aggregate values and stable typed grouping keys.

use calternal_format::{self as format, Collection, FieldType, Value as F};
use calternal_types::Result;
use serde_json::{Value, json};

use super::Budget;
use crate::declarations::wire;

pub(super) fn group_id(key: &F) -> String {
    let tagged = wire::tagged(key).to_string();
    format!("group-{}", blake3::hash(tagged.as_bytes()).to_hex())
}

pub(super) fn groups(
    kind: &format::Kind,
    collection: &Collection,
    groups: &[format::QueryGroup],
    budget: &mut Budget,
) -> Result<Value> {
    let mut output = Vec::new();
    for group in groups {
        budget.format("key", &group.key)?;
        let key = wire::tagged(&group.key);
        let label = match (&group.key, collection.group_type.as_ref()) {
            (F::Empty, _) => "Empty".into(),
            (F::Bool(false), _) => "No".into(),
            (F::Bool(true), _) => "Yes".into(),
            (F::Text(value), Some(FieldType::Choice(options))) => options
                .iter()
                .find(|option| option.value == *value)
                .map_or_else(|| value.clone(), |option| option.label.clone()),
            _ => key["value"]
                .as_str()
                .map_or_else(|| key["value"].to_string(), str::to_owned),
        };
        let totals = totals(kind, collection, &group.totals, None, budget)?;
        let value = json!({"id":group_id(&group.key),"key":key,"label":label,"count":group.matched,"totals":totals});
        budget.json("group", &value)?;
        output.push(value);
    }
    Ok(Value::Array(output))
}

pub(super) fn totals(
    kind: &format::Kind,
    collection: &Collection,
    direct: &[F],
    named: Option<(
        &format::Fields,
        &std::collections::BTreeMap<String, format::Diagnostic>,
    )>,
    budget: &mut Budget,
) -> Result<Value> {
    let mut output = Vec::new();
    for entry in &collection.total_order {
        use format::TotalEntry;
        let value = match entry {
            TotalEntry::Aggregate(index) => {
                let total = &collection.totals[*index];
                let value = &direct[*index];
                let count_schema = FieldType::Number(Vec::new());
                let schema = if total.function == "count" {
                    Some(&count_schema)
                } else {
                    total
                        .field
                        .as_ref()
                        .and_then(|name| {
                            collection
                                .fields
                                .get(name)
                                .or_else(|| kind.fields.get(name))
                        })
                        .and_then(format::Field::result_type)
                };
                json!({"id":format!("total-{}", index + 1),"type":"aggregate","function":total.function,
                    "field":total.field,"value":wire::encode(schema, value)})
            }
            TotalEntry::Named(name) => {
                let Some((values, errors)) = named else {
                    continue;
                };
                let value = &values[name];
                let error = errors.get(name).map(ToString::to_string);
                let field = &collection.named_totals[name];
                json!({"id":name,"type":"named","value":wire::encode(field.result_type(), value),"error":error})
            }
        };
        budget.json("total", &value)?;
        output.push(value);
    }
    Ok(Value::Array(output))
}

pub(super) fn cells(
    collection: &Collection,
    data: &std::collections::BTreeMap<String, format::Fields>,
    budget: &mut Budget,
) -> Result<Value> {
    let mut views = serde_json::Map::new();
    for view in &collection.compiled_views {
        let Some(values) = data.get(&view.id) else {
            continue;
        };
        let mut row = serde_json::Map::new();
        for column in &view.columns {
            if let Some(value) = values.get(&column.id) {
                let value = wire::encode(column.value_type.as_ref(), value);
                budget.json(&column.id, &value)?;
                row.insert(column.id.clone(), value);
            }
        }
        views.insert(view.id.clone(), Value::Object(row));
    }
    Ok(Value::Object(views))
}
