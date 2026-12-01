//! Collections, sidebar entries and slot/fill relationships.

use calternal_format::{Collection, ColumnSource, FieldType, Fill, FillBinding, Plugin, Source};
use calternal_types::Actor;
use serde_json::{Value, json};

use super::{available, kind_visible, qualified_kind, schema, shell_visible, unavailable};
use crate::space::Space;

pub(super) fn collection_visible(
    space: &Space,
    actor: &Actor,
    owner: &str,
    collection: &Collection,
) -> bool {
    collection.sources.iter().all(|source| match source {
        Source::Kind(kind) | Source::Records(kind) => kind_visible(space, actor, owner, kind),
        Source::Files | Source::CheckboxLines => actor.via.is_none(),
    })
}

pub(super) fn collection(
    space: &Space,
    actor: &Actor,
    owner: &str,
    collection: &Collection,
) -> Value {
    let sources: Vec<_> = collection
        .sources
        .iter()
        .map(|source| match source {
            Source::Kind(kind) => json!({"type":"kind","id":qualified_kind(owner, kind)}),
            Source::Records(kind) => json!({"type":"records","id":qualified_kind(owner, kind)}),
            Source::Files => json!({"type":"files"}),
            Source::CheckboxLines => json!({"type":"checkboxLines"}),
        })
        .collect();
    let source_kind = match collection.sources.as_slice() {
        [Source::Kind(reference)] => qualified_kind(owner, reference)
            .split_once('.')
            .and_then(|(owner, id)| space.plugins.get(owner)?.kinds.get(id)),
        _ => None,
    };
    let supported = matches!(collection.sources.as_slice(), [Source::Kind(_)])
        && collection.share_source != calternal_format::ShareSource::Shared;
    let views: Vec<_> = collection.compiled_views.iter().map(|view| {
        let columns: Vec<_> = view.columns.iter()
            .filter(|column| schema::type_visible(column.value_type.as_ref(), &|reference| kind_visible(space, actor, owner, reference)))
            .map(|column| {
                let source = match &column.source {
                    ColumnSource::Field(id) => json!({"type":"field","id":id}),
                    ColumnSource::Formula {text, ..} => json!({"type":"formula","expression":text}),
                    ColumnSource::Parameter(text) => json!({"type":"parameter","value":text}),
                };
                json!({"id":column.id,"label":column.label,"valueType":schema::value_type(owner, column.value_type.as_ref()),"source":source})
            }).collect();
        let supported = supported && match view.kind.as_str() {
            "list" | "table" | "compact" | "strip" => true,
            "board" => matches!(view.columns.as_slice(), [column] if
                matches!(column.value_type, Some(FieldType::Choice(_) | FieldType::Bool))),
            _ => false,
        };
        let availability = if supported { available() } else { unavailable("This collection view is unavailable.") };
        let mut node = json!({"id":view.id,"type":view.kind,"columns":columns,"availability":availability});
        if view.kind == "board" {
            node["lanes"] = json!(lanes(view, source_kind).iter().map(|lane| lane.project(None)).collect::<Vec<_>>());
        }
        node
    }).collect();
    let sort: Vec<_> = collection
        .sort
        .iter()
        .map(|sort| {
            json!({
                "field":sort.field,"direction":if sort.descending {"descending"} else {"ascending"}
            })
        })
        .collect();
    let totals: Vec<_> = collection
        .totals
        .iter()
        .map(|total| {
            json!({
                "function":total.function,"field":total.field
            })
        })
        .collect();
    json!({"id":collection_id(owner, &collection.id),"title":collection.title,"icon":collection.icon,
        "sources":sources,"sort":sort,"views":views,"grouping":collection.group.is_some().then(|| json!({"type":"formula"})),
        "totals":totals,"namedTotals":collection.named_total_ids().collect::<Vec<_>>(),
        "availability":if supported { available() } else { unavailable("This collection source is unavailable.") }})
}

/// One declaration-order lane. Its key and ID are shared by catalogue and row data.
pub(crate) struct Lane<'a> {
    /// ID scoped to the board view.
    pub(crate) id: String,
    /// Key evaluated using the board's declared field schema.
    pub(crate) key: calternal_format::Value,
    label: &'a str,
    binding: Option<&'a calternal_format::BoardMove>,
}

impl Lane<'_> {
    /// Project one lane with an optional count of matched rows.
    pub(crate) fn project(&self, count: Option<usize>) -> Value {
        let movement = self.binding.map(|binding| {
            json!({"operation":binding.operation,"input":binding.input.as_ref().map(|name| json!({
                "id":name,"value":super::super::as_json(&self.key)
            }))})
        });
        let mut node = json!({"id":self.id,"label":self.label,
            "key":super::super::as_json(&self.key),"move":movement});
        if let Some(count) = count {
            node["count"] = json!(count);
        }
        node
    }
}

/// Resolve all declared lanes, including a separate lane for an optional empty key.
pub(crate) fn lanes<'a>(
    view: &'a calternal_format::CollectionView,
    kind: Option<&calternal_format::Kind>,
) -> Vec<Lane<'a>> {
    use calternal_format::Value as FormatValue;
    let [column] = view.columns.as_slice() else {
        return Vec::new();
    };
    let ColumnSource::Field(field) = &column.source else {
        return Vec::new();
    };
    let mut keys = match column.value_type.as_ref() {
        Some(FieldType::Choice(choices)) => choices
            .iter()
            .map(|choice| {
                (
                    FormatValue::Text(choice.value.clone()),
                    choice.label.as_str(),
                )
            })
            .collect::<Vec<_>>(),
        Some(FieldType::Bool) => vec![
            (FormatValue::Bool(false), "No"),
            (FormatValue::Bool(true), "Yes"),
        ],
        _ => return Vec::new(),
    };
    if kind
        .and_then(|kind| kind.fields.get(field))
        .is_none_or(|field| !field.required)
    {
        keys.push((FormatValue::Empty, "Empty"));
    }
    keys.into_iter()
        .enumerate()
        .map(|(index, (key, label))| {
            let binding = view.moves.iter().find(|binding| binding.key == key);
            Lane {
                id: format!("lane-{}", index + 1),
                key,
                label,
                binding,
            }
        })
        .collect()
}

pub(super) fn plugin_surfaces(
    space: &Space,
    actor: &Actor,
    plugin: &Plugin,
) -> (Vec<Value>, Vec<Value>, Vec<Value>) {
    let owner = &plugin.manifest.id;
    let sidebars = plugin.sidebars.values().map(|sidebar| {
        let entries: Vec<_> = sidebar.entries.iter().filter_map(|entry| {
            let Some((id, target_owner)) = &entry.collection_ref else {
                if !entry.folders.is_empty() && actor.via.is_none() {
                    return Some(json!({"type":"folders","paths":entry.folders,
                        "availability":unavailable("This host cannot populate folder entries.")}));
                }
                return entry.title.as_ref().map(|title| json!({"type":"section","title":title}));
            };
            let target_owner = target_owner.as_deref().unwrap_or(owner);
            let target = space.plugins.get(target_owner)?.collections.get(id)?;
            if !collection_visible(space, actor, target_owner, target) {
                return None;
            }
            if let Some(binding) = &entry.dynamic {
                if !kind_visible(space, actor, owner, &binding.kind) {
                    return None;
                }
                return Some(json!({"type":"dynamic","collection":collection_id(target_owner, id),
                    "source":{"type":if binding.tags {"tags"} else {"kind"},"kind":qualified_kind(owner, &binding.kind)},
                    "binding":{"field":binding.link,"under":binding.under,"filtered":binding.condition.is_some()},
                    "availability":unavailable("This host cannot populate generated sidebar entries.")}));
            }
            Some(json!({"type":"collection","id":collection_id(target_owner, id),
                "title":entry.title.as_deref().unwrap_or(&target.title),
                "icon":entry.icon.as_ref().or(target.icon.as_ref())}))
        }).collect();
        json!({"id":format!("{owner}:sidebars/{}", sidebar.id),"title":sidebar.title,"entries":entries})
    }).collect();
    let slots = plugin
        .manifest
        .ordered_slots()
        .filter_map(|(name, slot)| {
            if slot
                .target_kind
                .as_ref()
                .is_some_and(|kind| !kind_visible(space, actor, owner, kind))
            {
                return None;
            }
            let id = format!("{owner}:{name}");
            let fillers: Vec<_> = space
                .plugins
                .values()
                .flat_map(|provider| {
                    provider.manifest.fills().filter_map(|entry| {
                        if entry.place != id {
                            return None;
                        }
                        fill_node(space, actor, provider, entry)
                    })
                })
                .collect();
            let composer = slot.composer.as_ref().map(|binding| {
                json!({
                    "text":binding.text,"draft":binding.draft,"quote":binding.quote,
                    "picker":binding.picker.as_ref().map(|picker| format!("{owner}:{picker}")),
                    "kind":slot.target_kind,"operation":slot.resolved_operation,
                })
            });
            let recommended = slot.recommended.as_ref().filter(|recommended| {
                fillers
                    .iter()
                    .any(|filler| filler["plugin"].as_str() == Some(recommended.as_str()))
            });
            Some(json!({
                "id":id,"cardinality":if slot.multiple {"many"} else {"single"},
                "pickedBy":if slot.picked_by_space {"space"} else {"person"},
                "label":slot.label,"recommended":recommended,
                "inputOperation":slot.resolved_operation,"composer":composer,"fillers":fillers,
            }))
        })
        .collect();
    let fills = plugin
        .manifest
        .fills()
        .filter_map(|fill| fill_node(space, actor, plugin, fill))
        .collect();
    (sidebars, slots, fills)
}

fn fill_node(space: &Space, actor: &Actor, plugin: &Plugin, fill: &Fill) -> Option<Value> {
    let owner = &plugin.manifest.id;
    if !shell_visible(actor, owner) {
        return None;
    }
    if let Some((slot_owner, slot_id)) = &fill.slot {
        let slot = space.plugins.get(slot_owner)?.manifest.slots.get(slot_id)?;
        if slot
            .target_kind
            .as_ref()
            .is_some_and(|kind| !kind_visible(space, actor, slot_owner, kind))
        {
            return None;
        }
    }
    let (target, availability) = match &fill.binding {
        FillBinding::Operation(_) => {
            let available = if space.code.contains_key(owner) {
                available()
            } else {
                unavailable("The filler has no installed code.")
            };
            (
                json!({"type":"operation","id":fill.operation_id.as_ref()?}),
                available,
            )
        }
        FillBinding::Frame(path) => (
            json!({"type":"frame","path":path}),
            unavailable("This host cannot open plugin frames."),
        ),
        FillBinding::Collection(id) => {
            let collection = plugin.collections.get(id)?;
            if !collection_visible(space, actor, owner, collection) {
                return None;
            }
            (
                json!({"type":"collection","id":collection_id(owner, id)}),
                available(),
            )
        }
        FillBinding::Receive { media, .. } => (
            json!({"type":"receive","operation":fill.operation_id.as_ref()?,"media":media}),
            unavailable("This host cannot receive shared inputs."),
        ),
    };
    Some(json!({"slot":fill.place,"plugin":owner,
        "label":fill.label.as_deref().unwrap_or(&plugin.manifest.name),"target":target,"availability":availability}))
}

fn collection_id(owner: &str, id: &str) -> String {
    format!("{owner}:collections/{id}")
}
