use std::collections::BTreeMap;

use super::{Directive, definition, format, kind, list, matching_id, name, required, sections};
use crate::{
    Diagnostic, Expression, Field,
    lines::{self, Site},
};

/// A source declaration interpreted by the host before formula evaluation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Source {
    /// Items of the given local or qualified kind.
    Kind(String),
    /// Authorized records from items of the given kind.
    Records(String),
    /// Authorized files and folders.
    Files,
    /// Plain checkbox rows from authorized notes.
    CheckboxLines,
}

/// Controls which space contributes the collection's authorized source rows.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ShareSource {
    /// Include eligible local and shared items.
    #[default]
    LocalAndShared,
    /// Include eligible shared items only.
    Shared,
    /// Include local items only.
    Local,
}

/// A sort column, with manual order represented by the caller's row order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Sort {
    /// Field name, or manual to keep host-supplied relative order.
    pub field: String,
    /// Reverse the field's ordinary ascending order.
    pub descending: bool,
}

/// An aggregate over the collection's visible items.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Total {
    /// Count, sum, min, max or average.
    pub function: String,
    /// Field to aggregate. Count of all items has no field.
    pub field: Option<String>,
}

pub(super) mod bind;
mod view;
pub use view::{BoardMove, CollectionView, ColumnSource, ViewColumn};

/// Position of one aggregate or named formula in the declared totals block.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TotalEntry {
    /// Index into the collection's direct aggregates.
    Aggregate(usize),
    /// ID of a named result.
    Named(String),
}

/// A compiled collection declaration.
#[derive(Clone, Debug)]
pub struct Collection {
    /// The collection ID.
    pub id: String,
    /// The display title.
    pub title: String,
    /// Optional catalogue icon token for this collection.
    pub icon: Option<String>,
    /// Declared sources to authorize and load.
    pub sources: Vec<Source>,
    /// Whether to skip the source kind's default filter.
    pub ignoring_default: bool,
    /// Which eligible shared rows the host includes.
    pub share_source: ShareSource,
    /// The filter over each item.
    pub condition: Option<Expression>,
    /// Ordered sort precedence.
    pub sort: Vec<Sort>,
    /// Formula whose values form groups.
    pub group: Option<Expression>,
    /// Proven schema of each group key, where the expression has one.
    pub group_type: Option<crate::FieldType>,
    /// Aggregates over the overall list and each group.
    pub totals: Vec<Total>,
    /// Whole-kind header formulas keyed by their declared names.
    pub named_totals: BTreeMap<String, Field>,
    /// Named header totals in source order.
    pub total_order: Vec<TotalEntry>,
    /// Collection-local computed columns.
    pub fields: BTreeMap<String, Field>,
    /// Expand occurrences in a date window.
    pub expand_repeat: bool,
    /// Checked drop action, where the collection offers one.
    pub drop: Option<Directive>,
    /// Ordered view declarations, default first.
    /// Checked views in declaration order.
    pub compiled_views: Vec<CollectionView>,
    /// Hand-added items kept as Markdown lines.
    pub body: String,
    pub(crate) computed: Vec<String>,
    pub(crate) totals_computed: Vec<String>,
    pub(crate) site: Site,
}

impl Collection {
    /// Iterate named total IDs in their declared order.
    pub fn named_total_ids(&self) -> impl Iterator<Item = &str> {
        self.total_order.iter().filter_map(|entry| match entry {
            TotalEntry::Named(name) => Some(name.as_str()),
            TotalEntry::Aggregate(_) => None,
        })
    }
}

pub(super) fn parse(source: &str, id: &str) -> Result<Collection, Diagnostic> {
    let document = definition(source)?;
    let entries = sections(&document.header, 0)?;
    required(
        &entries,
        &["collection", "title", "format", "from", "views"],
    )?;
    let mut result = Collection {
        id: id.into(),
        title: String::new(),
        icon: None,
        sources: Vec::new(),
        ignoring_default: false,
        share_source: ShareSource::default(),
        condition: None,
        sort: Vec::new(),
        group: None,
        group_type: None,
        totals: Vec::new(),
        named_totals: BTreeMap::new(),
        total_order: Vec::new(),
        fields: BTreeMap::new(),
        expand_repeat: false,
        drop: None,
        compiled_views: Vec::new(),
        body: document.body.into(),
        computed: Vec::new(),
        totals_computed: Vec::new(),
        site: entries[0].site,
    };
    for entry in &entries {
        let key = entry.key;
        let value = entry.value;
        let site = entry.site;
        if !matches!(key, "fields" | "views" | "totals") {
            entry.alone()?
        }
        match key {
            "collection" => matching_id(entry, id)?,
            "title" => result.title = name(value, site)?,
            "format" => format(value, site)?,
            "icon" => result.icon = Some(super::icon(value, site)?),
            "from" => sources(value, site, &mut result)?,
            "where" => result.condition = Some(entry.expression(value)?),
            "group" => result.group = Some(entry.expression(value)?),
            "sort" => result.sort = sort(value, site)?,
            "expand" if value == "repeat" => result.expand_repeat = true,
            "expand" => return Err(site.error("Use expand: repeat")),
            "fields" => {
                entry.block()?;
                result.fields = kind::fields(entry.children, entry.line.depth + 1, key)?;
                if let Some(site) = result.fields.values().find_map(|field| field.badge) {
                    return Err(site.error("Declare the badge on a kind's row field"));
                }
                result.computed = kind::computed_order(&result.fields)?;
                super::formulas::bind_result_types(&mut result.fields, &result.computed);
                for field in result.fields.values_mut() {
                    field.viewer_dependent = field.expression.is_some();
                }
            }
            "drop" => {
                crate::operation::assignment(value, site)?;
                result.drop = Some(entry.directive()?);
            }
            "views" => {
                entry.block()?;
                for view in sections(entry.children, entry.line.depth + 1)? {
                    result.compiled_views.push(view::parse(&view)?);
                }
                if result.compiled_views.is_empty() {
                    return Err(site.error("Declare at least one collection view"));
                }
            }
            "totals" => {
                entry.block()?;
                for line in entry.children {
                    kind::flat(line, entry)?;
                    let value = line.content()?;
                    if let Some((name, formula, site)) = line.entry()? {
                        lines::field_name(name, line.site)?;
                        let field = crate::field::declaration(formula, site, line)?;
                        if field.expression.is_none() || field.mark || field.is_badge() {
                            return Err(
                                site.error("A named total takes a formula with an optional period")
                            );
                        }
                        super::formulas::formula_scope(
                            field.expression.as_ref().unwrap(),
                            field.period.is_some(),
                            true,
                        )?;
                        if result.named_totals.insert(name.into(), field).is_some() {
                            return Err(site.error("Name each collection total once"));
                        }
                        result.total_order.push(TotalEntry::Named(name.into()));
                        continue;
                    }
                    let (total, field) = if value == "count" {
                        (value, None)
                    } else if let Some((function, field)) =
                        value.strip_suffix(')').and_then(|v| v.split_once('('))
                    {
                        (function, Some(field.to_owned()))
                    } else {
                        return Err(line
                            .site
                            .error("Write a collection aggregate or a named total formula"));
                    };
                    if !matches!(total, "count" | "sum" | "min" | "max" | "average")
                        || field.as_ref().is_some_and(String::is_empty)
                    {
                        return Err(line
                            .site
                            .error("Write count, sum, min, max or average as a collection total"));
                    }
                    result
                        .total_order
                        .push(TotalEntry::Aggregate(result.totals.len()));
                    result.totals.push(Total {
                        function: total.into(),
                        field,
                    });
                }
            }
            _ => {
                return Err(entry
                    .line
                    .site
                    .error(format!("Unknown collection key {key}")));
            }
        }
    }
    for (index, line) in document.body.lines().enumerate() {
        if !line.trim().is_empty() && !(line.starts_with("- [") && line.contains("](")) {
            return Err(Site {
                line: document.body_site.line + index,
                column: 1,
            }
            .error("Write each hand-added item as a Markdown list link"));
        }
    }
    result.totals_computed = kind::computed_order(&result.named_totals)?;
    super::formulas::bind_result_types(&mut result.named_totals, &result.totals_computed);
    if result.sources != [Source::Files]
        && let Some(view) = result
            .compiled_views
            .iter()
            .find(|view| view.kind == "folders")
    {
        return Err(view.site.error("The folders view requires from: files"));
    }
    Ok(result)
}

fn sources(value: &str, site: Site, collection: &mut Collection) -> Result<(), Diagnostic> {
    for (part, site) in lines::parts(value, site)? {
        match part {
            "ignoring default" if !collection.ignoring_default => {
                collection.ignoring_default = true
            }
            "shared with me" | "ignoring shared"
                if collection.share_source == ShareSource::LocalAndShared =>
            {
                collection.share_source = if part == "shared with me" {
                    ShareSource::Shared
                } else {
                    ShareSource::Local
                };
            }
            "files" => collection.sources.push(Source::Files),
            "lines(checkbox)" => collection.sources.push(Source::CheckboxLines),
            _ => {
                let (name, is_record) = match part.strip_suffix(".records") {
                    Some(name) => (name, true),
                    None => (part, false),
                };
                let name = name
                    .strip_prefix('[')
                    .and_then(|name| name.strip_suffix(']'))
                    .unwrap_or(name);
                let mut ids = name.split('.');
                lines::id(ids.next().unwrap(), site)?;
                if let Some(kind) = ids.next() {
                    lines::kind_id(kind, site)?
                }
                if ids.next().is_some() {
                    return Err(site.error("Name a local or qualified kind as the source"));
                }
                collection.sources.push(if is_record {
                    Source::Records(name.into())
                } else {
                    Source::Kind(name.into())
                });
            }
        }
    }
    if collection.sources.is_empty() {
        return Err(site.error("Name at least one collection source"));
    }
    if collection.share_source != ShareSource::LocalAndShared
        && collection
            .sources
            .iter()
            .any(|source| !matches!(source, Source::Kind(_)))
    {
        return Err(site.error("Only kind item sources can include shared rows"));
    }
    Ok(())
}

pub(super) fn sort(value: &str, site: Site) -> Result<Vec<Sort>, Diagnostic> {
    let mut result = Vec::new();
    for field in list(value, site)? {
        let (field, descending) = field.strip_suffix(" desc").map_or_else(
            || (field.strip_suffix(" asc").unwrap_or(&field), false),
            |field| (field, true),
        );
        if field == "manual" && (!result.is_empty() || descending) {
            return Err(site.error("Use manual only as the first sort term"));
        }
        result.push(Sort {
            field: field.into(),
            descending,
        });
    }
    Ok(result)
}
