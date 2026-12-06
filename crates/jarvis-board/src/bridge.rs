//! Read factory `gates.json` and map it, with factory lanes, onto the board.
//!
//! The file is the software factory's shape. This module does not run commands
//! and does not mark a gate passed unless a `gate_result` already recorded it.
//! Lanes come from [`crate::factory::lane_for`].

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// One `commands[]` entry. Extra factory keys (`fix`, `serial`, `env_if_passed`)
/// are ignored so Jarvis does not rewrite the factory's gate policy.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct GateCommand {
    pub id: String,
    pub argv: Vec<String>,
    #[serde(default)]
    pub advisory: bool,
    #[serde(default)]
    pub install: Option<String>,
}

/// The parts of `gates.json` the board projects: `commands` and `builtin`.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct GatesFile {
    #[serde(default)]
    pub commands: Vec<GateCommand>,
    #[serde(default)]
    pub builtin: Vec<String>,
}

/// A `gate_result` kept on the card. `passed` is the recorded exit, never a guess.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct GateRecord {
    pub id: String,
    pub advisory: bool,
    pub passed: bool,
    pub evidence: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GateSource {
    Command,
    Builtin,
    Result,
}

/// One row of the board's gate projection.
///
/// `passed: None` means the gate has no `gate_result`. That is not a pass.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ProjectedGate {
    pub id: String,
    pub source: GateSource,
    pub advisory: bool,
    pub passed: Option<bool>,
    pub evidence: Option<String>,
}

/// Parse `gates.json`. Unknown keys are ignored. A document that is not the
/// factory's object shape is an error, not an empty pass.
pub fn read_gates(text: &str) -> Result<GatesFile, String> {
    serde_json::from_str(text).map_err(|err| err.to_string())
}

/// Map a parsed `gates.json` (or a read error) onto recorded `gate_result`s.
///
/// `None` means the file is absent: only recorded results are returned.
/// `Some(Err)` is one failed `gates.json` row plus any recorded results.
/// A catalog id with no record stays `passed: None`.
pub fn map_gates(
    file: Option<Result<GatesFile, String>>,
    records: &[GateRecord],
) -> Vec<ProjectedGate> {
    match file {
        None => records
            .iter()
            .map(|record| from_record(record, GateSource::Result))
            .collect(),
        Some(Err(err)) => invalid_gates(&err, records),
        Some(Ok(file)) => catalog(&file, records),
    }
}

fn catalog(file: &GatesFile, records: &[GateRecord]) -> Vec<ProjectedGate> {
    let mut rows = Vec::new();
    let mut seen = BTreeSet::new();
    let command_ids: BTreeSet<&str> = file
        .commands
        .iter()
        .map(|command| command.id.as_str())
        .filter(|id| !id.is_empty())
        .collect();
    for id in &file.builtin {
        if id.is_empty() || command_ids.contains(id.as_str()) || !seen.insert(id.clone()) {
            continue;
        }
        rows.push(overlay(id, GateSource::Builtin, false, records));
    }
    for command in &file.commands {
        if command.id.is_empty() || !seen.insert(command.id.clone()) {
            continue;
        }
        rows.push(overlay(
            &command.id,
            GateSource::Command,
            command.advisory,
            records,
        ));
    }
    for record in records {
        if record.id.is_empty() || !seen.insert(record.id.clone()) {
            continue;
        }
        rows.push(from_record(record, GateSource::Result));
    }
    rows
}

fn invalid_gates(err: &str, records: &[GateRecord]) -> Vec<ProjectedGate> {
    let mut rows = Vec::new();
    let mut seen = BTreeSet::new();
    if !records.iter().any(|record| record.id == "gates.json") {
        rows.push(ProjectedGate {
            id: "gates.json".into(),
            source: GateSource::Result,
            advisory: false,
            passed: Some(false),
            evidence: Some(err.to_owned()),
        });
        seen.insert("gates.json".to_owned());
    }
    for record in records {
        if record.id.is_empty() || !seen.insert(record.id.clone()) {
            continue;
        }
        rows.push(from_record(record, GateSource::Result));
    }
    rows
}

fn overlay(id: &str, source: GateSource, advisory: bool, records: &[GateRecord]) -> ProjectedGate {
    match records.iter().find(|record| record.id == id) {
        Some(record) => ProjectedGate {
            id: id.to_owned(),
            source,
            advisory: record.advisory,
            passed: Some(record.passed),
            evidence: Some(record.evidence.clone()),
        },
        None => ProjectedGate {
            id: id.to_owned(),
            source,
            advisory,
            passed: None,
            evidence: None,
        },
    }
}

fn from_record(record: &GateRecord, source: GateSource) -> ProjectedGate {
    ProjectedGate {
        id: record.id.clone(),
        source,
        advisory: record.advisory,
        passed: Some(record.passed),
        evidence: Some(record.evidence.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{factory, Board, Lane, Rejection};
    use jarvis_events::{Correlation, Envelope, EventKind, ModelFamily, TaskSize, Workspace};

    const FACTORY_GATES: &str = r#"{
      "schema_version": 1,
      "builtin": ["secrets", "stubs"],
      "policy": {"escalate": ["gates.json"], "max_changed_files": 40},
      "commands": [
        {"id": "ruff", "argv": ["ruff", "check", "."], "install": "pip install -r requirements-dev.txt"},
        {"id": "impeccable-detect", "argv": ["detect"], "advisory": true, "fix": "Advice only", "serial": true}
      ]
    }"#;

    fn record(id: &str, passed: bool, advisory: bool) -> GateRecord {
        GateRecord {
            id: id.into(),
            advisory,
            passed,
            evidence: format!("runs/{id}"),
        }
    }

    /// Reading gates.json maps each command and builtin into the board projection, and an unrun gate is not passed.
    #[test]
    fn reading_gates_json_maps_each_command_and_builtin_into_the_board_projection_and_an_unrun_gate_is_not_passed(
    ) {
        let file = read_gates(FACTORY_GATES).expect("factory gates.json shape");
        assert_eq!(file.builtin, ["secrets", "stubs"]);
        assert_eq!(file.commands.len(), 2);
        let rows = map_gates(Some(Ok(file)), &[]);
        let ids: Vec<&str> = rows.iter().map(|row| row.id.as_str()).collect();
        assert_eq!(ids, ["secrets", "stubs", "ruff", "impeccable-detect"]);
        assert!(
            rows.iter().all(|row| row.passed.is_none()),
            "an unrun gate is not passed: {rows:?}"
        );
        assert!(rows.iter().all(|row| row.evidence.is_none()));
        let impeccable = rows
            .iter()
            .find(|row| row.id == "impeccable-detect")
            .unwrap();
        assert!(impeccable.advisory);
        assert_eq!(impeccable.source, GateSource::Command);
        assert_eq!(
            rows.iter().find(|row| row.id == "secrets").unwrap().source,
            GateSource::Builtin
        );
    }

    /// A recorded gate_result overlays its gates.json id and does not mark any other gate passed.
    #[test]
    fn a_recorded_gate_result_overlays_its_gates_json_id_and_does_not_mark_any_other_gate_passed() {
        let file = read_gates(FACTORY_GATES).unwrap();
        let rows = map_gates(
            Some(Ok(file)),
            &[record("ruff", false, false), record("extra", true, false)],
        );
        let ruff = rows.iter().find(|row| row.id == "ruff").unwrap();
        assert_eq!(ruff.passed, Some(false));
        assert_eq!(ruff.evidence.as_deref(), Some("runs/ruff"));
        assert_eq!(ruff.source, GateSource::Command);
        for row in &rows {
            if row.id != "ruff" && row.id != "extra" {
                assert_eq!(row.passed, None, "{} must stay not run", row.id);
            }
        }
        let extra = rows.iter().find(|row| row.id == "extra").unwrap();
        assert_eq!(extra.passed, Some(true));
        assert_eq!(extra.source, GateSource::Result);
        let secrets = rows.iter().find(|row| row.id == "secrets").unwrap();
        assert_eq!(secrets.passed, None);
    }

    /// A gates.json that does not parse is a failed row and not a pass.
    #[test]
    fn a_gates_json_that_does_not_parse_is_a_failed_row_and_not_a_pass() {
        let err = read_gates("{").expect_err("broken json");
        let rows = map_gates(Some(Err(err)), &[]);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, "gates.json");
        assert_eq!(rows[0].passed, Some(false));
        assert!(rows[0]
            .evidence
            .as_ref()
            .is_some_and(|text| !text.is_empty()));
        assert!(rows.iter().all(|row| row.passed != Some(true)));
    }

    fn feed(card: &str, kinds: Vec<EventKind>) -> Board {
        let mut board = Board::default();
        for (index, kind) in kinds.into_iter().enumerate() {
            let seq = (index as u64) + 1;
            board
                .apply(&Envelope {
                    id: format!("e{seq}"),
                    seq,
                    ts_ms: seq as i64,
                    corr: Correlation {
                        org_id: "o".into(),
                        project_id: "p".into(),
                        card_id: card.into(),
                        ..Default::default()
                    },
                    kind,
                })
                .unwrap_or_else(|err| panic!("{err:?}"));
        }
        board
    }

    /// Factory lane mapping places every card machine state onto the board projection.
    #[test]
    fn factory_lane_mapping_places_every_card_machine_state_onto_the_board_projection() {
        let export: serde_json::Value =
            serde_json::from_str(include_str!("../../../factory/machines.json")).unwrap();
        let mut placed = 0usize;
        for machine in factory::CARD_MACHINES {
            let states = export["machines"][machine]["states"].as_array().unwrap();
            for state in states {
                let state = state.as_str().unwrap();
                let expected = factory::lane_for(machine, state).expect(state);
                let board = feed(
                    "c",
                    vec![
                        EventKind::IdeaCaptured {
                            title: "ticket".into(),
                        },
                        EventKind::FactoryObserved {
                            machine: machine.into(),
                            state: state.into(),
                        },
                    ],
                );
                assert!(board.rejected.is_empty(), "{:?}", board.rejected);
                let card = &board.cards["c"];
                assert_eq!(card.lane, expected, "{machine}.{state}");
                assert_eq!(card.factory_machine.as_deref(), Some(machine));
                assert_eq!(card.factory_state.as_deref(), Some(state));
                assert_eq!(card.ci_passed, None, "{machine}.{state} must not invent CI");
                assert_eq!(card.merge_approved_by, None, "{machine}.{state}");
                assert!(card.gate_results.is_empty());
                assert_eq!(card.gate_failures, 0);
                placed += 1;
            }
        }
        assert_eq!(placed, 6 + 9 + 20 + 3 + 5);
    }

    /// An unknown factory state is rejected and the card stays put.
    #[test]
    fn an_unknown_factory_state_is_rejected_and_the_card_stays_put() {
        for (machine, state) in [("ROADMAP", "nope"), ("LESSON", "candidate")] {
            let mut board = Board::default();
            let idea = Envelope {
                id: "e1".into(),
                seq: 1,
                ts_ms: 1,
                corr: Correlation {
                    org_id: "o".into(),
                    project_id: "p".into(),
                    card_id: "c".into(),
                    ..Default::default()
                },
                kind: EventKind::IdeaCaptured {
                    title: "ticket".into(),
                },
            };
            board.apply(&idea).unwrap();
            let observed = Envelope {
                id: "e2".into(),
                seq: 2,
                ts_ms: 2,
                corr: idea.corr.clone(),
                kind: EventKind::FactoryObserved {
                    machine: machine.into(),
                    state: state.into(),
                },
            };
            let err = board.apply(&observed).expect_err("unmapped state");
            assert!(
                matches!(
                    err,
                    Rejection::IllegalTransition {
                        from: Lane::Ideas,
                        ..
                    }
                ),
                "{machine}.{state}: {err:?}"
            );
            assert_eq!(board.cards["c"].lane, Lane::Ideas);
            assert_eq!(board.cards["c"].factory_machine, None);
            assert_eq!(board.cards["c"].ci_passed, None);
            assert_eq!(board.cards["c"].merge_approved_by, None);
        }
    }

    /// A factory done placement does not set ci_passed or merge approval.
    #[test]
    fn a_factory_done_placement_does_not_set_ci_passed_or_merge_approval() {
        let board = feed(
            "RM-1",
            vec![
                EventKind::IdeaCaptured {
                    title: "Ship the login fix".into(),
                },
                EventKind::FactoryObserved {
                    machine: "ROADMAP".into(),
                    state: "done".into(),
                },
            ],
        );
        let card = &board.cards["RM-1"];
        assert_eq!(card.lane, Lane::Merged);
        assert_eq!(factory::lane_for("ROADMAP", "done"), Some(Lane::Merged));
        assert_eq!(card.ci_passed, None);
        assert_eq!(card.merge_approved_by, None);
        assert_eq!(card.gate_failures, 0);
        assert!(map_gates(None, &card.gate_results)
            .iter()
            .all(|row| row.passed != Some(true)));
    }

    /// A gate_result on the card is what map_gates reports; the lane move still follows the board rules.
    #[test]
    fn a_failed_gate_result_is_recorded_on_the_card_and_an_unrun_builtin_stays_not_passed() {
        let board = feed(
            "c",
            vec![
                EventKind::IdeaCaptured { title: "t".into() },
                EventKind::SpecApproved {
                    spec_ref: "openspec/x".into(),
                    size: TaskSize::S,
                    touched_paths: Vec::new(),
                },
                EventKind::TaskReady,
                EventKind::AgentStarted {
                    family: ModelFamily::Anthropic,
                    workspace: Workspace::Worktree { path: "/w".into() },
                    branch: "jarvis/x".into(),
                },
                EventKind::GateResult {
                    gate: "ruff".into(),
                    passed: false,
                    evidence: "runs/ruff".into(),
                    advisory: false,
                },
            ],
        );
        let card = &board.cards["c"];
        assert_eq!(card.lane, Lane::Working);
        assert_eq!(card.gate_failures, 1);
        let file = read_gates(FACTORY_GATES).unwrap();
        let rows = map_gates(Some(Ok(file)), &card.gate_results);
        assert_eq!(
            rows.iter().find(|row| row.id == "ruff").unwrap().passed,
            Some(false)
        );
        assert_eq!(
            rows.iter().find(|row| row.id == "secrets").unwrap().passed,
            None
        );
        assert!(rows
            .iter()
            .all(|row| row.id == "ruff" || row.passed != Some(true)));
    }
}
