//! Harness Studio live metrics (PRD FR-11.6).
//!
//! A gray rollout would compare pass rate, cost, tokens, duration, and rollout
//! share. This crate does not read the event log, does not measure those
//! figures, and does not start a rollout. Every value a screen can show is the
//! label [`MOCK_LABEL`]. Supplied readings are dropped rather than copied.

#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use std::fmt;

/// Visible label required on every Studio live metric.
pub const MOCK_LABEL: &str = "MOCK";

/// Comparison rows FR-11.6 can show. Order is the on-screen order.
pub const LIVE_METRIC_IDS: [&str; 5] = ["pass_rate", "cost", "tokens", "duration", "rollout_share"];

const LIVE_METRIC_NAMES: [&str; 5] = ["Pass rate", "Cost", "Tokens", "Duration", "Rollout share"];

/// Banner and note. It contains no measured figure.
pub const FIXTURE_NOTE: &str = "MOCK fixture. These rows are not measured live metrics.";

/// Table caption for the current-versus-candidate comparison.
pub const COMPARISON_CAPTION: &str = "MOCK comparison of current and candidate";

/// Why a fixture or reading was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StudioError {
    reason: String,
}

impl StudioError {
    fn new(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
        }
    }
}

impl fmt::Display for StudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.reason)
    }
}

impl std::error::Error for StudioError {}

/// One comparison row. `current`, `candidate`, and `delta` are [`MOCK_LABEL`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiveMetric {
    pub id: String,
    pub name: String,
    pub label: String,
    pub current: String,
    pub candidate: String,
    pub delta: String,
}

/// The document the Studio screen and `GET /v1/studio/live-metrics` share.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StudioLiveMetrics {
    pub label: String,
    pub note: String,
    pub source: String,
    pub metrics: Vec<LiveMetric>,
}

/// The only live-metric document this crate will show.
#[must_use]
pub fn live_metrics() -> StudioLiveMetrics {
    let metrics = LIVE_METRIC_IDS
        .iter()
        .zip(LIVE_METRIC_NAMES)
        .map(|(id, name)| LiveMetric {
            id: (*id).to_string(),
            name: format!("{MOCK_LABEL} {name}"),
            label: MOCK_LABEL.to_string(),
            current: MOCK_LABEL.to_string(),
            candidate: MOCK_LABEL.to_string(),
            delta: MOCK_LABEL.to_string(),
        })
        .collect();
    StudioLiveMetrics {
        label: MOCK_LABEL.to_string(),
        note: FIXTURE_NOTE.to_string(),
        source: "MOCK fixture".to_string(),
        metrics,
    }
}

/// Parse a stored fixture. Refuses a document that is not labeled [`MOCK_LABEL`].
pub fn load_fixture(json: &str) -> Result<StudioLiveMetrics, StudioError> {
    let doc: StudioLiveMetrics = serde_json::from_str(json)
        .map_err(|err| StudioError::new(format!("studio live metrics fixture: {err}")))?;
    require_labeled(&doc)?;
    Ok(doc)
}

/// Drop supplied readings and return the labeled fixture.
///
/// `current`, `candidate`, and `delta` from `json` are not copied. A missing
/// `metrics` list still returns the five labeled rows.
pub fn label_readings_json(json: &str) -> Result<StudioLiveMetrics, StudioError> {
    let value: serde_json::Value = serde_json::from_str(json)
        .map_err(|err| StudioError::new(format!("studio live metrics readings: {err}")))?;
    let Some(object) = value.as_object() else {
        return Err(StudioError::new(
            "studio live metrics document must be an object",
        ));
    };
    if let Some(metrics) = object.get("metrics") {
        if !metrics.is_array() {
            return Err(StudioError::new("studio live metrics must be a list"));
        }
    }
    Ok(live_metrics())
}

/// Lines a screen can show. Each line starts with [`MOCK_LABEL`] and has no digit.
pub fn visible_lines(doc: &StudioLiveMetrics) -> Result<Vec<String>, StudioError> {
    require_labeled(doc)?;
    let mut lines = Vec::with_capacity(doc.metrics.len() + 2);
    lines.push(doc.note.clone());
    lines.push(COMPARISON_CAPTION.to_string());
    for metric in &doc.metrics {
        let Some(bare) = metric.name.strip_prefix("MOCK ") else {
            return Err(StudioError::new(format!(
                "live metric {} name is not labeled MOCK",
                metric.id
            )));
        };
        lines.push(format!(
            "MOCK {bare}: current {}, candidate {}, delta {}",
            metric.current, metric.candidate, metric.delta
        ));
    }
    if lines.iter().any(|line| !line_is_mock(line)) {
        return Err(StudioError::new(
            "a studio live metric line is not labeled MOCK",
        ));
    }
    Ok(lines)
}

fn require_labeled(doc: &StudioLiveMetrics) -> Result<(), StudioError> {
    if doc.label != MOCK_LABEL {
        return Err(StudioError::new(format!(
            "studio live metrics label must be MOCK, found {}",
            doc.label
        )));
    }
    if !line_is_mock(&doc.note) {
        return Err(StudioError::new(
            "studio live metrics note must start with MOCK and contain no digit",
        ));
    }
    if !doc.source.contains(MOCK_LABEL) || has_digit(&doc.source) {
        return Err(StudioError::new(
            "studio live metrics source must contain MOCK and no digit",
        ));
    }
    if doc.metrics.len() != LIVE_METRIC_IDS.len() {
        return Err(StudioError::new(
            "studio live metrics must list every comparison",
        ));
    }
    for (expected, metric) in LIVE_METRIC_IDS.iter().zip(&doc.metrics) {
        if metric.id != *expected {
            return Err(StudioError::new(format!(
                "studio live metric id must be {expected}, found {}",
                metric.id
            )));
        }
        let bare_name = metric.name.strip_prefix("MOCK ");
        if bare_name.is_none_or(|bare| bare.is_empty() || has_digit(bare)) {
            return Err(StudioError::new(format!(
                "live metric {} name is not labeled MOCK",
                metric.id
            )));
        }
        for (place, field) in [
            ("label", metric.label.as_str()),
            ("current", metric.current.as_str()),
            ("candidate", metric.candidate.as_str()),
            ("delta", metric.delta.as_str()),
        ] {
            if field != MOCK_LABEL {
                return Err(StudioError::new(format!(
                    "live metric {} {place} is not labeled MOCK",
                    metric.id
                )));
            }
        }
    }
    Ok(())
}

fn line_is_mock(line: &str) -> bool {
    line.starts_with(MOCK_LABEL) && !has_digit(line)
}

fn has_digit(text: &str) -> bool {
    text.chars().any(|ch| ch.is_ascii_digit())
}
