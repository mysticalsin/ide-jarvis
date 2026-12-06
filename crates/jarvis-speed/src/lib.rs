//! Performance budget checks for the jarvisd rows in `docs/pack/RUST_AND_SPEED.md`.
//!
//! The numbers in that note are targets. [`Ledger::report`] starts at
//! [`Verdict::NotMeasured`] and stays there until a caller submits a sample.
//! A submitted sample is compared with the written gate. This crate does not
//! time the daemon, run a terminal, diff a worktree, or replay factory gates.
//!
//! Nothing here writes the event log. The crate does not depend on
//! `jarvis-store`, `jarvis-events`, or `jarvis-board`. `jarvisd` serves the
//! report on `GET /v1/speed/budgets` and does not append it.

#![forbid(unsafe_code)]

mod budget;
mod cache;
mod check;

pub use budget::{
    nearest_rank_p95, BudgetId, Limit, BOARD_UPDATE_MIN_AGENTS, BOARD_UPDATE_P95_LIMIT_MS,
    DIFF_MIN_FILES, GATE_REPLAY_MIN_RUNS, PTY_MIN_BYTES_PER_SECOND, SOURCE,
};
pub use cache::{CacheError, CacheHit, GateCache, StoredGate};
pub use check::{
    parse_sample, suite_cleared, BudgetCheck, Ledger, Sample, SampleError, SpeedReport, Verdict,
    REPORT_NOTE,
};
