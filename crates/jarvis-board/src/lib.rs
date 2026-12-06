//! Jarvis Board: the lane projection of the event stream.
//!
//! Cards move only because events happened. Nobody drags a card into "Merged".
//! The rules below are the factory's gates written as a state machine, and they
//! fail closed: an event that breaks a rule is rejected and kept for audit.

pub mod bridge;
pub mod canvas;
pub mod factory;
pub mod merge_intel;

pub use merge_intel::{
    format_intel_line, normalize_paths, parse_touched_paths, Evidence, MergeIntel, OVERLAP_WARN_AT,
};

#[cfg(test)]
mod acceptance;

use jarvis_events::{Envelope, EventKind, ModelFamily, TaskSize, Workspace};

/// Shown on a card when `agent_finished` finds a repo with no `gates.json`.
pub const NO_GATES_CONFIGURED: &str = "no gates configured";
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Lane {
    Ideas,
    Specced,
    Ready,
    Working,
    NeedsYou,
    Review,
    Qa,
    ReadyToMerge,
    Merged,
    Shipped,
    Learned,
    Dropped,
}

impl Lane {
    pub const ALL: [Lane; 12] = [
        Lane::Ideas,
        Lane::Specced,
        Lane::Ready,
        Lane::Working,
        Lane::NeedsYou,
        Lane::Review,
        Lane::Qa,
        Lane::ReadyToMerge,
        Lane::Merged,
        Lane::Shipped,
        Lane::Learned,
        Lane::Dropped,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Lane::Ideas => "Ideas",
            Lane::Specced => "Specced",
            Lane::Ready => "Ready",
            Lane::Working => "Working",
            Lane::NeedsYou => "Needs you",
            Lane::Review => "In review",
            Lane::Qa => "QA",
            Lane::ReadyToMerge => "Ready to merge",
            Lane::Merged => "Merged",
            Lane::Shipped => "Shipped",
            Lane::Learned => "Learned",
            Lane::Dropped => "Dropped",
        }
    }

    fn is_terminal(self) -> bool {
        matches!(self, Lane::Learned | Lane::Dropped)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum Rejection {
    OutOfOrder {
        got: u64,
        last: u64,
    },
    UnknownCard,
    DuplicateIdea,
    IllegalTransition {
        from: Lane,
        event: String,
    },
    /// Review by the same model family as the author does not count.
    SameFamilyReview,
    CiNotGreen,
    MergeWithoutApproval,
    /// `qa_passed` named no stored evidence artifact.
    QaWithoutEvidence,
}

#[derive(Debug, Clone, Serialize)]
pub struct LaneVisit {
    pub lane: Lane,
    pub entered_ms: i64,
    pub left_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Card {
    pub id: String,
    pub title: String,
    pub lane: Lane,
    pub size: Option<TaskSize>,
    pub agent_id: Option<String>,
    pub branch: Option<String>,
    pub author_family: Option<ModelFamily>,
    pub needs_input: Option<String>,
    pub blocked: Option<String>,
    pub ci_passed: Option<bool>,
    pub pr: Option<String>,
    pub merge_approved_by: Option<String>,
    pub gate_failures: u32,
    pub lessons: Vec<String>,
    pub history: Vec<LaneVisit>,
    /// Files the spec said this card will touch. Empty means the log never said.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub touched_paths: Vec<String>,
    #[serde(skip)]
    pub(crate) saw_agent_finished: bool,
    #[serde(skip)]
    pub(crate) gate_snaps: BTreeMap<String, merge_intel::GateSnap>,
    #[serde(skip)]
    pub(crate) review_passed: Option<bool>,
    #[serde(skip)]
    pub(crate) qa_passed: Option<bool>,
    /// Set when the repo has no `gates.json`. The card stays in its lane.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gates_note: Option<String>,
    /// Factory machine from the latest accepted `factory_observed`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub factory_machine: Option<String>,
    /// Factory state from the latest accepted `factory_observed`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub factory_state: Option<String>,
    /// Recorded `gate_result`s. A gate is passed only when one of these says so.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gate_results: Vec<bridge::GateRecord>,
    /// Local images attached to this card, oldest first. Rebuilt from
    /// `screenshot_attached`. The bytes are not in the log.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub screenshots: Vec<ScreenshotRef>,
    /// Worktree the running agent was started in. Rebuilt from `agent_started`.
    #[serde(skip)]
    workspace_path: Option<String>,
    last_seq: u64,
    resume_to: Option<Lane>,
}

impl Card {
    fn new(id: &str, title: &str, ts: i64, seq: u64) -> Self {
        Card {
            id: id.into(),
            title: title.into(),
            lane: Lane::Ideas,
            size: None,
            agent_id: None,
            branch: None,
            author_family: None,
            needs_input: None,
            blocked: None,
            ci_passed: None,
            pr: None,
            merge_approved_by: None,
            gate_failures: 0,
            lessons: vec![],
            touched_paths: Vec::new(),
            saw_agent_finished: false,
            gate_snaps: BTreeMap::new(),
            review_passed: None,
            qa_passed: None,
            history: vec![LaneVisit {
                lane: Lane::Ideas,
                entered_ms: ts,
                left_ms: None,
            }],
            gates_note: None,
            factory_machine: None,
            factory_state: None,
            gate_results: Vec::new(),
            screenshots: Vec::new(),
            workspace_path: None,
            last_seq: seq,
            resume_to: None,
        }
    }

    /// Path of the worktree from the latest `agent_started`, when it was one.
    pub fn workspace_path(&self) -> Option<&str> {
        self.workspace_path.as_deref()
    }

    fn record_gate(&mut self, gate: &str, passed: bool, evidence: &str, advisory: bool) {
        if let Some(existing) = self.gate_results.iter_mut().find(|row| row.id == gate) {
            existing.passed = passed;
            existing.evidence = evidence.to_owned();
            existing.advisory = advisory;
            return;
        }
        self.gate_results.push(bridge::GateRecord {
            id: gate.to_owned(),
            advisory,
            passed,
            evidence: evidence.to_owned(),
        });
    }

    fn move_to(&mut self, lane: Lane, ts: i64) {
        if lane == self.lane {
            return;
        }
        if let Some(v) = self.history.last_mut() {
            v.left_ms = Some(ts);
        }
        self.history.push(LaneVisit {
            lane,
            entered_ms: ts,
            left_ms: None,
        });
        self.lane = lane;
    }

    /// Milliseconds the card has sat in its current lane.
    pub fn in_lane_ms(&self, now_ms: i64) -> i64 {
        self.history
            .last()
            .map(|v| now_ms - v.entered_ms)
            .unwrap_or(0)
    }
}

#[derive(Debug, Default, Serialize)]
pub struct Board {
    pub cards: HashMap<String, Card>,
    /// Rejected events with the reason. Shown in the UI audit drawer.
    pub rejected: Vec<(String, Rejection)>,
}

fn name(kind: &EventKind) -> String {
    serde_json::to_value(kind)
        .ok()
        .and_then(|v| v.get("type").and_then(|t| t.as_str()).map(String::from))
        .unwrap_or_else(|| "unknown".into())
}

impl Board {
    pub fn apply_all(&mut self, events: &[Envelope]) {
        for e in events {
            if let Err(r) = self.apply(e) {
                self.rejected.push((e.id.clone(), r));
            }
        }
    }

    pub fn apply(&mut self, e: &Envelope) -> Result<(), Rejection> {
        let id = e.corr.card_id.as_str();
        if let EventKind::IdeaCaptured { title } = &e.kind {
            if self.cards.contains_key(id) {
                return Err(Rejection::DuplicateIdea);
            }
            self.cards
                .insert(id.into(), Card::new(id, title, e.ts_ms, e.seq));
            return Ok(());
        }
        let card = self.cards.get_mut(id).ok_or(Rejection::UnknownCard)?;
        if e.seq <= card.last_seq {
            return Err(Rejection::OutOfOrder {
                got: e.seq,
                last: card.last_seq,
            });
        }
        let illegal = |c: &Card| Rejection::IllegalTransition {
            from: c.lane,
            event: name(&e.kind),
        };
        let ts = e.ts_ms;
        use EventKind::*;
        use Lane::*;
        match (&e.kind, card.lane) {
            (_, l) if l.is_terminal() => return Err(illegal(card)),
            (
                SpecApproved {
                    size,
                    touched_paths,
                    ..
                },
                Ideas,
            ) => {
                card.size = Some(*size);
                card.touched_paths = merge_intel::normalize_paths(touched_paths);
                card.move_to(Specced, ts);
            }
            (TaskReady, Specced) => card.move_to(Ready, ts),
            (
                AgentStarted {
                    family,
                    branch,
                    workspace,
                },
                Ready | Working,
            ) => {
                card.author_family = Some(family.clone());
                card.branch = Some(branch.clone());
                card.agent_id = e.corr.agent_id.clone();
                card.workspace_path = match workspace {
                    Workspace::Worktree { path } => Some(path.clone()),
                    _ => None,
                };
                card.gates_note = None;
                card.move_to(Working, ts);
            }
            (AgentNeedsInput { reason }, l @ (Working | Review | Qa)) => {
                card.resume_to = Some(l);
                card.needs_input = Some(reason.clone());
                card.move_to(NeedsYou, ts);
            }
            (AgentResumed, NeedsYou) => {
                let back = card.resume_to.take().unwrap_or(Working);
                card.needs_input = None;
                card.move_to(back, ts);
            }
            (AgentFinished, Working) => {
                card.ci_passed = None;
                card.gate_snaps.clear();
                card.review_passed = None;
                card.qa_passed = None;
                card.saw_agent_finished = true;
                card.move_to(Review, ts);
            }
            (
                GateResult {
                    gate,
                    passed,
                    advisory,
                    evidence,
                },
                Working | Review | Qa | ReadyToMerge,
            ) => {
                card.gates_note = None;
                card.gate_snaps.insert(
                    gate.clone(),
                    merge_intel::GateSnap {
                        passed: *passed,
                        advisory: *advisory,
                    },
                );
                card.record_gate(gate, *passed, evidence, *advisory);
                // Advisory gates record a result and leave the lane alone.
                if !passed && !advisory {
                    card.gate_failures += 1;
                    card.move_to(Working, ts);
                }
            }
            (FactoryObserved { machine, state }, _) => {
                let Some(placed) = factory::lane_for(machine, state) else {
                    return Err(illegal(card));
                };
                card.factory_machine = Some(machine.clone());
                card.factory_state = Some(state.clone());
                card.move_to(placed, ts);
            }
            (ReviewVerdict { family, passed, .. }, Review) => {
                if card.author_family.as_ref() == Some(family) {
                    return Err(Rejection::SameFamilyReview);
                }
                card.review_passed = Some(*passed);
                card.move_to(if *passed { Qa } else { Working }, ts);
            }
            (QaResult { passed, .. }, Qa) => {
                card.qa_passed = Some(*passed);
                card.move_to(if *passed { ReadyToMerge } else { Working }, ts)
            }
            (QaStarted { .. }, Qa) => {}
            (QaPassed { evidence, .. }, Qa) => {
                if evidence.trim().is_empty() {
                    return Err(Rejection::QaWithoutEvidence);
                }
                card.move_to(ReadyToMerge, ts);
            }
            (QaReturnToBuild { .. }, Qa) => card.move_to(Working, ts),
            (PrOpened { url, .. }, Working | Review | Qa | ReadyToMerge | NeedsYou) => {
                card.pr = Some(url.clone())
            }
            (CiResult { passed }, Working | Review | Qa | ReadyToMerge | NeedsYou) => {
                card.ci_passed = Some(*passed);
                if !passed && card.lane == ReadyToMerge {
                    card.merge_approved_by = None;
                    card.move_to(Working, ts);
                }
            }
            (MergeApproved { by }, ReadyToMerge) => {
                if card.ci_passed != Some(true) {
                    return Err(Rejection::CiNotGreen);
                }
                card.merge_approved_by = Some(by.clone());
            }
            (EventKind::Merged { .. }, ReadyToMerge) => {
                if card.merge_approved_by.is_none() {
                    return Err(Rejection::MergeWithoutApproval);
                }
                card.move_to(Lane::Merged, ts);
            }
            (Deployed { .. }, Lane::Merged) => card.move_to(Shipped, ts),
            (LessonCaptured { lesson_id }, l) => {
                card.lessons.push(lesson_id.clone());
                if l == Shipped {
                    card.move_to(Learned, ts);
                }
            }
            (Blocked { reason }, _) => {
                if reason == NO_GATES_CONFIGURED {
                    card.gates_note = Some(reason.clone());
                } else {
                    card.blocked = Some(reason.clone());
                }
            }
            (Unblocked, _) => card.blocked = None,
            (
                ScreenshotAttached {
                    artifact_id,
                    name,
                    media_type,
                    bytes,
                    sha256,
                    source,
                },
                _,
            ) => {
                card.screenshots.push(ScreenshotRef {
                    artifact_id: artifact_id.clone(),
                    name: name.clone(),
                    media_type: media_type.clone(),
                    bytes: *bytes,
                    sha256: sha256.clone(),
                    source: source.clone(),
                });
            }
            (EventKind::Dropped { .. }, _) => card.move_to(Lane::Dropped, ts),
            // FR-1.4: a hunk decision is evidence on the card, not a lane change.
            (HunkDecision { .. }, _) => {}
            _ => return Err(illegal(card)),
        }
        card.last_seq = e.seq;
        Ok(())
    }

    /// Cards grouped by lane. "Needs you" is sorted longest wait first, so
    /// the thing that has waited on the human the longest is always on top.
    pub fn lanes(&self, now_ms: i64) -> BTreeMap<Lane, Vec<&Card>> {
        let mut out: BTreeMap<Lane, Vec<&Card>> = BTreeMap::new();
        for c in self.cards.values() {
            out.entry(c.lane).or_default().push(c);
        }
        for (lane, cards) in out.iter_mut() {
            if *lane == Lane::NeedsYou {
                cards.sort_by_key(|c| std::cmp::Reverse(c.in_lane_ms(now_ms)));
            } else {
                cards.sort_by(|a, b| a.id.cmp(&b.id));
            }
        }
        out
    }
}

/// Pointer to a screenshot file. The image bytes are not in the event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScreenshotRef {
    pub artifact_id: String,
    pub name: String,
    pub media_type: String,
    pub bytes: u64,
    pub sha256: String,
    /// `local` is a file the operator attached. `mock` is a stand-in that
    /// was not captured from a screen; the UI shows MOCK.
    pub source: String,
}

/// Agent-time estimate to "Ready to merge", from this project's own history.
/// Human waiting time ("Needs you") is excluded on purpose: it is reported
/// separately so a slow approval never looks like a slow agent.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Eta {
    pub p50_ms: i64,
    pub p80_ms: i64,
    pub samples: usize,
}

pub const MIN_SAMPLES: usize = 5;
const AGENT_LANES: [Lane; 3] = [Lane::Working, Lane::Review, Lane::Qa];

pub struct Estimator {
    durations: HashMap<(Lane, Option<TaskSize>), Vec<i64>>,
}

impl Estimator {
    /// Learn from every completed lane visit on the board.
    pub fn from_board(board: &Board) -> Self {
        let mut durations: HashMap<(Lane, Option<TaskSize>), Vec<i64>> = HashMap::new();
        for c in board.cards.values() {
            for v in &c.history {
                if let Some(left) = v.left_ms {
                    durations
                        .entry((v.lane, c.size))
                        .or_default()
                        .push(left - v.entered_ms);
                }
            }
        }
        for d in durations.values_mut() {
            d.sort_unstable();
        }
        Estimator { durations }
    }

    fn pct(sorted: &[i64], p: f64) -> i64 {
        let idx = ((sorted.len() as f64 - 1.0) * p).round() as usize;
        sorted[idx]
    }

    /// None when any remaining lane has fewer than MIN_SAMPLES visits.
    /// No history means no number: the UI shows "not enough history".
    pub fn eta(&self, card: &Card) -> Option<Eta> {
        let start = AGENT_LANES.iter().position(|l| *l == card.lane)?;
        let (mut p50, mut p80, mut n) = (0, 0, usize::MAX);
        for lane in &AGENT_LANES[start..] {
            let d = self.durations.get(&(*lane, card.size))?;
            if d.len() < MIN_SAMPLES {
                return None;
            }
            p50 += Self::pct(d, 0.5);
            p80 += Self::pct(d, 0.8);
            n = n.min(d.len());
        }
        Some(Eta {
            p50_ms: p50,
            p80_ms: p80,
            samples: n,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jarvis_events::{Correlation, Workspace};

    struct Feed {
        seq: u64,
        out: Vec<Envelope>,
    }
    impl Feed {
        fn new() -> Self {
            Feed {
                seq: 0,
                out: vec![],
            }
        }
        fn push(&mut self, card: &str, ts: i64, kind: EventKind) -> &mut Self {
            self.seq += 1;
            self.out.push(Envelope {
                id: format!("e{}", self.seq),
                seq: self.seq,
                ts_ms: ts,
                corr: Correlation {
                    org_id: "o".into(),
                    project_id: "p".into(),
                    card_id: card.into(),
                    agent_id: Some("devon".into()),
                    ..Default::default()
                },
                kind,
            });
            self
        }
    }

    fn started(f: ModelFamily) -> EventKind {
        EventKind::AgentStarted {
            family: f,
            workspace: Workspace::Worktree { path: "/w".into() },
            branch: "jarvis/x".into(),
        }
    }

    /// Full happy path for one card, author on Anthropic, review on OpenAI.
    fn happy(f: &mut Feed, card: &str, t0: i64, step: i64) {
        use EventKind::*;
        f.push(card, t0, IdeaCaptured { title: card.into() })
            .push(
                card,
                t0 + 1,
                SpecApproved {
                    spec_ref: "openspec/x".into(),
                    size: TaskSize::M,
                    touched_paths: vec![],
                },
            )
            .push(card, t0 + 2, TaskReady)
            .push(card, t0 + 3, started(ModelFamily::Anthropic))
            .push(card, t0 + 3 + step, AgentFinished)
            .push(
                card,
                t0 + 3 + 2 * step,
                ReviewVerdict {
                    family: ModelFamily::OpenAi,
                    passed: true,
                    head_sha: "abc".into(),
                },
            )
            .push(
                card,
                t0 + 3 + 3 * step,
                QaResult {
                    passed: true,
                    evidence: "qa/run1".into(),
                },
            )
            .push(card, t0 + 3 + 3 * step + 1, CiResult { passed: true })
            .push(
                card,
                t0 + 3 + 3 * step + 2,
                MergeApproved { by: "tony".into() },
            )
            .push(card, t0 + 3 + 3 * step + 3, Merged { sha: "def".into() })
            .push(card, t0 + 3 + 3 * step + 4, Deployed { env: "prod".into() })
            .push(
                card,
                t0 + 3 + 3 * step + 5,
                LessonCaptured {
                    lesson_id: "L-1".into(),
                },
            );
    }

    #[test]
    fn happy_path_reaches_learned() {
        let mut f = Feed::new();
        happy(&mut f, "c1", 0, 100);
        let mut b = Board::default();
        b.apply_all(&f.out);
        assert!(b.rejected.is_empty(), "{:?}", b.rejected);
        assert_eq!(b.cards["c1"].lane, Lane::Learned);
    }

    #[test]
    fn same_family_review_is_rejected() {
        use EventKind::*;
        let mut f = Feed::new();
        f.push("c", 0, IdeaCaptured { title: "t".into() })
            .push(
                "c",
                1,
                SpecApproved {
                    spec_ref: "s".into(),
                    size: TaskSize::S,
                    touched_paths: vec![],
                },
            )
            .push("c", 2, TaskReady)
            .push("c", 3, started(ModelFamily::Anthropic))
            .push("c", 4, AgentFinished)
            .push(
                "c",
                5,
                ReviewVerdict {
                    family: ModelFamily::Anthropic,
                    passed: true,
                    head_sha: "a".into(),
                },
            );
        let mut b = Board::default();
        b.apply_all(&f.out);
        assert_eq!(b.cards["c"].lane, Lane::Review);
        assert_eq!(b.rejected[0].1, Rejection::SameFamilyReview);
    }

    #[test]
    fn merge_needs_green_ci_and_human_approval() {
        use EventKind::*;
        let mut f = Feed::new();
        f.push("c", 0, IdeaCaptured { title: "t".into() })
            .push(
                "c",
                1,
                SpecApproved {
                    spec_ref: "s".into(),
                    size: TaskSize::S,
                    touched_paths: vec![],
                },
            )
            .push("c", 2, TaskReady)
            .push("c", 3, started(ModelFamily::OpenAi))
            .push("c", 4, AgentFinished)
            .push(
                "c",
                5,
                ReviewVerdict {
                    family: ModelFamily::Anthropic,
                    passed: true,
                    head_sha: "a".into(),
                },
            )
            .push(
                "c",
                6,
                QaResult {
                    passed: true,
                    evidence: "q".into(),
                },
            )
            .push("c", 7, MergeApproved { by: "tony".into() }) // CI unknown: rejected
            .push("c", 8, Merged { sha: "x".into() }); // no approval: rejected
        let mut b = Board::default();
        b.apply_all(&f.out);
        let reasons: Vec<_> = b.rejected.iter().map(|r| r.1.clone()).collect();
        assert_eq!(
            reasons,
            vec![Rejection::CiNotGreen, Rejection::MergeWithoutApproval]
        );
        assert_eq!(b.cards["c"].lane, Lane::ReadyToMerge);
    }

    #[test]
    fn failed_gate_sends_work_back_and_needs_you_resumes_in_place() {
        use EventKind::*;
        let mut f = Feed::new();
        f.push("c", 0, IdeaCaptured { title: "t".into() })
            .push(
                "c",
                1,
                SpecApproved {
                    spec_ref: "s".into(),
                    size: TaskSize::S,
                    touched_paths: vec![],
                },
            )
            .push("c", 2, TaskReady)
            .push("c", 3, started(ModelFamily::Anthropic))
            .push("c", 4, AgentFinished)
            .push(
                "c",
                5,
                AgentNeedsInput {
                    reason: "permission: rm build/".into(),
                },
            )
            .push("c", 6, AgentResumed)
            .push(
                "c",
                7,
                GateResult {
                    gate: "tests".into(),
                    passed: false,
                    evidence: "runs/7".into(),
                    advisory: false,
                },
            );
        let mut b = Board::default();
        b.apply_all(&f.out);
        assert!(b.rejected.is_empty(), "{:?}", b.rejected);
        let c = &b.cards["c"];
        assert_eq!(c.lane, Lane::Working);
        assert_eq!(c.gate_failures, 1);
        let visited: Vec<Lane> = c.history.iter().map(|v| v.lane).collect();
        assert_eq!(
            visited,
            vec![
                Lane::Ideas,
                Lane::Specced,
                Lane::Ready,
                Lane::Working,
                Lane::Review,
                Lane::NeedsYou,
                Lane::Review,
                Lane::Working
            ]
        );
    }

    /// FR-1.4: accept, reject, and comment-to-agent are recorded and the lane stays put.
    #[test]
    fn fr_1_4_hunk_decision_records_accept_reject_and_comment_without_moving_the_lane() {
        use jarvis_events::{AgentHandoff, HunkAction};
        use EventKind::*;
        let mut f = Feed::new();
        f.push("c", 0, IdeaCaptured { title: "t".into() })
            .push(
                "c",
                1,
                SpecApproved {
                    spec_ref: "s".into(),
                    size: TaskSize::S,
                    touched_paths: vec![],
                },
            )
            .push("c", 2, TaskReady)
            .push("c", 3, started(ModelFamily::Anthropic))
            .push(
                "c",
                4,
                HunkDecision {
                    path: "src/a.ts".into(),
                    hunk_id: "src/a.ts#1".into(),
                    action: HunkAction::Accept,
                    comment: None,
                    agent_handoff: None,
                },
            )
            .push(
                "c",
                5,
                HunkDecision {
                    path: "src/b.ts".into(),
                    hunk_id: "src/b.ts#1".into(),
                    action: HunkAction::Reject,
                    comment: None,
                    agent_handoff: None,
                },
            )
            .push(
                "c",
                6,
                HunkDecision {
                    path: "README".into(),
                    hunk_id: "README#1".into(),
                    action: HunkAction::Comment,
                    comment: Some("keep the heading".into()),
                    agent_handoff: Some(AgentHandoff::Mock),
                },
            );
        let mut b = Board::default();
        b.apply_all(&f.out);
        assert!(b.rejected.is_empty(), "{:?}", b.rejected);
        assert_eq!(b.cards["c"].lane, Lane::Working);
    }

    #[test]
    fn advisory_gate_result_does_not_fail_the_card() {
        use EventKind::*;
        let mut f = Feed::new();
        f.push("c", 0, IdeaCaptured { title: "t".into() })
            .push(
                "c",
                1,
                SpecApproved {
                    spec_ref: "s".into(),
                    size: TaskSize::S,
                    touched_paths: vec![],
                },
            )
            .push("c", 2, TaskReady)
            .push("c", 3, started(ModelFamily::Anthropic))
            .push("c", 4, AgentFinished)
            .push(
                "c",
                5,
                GateResult {
                    gate: "impeccable-detect".into(),
                    passed: false,
                    evidence: "runs/5".into(),
                    advisory: true,
                },
            );
        let mut b = Board::default();
        b.apply_all(&f.out);
        assert!(b.rejected.is_empty(), "{:?}", b.rejected);
        let card = &b.cards["c"];
        assert_eq!(card.lane, Lane::Review);
        assert_eq!(card.gate_failures, 0);
    }

    #[test]
    fn out_of_order_and_unknown_cards_are_kept_for_audit() {
        let mut b = Board::default();
        let mut f = Feed::new();
        f.push("c", 0, EventKind::IdeaCaptured { title: "t".into() });
        let mut stale = f.out[0].clone();
        stale.kind = EventKind::TaskReady;
        b.apply_all(&f.out);
        assert_eq!(
            b.apply(&stale),
            Err(Rejection::OutOfOrder { got: 1, last: 1 })
        );
        stale.corr.card_id = "ghost".into();
        stale.seq = 9;
        assert_eq!(b.apply(&stale), Err(Rejection::UnknownCard));
    }

    #[test]
    fn needs_you_sorts_longest_wait_first() {
        use EventKind::*;
        let mut f = Feed::new();
        for (card, t) in [("early", 10), ("late", 50)] {
            f.push(card, 0, IdeaCaptured { title: card.into() })
                .push(
                    card,
                    1,
                    SpecApproved {
                        spec_ref: "s".into(),
                        size: TaskSize::S,
                        touched_paths: vec![],
                    },
                )
                .push(card, 2, TaskReady)
                .push(card, 3, started(ModelFamily::Google))
                .push(card, t, AgentNeedsInput { reason: "q".into() });
        }
        let mut b = Board::default();
        b.apply_all(&f.out);
        let lanes = b.lanes(100);
        let ids: Vec<&str> = lanes[&Lane::NeedsYou]
            .iter()
            .map(|c| c.id.as_str())
            .collect();
        assert_eq!(ids, vec!["early", "late"]);
    }

    #[test]
    fn eta_refuses_to_guess_without_history_then_uses_percentiles() {
        let mut b = Board::default();
        let mut f = Feed::new();
        // Four finished cards: not enough history.
        for i in 0..4 {
            happy(&mut f, &format!("done{i}"), i * 10_000, 100 * (i + 1));
        }
        use EventKind::*;
        f.push(
            "live",
            900_000,
            IdeaCaptured {
                title: "live".into(),
            },
        )
        .push(
            "live",
            900_001,
            SpecApproved {
                spec_ref: "s".into(),
                size: TaskSize::M,
                touched_paths: vec![],
            },
        )
        .push("live", 900_002, TaskReady)
        .push("live", 900_003, started(ModelFamily::Anthropic));
        b.apply_all(&f.out);
        assert_eq!(Estimator::from_board(&b).eta(&b.cards["live"]), None);

        // A fifth finished card makes the estimate available.
        let mut f2 = Feed {
            seq: f.seq,
            out: vec![],
        };
        happy(&mut f2, "done4", 500_000, 500);
        b.apply_all(&f2.out);
        let eta = Estimator::from_board(&b)
            .eta(&b.cards["live"])
            .expect("enough history");
        // Each finished card spent `step` ms in Working, Review and QA; steps 100..500, p50 = 300.
        assert_eq!(eta.p50_ms, 900);
        assert_eq!(eta.p80_ms, 1200);
        assert_eq!(eta.samples, 5);
    }

    /// `agent_started` records a worktree path, clears any other workspace, and
    /// clears `gates_note`. A repeat start while already Working is not a new visit.
    #[test]
    fn agent_started_records_a_worktree_and_clears_other_workspaces_and_the_gates_note() {
        use EventKind::*;
        let mut feed = Feed::new();
        feed.push("c", 0, IdeaCaptured { title: "c".into() })
            .push(
                "c",
                1,
                SpecApproved {
                    spec_ref: "s".into(),
                    size: TaskSize::S,
                    touched_paths: vec![],
                },
            )
            .push("c", 2, TaskReady)
            .push("c", 3, started(ModelFamily::Anthropic))
            .push(
                "c",
                4,
                Blocked {
                    reason: NO_GATES_CONFIGURED.into(),
                },
            );
        let mut board = Board::default();
        board.apply_all(&feed.out);
        assert!(board.rejected.is_empty(), "{:?}", board.rejected);
        let card = &board.cards["c"];
        assert_eq!(card.lane, Lane::Working);
        assert_eq!(card.workspace_path(), Some("/w"));
        assert_eq!(card.gates_note.as_deref(), Some(NO_GATES_CONFIGURED));
        assert_eq!(card.blocked, None);
        assert_eq!(card.history.len(), 4);

        let repeat = Envelope {
            id: "e-repeat".into(),
            seq: 6,
            ts_ms: 6,
            corr: feed.out[0].corr.clone(),
            kind: AgentStarted {
                family: ModelFamily::OpenAi,
                workspace: Workspace::Container { id: "box".into() },
                branch: "jarvis/again".into(),
            },
        };
        board.apply(&repeat).expect("second start");
        let card = &board.cards["c"];
        assert_eq!(card.lane, Lane::Working);
        assert_eq!(card.workspace_path(), None);
        assert_eq!(card.gates_note, None);
        assert_eq!(card.branch.as_deref(), Some("jarvis/again"));
        assert_eq!(card.author_family, Some(ModelFamily::OpenAi));
        assert_eq!(card.history.len(), 4, "already Working is not a new visit");
    }

    fn card_in_qa() -> (Feed, Board) {
        use EventKind::*;
        let mut feed = Feed::new();
        feed.push("c", 0, IdeaCaptured { title: "t".into() })
            .push(
                "c",
                1,
                SpecApproved {
                    spec_ref: "s".into(),
                    size: TaskSize::S,
                    touched_paths: vec![],
                },
            )
            .push("c", 2, TaskReady)
            .push("c", 3, started(ModelFamily::Anthropic))
            .push("c", 4, AgentFinished)
            .push(
                "c",
                5,
                ReviewVerdict {
                    family: ModelFamily::OpenAi,
                    passed: true,
                    head_sha: "abc".into(),
                },
            );
        let mut board = Board::default();
        board.apply_all(&feed.out);
        assert!(board.rejected.is_empty(), "{:?}", board.rejected);
        assert_eq!(board.cards["c"].lane, Lane::Qa);
        (feed, board)
    }

    /// QA start keeps the card in QA.
    #[test]
    fn qa_started_keeps_the_card_in_qa() {
        let (mut feed, mut board) = card_in_qa();
        feed.push(
            "c",
            6,
            EventKind::QaStarted {
                run_id: "run-1".into(),
            },
        );
        board.apply_all(&feed.out[feed.out.len() - 1..]);
        assert!(board.rejected.is_empty(), "{:?}", board.rejected);
        assert_eq!(board.cards["c"].lane, Lane::Qa);
    }

    /// QA pass with stored evidence moves the card to Ready to merge.
    #[test]
    fn qa_passed_with_evidence_moves_the_card_to_ready_to_merge() {
        let (mut feed, mut board) = card_in_qa();
        feed.push(
            "c",
            6,
            EventKind::QaPassed {
                run_id: "run-1".into(),
                evidence: "qa/run-1.log".into(),
            },
        );
        board.apply_all(&feed.out[feed.out.len() - 1..]);
        assert!(board.rejected.is_empty(), "{:?}", board.rejected);
        assert_eq!(board.cards["c"].lane, Lane::ReadyToMerge);
    }

    /// QA pass without evidence is rejected and the card stays in QA.
    #[test]
    fn qa_passed_without_evidence_is_rejected() {
        let (mut feed, mut board) = card_in_qa();
        feed.push(
            "c",
            6,
            EventKind::QaPassed {
                run_id: "run-1".into(),
                evidence: "  ".into(),
            },
        );
        board.apply_all(&feed.out[feed.out.len() - 1..]);
        assert_eq!(board.rejected[0].1, Rejection::QaWithoutEvidence);
        assert_eq!(board.cards["c"].lane, Lane::Qa);
    }

    /// QA fail returns the card to Working (build).
    #[test]
    fn qa_return_to_build_sends_the_card_back_to_working() {
        let (mut feed, mut board) = card_in_qa();
        feed.push(
            "c",
            6,
            EventKind::QaStarted {
                run_id: "run-1".into(),
            },
        );
        feed.push(
            "c",
            7,
            EventKind::QaReturnToBuild {
                run_id: "run-1".into(),
                evidence: "qa/fail.log".into(),
                reason: "step unit: product_code".into(),
            },
        );
        board.apply_all(&feed.out[feed.out.len() - 2..]);
        assert!(board.rejected.is_empty(), "{:?}", board.rejected);
        assert_eq!(board.cards["c"].lane, Lane::Working);
    }

    /// A local screenshot is evidence on the card. It does not move the lane.
    #[test]
    fn screenshot_attached_records_the_image_and_leaves_the_lane() {
        let mut feed = Feed::new();
        feed.push(
            "c",
            1,
            EventKind::IdeaCaptured {
                title: "shot".into(),
            },
        );
        feed.push(
            "c",
            2,
            EventKind::ScreenshotAttached {
                artifact_id: "abc".into(),
                name: "dot.png".into(),
                media_type: "image/png".into(),
                bytes: 70,
                sha256: "c4".into(),
                source: "local".into(),
            },
        );
        let mut board = Board::default();
        board.apply_all(&feed.out);
        assert!(board.rejected.is_empty(), "{:?}", board.rejected);
        let card = &board.cards["c"];
        assert_eq!(card.lane, Lane::Ideas);
        assert_eq!(card.screenshots.len(), 1);
        assert_eq!(card.screenshots[0].source, "local");
        assert_eq!(card.screenshots[0].name, "dot.png");
        assert_eq!(
            card.history.len(),
            1,
            "attaching a screenshot is not a lane visit"
        );
    }

    /// Learned and Dropped reject a later screenshot. Nothing is recorded.
    #[test]
    fn screenshot_attached_on_a_dropped_card_is_an_illegal_transition() {
        let mut feed = Feed::new();
        feed.push(
            "c",
            1,
            EventKind::IdeaCaptured {
                title: "gone".into(),
            },
        );
        feed.push(
            "c",
            2,
            EventKind::Dropped {
                reason: "no".into(),
            },
        );
        let mut board = Board::default();
        board.apply_all(&feed.out);
        let err = board
            .apply(&Envelope {
                id: "e-shot".into(),
                seq: 3,
                ts_ms: 3,
                corr: feed.out[0].corr.clone(),
                kind: EventKind::ScreenshotAttached {
                    artifact_id: "abc".into(),
                    name: "dot.png".into(),
                    media_type: "image/png".into(),
                    bytes: 70,
                    sha256: "c4".into(),
                    source: "local".into(),
                },
            })
            .expect_err("dropped cards reject screenshots");
        assert!(matches!(
            err,
            Rejection::IllegalTransition {
                from: Lane::Dropped,
                ..
            }
        ));
        assert!(board.cards["c"].screenshots.is_empty());
        assert_eq!(board.cards["c"].lane, Lane::Dropped);
    }
}
