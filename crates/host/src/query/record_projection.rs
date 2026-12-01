//! Shared record-window projection for detail, collections and live updates.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};

use calternal_format::{FieldType, OperationForm, PageEntry};
use calternal_types::{Actor, Result};
use serde_json::{Value, json};

use super::Budget;
use crate::{
    declarations::{Kind, wire},
    records::{self, Record},
    space::{Row, Space},
};

const MAX_LINKED_PREVIEWS: usize = 32;
const MAX_LINKED_RECORD_BYTES: usize = 256 * 1024;

pub(super) struct Projection<'a> {
    space: &'a Space,
    actor: &'a Actor,
    paths: Option<HashMap<&'a str, &'a Row>>,
    previews: HashMap<(String, String), Value>,
}

impl<'a> Projection<'a> {
    pub(super) fn new(space: &'a Space, actor: &'a Actor) -> Self {
        Self {
            space,
            actor,
            paths: None,
            previews: HashMap::new(),
        }
    }

    pub(super) fn records(
        &mut self,
        row: &Row,
        bytes: &[u8],
        ledger: &[Record],
        kind: &Kind<'_>,
        budget: &mut Budget,
    ) -> Result<Vec<Value>> {
        let mut views = self.space.record_views(&row.head, bytes, ledger, kind)?;
        let sections: Vec<_> = kind
            .compiled_page
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| {
                let PageEntry::Records(section) = entry else {
                    return None;
                };
                if section.from.is_some() {
                    return None;
                }
                let field = section.quote.as_deref()?;
                let FieldType::Link(target) = kind.records.get(field)?.field_type.as_ref()? else {
                    return None;
                };
                let target = target.strip_suffix(" records")?;
                let owner = kind.id.split_once('.')?.0;
                Some((
                    format!("section-{}", index + 1),
                    field,
                    if target == "any" || target.contains('.') {
                        target.into()
                    } else {
                        format!("{owner}.{target}")
                    },
                ))
            })
            .collect();
        let caller = self.actor.account.to_string();
        let may_write = self.space.permits(self.actor, kind.id, true).is_ok();
        let now = calternal_types::now_ms();
        let ledger: BTreeMap<_, _> = ledger
            .iter()
            .map(|record| (record.anchor.as_str(), record))
            .collect();
        let mut local = BTreeMap::new();
        for view in &mut views {
            budget.json("writer", &view["writer"])?;
            if let Some(tools) = view.get("tools") {
                budget.json("tools", tools)?;
            }
            let anchor = view["anchor"].as_str().unwrap_or_default().to_owned();
            if view["writer"]["type"] == "outside" {
                let identity = format!("{}:{anchor}", row.head.id);
                let id = blake3::keyed_hash(&self.space.key, identity.as_bytes());
                view["type"] = json!("outside");
                view["displayId"] = json!(id.to_hex().as_str());
                continue;
            }
            let link = records::link(&row.head.path, &anchor);
            let excerpt = view["body"].as_str().and_then(excerpt);
            let author = self.author(&view["writer"]);
            let mut actions = serde_json::Map::new();
            if let Some(record) = ledger.get(anchor.as_str())
                && may_write
            {
                actions.insert(
                    format!("{}.remove record", kind.id),
                    json!({"allowed":record.author == caller}),
                );
                if kind.operations.get("change record").is_some_and(|op| {
                    matches!(op.form, OperationForm::ChangeRecord { .. }) && op.condition.is_none()
                }) {
                    let allowed = records::can_edit(kind, self.actor, record, now).is_ok()
                        && !self.space.has_refusals(
                            kind.compiled,
                            kind.id.split_once('.').unwrap().0,
                            "change record",
                        );
                    actions.insert(
                        format!("{}.change record", kind.id),
                        json!({"allowed":allowed}),
                    );
                }
            }
            view["type"] = json!("verified");
            view["item"] = json!(row.head.id);
            view["canonicalLink"] = json!(link);
            view["excerpt"] = json!(excerpt);
            view["displayAuthor"] = json!(author);
            view["applicability"] = Value::Object(actions);
            if !sections.is_empty() {
                local.insert(link, preview(view));
            }
            for key in ["canonicalLink", "excerpt", "displayAuthor", "applicability"] {
                budget.json(key, &view[key])?;
            }
        }
        for view in views.iter_mut().filter(|view| view["type"] == "verified") {
            let mut fields = Cow::Borrowed(view["fields"].as_object().expect("verified fields"));
            // The old browser wrote a bare anchor. Recover its link from this
            // item's verified window, including when the target has been removed.
            for (_, field, target) in &sections {
                if let Some(anchor) = fields.get(*field).and_then(Value::as_str)
                    && records::valid_anchor(anchor)
                {
                    let link = records::link(&row.head.path, anchor);
                    let value =
                        if (target == "any" || target == kind.id) && local.contains_key(&link) {
                            Value::String(link)
                        } else {
                            Value::Null
                        };
                    fields.to_mut().insert((*field).to_owned(), value);
                }
            }
            let values = wire::project_fields(&kind.records, &fields)?;
            let previews = sections
                .iter()
                .map(|(section, field, target)| {
                    let result = values.get(*field).and_then(Value::as_str).map_or_else(
                        unavailable,
                        |link| {
                            if let Some((path, anchor)) = records::split_link(link)
                                && row.head.path == path
                            {
                                if (target == "any" || target == kind.id)
                                    && let Some(preview) = local.get(link)
                                {
                                    // The old browser indexes record quotes by anchor.
                                    view["fields"][*field] = json!(anchor);
                                    return preview.clone();
                                }
                                return unavailable();
                            }
                            self.preview(link, target, budget)
                        },
                    );
                    (section.clone(), result)
                })
                .collect();
            let previews = Value::Object(previews);
            view["values"] = Value::Object(values);
            budget.json("values", &view["values"])?;
            budget.json("quotePreviews", &previews)?;
            view["quotePreviews"] = previews;
        }
        Ok(views)
    }

    fn author(&self, writer: &Value) -> Option<String> {
        writer["plugin"]
            .as_str()
            .and_then(|plugin| self.space.plugins.get(plugin))
            .map(|plugin| plugin.manifest.name.clone())
            .or_else(|| {
                writer["name"]
                    .as_str()
                    .or_else(|| writer["starter"]["name"].as_str())
                    .map(str::to_owned)
            })
    }

    fn preview(&mut self, link: &str, target: &str, budget: &mut Budget) -> Value {
        if matches!(self.actor.via, Some(calternal_types::Via::Run { .. })) {
            return unavailable();
        }
        let key = (link.to_owned(), target.to_owned());
        if let Some(known) = self.previews.get(&key) {
            return known.clone();
        }
        if self.previews.len() >= MAX_LINKED_PREVIEWS {
            return unavailable();
        }
        let result = self.load(link, target, budget).unwrap_or_else(unavailable);
        self.previews.insert(key, result.clone());
        result
    }

    fn load(&mut self, link: &str, target: &str, budget: &mut Budget) -> Option<Value> {
        let (path, anchor) = records::split_link(link)?;
        let paths = self.paths.get_or_insert_with(|| {
            self.space
                .rows
                .values()
                .map(|row| (row.head.path.as_str(), row))
                .collect()
        });
        let row = paths.get(path.as_ref())?;
        if (target != "any" && row.head.kind != target)
            || records::link(&row.head.path, anchor) != link
        {
            return None;
        }
        self.space.permits(self.actor, &row.head.kind, false).ok()?;
        let kind = self.space.kind(&row.head.kind).ok()?;
        budget
            .bytes(
                row.head
                    .prefix
                    .saturating_add(MAX_LINKED_RECORD_BYTES as u64),
            )
            .ok()?;
        let record = self
            .space
            .linked_record(&row.head, &kind, anchor, MAX_LINKED_RECORD_BYTES)
            .ok()?;
        let author = self.space.person_name(&record.author);
        let excerpt = excerpt(&record.body)?;
        Some(json!({"status":"available","link":link,"author":author,"excerpt":excerpt}))
    }
}

fn excerpt(body: &str) -> Option<String> {
    let mut text = String::new();
    for word in body.split_whitespace() {
        if !text.is_empty() {
            text.push(' ');
        }
        for character in word.chars().filter(|character| !character.is_control()) {
            if text.len() + character.len_utf8() > 240 {
                return Some(text.trim_end().to_owned());
            }
            text.push(character);
        }
    }
    (!text.is_empty()).then_some(text)
}

fn preview(view: &Value) -> Value {
    if view["excerpt"].is_null() {
        return unavailable();
    }
    json!({"status":"available","link":view["canonicalLink"],
        "author":view["displayAuthor"],"excerpt":view["excerpt"]})
}

fn unavailable() -> Value {
    json!({"status":"unavailable"})
}
