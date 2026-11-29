//! Resolve field and action contributions for an authorized kind.
use super::{Fields, Kind, accepts, as_fields, field_default};
use crate::space::Space;
use calternal_format::{self as format, Extension, Field, KindExtension, Manifest, OperationForm};
use calternal_types::{Actor, Error, Result};

pub(crate) struct Binding<'a> {
    pub(crate) manifest: &'a Manifest,
    pub(crate) extension: &'a KindExtension,
}

impl Binding<'_> {
    pub(crate) fn name(&self, local: &str) -> String {
        format!("{}.{local}", self.manifest.id)
    }

    pub(crate) fn field(&self, key: &str) -> Option<&Field> {
        let name = key
            .strip_prefix(self.manifest.id.as_str())?
            .strip_prefix('.')?;
        self.extension.fields.get(name)
    }
}

impl Space {
    pub(crate) fn extensions<'a>(
        &'a self,
        actor: &'a Actor,
        qualified: &'a str,
        kind: &'a format::Kind,
    ) -> impl Iterator<Item = Binding<'a>> {
        let owner = qualified.split_once('.').expect("qualified kind").0;
        let caller = actor.via.as_ref().map(|_| crate::identity(actor).0);
        self.plugins
            .values()
            .filter(move |plugin| {
                plugin.manifest.id != owner
                    && caller.is_none_or(|caller| caller == plugin.manifest.id)
            })
            .flat_map(move |plugin| {
                plugin
                    .manifest
                    .extensions
                    .iter()
                    .filter_map(move |part| match part {
                        Extension::Kind(extension) if extension.target.matches(owner, kind) => {
                            Some(Binding {
                                manifest: &plugin.manifest,
                                extension,
                            })
                        }
                        _ => None,
                    })
            })
    }

    pub(crate) fn extension_operation<'a>(
        &'a self,
        actor: &'a Actor,
        kind: &'a Kind<'_>,
        name: &str,
    ) -> Option<(Binding<'a>, String)> {
        let (provider, operation) = name.split_once('.')?;
        self.extensions(actor, kind.id, kind.compiled)
            .find(|binding| {
                binding.manifest.id == provider
                    && binding.extension.operations.contains_key(operation)
            })
            .map(|binding| (binding, operation.to_owned()))
    }
}

pub(crate) fn check_change(
    bindings: &[Binding<'_>],
    fields: &Fields,
    has_base: bool,
) -> Result<()> {
    for (key, value) in fields.iter().filter(|(key, _)| key.contains('.')) {
        let field = bindings
            .iter()
            .find_map(|binding| binding.field(key))
            .ok_or_else(|| Error::forbidden("The added field is undeclared or unavailable."))?;
        if value.is_null() {
            if field.required {
                return Err(Error::invalid_input(
                    "A required added field cannot be cleared.",
                ));
            }
        } else if !field
            .field_type
            .as_ref()
            .is_some_and(|ty| accepts(ty, value))
        {
            return Err(Error::invalid_input("The added field has the wrong type."));
        }
    }
    if !has_base
        && bindings.iter().any(|binding| {
            binding
                .extension
                .together
                .iter()
                .flatten()
                .any(|key| fields.contains_key(&binding.name(key)))
        })
    {
        return Err(Error::conflict(
            "Reload the item and supply its version to change grouped fields.",
        ));
    }
    Ok(())
}

pub(crate) fn apply(fields: &Fields, stored: &mut Fields) {
    for (key, value) in fields.iter().filter(|(key, _)| key.contains('.')) {
        if value.is_null() {
            stored.remove(key);
        } else {
            stored.insert(key.clone(), value.clone());
        }
    }
}

pub(crate) fn values(binding: &Binding<'_>, stored: &Fields) -> Result<format::Fields> {
    let mut selected = Fields::new();
    for (name, field) in &binding.extension.fields {
        if field.field_type.is_none() {
            continue;
        }
        let key = binding.name(name);
        if let Some(value) = stored.get(&key) {
            selected.insert(key, value.clone());
        } else if let Some(value) = field_default(field)? {
            selected.insert(key, value);
        }
    }
    as_fields(&selected)
}

pub(crate) fn write_fields(
    space: &Space,
    actor: &Actor,
    kind: &Kind<'_>,
    fields: &Fields,
    has_base: bool,
) -> Result<()> {
    if !fields.keys().any(|key| key.contains('.')) {
        return Ok(());
    }
    if actor.via.is_none() && !kind.outside() {
        return Err(Error::forbidden(
            "Use an added operation to write this field.",
        ));
    }
    let bindings = space
        .extensions(actor, kind.id, kind.compiled)
        .collect::<Vec<_>>();
    check_change(&bindings, fields, has_base)
}

pub(super) fn admit(plugin: &format::Plugin) -> Result<()> {
    for part in &plugin.manifest.extensions {
        let Extension::Kind(extension) = part else {
            return Err(Error::forbidden(
                "This host cannot apply sidebar extensions.",
            ));
        };
        for field in extension.fields.values() {
            super::admission::check_field(field)?;
        }
        for operation in extension.operations.values() {
            match &operation.form {
                OperationForm::Set(sets) => {
                    if sets
                        .iter()
                        .filter_map(|set| set.value.as_ref())
                        .any(format::Expression::requires_query_lookups)
                    {
                        return Err(Error::forbidden(
                            "An added assignment cannot query other items.",
                        ));
                    }
                }
                OperationForm::Code => {
                    let format::KindSelector::Named { plugin, kind } = &extension.target else {
                        return Err(Error::forbidden("A coded extension needs a named kind."));
                    };
                    if !operation.inputs.get("item").is_some_and(|field| {
                        field.required
                            && matches!(&field.field_type, Some(format::FieldType::Link(link))
                            if *link == format!("{plugin}.{kind}"))
                    }) {
                        return Err(Error::forbidden(
                            "A coded extension needs a required item input for its target kind.",
                        ));
                    }
                }
                OperationForm::Open(filter) if !filter.requires_query_lookups() => {}
                _ => {
                    return Err(Error::forbidden(
                        "This host cannot open an extension filter.",
                    ));
                }
            }
            if operation
                .condition
                .as_ref()
                .is_some_and(format::Expression::requires_query_lookups)
            {
                return Err(Error::forbidden(
                    "An added action condition cannot query other items.",
                ));
            }
        }
    }
    Ok(())
}

pub(super) fn kind_place(fill: &format::Fill) -> Option<&str> {
    let (target, position) = fill.place.strip_prefix("kind [")?.split_once("] ")?;
    matches!(position, "panel" | "page end" | "list").then_some(target)
}
