//! Bounded run output and exclusive offsets for replay.
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use calternal_machine::{
    protocol::ExitInfo,
    run_service::{RunEvent, RunEventKind},
};
use calternal_types::{Error, Result};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

const MAX_EVENTS: usize = 256;
const MAX_BYTES: usize = 1024 * 1024;

#[derive(Default)]
pub(super) struct Log(Mutex<Retained>);

#[derive(Default)]
struct Retained {
    events: VecDeque<Arc<RunEvent>>,
    bytes: usize,
    terminal: Option<(u64, Terminal)>,
}

#[derive(Debug, Serialize)]
pub(crate) struct Chunk {
    offset: u64,
    #[serde(flatten)]
    output: Output,
}

#[derive(Debug, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
enum Output {
    Data {
        stream: calternal_machine::protocol::Stream,
        bytes: String,
    },
    Exit {
        code: Option<i32>,
        signal: Option<i32>,
        error: Option<String>,
    },
}

#[derive(Clone, Debug, Serialize)]
struct Terminal {
    code: Option<i32>,
    signal: Option<i32>,
    replies: Replies,
    process_error: bool,
    #[serde(skip)]
    error: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
pub(super) struct Replies {
    pub(super) expected: bool,
    pub(super) stored: u64,
    pub(super) failed: u64,
}

#[derive(Debug, Serialize)]
pub(crate) struct Batch {
    run: Uuid,
    offset: u64,
    stopped: bool,
    terminal: Option<Terminal>,
    chunks: Vec<Chunk>,
}

impl Batch {
    pub(super) fn stored_exit(
        run: Uuid,
        offset: Option<u64>,
        outcome: super::recovery::Outcome,
    ) -> Self {
        let offset = offset.unwrap_or(0).saturating_add(1);
        let result = Terminal::new(outcome.exit, outcome.replies);
        Self {
            run,
            offset,
            stopped: true,
            chunks: vec![result.chunk(offset)],
            terminal: Some(result),
        }
    }

    pub(crate) fn offset(&self) -> u64 {
        self.offset
    }

    pub(crate) fn has_changes(&self) -> bool {
        self.stopped || !self.chunks.is_empty()
    }

    pub(crate) fn stopped(&self) -> bool {
        self.stopped
    }
}

impl Log {
    pub(super) fn publish(&self, event: RunEvent) {
        let mut retained = self.0.lock().expect("run log lock");
        let size = size(&event);
        while retained.events.len() >= MAX_EVENTS || retained.bytes + size > MAX_BYTES {
            let Some(old) = retained.events.pop_front() else {
                break;
            };
            retained.bytes -= self::size(&old);
        }
        retained.bytes += size;
        retained.events.push_back(Arc::new(event));
    }

    pub(super) fn finish(&self, offset: u64, exit: ExitInfo, replies: Replies) {
        self.0.lock().expect("run log lock").terminal =
            Some((offset, Terminal::new(exit, replies)));
    }

    pub(super) fn after(&self, run: Uuid, offset: Option<u64>) -> Result<Batch> {
        let retained = self.0.lock().map_err(crate::internal)?;
        let terminal = retained.terminal.clone();
        let last = terminal.as_ref().map_or_else(
            || retained.events.back().map_or(0, |event| event.sequence),
            |(offset, _)| *offset,
        );
        let first = retained
            .events
            .front()
            .map_or(last.max(1), |event| event.sequence);
        let offset = offset.unwrap_or(first - 1);
        if offset < first - 1 || offset > last {
            return Err(Error::conflict(
                "This run log offset is no longer available.",
            ));
        }
        let events = retained
            .events
            .iter()
            .filter(|event| event.sequence > offset)
            .cloned()
            .collect::<Vec<_>>();
        drop(retained);
        let mut chunks: Vec<_> = events
            .iter()
            .map(|event| Chunk {
                offset: event.sequence,
                output: match &event.event {
                    RunEventKind::Data { stream, bytes } => Output::Data {
                        stream: *stream,
                        bytes: STANDARD.encode(bytes),
                    },
                    RunEventKind::Exit(_) => unreachable!("exit belongs to the terminal result"),
                },
            })
            .collect();
        if let Some((terminal_offset, result)) = &terminal
            && *terminal_offset > offset
        {
            chunks.push(result.chunk(*terminal_offset));
        }
        Ok(Batch {
            run,
            offset: last,
            stopped: terminal.is_some(),
            terminal: terminal.map(|(_, result)| result),
            chunks,
        })
    }
}

fn size(event: &RunEvent) -> usize {
    match &event.event {
        RunEventKind::Data { bytes, .. } => bytes.len(),
        RunEventKind::Exit(_) => 64,
    }
}

impl Terminal {
    fn new(exit: ExitInfo, replies: Replies) -> Self {
        Self {
            code: exit.code,
            signal: exit.signal,
            process_error: exit.error.is_some(),
            replies,
            error: exit.error,
        }
    }

    fn chunk(&self, offset: u64) -> Chunk {
        Chunk {
            offset,
            output: Output::Exit {
                code: self.code,
                signal: self.signal,
                error: self.error.clone(),
            },
        }
    }
}
