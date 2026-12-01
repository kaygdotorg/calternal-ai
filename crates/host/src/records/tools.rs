//! Bounded tool metadata kept in a signed Markdown record region.

use crate::internal;
use calternal_types::Result;
use serde::{Deserialize, Serialize};

const PREFIX: &str = "<!-- tool steps ";
const SUFFIX: &str = " -->";
const REPLY_BYTES: usize = 32 * 1024;
const STEP_BYTES: usize = 4 * 1024;

/// A normalized adapter step, with its offset in the reply's UTF-16 text.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) struct ToolStep {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) summary: String,
    pub(crate) state: ToolState,
    pub(crate) at: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) bytes: Option<u64>,
    pub(crate) result: String,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ToolState {
    Running,
    Done,
    Failed,
    Stopped,
}

/// Write the first steps that fit the per-step and per-reply encoded budgets.
/// JSON fits a structured list on one Markdown comment line. Escaping comment
/// terminators prevents provider strings from becoming Markdown or HTML.
pub(super) fn encode(out: &mut String, steps: &[ToolStep]) -> Result<()> {
    if steps.is_empty() {
        return Ok(());
    }
    let start = out.len();
    out.push_str(PREFIX);
    out.push('[');
    let mut comma = false;
    for step in steps {
        let data = serde_json::to_string(step)
            .map_err(internal)?
            .replace("-->", "--\\u003e")
            .replace("--!>", "--!\\u003e")
            .replace("<!--", "\\u003c!--");
        if data.len() > STEP_BYTES {
            continue;
        }
        if out.len() - start + usize::from(comma) + data.len() + SUFFIX.len() + 2 > REPLY_BYTES {
            break;
        }
        if comma {
            out.push(',');
        }
        out.push_str(&data);
        comma = true;
    }
    if comma {
        out.push(']');
        out.push_str(SUFFIX);
        out.push('\n');
    } else {
        out.truncate(start);
    }
    Ok(())
}

/// Place saved steps ahead of a changed body whose original offsets no longer apply.
pub(super) fn before_text(mut steps: Vec<ToolStep>) -> Vec<ToolStep> {
    for step in &mut steps {
        step.at = 0;
    }
    steps
}

/// Split the optional metadata after the declared fields and before the body.
pub(super) fn split(tail: &str) -> (Option<&str>, &str) {
    let Some((line, rest)) = tail.split_once('\n') else {
        return (None, tail);
    };
    match line
        .strip_prefix(PREFIX)
        .and_then(|raw| raw.strip_suffix(SUFFIX))
    {
        Some(raw) if line.len() < REPLY_BYTES => (Some(raw), rest),
        _ => (None, tail),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_fits_the_record_and_rejects_steps_over_budget() {
        let step = |id: usize, summary: String| ToolStep {
            id: id.to_string(),
            name: "Read".into(),
            summary,
            state: ToolState::Done,
            at: 2,
            bytes: Some(11),
            result: "<!-- finished --!> -->".into(),
        };
        let mut steps = vec![step(0, "x".repeat(STEP_BYTES))];
        steps.extend((1..=32).map(|id| step(id, "x".repeat(STEP_BYTES / 2))));
        let mut markdown = String::new();
        encode(&mut markdown, &steps).unwrap();
        assert!(markdown.len() <= REPLY_BYTES);
        assert_eq!(markdown.matches("-->").count(), 1);
        assert_eq!(markdown.matches("<!--").count(), 1);
        markdown.push_str("\nReply");
        let (stored, body) = split(&markdown);
        let stored: Vec<ToolStep> = serde_json::from_str(stored.unwrap()).unwrap();
        assert_eq!(body, "\nReply");
        assert_eq!(stored[0].id, "1");
        assert_eq!(stored[0].result, "<!-- finished --!> -->");
        assert!(!markdown.contains("--!>"));
        assert!(stored.len() < 32);
    }
}
