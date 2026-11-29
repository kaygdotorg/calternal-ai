//! Ordered kind presentation and its schema bindings.

use std::collections::BTreeSet;

use super::{Kind, Section, list};
use crate::{
    Diagnostic, FieldType,
    lines::{self, Site},
};

/// Source type selected by a declared role on an item row.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RowRole {
    /// Primary text.
    Title,
    /// Secondary text.
    Subtitle,
    /// Person or image displayed next to the text.
    Leading,
    /// Civil date or time.
    Time,
    /// A declared numeric badge.
    Badge,
    /// An additional value.
    Extra,
}

/// One ordered row value and its source.
#[derive(Clone, Debug)]
pub struct RowEntry {
    /// Declared presentation role.
    pub role: RowRole,
    /// Field ID or built-in metadata source.
    pub field: String,
    /// Known schema when the field has a static result type.
    pub value_type: Option<FieldType>,
}

/// One checked component in a kind page.
#[derive(Clone, Debug)]
pub enum PageEntry {
    /// The Markdown body.
    Body,
    /// The kind's property panel.
    Properties,
    /// The selected record fields and their bindings.
    Records(RecordSection),
    /// One field placed on the page.
    Field(String),
    /// The item's image.
    Image,
    /// The item's preview.
    Preview,
    /// An isolated web source from this field.
    Web(String),
}

/// One record list, including where its records and quote links come from.
#[derive(Clone, Debug, Default)]
pub struct RecordSection {
    /// Selected field IDs in presentation order.
    pub fields: Vec<String>,
    /// The local or qualified source kind and its link field, if separate.
    pub from: Option<(String, String)>,
    /// Record-link field used for the quote preview.
    pub quote: Option<String>,
}

pub(super) fn row(kind: &Kind, entry: &Section<'_>) -> Result<Vec<RowEntry>, Diagnostic> {
    let mut seen = BTreeSet::new();
    entry.line.parts(entry.value)?.into_iter().map(|(part, site)| {
        use RowRole::*;
        let (mut role, name) = match part.split_once(' ') {
            Some(("title", name)) => (Title, name),
            Some(("subtitle", name)) => (Subtitle, name),
            Some(("leading", name)) => (Leading, name),
            Some(("time", name)) => (Time, name),
            _ => (Extra, part),
        };
        let field = kind.fields.get(name);
        let value_type = match name {
            "created" | "edited" => Some(FieldType::Time),
            "image" if role == Leading => Some(FieldType::File),
            _ => field.ok_or_else(|| site.error("Name a declared row field"))?
                .result_type(&kind.fields),
        };
        if role == Extra && field.is_some_and(crate::Field::is_badge) {
            role = Badge;
        }
        let valid = match role {
            Title | Subtitle => matches!(value_type, Some(FieldType::Text | FieldType::LongText)),
            Leading => matches!(value_type, Some(FieldType::Person | FieldType::File))
                || matches!(&value_type, Some(FieldType::List(inner)) if **inner == FieldType::Person),
            Time => matches!(value_type, Some(FieldType::Date | FieldType::Time | FieldType::When)),
            Badge | Extra => true,
        };
        if !valid {
            return Err(site.error("The field type does not match its row role"));
        }
        if role != Extra && !seen.insert(role as u8) {
            return Err(site.error("Declare each row role at most once"));
        }
        Ok(RowEntry {role, field: name.into(), value_type})
    }).collect()
}

pub(super) fn page(kind: &Kind, entry: Option<&Section<'_>>) -> Result<Vec<PageEntry>, Diagnostic> {
    let Some(entry) = entry else {
        if kind.hidden {
            return Ok(Vec::new());
        }
        return Ok(crate::ordered_fields(&kind.fields)
            .map(|(name, _)| PageEntry::Field(name.clone()))
            .chain([PageEntry::Body])
            .collect());
    };
    entry
        .line
        .parts(entry.value)?
        .into_iter()
        .map(|(part, site)| {
            let part = lines::unquote(part, site)?;
            Ok(match part.as_str() {
                "body" => PageEntry::Body,
                "properties" => PageEntry::Properties,
                "image" => PageEntry::Image,
                "preview" => PageEntry::Preview,
                "records" => PageEntry::Records(RecordSection::default()),
                value if inside(value, "records(").is_some() => {
                    let fields = inside(value, "records(").unwrap();
                    let section = records(fields, site.after("records("))?;
                    if section.from.is_none() {
                        verify_records(&section, kind, site)?;
                    }
                    PageEntry::Records(section)
                }
                value if inside(value, "web(").is_some() => {
                    let name = inside(value, "web(").unwrap();
                    if !kind.fields.contains_key(name) {
                        return Err(site.error("Name a declared field for the web source"));
                    }
                    PageEntry::Web(name.into())
                }
                name if kind.fields.contains_key(name) => PageEntry::Field(part),
                _ => return Err(site.error("Name a declared page field or section")),
            })
        })
        .collect()
}

pub(super) fn verify_records(
    section: &RecordSection,
    kind: &Kind,
    site: Site,
) -> Result<(), Diagnostic> {
    for field in &section.fields {
        if !kind.records.contains_key(field) {
            return Err(site.error(format!("Unknown record field {field}")));
        }
    }
    if let Some(quote) = &section.quote
        && !matches!(kind.records.get(quote).and_then(|field| field.field_type.as_ref()),
            Some(FieldType::Link(target)) if target.ends_with(" records"))
    {
        return Err(site.error("A record quote must name a record-link field"));
    }
    Ok(())
}

fn records(text: &str, site: Site) -> Result<RecordSection, Diagnostic> {
    let fields = list(text, site)?;
    let mut section = RecordSection::default();
    for (index, part) in fields.iter().enumerate() {
        if let Some(target) = inside(part, "from(").filter(|_| index == 0) {
            let (kind, field) = target
                .rsplit_once('.')
                .ok_or_else(|| site.error("Name the record source kind and link field"))?;
            lines::field_name(field, site)?;
            section.from = Some((kind.into(), field.into()));
        } else if let Some(quote) = part
            .strip_prefix("quote ")
            .filter(|_| index + 1 == fields.len())
        {
            lines::field_name(quote, site)?;
            section.quote = Some(quote.into());
        } else {
            lines::field_name(part, site)?;
            section.fields.push(part.clone());
        }
    }
    Ok(section)
}

fn inside<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    text.strip_prefix(prefix)?.strip_suffix(')')
}
