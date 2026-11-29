//! Navigation declared by a space profile.

use super::{Plugin, definition, format, list, located, required, sections};
use crate::{
    Diagnostic,
    lines::{self, Site},
};

/// Initial navigation from a space profile, with references checked against installed definitions.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ProfileNavigation {
    /// Plugin IDs for the app strip in the owner's declared order.
    pub strip: Vec<String>,
    /// Qualified sidebar ID for each entry into the space.
    pub sidebar: Option<String>,
    /// Qualified collection ID linked in the starting sidebar.
    pub collection: Option<String>,
}

/// Parse and resolve the navigation keys of an installed space profile.
/// Non-navigation policy is applied by the caller's profile installation path.
pub fn parse_profile_navigation(
    source: &str,
    installed: &[Plugin],
) -> Result<ProfileNavigation, Diagnostic> {
    navigation(source, installed).map_err(|error| located(error, ".calternal/space.md"))
}

fn navigation(source: &str, installed: &[Plugin]) -> Result<ProfileNavigation, Diagnostic> {
    let document = definition(source)?;
    let entries = sections(&document.header, 0)?;
    required(&entries, &["space profile", "format"])?;
    let plugin = |id: &str| installed.iter().find(|plugin| plugin.manifest.id == id);
    let mut navigation = ProfileNavigation::default();
    for entry in &entries {
        match entry.key {
            "space profile" => {
                entry.alone()?;
                lines::id(entry.value, entry.site)?;
            }
            "format" => {
                entry.alone()?;
                format(entry.value, entry.site)?;
            }
            "strip" => {
                entry.alone()?;
                for id in list(entry.value, entry.site)? {
                    lines::id(&id, entry.site)?;
                    if navigation.strip.contains(&id) || plugin(&id).is_none() {
                        return Err(entry.site.error("List each installed strip plugin once"));
                    }
                    navigation.strip.push(id);
                }
            }
            "open" => {
                entry.alone()?;
                let parts = entry.line.parts(entry.value)?;
                let [(sidebar, site), collection @ ..] = parts.as_slice() else {
                    return Err(entry.site.error("Name an initial sidebar"));
                };
                let (owner, id) = target(sidebar, ":sidebars/", *site)?;
                let sidebar = plugin(owner)
                    .and_then(|plugin| plugin.sidebars.get(id))
                    .ok_or_else(|| site.error("Name an installed initial sidebar"))?;
                navigation.sidebar = Some(format!("{owner}:sidebars/{id}"));
                match collection {
                    [] => {}
                    [(reference, site)] => {
                        let (target_owner, target_id) = target(reference, ":collections/", *site)?;
                        let available = plugin(target_owner)
                            .is_some_and(|plugin| plugin.collections.contains_key(target_id));
                        let linked = sidebar.entries.iter().any(|entry| {
                            entry.title.is_some()
                                && entry.collection_ref.as_ref().is_some_and(|(id, plugin)| {
                                    id == target_id
                                        && plugin.as_deref().unwrap_or(owner) == target_owner
                                })
                        });
                        if !available || !linked {
                            return Err(site.error("The initial collection must be a static entry in the initial sidebar"));
                        }
                        navigation.collection =
                            Some(format!("{target_owner}:collections/{target_id}"));
                    }
                    _ => return Err(site.error("Name at most one initial collection")),
                }
            }
            _ => {}
        }
    }
    Ok(navigation)
}

fn target<'a>(
    value: &'a str,
    separator: &str,
    site: Site,
) -> Result<(&'a str, &'a str), Diagnostic> {
    let (plugin, id) = value
        .split_once(separator)
        .ok_or_else(|| site.error("Use a qualified profile navigation target"))?;
    lines::id(plugin, site)?;
    lines::id(id, site.after(plugin).after(separator))?;
    Ok((plugin, id))
}
