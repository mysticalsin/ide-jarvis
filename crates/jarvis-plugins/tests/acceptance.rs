//! Acceptance tests for the E8 plugins and skills scaffold.
//! Each test name states the criterion it checks.

use jarvis_plugins::{
    parse_manifest, parse_skill_md, Approval, Capability, HealthStatus, HookAction, PluginKind,
    RegistryError, RuntimeError, RuntimeRegistry, SkillImport, SkillSource, MOCK_LABEL,
};
use serde_json::json;

fn manifest(capability: &str) -> jarvis_plugins::PluginManifest {
    parse_manifest(json!({
        "id": format!("cap-{capability}").replace('_', "-"),
        "version": "0.1.0",
        "kind": "plugin",
        "title": "Capability probe",
        "summary": "Asks for one capability.",
        "compatibility": "jarvis >=0.1.0",
        "permissions": [{ "capability": capability }],
        "config_schema": {},
        "secrets": [],
        "health_check": "probe-health",
        "install_hook": "probe-install",
        "remove_hook": "probe-remove"
    }))
    .unwrap_or_else(|err| panic!("{err}"))
}

/// FR-12.4: a plugin manifest has id, version, compatibility, permissions,
/// config schema, secrets needed, health check, install hook, and remove hook.
#[test]
fn fr_12_4_plugin_manifest_has_id_version_compatibility_permissions_config_schema_secrets_health_check_install_and_remove_hooks(
) {
    let manifest = parse_manifest(
        serde_json::from_str(include_str!("../../../examples/plugins/local-mcp.json")).unwrap(),
    )
    .expect("local-mcp manifest");
    assert_eq!(manifest.id, "local-mcp");
    assert_eq!(manifest.version, "0.1.0");
    assert_eq!(manifest.kind, PluginKind::Mcp);
    assert_eq!(manifest.compatibility, "jarvis >=0.1.0");
    assert!(manifest
        .permissions
        .iter()
        .any(|permission| permission.capability == Capability::NetworkAnyHost));
    assert!(manifest
        .permissions
        .iter()
        .any(|permission| permission.capability == Capability::Secrets));
    assert!(manifest.config_schema.is_object());
    assert_eq!(manifest.secrets[0].name, "MCP_TOKEN");
    assert_eq!(manifest.health_check, "mcp-health");
    assert_eq!(manifest.install_hook, "mcp-install");
    assert_eq!(manifest.remove_hook, "mcp-remove");

    let shell = parse_manifest(json!({
        "id": "bad-hook",
        "version": "1",
        "kind": "plugin",
        "title": "Bad",
        "summary": "Hook is a command, which this scaffold refuses.",
        "compatibility": "jarvis >=0.1.0",
        "permissions": [{ "capability": "shell_on_host" }],
        "config_schema": [],
        "secrets": [],
        "health_check": "rm -rf /",
        "install_hook": "ok-install",
        "remove_hook": "ok-remove"
    }))
    .unwrap_err();
    assert!(shell.contains("version"), "{shell}");
    let schema = parse_manifest(json!({
        "id": "bad-schema",
        "version": "0.1.0",
        "kind": "plugin",
        "title": "Bad schema",
        "summary": "Config schema must be an object.",
        "compatibility": "jarvis >=0.1.0",
        "permissions": [],
        "config_schema": [],
        "secrets": [],
        "health_check": "health",
        "install_hook": "install",
        "remove_hook": "remove"
    }))
    .unwrap_err();
    assert!(schema.contains("config_schema"), "{schema}");
    let hook = parse_manifest(json!({
        "id": "bad-hook",
        "version": "0.1.0",
        "kind": "plugin",
        "title": "Bad hook",
        "summary": "Hook names are identifiers.",
        "compatibility": "jarvis >=0.1.0",
        "permissions": [],
        "config_schema": {},
        "secrets": [],
        "health_check": "health",
        "install_hook": "rm -rf /",
        "remove_hook": "remove"
    }))
    .unwrap_err();
    assert!(hook.contains("install_hook"), "{hook}");
}

/// A skill manifest is read from SKILL.md frontmatter (name and description).
#[test]
fn skill_manifest_reads_skill_md_frontmatter_name_and_description() {
    let text = include_str!("../../../examples/skills/review-notes/SKILL.md");
    let skill = parse_skill_md(text).expect("review-notes");
    assert_eq!(skill.name, "review-notes");
    assert!(skill.description.contains("cross-family review"));
    assert!(skill.body.contains("Do not approve a merge"));
    let extra = parse_skill_md(
        "---\nname: Extra skill\ndescription: Keeps unknown keys.\nlicense: MIT\n---\nBody\n",
    )
    .expect("unknown keys are ignored");
    let plugin = extra
        .into_plugin()
        .expect("skill becomes a plugin manifest");
    assert_eq!(plugin.id, "extra-skill");
    assert_eq!(plugin.kind, PluginKind::Skill);
    assert_eq!(plugin.summary, "Keeps unknown keys.");
    assert!(!plugin.is_privileged());

    let missing = parse_skill_md("---\nname: only-name\n---\n").unwrap_err();
    assert!(missing.contains("description"), "{missing}");
    let no_front = parse_skill_md("# just a heading\n").unwrap_err();
    assert!(no_front.contains("frontmatter"), "{no_front}");
}

/// FR-12.5: shell on the host, network to any host, or secrets stay disabled
/// until an explicit admin approval. Enable before that approval is refused.
#[test]
fn fr_12_5_shell_on_host_network_any_host_or_secrets_stay_disabled_until_explicit_admin_approval() {
    for capability in ["shell_on_host", "network_any_host", "secrets"] {
        let mut registry = RuntimeRegistry::empty();
        let entry = registry.install_manifest(manifest(capability)).unwrap();
        assert!(!entry.enabled, "{capability} installed enabled");
        assert!(matches!(entry.approval, Approval::Pending), "{capability}");
        let refused = registry.enable(&entry.manifest.id).unwrap_err();
        assert_eq!(refused, RegistryError::NeedsAdminApproval);
        assert!(
            !registry.get(&entry.manifest.id).unwrap().enabled,
            "{capability} enabled after refusal"
        );
        let unnamed = registry.approve(&entry.manifest.id, "  ").unwrap_err();
        assert_eq!(unnamed, RegistryError::AdminRequired);
        let denied = registry.deny(&entry.manifest.id, "owner").unwrap();
        assert!(matches!(denied.approval, Approval::Denied { .. }));
        assert_eq!(
            registry.enable(&entry.manifest.id).unwrap_err(),
            RegistryError::NeedsAdminApproval
        );
        let approved = registry.approve(&entry.manifest.id, "owner").unwrap();
        assert!(matches!(approved.approval, Approval::Approved { by } if by == "owner"));
        assert!(!approved.enabled, "{capability} enabled by approval alone");
        let enabled = registry.enable(&entry.manifest.id).unwrap();
        assert!(
            enabled.enabled,
            "{capability} did not enable after approval"
        );
    }

    let mut registry = RuntimeRegistry::empty();
    let notes = registry.install_catalog_from_seed("workspace-notes");
    assert!(notes.enabled);
    assert!(matches!(notes.approval, Approval::NotRequired));
    assert_eq!(
        registry.approve("workspace-notes", "owner").unwrap_err(),
        RegistryError::NotPrivileged
    );
}

/// A secret listed without the secrets capability is still privileged.
#[test]
fn a_named_secret_stays_disabled_until_explicit_admin_approval() {
    let mut registry = RuntimeRegistry::empty();
    let manifest = parse_manifest(json!({
        "id": "token-reader",
        "version": "0.2.0",
        "kind": "mcp",
        "title": "Token reader",
        "summary": "Names a secret.",
        "compatibility": "jarvis >=0.1.0",
        "permissions": [{ "capability": "workspace_read" }],
        "config_schema": {},
        "secrets": [{ "name": "API_TOKEN" }],
        "health_check": "token-health",
        "install_hook": "token-install",
        "remove_hook": "token-remove"
    }))
    .unwrap();
    assert!(manifest.is_privileged());
    assert!(manifest
        .privileged_capabilities()
        .contains(&Capability::Secrets));
    let entry = registry.install_manifest(manifest).unwrap();
    assert!(!entry.enabled);
    assert_eq!(
        registry.enable("token-reader").unwrap_err(),
        RegistryError::NeedsAdminApproval
    );
}

/// FR-12.6: the marketplace catalog stays separate from the runtime registry.
#[test]
fn fr_12_6_marketplace_catalog_stays_separate_from_the_runtime_registry() {
    let mut registry = RuntimeRegistry::seeded();
    assert!(registry.entries().is_empty());
    let before: Vec<_> = registry
        .catalog()
        .iter()
        .map(|item| item.id.clone())
        .collect();
    assert_eq!(before, vec!["workspace-notes", "local-mcp", "review-notes"]);
    let installed = registry.install_catalog("local-mcp").unwrap();
    assert_eq!(installed.manifest.id, "local-mcp");
    assert!(!installed.enabled);
    let after: Vec<_> = registry
        .catalog()
        .iter()
        .map(|item| item.id.clone())
        .collect();
    assert_eq!(before, after, "install changed the marketplace catalog");
    let ids: Vec<_> = registry
        .entries()
        .iter()
        .map(|entry| entry.manifest.id.clone())
        .collect();
    assert_eq!(ids, vec!["local-mcp"]);
    assert_eq!(
        registry.install_catalog("missing").unwrap_err(),
        RegistryError::UnknownCatalogId
    );
    assert_eq!(
        registry.install_catalog("local-mcp").unwrap_err(),
        RegistryError::AlreadyInstalled
    );
}

/// Install and remove hook names are recorded. The registry does not run them.
#[test]
fn install_and_remove_hooks_are_identifiers_recorded_without_running() {
    let mut registry = RuntimeRegistry::seeded();
    registry.install_catalog("workspace-notes").unwrap();
    let removed = registry.remove("workspace-notes").unwrap();
    assert_eq!(removed.hook, "notes-remove");
    assert_eq!(removed.action, HookAction::Remove);
    assert!(registry.get("workspace-notes").is_none());
    let actions: Vec<_> = registry
        .hook_log()
        .iter()
        .map(|record| (record.hook.as_str(), record.action))
        .collect();
    assert_eq!(
        actions,
        vec![
            ("notes-install", HookAction::Install),
            ("notes-remove", HookAction::Remove)
        ]
    );
    assert!(registry
        .catalog()
        .iter()
        .any(|item| item.id == "workspace-notes"));
}

const REVIEW_SKILL: &str = include_str!("../../../examples/skills/review-notes/SKILL.md");

fn enable_local_mcp(registry: &mut RuntimeRegistry) {
    registry.install_catalog("local-mcp").unwrap();
    registry.approve("local-mcp", "owner").unwrap();
    registry.enable("local-mcp").unwrap();
}

/// FR-12.3: an enabled MCP server's health check is a MOCK stub and does not start a process.
#[test]
fn fr_12_3_mcp_health_stub_is_labeled_mock_and_does_not_start_a_process() {
    let mut registry = RuntimeRegistry::seeded();
    let pending = registry.install_catalog("local-mcp").unwrap();
    assert_eq!(pending.health.status, HealthStatus::NotRun);
    assert!(!pending.health.process_started);
    assert_eq!(
        registry.run_health_stub("local-mcp").unwrap_err(),
        RuntimeError::NotEnabled
    );
    assert_eq!(
        registry.get("local-mcp").unwrap().health.status,
        HealthStatus::NotRun
    );

    registry.approve("local-mcp", "owner").unwrap();
    registry.enable("local-mcp").unwrap();
    let report = registry.run_health_stub("local-mcp").unwrap();
    assert_eq!(report.label, MOCK_LABEL);
    assert_eq!(report.status, HealthStatus::Mock);
    assert!(!report.process_started);
    assert!(report.note.contains("MOCK"), "{report:?}");
    assert!(
        report.note.contains("did not start a process"),
        "{report:?}"
    );
    let entry = registry.get("local-mcp").unwrap();
    assert_eq!(entry.health.label.as_deref(), Some(MOCK_LABEL));
    assert!(!entry.health.process_started);
    let logs = registry.mcp_logs("local-mcp").unwrap();
    assert_eq!(logs.len(), 1);
    assert_eq!(logs[0].label, MOCK_LABEL);
    assert!(logs[0].text.starts_with("MOCK "), "{}", logs[0].text);

    let again = registry.run_health_stub("local-mcp").unwrap();
    assert!(!again.process_started);
    assert_eq!(registry.mcp_logs("local-mcp").unwrap().len(), 2);

    registry.install_catalog("workspace-notes").unwrap();
    assert_eq!(
        registry.run_health_stub("workspace-notes").unwrap_err(),
        RuntimeError::NotMcp
    );
}

/// FR-12.3: a tool call on an MCP server is a MOCK stub and does not dispatch.
#[test]
fn fr_12_3_mcp_tool_call_stub_is_labeled_mock_and_does_not_dispatch() {
    let mut registry = RuntimeRegistry::seeded();
    enable_local_mcp(&mut registry);
    let refused = registry
        .call_tool_stub("local-mcp", "rm -rf /")
        .unwrap_err();
    assert!(
        matches!(refused, RuntimeError::InvalidLocator(_)),
        "{refused}"
    );
    assert!(registry.mcp_logs("local-mcp").unwrap().is_empty());

    let report = registry.call_tool_stub("local-mcp", "ping").unwrap();
    assert_eq!(report.label, MOCK_LABEL);
    assert_eq!(report.tool, "ping");
    assert!(!report.process_started);
    assert!(report.note.contains("MOCK"), "{report:?}");
    assert!(report.note.contains("did not dispatch"), "{report:?}");
    let line = &registry.mcp_logs("local-mcp").unwrap()[0];
    assert!(line.text.starts_with("MOCK "), "{}", line.text);
    assert!(line.text.contains("was not dispatched"), "{}", line.text);
}

/// Removing an MCP server drops its MOCK logs.
#[test]
fn removing_an_mcp_server_drops_its_mock_logs() {
    let mut registry = RuntimeRegistry::seeded();
    enable_local_mcp(&mut registry);
    registry.run_health_stub("local-mcp").unwrap();
    registry.remove("local-mcp").unwrap();
    assert!(matches!(
        registry.mcp_logs("local-mcp").unwrap_err(),
        RuntimeError::Registry(RegistryError::NotFound)
    ));
    assert!(registry.mcp_log_map().is_empty());
}

/// FR-12.1: the skill library is per user and per project, and invocation does not execute.
#[test]
fn fr_12_1_skill_library_is_per_user_and_project_and_does_not_execute() {
    let mut registry = RuntimeRegistry::seeded();
    let before = registry.catalog().len();
    let binding = registry
        .import_skill(
            "owner",
            "jarvis",
            SkillImport::SkillMd {
                skill_md: REVIEW_SKILL.to_owned(),
            },
        )
        .unwrap();
    assert_eq!(binding.label, MOCK_LABEL);
    assert!(!binding.executed);
    assert!(binding.note.contains("MOCK"), "{binding:?}");
    assert!(binding.note.contains("did not execute"), "{binding:?}");
    assert!(matches!(binding.source, SkillSource::SkillMd));
    let stored = serde_json::to_value(&binding).unwrap();
    assert!(stored.get("body").is_none());
    assert!(!stored.to_string().contains("Do not approve a merge"));
    assert_eq!(
        registry.catalog().len(),
        before,
        "import changed the catalog"
    );

    let listed = registry.skills_for("owner", "jarvis").unwrap();
    assert_eq!(listed.len(), 1);
    assert!(registry.skills_for("owner", "other").unwrap().is_empty());
    assert!(registry.skills_for("other", "jarvis").unwrap().is_empty());

    let invoked = registry
        .invoke_skill_stub("owner", "jarvis", "review-notes")
        .unwrap();
    assert_eq!(invoked.label, MOCK_LABEL);
    assert!(!invoked.executed);
    assert!(invoked.note.contains("did not execute"), "{invoked:?}");
    assert_eq!(
        registry
            .invoke_skill_stub("owner", "other", "review-notes")
            .unwrap_err(),
        RuntimeError::NotBound
    );

    registry
        .import_skill(
            "owner",
            "other",
            SkillImport::Catalog {
                id: "review-notes".into(),
            },
        )
        .unwrap();
    assert_eq!(registry.skills_for("owner", "other").unwrap().len(), 1);
    registry
        .unbind_skill("owner", "jarvis", "review-notes")
        .unwrap();
    assert!(
        registry.get("review-notes").is_some(),
        "other project still bound"
    );
    registry
        .unbind_skill("owner", "other", "review-notes")
        .unwrap();
    assert!(registry.get("review-notes").is_none());
}

/// FR-12.1: git and zip skill import are refused and install nothing.
#[test]
fn fr_12_1_git_and_zip_skill_import_are_refused_and_install_nothing() {
    let mut registry = RuntimeRegistry::seeded();
    let git = registry
        .import_skill(
            "owner",
            "jarvis",
            SkillImport::Git {
                locator: "https://example.com/skills.git".into(),
            },
        )
        .unwrap_err();
    assert_eq!(git, RuntimeError::GitNotFetched);
    assert!(git.to_string().contains("MOCK"), "{git}");
    assert!(git.to_string().contains("does not fetch"), "{git}");

    let zip = registry
        .import_skill(
            "owner",
            "jarvis",
            SkillImport::Zip {
                locator: "pack.zip".into(),
            },
        )
        .unwrap_err();
    assert_eq!(zip, RuntimeError::ZipNotUnpacked);
    assert!(zip.to_string().contains("MOCK"), "{zip}");
    assert!(zip.to_string().contains("does not unpack"), "{zip}");
    assert!(registry.entries().is_empty());
    assert!(registry.skills_for("owner", "jarvis").unwrap().is_empty());

    let empty = registry
        .import_skill(
            "owner",
            "jarvis",
            SkillImport::Git {
                locator: String::new(),
            },
        )
        .unwrap_err();
    assert!(matches!(empty, RuntimeError::InvalidLocator(_)), "{empty}");
}

/// FR-12.1: a folder import records the locator and does not walk a directory.
#[test]
fn fr_12_1_folder_skill_import_does_not_walk_a_directory() {
    let mut registry = RuntimeRegistry::empty();
    for locator in [
        "../secret",
        "/tmp/skill",
        "https://example.com/skill",
        "skills/../skill",
    ] {
        let err = registry
            .import_skill(
                "owner",
                "jarvis",
                SkillImport::Folder {
                    locator: locator.into(),
                    skill_md: "---\nname: folder-skill\ndescription: Caller supplied.\n---\nBody\n"
                        .into(),
                },
            )
            .unwrap_err();
        assert!(
            matches!(err, RuntimeError::InvalidLocator(_)),
            "{locator}: {err}"
        );
    }
    assert!(registry.entries().is_empty());

    let binding = registry
        .import_skill(
            "owner",
            "jarvis",
            SkillImport::Folder {
                locator: "skills/folder-skill".into(),
                skill_md: "---\nname: folder-skill\ndescription: Caller supplied.\n---\nBody\n"
                    .into(),
            },
        )
        .unwrap();
    assert_eq!(binding.label, MOCK_LABEL);
    assert!(!binding.executed);
    assert!(binding.note.contains("MOCK"), "{binding:?}");
    assert!(binding.note.contains("did not walk"), "{binding:?}");
    assert!(matches!(
        binding.source,
        SkillSource::Folder { ref locator } if locator == "skills/folder-skill"
    ));
    let removed = registry
        .unbind_skill("owner", "jarvis", "folder-skill")
        .unwrap();
    assert_eq!(removed.skill_id, "folder-skill");
    assert!(registry.get("folder-skill").is_none());
}

/// A catalog skill stays in the registry when the library binding is removed.
/// Importing an MCP id does not install it into the library.
#[test]
fn catalog_skill_unbind_leaves_the_registry_entry_and_mcp_ids_are_refused() {
    let mut registry = RuntimeRegistry::seeded();
    registry.install_catalog("review-notes").unwrap();
    let binding = registry
        .import_skill(
            "owner",
            "jarvis",
            SkillImport::Catalog {
                id: "review-notes".into(),
            },
        )
        .unwrap();
    assert_eq!(binding.label, MOCK_LABEL);
    assert!(matches!(binding.source, SkillSource::Catalog));
    assert!(!binding.executed);
    registry
        .unbind_skill("owner", "jarvis", "review-notes")
        .unwrap();
    assert!(registry.get("review-notes").is_some());
    assert!(registry.skills_for("owner", "jarvis").unwrap().is_empty());

    let before = registry.entries().len();
    let refused = registry
        .import_skill(
            "owner",
            "jarvis",
            SkillImport::Catalog {
                id: "local-mcp".into(),
            },
        )
        .unwrap_err();
    assert_eq!(refused, RuntimeError::NotSkill);
    assert_eq!(registry.entries().len(), before);
    assert!(registry.get("local-mcp").is_none());
}

trait SeedInstall {
    fn install_catalog_from_seed(&mut self, id: &str) -> jarvis_plugins::RegistryEntry;
}

impl SeedInstall for RuntimeRegistry {
    fn install_catalog_from_seed(&mut self, id: &str) -> jarvis_plugins::RegistryEntry {
        let seeded = RuntimeRegistry::seeded();
        let manifest = seeded
            .catalog()
            .iter()
            .find(|item| item.id == id)
            .unwrap()
            .clone();
        self.install_manifest(manifest).unwrap()
    }
}
