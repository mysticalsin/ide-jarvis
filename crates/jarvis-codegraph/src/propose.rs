//! Turn a spec, the fixture graph, and the current log into the next events.
//!
//! The functions do not append. The caller appends, which keeps the log
//! append-only and makes a rejected proposal a no-op.

use std::collections::BTreeSet;

use serde::Deserialize;

use crate::graph::CodeGraph;
use crate::log::{CodeEvent, CodeKind, CodeLog, OverlapPeer};
use crate::project::{self, overlap_per_ten_thousand};
use crate::spec::{normalize_repo_path, parse_touched_paths};

/// What a second card does when the path it needs is already claimed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimPolicy {
    /// The card waits. It does not take the path.
    Wait,
    /// The card is ordered after the holders. It does not take the path yet.
    Sequence,
}

/// Record touched paths, predict overlap, then claim or wait.
pub struct StartRequest<'a> {
    pub org_id: &'a str,
    pub project_id: &'a str,
    pub card_id: &'a str,
    pub spec_ref: &'a str,
    pub spec_markdown: &'a str,
    pub policy: ClaimPolicy,
    pub threshold_per_ten_thousand: u32,
    pub ts_ms: i64,
    pub id_prefix: &'a str,
}

/// Claim paths or module prefixes for a card that already exists or is new.
pub struct ClaimRequest<'a> {
    pub org_id: &'a str,
    pub project_id: &'a str,
    pub card_id: &'a str,
    pub paths: &'a [&'a str],
    pub modules: &'a [&'a str],
    pub policy: ClaimPolicy,
    pub ts_ms: i64,
    pub id_prefix: &'a str,
}

/// Give paths or modules back so the next sequenced card can take them.
pub struct ReleaseRequest<'a> {
    pub org_id: &'a str,
    pub project_id: &'a str,
    pub card_id: &'a str,
    pub paths: &'a [&'a str],
    pub modules: &'a [&'a str],
    pub ts_ms: i64,
    pub id: &'a str,
}

/// Drop a card's holds and remove it from the open set.
pub struct CloseRequest<'a> {
    pub org_id: &'a str,
    pub project_id: &'a str,
    pub card_id: &'a str,
    pub reason: &'a str,
    pub ts_ms: i64,
    pub id: &'a str,
}

/// A rebase conflict handed to the owner. The strings are copied, not merged.
pub struct ConflictReport<'a> {
    pub org_id: &'a str,
    pub project_id: &'a str,
    pub path: &'a str,
    pub base: &'a str,
    pub ours: &'a str,
    pub theirs: &'a str,
    pub ts_ms: i64,
    pub id: &'a str,
}

/// A conflict fixture. `label` must be `MOCK`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConflictFixture {
    pub label: String,
    pub note: String,
    pub path: String,
    pub base: String,
    pub ours: String,
    pub theirs: String,
}

/// Why a proposal was not produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProposeError {
    Spec(String),
    Closed { card_id: String },
    AlreadyRecorded { card_id: String },
    NoOwner { path: String },
    AmbiguousOwner { path: String, holders: Vec<String> },
    EmptyClaim,
    NotHeld { card_id: String, path: String },
    UnknownCard { card_id: String },
}

impl std::fmt::Display for ProposeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProposeError::Spec(message) => write!(f, "{message}"),
            ProposeError::Closed { card_id } => write!(f, "card {card_id} is closed"),
            ProposeError::AlreadyRecorded { card_id } => {
                write!(f, "card {card_id} already recorded touched paths")
            }
            ProposeError::NoOwner { path } => write!(f, "no claim holder for {path}"),
            ProposeError::AmbiguousOwner { path, holders } => {
                write!(f, "more than one holder for {path}: {}", holders.join(", "))
            }
            ProposeError::EmptyClaim => write!(f, "claim has no paths or modules"),
            ProposeError::NotHeld { card_id, path } => {
                write!(f, "card {card_id} does not hold {path}")
            }
            ProposeError::UnknownCard { card_id } => write!(f, "unknown card {card_id}"),
        }
    }
}

impl std::error::Error for ProposeError {}

/// Load a conflict fixture. Refuses a document that is not labeled `MOCK`.
pub fn load_conflict_fixture(json: &str) -> Result<ConflictFixture, String> {
    let fixture: ConflictFixture = serde_json::from_str(json).map_err(|err| err.to_string())?;
    if fixture.label != "MOCK" {
        return Err(format!(
            "conflict fixture label must be MOCK, found {}",
            fixture.label
        ));
    }
    if !fixture.note.contains("MOCK") {
        return Err("conflict fixture note must contain MOCK".into());
    }
    normalize_repo_path(&fixture.path)?;
    Ok(fixture)
}

/// FR-8.1 and the claim half of FR-8.2 for the spec's touched paths.
pub fn propose_start(
    log: &CodeLog,
    graph: &CodeGraph,
    request: &StartRequest<'_>,
) -> Result<Vec<CodeEvent>, ProposeError> {
    if graph.label != "MOCK" {
        return Err(ProposeError::Spec("code graph label must be MOCK".into()));
    }
    let touched = parse_touched_paths(request.spec_markdown).map_err(ProposeError::Spec)?;
    let projection = log.replay();
    if let Some(card) = projection.cards.get(request.card_id) {
        if card.closed {
            return Err(ProposeError::Closed {
                card_id: request.card_id.to_string(),
            });
        }
        if !card.touched.is_empty() {
            return Err(ProposeError::AlreadyRecorded {
                card_id: request.card_id.to_string(),
            });
        }
    }
    let expanded = graph.expand(&touched);
    let mut overlaps = Vec::new();
    for card in projection.cards.values() {
        if !card.is_open() {
            continue;
        }
        let other = graph.expand(&card.touched);
        let shared: Vec<String> = expanded.intersection(&other).cloned().collect();
        if shared.is_empty() {
            continue;
        }
        overlaps.push(OverlapPeer {
            card_id: card.id.clone(),
            overlap_per_ten_thousand: overlap_per_ten_thousand(shared.len(), expanded.len()),
            shared_paths: shared,
        });
    }
    overlaps.sort_by(|left, right| left.card_id.cmp(&right.card_id));
    let warned = overlaps
        .iter()
        .any(|peer| peer.overlap_per_ten_thousand > request.threshold_per_ten_thousand);
    let mut writer = Writer::new(
        log,
        request.org_id,
        request.project_id,
        request.card_id,
        request.ts_ms,
        request.id_prefix,
    );
    writer.push(CodeKind::SpecTouchedPathsRecorded {
        spec_ref: request.spec_ref.to_string(),
        paths: touched.iter().cloned().collect(),
    });
    writer.push(CodeKind::OverlapPredicted {
        graph_label: graph.label.clone(),
        expanded_paths: expanded.iter().cloned().collect(),
        overlaps,
        threshold_per_ten_thousand: request.threshold_per_ten_thousand,
        warned,
    });
    let decision = claim_decision(
        &projection,
        request.card_id,
        &touched,
        &BTreeSet::new(),
        request.policy,
    )?;
    if let Some(kind) = decision {
        writer.push(kind);
    }
    Ok(writer.events)
}

/// FR-8.2 for an explicit path or module claim.
pub fn propose_claim(
    log: &CodeLog,
    request: &ClaimRequest<'_>,
) -> Result<Vec<CodeEvent>, ProposeError> {
    let paths = normalize_all(request.paths)?;
    let modules = normalize_all(request.modules)?;
    if paths.is_empty() && modules.is_empty() {
        return Err(ProposeError::EmptyClaim);
    }
    let projection = log.replay();
    if let Some(card) = projection.cards.get(request.card_id) {
        if card.closed {
            return Err(ProposeError::Closed {
                card_id: request.card_id.to_string(),
            });
        }
    }
    let paths = subtract_held(&projection, request.card_id, &paths, true);
    let modules = subtract_held(&projection, request.card_id, &modules, false);
    if paths.is_empty() && modules.is_empty() {
        return Ok(Vec::new());
    }
    let Some(kind) = claim_decision(
        &projection,
        request.card_id,
        &paths,
        &modules,
        request.policy,
    )?
    else {
        return Ok(Vec::new());
    };
    let mut writer = Writer::new(
        log,
        request.org_id,
        request.project_id,
        request.card_id,
        request.ts_ms,
        request.id_prefix,
    );
    writer.push(kind);
    Ok(writer.events)
}

pub fn propose_release(
    log: &CodeLog,
    request: &ReleaseRequest<'_>,
) -> Result<CodeEvent, ProposeError> {
    let paths = normalize_all(request.paths)?;
    let modules = normalize_all(request.modules)?;
    if paths.is_empty() && modules.is_empty() {
        return Err(ProposeError::EmptyClaim);
    }
    let projection = log.replay();
    let Some(card) = projection.cards.get(request.card_id) else {
        return Err(ProposeError::UnknownCard {
            card_id: request.card_id.to_string(),
        });
    };
    for path in &paths {
        if !card.hold.paths.contains(path) {
            return Err(ProposeError::NotHeld {
                card_id: request.card_id.to_string(),
                path: path.clone(),
            });
        }
    }
    for module in &modules {
        if !card.hold.modules.contains(module) {
            return Err(ProposeError::NotHeld {
                card_id: request.card_id.to_string(),
                path: module.clone(),
            });
        }
    }
    Ok(event(
        request.id,
        next_seq(log, request.card_id),
        request.ts_ms,
        request.org_id,
        request.project_id,
        request.card_id,
        CodeKind::ClaimReleased {
            paths: paths.into_iter().collect(),
            modules: modules.into_iter().collect(),
        },
    ))
}

pub fn propose_close(log: &CodeLog, request: &CloseRequest<'_>) -> Result<CodeEvent, ProposeError> {
    let projection = log.replay();
    let Some(card) = projection.cards.get(request.card_id) else {
        return Err(ProposeError::UnknownCard {
            card_id: request.card_id.to_string(),
        });
    };
    if card.closed {
        return Err(ProposeError::Closed {
            card_id: request.card_id.to_string(),
        });
    }
    Ok(event(
        request.id,
        next_seq(log, request.card_id),
        request.ts_ms,
        request.org_id,
        request.project_id,
        request.card_id,
        CodeKind::CardClosed {
            reason: request.reason.to_string(),
        },
    ))
}

/// FR-8.6 stub. The owner is the card that holds the path. The event carries
/// the base and both diffs and is labeled `MOCK`.
pub fn propose_conflict(
    log: &CodeLog,
    report: &ConflictReport<'_>,
) -> Result<CodeEvent, ProposeError> {
    let path = normalize_repo_path(report.path).map_err(ProposeError::Spec)?;
    let projection = log.replay();
    let holders: Vec<String> = projection
        .holders(&path)
        .iter()
        .map(|holder| (*holder).to_string())
        .collect();
    let owner = match holders.as_slice() {
        [] => {
            return Err(ProposeError::NoOwner { path });
        }
        [one] => one.clone(),
        _ => {
            return Err(ProposeError::AmbiguousOwner { path, holders });
        }
    };
    Ok(event(
        report.id,
        next_seq(log, &owner),
        report.ts_ms,
        report.org_id,
        report.project_id,
        &owner,
        CodeKind::ConflictAssigned {
            path,
            base: report.base.to_string(),
            ours: report.ours.to_string(),
            theirs: report.theirs.to_string(),
            label: "MOCK".to_string(),
            return_lane: "working".to_string(),
        },
    ))
}

fn claim_decision(
    projection: &project::OverlapProjection,
    card_id: &str,
    paths: &BTreeSet<String>,
    modules: &BTreeSet<String>,
    policy: ClaimPolicy,
) -> Result<Option<CodeKind>, ProposeError> {
    if paths.is_empty() && modules.is_empty() {
        return Ok(None);
    }
    let holders = blockers(projection, card_id, paths, modules);
    if holders.is_empty() {
        return Ok(Some(CodeKind::FilesClaimed {
            paths: paths.iter().cloned().collect(),
            modules: modules.iter().cloned().collect(),
        }));
    }
    let blocked_paths = paths
        .iter()
        .filter(|path| {
            projection.cards.values().any(|card| {
                card.id != card_id && !card.closed && project::covers_path(&card.hold, path)
            })
        })
        .cloned()
        .collect::<BTreeSet<_>>();
    let blocked_modules = modules
        .iter()
        .filter(|module| {
            let one = BTreeSet::from([(*module).clone()]);
            projection.cards.values().any(|card| {
                card.id != card_id
                    && !card.closed
                    && project::holds_conflict(&card.hold, &BTreeSet::new(), &one)
            })
        })
        .cloned()
        .collect::<BTreeSet<_>>();
    let kind = match policy {
        ClaimPolicy::Wait => CodeKind::ClaimWaiting {
            holders,
            paths: blocked_paths.into_iter().collect(),
            modules: blocked_modules.into_iter().collect(),
        },
        ClaimPolicy::Sequence => CodeKind::ClaimSequenced {
            after: holders,
            paths: blocked_paths.into_iter().collect(),
            modules: blocked_modules.into_iter().collect(),
        },
    };
    Ok(Some(kind))
}

fn blockers(
    projection: &project::OverlapProjection,
    self_id: &str,
    paths: &BTreeSet<String>,
    modules: &BTreeSet<String>,
) -> Vec<String> {
    projection
        .cards
        .values()
        .filter(|card| {
            card.id != self_id
                && !card.closed
                && project::holds_conflict(&card.hold, paths, modules)
        })
        .map(|card| card.id.clone())
        .collect()
}

fn subtract_held(
    projection: &project::OverlapProjection,
    card_id: &str,
    requested: &BTreeSet<String>,
    paths: bool,
) -> BTreeSet<String> {
    let Some(card) = projection.cards.get(card_id) else {
        return requested.clone();
    };
    requested
        .iter()
        .filter(|item| {
            if paths {
                !card.hold.paths.contains(*item)
            } else {
                !card.hold.modules.contains(*item)
            }
        })
        .cloned()
        .collect()
}

fn normalize_all(raw: &[&str]) -> Result<BTreeSet<String>, ProposeError> {
    let mut out = BTreeSet::new();
    for item in raw {
        out.insert(normalize_repo_path(item).map_err(ProposeError::Spec)?);
    }
    Ok(out)
}

fn next_seq(log: &CodeLog, card_id: &str) -> u64 {
    log.events()
        .iter()
        .filter(|event| event.card_id == card_id)
        .map(|event| event.seq)
        .max()
        .unwrap_or(0)
        + 1
}

fn event(
    id: &str,
    seq: u64,
    ts_ms: i64,
    org_id: &str,
    project_id: &str,
    card_id: &str,
    kind: CodeKind,
) -> CodeEvent {
    CodeEvent {
        id: id.to_string(),
        seq,
        ts_ms,
        org_id: org_id.to_string(),
        project_id: project_id.to_string(),
        card_id: card_id.to_string(),
        kind,
    }
}

struct Writer<'a> {
    org_id: &'a str,
    project_id: &'a str,
    card_id: &'a str,
    ts_ms: i64,
    prefix: &'a str,
    seq: u64,
    n: u32,
    events: Vec<CodeEvent>,
}

impl<'a> Writer<'a> {
    fn new(
        log: &CodeLog,
        org_id: &'a str,
        project_id: &'a str,
        card_id: &'a str,
        ts_ms: i64,
        prefix: &'a str,
    ) -> Self {
        Self {
            org_id,
            project_id,
            card_id,
            ts_ms,
            prefix,
            seq: next_seq(log, card_id),
            n: 0,
            events: Vec::new(),
        }
    }

    fn push(&mut self, kind: CodeKind) {
        self.n += 1;
        let id = format!("{}-{}", self.prefix, self.n);
        let seq = self.seq;
        self.seq += 1;
        self.events.push(event(
            &id,
            seq,
            self.ts_ms,
            self.org_id,
            self.project_id,
            self.card_id,
            kind,
        ));
    }
}
