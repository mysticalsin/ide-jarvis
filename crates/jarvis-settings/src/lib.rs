//! Stage 2 settings projection.
//!
//! The document lists the operator controls from epics E4–E6 and E8–E11, plus
//! the gateway (M13) and autonomy (M17) choices the PRD puts in settings.
//! Mock controls are documented defaults. This crate does not open a store,
//! read credentials, or append events.

#![forbid(unsafe_code)]

use jarvis_voice::{ELEVEN_AGENTS, GEMINI_3_8_LIVE, GPT_REALTIME_2, SPEECH_TO_SPEECH_MODELS};
use jarvis_workspace::{APPLE_VZ_PROVIDER, CONTAINER_PROVIDER_KIND};
use serde::Serialize;

/// Epic E4 names this provider. This projection does not start it.
pub const FIRECRACKER_PROVIDER: &str = "firecracker";

/// Section ids, in page order.
pub const SECTION_IDS: [&str; 10] = [
    "voice",
    "autonomy",
    "gateway",
    "memory",
    "harness",
    "workspaces",
    "plugins",
    "enterprise",
    "mobile",
    "universe",
];

/// Where a control's value came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingSource {
    /// A documented default. Not saved.
    Mock,
    /// Read from this daemon process.
    Daemon,
}

/// Enterprise fields the daemon already knows. The caller supplies them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnterpriseView {
    pub multi_org_rbac: bool,
    pub mode: &'static str,
    pub default_org_id: &'static str,
    pub migration: Option<i64>,
}

/// `GET /v1/settings` body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SettingsDocument {
    pub stage: &'static str,
    pub persisted: bool,
    pub writes_events: bool,
    pub sections: Vec<Section>,
}

/// One Stage 2 settings group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Section {
    pub id: String,
    pub epic: String,
    pub title: String,
    pub summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub href: Option<String>,
    pub controls: Vec<Control>,
}

/// One control inside a section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Control {
    pub id: String,
    pub label: String,
    pub value: String,
    pub options: Vec<String>,
    pub source: SettingSource,
    pub note: String,
}

/// Build the Stage 2 settings document.
///
/// `persisted` and `writes_events` are always false. Enterprise controls that
/// copy `enterprise` are [`SettingSource::Daemon`]. Everything else is
/// [`SettingSource::Mock`].
#[must_use]
pub fn stage2_document(enterprise: EnterpriseView) -> SettingsDocument {
    SettingsDocument {
        stage: "2",
        persisted: false,
        writes_events: false,
        sections: vec![
            voice_section(),
            autonomy_section(),
            gateway_section(),
            memory_section(),
            harness_section(),
            workspaces_section(),
            plugins_section(),
            enterprise_section(enterprise),
            mobile_section(),
            universe_section(),
        ],
    }
}

fn voice_section() -> Section {
    section(
        "voice",
        "E6",
        "Voice",
        "Three pipelines from FR-14.1. The choice on this page is a preview, not a saved setting.",
        None,
        vec![
            control(
                "pipeline",
                "Pipeline",
                "local",
                &["local", "cascade", "speech_to_speech"],
                SettingSource::Mock,
                "Documented default is Local. Not saved.",
            ),
            control(
                "speech_to_speech_model",
                "Speech-to-speech model",
                GPT_REALTIME_2,
                &SPEECH_TO_SPEECH_MODELS,
                SettingSource::Mock,
                "Used only when the pipeline is speech-to-speech. Not saved.",
            ),
            control(
                "notifications",
                "Needs-you voice notifications",
                "off",
                &["off", "on"],
                SettingSource::Mock,
                "FR-14.3. This page does not speak.",
            ),
            control(
                "one_way_door",
                "One-way door",
                "confirmation required",
                &[],
                SettingSource::Mock,
                "FR-14.4 names merge, deploy, and delete. This page does not hear speech.",
            ),
        ],
    )
}

fn autonomy_section() -> Section {
    section(
        "autonomy",
        "M17",
        "Autonomy",
        "Four levels per project. Supervised is the documented default.",
        None,
        vec![
            control(
                "level",
                "Level",
                "supervised",
                &["manual", "assisted", "supervised", "policy_autonomous"],
                SettingSource::Mock,
                "FR-17.1. Not saved.",
            ),
            control(
                "tony_stop",
                "Still stops when policy-autonomous",
                "merge, deploy, release, data deletion",
                &[],
                SettingSource::Mock,
                "FR-17.2. The factory words billing, refund, and force-push still stop the run.",
            ),
        ],
    )
}

fn gateway_section() -> Section {
    section(
        "gateway",
        "M13",
        "Model gateway",
        "Tier policy and the privacy router. No call is metered from this page.",
        None,
        vec![
            control(
                "privacy_router",
                "Privacy router",
                "off",
                &["off", "on"],
                SettingSource::Mock,
                "FR-13.2. Not saved. This page does not scrub a prompt.",
            ),
            control(
                "tier_policy",
                "Tier policy",
                "small for research, frontier for plan and escalation, mid for build",
                &[],
                SettingSource::Mock,
                "FR-13.1. The policy text is the requirement, not a live router.",
            ),
            control(
                "budget",
                "Budget",
                "unset",
                &[],
                SettingSource::Mock,
                "No token or cost figure is shown until a call is metered.",
            ),
            control(
                "credentials",
                "Credentials",
                "not entered on this page",
                &[],
                SettingSource::Mock,
                "Subscription logins and API keys stay in the OS keychain.",
            ),
        ],
    )
}

fn memory_section() -> Section {
    section(
        "memory",
        "E5",
        "Memory",
        "Lesson retrieval and bank scope. This page does not read the memory stub.",
        None,
        vec![
            control(
                "lesson_limit",
                "Lessons retrieved at start",
                "5",
                &[],
                SettingSource::Mock,
                "FR-10.4 default. Not a measured retrieval.",
            ),
            control(
                "banks",
                "Banks",
                "user, project, agent role",
                &[],
                SettingSource::Mock,
                "FR-10.1. An agent reads only the banks its registry entry names.",
            ),
        ],
    )
}

fn harness_section() -> Section {
    section(
        "harness",
        "E5",
        "Harness",
        "Rollout and promotion. Nothing here is a live experiment.",
        None,
        vec![
            control(
                "gray_rollout",
                "Gray rollout share of new cards",
                "50",
                &[],
                SettingSource::Mock,
                "FR-11.6 default share. Not a live rollout and not a measured rate.",
            ),
            control(
                "promotion",
                "Promotion",
                "human approval required",
                &[],
                SettingSource::Mock,
                "FR-11.8. A direct edit of the production harness is rejected.",
            ),
        ],
    )
}

fn workspaces_section() -> Section {
    section(
        "workspaces",
        "E4",
        "Workspaces",
        "Provider choice for a card workspace. This page does not provision one.",
        None,
        vec![
            control(
                "provider",
                "Provider",
                CONTAINER_PROVIDER_KIND,
                &[
                    CONTAINER_PROVIDER_KIND,
                    FIRECRACKER_PROVIDER,
                    APPLE_VZ_PROVIDER,
                ],
                SettingSource::Mock,
                "Container is the documented default. Firecracker is named here and is not linked. Not saved.",
            ),
            control(
                "egress",
                "Egress policy",
                "unset",
                &[],
                SettingSource::Mock,
                "No egress rule is loaded from this page.",
            ),
            control(
                "secrets",
                "Scoped secrets",
                "not stored on this page",
                &[],
                SettingSource::Mock,
                "A secret is not entered or echoed here.",
            ),
        ],
    )
}

fn plugins_section() -> Section {
    section(
        "plugins",
        "E8",
        "Plugins and skills",
        "The marketplace stays separate from the runtime registry.",
        Some("/registry"),
        vec![
            control(
                "marketplace",
                "Marketplace",
                "separate from the runtime registry",
                &[],
                SettingSource::Mock,
                "FR-12.6. Installing copies an entry into the registry.",
            ),
            control(
                "privileged",
                "Privileged capability",
                "admin approval required before enable",
                &[],
                SettingSource::Mock,
                "FR-12.5. Shell on the host, network to any host, or secrets.",
            ),
        ],
    )
}

fn enterprise_section(enterprise: EnterpriseView) -> Section {
    let migration = match enterprise.migration {
        Some(version) => version.to_string(),
        None => "unavailable".to_string(),
    };
    section(
        "enterprise",
        "E9",
        "Enterprise",
        "The organisation mode is read from this daemon. Role names are not assigned here.",
        None,
        vec![
            control(
                "mode",
                "Mode",
                enterprise.mode,
                &[],
                SettingSource::Daemon,
                "Read from the process flag.",
            ),
            control(
                "default_org_id",
                "Default organisation",
                enterprise.default_org_id,
                &[],
                SettingSource::Daemon,
                "The first release authorizes this organisation.",
            ),
            control(
                "multi_org_rbac",
                "Multi-org RBAC",
                if enterprise.multi_org_rbac {
                    "true"
                } else {
                    "false"
                },
                &[],
                SettingSource::Daemon,
                "True only when the process flag is 1.",
            ),
            control(
                "migration",
                "Migration",
                migration,
                &[],
                SettingSource::Daemon,
                "Schema version in the enterprise database.",
            ),
            control(
                "roles",
                "Roles",
                "owner, admin, member, viewer",
                &[],
                SettingSource::Mock,
                "FR-18.2 names the roles. This page does not assign them.",
            ),
        ],
    )
}

fn mobile_section() -> Section {
    section(
        "mobile",
        "E10",
        "Mobile",
        "Pairing and the phone board. This page does not mint a code.",
        None,
        vec![
            control(
                "pairing",
                "Pairing",
                "one-time code, then a device token",
                &[],
                SettingSource::Mock,
                "FR-19.1. The pairing routes exist. This page does not mint a code.",
            ),
            control(
                "approvals",
                "Phone approvals",
                "stub",
                &[],
                SettingSource::Mock,
                "A phone approval decision answers 501 and does not append an event.",
            ),
        ],
    )
}

fn universe_section() -> Section {
    section(
        "universe",
        "E11",
        "Universe and Brain",
        "The prep flag is read in the browser. The daemon copy below is the documented default.",
        None,
        vec![control(
            "prep",
            "Universe prep",
            "off",
            &[],
            SettingSource::Mock,
            "Off unless the client flag is on. The page replaces this row from that flag.",
        )],
    )
}

fn section(
    id: &str,
    epic: &str,
    title: &str,
    summary: &str,
    href: Option<&str>,
    controls: Vec<Control>,
) -> Section {
    Section {
        id: id.to_string(),
        epic: epic.to_string(),
        title: title.to_string(),
        summary: summary.to_string(),
        href: href.map(str::to_string),
        controls,
    }
}

fn control(
    id: &str,
    label: &str,
    value: impl Into<String>,
    options: &[&str],
    source: SettingSource,
    note: &str,
) -> Control {
    Control {
        id: id.to_string(),
        label: label.to_string(),
        value: value.into(),
        options: options.iter().map(|option| (*option).to_string()).collect(),
        source,
        note: note.to_string(),
    }
}

/// Speech-to-speech model ids the page may offer.
#[must_use]
pub fn speech_to_speech_models() -> &'static [&'static str] {
    &SPEECH_TO_SPEECH_MODELS
}

/// The three speech-to-speech ids, named so a test can match them without a list of its own.
#[must_use]
pub fn speech_model_ids() -> [&'static str; 3] {
    [GPT_REALTIME_2, GEMINI_3_8_LIVE, ELEVEN_AGENTS]
}
