//! Catalog of the jarvisd gates in `docs/pack/RUST_AND_SPEED.md`.
//!
//! Each limit is the figure written in that note or, for the terminal byte
//! rate, the same 50_000_000 byte count US-008 already uses for "50 MB".
//! None of these constants is a measurement of this build.

use serde::{Deserialize, Serialize};

/// Document the checks are read from.
pub const SOURCE: &str = "docs/pack/RUST_AND_SPEED.md";

/// Board-update target: p95 strictly under this many milliseconds.
pub const BOARD_UPDATE_P95_LIMIT_MS: u64 = 250;

/// The board-update gate is stated at this many concurrent agents.
pub const BOARD_UPDATE_MIN_AGENTS: u64 = 20;

/// Terminal throughput target. Decimal 50 MB, matching the US-008 payload.
pub const PTY_MIN_BYTES_PER_SECOND: u64 = 50_000_000;

/// Diff workload size named in the file-watching row.
pub const DIFF_MIN_FILES: u64 = 10_000;

/// Gate-runner replay size named in the gate-runner row.
pub const GATE_REPLAY_MIN_RUNS: u64 = 100;

/// One jarvisd row from the "What goes in Rust" table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BudgetId {
    #[serde(rename = "event_log_board_p95")]
    EventLogBoardP95,
    #[serde(rename = "pty_streams")]
    PtyStreams,
    #[serde(rename = "diff_10k_worktree")]
    Diff10kWorktree,
    #[serde(rename = "workspace_restore")]
    WorkspaceRestore,
    #[serde(rename = "gate_replay")]
    GateReplay,
    #[serde(rename = "line_checks")]
    LineChecks,
}

impl BudgetId {
    pub const ALL: [BudgetId; 6] = [
        BudgetId::EventLogBoardP95,
        BudgetId::PtyStreams,
        BudgetId::Diff10kWorktree,
        BudgetId::WorkspaceRestore,
        BudgetId::GateReplay,
        BudgetId::LineChecks,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            BudgetId::EventLogBoardP95 => "event_log_board_p95",
            BudgetId::PtyStreams => "pty_streams",
            BudgetId::Diff10kWorktree => "diff_10k_worktree",
            BudgetId::WorkspaceRestore => "workspace_restore",
            BudgetId::GateReplay => "gate_replay",
            BudgetId::LineChecks => "line_checks",
        }
    }

    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|id| id.as_str() == raw)
    }

    #[must_use]
    pub const fn component(self) -> &'static str {
        match self {
            BudgetId::EventLogBoardP95 => "event_log",
            BudgetId::PtyStreams => "pty",
            BudgetId::Diff10kWorktree => "diff",
            BudgetId::WorkspaceRestore => "workspace",
            BudgetId::GateReplay => "gate_runner",
            BudgetId::LineChecks => "line_checks",
        }
    }

    /// Gate text from the "Gate before switching" column.
    #[must_use]
    pub const fn gate(self) -> &'static str {
        match self {
            BudgetId::EventLogBoardP95 => {
                "Board update p95 < 250 ms at 20 agents (benchmark in repo)"
            }
            BudgetId::PtyStreams => "50 MB/s on one pane without UI freeze",
            BudgetId::Diff10kWorktree => "Diff of a 10k-file worktree under budget",
            BudgetId::WorkspaceRestore => "Isolation tests + restore time measured",
            BudgetId::GateReplay => "Same verdicts as the factory's gates.py on 100 recorded runs",
            BudgetId::LineChecks => "fast-anything replay: identical findings, faster",
        }
    }

    /// Numeric ceiling or floor, when the note states one.
    #[must_use]
    pub const fn limit(self) -> Option<Limit> {
        match self {
            BudgetId::EventLogBoardP95 => Some(Limit {
                op: "lt",
                value: BOARD_UPDATE_P95_LIMIT_MS,
                unit: "ms",
            }),
            BudgetId::PtyStreams => Some(Limit {
                op: "gte",
                value: PTY_MIN_BYTES_PER_SECOND,
                unit: "bytes_per_second",
            }),
            BudgetId::Diff10kWorktree
            | BudgetId::WorkspaceRestore
            | BudgetId::GateReplay
            | BudgetId::LineChecks => None,
        }
    }
}

/// A numeric target copied from the spec. It is not a measured reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Limit {
    pub op: &'static str,
    pub value: u64,
    pub unit: &'static str,
}

/// Nearest-rank p95. Sort ascending and take index `ceil(0.95 * n) - 1`.
///
/// This is the index rule recorded in `docs/adr/ADR-013-editor.md`. An empty
/// slice has no percentile.
#[must_use]
pub fn nearest_rank_p95(samples: &[u64]) -> Option<u64> {
    if samples.is_empty() {
        return None;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    let index = nearest_rank_index(sorted.len());
    Some(sorted[index])
}

fn nearest_rank_index(n: usize) -> usize {
    debug_assert!(n > 0);
    let width = n as u128;
    let rank = (width * 95).div_ceil(100);
    usize::try_from(rank - 1).unwrap_or(n.saturating_sub(1))
}
