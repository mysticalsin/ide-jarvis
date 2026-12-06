//! Token and cost totals reported by the provider.
//!
//! Figures are whatever the provider put on the response (`provider_reported`).
//! This scaffold does not issue a live invoice. The ledger math (per call,
//! card, agent, project, and day) is ordinary addition.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::config::Budget;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UsageRow {
    pub call_id: String,
    pub card_id: String,
    pub agent_id: String,
    pub project_id: String,
    pub day: String,
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub usd_micros: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UsageTotal {
    pub calls: u64,
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub usd_micros: u64,
}

impl UsageTotal {
    fn zero() -> Self {
        Self {
            calls: 0,
            tokens_in: 0,
            tokens_out: 0,
            usd_micros: 0,
        }
    }
}

/// All `Some` fields must match. An empty filter is the whole ledger.
#[derive(Debug, Default, Deserialize)]
pub struct UsageFilter {
    #[serde(default)]
    pub call_id: Option<String>,
    #[serde(default)]
    pub card_id: Option<String>,
    #[serde(default)]
    pub agent_id: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub day: Option<String>,
}

#[derive(Debug, Default)]
pub struct UsageLedger {
    rows: Vec<UsageRow>,
}

impl UsageLedger {
    pub fn record(&mut self, row: UsageRow) {
        self.rows.push(row);
    }

    pub fn rows(&self) -> &[UsageRow] {
        &self.rows
    }

    pub fn total(&self, filter: &UsageFilter) -> UsageTotal {
        let mut total = UsageTotal::zero();
        for row in self.rows.iter().filter(|row| matches_filter(row, filter)) {
            total.calls += 1;
            total.tokens_in += row.tokens_in;
            total.tokens_out += row.tokens_out;
            total.usd_micros += row.usd_micros;
        }
        total
    }

    pub fn spent(&self, budget: &Budget) -> u64 {
        self.rows
            .iter()
            .filter(|row| budget.covers(&row.project_id, &row.card_id, &row.agent_id, &row.day))
            .map(|row| row.usd_micros)
            .sum()
    }

    pub fn card_ids_covering(&self, budget: &Budget) -> BTreeSet<String> {
        self.rows
            .iter()
            .filter(|row| budget.covers(&row.project_id, &row.card_id, &row.agent_id, &row.day))
            .map(|row| row.card_id.clone())
            .collect()
    }
}

fn matches_filter(row: &UsageRow, filter: &UsageFilter) -> bool {
    field_ok(&filter.call_id, &row.call_id)
        && field_ok(&filter.card_id, &row.card_id)
        && field_ok(&filter.agent_id, &row.agent_id)
        && field_ok(&filter.project_id, &row.project_id)
        && field_ok(&filter.day, &row.day)
}

fn field_ok(want: &Option<String>, got: &str) -> bool {
    match want {
        Some(want) => want == got,
        None => true,
    }
}
