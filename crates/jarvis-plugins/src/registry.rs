//! Marketplace catalog and runtime registry (FR-12.6).
//!
//! The catalog is discovery. Installing copies a manifest into the registry
//! and leaves the catalog as it was. Privileged manifests stay disabled until
//! [`RuntimeRegistry::approve`] records a named approver (FR-12.5). That check
//! is a stub: it requires a non-empty approver name and does not consult an
//! identity provider.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::manifest::{parse_manifest, PluginManifest};
use crate::runtime::{McpLogLine, SkillBinding};
use crate::skill::parse_skill_md;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Approval {
    NotRequired,
    Pending,
    Approved { by: String },
    Denied { by: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HookAction {
    Install,
    Remove,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HookRecord {
    pub id: String,
    pub hook: String,
    pub action: HookAction,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HealthStatus {
    NotRun,
    /// A recorded stub result. No process was started.
    Mock,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HealthStub {
    pub status: HealthStatus,
    pub check: String,
    /// `Some("MOCK")` after the stub health check. Absent until then.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Always false. The stub does not start a process.
    pub process_started: bool,
    /// Empty until the stub health check. The text contains `MOCK`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
}

impl HealthStub {
    pub(crate) fn not_run(check: String) -> Self {
        Self {
            status: HealthStatus::NotRun,
            check,
            label: None,
            process_started: false,
            note: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RegistryEntry {
    pub manifest: PluginManifest,
    pub enabled: bool,
    pub approval: Approval,
    pub health: HealthStub,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistryError {
    InvalidManifest(String),
    NotFound,
    AlreadyInstalled,
    NeedsAdminApproval,
    AdminRequired,
    NotPrivileged,
    UnknownCatalogId,
}

impl std::fmt::Display for RegistryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidManifest(message) => write!(f, "invalid manifest: {message}"),
            Self::NotFound => write!(f, "not installed"),
            Self::AlreadyInstalled => write!(f, "already installed"),
            Self::NeedsAdminApproval => write!(f, "needs admin approval"),
            Self::AdminRequired => write!(f, "admin approval requires a named approver"),
            Self::NotPrivileged => write!(f, "approval is only for privileged capabilities"),
            Self::UnknownCatalogId => write!(f, "not in the marketplace catalog"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct RuntimeRegistry {
    catalog: Vec<PluginManifest>,
    installed: BTreeMap<String, RegistryEntry>,
    hook_log: Vec<HookRecord>,
    /// MOCK log lines for installed MCP servers. Cleared on remove.
    pub(crate) mcp_logs: BTreeMap<String, Vec<McpLogLine>>,
    /// Skill library bindings. Not the marketplace catalog.
    pub(crate) skill_library: Vec<SkillBinding>,
    /// Skill ids this library installed into the registry.
    pub(crate) library_owned: BTreeSet<String>,
}

impl RuntimeRegistry {
    pub fn empty() -> Self {
        Self {
            catalog: Vec::new(),
            installed: BTreeMap::new(),
            hook_log: Vec::new(),
            mcp_logs: BTreeMap::new(),
            skill_library: Vec::new(),
            library_owned: BTreeSet::new(),
        }
    }

    /// Built-in discovery catalog. Nothing in it is installed.
    pub fn seeded() -> Self {
        let notes = parse_manifest(
            serde_json::from_str(include_str!(
                "../../../examples/plugins/workspace-notes.json"
            ))
            .expect("workspace-notes manifest is json"),
        )
        .expect("workspace-notes manifest is valid");
        let mcp = parse_manifest(
            serde_json::from_str(include_str!("../../../examples/plugins/local-mcp.json"))
                .expect("local-mcp manifest is json"),
        )
        .expect("local-mcp manifest is valid");
        let skill = parse_skill_md(include_str!(
            "../../../examples/skills/review-notes/SKILL.md"
        ))
        .expect("review-notes skill parses")
        .into_plugin()
        .expect("review-notes skill is a valid manifest");
        Self {
            catalog: vec![notes, mcp, skill],
            installed: BTreeMap::new(),
            hook_log: Vec::new(),
            mcp_logs: BTreeMap::new(),
            skill_library: Vec::new(),
            library_owned: BTreeSet::new(),
        }
    }

    pub fn catalog(&self) -> &[PluginManifest] {
        &self.catalog
    }

    pub fn entries(&self) -> Vec<RegistryEntry> {
        self.installed.values().cloned().collect()
    }

    pub fn hook_log(&self) -> &[HookRecord] {
        &self.hook_log
    }

    pub fn get(&self, id: &str) -> Option<&RegistryEntry> {
        self.installed.get(id)
    }

    pub fn install_catalog(&mut self, id: &str) -> Result<RegistryEntry, RegistryError> {
        let manifest = self
            .catalog
            .iter()
            .find(|manifest| manifest.id == id)
            .cloned()
            .ok_or(RegistryError::UnknownCatalogId)?;
        self.install_manifest(manifest)
    }

    pub fn install_manifest(
        &mut self,
        manifest: PluginManifest,
    ) -> Result<RegistryEntry, RegistryError> {
        if self.installed.contains_key(&manifest.id) {
            return Err(RegistryError::AlreadyInstalled);
        }
        let privileged = manifest.is_privileged();
        let entry = RegistryEntry {
            health: HealthStub::not_run(manifest.health_check.clone()),
            approval: if privileged {
                Approval::Pending
            } else {
                Approval::NotRequired
            },
            enabled: !privileged,
            manifest,
        };
        self.record(
            &entry.manifest.id,
            &entry.manifest.install_hook,
            HookAction::Install,
        );
        self.installed
            .insert(entry.manifest.id.clone(), entry.clone());
        Ok(entry)
    }

    pub fn install_skill_md(&mut self, skill_md: &str) -> Result<RegistryEntry, RegistryError> {
        let manifest = parse_skill_md(skill_md)
            .and_then(|skill| skill.into_plugin())
            .map_err(RegistryError::InvalidManifest)?;
        self.install_manifest(manifest)
    }

    /// Record an admin decision. `by` must be non-empty. Enabling stays a separate step.
    pub fn approve(&mut self, id: &str, by: &str) -> Result<RegistryEntry, RegistryError> {
        self.decide(id, by, true)
    }

    pub fn deny(&mut self, id: &str, by: &str) -> Result<RegistryEntry, RegistryError> {
        self.decide(id, by, false)
    }

    pub fn enable(&mut self, id: &str) -> Result<RegistryEntry, RegistryError> {
        let entry = self.installed.get_mut(id).ok_or(RegistryError::NotFound)?;
        if entry.manifest.is_privileged() && !matches!(entry.approval, Approval::Approved { .. }) {
            return Err(RegistryError::NeedsAdminApproval);
        }
        entry.enabled = true;
        Ok(entry.clone())
    }

    pub(crate) fn set_health(&mut self, id: &str, health: HealthStub) -> Result<(), RegistryError> {
        let entry = self.installed.get_mut(id).ok_or(RegistryError::NotFound)?;
        entry.health = health;
        Ok(())
    }

    pub fn remove(&mut self, id: &str) -> Result<HookRecord, RegistryError> {
        let entry = self.installed.remove(id).ok_or(RegistryError::NotFound)?;
        self.mcp_logs.remove(id);
        self.skill_library.retain(|binding| binding.skill_id != id);
        self.library_owned.remove(id);
        let record = self.record(
            &entry.manifest.id,
            &entry.manifest.remove_hook,
            HookAction::Remove,
        );
        Ok(record)
    }

    fn decide(&mut self, id: &str, by: &str, allow: bool) -> Result<RegistryEntry, RegistryError> {
        let by = by.trim();
        if by.is_empty() {
            return Err(RegistryError::AdminRequired);
        }
        let entry = self.installed.get_mut(id).ok_or(RegistryError::NotFound)?;
        if !entry.manifest.is_privileged() {
            return Err(RegistryError::NotPrivileged);
        }
        entry.approval = if allow {
            Approval::Approved { by: by.to_owned() }
        } else {
            entry.enabled = false;
            Approval::Denied { by: by.to_owned() }
        };
        Ok(entry.clone())
    }

    fn record(&mut self, id: &str, hook: &str, action: HookAction) -> HookRecord {
        let record = HookRecord {
            id: id.to_owned(),
            hook: hook.to_owned(),
            action,
        };
        self.hook_log.push(record.clone());
        record
    }
}

impl Default for RuntimeRegistry {
    fn default() -> Self {
        Self::seeded()
    }
}
