//! Shared field schemas for declaration and action projection.

use calternal_format::{self as format, Field, FieldType};
use serde_json::{Value, json};

use super::qualified_kind;

pub(super) fn value_type(owner: &str, field: Option<&FieldType>) -> Value {
    use FieldType::*;
    let Some(field) = field else {
        return json!({"type":"dynamic"});
    };
    let name = match field {
        Text => "text",
        LongText => "long text",
        Bool => "yes/no",
        Number(units) => return json!({"type":"number","units":units}),
        Money(currency) => return json!({"type":"money","currency":currency}),
        Date => "date",
        Time => "time",
        When => "when",
        Duration => "duration",
        Choice(choices) => {
            let options: Vec<_> = choices
                .iter()
                .map(|choice| json!({"value":choice.value,"label":choice.label}))
                .collect();
            return json!({"type":"choice","options":options});
        }
        Tags => "tags",
        Url => "url",
        Link(target) => {
            let kind = target.strip_suffix(" records");
            let target = kind.unwrap_or(target);
            let target = (target != "any").then(|| qualified_kind(owner, target));
            return json!({"type":"link","targetKind":target,"record":kind.is_some()});
        }
        Person => "person",
        Repeat => "repeat",
        Place => "place",
        File => "file",
        Colour => "colour",
        Data => "data",
        List(item) => return json!({"type":"list","element":value_type(owner, Some(item))}),
        Records(fields) => {
            let fields: Vec<_> = fields.iter().map(|(name, ty)| {
                json!({"id":name,"label":name,"valueType":value_type(owner, Some(ty))})
            }).collect();
            return json!({"type":"records","fields":fields});
        }
        Anchor => "record anchor",
    };
    json!({"type":name})
}

pub(super) fn field(owner: &str, id: &str, field: &Field, result: Option<&FieldType>) -> Value {
    let default = field.default.as_ref().and_then(|expression| {
        if let Some(value) = expression.literal() {
            Some(json!({"type":"literal","value":super::super::wire::encode(result, value)}))
        } else {
            expression
                .clock_default()
                .map(|source| json!({"type":"context","source":source}))
        }
    });
    json!({
        "id":id,
        "label":id,
        "valueType":value_type(owner, result),
        "required":field.required,
        "clearable":!field.required && field.field_type.is_some(),
        "computed":field.expression.is_some(),
        "default":default,
        "badge":field.is_badge(),
        "mark":field.mark,
        "prefill":field.prefill.as_ref().map(|field| json!({"type":"field","id":field})),
    })
}

pub(super) fn fields<'a>(
    owner: &str,
    fields: &'a std::collections::BTreeMap<String, Field>,
    visible: impl Fn(&str) -> bool,
) -> Vec<Value> {
    format::ordered_fields(fields)
        .filter(|(_, field)| type_visible(field.field_type.as_ref(), &visible))
        .map(|(id, entry)| field(owner, id, entry, entry.result_type()))
        .collect()
}

pub(super) fn type_visible(field: Option<&FieldType>, visible: &impl Fn(&str) -> bool) -> bool {
    match field {
        Some(FieldType::Link(target)) => {
            let target = target.strip_suffix(" records").unwrap_or(target);
            target == "any" || visible(target)
        }
        Some(FieldType::List(inner)) => type_visible(Some(inner), visible),
        Some(FieldType::Records(fields)) => fields
            .values()
            .all(|field| type_visible(Some(field), visible)),
        _ => true,
    }
}
