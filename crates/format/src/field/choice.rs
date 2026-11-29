use std::collections::BTreeSet;

use super::Choice;
use crate::{
    Diagnostic,
    lines::{self, Site},
};

pub(super) fn choices(text: &str, site: Site) -> Result<Vec<Choice>, Diagnostic> {
    let mut seen = BTreeSet::new();
    let mut start = 0;
    let mut quoted = false;
    let mut escaped = false;
    let mut label_at = None;
    let mut output = Vec::new();
    for (offset, ch) in text.char_indices().chain([(text.len(), '|')]) {
        match ch {
            _ if escaped => escaped = false,
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            ' ' if !quoted && text[offset..].starts_with(" as ") => {
                label_at.get_or_insert(offset);
            }
            '|' if !quoted => {
                let at = site.after(&text[..start]);
                let (raw, label) = match label_at.take() {
                    Some(index) => (&text[start..index], Some(text[index + 4..offset].trim())),
                    None => (&text[start..offset], None),
                };
                start = offset + 1;
                let value = lines::unquote(raw.trim(), at)?;
                if value.trim().is_empty() || !seen.insert(value.clone()) {
                    return Err(at.error("List distinct nonempty choice values"));
                }
                let label = match label {
                    Some(label) if label.starts_with('"') => {
                        crate::definition::text(label, at, 120, false)?
                    }
                    Some(_) => return Err(at.error("Put the choice label in double quotes")),
                    None => value.clone(),
                };
                if label.trim().is_empty() {
                    return Err(at.error("Supply a nonempty choice label"));
                }
                output.push(Choice { value, label });
            }
            _ => {}
        }
    }
    if quoted {
        return Err(site.error("Close the choice label or code"));
    }
    Ok(output)
}
