//! Serialize authorized format nodes for revision 11 clients.

mod schema;
mod surfaces;

use calternal_format::{self as format, PageEntry, RowRole};
use calternal_types::Actor;
use serde_json::{Value, json};

use crate::space::Space;

pub(super) fn project(space: &Space, actor: &Actor) -> Value {
    let plugins: Vec<_> = space.plugins.values().filter_map(|plugin| {
        let owner = &plugin.manifest.id;
        let shell = shell_visible(actor, owner);
        let kinds: Vec<_> = plugin.kinds.values()
            .filter(|kind| kind_visible(space, actor, owner, &kind.id))
            .map(|kind| project_kind(space, actor, owner, kind))
            .collect();
        let collections: Vec<_> = plugin.collections.values()
            .filter(|collection| surfaces::collection_visible(space, actor, owner, collection))
            .map(|collection| surfaces::collection(space, actor, owner, collection))
            .collect();
        if !shell && kinds.is_empty() && collections.is_empty() {
            return None;
        }
        let (sidebars, slots, fills) = if shell {
            surfaces::plugin_surfaces(space, actor, plugin)
        } else {
            (Vec::new(), Vec::new(), Vec::new())
        };
        Some(json!({
            "id":owner,"name":plugin.manifest.name,"icon":plugin.manifest.icon,
            "kinds":kinds,"collections":collections,"sidebars":sidebars,"slots":slots,"fills":fills
        }))
    }).collect();
    json!({"space":{"id":space.id},"plugins":plugins})
}

fn project_kind(space: &Space, actor: &Actor, owner: &str, kind: &format::Kind) -> Value {
    let visible = |reference: &str| kind_visible(space, actor, owner, reference);
    let field_visible = |name: &str| {
        kind.fields
            .get(name)
            .is_none_or(|field| schema::type_visible(field.field_type.as_ref(), &visible))
    };
    let id = qualified_kind(owner, &kind.id);
    let row: Vec<_> = kind.row.iter().filter(|entry| field_visible(&entry.field)).map(|entry| {
        let role = match entry.role {
            RowRole::Title => "title",
            RowRole::Subtitle => "subtitle",
            RowRole::Leading => "leading",
            RowRole::Time => "time",
            RowRole::Badge => "badge",
            RowRole::Extra => "extra",
        };
        json!({"role":role,"field":entry.field,"valueType":schema::value_type(owner, entry.value_type.as_ref())})
    }).collect();
    let page: Vec<_> = kind.compiled_page.iter().filter_map(|entry| {
        Some(match entry {
            PageEntry::Body => json!({"type":"body"}),
            PageEntry::Properties => json!({"type":"properties","fields":format::ordered_fields(&kind.fields)
                .map(|(name, _)| name).filter(|name| field_visible(name)).collect::<Vec<_>>()}),
            PageEntry::Field(name) if field_visible(name) => json!({"type":"field","field":name}),
            PageEntry::Field(_) => return None,
            PageEntry::Image => json!({"type":"image","availability":unavailable("This host cannot supply an item image.")}),
            PageEntry::Preview => json!({"type":"preview","availability":unavailable("This host cannot supply an item preview.")}),
            PageEntry::Web(name) if field_visible(name) => json!({"type":"web","field":name,"availability":unavailable("This host cannot open an item web view.")}),
            PageEntry::Web(_) => return None,
            PageEntry::Records(section) => {
                let (source_owner, source, from) = match &section.from {
                    None => (owner, kind, None),
                    Some((reference, field)) => {
                        let qualified = qualified_kind(owner, reference);
                        let (source_owner, id) = qualified.split_once('.')?;
                        if !kind_visible(space, actor, source_owner, id) {
                            return None;
                        }
                        let source = space.plugins.get(source_owner)?.kinds.get(id)?;
                        let from = json!({"kind":qualified,"field":field});
                        // Use the owner stored on the resolved plugin.
                        (space.plugins.get(source_owner)?.manifest.id.as_str(), source, Some(from))
                    }
                };
                let record_field_visible = |name: &str| source.records.get(name).is_some_and(|field| {
                    schema::type_visible(field.field_type.as_ref(), &|reference| kind_visible(space, actor, source_owner, reference))
                });
                let fields: Vec<_> = section.fields.iter().filter(|name| record_field_visible(name)).collect();
                let quote = section.quote.as_ref().filter(|name| record_field_visible(name));
                json!({"type":"records","fields":fields,"from":from,"quote":quote,
                    "availability":if section.from.is_none() { available() } else {
                        unavailable("This host cannot collect records from other items.")
                    }})
            }
        })
    }).collect();
    let operation_visible = |operation: &format::Operation| {
        shell_visible(actor, owner)
            && operation
                .inputs
                .values()
                .all(|input| schema::type_visible(input.field_type.as_ref(), &visible))
    };
    let operations: Vec<_> = kind
        .ordered_operations()
        .filter(|operation| operation_visible(operation))
        .map(|operation| operation_node(space, owner, &id, operation))
        .chain(
            kind.implicit_operations()
                .filter(|_| shell_visible(actor, owner))
                .map(|operation| operation_node(space, owner, &id, &operation)),
        )
        .collect();
    json!({
        "id":id,"name":kind.name,"fields":schema::fields(owner, &kind.fields, visible),
        "records":schema::fields(owner, &kind.records, visible),"state":schema::fields(owner, &kind.state, visible),
        "row":row,"page":page,"protected":kind.protected.iter().filter(|name| field_visible(name)).collect::<Vec<_>>(),
        "search":kind.search.iter().filter(|name| field_visible(name)).collect::<Vec<_>>(),
        "readPosition":kind.read_position,"operations":operations
    })
}

fn operation_node(space: &Space, owner: &str, kind: &str, operation: &format::Operation) -> Value {
    let available = if operation.is_coded() && !space.code.contains_key(owner) {
        unavailable("The operation has no installed code.")
    } else {
        available()
    };
    let inputs: Vec<_> = operation
        .ordered_inputs()
        .map(|(id, entry)| schema::field(owner, id, entry, entry.field_type.as_ref()))
        .collect();
    json!({
        "id":format!("{kind}.{}", operation.name),"label":operation.label.as_deref().unwrap_or(&operation.name),
        "icon":operation.icon,"placements":operation.placements,"inputs":inputs,"availability":available
    })
}

fn qualified_kind(owner: &str, reference: &str) -> String {
    if reference.contains('.') {
        reference.into()
    } else {
        format!("{owner}.{reference}")
    }
}

fn kind_visible(space: &Space, actor: &Actor, owner: &str, reference: &str) -> bool {
    let reference = qualified_kind(owner, reference);
    let Some((owner, id)) = reference.split_once('.') else {
        return false;
    };
    space
        .plugins
        .get(owner)
        .and_then(|plugin| plugin.kinds.get(id))
        .is_some_and(|kind| {
            (!kind.hidden || actor.via.is_some() && crate::identity(actor).0 == owner)
                && space.permits(actor, &reference, false).is_ok()
        })
}

fn shell_visible(actor: &Actor, plugin: &str) -> bool {
    actor.via.is_none() || crate::identity(actor).0 == plugin
}

fn available() -> Value {
    json!({"status":"available"})
}

fn unavailable(reason: &str) -> Value {
    json!({"status":"unavailable","reason":reason})
}
