//! Provider boundary. The scaffold ships [`MockProvider`] only.
//!
//! `MockProvider` does not open a socket. Its label is `MOCK`. It records the
//! scrubbed prompt and a fingerprint of the attached secret, then drops the
//! secret. The default reply is `MOCK echo:` plus that scrubbed prompt, so a
//! caller can see restore without pretending a model answered.

use std::collections::VecDeque;

use crate::credentials::{CredentialKind, Secret};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderResponse {
    pub text: String,
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub usd_micros: u64,
}

pub struct ProviderRequest<'a> {
    pub model: &'a str,
    pub prompt: &'a str,
    pub credential_kind: CredentialKind,
    pub credential_slot: &'a str,
    pub secret: &'a Secret,
}

pub trait ModelProvider {
    fn label(&self) -> &'static str;
    fn complete(&mut self, request: ProviderRequest<'_>) -> Result<ProviderResponse, String>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeenCall {
    pub model: String,
    pub prompt: String,
    pub credential_kind: CredentialKind,
    pub credential_slot: String,
    pub secret_fingerprint: u64,
    pub secret_debug: String,
}

#[derive(Debug)]
pub struct MockProvider {
    seen: Vec<SeenCall>,
    script: VecDeque<ProviderResponse>,
    default_usd_micros: u64,
}

impl Default for MockProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl MockProvider {
    pub fn new() -> Self {
        Self {
            seen: Vec::new(),
            script: VecDeque::new(),
            default_usd_micros: 0,
        }
    }

    /// Unscripted replies report this cost. The daemon sets it from
    /// `JARVIS_GATEWAY_MOCK_USD_MICROS` so a budget test can cross a limit.
    /// A scripted reply still uses its own `usd_micros`. The label stays `MOCK`.
    pub fn with_default_usd_micros(usd_micros: u64) -> Self {
        Self {
            default_usd_micros: usd_micros,
            ..Self::new()
        }
    }

    pub fn script(&mut self, response: ProviderResponse) {
        self.script.push_back(response);
    }

    pub fn seen(&self) -> &[SeenCall] {
        &self.seen
    }
}

impl ModelProvider for MockProvider {
    fn label(&self) -> &'static str {
        "MOCK"
    }

    fn complete(&mut self, request: ProviderRequest<'_>) -> Result<ProviderResponse, String> {
        self.seen.push(SeenCall {
            model: request.model.to_owned(),
            prompt: request.prompt.to_owned(),
            credential_kind: request.credential_kind,
            credential_slot: request.credential_slot.to_owned(),
            secret_fingerprint: request.secret.fingerprint(),
            secret_debug: format!("{:?}", request.secret),
        });
        if let Some(scripted) = self.script.pop_front() {
            return Ok(scripted);
        }
        Ok(ProviderResponse {
            text: format!("MOCK echo: {}", request.prompt),
            tokens_in: 0,
            tokens_out: 0,
            usd_micros: self.default_usd_micros,
        })
    }
}
