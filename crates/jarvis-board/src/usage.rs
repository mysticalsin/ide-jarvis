//! Fold of `usage_recorded` events.
//!
//! The Stage 2 scaffold sums samples whose label is `MOCK`. It does not price
//! a provider call and it does not write the log.

use std::collections::BTreeMap;

use jarvis_events::{Envelope, EventKind, MOCK_LABEL};
use serde::Serialize;

/// Card totals for accepted `MOCK` usage samples.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UsageTotals {
    pub label: String,
    pub calls: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cost_micro_usd: u64,
}

impl Default for UsageTotals {
    fn default() -> Self {
        Self {
            label: MOCK_LABEL.to_owned(),
            calls: 0,
            input_tokens: 0,
            output_tokens: 0,
            cost_micro_usd: 0,
        }
    }
}

impl UsageTotals {
    pub fn is_empty(&self) -> bool {
        self.calls == 0
    }

    /// Add one accepted sample. The label stays [`MOCK_LABEL`]. Counts saturate.
    pub fn add(&mut self, input_tokens: u64, output_tokens: u64, cost_micro_usd: u64) {
        self.label = MOCK_LABEL.to_owned();
        self.calls = self.calls.saturating_add(1);
        self.input_tokens = self.input_tokens.saturating_add(input_tokens);
        self.output_tokens = self.output_tokens.saturating_add(output_tokens);
        self.cost_micro_usd = self.cost_micro_usd.saturating_add(cost_micro_usd);
    }
}

/// One scope in the usage fold: a call, card, agent, project, or UTC day.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UsageBucket {
    pub calls: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cost_micro_usd: u64,
}

/// Totals of `MOCK` `usage_recorded` events.
///
/// `calls` is keyed by event id, so a repeated `call_id` still counts twice.
/// An event whose label is not `MOCK` is left out of every map.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UsageFold {
    pub calls: BTreeMap<String, UsageBucket>,
    pub cards: BTreeMap<String, UsageBucket>,
    pub agents: BTreeMap<String, UsageBucket>,
    pub projects: BTreeMap<String, UsageBucket>,
    pub days: BTreeMap<String, UsageBucket>,
}

/// Sum every `MOCK` usage event. Other kinds, and other labels, add nothing.
pub fn fold_usage(events: &[Envelope]) -> UsageFold {
    let mut fold = UsageFold::default();
    for event in events {
        let EventKind::UsageRecorded {
            label,
            input_tokens,
            output_tokens,
            cost_micro_usd,
            ..
        } = &event.kind
        else {
            continue;
        };
        if label != MOCK_LABEL {
            continue;
        }
        let agent = event.corr.agent_id.clone().unwrap_or_default();
        add_bucket(
            &mut fold.calls,
            &event.id,
            *input_tokens,
            *output_tokens,
            *cost_micro_usd,
        );
        add_bucket(
            &mut fold.cards,
            &event.corr.card_id,
            *input_tokens,
            *output_tokens,
            *cost_micro_usd,
        );
        add_bucket(
            &mut fold.agents,
            &agent,
            *input_tokens,
            *output_tokens,
            *cost_micro_usd,
        );
        add_bucket(
            &mut fold.projects,
            &event.corr.project_id,
            *input_tokens,
            *output_tokens,
            *cost_micro_usd,
        );
        add_bucket(
            &mut fold.days,
            &utc_day(event.ts_ms),
            *input_tokens,
            *output_tokens,
            *cost_micro_usd,
        );
    }
    fold
}

fn add_bucket(
    map: &mut BTreeMap<String, UsageBucket>,
    key: &str,
    input_tokens: u64,
    output_tokens: u64,
    cost_micro_usd: u64,
) {
    let bucket = map.entry(key.to_owned()).or_default();
    bucket.calls = bucket.calls.saturating_add(1);
    bucket.input_tokens = bucket.input_tokens.saturating_add(input_tokens);
    bucket.output_tokens = bucket.output_tokens.saturating_add(output_tokens);
    bucket.cost_micro_usd = bucket.cost_micro_usd.saturating_add(cost_micro_usd);
}

/// UTC calendar day of `ts_ms`, `YYYY-MM-DD`.
///
/// Days use Howard Hinnant's civil-from-days algorithm. `0` is `1970-01-01`.
pub fn utc_day(ts_ms: i64) -> String {
    let days = ts_ms.div_euclid(86_400_000);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = u64::try_from(z - era * 146_097).unwrap_or(0);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year_base = i64::try_from(yoe).unwrap_or(0) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year_base + 1 } else { year_base };
    format!("{year:04}-{month:02}-{day:02}")
}
