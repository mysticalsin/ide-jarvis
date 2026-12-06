//! Overlap scaffold for E3 (FR-8.1, FR-8.2, and the FR-8.6 assign-back stub).
//!
//! A card's spec lists the files it will touch. Before it starts, this crate
//! compares that list, plus one hop of caller edges, with every other open
//! card. The comparison is appended to [`CodeLog`]. [`CodeLog::replay`] is the
//! only way to read the result back.
//!
//! The caller graph is a fixture. [`load_mock_graph`] accepts it only when it
//! is labeled `MOCK`. This crate does not index a repository and it does not
//! call the CodeGraph service. Conflict assignment records which agent owns
//! the path and copies the base and both diffs onto an event. It does not run
//! git, start an agent, or move a board lane.
//!
//! Merge queue, CI routing, and integration branches are out of this crate.
//! Adapters do not write these events. A later `jarvisd` maps them.

#![forbid(unsafe_code)]

mod graph;
mod log;
mod project;
mod propose;
mod spec;

pub use graph::{load_mock_graph, CodeGraph};
pub use log::{CodeEvent, CodeKind, CodeLog, LogError, OverlapPeer};
pub use project::{
    overlap_per_ten_thousand, AssignedConflict, CardState, Hold, OverlapProjection,
    ProjectRejection,
};
pub use propose::{
    load_conflict_fixture, propose_claim, propose_close, propose_conflict, propose_release,
    propose_start, ClaimPolicy, ClaimRequest, CloseRequest, ConflictFixture, ConflictReport,
    ProposeError, ReleaseRequest, StartRequest,
};
pub use spec::{normalize_repo_path, parse_touched_paths};
