//! Universal LLM provider registry, live connectivity test, model discovery, and chat relay.
//!
//! Supports connecting any LLM speaking one of four native protocols:
//! - `openai_compatible` (OpenAI, OpenRouter, DeepSeek, Groq, xAI, Mistral, Together, LiteLLM, vLLM, LM Studio, Azure/custom gateways)
//! - `anthropic` (Anthropic Messages API and compatible proxies)
//! - `google_gemini` (Google Gemini `generateContent` / `v1beta/models`)
//! - `ollama` (Local or remote Ollama `/api/chat` + `/api/tags`)
//!
//! Security contract:
//! - Only non-secret provider metadata is stored in `{data_dir}/llm-providers.json`.
//! - API keys submitted through the API are written to [`jarvis_gateway::OsKeychain`]
//!   (or kept in process memory only when the host has no linked OS keyring — never plaintext disk).
//! - API keys are passed to `curl` through stdin `-K -` config lines, never CLI argv.
//! - Outbound prompts run through [`jarvis_gateway::redact`] when `scrub_secrets` is enabled.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use axum::extract::Path as UrlPath;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use jarvis_gateway::{is_retired_voice_model, redact, Keychain, OsKeychain, Secret};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::board_route;
use crate::llm_stream::{DeltaRestorer, StreamParser};

const PROVIDERS_FILE: &str = "llm-providers.json";
const MAX_PROVIDERS: usize = 64;
const MAX_MODELS_PER_PROVIDER: usize = 200;

static FILE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static SESSION_KEYS: OnceLock<Mutex<BTreeMap<String, Secret>>> = OnceLock::new();
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(1);

pub fn router() -> Router {
    Router::new()
        .route(
            "/v1/llm/providers",
            get(list_providers).post(upsert_provider),
        )
        .route("/v1/llm/providers/{id}", delete(delete_provider))
        .route("/v1/llm/providers/{id}/test", post(test_provider))
        .route("/v1/llm/chat", post(chat))
        .route("/v1/llm/models", get(list_models))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LlmProtocol {
    OpenaiCompatible,
    Anthropic,
    GoogleGemini,
    Ollama,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthMode {
    Keychain,
    EnvVar,
    None,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct StoredProvider {
    id: String,
    name: String,
    protocol: LlmProtocol,
    family: String,
    base_url: String,
    default_model: String,
    #[serde(default)]
    models: Vec<String>,
    auth_mode: AuthMode,
    #[serde(default)]
    api_key_env: String,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    #[serde(default)]
    is_default: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct ProvidersFile {
    #[serde(default)]
    providers: Vec<StoredProvider>,
}

#[derive(Debug, Serialize)]
struct ProviderView {
    id: String,
    name: String,
    protocol: LlmProtocol,
    family: String,
    base_url: String,
    default_model: String,
    models: Vec<String>,
    auth_mode: AuthMode,
    api_key_env: String,
    headers: BTreeMap<String, String>,
    is_default: bool,
    has_credential: bool,
    credential_source: &'static str,
}

#[derive(Debug, Serialize)]
struct PresetInfo {
    id: &'static str,
    name: &'static str,
    protocol: LlmProtocol,
    family: &'static str,
    base_url: &'static str,
    default_model: &'static str,
    auth_mode: AuthMode,
    api_key_env: &'static str,
    models: &'static [&'static str],
    note: &'static str,
}

const PRESETS: &[PresetInfo] = &[
    PresetInfo {
        id: "openai",
        name: "OpenAI",
        protocol: LlmProtocol::OpenaiCompatible,
        family: "open_ai",
        base_url: "https://api.openai.com/v1",
        default_model: "gpt-5.4",
        auth_mode: AuthMode::Keychain,
        api_key_env: "OPENAI_API_KEY",
        models: &["gpt-5.4", "gpt-5-mini", "o3", "gpt-4.1"],
        note: "Direct OpenAI API or compatible enterprise proxy",
    },
    PresetInfo {
        id: "anthropic",
        name: "Anthropic Claude",
        protocol: LlmProtocol::Anthropic,
        family: "anthropic",
        base_url: "https://api.anthropic.com",
        default_model: "claude-sonnet-4-6",
        auth_mode: AuthMode::Keychain,
        api_key_env: "ANTHROPIC_API_KEY",
        models: &[
            "claude-opus-4-6",
            "claude-sonnet-4-6",
            "claude-haiku-4-5-20251001",
        ],
        note: "Native Anthropic Messages API",
    },
    PresetInfo {
        id: "google-gemini",
        name: "Google Gemini",
        protocol: LlmProtocol::GoogleGemini,
        family: "google",
        base_url: "https://generativelanguage.googleapis.com",
        default_model: "gemini-2.5-pro",
        auth_mode: AuthMode::Keychain,
        api_key_env: "GEMINI_API_KEY",
        models: &["gemini-2.5-pro", "gemini-2.5-flash"],
        note: "Google AI Studio / Gemini REST API",
    },
    PresetInfo {
        id: "openrouter",
        name: "OpenRouter",
        protocol: LlmProtocol::OpenaiCompatible,
        family: "other",
        base_url: "https://openrouter.ai/api/v1",
        default_model: "anthropic/claude-sonnet-4-6",
        auth_mode: AuthMode::Keychain,
        api_key_env: "OPENROUTER_API_KEY",
        models: &[
            "anthropic/claude-sonnet-4-6",
            "openai/gpt-5.4",
            "google/gemini-2.5-pro",
            "deepseek/deepseek-r1",
        ],
        note: "Single key access to 300+ hosted models",
    },
    PresetInfo {
        id: "ollama",
        name: "Ollama (Local)",
        protocol: LlmProtocol::Ollama,
        family: "local",
        base_url: "http://127.0.0.1:11434",
        default_model: "llama3.3",
        auth_mode: AuthMode::None,
        api_key_env: "",
        models: &["llama3.3", "qwen2.5-coder:32b", "deepseek-r1:32b"],
        note: "Local Ollama daemon — auto-discovers installed models via /api/tags",
    },
    PresetInfo {
        id: "lm-studio",
        name: "LM Studio (Local)",
        protocol: LlmProtocol::OpenaiCompatible,
        family: "local",
        base_url: "http://127.0.0.1:1234/v1",
        default_model: "local-model",
        auth_mode: AuthMode::None,
        api_key_env: "",
        models: &["local-model"],
        note: "Local OpenAI-compatible server in LM Studio",
    },
    PresetInfo {
        id: "deepseek",
        name: "DeepSeek",
        protocol: LlmProtocol::OpenaiCompatible,
        family: "other",
        base_url: "https://api.deepseek.com/v1",
        default_model: "deepseek-chat",
        auth_mode: AuthMode::Keychain,
        api_key_env: "DEEPSEEK_API_KEY",
        models: &["deepseek-chat", "deepseek-reasoner"],
        note: "DeepSeek Chat & Reasoner API",
    },
    PresetInfo {
        id: "groq",
        name: "Groq",
        protocol: LlmProtocol::OpenaiCompatible,
        family: "other",
        base_url: "https://api.groq.com/openai/v1",
        default_model: "llama-3.3-70b-versatile",
        auth_mode: AuthMode::Keychain,
        api_key_env: "GROQ_API_KEY",
        models: &["llama-3.3-70b-versatile", "qwen-qwq-32b"],
        note: "Low-latency hosted open-weight inference",
    },
    PresetInfo {
        id: "xai",
        name: "xAI Grok",
        protocol: LlmProtocol::OpenaiCompatible,
        family: "other",
        base_url: "https://api.x.ai/v1",
        default_model: "grok-3",
        auth_mode: AuthMode::Keychain,
        api_key_env: "XAI_API_KEY",
        models: &["grok-3", "grok-3-mini"],
        note: "xAI Grok API",
    },
    PresetInfo {
        id: "mistral",
        name: "Mistral AI",
        protocol: LlmProtocol::OpenaiCompatible,
        family: "other",
        base_url: "https://api.mistral.ai/v1",
        default_model: "codestral-latest",
        auth_mode: AuthMode::Keychain,
        api_key_env: "MISTRAL_API_KEY",
        models: &["codestral-latest", "mistral-large-latest"],
        note: "Mistral & Codestral endpoints",
    },
    PresetInfo {
        id: "together",
        name: "Together AI",
        protocol: LlmProtocol::OpenaiCompatible,
        family: "other",
        base_url: "https://api.together.xyz/v1",
        default_model: "meta-llama/Llama-3.3-70B-Instruct-Turbo",
        auth_mode: AuthMode::Keychain,
        api_key_env: "TOGETHER_API_KEY",
        models: &[
            "meta-llama/Llama-3.3-70B-Instruct-Turbo",
            "Qwen/Qwen2.5-Coder-32B-Instruct",
        ],
        note: "Hosted open-source models via Together",
    },
    PresetInfo {
        id: "custom-openai",
        name: "Custom Gateway / vLLM / LiteLLM",
        protocol: LlmProtocol::OpenaiCompatible,
        family: "other",
        base_url: "http://127.0.0.1:8000/v1",
        default_model: "custom-model",
        auth_mode: AuthMode::Keychain,
        api_key_env: "CUSTOM_LLM_API_KEY",
        models: &["custom-model"],
        note: "Any OpenAI-compatible endpoint (vLLM, LiteLLM, Azure, llama.cpp, Bedrock gateway)",
    },
];

#[derive(Deserialize)]
struct UpsertProviderBody {
    id: String,
    name: String,
    protocol: LlmProtocol,
    #[serde(default)]
    family: String,
    base_url: String,
    default_model: String,
    #[serde(default)]
    models: Vec<String>,
    #[serde(default = "default_auth_mode")]
    auth_mode: AuthMode,
    #[serde(default)]
    api_key_env: String,
    #[serde(default)]
    api_key: Option<String>,
    #[serde(default)]
    clear_api_key: bool,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    #[serde(default)]
    is_default: bool,
}

fn default_auth_mode() -> AuthMode {
    AuthMode::Keychain
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub(crate) struct ChatMessage {
    pub(crate) role: String,
    pub(crate) content: String,
}

#[derive(Deserialize)]
pub(crate) struct ChatBody {
    #[serde(default)]
    pub(crate) provider_id: Option<String>,
    #[serde(default)]
    pub(crate) model: Option<String>,
    #[serde(default)]
    pub(crate) system: Option<String>,
    #[serde(default)]
    pub(crate) prompt: Option<String>,
    #[serde(default)]
    pub(crate) messages: Vec<ChatMessage>,
    #[serde(default)]
    pub(crate) temperature: Option<f32>,
    #[serde(default)]
    pub(crate) max_tokens: Option<u32>,
    #[serde(default = "default_scrub")]
    pub(crate) scrub_secrets: bool,
}

fn default_scrub() -> bool {
    true
}

#[derive(Debug)]
struct HttpResult {
    status: u16,
    body: String,
    latency_ms: u64,
}

struct TempFileGuard(PathBuf);

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

async fn list_providers() -> Response {
    let data_dir = match board_route::data_dir() {
        Ok(dir) => dir,
        Err(message) => return error(StatusCode::INTERNAL_SERVER_ERROR, message),
    };
    let stored = match with_lock(|| load_providers(&data_dir)) {
        Ok(list) => list,
        Err(message) => return error(StatusCode::INTERNAL_SERVER_ERROR, message),
    };
    let views: Vec<ProviderView> = stored.into_iter().map(view_of).collect();
    (
        StatusCode::OK,
        Json(json!({
            "providers": views,
            "presets": PRESETS,
            "keychain": OsKeychain::open().label(),
        })),
    )
        .into_response()
}

async fn list_models() -> Response {
    let data_dir = match board_route::data_dir() {
        Ok(dir) => dir,
        Err(message) => return error(StatusCode::INTERNAL_SERVER_ERROR, message),
    };
    let stored = match with_lock(|| load_providers(&data_dir)) {
        Ok(list) => list,
        Err(message) => return error(StatusCode::INTERNAL_SERVER_ERROR, message),
    };
    let mut entries = Vec::new();
    for provider in stored {
        let view = view_of(provider);
        let mut seen = BTreeSet::new();
        let mut candidates = Vec::new();
        if !view.default_model.is_empty() && seen.insert(view.default_model.clone()) {
            candidates.push(view.default_model.clone());
        }
        for model in &view.models {
            if seen.insert(model.clone()) {
                candidates.push(model.clone());
            }
        }
        for model in candidates {
            entries.push(json!({
                "provider_id": view.id,
                "provider_name": view.name,
                "protocol": view.protocol,
                "family": view.family,
                "model": model,
                "is_default_model": model == view.default_model,
                "is_default_provider": view.is_default,
                "has_credential": view.has_credential,
                "credential_source": view.credential_source,
            }));
        }
    }
    (StatusCode::OK, Json(json!({ "models": entries }))).into_response()
}

async fn upsert_provider(Json(body): Json<UpsertProviderBody>) -> Response {
    let data_dir = match board_route::data_dir() {
        Ok(dir) => dir,
        Err(message) => return error(StatusCode::INTERNAL_SERVER_ERROR, message),
    };
    let (provider, api_key, clear_api_key) = match validate_upsert(body) {
        Ok(parsed) => parsed,
        Err(message) => return error(StatusCode::BAD_REQUEST, message),
    };

    if clear_api_key {
        clear_stored_key(&provider.id);
    } else if let Some(key) = api_key {
        if let Err(message) = store_key(&provider.id, &key) {
            return error(StatusCode::BAD_REQUEST, message);
        }
    }

    let saved = match with_lock(|| {
        let mut list = load_providers(&data_dir)?;
        let existing_idx = list.iter().position(|item| item.id == provider.id);
        if existing_idx.is_none() && list.len() >= MAX_PROVIDERS {
            return Err(format!(
                "at most {MAX_PROVIDERS} LLM providers can be stored"
            ));
        }
        let make_default = provider.is_default || list.is_empty();
        if make_default {
            for item in &mut list {
                item.is_default = false;
            }
        }
        let mut next = provider.clone();
        next.is_default = make_default;
        if let Some(idx) = existing_idx {
            // Preserve previously discovered models if caller did not pass any extra ones.
            if next.models.len() <= 1 && !list[idx].models.is_empty() {
                for old in &list[idx].models {
                    if !next.models.contains(old) && next.models.len() < MAX_MODELS_PER_PROVIDER {
                        next.models.push(old.clone());
                    }
                }
            }
            list[idx] = next.clone();
        } else {
            list.push(next.clone());
        }
        save_providers(&data_dir, &list)?;
        Ok(next)
    }) {
        Ok(saved) => saved,
        Err(message) => return error(StatusCode::INTERNAL_SERVER_ERROR, message),
    };

    (StatusCode::OK, Json(json!({ "provider": view_of(saved) }))).into_response()
}

async fn delete_provider(UrlPath(id): UrlPath<String>) -> Response {
    if !safe_id(&id) {
        return error(StatusCode::BAD_REQUEST, "invalid provider id");
    }
    let data_dir = match board_route::data_dir() {
        Ok(dir) => dir,
        Err(message) => return error(StatusCode::INTERNAL_SERVER_ERROR, message),
    };
    let removed = match with_lock(|| -> Result<bool, String> {
        let mut list = load_providers(&data_dir)?;
        let before = list.len();
        list.retain(|item| item.id != id);
        if list.len() == before {
            return Ok(false);
        }
        if !list.is_empty() && !list.iter().any(|item| item.is_default) {
            list[0].is_default = true;
        }
        save_providers(&data_dir, &list)?;
        Ok(true)
    }) {
        Ok(removed) => removed,
        Err(message) => return error(StatusCode::INTERNAL_SERVER_ERROR, message),
    };
    if !removed {
        return error(StatusCode::NOT_FOUND, "provider not found");
    }
    clear_stored_key(&id);
    (StatusCode::OK, Json(json!({ "deleted": id }))).into_response()
}

async fn test_provider(UrlPath(id): UrlPath<String>) -> Response {
    if !safe_id(&id) {
        return error(StatusCode::BAD_REQUEST, "invalid provider id");
    }
    let data_dir = match board_route::data_dir() {
        Ok(dir) => dir,
        Err(message) => return error(StatusCode::INTERNAL_SERVER_ERROR, message),
    };
    let provider = match with_lock(|| load_providers(&data_dir)) {
        Ok(list) => match list.into_iter().find(|item| item.id == id) {
            Some(found) => found,
            None => return error(StatusCode::NOT_FOUND, "provider not found"),
        },
        Err(message) => return error(StatusCode::INTERNAL_SERVER_ERROR, message),
    };

    let resolved_secret = match resolve_secret(&provider) {
        Ok(secret) => secret,
        Err(message) => {
            return (
                StatusCode::FAILED_DEPENDENCY,
                Json(json!({
                    "ok": false,
                    "provider_id": provider.id,
                    "error": message,
                    "discovered_models": [],
                })),
            )
                .into_response();
        }
    };

    let provider_clone = provider.clone();
    let probe = tokio::task::spawn_blocking(move || {
        probe_provider(&provider_clone, resolved_secret.as_ref())
    })
    .await;

    match probe {
        Ok(Ok(ProbeSuccess {
            latency_ms,
            status_code,
            discovered,
        })) => {
            if !discovered.is_empty() {
                let _ = with_lock(|| -> Result<(), String> {
                    let mut list = load_providers(&data_dir)?;
                    if let Some(entry) = list.iter_mut().find(|item| item.id == provider.id) {
                        for model in &discovered {
                            if !is_retired_voice_model(model)
                                && !entry.models.contains(model)
                                && entry.models.len() < MAX_MODELS_PER_PROVIDER
                            {
                                entry.models.push(model.clone());
                            }
                        }
                        save_providers(&data_dir, &list)?;
                    }
                    Ok(())
                });
            }
            (
                StatusCode::OK,
                Json(json!({
                    "ok": true,
                    "provider_id": provider.id,
                    "protocol": provider.protocol,
                    "status_code": status_code,
                    "latency_ms": latency_ms,
                    "discovered_models": discovered,
                })),
            )
                .into_response()
        }
        Ok(Err(ProbeFailure {
            status_code,
            latency_ms,
            message,
        })) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({
                "ok": false,
                "provider_id": provider.id,
                "protocol": provider.protocol,
                "status_code": status_code,
                "latency_ms": latency_ms,
                "error": message,
                "discovered_models": [],
            })),
        )
            .into_response(),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    }
}

pub(crate) struct CompletionOutcome {
    pub(crate) provider_id: String,
    pub(crate) provider_name: String,
    pub(crate) protocol: LlmProtocol,
    pub(crate) family: String,
    pub(crate) model: String,
    pub(crate) text: String,
    pub(crate) latency_ms: u64,
    pub(crate) tokens_in: Option<u64>,
    pub(crate) tokens_out: Option<u64>,
    pub(crate) scrubbed_secrets: usize,
    /// Milliseconds from request dispatch to the first upstream text delta.
    /// Only set when the reply was really streamed.
    pub(crate) ttft_ms: Option<u64>,
    /// True when text deltas were delivered to the caller as they arrived.
    pub(crate) streamed: bool,
    /// Cost exactly as reported by the provider (for example OpenRouter `usage.cost`).
    pub(crate) cost_usd: Option<f64>,
    /// Why a streaming request fell back to a non-streaming one, if it did.
    pub(crate) stream_fallback: Option<String>,
}

impl CompletionOutcome {
    /// Output tokens per second over the generation window (first token → last byte).
    ///
    /// Only computed from measured timings and provider-reported `tokens_out`; `None`
    /// means "n/a", never an estimate.
    pub(crate) fn tokens_per_second(&self) -> Option<f64> {
        let ttft = self.ttft_ms?;
        let out = self.tokens_out?;
        let gen_ms = self.latency_ms.checked_sub(ttft)?;
        if gen_ms == 0 || out == 0 {
            return None;
        }
        let tps = (out as f64) * 1000.0 / (gen_ms as f64);
        Some((tps * 10.0).round() / 10.0)
    }

    /// HUD payload for SSE `status` / `done` events. Missing values are `null`.
    pub(crate) fn hud_json(&self) -> Value {
        json!({
            "ttft_ms": self.ttft_ms,
            "tps": self.tokens_per_second(),
            "total_ms": self.latency_ms,
            "tokens_in": self.tokens_in,
            "tokens_out": self.tokens_out,
            "cost_usd": self.cost_usd,
            "streamed": self.streamed,
            "stream_fallback": self.stream_fallback,
            "model": self.model,
            "provider": self.provider_name,
        })
    }
}

/// Provider, model and scrubbed outbound messages resolved for one completion.
struct PreparedCompletion {
    data_dir: PathBuf,
    provider: StoredProvider,
    model: String,
    secret: Option<Secret>,
    system: Option<String>,
    messages: Vec<ChatMessage>,
    redactions: Vec<jarvis_gateway::Redaction>,
    scrubbed_count: usize,
    temperature: Option<f32>,
    max_tokens: Option<u32>,
}

fn prepare_completion(body: ChatBody) -> Result<PreparedCompletion, (StatusCode, String)> {
    let data_dir = board_route::data_dir().map_err(|m| (StatusCode::INTERNAL_SERVER_ERROR, m))?;
    let providers = with_lock(|| load_providers(&data_dir))
        .map_err(|m| (StatusCode::INTERNAL_SERVER_ERROR, m))?;
    let provider = match body
        .provider_id
        .as_deref()
        .filter(|id| !id.trim().is_empty())
    {
        Some(id) => providers
            .into_iter()
            .find(|item| item.id == id)
            .ok_or_else(|| {
                (
                    StatusCode::NOT_FOUND,
                    format!("unknown LLM provider '{id}'"),
                )
            })?,
        None => providers
            .iter()
            .find(|item| item.is_default)
            .or_else(|| providers.first())
            .cloned()
            .ok_or_else(|| {
                (
                    StatusCode::FAILED_DEPENDENCY,
                    "no LLM provider configured yet — connect one under Models & LLMs".to_owned(),
                )
            })?,
    };

    let model = body
        .model
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .unwrap_or(&provider.default_model)
        .to_owned();
    if model.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "model id is empty".to_owned()));
    }
    if is_retired_voice_model(&model) {
        return Err((
            StatusCode::BAD_REQUEST,
            format!("retired voice model is refused: {model}"),
        ));
    }

    let mut messages = body.messages;
    if messages.is_empty() {
        if let Some(prompt) = body
            .prompt
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty())
        {
            messages.push(ChatMessage {
                role: "user".to_owned(),
                content: prompt.to_owned(),
            });
        }
    }
    if messages.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "provide a prompt or messages".to_owned(),
        ));
    }

    let secret = resolve_secret(&provider).map_err(|m| (StatusCode::FAILED_DEPENDENCY, m))?;

    let mut redactions = Vec::new();
    let mut scrubbed_count = 0usize;
    let system = body
        .system
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|raw| {
            let r = redact(raw, &[], body.scrub_secrets);
            scrubbed_count += r.replacement_count();
            let text = r.outbound.clone();
            redactions.push(r);
            text
        });
    let outbound_messages: Vec<ChatMessage> = messages
        .into_iter()
        .map(|msg| {
            let r = redact(&msg.content, &[], body.scrub_secrets);
            scrubbed_count += r.replacement_count();
            let text = r.outbound.clone();
            redactions.push(r);
            ChatMessage {
                role: msg.role,
                content: text,
            }
        })
        .collect();

    Ok(PreparedCompletion {
        data_dir,
        provider,
        model,
        secret,
        system,
        messages: outbound_messages,
        redactions,
        scrubbed_count,
        temperature: body.temperature,
        max_tokens: body.max_tokens,
    })
}

fn finish_outcome(
    data_dir: &Path,
    provider: StoredProvider,
    model: String,
    scrubbed_count: usize,
    reply: ChatReply,
) -> CompletionOutcome {
    let outcome = CompletionOutcome {
        provider_id: provider.id,
        provider_name: provider.name,
        protocol: provider.protocol,
        family: provider.family,
        model,
        text: reply.text,
        latency_ms: reply.latency_ms,
        tokens_in: reply.tokens_in,
        tokens_out: reply.tokens_out,
        scrubbed_secrets: scrubbed_count,
        ttft_ms: reply.ttft_ms,
        streamed: reply.streamed,
        cost_usd: reply.cost_usd,
        stream_fallback: reply.stream_fallback,
    };
    record_usage(data_dir, &outcome);
    outcome
}

pub(crate) async fn run_completion(
    body: ChatBody,
) -> Result<CompletionOutcome, (StatusCode, String)> {
    let prepared = prepare_completion(body)?;
    let PreparedCompletion {
        data_dir,
        provider,
        model,
        secret,
        system,
        messages,
        redactions,
        scrubbed_count,
        temperature,
        max_tokens,
    } = prepared;
    let provider_clone = provider.clone();
    let model_clone = model.clone();
    let call = tokio::task::spawn_blocking(move || {
        execute_chat(
            &provider_clone,
            secret.as_ref(),
            &model_clone,
            system.as_deref(),
            &messages,
            temperature,
            max_tokens,
        )
    })
    .await;

    match call {
        Ok(Ok(mut reply)) => {
            let mut restored = reply.text;
            for r in &redactions {
                restored = r.restore(&restored);
            }
            reply.text = restored;
            Ok(finish_outcome(
                &data_dir,
                provider,
                model,
                scrubbed_count,
                reply,
            ))
        }
        Ok(Err(message)) => Err((StatusCode::BAD_GATEWAY, message)),
        Err(err) => Err((StatusCode::INTERNAL_SERVER_ERROR, err.to_string())),
    }
}

/// Streaming twin of [`run_completion`].
///
/// Sends the request with the provider's native streaming switch and calls
/// `on_delta(text, ttft_ms)` for every restored text delta as it arrives
/// (`ttft_ms` is `Some` only on the first one). If the provider rejects streaming,
/// answers with a plain JSON body, or the stream fails before any text arrived, it
/// falls back to the non-streaming request; `CompletionOutcome::streamed` is then
/// `false` and no delta was delivered, so the caller renders the full text itself.
///
/// Secrets stay as protected as on the non-streaming path: the same `redact` scrub
/// runs on the outbound messages, the API key only travels through `curl -K -` stdin,
/// the JSON payload goes through the same `0600` ephemeral file, and provider errors
/// pass through `scrub_secret`.
pub(crate) async fn run_completion_stream<F>(
    body: ChatBody,
    on_delta: F,
    cancel: Option<Arc<AtomicBool>>,
) -> Result<CompletionOutcome, (StatusCode, String)>
where
    F: FnMut(&str, Option<u64>) + Send + 'static,
{
    let prepared = prepare_completion(body)?;
    let PreparedCompletion {
        data_dir,
        provider,
        model,
        secret,
        system,
        messages,
        redactions,
        scrubbed_count,
        temperature,
        max_tokens,
    } = prepared;
    let provider_clone = provider.clone();
    let model_clone = model.clone();
    let mut on_delta = on_delta;
    let call = tokio::task::spawn_blocking(move || {
        execute_chat_stream(
            &provider_clone,
            secret.as_ref(),
            &model_clone,
            system.as_deref(),
            &messages,
            temperature,
            max_tokens,
            redactions,
            &mut on_delta,
            cancel.as_deref(),
        )
    })
    .await;

    match call {
        Ok(Ok(reply)) => Ok(finish_outcome(
            &data_dir,
            provider,
            model,
            scrubbed_count,
            reply,
        )),
        Ok(Err(message)) => Err((StatusCode::BAD_GATEWAY, message)),
        Err(err) => Err((StatusCode::INTERNAL_SERVER_ERROR, err.to_string())),
    }
}

async fn chat(Json(body): Json<ChatBody>) -> Response {
    match run_completion(body).await {
        Ok(outcome) => (
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "provider_id": outcome.provider_id,
                "provider_name": outcome.provider_name,
                "protocol": outcome.protocol,
                "family": outcome.family,
                "model": outcome.model,
                "text": outcome.text,
                "latency_ms": outcome.latency_ms,
                "usage": {
                    "tokens_in": outcome.tokens_in,
                    "tokens_out": outcome.tokens_out,
                },
                "scrubbed_secrets": outcome.scrubbed_secrets,
            })),
        )
            .into_response(),
        Err((status, message)) => error(status, message),
    }
}

struct ChatReply {
    text: String,
    tokens_in: Option<u64>,
    tokens_out: Option<u64>,
    latency_ms: u64,
    ttft_ms: Option<u64>,
    streamed: bool,
    cost_usd: Option<f64>,
    stream_fallback: Option<String>,
}

/// URL, headers and JSON body for one chat request. `stream` flips each protocol's
/// native streaming switch; with `stream == false` the request is byte-identical to
/// the one `execute_chat` always sent.
#[allow(clippy::too_many_arguments)]
fn build_chat_request(
    provider: &StoredProvider,
    secret: Option<&Secret>,
    model: &str,
    system: Option<&str>,
    messages: &[ChatMessage],
    temperature: Option<f32>,
    max_tokens: Option<u32>,
    stream: bool,
) -> (String, BTreeMap<String, String>, Value) {
    let base = provider.base_url.trim_end_matches('/');
    let mut headers = provider.headers.clone();
    let (url, payload) = match provider.protocol {
        LlmProtocol::OpenaiCompatible => {
            let url = if base.ends_with("/chat/completions") {
                base.to_owned()
            } else {
                format!("{base}/chat/completions")
            };
            if let Some(secret) = secret {
                headers.insert(
                    "Authorization".to_owned(),
                    format!("Bearer {}", secret.expose_for_transport()),
                );
            }
            let mut wire_messages = Vec::new();
            if let Some(sys) = system {
                wire_messages.push(json!({ "role": "system", "content": sys }));
            }
            for msg in messages {
                wire_messages.push(json!({ "role": msg.role, "content": msg.content }));
            }
            let mut body = json!({
                "model": model,
                "messages": wire_messages,
            });
            if let Some(temp) = temperature {
                body["temperature"] = json!(temp);
            }
            if let Some(max) = max_tokens {
                body["max_tokens"] = json!(max);
            }
            if stream {
                body["stream"] = json!(true);
                body["stream_options"] = json!({ "include_usage": true });
            }
            (url, body)
        }
        LlmProtocol::Anthropic => {
            let url = if base.ends_with("/messages") {
                base.to_owned()
            } else if base.ends_with("/v1") {
                format!("{base}/messages")
            } else {
                format!("{base}/v1/messages")
            };
            if let Some(secret) = secret {
                headers.insert(
                    "x-api-key".to_owned(),
                    secret.expose_for_transport().to_owned(),
                );
            }
            headers
                .entry("anthropic-version".to_owned())
                .or_insert_with(|| "2023-06-01".to_owned());
            let wire_messages: Vec<Value> = messages
                .iter()
                .map(|msg| {
                    let role = if msg.role == "assistant" {
                        "assistant"
                    } else {
                        "user"
                    };
                    json!({ "role": role, "content": msg.content })
                })
                .collect();
            let mut body = json!({
                "model": model,
                "max_tokens": max_tokens.unwrap_or(1024),
                "messages": wire_messages,
            });
            if let Some(sys) = system {
                body["system"] = json!(sys);
            }
            if let Some(temp) = temperature {
                body["temperature"] = json!(temp);
            }
            if stream {
                body["stream"] = json!(true);
            }
            (url, body)
        }
        LlmProtocol::GoogleGemini => {
            let method = if stream {
                "streamGenerateContent?alt=sse"
            } else {
                "generateContent"
            };
            let url = if base.ends_with("/v1beta") {
                format!("{base}/models/{model}:{method}")
            } else {
                format!("{base}/v1beta/models/{model}:{method}")
            };
            if let Some(secret) = secret {
                headers.insert(
                    "x-goog-api-key".to_owned(),
                    secret.expose_for_transport().to_owned(),
                );
            }
            let contents: Vec<Value> = messages
                .iter()
                .map(|msg| {
                    let role = if msg.role == "assistant" || msg.role == "model" {
                        "model"
                    } else {
                        "user"
                    };
                    json!({
                        "role": role,
                        "parts": [{ "text": msg.content }],
                    })
                })
                .collect();
            let mut body = json!({ "contents": contents });
            if let Some(sys) = system {
                body["systemInstruction"] = json!({ "parts": [{ "text": sys }] });
            }
            let mut gen = serde_json::Map::new();
            if let Some(temp) = temperature {
                gen.insert("temperature".to_owned(), json!(temp));
            }
            if let Some(max) = max_tokens {
                gen.insert("maxOutputTokens".to_owned(), json!(max));
            }
            if !gen.is_empty() {
                body["generationConfig"] = Value::Object(gen);
            }
            (url, body)
        }
        LlmProtocol::Ollama => {
            let url = if base.ends_with("/api/chat") {
                base.to_owned()
            } else {
                format!("{base}/api/chat")
            };
            if let Some(secret) = secret {
                headers.insert(
                    "Authorization".to_owned(),
                    format!("Bearer {}", secret.expose_for_transport()),
                );
            }
            let mut wire_messages = Vec::new();
            if let Some(sys) = system {
                wire_messages.push(json!({ "role": "system", "content": sys }));
            }
            for msg in messages {
                wire_messages.push(json!({ "role": msg.role, "content": msg.content }));
            }
            let body = json!({
                "model": model,
                "stream": stream,
                "messages": wire_messages,
            });
            (url, body)
        }
    };
    (url, headers, payload)
}

fn execute_chat(
    provider: &StoredProvider,
    secret: Option<&Secret>,
    model: &str,
    system: Option<&str>,
    messages: &[ChatMessage],
    temperature: Option<f32>,
    max_tokens: Option<u32>,
) -> Result<ChatReply, String> {
    let (url, headers, payload) = build_chat_request(
        provider,
        secret,
        model,
        system,
        messages,
        temperature,
        max_tokens,
        false,
    );
    let response = curl_json("POST", &url, &headers, Some(&payload), secret)?;
    if !(200..300).contains(&response.status) {
        return Err(format!(
            "provider returned HTTP {}: {}",
            response.status,
            extract_provider_error(&response.body, secret)
        ));
    }
    let parsed: Value = serde_json::from_str(&response.body)
        .map_err(|err| format!("provider returned invalid JSON: {err}"))?;
    let (text, tokens_in, tokens_out) = parse_chat_reply(provider.protocol, &parsed)?;
    let cost_usd = parsed.pointer("/usage/cost").and_then(Value::as_f64);
    Ok(ChatReply {
        text,
        tokens_in,
        tokens_out,
        latency_ms: response.latency_ms,
        ttft_ms: None,
        streamed: false,
        cost_usd,
        stream_fallback: None,
    })
}

/// Streams one chat completion, falling back to [`execute_chat`] when streaming is
/// unsupported or fails before any text was delivered. Returned text is restored.
#[allow(clippy::too_many_arguments)]
fn execute_chat_stream(
    provider: &StoredProvider,
    secret: Option<&Secret>,
    model: &str,
    system: Option<&str>,
    messages: &[ChatMessage],
    temperature: Option<f32>,
    max_tokens: Option<u32>,
    redactions: Vec<jarvis_gateway::Redaction>,
    on_delta: &mut dyn FnMut(&str, Option<u64>),
    cancel: Option<&AtomicBool>,
) -> Result<ChatReply, String> {
    let (url, headers, payload) = build_chat_request(
        provider,
        secret,
        model,
        system,
        messages,
        temperature,
        max_tokens,
        true,
    );
    let accept = if provider.protocol == LlmProtocol::Ollama {
        "application/x-ndjson"
    } else {
        "text/event-stream"
    };
    let mut parser = StreamParser::new(provider.protocol);
    let mut restorer = DeltaRestorer::new(redactions);
    let mut restored_text = String::new();
    let mut ttft_ms: Option<u64> = None;
    let mut first_sent = false;
    let started = Instant::now();

    let mut deliver = |text: String, ttft: Option<u64>| {
        if text.is_empty() {
            return;
        }
        restored_text.push_str(&text);
        on_delta(&text, ttft);
    };

    let stream_result = curl_stream(
        &url,
        &headers,
        &payload,
        secret,
        accept,
        cancel,
        &mut |line| {
            if let Some(delta) = parser.feed_line(line) {
                if ttft_ms.is_none() {
                    ttft_ms =
                        Some(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX));
                }
                let out = restorer.push(&delta);
                if !out.is_empty() {
                    let ttft = if first_sent { None } else { ttft_ms };
                    first_sent = true;
                    deliver(out, ttft);
                }
            }
        },
    );
    if let Some(delta) = parser.finish() {
        if ttft_ms.is_none() {
            ttft_ms = Some(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX));
        }
        let out = restorer.push(&delta);
        let ttft = if first_sent { None } else { ttft_ms };
        if !out.is_empty() {
            first_sent = true;
        }
        deliver(out, ttft);
    }
    let tail = restorer.finish();
    let ttft_tail = if first_sent { None } else { ttft_ms };
    if !tail.is_empty() {
        first_sent = true;
    }
    deliver(tail, ttft_tail);
    let latency_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);

    if cancel.is_some_and(|c| c.load(Ordering::SeqCst)) {
        return Err("cancelled by owner".to_owned());
    }

    let fallback_reason: String = match stream_result {
        Ok(status) if (200..300).contains(&status) => {
            if let Some(err) = parser.error() {
                if first_sent {
                    return Err(format!(
                        "provider stream error: {}",
                        scrub_secret(err, secret)
                    ));
                }
                format!(
                    "stream error before first token: {}",
                    scrub_secret(err, secret)
                )
            } else if parser.events() > 0 {
                let usage = parser.usage().clone();
                return Ok(ChatReply {
                    text: restored_text,
                    tokens_in: usage.tokens_in,
                    tokens_out: usage.tokens_out,
                    latency_ms,
                    ttft_ms: if first_sent { ttft_ms } else { None },
                    streamed: first_sent,
                    cost_usd: usage.cost_usd,
                    stream_fallback: None,
                });
            } else if let Some(reply) = plain_json_reply(provider.protocol, parser.raw_body()) {
                // The endpoint ignored the stream switch and answered with one JSON body.
                let (text, tokens_in, tokens_out, cost_usd) = reply;
                return Ok(ChatReply {
                    text: restorer.restore_all(&text),
                    tokens_in,
                    tokens_out,
                    latency_ms,
                    ttft_ms: None,
                    streamed: false,
                    cost_usd,
                    stream_fallback: Some("provider answered without a stream".to_owned()),
                });
            } else {
                "provider returned no stream events".to_owned()
            }
        }
        Ok(status) => {
            let detail = parser
                .error()
                .map(|e| scrub_secret(e, secret))
                .unwrap_or_else(|| extract_provider_error(parser.raw_body(), secret));
            if first_sent {
                return Err(format!("provider returned HTTP {status}: {detail}"));
            }
            format!("stream request returned HTTP {status}: {detail}")
        }
        Err(message) => {
            if first_sent {
                return Err(message);
            }
            format!("stream transport failed: {message}")
        }
    };

    let mut reply = execute_chat(
        provider,
        secret,
        model,
        system,
        messages,
        temperature,
        max_tokens,
    )?;
    reply.text = restorer.restore_all(&reply.text);
    reply.stream_fallback = Some(fallback_reason);
    Ok(reply)
}

type PlainReply = (String, Option<u64>, Option<u64>, Option<f64>);

fn plain_json_reply(protocol: LlmProtocol, body: &str) -> Option<PlainReply> {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parsed: Value = serde_json::from_str(trimmed).ok()?;
    let (text, tokens_in, tokens_out) = parse_chat_reply(protocol, &parsed).ok()?;
    let cost = parsed.pointer("/usage/cost").and_then(Value::as_f64);
    Some((text, tokens_in, tokens_out, cost))
}

fn parse_chat_reply(
    protocol: LlmProtocol,
    parsed: &Value,
) -> Result<(String, Option<u64>, Option<u64>), String> {
    match protocol {
        LlmProtocol::OpenaiCompatible => {
            let content = parsed
                .pointer("/choices/0/message/content")
                .ok_or_else(|| "response missing choices[0].message.content".to_owned())?;
            let text = if let Some(s) = content.as_str() {
                s.to_owned()
            } else if let Some(parts) = content.as_array() {
                parts
                    .iter()
                    .filter_map(|part| part.get("text").and_then(Value::as_str))
                    .collect::<Vec<_>>()
                    .join("\n")
            } else {
                String::new()
            };
            let tokens_in = parsed
                .pointer("/usage/prompt_tokens")
                .and_then(Value::as_u64);
            let tokens_out = parsed
                .pointer("/usage/completion_tokens")
                .and_then(Value::as_u64);
            Ok((text, tokens_in, tokens_out))
        }
        LlmProtocol::Anthropic => {
            let text = parsed
                .get("content")
                .and_then(Value::as_array)
                .map(|blocks| {
                    blocks
                        .iter()
                        .filter_map(|block| block.get("text").and_then(Value::as_str))
                        .collect::<Vec<_>>()
                        .join("\n")
                })
                .ok_or_else(|| "response missing Anthropic content array".to_owned())?;
            let tokens_in = parsed
                .pointer("/usage/input_tokens")
                .and_then(Value::as_u64);
            let tokens_out = parsed
                .pointer("/usage/output_tokens")
                .and_then(Value::as_u64);
            Ok((text, tokens_in, tokens_out))
        }
        LlmProtocol::GoogleGemini => {
            let text = parsed
                .pointer("/candidates/0/content/parts")
                .and_then(Value::as_array)
                .map(|parts| {
                    parts
                        .iter()
                        .filter_map(|part| part.get("text").and_then(Value::as_str))
                        .collect::<Vec<_>>()
                        .join("\n")
                })
                .ok_or_else(|| "response missing Gemini candidates[0].content.parts".to_owned())?;
            let tokens_in = parsed
                .pointer("/usageMetadata/promptTokenCount")
                .and_then(Value::as_u64);
            let tokens_out = parsed
                .pointer("/usageMetadata/candidatesTokenCount")
                .and_then(Value::as_u64);
            Ok((text, tokens_in, tokens_out))
        }
        LlmProtocol::Ollama => {
            let text = parsed
                .pointer("/message/content")
                .and_then(Value::as_str)
                .ok_or_else(|| "response missing Ollama message.content".to_owned())?
                .to_owned();
            let tokens_in = parsed.get("prompt_eval_count").and_then(Value::as_u64);
            let tokens_out = parsed.get("eval_count").and_then(Value::as_u64);
            Ok((text, tokens_in, tokens_out))
        }
    }
}

struct ProbeSuccess {
    latency_ms: u64,
    status_code: u16,
    discovered: Vec<String>,
}

struct ProbeFailure {
    status_code: u16,
    latency_ms: u64,
    message: String,
}

fn probe_provider(
    provider: &StoredProvider,
    secret: Option<&Secret>,
) -> Result<ProbeSuccess, ProbeFailure> {
    let base = provider.base_url.trim_end_matches('/');
    let mut headers = provider.headers.clone();
    let url = match provider.protocol {
        LlmProtocol::OpenaiCompatible => {
            if let Some(secret) = secret {
                headers.insert(
                    "Authorization".to_owned(),
                    format!("Bearer {}", secret.expose_for_transport()),
                );
            }
            if base.ends_with("/models") {
                base.to_owned()
            } else {
                format!("{base}/models")
            }
        }
        LlmProtocol::Anthropic => {
            if let Some(secret) = secret {
                headers.insert(
                    "x-api-key".to_owned(),
                    secret.expose_for_transport().to_owned(),
                );
            }
            headers
                .entry("anthropic-version".to_owned())
                .or_insert_with(|| "2023-06-01".to_owned());
            if base.ends_with("/v1") {
                format!("{base}/models")
            } else {
                format!("{base}/v1/models")
            }
        }
        LlmProtocol::GoogleGemini => {
            if let Some(secret) = secret {
                headers.insert(
                    "x-goog-api-key".to_owned(),
                    secret.expose_for_transport().to_owned(),
                );
            }
            if base.ends_with("/v1beta") {
                format!("{base}/models")
            } else {
                format!("{base}/v1beta/models")
            }
        }
        LlmProtocol::Ollama => {
            if let Some(secret) = secret {
                headers.insert(
                    "Authorization".to_owned(),
                    format!("Bearer {}", secret.expose_for_transport()),
                );
            }
            format!("{base}/api/tags")
        }
    };

    let response =
        curl_json("GET", &url, &headers, None, secret).map_err(|message| ProbeFailure {
            status_code: 0,
            latency_ms: 0,
            message,
        })?;
    if !(200..300).contains(&response.status) {
        return Err(ProbeFailure {
            status_code: response.status,
            latency_ms: response.latency_ms,
            message: extract_provider_error(&response.body, secret),
        });
    }

    let discovered = parse_discovered_models(provider.protocol, &response.body);
    Ok(ProbeSuccess {
        latency_ms: response.latency_ms,
        status_code: response.status,
        discovered,
    })
}

fn parse_discovered_models(protocol: LlmProtocol, body: &str) -> Vec<String> {
    let Ok(parsed) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    match protocol {
        LlmProtocol::OpenaiCompatible | LlmProtocol::Anthropic => {
            if let Some(items) = parsed.get("data").and_then(Value::as_array) {
                for item in items {
                    if let Some(id) = item.get("id").and_then(Value::as_str) {
                        if !id.is_empty()
                            && !is_retired_voice_model(id)
                            && seen.insert(id.to_owned())
                            && out.len() < MAX_MODELS_PER_PROVIDER
                        {
                            out.push(id.to_owned());
                        }
                    }
                }
            }
        }
        LlmProtocol::GoogleGemini => {
            if let Some(items) = parsed.get("models").and_then(Value::as_array) {
                for item in items {
                    if let Some(raw) = item.get("name").and_then(Value::as_str) {
                        let id = raw.strip_prefix("models/").unwrap_or(raw);
                        if !id.is_empty()
                            && !is_retired_voice_model(id)
                            && seen.insert(id.to_owned())
                            && out.len() < MAX_MODELS_PER_PROVIDER
                        {
                            out.push(id.to_owned());
                        }
                    }
                }
            }
        }
        LlmProtocol::Ollama => {
            if let Some(items) = parsed.get("models").and_then(Value::as_array) {
                for item in items {
                    if let Some(id) = item.get("name").and_then(Value::as_str) {
                        if !id.is_empty()
                            && !is_retired_voice_model(id)
                            && seen.insert(id.to_owned())
                            && out.len() < MAX_MODELS_PER_PROVIDER
                        {
                            out.push(id.to_owned());
                        }
                    }
                }
            }
        }
    }
    out
}

fn curl_json(
    method: &str,
    url: &str,
    headers: &BTreeMap<String, String>,
    body: Option<&Value>,
    secret: Option<&Secret>,
) -> Result<HttpResult, String> {
    let mut config = String::new();
    config.push_str("silent\nshow-error\n");
    config.push_str("connect-timeout = 10\n");
    config.push_str("max-time = 60\n");
    config.push_str(&format!("request = \"{}\"\n", escape_curl(method)));
    config.push_str("header = \"Accept: application/json\"\n");
    config.push_str("header = \"User-Agent: jarvisd\"\n");
    if body.is_some() {
        config.push_str("header = \"Content-Type: application/json\"\n");
    }
    for (key, value) in headers {
        if key.chars().any(char::is_control) || value.chars().any(char::is_control) {
            return Err("request header contains control characters".to_owned());
        }
        config.push_str(&format!(
            "header = \"{}: {}\"\n",
            escape_curl(key),
            escape_curl(value)
        ));
    }
    config.push_str(&format!("url = \"{}\"\n", escape_curl(url)));
    config.push_str("write-out = \"\\n%{http_code}\"\n");

    let _temp_guard = if let Some(payload) = body {
        let bytes = serde_json::to_vec(payload).map_err(|err| err.to_string())?;
        let path = write_ephemeral_payload(&bytes)?;
        config.push_str(&format!(
            "data-binary = \"@{}\"\n",
            escape_curl(&path.to_string_lossy())
        ));
        Some(TempFileGuard(path))
    } else {
        None
    };

    let started = Instant::now();
    let mut child = Command::new("curl")
        .args(["-K", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("failed to run curl: {err}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(config.as_bytes())
            .map_err(|err| format!("failed writing request config: {err}"))?;
    }
    let output = child
        .wait_with_output()
        .map_err(|err| format!("LLM request failed: {err}"))?;
    let latency_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);

    if !output.status.success() {
        let stderr = scrub_secret(&String::from_utf8_lossy(&output.stderr), secret);
        return Err(format!("connection failed: {}", stderr.trim()));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let (resp_body, code) = text
        .rsplit_once('\n')
        .ok_or_else(|| "provider returned an empty HTTP response".to_owned())?;
    let status: u16 = code.trim().parse().unwrap_or(0);
    Ok(HttpResult {
        status,
        body: resp_body.to_owned(),
        latency_ms,
    })
}

/// Marker written by curl's `--write-out` to stderr after the body, so stdout stays
/// a pure byte stream that can be parsed line by line while it arrives.
const STATUS_MARKER: &str = "__JARVIS_HTTP_STATUS__";

/// POST `body` and hand each response line to `on_line` as soon as curl receives it
/// (`curl -N`, no output buffering). Returns the HTTP status code.
///
/// Same transport hardening as [`curl_json`]: request config (including the API key
/// header) goes through stdin `-K -`, never argv; the payload goes through a `0600`
/// ephemeral file removed on drop; curl errors are passed through `scrub_secret`.
/// When `cancel` flips to true the curl child is killed.
fn curl_stream(
    url: &str,
    headers: &BTreeMap<String, String>,
    body: &Value,
    secret: Option<&Secret>,
    accept: &str,
    cancel: Option<&AtomicBool>,
    on_line: &mut dyn FnMut(&str),
) -> Result<u16, String> {
    let mut config = String::new();
    config.push_str("silent\nshow-error\nno-buffer\n");
    config.push_str("connect-timeout = 10\n");
    config.push_str("max-time = 300\n");
    config.push_str("request = \"POST\"\n");
    config.push_str(&format!("header = \"Accept: {}\"\n", escape_curl(accept)));
    config.push_str("header = \"User-Agent: jarvisd\"\n");
    config.push_str("header = \"Content-Type: application/json\"\n");
    for (key, value) in headers {
        if key.chars().any(char::is_control) || value.chars().any(char::is_control) {
            return Err("request header contains control characters".to_owned());
        }
        config.push_str(&format!(
            "header = \"{}: {}\"\n",
            escape_curl(key),
            escape_curl(value)
        ));
    }
    config.push_str(&format!("url = \"{}\"\n", escape_curl(url)));
    config.push_str(&format!(
        "write-out = \"%{{stderr}}\\n{STATUS_MARKER}%{{http_code}}\\n\"\n"
    ));
    let bytes = serde_json::to_vec(body).map_err(|err| err.to_string())?;
    let path = write_ephemeral_payload(&bytes)?;
    config.push_str(&format!(
        "data-binary = \"@{}\"\n",
        escape_curl(&path.to_string_lossy())
    ));
    let _temp_guard = TempFileGuard(path);

    let mut child = Command::new("curl")
        .args(["-K", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("failed to run curl: {err}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(config.as_bytes())
            .map_err(|err| format!("failed writing request config: {err}"))?;
    }
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "curl stdout unavailable".to_owned())?;
    let mut stderr = child
        .stderr
        .take()
        .ok_or_else(|| "curl stderr unavailable".to_owned())?;
    let child = Mutex::new(child);
    let finished = AtomicBool::new(false);
    let cancelled = AtomicBool::new(false);

    let read_result: Result<(), String> = std::thread::scope(|scope| {
        if let Some(flag) = cancel {
            let child = &child;
            let finished = &finished;
            let cancelled = &cancelled;
            scope.spawn(move || {
                while !finished.load(Ordering::SeqCst) {
                    if flag.load(Ordering::SeqCst) {
                        cancelled.store(true, Ordering::SeqCst);
                        if let Ok(mut c) = child.lock() {
                            let _ = c.kill();
                        }
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(40));
                }
            });
        }
        let mut reader = BufReader::new(stdout);
        let mut buf: Vec<u8> = Vec::with_capacity(4096);
        let outcome = loop {
            buf.clear();
            match reader.read_until(b'\n', &mut buf) {
                Ok(0) => break Ok(()),
                Ok(_) => {
                    let line = String::from_utf8_lossy(&buf);
                    on_line(&line);
                }
                Err(err) => break Err(format!("reading provider stream failed: {err}")),
            }
        };
        finished.store(true, Ordering::SeqCst);
        outcome
    });

    let mut err_text = String::new();
    let _ = stderr.read_to_string(&mut err_text);
    let status = child
        .into_inner()
        .map_err(|_| "curl child lock poisoned".to_owned())?
        .wait()
        .map_err(|err| format!("LLM stream failed: {err}"))?;
    if cancelled.load(Ordering::SeqCst) {
        return Err("cancelled by owner".to_owned());
    }
    read_result?;
    let code = err_text
        .lines()
        .rev()
        .find_map(|line| line.strip_prefix(STATUS_MARKER))
        .and_then(|c| c.trim().parse::<u16>().ok())
        .unwrap_or(0);
    if !status.success() {
        let diag: String = err_text
            .lines()
            .filter(|line| !line.starts_with(STATUS_MARKER))
            .collect::<Vec<_>>()
            .join(" ");
        return Err(format!(
            "connection failed: {}",
            scrub_secret(diag.trim(), secret)
        ));
    }
    Ok(code)
}

fn write_ephemeral_payload(bytes: &[u8]) -> Result<PathBuf, String> {
    let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("jarvis-llm-{}-{seq}.json", std::process::id()));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(&path)
        .map_err(|err| format!("cannot create temporary request body: {err}"))?;
    file.write_all(bytes)
        .map_err(|err| format!("cannot write temporary request body: {err}"))?;
    Ok(path)
}

fn escape_curl(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

fn extract_provider_error(body: &str, secret: Option<&Secret>) -> String {
    let raw = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|parsed| {
            parsed
                .pointer("/error/message")
                .and_then(Value::as_str)
                .or_else(|| parsed.get("error").and_then(Value::as_str))
                .or_else(|| parsed.get("message").and_then(Value::as_str))
                .map(str::to_owned)
        })
        .unwrap_or_else(|| {
            let trimmed = body.trim();
            if trimmed.is_empty() {
                "empty error body".to_owned()
            } else {
                trimmed.chars().take(240).collect()
            }
        });
    scrub_secret(&raw, secret)
}

fn scrub_secret(text: &str, secret: Option<&Secret>) -> String {
    match secret {
        Some(sec) => text.replace(sec.expose_for_transport(), "[redacted]"),
        None => text.to_owned(),
    }
}

fn validate_upsert(
    body: UpsertProviderBody,
) -> Result<(StoredProvider, Option<String>, bool), String> {
    let id = body.id.trim().to_ascii_lowercase();
    if !safe_id(&id) {
        return Err("provider id must be 1..64 lowercase letters, digits, '-' or '_'".to_owned());
    }
    let name = body.name.trim().to_owned();
    if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
        return Err("provider name must be 1..80 printable characters".to_owned());
    }
    let base_url = body.base_url.trim().trim_end_matches('/').to_owned();
    if !(base_url.starts_with("http://") || base_url.starts_with("https://"))
        || base_url.len() > 2048
        || base_url
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return Err("base_url must be a valid http:// or https:// URL without spaces".to_owned());
    }
    let default_model = body.default_model.trim().to_owned();
    if default_model.is_empty() || default_model.chars().any(char::is_control) {
        return Err("default_model must be a non-empty model id".to_owned());
    }
    if is_retired_voice_model(&default_model) {
        return Err(format!("retired voice model is refused: {default_model}"));
    }
    let family = {
        let trimmed = body.family.trim();
        if trimmed.is_empty() {
            default_family(body.protocol).to_owned()
        } else {
            trimmed.to_ascii_lowercase()
        }
    };
    let mut models = Vec::new();
    let mut seen = BTreeSet::new();
    seen.insert(default_model.clone());
    models.push(default_model.clone());
    for raw in body.models {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
            continue;
        }
        if is_retired_voice_model(trimmed) {
            return Err(format!("retired voice model is refused: {trimmed}"));
        }
        if seen.insert(trimmed.to_owned()) && models.len() < MAX_MODELS_PER_PROVIDER {
            models.push(trimmed.to_owned());
        }
    }
    let api_key_env = body.api_key_env.trim().to_owned();
    if !api_key_env.is_empty()
        && !api_key_env
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
    {
        return Err("api_key_env must contain only ASCII letters, digits, or '_'".to_owned());
    }
    let mut headers = BTreeMap::new();
    for (key, value) in body.headers {
        let k = key.trim().to_owned();
        let v = value.trim().to_owned();
        if k.is_empty() {
            continue;
        }
        if k.chars().any(char::is_control) || v.chars().any(char::is_control) {
            return Err("custom headers must not contain control characters".to_owned());
        }
        let lower = k.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "authorization" | "x-api-key" | "x-goog-api-key"
        ) {
            return Err(
                "pass credentials via api_key or api_key_env, never in custom headers".to_owned(),
            );
        }
        headers.insert(k, v);
    }
    let api_key = body
        .api_key
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    if let Some(ref key) = api_key {
        if key.chars().any(char::is_control) {
            return Err("api_key must not contain control characters".to_owned());
        }
    }
    Ok((
        StoredProvider {
            id,
            name,
            protocol: body.protocol,
            family,
            base_url,
            default_model,
            models,
            auth_mode: body.auth_mode,
            api_key_env,
            headers,
            is_default: body.is_default,
        },
        api_key,
        body.clear_api_key,
    ))
}

fn default_family(protocol: LlmProtocol) -> &'static str {
    match protocol {
        LlmProtocol::OpenaiCompatible => "open_ai",
        LlmProtocol::Anthropic => "anthropic",
        LlmProtocol::GoogleGemini => "google",
        LlmProtocol::Ollama => "local",
    }
}

fn slot_for(id: &str) -> String {
    format!("llm:{id}")
}

fn session_keys() -> &'static Mutex<BTreeMap<String, Secret>> {
    SESSION_KEYS.get_or_init(|| Mutex::new(BTreeMap::new()))
}

fn store_key(id: &str, raw: &str) -> Result<(), String> {
    let secret = Secret::new(raw).map_err(|err| err.to_string())?;
    let slot = slot_for(id);
    // Prefer OS keychain; keep in-process session memory fallback when headless CI lacks a linked keyring.
    let mut kc = OsKeychain::open();
    if kc.put(&slot, secret.clone()).is_ok() {
        let mut mem = session_keys()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        mem.remove(&slot);
        return Ok(());
    }
    let mut mem = session_keys()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    mem.insert(slot, secret);
    Ok(())
}

fn clear_stored_key(id: &str) {
    let slot = slot_for(id);
    let mut mem = session_keys()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    mem.remove(&slot);
}

fn lookup_credential(provider: &StoredProvider) -> (Option<Secret>, &'static str) {
    match provider.auth_mode {
        AuthMode::None => (None, "none"),
        AuthMode::EnvVar => {
            if !provider.api_key_env.is_empty() {
                if let Ok(val) = std::env::var(&provider.api_key_env) {
                    if let Ok(secret) = Secret::new(val.trim()) {
                        return (Some(secret), "env_var");
                    }
                }
            }
            (None, "missing")
        }
        AuthMode::Keychain => {
            let slot = slot_for(&provider.id);
            if let Ok(secret) = OsKeychain::open().get(&slot) {
                return (Some(secret), "os_keychain");
            }
            {
                let mem = session_keys()
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if let Some(secret) = mem.get(&slot).cloned() {
                    return (Some(secret), "session_memory");
                }
            }
            if !provider.api_key_env.is_empty() {
                if let Ok(val) = std::env::var(&provider.api_key_env) {
                    if let Ok(secret) = Secret::new(val.trim()) {
                        return (Some(secret), "env_var");
                    }
                }
            }
            (None, "missing")
        }
    }
}

fn resolve_secret(provider: &StoredProvider) -> Result<Option<Secret>, String> {
    let (secret, source) = lookup_credential(provider);
    if provider.auth_mode == AuthMode::None {
        return Ok(None);
    }
    if secret.is_some() {
        return Ok(secret);
    }
    let hint = if !provider.api_key_env.is_empty() {
        format!(
            "missing API key for {} (store a key or set {})",
            provider.name, provider.api_key_env
        )
    } else {
        format!("missing API key for {} (source: {source})", provider.name)
    };
    Err(hint)
}

fn view_of(provider: StoredProvider) -> ProviderView {
    let (secret, source) = lookup_credential(&provider);
    let has_credential = provider.auth_mode == AuthMode::None || secret.is_some();
    ProviderView {
        id: provider.id,
        name: provider.name,
        protocol: provider.protocol,
        family: provider.family,
        base_url: provider.base_url,
        default_model: provider.default_model,
        models: provider.models,
        auth_mode: provider.auth_mode,
        api_key_env: provider.api_key_env,
        headers: provider.headers,
        is_default: provider.is_default,
        has_credential,
        credential_source: source,
    }
}

fn with_lock<T>(f: impl FnOnce() -> T) -> T {
    let mutex = FILE_LOCK.get_or_init(|| Mutex::new(()));
    let _guard = mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    f()
}

fn load_providers(data_dir: &Path) -> Result<Vec<StoredProvider>, String> {
    let path = data_dir.join(PROVIDERS_FILE);
    match fs::read_to_string(&path) {
        Ok(raw) => {
            let parsed: ProvidersFile = serde_json::from_str(&raw)
                .map_err(|err| format!("corrupt {}: {err}", path.display()))?;
            Ok(parsed.providers)
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(err) => Err(format!("cannot read {}: {err}", path.display())),
    }
}

fn save_providers(data_dir: &Path, providers: &[StoredProvider]) -> Result<(), String> {
    fs::create_dir_all(data_dir)
        .map_err(|err| format!("cannot create {}: {err}", data_dir.display()))?;
    let path = data_dir.join(PROVIDERS_FILE);
    let tmp = data_dir.join(format!("{PROVIDERS_FILE}.{}.tmp", std::process::id()));
    let doc = ProvidersFile {
        providers: providers.to_vec(),
    };
    let mut bytes = serde_json::to_vec_pretty(&doc).map_err(|err| err.to_string())?;
    bytes.push(b'\n');
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&tmp)
        .map_err(|err| format!("cannot write {}: {err}", tmp.display()))?;
    file.write_all(&bytes)
        .map_err(|err| format!("cannot write {}: {err}", tmp.display()))?;
    file.sync_all()
        .map_err(|err| format!("cannot sync {}: {err}", tmp.display()))?;
    fs::rename(&tmp, &path).map_err(|err| format!("cannot replace {}: {err}", path.display()))
}

fn safe_id(value: &str) -> bool {
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_alphanumeric()
        && value.len() <= 64
        && value
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-' || ch == '_')
}

fn error(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(json!({ "error": message.into() }))).into_response()
}

const USAGE_LOG_FILE: &str = "llm-usage.jsonl";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct UsageRecord {
    ts_ms: i64,
    provider_id: String,
    provider_name: String,
    family: String,
    model: String,
    tokens_in: u64,
    tokens_out: u64,
    latency_ms: u64,
    scrubbed_secrets: usize,
}

fn now_usage_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn record_usage(data_dir: &Path, outcome: &CompletionOutcome) {
    let record = UsageRecord {
        ts_ms: now_usage_ms(),
        provider_id: outcome.provider_id.clone(),
        provider_name: outcome.provider_name.clone(),
        family: outcome.family.clone(),
        model: outcome.model.clone(),
        tokens_in: outcome.tokens_in.unwrap_or(0),
        tokens_out: outcome.tokens_out.unwrap_or(0),
        latency_ms: outcome.latency_ms,
        scrubbed_secrets: outcome.scrubbed_secrets,
    };
    let _ = with_lock(|| -> Result<(), String> {
        let _ = fs::create_dir_all(data_dir);
        let path = data_dir.join(USAGE_LOG_FILE);
        let mut line = serde_json::to_string(&record).map_err(|e| e.to_string())?;
        line.push('\n');
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|e| e.to_string())?;
        file.write_all(line.as_bytes()).map_err(|e| e.to_string())
    });
}

pub(crate) fn providers_snapshot() -> Vec<Value> {
    let Ok(data_dir) = board_route::data_dir() else {
        return Vec::new();
    };
    let Ok(list) = with_lock(|| load_providers(&data_dir)) else {
        return Vec::new();
    };
    list.into_iter()
        .map(|p| {
            json!({
                "id": p.id,
                "name": p.name,
                "protocol": p.protocol,
                "family": p.family,
                "default_model": p.default_model,
                "models_count": p.models.len().max(1),
                "is_default": p.is_default,
            })
        })
        .collect()
}

/// Preset provider API-key env vars that are set and non-empty on this host.
///
/// Reports the variable *name* and the preset it belongs to. The value is never read
/// into the response.
pub(crate) fn preset_env_keys_present() -> Vec<Value> {
    PRESETS
        .iter()
        .filter(|preset| !preset.api_key_env.is_empty())
        .filter(|preset| {
            std::env::var_os(preset.api_key_env)
                .map(|v| !v.is_empty())
                .unwrap_or(false)
        })
        .map(|preset| {
            json!({
                "kind": "env_key",
                "id": preset.id,
                "name": preset.name,
                "env": preset.api_key_env,
                "protocol": preset.protocol,
                "family": preset.family,
                "default_model": preset.default_model,
                "base_url": preset.base_url,
                "available": true,
                "configured": false,
            })
        })
        .collect()
}

pub(crate) fn token_meter_summary() -> Value {
    let Ok(data_dir) = board_route::data_dir() else {
        return json!({
            "measured": true,
            "total_calls": 0,
            "total_tokens_in": 0,
            "total_tokens_out": 0,
            "total_tokens": 0,
            "total_scrubbed_secrets": 0,
            "window_5h_tokens": 0,
            "window_24h_tokens": 0,
            "window_7d_tokens": 0,
            "providers": [],
        });
    };
    let records: Vec<UsageRecord> = with_lock(|| -> Result<Vec<UsageRecord>, String> {
        let path = data_dir.join(USAGE_LOG_FILE);
        let Ok(raw) = fs::read_to_string(&path) else {
            return Ok(Vec::new());
        };
        Ok(raw
            .lines()
            .filter_map(|line| serde_json::from_str::<UsageRecord>(line).ok())
            .collect())
    })
    .unwrap_or_default();

    let now = now_usage_ms();
    let cutoff_5h = now.saturating_sub(5 * 3600 * 1000);
    let cutoff_24h = now.saturating_sub(24 * 3600 * 1000);
    let cutoff_7d = now.saturating_sub(7 * 24 * 3600 * 1000);

    let mut total_calls = 0u64;
    let mut total_in = 0u64;
    let mut total_out = 0u64;
    let mut total_scrubbed = 0usize;
    let mut w5h = 0u64;
    let mut w24h = 0u64;
    let mut w7d = 0u64;

    #[derive(Default)]
    struct ProvAgg {
        name: String,
        family: String,
        calls: u64,
        tokens_in: u64,
        tokens_out: u64,
        window_5h_tokens: u64,
        window_7d_tokens: u64,
        latency_sum_ms: u64,
        last_model: String,
    }
    let mut by_provider: BTreeMap<String, ProvAgg> = BTreeMap::new();

    for rec in &records {
        let sum = rec.tokens_in.saturating_add(rec.tokens_out);
        total_calls += 1;
        total_in = total_in.saturating_add(rec.tokens_in);
        total_out = total_out.saturating_add(rec.tokens_out);
        total_scrubbed = total_scrubbed.saturating_add(rec.scrubbed_secrets);
        if rec.ts_ms >= cutoff_5h {
            w5h = w5h.saturating_add(sum);
        }
        if rec.ts_ms >= cutoff_24h {
            w24h = w24h.saturating_add(sum);
        }
        if rec.ts_ms >= cutoff_7d {
            w7d = w7d.saturating_add(sum);
        }
        let agg = by_provider
            .entry(rec.provider_id.clone())
            .or_insert_with(|| ProvAgg {
                name: rec.provider_name.clone(),
                family: rec.family.clone(),
                ..ProvAgg::default()
            });
        agg.calls += 1;
        agg.tokens_in = agg.tokens_in.saturating_add(rec.tokens_in);
        agg.tokens_out = agg.tokens_out.saturating_add(rec.tokens_out);
        if rec.ts_ms >= cutoff_5h {
            agg.window_5h_tokens = agg.window_5h_tokens.saturating_add(sum);
        }
        if rec.ts_ms >= cutoff_7d {
            agg.window_7d_tokens = agg.window_7d_tokens.saturating_add(sum);
        }
        agg.latency_sum_ms = agg.latency_sum_ms.saturating_add(rec.latency_ms);
        agg.last_model = rec.model.clone();
    }

    let providers: Vec<Value> = by_provider
        .into_iter()
        .map(|(id, agg)| {
            let avg_latency_ms = agg.latency_sum_ms.checked_div(agg.calls).unwrap_or(0);
            json!({
                "provider_id": id,
                "provider_name": agg.name,
                "family": agg.family,
                "last_model": agg.last_model,
                "calls": agg.calls,
                "tokens_in": agg.tokens_in,
                "tokens_out": agg.tokens_out,
                "total_tokens": agg.tokens_in.saturating_add(agg.tokens_out),
                "window_5h_tokens": agg.window_5h_tokens,
                "window_7d_tokens": agg.window_7d_tokens,
                "avg_latency_ms": avg_latency_ms,
            })
        })
        .collect();

    json!({
        "measured": true,
        "total_calls": total_calls,
        "total_tokens_in": total_in,
        "total_tokens_out": total_out,
        "total_tokens": total_in.saturating_add(total_out),
        "total_scrubbed_secrets": total_scrubbed,
        "window_5h_tokens": w5h,
        "window_24h_tokens": w24h,
        "window_7d_tokens": w7d,
        "providers": providers,
    })
}
