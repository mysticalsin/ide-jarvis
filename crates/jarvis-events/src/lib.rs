//! Jarvis execution event contract.
//!
//! Every subsystem (agent runtime, terminals, git, QA, harness, voice) emits
//! `Envelope`s. The board, timeline, waterfall and replay are projections of
//! this one append-only stream. Nothing on screen is allowed to exist without
//! an event behind it.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Correlation identifiers carried by every event (see EVENT_CONTRACT.md).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Correlation {
    pub org_id: String,
    pub project_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mission_id: Option<String>,
    /// The board card (one task / ticket). Required: every event belongs to a card.
    pub card_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_run_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness_version: Option<String>,
}

/// One event. `seq` is strictly increasing per card; `ts_ms` is wall clock.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Envelope {
    pub id: String,
    pub seq: u64,
    pub ts_ms: i64,
    #[serde(flatten)]
    pub corr: Correlation,
    pub kind: EventKind,
}

/// Model family, used to enforce "the reviewer is not the author's family".
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ModelFamily {
    Anthropic,
    OpenAi,
    Google,
    OpenWeights,
    Other(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EventKind {
    /// A raw idea lands in the backlog (typed, spoken, or from Slack/GitHub).
    IdeaCaptured {
        title: String,
    },
    /// A spec (OpenSpec change or Spec Kit spec) was approved by a human.
    SpecApproved {
        spec_ref: String,
        size: TaskSize,
    },
    /// Planning finished; the card can be picked up by an agent.
    TaskReady,
    /// An agent started work in an isolated workspace.
    AgentStarted {
        family: ModelFamily,
        workspace: Workspace,
        branch: String,
    },
    /// The agent is blocked on a human: permission prompt, question, approval.
    AgentNeedsInput {
        reason: String,
    },
    /// The human answered; work resumes in the lane it left.
    AgentResumed,
    /// The agent says it is done. A claim only: gates decide what happens next.
    AgentFinished,
    /// A deterministic gate ran (lint, typecheck, tests, laws...). Evidence is a pointer.
    GateResult {
        gate: String,
        passed: bool,
        evidence: String,
    },
    /// Independent review verdict on an exact head SHA.
    ReviewVerdict {
        family: ModelFamily,
        passed: bool,
        head_sha: String,
    },
    /// QA ran the real app like a user.
    QaResult {
        passed: bool,
        evidence: String,
    },
    PrOpened {
        number: u64,
        url: String,
    },
    CiResult {
        passed: bool,
    },
    /// A human approved the merge (one-way door).
    MergeApproved {
        by: String,
    },
    Merged {
        sha: String,
    },
    Deployed {
        env: String,
    },
    LessonCaptured {
        lesson_id: String,
    },
    Blocked {
        reason: String,
    },
    Unblocked,
    Dropped {
        reason: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TaskSize {
    S,
    M,
    L,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Workspace {
    Worktree { path: String },
    Container { id: String },
    MicroVm { id: String },
    Remote { host: String },
}

/// JSON Schema (draft 2020-12) for [`Envelope`], generated from these Rust types.
///
/// `schema/events.schema.json` is this value, pretty-printed with a trailing
/// newline. Regenerate it with
/// `JARVIS_WRITE_SCHEMA=1 cargo test -p jarvis-events --test us_001_acceptance`.
pub fn events_json_schema() -> schemars::Schema {
    schemars::schema_for!(Envelope)
}

/// Parse a JSON Lines stream. Bad lines are reported with their line number,
/// never skipped silently.
pub fn parse_jsonl(input: &str) -> Result<Vec<Envelope>, String> {
    input
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty())
        .map(|(i, l)| {
            serde_json::from_str::<Envelope>(l).map_err(|e| format!("line {}: {}", i + 1, e))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_json() {
        let e = Envelope {
            id: "ev1".into(),
            seq: 1,
            ts_ms: 1_000,
            corr: Correlation {
                org_id: "o".into(),
                project_id: "p".into(),
                card_id: "c1".into(),
                ..Default::default()
            },
            kind: EventKind::AgentStarted {
                family: ModelFamily::Anthropic,
                workspace: Workspace::Worktree {
                    path: "/w/c1".into(),
                },
                branch: "jarvis/c1".into(),
            },
        };
        let s = serde_json::to_string(&e).unwrap();
        assert!(s.contains("\"type\":\"agent_started\""));
        assert_eq!(serde_json::from_str::<Envelope>(&s).unwrap(), e);
    }

    #[test]
    fn bad_line_is_reported_with_its_number() {
        let err = parse_jsonl("\n{not json}\n").unwrap_err();
        assert!(err.starts_with("line 2"), "{err}");
    }
}
