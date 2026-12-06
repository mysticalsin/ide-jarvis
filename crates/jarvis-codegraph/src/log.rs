//! Append-only log of overlap decisions.
//!
//! `seq` is strictly increasing per card and starts at 1. A second event with
//! the same id, or a `seq` that does not move forward, is rejected and the
//! stored events stay as they were. There is no update and no delete.

use serde::{Deserialize, Serialize};

/// One decision. `seq` orders events for a single card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CodeEvent {
    pub id: String,
    pub seq: u64,
    pub ts_ms: i64,
    pub org_id: String,
    pub project_id: String,
    pub card_id: String,
    pub kind: CodeKind,
}

/// What the decision was. Payloads are the projection's inputs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum CodeKind {
    /// The spec's touched-paths section was read.
    SpecTouchedPathsRecorded {
        spec_ref: String,
        paths: Vec<String>,
    },
    /// File-level overlap against the other open cards.
    ///
    /// `graph_label` is `MOCK` in this scaffold. `overlap_per_ten_thousand`
    /// is `shared * 10_000 / expanded_len` for the card that is about to start.
    OverlapPredicted {
        graph_label: String,
        expanded_paths: Vec<String>,
        overlaps: Vec<OverlapPeer>,
        threshold_per_ten_thousand: u32,
        warned: bool,
    },
    /// This card now holds these paths and module prefixes.
    FilesClaimed {
        paths: Vec<String>,
        modules: Vec<String>,
    },
    /// A claimed path blocks this card until the holder finishes.
    ClaimWaiting {
        holders: Vec<String>,
        paths: Vec<String>,
        modules: Vec<String>,
    },
    /// This card runs after the holders, in holder order.
    ClaimSequenced {
        after: Vec<String>,
        paths: Vec<String>,
        modules: Vec<String>,
    },
    /// The card gave the paths and modules back.
    ClaimReleased {
        paths: Vec<String>,
        modules: Vec<String>,
    },
    /// The card left the open set and its holds were dropped.
    CardClosed { reason: String },
    /// FR-8.6 stub. Both diffs and the base are copied through. Nothing is merged.
    ConflictAssigned {
        path: String,
        base: String,
        ours: String,
        theirs: String,
        label: String,
        return_lane: String,
    },
}

/// One other card that shares expanded paths with the card about to start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OverlapPeer {
    pub card_id: String,
    pub shared_paths: Vec<String>,
    pub overlap_per_ten_thousand: u32,
}

/// Why an append did not change the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogError {
    EmptyId,
    DuplicateId {
        id: String,
    },
    OutOfOrder {
        card_id: String,
        seq: u64,
        last: u64,
    },
}

impl std::fmt::Display for LogError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LogError::EmptyId => write!(f, "event id is empty"),
            LogError::DuplicateId { id } => write!(f, "duplicate event id {id}"),
            LogError::OutOfOrder { card_id, seq, last } => write!(
                f,
                "out of order event for card_id {card_id} seq {seq} last {last}"
            ),
        }
    }
}

impl std::error::Error for LogError {}

/// The overlap log. Append and read only.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CodeLog {
    events: Vec<CodeEvent>,
}

impl CodeLog {
    pub fn append(&mut self, event: CodeEvent) -> Result<(), LogError> {
        if event.id.is_empty() {
            return Err(LogError::EmptyId);
        }
        if self.events.iter().any(|stored| stored.id == event.id) {
            return Err(LogError::DuplicateId { id: event.id });
        }
        let last = self
            .events
            .iter()
            .filter(|stored| stored.card_id == event.card_id)
            .map(|stored| stored.seq)
            .max()
            .unwrap_or(0);
        if event.seq == 0 || event.seq <= last {
            return Err(LogError::OutOfOrder {
                card_id: event.card_id,
                seq: event.seq,
                last,
            });
        }
        self.events.push(event);
        Ok(())
    }

    pub fn events(&self) -> &[CodeEvent] {
        &self.events
    }

    /// One JSON object per line. Replay of this text rebuilds the same events.
    pub fn to_jsonl(&self) -> String {
        let mut out = String::new();
        for event in &self.events {
            let line = serde_json::to_string(event).expect("event serializes");
            out.push_str(&line);
            out.push('\n');
        }
        out
    }

    /// Parse a JSONL log. A bad line returns `line N: ...` and no log.
    pub fn from_jsonl(input: &str) -> Result<Self, String> {
        let mut log = CodeLog::default();
        for (index, line) in input.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let event = serde_json::from_str::<CodeEvent>(line)
                .map_err(|err| format!("line {}: {err}", index + 1))?;
            log.append(event)
                .map_err(|err| format!("line {}: {err}", index + 1))?;
        }
        Ok(log)
    }

    pub fn replay(&self) -> crate::project::OverlapProjection {
        crate::project::replay(&self.events)
    }
}
