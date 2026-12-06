//! Gateway policy loaded from JSON.
//!
//! Model ids, the phase-to-tier table, voice model lists, client names, and
//! budgets live in the file. Code checks the shape and refuses the retired
//! voice model. It does not pick a model of its own.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::credentials::CredentialKind;

/// Google retired this live model on 2026-12-13. Config must not name it.
pub const RETIRED_VOICE_MODEL: &str = "gemini-live-2.5-flash-native-audio";

pub const PHASES: [&str; 4] = ["research", "plan", "escalation", "build"];
pub const TIERS: [&str; 3] = ["small", "mid", "frontier"];

/// The committed default. Model ids in this file are the ones the daemon uses.
pub fn embedded_config() -> &'static str {
    include_str!("../../../config/gateway.json")
}

pub fn is_retired_voice_model(model: &str) -> bool {
    let id = model.trim();
    id.eq_ignore_ascii_case(RETIRED_VOICE_MODEL)
        || id.to_ascii_lowercase().contains(RETIRED_VOICE_MODEL)
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TierModel {
    pub model: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BudgetScope {
    Project,
    Card,
    Agent,
    Day,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Budget {
    pub name: String,
    pub scope: BudgetScope,
    pub scope_id: String,
    pub usd_micros_limit: u64,
}

impl Budget {
    pub fn covers(&self, project_id: &str, card_id: &str, agent_id: &str, day: &str) -> bool {
        match self.scope {
            BudgetScope::Project => self.scope_id == project_id,
            BudgetScope::Card => self.scope_id == card_id,
            BudgetScope::Agent => self.scope_id == agent_id,
            BudgetScope::Day => self.scope_id == day,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CredentialRoute {
    pub kind: CredentialKind,
    pub slot: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Routing {
    pub direct: CredentialRoute,
    pub cli: BTreeMap<String, CredentialRoute>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GatewayConfig {
    pub privacy_enabled: bool,
    #[serde(default)]
    pub clients: Vec<String>,
    pub phases: BTreeMap<String, String>,
    pub tiers: BTreeMap<String, TierModel>,
    pub routing: Routing,
    pub voice: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub budgets: Vec<Budget>,
}

impl GatewayConfig {
    pub fn parse(raw: &str) -> Result<Self, String> {
        let config: Self = serde_json::from_str(raw).map_err(|err| err.to_string())?;
        config.validate()?;
        Ok(config)
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        for phase in PHASES {
            let Some(tier) = self.phases.get(phase) else {
                return Err(format!("phase {phase} is missing"));
            };
            if !TIERS.contains(&tier.as_str()) {
                return Err(format!("phase {phase} points at unknown tier {tier}"));
            }
            if !self.tiers.contains_key(tier) {
                return Err(format!("tier {tier} has no model"));
            }
        }
        if self.phases.len() != PHASES.len() {
            let extra: Vec<_> = self
                .phases
                .keys()
                .filter(|phase| !PHASES.contains(&phase.as_str()))
                .cloned()
                .collect();
            return Err(format!("unknown phases: {}", extra.join(", ")));
        }
        for tier in TIERS {
            let Some(model) = self.tiers.get(tier) else {
                return Err(format!("tier {tier} is missing"));
            };
            check_model_id(&model.model)?;
        }
        if self.tiers.len() != TIERS.len() {
            return Err("tiers must be small, mid, and frontier".to_owned());
        }
        if self.routing.direct.kind != CredentialKind::ByoApiKey {
            return Err("direct routing must be a byo_api_key".to_owned());
        }
        if self.routing.direct.slot.is_empty() {
            return Err("direct routing slot is empty".to_owned());
        }
        for name in ["claude-code", "codex"] {
            let Some(route) = self.routing.cli.get(name) else {
                return Err(format!("cli subscription {name} is missing"));
            };
            if route.kind != CredentialKind::Subscription {
                return Err(format!("cli subscription {name} must be a subscription"));
            }
            if route.slot.is_empty() {
                return Err(format!("cli subscription {name} has an empty slot"));
            }
        }
        for (name, route) in &self.routing.cli {
            if route.kind != CredentialKind::Subscription {
                return Err(format!("cli subscription {name} must be a subscription"));
            }
        }
        let Some(speech) = self.voice.get("speech_to_speech") else {
            return Err("voice pipeline speech_to_speech is missing".to_owned());
        };
        if speech.is_empty() {
            return Err("voice pipeline speech_to_speech has no model".to_owned());
        }
        for (pipeline, models) in &self.voice {
            for model in models {
                check_model_id(model).map_err(|err| format!("voice pipeline {pipeline}: {err}"))?;
            }
        }
        let mut budget_names = BTreeSet::new();
        for budget in &self.budgets {
            if budget.name.is_empty() {
                return Err("budget name is empty".to_owned());
            }
            if budget.scope_id.is_empty() {
                return Err(format!("budget {} has an empty scope id", budget.name));
            }
            if !budget_names.insert(budget.name.clone()) {
                return Err(format!("duplicate budget {}", budget.name));
            }
        }
        for client in &self.clients {
            if client.chars().count() < 3 {
                return Err(format!(
                    "client name {client:?} is shorter than 3 characters"
                ));
            }
        }
        Ok(())
    }
}

fn check_model_id(model: &str) -> Result<(), String> {
    let id = model.trim();
    if id.is_empty() {
        return Err("model id is empty".to_owned());
    }
    if id != model {
        return Err(format!("model id {model:?} has surrounding space"));
    }
    if is_retired_voice_model(id) {
        return Err(format!("retired voice model: {id}"));
    }
    Ok(())
}
