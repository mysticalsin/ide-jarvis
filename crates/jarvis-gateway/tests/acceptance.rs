//! M13 model gateway. Each test names the requirement it checks.
//!
//! The provider is [`jarvis_gateway::MockProvider`] (label `MOCK`). It records
//! the prompt it was given and does not open a socket. The keychain in these
//! tests is [`jarvis_gateway::MemoryKeychain`] (label `MOCK`), except the test
//! that checks the OS slot is not linked.

use std::collections::BTreeMap;

use jarvis_board::{Board, Lane};
use jarvis_events::{Correlation, Envelope, EventKind, ModelFamily, TaskSize, Workspace};
use jarvis_gateway::{
    embedded_config, Call, CallMode, CredentialKind, Gateway, GatewayError, Keychain,
    KeychainError, MemoryKeychain, MockProvider, OsKeychain, ProviderResponse, Secret, UsageFilter,
    COST_SOURCE, RETIRED_VOICE_MODEL,
};
use serde_json::{json, Value};

const PROMPT_KEY: &str = "sk-promptkeyvalue123456";
const BYO_KEY: &str = "sk-byokeyvalue99999999";
const CLAUDE_LOGIN: &str = "subscription-claude-code-secret";
const CODEX_LOGIN: &str = "subscription-codex-secret-value";

fn config_value() -> Value {
    json!({
        "privacy_enabled": true,
        "clients": ["Northwind"],
        "phases": {
            "research": "small",
            "plan": "frontier",
            "escalation": "frontier",
            "build": "mid"
        },
        "tiers": {
            "small": { "model": "config-small" },
            "mid": { "model": "config-mid" },
            "frontier": { "model": "config-frontier" }
        },
        "routing": {
            "direct": { "kind": "byo_api_key", "slot": "byo:default" },
            "cli": {
                "claude-code": { "kind": "subscription", "slot": "claude-code" },
                "codex": { "kind": "subscription", "slot": "codex" }
            }
        },
        "voice": {
            "local": [],
            "cascade": ["elevenlabs-tts"],
            "speech_to_speech": ["gpt-realtime-2", "gemini-3.8-live", "elevenlabs-elevenagents"]
        },
        "budgets": []
    })
}

fn open(value: &Value) -> Gateway<MockProvider, MemoryKeychain> {
    Gateway::from_config_str(
        &value.to_string(),
        MockProvider::new(),
        MemoryKeychain::mock(),
    )
    .unwrap_or_else(|err| panic!("config: {err}"))
}

fn install_all(gateway: &mut Gateway<MockProvider, MemoryKeychain>) {
    install(gateway, "byo:default", BYO_KEY);
    install(gateway, "claude-code", CLAUDE_LOGIN);
    install(gateway, "codex", CODEX_LOGIN);
}

fn install(gateway: &mut Gateway<MockProvider, MemoryKeychain>, slot: &str, secret: &str) {
    gateway
        .install_credential(slot, Secret::new(secret).expect("secret"))
        .unwrap_or_else(|err| panic!("install {slot}: {err}"));
}

fn call(id: &str, phase: &str, mode: CallMode, prompt: &str) -> Call {
    Call {
        call_id: id.to_owned(),
        org_id: "org".into(),
        project_id: "proj".into(),
        card_id: "card-1".into(),
        agent_id: "agent-1".into(),
        day: "2026-12-06".into(),
        phase: phase.to_owned(),
        mode,
        subscription: None,
        prompt: prompt.to_owned(),
    }
}

fn direct(phase: &str, prompt: &str) -> Call {
    call("call-1", phase, CallMode::Direct, prompt)
}

/// FR-13.1 The system shall route every model call that Jarvis controls through
/// the gateway, applying the tier policy (small for research, frontier for plan
/// and escalation, mid for build).
#[test]
fn fr_13_1_route_every_controlled_call_through_the_gateway_applying_tier_policy() {
    let mut gateway = open(&config_value());
    install_all(&mut gateway);
    let expect = [
        ("research", "small", "config-small"),
        ("plan", "frontier", "config-frontier"),
        ("escalation", "frontier", "config-frontier"),
        ("build", "mid", "config-mid"),
    ];
    for (index, (phase, tier, model)) in expect.iter().enumerate() {
        let mut request = direct(phase, "status please");
        request.call_id = format!("tier-{index}");
        let outcome = gateway.execute(request).expect(phase);
        assert_eq!(outcome.tier, *tier);
        assert_eq!(outcome.model, *model);
        assert_eq!(outcome.provider, "MOCK");
        assert_eq!(gateway.provider().seen()[index].model, *model);
        assert_eq!(gateway.provider().seen()[index].prompt, "status please");
    }
    assert_eq!(gateway.log().len(), gateway.provider().seen().len());

    let mut swapped = config_value();
    swapped["phases"]["research"] = json!("frontier");
    let mut gateway = open(&swapped);
    install_all(&mut gateway);
    let outcome = gateway
        .execute(direct("research", "status please"))
        .expect("swapped research");
    assert_eq!(outcome.tier, "frontier");
    assert_eq!(outcome.model, "config-frontier");
}

/// FR-13.2 Where the privacy router is enabled, the system shall replace PII,
/// secrets and client identifiers with synthetic values before the prompt
/// leaves the machine and restore them in the response.
#[test]
fn fr_13_2_privacy_router_replaces_pii_secrets_and_client_identifiers_then_restores_the_response() {
    let prompt = format!(
        "Client Northwind mailed ada@northwind.example about api_key={PROMPT_KEY} and Bearer bearersecretvalue"
    );
    let mut gateway = open(&config_value());
    install_all(&mut gateway);
    let outcome = gateway
        .execute(direct("build", &prompt))
        .expect("redacted call");
    let entry = gateway.log().last().expect("log row");
    assert_eq!(entry.provider, "MOCK");
    assert_eq!(entry.outbound_prompt, gateway.provider().seen()[0].prompt);
    assert_scrubbed(&entry.outbound_prompt);
    assert_scrubbed(&entry.provider_text);
    assert!(entry.outbound_prompt.contains("[[jv:secret:"));
    assert!(entry.outbound_prompt.contains("[[jv:pii:1]]"));
    assert!(entry.outbound_prompt.contains("[[jv:client:1]]"));
    assert!(outcome.text.contains("Northwind"));
    assert!(outcome.text.contains(PROMPT_KEY));
    assert!(outcome.text.contains("ada@northwind.example"));
    assert!(outcome.text.contains("bearersecretvalue"));
    assert!(outcome.text.starts_with("MOCK echo:"));
    assert!(!gateway.log_debug().contains(PROMPT_KEY));
    assert!(!gateway.log_debug().contains(BYO_KEY));

    let mut disabled = config_value();
    disabled["privacy_enabled"] = json!(false);
    let mut open_gateway = open(&disabled);
    install_all(&mut open_gateway);
    let raw = open_gateway
        .execute(direct("build", &prompt))
        .expect("privacy off");
    assert_eq!(open_gateway.log()[0].outbound_prompt, prompt);
    assert!(raw.text.contains(PROMPT_KEY));
}

/// Gate: a prompt containing a fake client name and API key leaves the machine
/// scrubbed (verified at the gateway log) and the reply comes back restored.
#[test]
fn gate_fake_client_name_and_api_key_leave_scrubbed_and_the_reply_is_restored() {
    let prompt = format!("Tell Northwind the key is {PROMPT_KEY}");
    let mut gateway = open(&config_value());
    install_all(&mut gateway);
    let outcome = gateway
        .execute(direct("research", &prompt))
        .expect("gate call");
    assert_eq!(gateway.log().len(), 1);
    let entry = &gateway.log()[0];
    assert_eq!(entry.outbound_prompt, gateway.provider().seen()[0].prompt);
    assert!(
        !entry.outbound_prompt.contains("Northwind"),
        "{}",
        entry.outbound_prompt
    );
    assert!(
        !entry.outbound_prompt.contains(PROMPT_KEY),
        "{}",
        entry.outbound_prompt
    );
    assert!(!entry.provider_text.contains("Northwind"));
    assert!(!entry.provider_text.contains(PROMPT_KEY));
    assert!(entry.outbound_prompt.contains("[[jv:client:1]]"));
    assert!(entry.outbound_prompt.contains("[[jv:secret:1]]"));
    assert!(outcome.text.contains("Northwind"));
    assert!(outcome.text.contains(PROMPT_KEY));
    assert_eq!(outcome.provider, "MOCK");
    assert_eq!(
        gateway.provider().seen()[0].secret_fingerprint,
        Secret::new(BYO_KEY).expect("byo").fingerprint()
    );
    assert_eq!(
        gateway.provider().seen()[0].secret_debug,
        "Secret([redacted])"
    );
    assert!(!gateway.provider().seen()[0].secret_debug.contains(BYO_KEY));
}

/// FR-13.3 The system shall track tokens and cost per call, card, agent,
/// project and day, and show them live.
#[test]
fn fr_13_3_track_tokens_and_cost_per_call_card_agent_project_and_day() {
    let mut gateway = open(&config_value());
    install_all(&mut gateway);
    script(&mut gateway, 10, 4, 100);
    script(&mut gateway, 3, 7, 50);
    script(&mut gateway, 1, 1, 5);

    let mut first = direct("build", "one");
    first.call_id = "call-a".into();
    first.card_id = "card-1".into();
    first.agent_id = "agent-1".into();
    first.day = "2026-12-06".into();
    let mut second = direct("build", "two");
    second.call_id = "call-b".into();
    second.card_id = "card-2".into();
    second.agent_id = "agent-1".into();
    second.day = "2026-12-06".into();
    let mut third = direct("build", "three");
    third.call_id = "call-c".into();
    third.card_id = "card-1".into();
    third.agent_id = "agent-2".into();
    third.day = "2026-12-07".into();

    for request in [first, second, third] {
        let outcome = gateway.execute(request).expect("usage call");
        assert_eq!(outcome.cost_source, COST_SOURCE);
        assert_eq!(outcome.provider, "MOCK");
    }

    assert_eq!(
        total(
            &gateway,
            UsageFilter {
                call_id: Some("call-a".into()),
                ..Default::default()
            }
        ),
        (1, 10, 4, 100)
    );
    assert_eq!(
        total(
            &gateway,
            UsageFilter {
                card_id: Some("card-1".into()),
                ..Default::default()
            }
        ),
        (2, 11, 5, 105)
    );
    assert_eq!(
        total(
            &gateway,
            UsageFilter {
                agent_id: Some("agent-1".into()),
                ..Default::default()
            }
        ),
        (2, 13, 11, 150)
    );
    assert_eq!(
        total(
            &gateway,
            UsageFilter {
                project_id: Some("proj".into()),
                ..Default::default()
            }
        ),
        (3, 14, 12, 155)
    );
    assert_eq!(
        total(
            &gateway,
            UsageFilter {
                day: Some("2026-12-06".into()),
                ..Default::default()
            }
        ),
        (2, 13, 11, 150)
    );
    assert_eq!(
        total(
            &gateway,
            UsageFilter {
                day: Some("2026-12-07".into()),
                ..Default::default()
            }
        ),
        (1, 1, 1, 5)
    );
}

/// FR-13.4 If a budget is reached, then the system shall stop new calls for
/// that scope and move affected cards to Needs you with the budget named.
#[test]
fn fr_13_4_budget_reached_stops_new_calls_and_moves_cards_to_needs_you_naming_the_budget() {
    let mut value = config_value();
    value["budgets"] = json!([{
        "name": "project-daily",
        "scope": "project",
        "scope_id": "proj",
        "usd_micros_limit": 1000
    }]);
    let mut gateway = open(&value);
    install_all(&mut gateway);
    script(&mut gateway, 1, 1, 600);
    script(&mut gateway, 1, 1, 600);
    script(&mut gateway, 1, 1, 600);

    let first = gateway
        .execute(direct("build", "first"))
        .expect("under budget");
    assert!(first.needs_you.is_empty());
    assert_eq!(gateway.provider().seen().len(), 1);

    let second = gateway
        .execute(named("card-1", "second"))
        .expect("crosses budget");
    assert_eq!(gateway.provider().seen().len(), 2);
    assert!(
        second
            .needs_you
            .iter()
            .any(|item| item.reason == "budget: project-daily" && item.card_id == "card-1"),
        "{:?}",
        second.needs_you
    );

    let stopped = gateway.execute(named("card-2", "third"));
    let Err(GatewayError::BudgetReached { budget, needs_you }) = stopped else {
        panic!("expected budget stop, got {stopped:?}");
    };
    assert_eq!(budget, "project-daily");
    assert_eq!(
        gateway.provider().seen().len(),
        2,
        "stopped call must not reach the provider"
    );
    assert!(needs_you
        .iter()
        .any(|item| item.card_id == "card-1" && item.reason == "budget: project-daily"));
    assert!(needs_you
        .iter()
        .any(|item| item.card_id == "card-2" && item.reason == "budget: project-daily"));
    let reason = needs_you
        .iter()
        .find(|item| item.card_id == "card-2")
        .expect("current card")
        .reason
        .clone();
    assert_needs_you("card-2", &reason);

    let mut blocked = config_value();
    blocked["budgets"] = json!([{
        "name": "empty-budget",
        "scope": "card",
        "scope_id": "card-1",
        "usd_micros_limit": 0
    }]);
    let mut gateway = open(&blocked);
    install_all(&mut gateway);
    let Err(GatewayError::BudgetReached { budget, needs_you }) =
        gateway.execute(direct("build", "nope"))
    else {
        panic!("zero budget must stop before the provider");
    };
    assert_eq!(budget, "empty-budget");
    assert!(gateway.provider().seen().is_empty());
    assert_eq!(needs_you[0].reason, "budget: empty-budget");
    assert_needs_you("card-1", &needs_you[0].reason);
}

/// FR-13.5 The system shall support subscription logins (Claude Code, Codex)
/// for CLI agents and BYO API keys for direct calls, stored in the OS keychain.
#[test]
fn fr_13_5_subscription_logins_for_cli_agents_and_byo_api_keys_for_direct_calls() {
    let mut gateway = open(&config_value());
    install_all(&mut gateway);
    let direct_call = gateway
        .execute(direct("build", "direct call"))
        .expect("direct");
    assert_eq!(direct_call.credential_kind, CredentialKind::ByoApiKey);
    assert_eq!(direct_call.credential_slot, "byo:default");
    assert_eq!(
        gateway.provider().seen()[0].secret_fingerprint,
        Secret::new(BYO_KEY).expect("byo").fingerprint()
    );

    let mut claude = direct("plan", "cli claude");
    claude.mode = CallMode::Cli;
    claude.subscription = Some("claude-code".into());
    let claude = gateway.execute(claude).expect("claude-code");
    assert_eq!(claude.credential_kind, CredentialKind::Subscription);
    assert_eq!(claude.credential_slot, "claude-code");
    assert_eq!(
        gateway.provider().seen()[1].secret_fingerprint,
        Secret::new(CLAUDE_LOGIN).expect("claude").fingerprint()
    );

    let mut codex = direct("plan", "cli codex");
    codex.mode = CallMode::Cli;
    codex.subscription = Some("codex".into());
    let codex = gateway.execute(codex).expect("codex");
    assert_eq!(codex.credential_slot, "codex");
    assert_eq!(
        gateway.provider().seen()[2].secret_fingerprint,
        Secret::new(CODEX_LOGIN).expect("codex").fingerprint()
    );

    for entry in gateway.log() {
        let rendered = format!("{entry:?}");
        assert!(!rendered.contains(BYO_KEY));
        assert!(!rendered.contains(CLAUDE_LOGIN));
        assert!(!rendered.contains(CODEX_LOGIN));
    }

    let mut only_subscription = open(&config_value());
    install(&mut only_subscription, "claude-code", CLAUDE_LOGIN);
    let Err(GatewayError::CredentialMissing { slot, keychain }) =
        only_subscription.execute(direct("build", "needs byo"))
    else {
        panic!("direct call must not use the subscription slot");
    };
    assert_eq!(slot, "byo:default");
    assert_eq!(keychain, "MOCK");
    assert!(only_subscription.provider().seen().is_empty());

    let mut only_byo = open(&config_value());
    install(&mut only_byo, "byo:default", BYO_KEY);
    let mut cli = direct("plan", "needs subscription");
    cli.mode = CallMode::Cli;
    cli.subscription = Some("codex".into());
    assert!(matches!(
        only_byo.execute(cli),
        Err(GatewayError::CredentialMissing { slot, .. }) if slot == "codex"
    ));
    assert!(only_byo.provider().seen().is_empty());

    let mut missing_name = direct("plan", "no name");
    missing_name.mode = CallMode::Cli;
    assert!(matches!(
        gateway.execute(missing_name),
        Err(GatewayError::CliSubscriptionRequired)
    ));

    let mut os_gateway =
        Gateway::from_config_str(&config_value().to_string(), MockProvider::new(), OsKeychain)
            .expect("os gateway");
    let Err(GatewayError::CredentialMissing { keychain, .. }) =
        os_gateway.execute(direct("build", "no os key"))
    else {
        panic!("os keychain must not invent a key");
    };
    assert_eq!(keychain, "not_linked");
    assert!(os_gateway.provider().seen().is_empty());
    assert!(os_gateway.log().is_empty());

    let mut os = OsKeychain;
    let secret = Secret::new(BYO_KEY).expect("secret");
    assert_eq!(format!("{secret:?}"), "Secret([redacted])");
    assert!(matches!(
        os.put("byo:default", secret),
        Err(KeychainError::NotLinked { slot }) if slot == "byo:default"
    ));
    assert!(matches!(
        Keychain::get(&os, "byo:default"),
        Err(KeychainError::NotLinked { .. })
    ));
}

/// Model ids are read from config. Changing the file changes the pick.
#[test]
fn model_pick_comes_from_config_not_code() {
    let rust = rust_sources();
    let embedded = embedded_config();
    assert!(
        !embedded.contains(RETIRED_VOICE_MODEL),
        "embedded config names the retired voice model"
    );
    assert!(
        rust.contains(RETIRED_VOICE_MODEL),
        "the retired voice model must stay a code-level refusal"
    );
    let loaded = jarvis_gateway::GatewayConfig::parse(embedded).expect("embedded config");
    for model in loaded.voice.values().flatten() {
        assert!(
            !rust.contains(model),
            "{model} is hardcoded in the gateway crate"
        );
    }
    for tier in loaded.tiers.values() {
        assert!(
            !rust.contains(&tier.model),
            "{} is hardcoded in the gateway crate",
            tier.model
        );
    }

    for picked in ["picked-alpha", "picked-beta"] {
        let mut value = config_value();
        value["tiers"]["small"]["model"] = json!(picked);
        let mut gateway = open(&value);
        install_all(&mut gateway);
        let outcome = gateway.execute(direct("research", "pick")).expect("pick");
        assert_eq!(outcome.model, picked);
        assert_eq!(gateway.provider().seen()[0].model, picked);
        assert!(!rust.contains(picked));
    }
}

/// Voice model choice is config, and the retired Gemini live model is refused.
#[test]
fn voice_models_reject_retired_gemini_live_2_5_flash_native_audio() {
    let gateway = open(&config_value());
    let voice = gateway.status().voice;
    let ids: Vec<&str> = voice
        .get("speech_to_speech")
        .into_iter()
        .flatten()
        .map(String::as_str)
        .collect();
    assert_eq!(
        ids,
        [
            "gpt-realtime-2",
            "gemini-3.8-live",
            "elevenlabs-elevenagents",
        ]
    );
    assert_eq!(
        gateway.select_voice_model("speech_to_speech", "gpt-realtime-2"),
        Ok("gpt-realtime-2".into())
    );
    assert!(matches!(
        gateway.select_voice_model("speech_to_speech", RETIRED_VOICE_MODEL),
        Err(GatewayError::RetiredVoiceModel { .. })
    ));
    assert!(matches!(
        gateway.select_voice_model("speech_to_speech", "not-in-the-config"),
        Err(GatewayError::VoiceModelNotConfigured { .. })
    ));

    let mut retired_voice = config_value();
    retired_voice["voice"]["speech_to_speech"] = json!([RETIRED_VOICE_MODEL]);
    let err = match Gateway::<MockProvider, MemoryKeychain>::from_config_str(
        &retired_voice.to_string(),
        MockProvider::new(),
        MemoryKeychain::mock(),
    ) {
        Err(err) => err,
        Ok(_) => panic!("retired voice id in config was accepted"),
    };
    assert!(matches!(err, GatewayError::Config(message) if message.contains(RETIRED_VOICE_MODEL)));

    let mut retired_tier = config_value();
    retired_tier["tiers"]["small"]["model"] = json!(RETIRED_VOICE_MODEL);
    assert!(Gateway::<MockProvider, MemoryKeychain>::from_config_str(
        &retired_tier.to_string(),
        MockProvider::new(),
        MemoryKeychain::mock(),
    )
    .is_err());

    let mut custom = config_value();
    custom["voice"]["speech_to_speech"] = json!(["custom-voice-from-config"]);
    let gateway = open(&custom);
    assert_eq!(
        gateway
            .select_voice_model("speech_to_speech", "custom-voice-from-config")
            .expect("config pick"),
        "custom-voice-from-config"
    );
    assert!(gateway
        .select_voice_model("speech_to_speech", "gpt-realtime-2")
        .is_err());
}

/// MOCK provider and MOCK keychain are labeled, and the status says the OS
/// keychain is not linked.
#[test]
fn mock_provider_and_memory_keychain_are_labeled_mock() {
    let gateway = Gateway::<MockProvider, MemoryKeychain>::scaffold_default().expect("default");
    let status = gateway.status();
    assert_eq!(status.provider, "MOCK");
    assert_eq!(status.keychain, "MOCK");
    assert_eq!(status.os_keychain, "not_linked");
    assert!(status.privacy_enabled);
    let mut phases = BTreeMap::new();
    phases.insert("research".to_owned(), "small".to_owned());
    phases.insert("plan".to_owned(), "frontier".to_owned());
    phases.insert("escalation".to_owned(), "frontier".to_owned());
    phases.insert("build".to_owned(), "mid".to_owned());
    assert_eq!(status.phases, phases);
    assert!(!format!("{status:?}").contains(RETIRED_VOICE_MODEL));
}

fn assert_scrubbed(text: &str) {
    assert!(!text.contains("Northwind"), "{text}");
    assert!(!text.contains(PROMPT_KEY), "{text}");
    assert!(!text.contains("ada@northwind.example"), "{text}");
    assert!(!text.contains("bearersecretvalue"), "{text}");
    assert!(!text.contains(BYO_KEY), "{text}");
}

fn script(
    gateway: &mut Gateway<MockProvider, MemoryKeychain>,
    tokens_in: u64,
    tokens_out: u64,
    usd_micros: u64,
) {
    gateway.provider_mut().script(ProviderResponse {
        text: "MOCK scripted".into(),
        tokens_in,
        tokens_out,
        usd_micros,
    });
}

fn total(
    gateway: &Gateway<MockProvider, MemoryKeychain>,
    filter: UsageFilter,
) -> (u64, u64, u64, u64) {
    let total = gateway.usage(&filter);
    (
        total.calls,
        total.tokens_in,
        total.tokens_out,
        total.usd_micros,
    )
}

fn named(card: &str, prompt: &str) -> Call {
    let mut request = direct("build", prompt);
    request.card_id = card.to_owned();
    request.call_id = format!("call-{card}-{prompt}");
    request
}

fn assert_needs_you(card: &str, reason: &str) {
    let mut feed = Feed::new();
    feed.push(
        card,
        EventKind::IdeaCaptured {
            title: card.to_owned(),
        },
    );
    feed.push(
        card,
        EventKind::SpecApproved {
            spec_ref: "spec".into(),
            size: TaskSize::S,
            touched_paths: Vec::new(),
        },
    );
    feed.push(card, EventKind::TaskReady);
    feed.push(
        card,
        EventKind::AgentStarted {
            family: ModelFamily::Anthropic,
            workspace: Workspace::Worktree {
                path: format!("/tmp/{card}"),
            },
            branch: format!("jarvis/{card}"),
        },
    );
    assert_eq!(feed.board.cards[card].lane, Lane::Working);
    feed.push(
        card,
        EventKind::AgentNeedsInput {
            reason: reason.to_owned(),
        },
    );
    assert_eq!(feed.board.cards[card].lane, Lane::NeedsYou);
    assert_eq!(feed.board.cards[card].needs_input.as_deref(), Some(reason));
    assert!(reason.starts_with("budget: "));
}

struct Feed {
    board: Board,
    seq: u64,
}

impl Feed {
    fn new() -> Self {
        Self {
            board: Board::default(),
            seq: 0,
        }
    }

    fn push(&mut self, card: &str, kind: EventKind) {
        self.seq += 1;
        let seq = self.seq;
        self.board
            .apply(&Envelope {
                id: format!("{card}-{seq}"),
                seq,
                ts_ms: seq as i64,
                corr: Correlation {
                    org_id: "org".into(),
                    project_id: "proj".into(),
                    card_id: card.to_owned(),
                    agent_id: Some("agent-1".into()),
                    ..Default::default()
                },
                kind,
            })
            .unwrap_or_else(|err| panic!("{card} event {seq} rejected: {err:?}"));
    }
}

fn rust_sources() -> String {
    [
        include_str!("../src/lib.rs"),
        include_str!("../src/config.rs"),
        include_str!("../src/privacy.rs"),
        include_str!("../src/credentials.rs"),
        include_str!("../src/provider.rs"),
        include_str!("../src/usage.rs"),
    ]
    .join("\n")
}

trait LogDebug {
    fn log_debug(&self) -> String;
}

impl LogDebug for Gateway<MockProvider, MemoryKeychain> {
    fn log_debug(&self) -> String {
        format!("{:?}", self.log())
    }
}
