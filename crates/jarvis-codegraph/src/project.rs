//! Fold of the overlap log.
//!
//! Replaying the same events produces the same projection. The fold does not
//! read a graph and does not talk to git. An event that would break a claim
//! rule is recorded on `rejected` and does not change holds.

use std::collections::{BTreeMap, BTreeSet};

use crate::log::{CodeEvent, CodeKind, OverlapPeer};

/// `shared * 10_000 / total`, integer division. Zero when `total` is zero.
pub fn overlap_per_ten_thousand(shared: usize, total: usize) -> u32 {
    if total == 0 {
        return 0;
    }
    ((shared as u64 * 10_000) / total as u64) as u32
}

/// Paths and module prefixes a card currently holds.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Hold {
    pub paths: BTreeSet<String>,
    pub modules: BTreeSet<String>,
}

/// A conflict handed back to the owning card. The texts are the fixture inputs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssignedConflict {
    pub path: String,
    pub base: String,
    pub ours: String,
    pub theirs: String,
    pub label: String,
    pub return_lane: String,
}

/// One card, as far as overlap and claims are concerned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardState {
    pub id: String,
    pub spec_ref: Option<String>,
    pub touched: BTreeSet<String>,
    pub expanded: BTreeSet<String>,
    pub hold: Hold,
    pub waiting_holders: BTreeSet<String>,
    pub waiting_paths: BTreeSet<String>,
    pub waiting_modules: BTreeSet<String>,
    pub sequenced_after: BTreeSet<String>,
    pub sequenced_paths: BTreeSet<String>,
    pub sequenced_modules: BTreeSet<String>,
    pub closed: bool,
    pub threshold_per_ten_thousand: Option<u32>,
    pub overlaps: Vec<OverlapPeer>,
    pub warned: bool,
    pub graph_label: Option<String>,
    pub conflicts: Vec<AssignedConflict>,
}

impl CardState {
    fn new(id: &str) -> Self {
        Self {
            id: id.to_string(),
            spec_ref: None,
            touched: BTreeSet::new(),
            expanded: BTreeSet::new(),
            hold: Hold::default(),
            waiting_holders: BTreeSet::new(),
            waiting_paths: BTreeSet::new(),
            waiting_modules: BTreeSet::new(),
            sequenced_after: BTreeSet::new(),
            sequenced_paths: BTreeSet::new(),
            sequenced_modules: BTreeSet::new(),
            closed: false,
            threshold_per_ten_thousand: None,
            overlaps: Vec::new(),
            warned: false,
            graph_label: None,
            conflicts: Vec::new(),
        }
    }

    pub fn is_open(&self) -> bool {
        !self.closed && !self.touched.is_empty()
    }
}

/// Why an event was left out of the fold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectRejection {
    AlreadyRecorded,
    EmptyClaim,
    ClaimHeld { path: String, holder: String },
    ReleaseWithoutClaim { path: String },
    WaitWithoutHolder { holder: String },
    UnknownCard,
    MockLabelRequired,
    ReturnLane,
    ConflictOwnerMismatch { path: String },
}

/// Current overlap and claim picture.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OverlapProjection {
    pub cards: BTreeMap<String, CardState>,
    /// Sequence decisions in the order they were accepted.
    pub sequence_order: Vec<String>,
    pub rejected: Vec<(String, ProjectRejection)>,
}

impl OverlapProjection {
    /// Cards that currently cover `path`, sorted by card id.
    pub fn holders(&self, path: &str) -> Vec<&str> {
        self.cards
            .values()
            .filter(|card| !card.closed && covers_path(&card.hold, path))
            .map(|card| card.id.as_str())
            .collect()
    }

    /// First sequenced card for `path` once nobody holds it.
    pub fn ready_sequenced(&self, path: &str) -> Option<&str> {
        if !self.holders(path).is_empty() {
            return None;
        }
        self.sequence_order.iter().find_map(|id| {
            let card = self.cards.get(id)?;
            if card.closed {
                return None;
            }
            let waiting = card.sequenced_paths.contains(path)
                || card
                    .sequenced_modules
                    .iter()
                    .any(|module| under_module(path, module));
            waiting.then_some(card.id.as_str())
        })
    }

    /// Lines a screen can show. Each one starts with `MOCK `.
    ///
    /// The rules behind the lines are executed. The prefix is there because
    /// the caller graph is a fixture and no repository lock or agent is live.
    pub fn mock_lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        for card in self.cards.values() {
            for peer in &card.overlaps {
                let shared = peer.shared_paths.join(", ");
                let threshold = card.threshold_per_ten_thousand.unwrap_or(0);
                let kind = if peer.overlap_per_ten_thousand > threshold {
                    "overlap warning"
                } else {
                    "overlap"
                };
                lines.push(format!(
                    "MOCK {kind}: {} shares {shared} with {} ({}/10000, threshold {threshold}/10000)",
                    card.id, peer.card_id, peer.overlap_per_ten_thousand
                ));
            }
            if !card.waiting_holders.is_empty() {
                lines.push(format!(
                    "MOCK claim waiting: {} waits on {} for {}",
                    card.id,
                    join_set(&card.waiting_holders),
                    join_claim(&card.waiting_paths, &card.waiting_modules)
                ));
            }
            if !card.sequenced_after.is_empty() {
                lines.push(format!(
                    "MOCK claim sequenced: {} after {} for {}",
                    card.id,
                    join_set(&card.sequenced_after),
                    join_claim(&card.sequenced_paths, &card.sequenced_modules)
                ));
            }
            if !card.hold.paths.is_empty() || !card.hold.modules.is_empty() {
                lines.push(format!(
                    "MOCK file claim: {} holds {}",
                    card.id,
                    join_claim(&card.hold.paths, &card.hold.modules)
                ));
            }
            for conflict in &card.conflicts {
                lines.push(format!(
                    "MOCK conflict assigned back to {} on {}; return lane {}",
                    card.id, conflict.path, conflict.return_lane
                ));
            }
        }
        lines
    }
}

pub(crate) fn replay(events: &[CodeEvent]) -> OverlapProjection {
    let mut projection = OverlapProjection::default();
    for event in events {
        apply(&mut projection, event);
    }
    projection
}

fn apply(projection: &mut OverlapProjection, event: &CodeEvent) {
    match &event.kind {
        CodeKind::SpecTouchedPathsRecorded { spec_ref, paths } => {
            if let Some(card) = projection.cards.get(&event.card_id) {
                if !card.touched.is_empty() {
                    reject(projection, event, ProjectRejection::AlreadyRecorded);
                    return;
                }
            }
            let card = card_mut(projection, &event.card_id);
            card.spec_ref = Some(spec_ref.clone());
            card.touched = paths.iter().cloned().collect();
        }
        CodeKind::OverlapPredicted {
            graph_label,
            expanded_paths,
            overlaps,
            threshold_per_ten_thousand,
            warned,
        } => {
            if graph_label != "MOCK" {
                reject(projection, event, ProjectRejection::MockLabelRequired);
                return;
            }
            let Some(card) = projection.cards.get(&event.card_id) else {
                reject(projection, event, ProjectRejection::UnknownCard);
                return;
            };
            if card.touched.is_empty() {
                reject(projection, event, ProjectRejection::UnknownCard);
                return;
            }
            let card = card_mut(projection, &event.card_id);
            card.graph_label = Some(graph_label.clone());
            card.expanded = expanded_paths.iter().cloned().collect();
            card.overlaps = overlaps.clone();
            card.threshold_per_ten_thousand = Some(*threshold_per_ten_thousand);
            card.warned = *warned;
        }
        CodeKind::FilesClaimed { paths, modules } => {
            let paths = to_set(paths);
            let modules = to_set(modules);
            if paths.is_empty() && modules.is_empty() {
                reject(projection, event, ProjectRejection::EmptyClaim);
                return;
            }
            if let Some((path, holder)) =
                first_hold_conflict(projection, &event.card_id, &paths, &modules)
            {
                reject(
                    projection,
                    event,
                    ProjectRejection::ClaimHeld { path, holder },
                );
                return;
            }
            let card = card_mut(projection, &event.card_id);
            for path in &paths {
                card.waiting_paths.remove(path);
                card.sequenced_paths.remove(path);
            }
            for module in &modules {
                card.waiting_modules.remove(module);
                card.sequenced_modules.remove(module);
            }
            if card.waiting_paths.is_empty() && card.waiting_modules.is_empty() {
                card.waiting_holders.clear();
            }
            if card.sequenced_paths.is_empty() && card.sequenced_modules.is_empty() {
                card.sequenced_after.clear();
            }
            card.hold.paths.extend(paths);
            card.hold.modules.extend(modules);
        }
        CodeKind::ClaimWaiting {
            holders,
            paths,
            modules,
        } => {
            if !holders_cover(projection, holders, paths, modules) {
                let holder = holders.first().cloned().unwrap_or_default();
                reject(
                    projection,
                    event,
                    ProjectRejection::WaitWithoutHolder { holder },
                );
                return;
            }
            let card = card_mut(projection, &event.card_id);
            card.waiting_holders = to_set(holders);
            card.waiting_paths = to_set(paths);
            card.waiting_modules = to_set(modules);
        }
        CodeKind::ClaimSequenced {
            after,
            paths,
            modules,
        } => {
            if !holders_cover(projection, after, paths, modules) {
                let holder = after.first().cloned().unwrap_or_default();
                reject(
                    projection,
                    event,
                    ProjectRejection::WaitWithoutHolder { holder },
                );
                return;
            }
            if !projection
                .sequence_order
                .iter()
                .any(|id| id == &event.card_id)
            {
                projection.sequence_order.push(event.card_id.clone());
            }
            let card = card_mut(projection, &event.card_id);
            card.sequenced_after = to_set(after);
            card.sequenced_paths = to_set(paths);
            card.sequenced_modules = to_set(modules);
        }
        CodeKind::ClaimReleased { paths, modules } => {
            let Some(card) = projection.cards.get(&event.card_id) else {
                reject(projection, event, ProjectRejection::UnknownCard);
                return;
            };
            if let Some(path) = paths.iter().find(|path| !card.hold.paths.contains(*path)) {
                reject(
                    projection,
                    event,
                    ProjectRejection::ReleaseWithoutClaim { path: path.clone() },
                );
                return;
            }
            if let Some(module) = modules
                .iter()
                .find(|module| !card.hold.modules.contains(*module))
            {
                reject(
                    projection,
                    event,
                    ProjectRejection::ReleaseWithoutClaim {
                        path: module.clone(),
                    },
                );
                return;
            }
            let card = card_mut(projection, &event.card_id);
            for path in paths {
                card.hold.paths.remove(path);
            }
            for module in modules {
                card.hold.modules.remove(module);
            }
        }
        CodeKind::CardClosed { .. } => {
            if !projection.cards.contains_key(&event.card_id) {
                reject(projection, event, ProjectRejection::UnknownCard);
                return;
            }
            let card = card_mut(projection, &event.card_id);
            card.closed = true;
            card.hold = Hold::default();
        }
        CodeKind::ConflictAssigned {
            path,
            base,
            ours,
            theirs,
            label,
            return_lane,
        } => {
            if label != "MOCK" {
                reject(projection, event, ProjectRejection::MockLabelRequired);
                return;
            }
            if return_lane != "working" {
                reject(projection, event, ProjectRejection::ReturnLane);
                return;
            }
            let Some(card) = projection.cards.get(&event.card_id) else {
                reject(projection, event, ProjectRejection::UnknownCard);
                return;
            };
            if card.closed || !covers_path(&card.hold, path) {
                reject(
                    projection,
                    event,
                    ProjectRejection::ConflictOwnerMismatch { path: path.clone() },
                );
                return;
            }
            let card = card_mut(projection, &event.card_id);
            card.conflicts.push(AssignedConflict {
                path: path.clone(),
                base: base.clone(),
                ours: ours.clone(),
                theirs: theirs.clone(),
                label: label.clone(),
                return_lane: return_lane.clone(),
            });
        }
    }
}

fn reject(projection: &mut OverlapProjection, event: &CodeEvent, reason: ProjectRejection) {
    projection.rejected.push((event.id.clone(), reason));
}

fn card_mut<'a>(projection: &'a mut OverlapProjection, id: &str) -> &'a mut CardState {
    projection
        .cards
        .entry(id.to_string())
        .or_insert_with(|| CardState::new(id))
}

fn to_set(values: &[String]) -> BTreeSet<String> {
    values.iter().cloned().collect()
}

pub(crate) fn under_module(path: &str, module: &str) -> bool {
    match path.strip_prefix(module) {
        Some("") => true,
        Some(rest) => rest.starts_with('/'),
        None => false,
    }
}

pub(crate) fn covers_path(hold: &Hold, path: &str) -> bool {
    hold.paths.contains(path) || hold.modules.iter().any(|module| under_module(path, module))
}

pub(crate) fn holds_conflict(
    hold: &Hold,
    paths: &BTreeSet<String>,
    modules: &BTreeSet<String>,
) -> bool {
    paths.iter().any(|path| covers_path(hold, path))
        || modules.iter().any(|module| {
            hold.paths.iter().any(|path| under_module(path, module))
                || hold.modules.iter().any(|existing| {
                    under_module(existing, module) || under_module(module, existing)
                })
        })
}

fn first_hold_conflict(
    projection: &OverlapProjection,
    self_id: &str,
    paths: &BTreeSet<String>,
    modules: &BTreeSet<String>,
) -> Option<(String, String)> {
    for card in projection.cards.values() {
        if card.id == self_id || card.closed || !holds_conflict(&card.hold, paths, modules) {
            continue;
        }
        if let Some(path) = paths.iter().find(|path| covers_path(&card.hold, path)) {
            return Some((path.clone(), card.id.clone()));
        }
        if let Some(module) = modules.iter().find(|module| {
            holds_conflict(
                &card.hold,
                &BTreeSet::new(),
                &BTreeSet::from([(*module).clone()]),
            )
        }) {
            return Some((module.clone(), card.id.clone()));
        }
    }
    None
}

fn holders_cover(
    projection: &OverlapProjection,
    holders: &[String],
    paths: &[String],
    modules: &[String],
) -> bool {
    if holders.is_empty() || (paths.is_empty() && modules.is_empty()) {
        return false;
    }
    let paths = to_set(paths);
    let modules = to_set(modules);
    holders.iter().all(|holder| {
        projection
            .cards
            .get(holder)
            .is_some_and(|card| !card.closed && holds_conflict(&card.hold, &paths, &modules))
    })
}

fn join_set(values: &BTreeSet<String>) -> String {
    values.iter().cloned().collect::<Vec<_>>().join(", ")
}

fn join_claim(paths: &BTreeSet<String>, modules: &BTreeSet<String>) -> String {
    let mut parts = Vec::new();
    if !paths.is_empty() {
        parts.push(join_set(paths));
    }
    if !modules.is_empty() {
        parts.push(format!("modules {}", join_set(modules)));
    }
    if parts.is_empty() {
        "(nothing)".to_string()
    } else {
        parts.join("; ")
    }
}
