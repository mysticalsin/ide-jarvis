//! Model gateway for calls Jarvis controls.
//!
//! Order, from the architecture: privacy hook, then tier route, then the
//! provider. The privacy hook is Rust because every controlled prompt passes
//! through it. No benchmark number is claimed. The semantic router and the
//! privacy-router model weights are not vendored; the tier table is the JSON
//! config, and the hook is a deterministic redactor.
//!
//! [`MockProvider`] does not call a model and is labeled `MOCK`.
//! [`MemoryKeychain`] is the in-process test double, also labeled `MOCK`.
//! [`OsKeychain`] is the platform store. It is labeled `os` when that store
//! opens and `not_linked` when it does not.

#![forbid(unsafe_code)]

mod config;
mod credentials;
mod privacy;
mod provider;
mod usage;

use std::collections::BTreeMap;
use std::fmt;

use serde::Serialize;

pub use config::{
    embedded_config, is_retired_voice_model, Budget, BudgetScope, CredentialRoute, GatewayConfig,
    Routing, TierModel, RETIRED_VOICE_MODEL,
};
pub use credentials::{
    secret_fingerprint, CredentialKind, Keychain, KeychainError, MemoryKeychain, OsKeychain, Secret,
};
pub use privacy::{redact, Redaction};
pub use provider::{MockProvider, ModelProvider, ProviderRequest, ProviderResponse, SeenCall};
pub use usage::{UsageFilter, UsageLedger, UsageRow, UsageTotal};

/// Figures on a call came from the provider response, not from a live invoice.
pub const COST_SOURCE: &str = "provider_reported";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallMode {
    Direct,
    Cli,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub call_id: String,
    pub org_id: String,
    pub project_id: String,
    pub card_id: String,
    pub agent_id: String,
    pub day: String,
    pub phase: String,
    pub mode: CallMode,
    pub subscription: Option<String>,
    pub prompt: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NeedsYou {
    pub card_id: String,
    /// `budget: <name>` so the card names the budget that stopped it.
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GatewayError {
    Config(String),
    UnknownPhase {
        phase: String,
    },
    UnknownSubscription {
        name: String,
    },
    CliSubscriptionRequired,
    EmptyPrompt,
    CredentialMissing {
        slot: String,
        keychain: &'static str,
    },
    BudgetReached {
        budget: String,
        needs_you: Vec<NeedsYou>,
    },
    RetiredVoiceModel {
        model: String,
    },
    VoiceModelNotConfigured {
        pipeline: String,
        model: String,
    },
    UnknownVoicePipeline {
        pipeline: String,
    },
    Provider(String),
}

impl GatewayError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Config(_) => "config",
            Self::UnknownPhase { .. } => "unknown_phase",
            Self::UnknownSubscription { .. } => "unknown_subscription",
            Self::CliSubscriptionRequired => "cli_subscription_required",
            Self::EmptyPrompt => "empty_prompt",
            Self::CredentialMissing { .. } => "credential_missing",
            Self::BudgetReached { .. } => "budget_reached",
            Self::RetiredVoiceModel { .. } => "retired_voice_model",
            Self::VoiceModelNotConfigured { .. } => "voice_model_not_configured",
            Self::UnknownVoicePipeline { .. } => "unknown_voice_pipeline",
            Self::Provider(_) => "provider",
        }
    }
}

impl fmt::Display for GatewayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Config(message) => write!(f, "config: {message}"),
            Self::UnknownPhase { phase } => write!(f, "unknown phase: {phase}"),
            Self::UnknownSubscription { name } => write!(f, "unknown subscription: {name}"),
            Self::CliSubscriptionRequired => {
                f.write_str("cli mode requires subscription claude-code or codex")
            }
            Self::EmptyPrompt => f.write_str("empty prompt"),
            Self::CredentialMissing { slot, keychain } => {
                write!(f, "credential missing for slot {slot} ({keychain})")
            }
            Self::BudgetReached { budget, .. } => write!(f, "budget reached: {budget}"),
            Self::RetiredVoiceModel { model } => write!(f, "retired voice model: {model}"),
            Self::VoiceModelNotConfigured { pipeline, model } => {
                write!(f, "voice model {model} is not configured for {pipeline}")
            }
            Self::UnknownVoicePipeline { pipeline } => {
                write!(f, "unknown voice pipeline: {pipeline}")
            }
            Self::Provider(message) => write!(f, "provider: {message}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LogEntry {
    pub call_id: String,
    pub phase: String,
    pub tier: String,
    pub model: String,
    /// Prompt handed to the provider. Secrets are already replaced when privacy is on.
    pub outbound_prompt: String,
    /// Provider text before restore. The caller-facing reply is not stored here.
    pub provider_text: String,
    pub credential_kind: CredentialKind,
    pub credential_slot: String,
    pub provider: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallOutcome {
    pub call_id: String,
    pub phase: String,
    pub tier: String,
    pub model: String,
    pub credential_kind: CredentialKind,
    pub credential_slot: String,
    pub text: String,
    pub usage: UsageRow,
    pub provider: &'static str,
    pub cost_source: &'static str,
    pub needs_you: Vec<NeedsYou>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GatewayStatus {
    pub provider: &'static str,
    pub keychain: &'static str,
    /// `os` when [`OsKeychain`] can open the platform store, otherwise `not_linked`.
    pub os_keychain: &'static str,
    pub privacy_enabled: bool,
    pub phases: BTreeMap<String, String>,
    pub models: BTreeMap<String, String>,
    pub voice: BTreeMap<String, Vec<String>>,
    pub direct: config::CredentialRoute,
    pub cli: BTreeMap<String, config::CredentialRoute>,
}

struct Route {
    phase: String,
    tier: String,
    model: String,
    credential_kind: CredentialKind,
    credential_slot: String,
}

pub struct Gateway<P, K> {
    config: GatewayConfig,
    provider: P,
    keychain: K,
    log: Vec<LogEntry>,
    ledger: UsageLedger,
}

impl Gateway<MockProvider, MemoryKeychain> {
    /// Embedded `config/gateway.json`, a MOCK provider, and a MOCK keychain.
    pub fn scaffold_default() -> Result<Self, GatewayError> {
        Self::from_config_str(
            embedded_config(),
            MockProvider::new(),
            MemoryKeychain::mock(),
        )
    }
}

impl<P, K> Gateway<P, K>
where
    P: ModelProvider,
    K: Keychain,
{
    pub fn new(config: GatewayConfig, provider: P, keychain: K) -> Result<Self, GatewayError> {
        config.validate().map_err(GatewayError::Config)?;
        Ok(Self {
            config,
            provider,
            keychain,
            log: Vec::new(),
            ledger: UsageLedger::default(),
        })
    }

    pub fn from_config_str(raw: &str, provider: P, keychain: K) -> Result<Self, GatewayError> {
        let config = GatewayConfig::parse(raw).map_err(GatewayError::Config)?;
        Ok(Self {
            config,
            provider,
            keychain,
            log: Vec::new(),
            ledger: UsageLedger::default(),
        })
    }

    pub fn install_credential(&mut self, slot: &str, secret: Secret) -> Result<(), KeychainError> {
        self.keychain.put(slot, secret)
    }

    pub fn log(&self) -> &[LogEntry] {
        &self.log
    }

    pub fn provider(&self) -> &P {
        &self.provider
    }

    pub fn provider_mut(&mut self) -> &mut P {
        &mut self.provider
    }

    pub fn usage(&self, filter: &UsageFilter) -> UsageTotal {
        self.ledger.total(filter)
    }

    pub fn status(&self) -> GatewayStatus {
        GatewayStatus {
            provider: self.provider.label(),
            keychain: self.keychain.label(),
            os_keychain: OsKeychain.label(),
            privacy_enabled: self.config.privacy_enabled,
            phases: self.config.phases.clone(),
            models: self
                .config
                .tiers
                .iter()
                .map(|(tier, model)| (tier.clone(), model.model.clone()))
                .collect(),
            voice: self.config.voice.clone(),
            direct: self.config.routing.direct.clone(),
            cli: self.config.routing.cli.clone(),
        }
    }

    /// Model ids come from the loaded config. The retired live model is refused
    /// even when a caller asks for it by name.
    pub fn select_voice_model(&self, pipeline: &str, model: &str) -> Result<String, GatewayError> {
        if is_retired_voice_model(model) {
            return Err(GatewayError::RetiredVoiceModel {
                model: model.to_owned(),
            });
        }
        let Some(list) = self.config.voice.get(pipeline) else {
            return Err(GatewayError::UnknownVoicePipeline {
                pipeline: pipeline.to_owned(),
            });
        };
        if list.iter().any(|id| id == model) {
            Ok(model.to_owned())
        } else {
            Err(GatewayError::VoiceModelNotConfigured {
                pipeline: pipeline.to_owned(),
                model: model.to_owned(),
            })
        }
    }

    /// Privacy hook, then the tier route, then the provider.
    ///
    /// A call that would start at or over a matching budget never reaches the
    /// provider. The gateway log gains a row only after the provider returns,
    /// and that row holds the scrubbed prompt.
    pub fn execute(&mut self, call: Call) -> Result<CallOutcome, GatewayError> {
        if call.prompt.is_empty() {
            return Err(GatewayError::EmptyPrompt);
        }
        let route = self.route_for(&call)?;
        if let Some(budget) = self.blocking_budget(&call) {
            return Err(GatewayError::BudgetReached {
                needs_you: self.needs_you_for(&budget, &call.card_id),
                budget: budget.name.clone(),
            });
        }
        let secret = match self.keychain.get(&route.credential_slot) {
            Ok(secret) => secret,
            Err(KeychainError::Missing { slot } | KeychainError::NotLinked { slot }) => {
                return Err(GatewayError::CredentialMissing {
                    slot,
                    keychain: self.keychain.label(),
                });
            }
            Err(KeychainError::Empty) => {
                return Err(GatewayError::CredentialMissing {
                    slot: route.credential_slot.clone(),
                    keychain: self.keychain.label(),
                });
            }
        };
        let redaction = privacy::redact(
            &call.prompt,
            &self.config.clients,
            self.config.privacy_enabled,
        );
        let response = self
            .provider
            .complete(provider::ProviderRequest {
                model: &route.model,
                prompt: &redaction.outbound,
                credential_kind: route.credential_kind,
                credential_slot: &route.credential_slot,
                secret: &secret,
            })
            .map_err(GatewayError::Provider)?;
        let provider_label = self.provider.label();
        self.log.push(LogEntry {
            call_id: call.call_id.clone(),
            phase: route.phase.clone(),
            tier: route.tier.clone(),
            model: route.model.clone(),
            outbound_prompt: redaction.outbound.clone(),
            provider_text: response.text.clone(),
            credential_kind: route.credential_kind,
            credential_slot: route.credential_slot.clone(),
            provider: provider_label.to_owned(),
        });
        let text = redaction.restore(&response.text);
        let usage = UsageRow {
            call_id: call.call_id.clone(),
            card_id: call.card_id.clone(),
            agent_id: call.agent_id.clone(),
            project_id: call.project_id.clone(),
            day: call.day.clone(),
            tokens_in: response.tokens_in,
            tokens_out: response.tokens_out,
            usd_micros: response.usd_micros,
        };
        self.ledger.record(usage.clone());
        let needs_you = self.budgets_now_reached(&call);
        Ok(CallOutcome {
            call_id: call.call_id,
            phase: route.phase,
            tier: route.tier,
            model: route.model,
            credential_kind: route.credential_kind,
            credential_slot: route.credential_slot,
            text,
            usage,
            provider: provider_label,
            cost_source: COST_SOURCE,
            needs_you,
        })
    }

    fn route_for(&self, call: &Call) -> Result<Route, GatewayError> {
        let Some(tier) = self.config.phases.get(&call.phase) else {
            return Err(GatewayError::UnknownPhase {
                phase: call.phase.clone(),
            });
        };
        let Some(model) = self.config.tiers.get(tier) else {
            return Err(GatewayError::Config(format!(
                "phase {} points at unknown tier {tier}",
                call.phase
            )));
        };
        let credential = match call.mode {
            CallMode::Direct => self.config.routing.direct.clone(),
            CallMode::Cli => {
                let Some(name) = call.subscription.as_deref().filter(|name| !name.is_empty())
                else {
                    return Err(GatewayError::CliSubscriptionRequired);
                };
                self.config.routing.cli.get(name).cloned().ok_or_else(|| {
                    GatewayError::UnknownSubscription {
                        name: name.to_owned(),
                    }
                })?
            }
        };
        Ok(Route {
            phase: call.phase.clone(),
            tier: tier.clone(),
            model: model.model.clone(),
            credential_kind: credential.kind,
            credential_slot: credential.slot,
        })
    }

    fn blocking_budget(&self, call: &Call) -> Option<Budget> {
        self.config
            .budgets
            .iter()
            .find(|budget| {
                budget.covers(&call.project_id, &call.card_id, &call.agent_id, &call.day)
                    && self.ledger.spent(budget) >= budget.usd_micros_limit
            })
            .cloned()
    }

    fn budgets_now_reached(&self, call: &Call) -> Vec<NeedsYou> {
        let mut out = Vec::new();
        for budget in &self.config.budgets {
            let covers = budget.covers(&call.project_id, &call.card_id, &call.agent_id, &call.day);
            if !covers || self.ledger.spent(budget) < budget.usd_micros_limit {
                continue;
            }
            for item in self.needs_you_for(budget, &call.card_id) {
                if !out.contains(&item) {
                    out.push(item);
                }
            }
        }
        out
    }

    fn needs_you_for(&self, budget: &Budget, current_card: &str) -> Vec<NeedsYou> {
        let mut cards = self.ledger.card_ids_covering(budget);
        cards.insert(current_card.to_owned());
        let reason = format!("budget: {}", budget.name);
        cards
            .into_iter()
            .map(|card_id| NeedsYou {
                card_id,
                reason: reason.clone(),
            })
            .collect()
    }
}
