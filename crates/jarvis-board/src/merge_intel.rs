//! Conflict risk and review readiness, projected from the event log.
//!
//! A signal is `recorded` only when an event established it, `failed` when an
//! event established the opposite, and `not_recorded` when the log is silent.
//! Silence is never a pass. Conflict risk uses the spec's `touched_paths`.
//! An empty path list is `unknown`, not "clear".

use crate::{Board, Card, Lane};
use serde::Serialize;
use std::collections::BTreeMap;

/// Shared files at or above this count are a conflict risk.
/// One shared file warns until a project sets its own threshold.
pub const OVERLAP_WARN_AT: usize = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Evidence {
    Recorded,
    Failed,
    NotRecorded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictLevel {
    Unknown,
    Clear,
    Risk,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PathOverlap {
    pub card_id: String,
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConflictRisk {
    pub level: ConflictLevel,
    pub overlaps: Vec<PathOverlap>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReviewReadiness {
    pub agent_finished: Evidence,
    pub gates: Evidence,
    pub cross_family_review: Evidence,
    pub qa: Evidence,
    pub ci: Evidence,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MergeIntel {
    pub conflict: ConflictRisk,
    pub review: ReviewReadiness,
}

impl MergeIntel {
    /// No event has established a signal. This is not a pass.
    pub fn not_recorded() -> Self {
        Self {
            conflict: ConflictRisk {
                level: ConflictLevel::Unknown,
                overlaps: Vec::new(),
            },
            review: ReviewReadiness {
                agent_finished: Evidence::NotRecorded,
                gates: Evidence::NotRecorded,
                cross_family_review: Evidence::NotRecorded,
                qa: Evidence::NotRecorded,
                ci: Evidence::NotRecorded,
            },
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct GateSnap {
    pub passed: bool,
    pub advisory: bool,
}

impl Board {
    /// One intel record per card, keyed by card id (sorted).
    pub fn intel(&self) -> BTreeMap<String, MergeIntel> {
        let mut out = BTreeMap::new();
        let mut ids: Vec<&str> = self.cards.keys().map(String::as_str).collect();
        ids.sort_unstable();
        for id in ids {
            let card = &self.cards[id];
            out.insert(
                id.to_owned(),
                MergeIntel {
                    conflict: conflict_for(card, self),
                    review: review_of(card),
                },
            );
        }
        out
    }
}

/// One line of the merge-intelligence projection. The web client prints the same text.
pub fn format_intel_line(id: &str, intel: &MergeIntel) -> String {
    format!(
        "  {:<14} conflict {} | agent {} | gates {} | review {} | qa {} | ci {}",
        id,
        conflict_text(&intel.conflict),
        evidence_word(intel.review.agent_finished),
        evidence_word(intel.review.gates),
        evidence_word(intel.review.cross_family_review),
        evidence_word(intel.review.qa),
        evidence_word(intel.review.ci),
    )
}

pub fn evidence_word(evidence: Evidence) -> &'static str {
    match evidence {
        Evidence::Recorded => "recorded",
        Evidence::Failed => "failed",
        Evidence::NotRecorded => "not recorded",
    }
}

fn conflict_text(risk: &ConflictRisk) -> String {
    match risk.level {
        ConflictLevel::Unknown => "unknown".to_owned(),
        ConflictLevel::Clear => "clear".to_owned(),
        ConflictLevel::Risk => {
            let parts: Vec<String> = risk
                .overlaps
                .iter()
                .map(|overlap| format!("{} {}", overlap.card_id, overlap.paths.join(",")))
                .collect();
            format!("risk {}", parts.join("; "))
        }
    }
}

fn review_of(card: &Card) -> ReviewReadiness {
    ReviewReadiness {
        agent_finished: if card.saw_agent_finished {
            Evidence::Recorded
        } else {
            Evidence::NotRecorded
        },
        gates: gates_evidence(card),
        cross_family_review: tri(card.review_passed),
        qa: tri(card.qa_passed),
        ci: tri(card.ci_passed),
    }
}

fn gates_evidence(card: &Card) -> Evidence {
    let required: Vec<bool> = card
        .gate_snaps
        .values()
        .filter(|snap| !snap.advisory)
        .map(|snap| snap.passed)
        .collect();
    if required.is_empty() {
        Evidence::NotRecorded
    } else if required.iter().all(|passed| *passed) {
        Evidence::Recorded
    } else {
        Evidence::Failed
    }
}

fn tri(value: Option<bool>) -> Evidence {
    match value {
        Some(true) => Evidence::Recorded,
        Some(false) => Evidence::Failed,
        None => Evidence::NotRecorded,
    }
}

fn is_open(lane: Lane) -> bool {
    !matches!(
        lane,
        Lane::Merged | Lane::Shipped | Lane::Learned | Lane::Dropped
    )
}

fn conflict_for(card: &Card, board: &Board) -> ConflictRisk {
    if card.touched_paths.is_empty() {
        return ConflictRisk {
            level: ConflictLevel::Unknown,
            overlaps: Vec::new(),
        };
    }
    if card.archived || !is_open(card.lane) {
        return ConflictRisk {
            level: ConflictLevel::Clear,
            overlaps: Vec::new(),
        };
    }
    let mut overlaps = Vec::new();
    let mut ids: Vec<&str> = board.cards.keys().map(String::as_str).collect();
    ids.sort_unstable();
    for id in ids {
        if id == card.id {
            continue;
        }
        let other = &board.cards[id];
        if other.archived || !is_open(other.lane) || other.touched_paths.is_empty() {
            continue;
        }
        let mut paths: Vec<String> = card
            .touched_paths
            .iter()
            .filter(|path| {
                other
                    .touched_paths
                    .iter()
                    .any(|other_path| other_path == *path)
            })
            .cloned()
            .collect();
        paths.sort();
        paths.dedup();
        if !paths.is_empty() {
            overlaps.push(PathOverlap {
                card_id: id.to_owned(),
                paths,
            });
        }
    }
    let shared: usize = overlaps.iter().map(|overlap| overlap.paths.len()).sum();
    let level = if shared >= OVERLAP_WARN_AT {
        ConflictLevel::Risk
    } else {
        ConflictLevel::Clear
    };
    ConflictRisk { level, overlaps }
}

/// Lexical path form used for overlap. Does not touch the filesystem.
pub fn normalize_path(raw: &str) -> Option<String> {
    let raw = raw.trim().replace('\\', "/");
    if raw.is_empty() || raw.contains('\0') {
        return None;
    }
    let mut parts = Vec::new();
    for part in raw.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            parts.pop()?;
            continue;
        }
        parts.push(part);
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

pub fn normalize_paths(paths: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for path in paths {
        if let Some(path) = normalize_path(path) {
            if !out.contains(&path) {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

/// Paths declared under a `touched-paths:` section in a spec.
/// The section is either a comma list on the same line or a following markdown list.
pub fn parse_touched_paths(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_section = false;
    for line in text.lines() {
        let trimmed = line.trim();
        let lower = trimmed.to_ascii_lowercase();
        if let Some(rest) = lower
            .strip_prefix("touched-paths:")
            .or_else(|| lower.strip_prefix("## touched-paths"))
        {
            // `rest` is sliced from `lower`, so take the same span from `trimmed`.
            let prefix_len = trimmed.len() - rest.len();
            let rest = trimmed[prefix_len..].trim().trim_start_matches(':').trim();
            if rest.is_empty() {
                in_section = true;
            } else {
                push_inline(&mut out, rest);
                in_section = false;
            }
            continue;
        }
        if !in_section {
            continue;
        }
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('#') || (trimmed.ends_with(':') && !trimmed.starts_with('-')) {
            break;
        }
        if let Some(item) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            let path = item.trim();
            if !path.is_empty() {
                out.push(path.to_owned());
            }
            continue;
        }
        break;
    }
    out
}

fn push_inline(out: &mut Vec<String>, rest: &str) {
    for part in rest.split(',') {
        let path = part.trim().trim_start_matches(['-', '*']).trim();
        if !path.is_empty() {
            out.push(path.to_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Board;
    use jarvis_events::{Correlation, Envelope, EventKind, ModelFamily, TaskSize, Workspace};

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

    fn started() -> EventKind {
        EventKind::AgentStarted {
            family: ModelFamily::Anthropic,
            workspace: Workspace::Worktree { path: "/w".into() },
            branch: "jarvis/x".into(),
        }
    }

    fn spec(paths: &[&str]) -> EventKind {
        EventKind::SpecApproved {
            spec_ref: "openspec/changes/x".into(),
            size: TaskSize::S,
            touched_paths: paths.iter().map(|path| (*path).to_owned()).collect(),
        }
    }

    fn board_of(feed: &Feed) -> Board {
        let mut board = Board::default();
        board.apply_all(&feed.out);
        assert!(board.rejected.is_empty(), "{:?}", board.rejected);
        board
    }

    /// Conflict risk is unknown when a card declares no touched paths.
    #[test]
    fn conflict_risk_is_unknown_when_a_card_declares_no_touched_paths() {
        let mut feed = Feed::new();
        feed.push("solo", 0, EventKind::IdeaCaptured { title: "s".into() })
            .push("solo", 1, spec(&[]))
            .push("solo", 2, EventKind::TaskReady);
        let board = board_of(&feed);
        let intel = board.intel();
        assert_eq!(intel["solo"].conflict.level, ConflictLevel::Unknown);
        assert!(intel["solo"].conflict.overlaps.is_empty());
        assert!(format_intel_line("solo", &intel["solo"]).contains("conflict unknown"));
    }

    /// Conflict risk names the overlapping paths when two open cards share a file.
    #[test]
    fn conflict_risk_names_the_overlapping_paths_when_two_open_cards_share_a_file() {
        let mut feed = Feed::new();
        feed.push("alpha", 0, EventKind::IdeaCaptured { title: "a".into() })
            .push("alpha", 1, spec(&["./src//board.rs", "src/lib.rs"]))
            .push("alpha", 2, EventKind::TaskReady)
            .push("beta", 0, EventKind::IdeaCaptured { title: "b".into() })
            .push("beta", 1, spec(&["src/board.rs"]))
            .push("beta", 2, EventKind::TaskReady);
        let board = board_of(&feed);
        let intel = board.intel();
        assert_eq!(intel["alpha"].conflict.level, ConflictLevel::Risk);
        assert_eq!(
            intel["alpha"].conflict.overlaps,
            vec![PathOverlap {
                card_id: "beta".into(),
                paths: vec!["src/board.rs".into()],
            }]
        );
        assert_eq!(intel["beta"].conflict.level, ConflictLevel::Risk);
        let line = format_intel_line("alpha", &intel["alpha"]);
        assert!(line.contains("conflict risk beta src/board.rs"), "{line}");
        assert!(!line.contains("src/lib.rs"), "{line}");
    }

    /// A merged card does not raise conflict risk against a card that is still open.
    #[test]
    fn a_merged_card_does_not_raise_conflict_risk_against_an_open_card() {
        let mut feed = Feed::new();
        feed.push("open", 0, EventKind::IdeaCaptured { title: "o".into() })
            .push("open", 1, spec(&["src/board.rs"]))
            .push("open", 2, EventKind::TaskReady)
            .push("landed", 0, EventKind::IdeaCaptured { title: "l".into() })
            .push("landed", 1, spec(&["src/board.rs"]))
            .push("landed", 2, EventKind::TaskReady)
            .push("landed", 3, started())
            .push("landed", 4, EventKind::AgentFinished)
            .push(
                "landed",
                5,
                EventKind::ReviewVerdict {
                    family: ModelFamily::OpenAi,
                    passed: true,
                    head_sha: "abc".into(),
                },
            )
            .push(
                "landed",
                6,
                EventKind::QaResult {
                    passed: true,
                    evidence: "qa".into(),
                },
            )
            .push("landed", 7, EventKind::CiResult { passed: true })
            .push("landed", 8, EventKind::MergeApproved { by: "tony".into() })
            .push("landed", 9, EventKind::Merged { sha: "def".into() });
        let board = board_of(&feed);
        let intel = board.intel();
        assert_eq!(intel["open"].conflict.level, ConflictLevel::Clear);
        assert!(intel["open"].conflict.overlaps.is_empty());
        assert_eq!(intel["landed"].conflict.level, ConflictLevel::Clear);
    }

    /// Distinct files in the same directory are not a file-level overlap.
    #[test]
    fn distinct_files_in_the_same_directory_stay_clear() {
        let mut feed = Feed::new();
        feed.push("a", 0, EventKind::IdeaCaptured { title: "a".into() })
            .push("a", 1, spec(&["src/a.rs"]))
            .push("a", 2, EventKind::TaskReady)
            .push("b", 0, EventKind::IdeaCaptured { title: "b".into() })
            .push("b", 1, spec(&["src/b.rs"]))
            .push("b", 2, EventKind::TaskReady);
        let board = board_of(&feed);
        assert_eq!(board.intel()["a"].conflict.level, ConflictLevel::Clear);
        assert_eq!(OVERLAP_WARN_AT, 1);
    }

    /// Review readiness stays not recorded until the event log has the signal.
    #[test]
    fn review_readiness_stays_not_recorded_until_the_event_log_has_the_signal() {
        let mut feed = Feed::new();
        feed.push("quiet", 0, EventKind::IdeaCaptured { title: "q".into() });
        let intel = board_of(&feed).intel();
        let review = &intel["quiet"].review;
        assert_eq!(review.agent_finished, Evidence::NotRecorded);
        assert_eq!(review.gates, Evidence::NotRecorded);
        assert_eq!(review.cross_family_review, Evidence::NotRecorded);
        assert_eq!(review.qa, Evidence::NotRecorded);
        assert_eq!(review.ci, Evidence::NotRecorded);
        let line = format_intel_line("quiet", &intel["quiet"]);
        assert!(line.contains("agent not recorded"), "{line}");
        assert!(line.contains("review not recorded"), "{line}");
        assert!(!line.contains("review recorded"), "{line}");
    }

    /// A passing gate, cross-family review, QA, and green CI are recorded readiness signals.
    #[test]
    fn a_passing_gate_cross_family_review_qa_and_green_ci_are_recorded_readiness_signals() {
        let mut feed = Feed::new();
        feed.push("ready", 0, EventKind::IdeaCaptured { title: "r".into() })
            .push("ready", 1, spec(&["src/a.rs"]))
            .push("ready", 2, EventKind::TaskReady)
            .push("ready", 3, started())
            .push("ready", 4, EventKind::AgentFinished)
            .push(
                "ready",
                5,
                EventKind::GateResult {
                    gate: "tests".into(),
                    passed: true,
                    evidence: "runs/5".into(),
                    advisory: false,
                },
            )
            .push(
                "ready",
                6,
                EventKind::GateResult {
                    gate: "style".into(),
                    passed: false,
                    evidence: "runs/6".into(),
                    advisory: true,
                },
            )
            .push(
                "ready",
                7,
                EventKind::ReviewVerdict {
                    family: ModelFamily::OpenAi,
                    passed: true,
                    head_sha: "abc".into(),
                },
            )
            .push(
                "ready",
                8,
                EventKind::QaResult {
                    passed: true,
                    evidence: "qa".into(),
                },
            )
            .push("ready", 9, EventKind::CiResult { passed: true });
        let mut intel = board_of(&feed).intel();
        let review = intel.remove("ready").unwrap().review;
        assert_eq!(review.agent_finished, Evidence::Recorded);
        assert_eq!(review.gates, Evidence::Recorded);
        assert_eq!(review.cross_family_review, Evidence::Recorded);
        assert_eq!(review.qa, Evidence::Recorded);
        assert_eq!(review.ci, Evidence::Recorded);
    }

    /// A failed gate is a failed readiness signal and is not shown as recorded.
    #[test]
    fn a_failed_gate_is_a_failed_readiness_signal_and_is_not_shown_as_recorded() {
        let mut feed = Feed::new();
        feed.push("bad", 0, EventKind::IdeaCaptured { title: "b".into() })
            .push("bad", 1, spec(&[]))
            .push("bad", 2, EventKind::TaskReady)
            .push("bad", 3, started())
            .push("bad", 4, EventKind::AgentFinished)
            .push(
                "bad",
                5,
                EventKind::GateResult {
                    gate: "tests".into(),
                    passed: false,
                    evidence: "runs/5".into(),
                    advisory: false,
                },
            );
        let intel = board_of(&feed).intel();
        assert_eq!(intel["bad"].review.gates, Evidence::Failed);
        assert_eq!(intel["bad"].review.agent_finished, Evidence::Recorded);
        let line = format_intel_line("bad", &intel["bad"]);
        assert!(line.contains("gates failed"), "{line}");
        assert!(!line.contains("gates recorded"), "{line}");
    }

    /// A same-family review is rejected, so cross-family review stays not recorded.
    #[test]
    fn a_same_family_review_leaves_cross_family_review_not_recorded() {
        let mut feed = Feed::new();
        feed.push("same", 0, EventKind::IdeaCaptured { title: "s".into() })
            .push("same", 1, spec(&[]))
            .push("same", 2, EventKind::TaskReady)
            .push("same", 3, started())
            .push("same", 4, EventKind::AgentFinished)
            .push(
                "same",
                5,
                EventKind::ReviewVerdict {
                    family: ModelFamily::Anthropic,
                    passed: true,
                    head_sha: "abc".into(),
                },
            );
        let mut board = Board::default();
        board.apply_all(&feed.out);
        assert!(!board.rejected.is_empty());
        assert_eq!(
            board.intel()["same"].review.cross_family_review,
            Evidence::NotRecorded
        );
    }

    /// A new agent_finished clears stale review readiness from the previous cycle.
    #[test]
    fn a_new_agent_finished_clears_stale_review_readiness() {
        let mut feed = Feed::new();
        feed.push("again", 0, EventKind::IdeaCaptured { title: "a".into() })
            .push("again", 1, spec(&[]))
            .push("again", 2, EventKind::TaskReady)
            .push("again", 3, started())
            .push("again", 4, EventKind::AgentFinished)
            .push(
                "again",
                5,
                EventKind::ReviewVerdict {
                    family: ModelFamily::OpenAi,
                    passed: true,
                    head_sha: "old".into(),
                },
            )
            .push(
                "again",
                6,
                EventKind::QaResult {
                    passed: false,
                    evidence: "qa".into(),
                },
            )
            .push("again", 7, EventKind::AgentFinished);
        let mut intel = board_of(&feed).intel();
        let review = intel.remove("again").unwrap().review;
        assert_eq!(review.agent_finished, Evidence::Recorded);
        assert_eq!(review.cross_family_review, Evidence::NotRecorded);
        assert_eq!(review.qa, Evidence::NotRecorded);
        assert_eq!(review.ci, Evidence::NotRecorded);
        assert_eq!(review.gates, Evidence::NotRecorded);
    }

    #[test]
    fn parse_touched_paths_reads_a_list_and_an_inline_line() {
        let text = "\
# Change
touched-paths:
- ./src//a.rs
* src/b.rs

## Later
- src/ignored.rs
";
        assert_eq!(
            parse_touched_paths(text),
            vec!["./src//a.rs".to_owned(), "src/b.rs".to_owned()]
        );
        assert_eq!(
            normalize_paths(&parse_touched_paths("Touched-paths: src/a.rs, src/b.rs\n")),
            vec!["src/a.rs".to_owned(), "src/b.rs".to_owned()]
        );
    }
}
