//! Jarvis execution event contract.
//!
//! Every subsystem (agent runtime, terminals, git, QA, harness, voice) emits
//! `Envelope`s. The board, timeline, waterfall and replay are projections of
//! this one append-only stream. Nothing on screen is allowed to exist without
//! an event behind it.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Process environment variable that turns cost and token collection on.
///
/// The value `1` is on. Unset, empty, and every other value leave collection off.
pub const COST_TELEMETRY_ENV: &str = "JARVIS_COST_TELEMETRY";

/// The only usage label this scaffold records. A cost chip must show this word.
pub const MOCK_LABEL: &str = "MOCK";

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
    /// Model id that actually ran. Set on registry run events.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    /// Adapter build that served the run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapter_version: Option<String>,
    /// Workspace snapshot this run used. A restart reuses the same id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_snapshot_id: Option<String>,
    /// Typed permission request on `agent_needs_input`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_kind: Option<RequestKind>,
    /// Process exit code on an unexpected `blocked` event. Absent for a signal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    /// Last 200 lines of process output on an unexpected `blocked` event.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_tail: Option<String>,
    /// Workspace id a restart must reuse. Set on an unexpected `blocked` event.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restart_workspace_id: Option<String>,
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

/// What the human did with one diff hunk (FR-1.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HunkAction {
    Accept,
    Reject,
    Comment,
}

/// Whether a hunk comment reached a live agent session.
///
/// `Mock` is stored on the event so the review view can label the handoff.
/// The comment text is still the decision; nothing pretends an agent read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AgentHandoff {
    Sent,
    Mock,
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

/// Why an agent stopped for a human. Carried on `agent_needs_input`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RequestKind {
    /// Writing a file outside the card workspace.
    FileWriteOutsideWorkspace,
    /// Running a command.
    Command,
    /// Opening a network connection.
    Network,
    /// Reading or writing a secret.
    Secret,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EventKind {
    /// A raw idea lands in the backlog (typed, spoken, or from Slack/GitHub).
    IdeaCaptured {
        title: String,
    },
    /// A spec (OpenSpec change or Spec Kit spec) was approved by a human.
    ///
    /// `touched_paths` is the spec's file list used for conflict prediction.
    /// Omitted or empty means the log did not declare paths. Callers must not
    /// treat that as "no overlap".
    SpecApproved {
        spec_ref: String,
        size: TaskSize,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[schemars(default)]
        touched_paths: Vec<String>,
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
    ///
    /// `advisory` gates still record the exit status. The board does not send
    /// the card back to Working when an advisory gate fails. Omitted means false.
    GateResult {
        gate: String,
        passed: bool,
        evidence: String,
        #[serde(default, skip_serializing_if = "is_false")]
        advisory: bool,
    },
    /// The factory reported a machine state. The board places the card with
    /// `lane_for`. This is not a CI result and not a merge approval.
    FactoryObserved {
        machine: String,
        state: String,
    },
    /// Independent review verdict on an exact head SHA.
    ReviewVerdict {
        family: ModelFamily,
        passed: bool,
        head_sha: String,
    },
    /// A human accepted, rejected, or commented on one diff hunk.
    ///
    /// The board records the decision and leaves the lane where it is.
    HunkDecision {
        path: String,
        hunk_id: String,
        action: HunkAction,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        comment: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent_handoff: Option<AgentHandoff>,
    },
    /// QA ran the real app like a user.
    QaResult {
        passed: bool,
        evidence: String,
    },
    /// QA factory started a run. The card stays in QA.
    ///
    /// Stage 2 skeleton. `jarvisd` emits this when it accepts adapter
    /// observations. Adapters do not write it.
    QaStarted {
        run_id: String,
    },
    /// QA factory recorded a pass. `evidence` is a stored artifact path.
    ///
    /// The board rejects an empty `evidence` string.
    QaPassed {
        run_id: String,
        evidence: String,
    },
    /// QA factory failed. The card returns from QA to Working.
    QaReturnToBuild {
        run_id: String,
        evidence: String,
        reason: String,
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
    /// Tokens and cost for one model call.
    ///
    /// The Stage 2 scaffold only accepts `label == "MOCK"`. This is not a
    /// provider meter. `jarvisd` maps a collection sample onto this event.
    /// Adapters do not write it.
    UsageRecorded {
        label: String,
        call_id: String,
        model: String,
        input_tokens: u64,
        output_tokens: u64,
        /// Integer micro-USD. `1_000_000` is one dollar. Avoids float drift.
        cost_micro_usd: u64,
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

fn is_false(value: &bool) -> bool {
    !*value
}

/// `Some("1")` after trimming is the only on value.
pub fn cost_telemetry_enabled(value: Option<&str>) -> bool {
    value.map(str::trim) == Some("1")
}

/// One declared sample. The collector does not call a model or a meter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageSample {
    pub label: String,
    pub call_id: String,
    pub card_id: String,
    pub org_id: String,
    pub model: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cost_micro_usd: u64,
}

/// Why a sample did not become an event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UsageCollectError {
    FlagOff,
    MockLabelRequired,
    EmptyCallId,
    EmptyCardId,
    EmptyOrgId,
}

/// Map a sample to [`EventKind::UsageRecorded`] when the flag is on and the label is [`MOCK_LABEL`].
///
/// This function does not append the event. `jarvisd` does that after the board accepts it.
pub fn collect_usage(
    flag: Option<&str>,
    sample: &UsageSample,
) -> Result<EventKind, UsageCollectError> {
    if !cost_telemetry_enabled(flag) {
        return Err(UsageCollectError::FlagOff);
    }
    if sample.label != MOCK_LABEL {
        return Err(UsageCollectError::MockLabelRequired);
    }
    if sample.call_id.trim().is_empty() {
        return Err(UsageCollectError::EmptyCallId);
    }
    if sample.card_id.trim().is_empty() {
        return Err(UsageCollectError::EmptyCardId);
    }
    if sample.org_id.trim().is_empty() {
        return Err(UsageCollectError::EmptyOrgId);
    }
    Ok(EventKind::UsageRecorded {
        label: MOCK_LABEL.to_owned(),
        call_id: sample.call_id.clone(),
        model: sample.model.clone(),
        input_tokens: sample.input_tokens,
        output_tokens: sample.output_tokens,
        cost_micro_usd: sample.cost_micro_usd,
    })
}

/// JSON Schema for [`Envelope`], generated from the Rust types.
///
/// `schema/events.schema.json` is this document, pretty-printed, and is
/// checked back in. Regenerate with `JARVIS_WRITE_SCHEMA=1 cargo test -p jarvis-events`.
pub fn events_json_schema() -> serde_json::Value {
    let schema = schemars::schema_for!(Envelope);
    serde_json::to_value(schema).expect("schema serializes")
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

    /// Acceptance: `crates/jarvis-events` defines `Envelope`, `Correlation`, `EventKind` as in EVENT_CONTRACT.md.
    #[test]
    fn acceptance_envelope_correlation_and_event_kind_match_the_contract() {
        let schema = events_json_schema();
        let text = schema.to_string();
        for required in [
            "org_id",
            "project_id",
            "card_id",
            "idea_captured",
            "spec_approved",
            "task_ready",
            "agent_started",
            "agent_needs_input",
            "agent_resumed",
            "agent_finished",
            "gate_result",
            "review_verdict",
            "hunk_decision",
            "qa_result",
            "qa_started",
            "qa_passed",
            "qa_return_to_build",
            "pr_opened",
            "ci_result",
            "merge_approved",
            "merged",
            "deployed",
            "lesson_captured",
            "blocked",
            "unblocked",
            "dropped",
            "usage_recorded",
        ] {
            assert!(text.contains(required), "schema missing {required}");
        }
        let sample = r#"{"id":"e57","seq":57,"ts_ms":60000000,"org_id":"amaris","project_id":"jarvis","card_id":"pty-pool","agent_id":"devon-2","kind":{"type":"agent_needs_input","reason":"permission: run docker compose up"}}"#;
        let parsed: Envelope = serde_json::from_str(sample).expect("contract example parses");
        assert!(matches!(parsed.kind, EventKind::AgentNeedsInput { .. }));
        assert_eq!(parsed.corr.card_id, "pty-pool");
    }

    /// A spec written before touched paths existed still parses, with an empty list.
    #[test]
    fn spec_approved_without_touched_paths_parses_as_an_empty_list() {
        let sample = r#"{"id":"e2","seq":2,"ts_ms":1,"org_id":"amaris","project_id":"jarvis","card_id":"done-0","kind":{"type":"spec_approved","spec_ref":"openspec/changes/done-0","size":"m"}}"#;
        let parsed: Envelope = serde_json::from_str(sample).expect("legacy spec parses");
        match parsed.kind {
            EventKind::SpecApproved { touched_paths, .. } => assert!(touched_paths.is_empty()),
            other => panic!("expected spec_approved, got {other:?}"),
        }
    }

    /// Older envelopes omit the registry fields. They still parse.
    #[test]
    fn registry_fields_are_optional_and_round_trip() {
        let legacy = r#"{"id":"e1","seq":1,"ts_ms":0,"org_id":"amaris","project_id":"jarvis","card_id":"c1","kind":{"type":"agent_needs_input","reason":"allow cargo test"}}"#;
        let parsed: Envelope = serde_json::from_str(legacy).expect("legacy event parses");
        assert!(parsed.corr.request_kind.is_none());
        assert!(parsed.corr.exit_code.is_none());
        assert!(parsed.corr.output_tail.is_none());

        let mut event = parsed;
        event.corr.request_kind = Some(RequestKind::Command);
        event.corr.harness_version = Some("h1".into());
        event.corr.model_id = Some("m1".into());
        event.corr.adapter_version = Some("a1".into());
        event.corr.workspace_snapshot_id = Some("snap".into());
        event.corr.exit_code = Some(7);
        event.corr.output_tail = Some("last line".into());
        event.corr.restart_workspace_id = Some("ws-1".into());
        let text = serde_json::to_string(&event).unwrap();
        let again: Envelope = serde_json::from_str(&text).unwrap();
        assert_eq!(again, event);
        assert!(text.contains("\"request_kind\":\"command\""));
        assert!(text.contains("\"workspace_snapshot_id\":\"snap\""));
    }

    /// Acceptance: Given a JSONL file with one malformed line on line 2, When `parse_jsonl` runs, Then it returns an error starting with "line 2".
    #[test]
    fn acceptance_jsonl_file_malformed_on_line_2_errors_starting_with_line_2() {
        let path = std::env::temp_dir().join("jarvis-us001-malformed.jsonl");
        let good = r#"{"id":"e1","seq":1,"ts_ms":0,"org_id":"amaris","project_id":"jarvis","card_id":"c1","kind":{"type":"task_ready"}}"#;
        std::fs::write(&path, format!("{good}\n{{not json}}\n")).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let err = parse_jsonl(&text).unwrap_err();
        assert!(err.starts_with("line 2"), "{err}");
    }

    /// Acceptance: A JSON Schema file is generated to `schema/events.schema.json` from the Rust types and committed.
    #[test]
    fn acceptance_json_schema_file_is_generated_from_the_rust_types() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../schema/events.schema.json");
        let generated = serde_json::to_string_pretty(&events_json_schema()).unwrap() + "\n";
        if std::env::var("JARVIS_WRITE_SCHEMA").ok().as_deref() == Some("1") {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &generated).unwrap();
        }
        let committed = std::fs::read_to_string(&path).unwrap_or_else(|e| {
            panic!("schema/events.schema.json missing ({e}); regenerate with JARVIS_WRITE_SCHEMA=1")
        });
        assert_eq!(
            committed, generated,
            "committed schema drifted from the Rust types"
        );
    }

    /// The cost telemetry flag defaults off unless the value is exactly `1`.
    #[test]
    fn cost_telemetry_flag_defaults_off_unless_the_value_is_1() {
        assert_eq!(COST_TELEMETRY_ENV, "JARVIS_COST_TELEMETRY");
        assert!(!cost_telemetry_enabled(None));
        assert!(!cost_telemetry_enabled(Some("")));
        assert!(!cost_telemetry_enabled(Some("0")));
        assert!(!cost_telemetry_enabled(Some("true")));
        assert!(!cost_telemetry_enabled(Some("on")));
        assert!(cost_telemetry_enabled(Some("1")));
        assert!(cost_telemetry_enabled(Some(" 1 ")));
    }

    /// Collecting a sample while the flag is off returns FlagOff and no event.
    #[test]
    fn collecting_a_sample_while_the_flag_is_off_returns_flag_off_and_no_event() {
        let err = collect_usage(None, &mock_sample("MOCK")).unwrap_err();
        assert_eq!(err, UsageCollectError::FlagOff);
        let err = collect_usage(Some("true"), &mock_sample("MOCK")).unwrap_err();
        assert_eq!(err, UsageCollectError::FlagOff);
    }

    /// Collecting a sample that is not labeled MOCK is refused.
    #[test]
    fn collecting_a_sample_that_is_not_labeled_mock_is_refused() {
        for label in ["", "live", "mock", "MOCK ", "provider"] {
            let err = collect_usage(Some("1"), &mock_sample(label)).unwrap_err();
            assert_eq!(err, UsageCollectError::MockLabelRequired, "{label}");
        }
    }

    /// A MOCK sample collected while the flag is on becomes usage_recorded with the same tokens and cost.
    #[test]
    fn collecting_a_mock_sample_while_the_flag_is_on_returns_usage_recorded() {
        let sample = mock_sample(MOCK_LABEL);
        let kind = collect_usage(Some("1"), &sample).expect("mock sample");
        match kind {
            EventKind::UsageRecorded {
                label,
                call_id,
                model,
                input_tokens,
                output_tokens,
                cost_micro_usd,
            } => {
                assert_eq!(label, MOCK_LABEL);
                assert_eq!(call_id, sample.call_id);
                assert_eq!(model, sample.model);
                assert_eq!(input_tokens, sample.input_tokens);
                assert_eq!(output_tokens, sample.output_tokens);
                assert_eq!(cost_micro_usd, sample.cost_micro_usd);
            }
            other => panic!("expected usage_recorded, got {other:?}"),
        }
    }

    /// An empty call id, card id, or org id is refused and produces no event.
    #[test]
    fn collecting_a_mock_sample_with_an_empty_id_is_refused() {
        let mut sample = mock_sample(MOCK_LABEL);
        sample.call_id = "  ".into();
        assert_eq!(
            collect_usage(Some("1"), &sample).unwrap_err(),
            UsageCollectError::EmptyCallId
        );
        sample.call_id = "call-1".into();
        sample.card_id.clear();
        assert_eq!(
            collect_usage(Some("1"), &sample).unwrap_err(),
            UsageCollectError::EmptyCardId
        );
        sample.card_id = "card-a".into();
        sample.org_id.clear();
        assert_eq!(
            collect_usage(Some("1"), &sample).unwrap_err(),
            UsageCollectError::EmptyOrgId
        );
    }

    fn mock_sample(label: &str) -> UsageSample {
        UsageSample {
            label: label.into(),
            call_id: "call-1".into(),
            card_id: "card-a".into(),
            org_id: "local".into(),
            model: "mock-model".into(),
            input_tokens: 100,
            output_tokens: 40,
            cost_micro_usd: 250_000,
        }
    }
}
