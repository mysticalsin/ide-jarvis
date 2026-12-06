//! Compare a submitted sample with one written gate.
//!
//! [`Ledger::report`] is the only constructor of a suite result. An empty
//! ledger is not cleared.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::budget::{
    nearest_rank_p95, BudgetId, Limit, BOARD_UPDATE_MIN_AGENTS, BOARD_UPDATE_P95_LIMIT_MS,
    DIFF_MIN_FILES, GATE_REPLAY_MIN_RUNS, PTY_MIN_BYTES_PER_SECOND, SOURCE,
};

/// Shown on every report so a target is not read as a measurement.
pub const REPORT_NOTE: &str = "Targets from RUST_AND_SPEED.md. A budget stays not_measured until a sample is submitted. The suite stays uncleared until every budget is within_budget.";

/// Outcome of comparing a sample with a written gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// No sample, or the sample does not cover the workload the gate names.
    NotMeasured,
    /// A complete sample meets the written gate.
    WithinBudget,
    /// A complete sample misses the written gate.
    Missed,
    /// The note names the workload and does not state a numeric ceiling.
    LimitNotSet,
}

/// One budget after evaluation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BudgetCheck {
    pub id: BudgetId,
    pub component: &'static str,
    pub gate: &'static str,
    pub verdict: Verdict,
    /// True when a sample was submitted for this id, including a partial one.
    pub submitted: bool,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<Limit>,
}

/// Suite result. `cleared` is true only when every catalog budget is
/// [`Verdict::WithinBudget`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SpeedReport {
    pub source: &'static str,
    pub note: &'static str,
    pub cleared: bool,
    pub budgets: Vec<BudgetCheck>,
}

/// A measurement the caller claims to have recorded. This crate does not
/// produce these values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sample {
    Board {
        agent_count: u64,
        update_ms: Vec<u64>,
    },
    Pty {
        bytes_per_second: u64,
        ui_frozen: Option<bool>,
    },
    Diff {
        file_count: u64,
        duration_ms: Option<u64>,
    },
    Workspace {
        isolation_passed: Option<bool>,
        restore_ms: Option<u64>,
    },
    GateReplay {
        compared_runs: u64,
        mismatches: u64,
    },
    LineChecks {
        replayed: bool,
        findings_identical: bool,
        faster: bool,
    },
}

impl Sample {
    #[must_use]
    pub const fn budget_id(&self) -> BudgetId {
        match self {
            Sample::Board { .. } => BudgetId::EventLogBoardP95,
            Sample::Pty { .. } => BudgetId::PtyStreams,
            Sample::Diff { .. } => BudgetId::Diff10kWorktree,
            Sample::Workspace { .. } => BudgetId::WorkspaceRestore,
            Sample::GateReplay { .. } => BudgetId::GateReplay,
            Sample::LineChecks { .. } => BudgetId::LineChecks,
        }
    }
}

/// Why a JSON sample was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SampleError {
    UnknownBudget,
    Invalid { reason: &'static str },
}

impl SampleError {
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            SampleError::UnknownBudget => "unknown_budget",
            SampleError::Invalid { reason } => reason,
        }
    }
}

impl std::fmt::Display for SampleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Submitted samples. Missing ids stay [`Verdict::NotMeasured`].
#[derive(Debug, Default, Clone)]
pub struct Ledger {
    samples: HashMap<BudgetId, Sample>,
}

impl Ledger {
    #[must_use]
    pub fn new() -> Self {
        Self {
            samples: HashMap::new(),
        }
    }

    /// Replace any previous sample for `id`.
    pub fn record(&mut self, id: BudgetId, sample: Sample) -> Result<(), SampleError> {
        if sample.budget_id() != id {
            return Err(SampleError::Invalid {
                reason: "sample_mismatch",
            });
        }
        self.samples.insert(id, sample);
        Ok(())
    }

    #[must_use]
    pub fn report(&self) -> SpeedReport {
        let budgets = BudgetId::ALL
            .into_iter()
            .map(|id| evaluate(id, self.samples.get(&id)))
            .collect::<Vec<_>>();
        SpeedReport {
            source: SOURCE,
            note: REPORT_NOTE,
            cleared: suite_cleared(&budgets),
            budgets,
        }
    }
}

/// True only when `checks` is the full catalog and every verdict is
/// [`Verdict::WithinBudget`]. An empty slice is not cleared.
#[must_use]
pub fn suite_cleared(checks: &[BudgetCheck]) -> bool {
    checks.len() == BudgetId::ALL.len()
        && BudgetId::ALL
            .iter()
            .all(|id| checks.iter().any(|check| check.id == *id))
        && checks
            .iter()
            .all(|check| check.verdict == Verdict::WithinBudget)
}

/// Parse one `POST /v1/speed/samples` body.
pub fn parse_sample(body: &Value) -> Result<(BudgetId, Sample), SampleError> {
    let id = match body.get("id").and_then(Value::as_str) {
        Some(id) => BudgetId::parse(id).ok_or(SampleError::UnknownBudget)?,
        None => {
            return Err(SampleError::Invalid {
                reason: "missing_id",
            })
        }
    };
    let sample = match id {
        BudgetId::EventLogBoardP95 => Sample::Board {
            agent_count: required_u64(body, "agent_count", "missing_agent_count")?,
            update_ms: required_u64_list(body)?,
        },
        BudgetId::PtyStreams => Sample::Pty {
            bytes_per_second: required_u64(body, "bytes_per_second", "missing_bytes_per_second")?,
            ui_frozen: optional_bool(body, "ui_frozen", "ui_frozen_not_bool")?,
        },
        BudgetId::Diff10kWorktree => Sample::Diff {
            file_count: required_u64(body, "file_count", "missing_file_count")?,
            duration_ms: optional_u64(body, "duration_ms", "duration_not_a_whole_number")?,
        },
        BudgetId::WorkspaceRestore => Sample::Workspace {
            isolation_passed: optional_bool(body, "isolation_passed", "isolation_not_bool")?,
            restore_ms: optional_u64(body, "restore_ms", "restore_not_a_whole_number")?,
        },
        BudgetId::GateReplay => Sample::GateReplay {
            compared_runs: required_u64(body, "compared_runs", "missing_compared_runs")?,
            mismatches: required_u64(body, "mismatches", "missing_mismatches")?,
        },
        BudgetId::LineChecks => Sample::LineChecks {
            replayed: required_bool(body, "replayed", "missing_replayed")?,
            findings_identical: required_bool(
                body,
                "findings_identical",
                "missing_findings_identical",
            )?,
            faster: required_bool(body, "faster", "missing_faster")?,
        },
    };
    Ok((id, sample))
}

fn evaluate(id: BudgetId, sample: Option<&Sample>) -> BudgetCheck {
    let (verdict, submitted, detail) = match sample {
        None => (Verdict::NotMeasured, false, missing_detail(id)),
        Some(sample) => {
            let (verdict, detail) = match sample {
                Sample::Board {
                    agent_count,
                    update_ms,
                } => eval_board(*agent_count, update_ms),
                Sample::Pty {
                    bytes_per_second,
                    ui_frozen,
                } => eval_pty(*bytes_per_second, *ui_frozen),
                Sample::Diff {
                    file_count,
                    duration_ms,
                } => eval_diff(*file_count, *duration_ms),
                Sample::Workspace {
                    isolation_passed,
                    restore_ms,
                } => eval_workspace(*isolation_passed, *restore_ms),
                Sample::GateReplay {
                    compared_runs,
                    mismatches,
                } => eval_gate(*compared_runs, *mismatches),
                Sample::LineChecks {
                    replayed,
                    findings_identical,
                    faster,
                } => eval_line(*replayed, *findings_identical, *faster),
            };
            (verdict, true, detail)
        }
    };
    BudgetCheck {
        id,
        component: id.component(),
        gate: id.gate(),
        verdict,
        submitted,
        detail,
        limit: id.limit(),
    }
}

fn missing_detail(id: BudgetId) -> String {
    match id {
        BudgetId::EventLogBoardP95 => "no board-update sample recorded".to_owned(),
        BudgetId::PtyStreams => "no terminal-throughput sample recorded".to_owned(),
        BudgetId::Diff10kWorktree => "no diff sample recorded".to_owned(),
        BudgetId::WorkspaceRestore => "no workspace sample recorded".to_owned(),
        BudgetId::GateReplay => "no gate-replay sample recorded".to_owned(),
        BudgetId::LineChecks => "no line-check sample recorded".to_owned(),
    }
}

fn eval_board(agent_count: u64, update_ms: &[u64]) -> (Verdict, String) {
    if update_ms.is_empty() {
        return (Verdict::NotMeasured, "no latencies recorded".to_owned());
    }
    if agent_count < BOARD_UPDATE_MIN_AGENTS {
        return (
            Verdict::NotMeasured,
            format!("recorded {agent_count} agents; the gate requires {BOARD_UPDATE_MIN_AGENTS}"),
        );
    }
    let Some(p95) = nearest_rank_p95(update_ms) else {
        return (Verdict::NotMeasured, "no latencies recorded".to_owned());
    };
    let detail = format!(
        "recorded p95 is {p95} ms at {agent_count} agents; target is < {BOARD_UPDATE_P95_LIMIT_MS} ms"
    );
    if p95 < BOARD_UPDATE_P95_LIMIT_MS {
        (Verdict::WithinBudget, detail)
    } else {
        (Verdict::Missed, detail)
    }
}

fn eval_pty(bytes_per_second: u64, ui_frozen: Option<bool>) -> (Verdict, String) {
    let Some(frozen) = ui_frozen else {
        return (
            Verdict::NotMeasured,
            "UI freeze was not recorded".to_owned(),
        );
    };
    let freeze = if frozen {
        "the UI froze"
    } else {
        "without a UI freeze"
    };
    let detail = format!(
        "recorded {bytes_per_second} bytes/s and {freeze}; target is {PTY_MIN_BYTES_PER_SECOND} bytes/s without a UI freeze"
    );
    if bytes_per_second >= PTY_MIN_BYTES_PER_SECOND && !frozen {
        (Verdict::WithinBudget, detail)
    } else {
        (Verdict::Missed, detail)
    }
}

fn eval_diff(file_count: u64, duration_ms: Option<u64>) -> (Verdict, String) {
    if file_count < DIFF_MIN_FILES {
        return (
            Verdict::NotMeasured,
            format!(
                "recorded {file_count} files; the gate requires a {DIFF_MIN_FILES}-file worktree"
            ),
        );
    }
    let Some(duration_ms) = duration_ms else {
        return (
            Verdict::NotMeasured,
            format!("recorded {file_count} files and no duration"),
        );
    };
    (
        Verdict::LimitNotSet,
        format!(
            "recorded {duration_ms} ms for {file_count} files; RUST_AND_SPEED.md sets no numeric ceiling, so the budget is not met"
        ),
    )
}

fn eval_workspace(isolation_passed: Option<bool>, restore_ms: Option<u64>) -> (Verdict, String) {
    match (isolation_passed, restore_ms) {
        (None, None) => (
            Verdict::NotMeasured,
            "isolation and restore time were not recorded".to_owned(),
        ),
        (None, Some(_)) => (
            Verdict::NotMeasured,
            "isolation was not recorded".to_owned(),
        ),
        (Some(_), None) => (
            Verdict::NotMeasured,
            "restore time was not recorded".to_owned(),
        ),
        (Some(false), Some(_)) => (Verdict::Missed, "isolation tests failed".to_owned()),
        (Some(true), Some(restore_ms)) => (
            Verdict::WithinBudget,
            format!("isolation tests passed and restore time {restore_ms} ms was recorded"),
        ),
    }
}

fn eval_gate(compared_runs: u64, mismatches: u64) -> (Verdict, String) {
    if compared_runs < GATE_REPLAY_MIN_RUNS {
        return (
            Verdict::NotMeasured,
            format!(
                "recorded {compared_runs} compared runs; the gate requires {GATE_REPLAY_MIN_RUNS}"
            ),
        );
    }
    let detail = format!("recorded {mismatches} mismatches across {compared_runs} runs");
    if mismatches == 0 {
        (Verdict::WithinBudget, detail)
    } else {
        (Verdict::Missed, detail)
    }
}

fn eval_line(replayed: bool, findings_identical: bool, faster: bool) -> (Verdict, String) {
    if !replayed {
        return (
            Verdict::NotMeasured,
            "fast-anything replay was not run".to_owned(),
        );
    }
    match (findings_identical, faster) {
        (true, true) => (
            Verdict::WithinBudget,
            "replay findings were identical and the replay was faster".to_owned(),
        ),
        (false, false) => (
            Verdict::Missed,
            "replay findings were not identical and the replay was not faster".to_owned(),
        ),
        (false, true) => (
            Verdict::Missed,
            "replay findings were not identical".to_owned(),
        ),
        (true, false) => (Verdict::Missed, "replay was not faster".to_owned()),
    }
}

fn required_u64(body: &Value, key: &str, missing: &'static str) -> Result<u64, SampleError> {
    match body.get(key) {
        None | Some(Value::Null) => Err(SampleError::Invalid { reason: missing }),
        Some(value) => as_u64(value),
    }
}

fn optional_u64(body: &Value, key: &str, bad: &'static str) -> Result<Option<u64>, SampleError> {
    match body.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => as_u64(value)
            .map(Some)
            .map_err(|_| SampleError::Invalid { reason: bad }),
    }
}

fn as_u64(value: &Value) -> Result<u64, SampleError> {
    value.as_u64().ok_or(SampleError::Invalid {
        reason: "not_a_whole_number",
    })
}

fn required_u64_list(body: &Value) -> Result<Vec<u64>, SampleError> {
    let Some(value) = body.get("update_ms") else {
        return Err(SampleError::Invalid {
            reason: "missing_update_ms",
        });
    };
    let Some(items) = value.as_array() else {
        return Err(SampleError::Invalid {
            reason: "update_ms_not_array",
        });
    };
    items.iter().map(as_u64).collect()
}

fn required_bool(body: &Value, key: &str, missing: &'static str) -> Result<bool, SampleError> {
    match body.get(key) {
        Some(Value::Bool(value)) => Ok(*value),
        Some(_) => Err(SampleError::Invalid {
            reason: "not_a_bool",
        }),
        None => Err(SampleError::Invalid { reason: missing }),
    }
}

fn optional_bool(body: &Value, key: &str, bad: &'static str) -> Result<Option<bool>, SampleError> {
    match body.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        Some(_) => Err(SampleError::Invalid { reason: bad }),
    }
}
