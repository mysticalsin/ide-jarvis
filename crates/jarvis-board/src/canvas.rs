//! Factory canvas: a visual projection of board stages.
//!
//! Every stage is one board lane. Live state, elapsed time and the cards on a
//! node come from [`crate::Board`], which is itself the event log. Template
//! edges are the pipeline's known transitions. They do not change when events
//! arrive, and this module never writes an event.
//!
//! Token counts and cost are absent on purpose: the event contract does not
//! carry them, so the projection does not invent figures.

use serde::Serialize;

use crate::{Board, Card, Lane};

/// Live state of one stage or of one card on that stage (FR-5.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StageState {
    Idle,
    Running,
    Waiting,
    Passed,
    Failed,
    Skipped,
}

/// How a template edge relates two stages. Not a runtime fact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EdgeKind {
    /// The happy path.
    Forward,
    /// `agent_needs_input` leaves this stage for the human gate.
    Wait,
    /// `agent_resumed` returns toward the build stage.
    Resume,
    /// A failed review, QA check, or red CI sends the card back to Working.
    Return,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct CanvasEdge {
    pub from: Lane,
    pub to: Lane,
    pub kind: EdgeKind,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StageCard {
    pub id: String,
    pub title: String,
    pub agent_id: Option<String>,
    pub author_family: Option<jarvis_events::ModelFamily>,
    pub branch: Option<String>,
    pub state: StageState,
    pub elapsed_ms: i64,
    pub gate_failures: u32,
    pub blocked: Option<String>,
    pub needs_input: Option<String>,
    pub merge_intel: crate::MergeIntel,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StageNode {
    /// Same id as the board lane this stage projects.
    pub id: Lane,
    pub label: &'static str,
    /// Named role on the 12-stage template. Not the live agent.
    pub role: &'static str,
    pub state: StageState,
    pub elapsed_ms: i64,
    pub cards: Vec<StageCard>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FactoryCanvas {
    pub template: &'static str,
    /// Always `event_log`. The canvas has no other store.
    pub source: &'static str,
    pub stages: Vec<StageNode>,
    pub edges: Vec<CanvasEdge>,
}

const TEMPLATE: &str = "Software factory 12-stage";
const SOURCE: &str = "event_log";

/// Pipeline arrows. Identical for every projection of every log.
pub fn template_edges() -> Vec<CanvasEdge> {
    use EdgeKind::*;
    use Lane::*;
    vec![
        CanvasEdge {
            from: Ideas,
            to: Specced,
            kind: Forward,
        },
        CanvasEdge {
            from: Specced,
            to: Ready,
            kind: Forward,
        },
        CanvasEdge {
            from: Ready,
            to: Working,
            kind: Forward,
        },
        CanvasEdge {
            from: Working,
            to: Review,
            kind: Forward,
        },
        CanvasEdge {
            from: Review,
            to: Qa,
            kind: Forward,
        },
        CanvasEdge {
            from: Qa,
            to: ReadyToMerge,
            kind: Forward,
        },
        CanvasEdge {
            from: ReadyToMerge,
            to: Merged,
            kind: Forward,
        },
        CanvasEdge {
            from: Merged,
            to: Shipped,
            kind: Forward,
        },
        CanvasEdge {
            from: Shipped,
            to: Learned,
            kind: Forward,
        },
        CanvasEdge {
            from: Working,
            to: NeedsYou,
            kind: Wait,
        },
        CanvasEdge {
            from: Review,
            to: NeedsYou,
            kind: Wait,
        },
        CanvasEdge {
            from: Qa,
            to: NeedsYou,
            kind: Wait,
        },
        CanvasEdge {
            from: NeedsYou,
            to: Working,
            kind: Resume,
        },
        CanvasEdge {
            from: Review,
            to: Working,
            kind: Return,
        },
        CanvasEdge {
            from: Qa,
            to: Working,
            kind: Return,
        },
        CanvasEdge {
            from: ReadyToMerge,
            to: Working,
            kind: Return,
        },
    ]
}

pub fn role_name(lane: Lane) -> &'static str {
    match lane {
        Lane::Ideas => "intake",
        Lane::Specced => "spec writer",
        Lane::Ready => "planner",
        Lane::Working => "builder",
        Lane::NeedsYou => "human gate",
        Lane::Review => "reviewer",
        Lane::Qa => "verifier",
        Lane::ReadyToMerge => "merge",
        Lane::Merged => "integrator",
        Lane::Shipped => "release",
        Lane::Learned => "lesson",
        Lane::Dropped => "dropped",
    }
}

/// Project one board (the event log) into the 12-stage canvas.
pub fn project(board: &Board, now_ms: i64) -> FactoryCanvas {
    let grouped = board.lanes(now_ms);
    let intel = board.intel();
    let stages = Lane::ALL
        .into_iter()
        .map(|lane| {
            let refs = grouped.get(&lane).map(Vec::as_slice).unwrap_or(&[]);
            let cards: Vec<StageCard> = refs
                .iter()
                .map(|card| {
                    let merge_intel = intel
                        .get(&card.id)
                        .cloned()
                        .unwrap_or_else(crate::MergeIntel::not_recorded);
                    stage_card(card, now_ms, merge_intel)
                })
                .collect();
            let elapsed_ms = cards.iter().map(|card| card.elapsed_ms).max().unwrap_or(0);
            StageNode {
                id: lane,
                label: lane.label(),
                role: role_name(lane),
                state: stage_state(&cards),
                elapsed_ms,
                cards,
            }
        })
        .collect();
    FactoryCanvas {
        template: TEMPLATE,
        source: SOURCE,
        stages,
        edges: template_edges(),
    }
}

fn stage_card(card: &Card, now_ms: i64, merge_intel: crate::MergeIntel) -> StageCard {
    StageCard {
        id: card.id.clone(),
        title: card.title.clone(),
        agent_id: card.agent_id.clone(),
        author_family: card.author_family.clone(),
        branch: card.branch.clone(),
        state: card_state(card),
        elapsed_ms: card.in_lane_ms(now_ms).max(0),
        gate_failures: card.gate_failures,
        blocked: card.blocked.clone(),
        needs_input: card.needs_input.clone(),
        merge_intel,
    }
}

fn card_state(card: &Card) -> StageState {
    if card.blocked.is_some() {
        return StageState::Failed;
    }
    if card.needs_input.is_some() || card.lane == Lane::NeedsYou {
        return StageState::Waiting;
    }
    if card.lane == Lane::Dropped {
        return StageState::Skipped;
    }
    if matches!(card.lane, Lane::Merged | Lane::Shipped | Lane::Learned) {
        return StageState::Passed;
    }
    if card.lane == Lane::Working && (card.gate_failures > 0 || returned_to_builder(card)) {
        return StageState::Failed;
    }
    StageState::Running
}

/// The previous visit was a check that sends work back to Working.
fn returned_to_builder(card: &Card) -> bool {
    let Some(current) = card.history.last() else {
        return false;
    };
    if current.lane != Lane::Working || card.history.len() < 2 {
        return false;
    }
    let previous = &card.history[card.history.len() - 2];
    matches!(previous.lane, Lane::Review | Lane::Qa | Lane::ReadyToMerge)
}

fn stage_state(cards: &[StageCard]) -> StageState {
    const WORST_FIRST: [StageState; 5] = [
        StageState::Failed,
        StageState::Waiting,
        StageState::Running,
        StageState::Passed,
        StageState::Skipped,
    ];
    if cards.is_empty() {
        return StageState::Idle;
    }
    WORST_FIRST
        .into_iter()
        .find(|state| cards.iter().any(|card| card.state == *state))
        .unwrap_or(StageState::Idle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Board;
    use jarvis_events::{Correlation, Envelope, EventKind, ModelFamily, TaskSize, Workspace};

    fn event(seq: u64, ts: i64, card: &str, kind: EventKind) -> Envelope {
        Envelope {
            id: format!("c{seq}"),
            seq,
            ts_ms: ts,
            corr: Correlation {
                org_id: "amaris".into(),
                project_id: "jarvis".into(),
                card_id: card.into(),
                agent_id: Some("devon".into()),
                ..Correlation::default()
            },
            kind,
        }
    }

    fn apply(board: &mut Board, event: Envelope) {
        board.apply(&event).unwrap_or_else(|err| panic!("{err:?}"));
    }

    fn start_builder(board: &mut Board, card: &str) {
        apply(
            board,
            event(1, 0, card, EventKind::IdeaCaptured { title: card.into() }),
        );
        apply(
            board,
            event(
                2,
                10,
                card,
                EventKind::SpecApproved {
                    spec_ref: format!("openspec/changes/{card}"),
                    size: TaskSize::M,
                    touched_paths: vec![],
                },
            ),
        );
        apply(board, event(3, 20, card, EventKind::TaskReady));
        apply(
            board,
            event(
                4,
                30,
                card,
                EventKind::AgentStarted {
                    family: ModelFamily::Anthropic,
                    workspace: Workspace::Worktree {
                        path: "/wt/x".into(),
                    },
                    branch: format!("jarvis/{card}"),
                },
            ),
        );
    }

    fn stage(canvas: &FactoryCanvas, lane: Lane) -> &StageNode {
        canvas
            .stages
            .iter()
            .find(|stage| stage.id == lane)
            .unwrap_or_else(|| panic!("missing {lane:?}"))
    }

    #[test]
    fn factory_canvas_projects_twelve_board_stages_from_the_event_log() {
        let canvas = project(&Board::default(), 0);
        assert_eq!(canvas.template, "Software factory 12-stage");
        assert_eq!(canvas.source, "event_log");
        assert_eq!(canvas.stages.len(), Lane::ALL.len());
        let ids: Vec<Lane> = canvas.stages.iter().map(|stage| stage.id).collect();
        assert_eq!(ids, Lane::ALL.to_vec());
        assert!(canvas
            .stages
            .iter()
            .all(|stage| stage.state == StageState::Idle));
        assert!(canvas.stages.iter().all(|stage| stage.cards.is_empty()));
    }

    #[test]
    fn each_card_sits_on_the_stage_of_its_board_lane() {
        let mut board = Board::default();
        start_builder(&mut board, "auth-fix");
        apply(
            &mut board,
            event(
                1,
                0,
                "idea-voice",
                EventKind::IdeaCaptured {
                    title: "Voice".into(),
                },
            ),
        );
        let now = 1_000;
        let canvas = project(&board, now);
        let lanes = board.lanes(now);
        for lane in Lane::ALL {
            let expected: Vec<&str> = lanes
                .get(&lane)
                .map(|cards| cards.iter().map(|card| card.id.as_str()).collect())
                .unwrap_or_default();
            let actual: Vec<&str> = stage(&canvas, lane)
                .cards
                .iter()
                .map(|card| card.id.as_str())
                .collect();
            assert_eq!(actual, expected, "{lane:?}");
        }
        assert_eq!(stage(&canvas, Lane::Working).cards[0].id, "auth-fix");
        assert_eq!(stage(&canvas, Lane::Ideas).cards[0].id, "idea-voice");
    }

    #[test]
    fn live_state_is_idle_running_waiting_passed_failed_or_skipped() {
        let mut board = Board::default();
        start_builder(&mut board, "live");
        apply(
            &mut board,
            event(
                1,
                0,
                "hold",
                EventKind::IdeaCaptured {
                    title: "hold".into(),
                },
            ),
        );
        apply(
            &mut board,
            event(
                2,
                5,
                "hold",
                EventKind::Dropped {
                    reason: "no".into(),
                },
            ),
        );
        apply(
            &mut board,
            event(
                1,
                0,
                "stuck",
                EventKind::IdeaCaptured {
                    title: "stuck".into(),
                },
            ),
        );
        apply(
            &mut board,
            event(
                2,
                5,
                "stuck",
                EventKind::Blocked {
                    reason: "disk full".into(),
                },
            ),
        );
        let canvas = project(&board, 100);
        assert_eq!(stage(&canvas, Lane::Ready).state, StageState::Idle);
        assert_eq!(stage(&canvas, Lane::Working).state, StageState::Running);
        assert_eq!(
            stage(&canvas, Lane::Working).cards[0].state,
            StageState::Running
        );
        assert_eq!(stage(&canvas, Lane::Dropped).state, StageState::Skipped);
        assert_eq!(stage(&canvas, Lane::Ideas).state, StageState::Failed);
        assert_eq!(
            stage(&canvas, Lane::Ideas).cards[0].blocked.as_deref(),
            Some("disk full")
        );

        let mut done = Board::default();
        start_builder(&mut done, "ship");
        apply(&mut done, event(5, 40, "ship", EventKind::AgentFinished));
        apply(
            &mut done,
            event(
                6,
                50,
                "ship",
                EventKind::ReviewVerdict {
                    family: ModelFamily::OpenAi,
                    passed: true,
                    head_sha: "abc".into(),
                },
            ),
        );
        apply(
            &mut done,
            event(
                7,
                60,
                "ship",
                EventKind::QaResult {
                    passed: true,
                    evidence: "qa/ship".into(),
                },
            ),
        );
        apply(
            &mut done,
            event(8, 70, "ship", EventKind::CiResult { passed: true }),
        );
        apply(
            &mut done,
            event(
                9,
                80,
                "ship",
                EventKind::MergeApproved { by: "tony".into() },
            ),
        );
        apply(
            &mut done,
            event(10, 90, "ship", EventKind::Merged { sha: "def".into() }),
        );
        let shipped = project(&done, 200);
        assert_eq!(stage(&shipped, Lane::Merged).state, StageState::Passed);
        assert_eq!(stage(&shipped, Lane::Working).state, StageState::Idle);
    }

    #[test]
    fn needs_input_shows_waiting_on_the_human_gate_stage() {
        let mut board = Board::default();
        start_builder(&mut board, "pty-pool");
        apply(
            &mut board,
            event(
                5,
                80,
                "pty-pool",
                EventKind::AgentNeedsInput {
                    reason: "permission: run docker compose up".into(),
                },
            ),
        );
        let canvas = project(&board, 180);
        let gate = stage(&canvas, Lane::NeedsYou);
        assert_eq!(gate.state, StageState::Waiting);
        assert_eq!(gate.role, "human gate");
        assert_eq!(gate.cards.len(), 1);
        assert_eq!(gate.cards[0].state, StageState::Waiting);
        assert_eq!(
            gate.cards[0].needs_input.as_deref(),
            Some("permission: run docker compose up")
        );
        assert_eq!(gate.elapsed_ms, 100);
        assert_eq!(stage(&canvas, Lane::Working).state, StageState::Idle);
    }

    #[test]
    fn qa_failure_shows_the_card_on_the_builder_stage_as_failed_and_the_verifier_stage_idle() {
        let mut board = Board::default();
        start_builder(&mut board, "qa-fail");
        apply(
            &mut board,
            event(5, 100, "qa-fail", EventKind::AgentFinished),
        );
        apply(
            &mut board,
            event(
                6,
                200,
                "qa-fail",
                EventKind::ReviewVerdict {
                    family: ModelFamily::OpenAi,
                    passed: true,
                    head_sha: "abc".into(),
                },
            ),
        );
        apply(
            &mut board,
            event(
                7,
                300,
                "qa-fail",
                EventKind::QaResult {
                    passed: false,
                    evidence: "qa/fail".into(),
                },
            ),
        );
        let canvas = project(&board, 1_300);
        let builder = stage(&canvas, Lane::Working);
        assert_eq!(builder.state, StageState::Failed);
        assert_eq!(builder.role, "builder");
        assert_eq!(builder.cards[0].id, "qa-fail");
        assert_eq!(builder.cards[0].state, StageState::Failed);
        assert_eq!(builder.elapsed_ms, 1_000);
        let verifier = stage(&canvas, Lane::Qa);
        assert_eq!(verifier.state, StageState::Idle);
        assert!(verifier.cards.is_empty());
        assert_eq!(verifier.role, "verifier");
    }

    #[test]
    fn gate_failure_and_red_ci_also_fail_the_builder_stage() {
        let mut gated = Board::default();
        start_builder(&mut gated, "lint");
        apply(
            &mut gated,
            event(
                5,
                40,
                "lint",
                EventKind::GateResult {
                    gate: "lint".into(),
                    passed: false,
                    evidence: "lint.log".into(),
                    advisory: false,
                },
            ),
        );
        let canvas = project(&gated, 90);
        assert_eq!(stage(&canvas, Lane::Working).state, StageState::Failed);
        assert_eq!(stage(&canvas, Lane::Working).cards[0].gate_failures, 1);

        let mut advisory = Board::default();
        start_builder(&mut advisory, "note");
        apply(
            &mut advisory,
            event(
                5,
                40,
                "note",
                EventKind::GateResult {
                    gate: "style".into(),
                    passed: false,
                    evidence: "style.log".into(),
                    advisory: true,
                },
            ),
        );
        assert_eq!(
            stage(&project(&advisory, 90), Lane::Working).state,
            StageState::Running
        );

        let mut red = Board::default();
        start_builder(&mut red, "red");
        apply(&mut red, event(5, 40, "red", EventKind::AgentFinished));
        apply(
            &mut red,
            event(
                6,
                50,
                "red",
                EventKind::ReviewVerdict {
                    family: ModelFamily::OpenAi,
                    passed: true,
                    head_sha: "abc".into(),
                },
            ),
        );
        apply(
            &mut red,
            event(
                7,
                60,
                "red",
                EventKind::QaResult {
                    passed: true,
                    evidence: "qa/red".into(),
                },
            ),
        );
        apply(
            &mut red,
            event(8, 70, "red", EventKind::CiResult { passed: false }),
        );
        let returned = project(&red, 170);
        assert_eq!(stage(&returned, Lane::Working).state, StageState::Failed);
        assert_eq!(stage(&returned, Lane::Working).cards[0].id, "red");
        assert_eq!(stage(&returned, Lane::ReadyToMerge).state, StageState::Idle);
    }

    #[test]
    fn elapsed_time_comes_from_lane_history_and_token_and_cost_figures_are_absent() {
        let mut board = Board::default();
        start_builder(&mut board, "auth-fix");
        let canvas = project(&board, 530);
        assert_eq!(stage(&canvas, Lane::Working).elapsed_ms, 500);
        assert_eq!(stage(&canvas, Lane::Working).cards[0].elapsed_ms, 500);
        let json = serde_json::to_value(&canvas).expect("json");
        let text = serde_json::to_string(&json).expect("text");
        assert!(!text.contains("tokens"), "{text}");
        assert!(!text.contains("cost"), "{text}");
        assert!(json.get("tokens").is_none());
        assert!(json.get("cost").is_none());
        assert!(json["stages"][3].get("tokens").is_none());
    }

    #[test]
    fn template_edges_do_not_change_when_events_arrive() {
        let empty = project(&Board::default(), 0);
        let mut board = Board::default();
        start_builder(&mut board, "auth-fix");
        let full = project(&board, 100);
        assert_eq!(empty.edges, full.edges);
        assert_eq!(empty.edges, template_edges());
        assert!(empty.edges.iter().any(|edge| {
            edge.from == Lane::Qa && edge.to == Lane::Working && edge.kind == EdgeKind::Return
        }));
    }
}
