//! Fold tool events into one bounded step at its position in the reply.

use crate::records::{ToolState, ToolStep};
use calternal_core::ProviderEventKind;

const MAX_STEPS: usize = 32;
const MAX_ID: usize = 128;
const MAX_NAME: usize = 128;
const MAX_SUMMARY: usize = 512;
const MAX_DETAIL: usize = 512;
const MAX_JS_INTEGER: u64 = (1 << 53) - 1;

#[derive(Default)]
pub(super) struct Steps {
    steps: Vec<ToolStep>,
}

impl Steps {
    pub(super) fn observe(&mut self, event: ProviderEventKind, at: usize) {
        let (id, name, summary, bytes, result) = match event {
            ProviderEventKind::ToolStarted { id, name, summary } => (id, name, summary, None, None),
            ProviderEventKind::ToolOutput {
                id,
                name,
                summary,
                bytes,
            } => (id, name, summary, Some(bytes.min(MAX_JS_INTEGER)), None),
            ProviderEventKind::ToolFinished {
                id,
                name,
                summary,
                failed,
                detail,
            } => (id, name, summary, None, Some((failed, detail))),
            _ => return,
        };
        if id.is_empty() || id.len() > MAX_ID || name.is_empty() {
            return;
        }
        let step = match self.steps.iter().position(|step| step.id == id) {
            Some(index) if self.steps[index].state == ToolState::Running => &mut self.steps[index],
            Some(_) => return,
            None if self.steps.len() < MAX_STEPS => {
                self.steps.push(ToolStep {
                    id,
                    name: String::new(),
                    summary: String::new(),
                    state: ToolState::Running,
                    at,
                    bytes: None,
                    result: String::new(),
                });
                self.steps.last_mut().expect("step appended")
            }
            None => return,
        };
        step.name = bounded(name, MAX_NAME);
        step.summary = bounded(summary, MAX_SUMMARY);
        if bytes.is_some() {
            step.bytes = bytes;
        }
        if let Some((failed, detail)) = result {
            step.state = if failed {
                ToolState::Failed
            } else {
                ToolState::Done
            };
            step.result = bounded(detail, MAX_DETAIL);
        }
    }

    pub(super) fn finish(&mut self) -> Vec<ToolStep> {
        let mut steps = std::mem::take(&mut self.steps);
        for step in &mut steps {
            if step.state == ToolState::Running {
                step.state = ToolState::Stopped;
            }
        }
        steps
    }
}

fn bounded(mut value: String, limit: usize) -> String {
    value.truncate(value.floor_char_boundary(limit));
    // Keep metadata single-line and limit JSON expansion from control characters.
    value.retain(|ch| !ch.is_control());
    value
}
