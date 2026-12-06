//! Marketplace catalog and runtime registry (FR-12.6).
//!
//! The catalog is discovery. Installing copies a manifest into the registry
//! and leaves the catalog as it was. Privileged manifests stay disabled until
//! [`RuntimeRegistry::approve`] records a named approver (FR-12.5). That check
//! is a stub: it requires a non-empty approver name and does not consult an
//! identity provider.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::manifest::{parse_manifest, PluginManifest};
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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HealthStub {
    pub status: HealthStatus,
    pub check: String,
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
}

impl RuntimeRegistry {
    pub fn empty() -> Self {
        Self {
            catalog: Vec::new(),
            installed: BTreeMap::new(),
            hook_log: Vec::new(),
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
            health: HealthStub {
                status: HealthStatus::NotRun,
                check: manifest.health_check.clone(),
            },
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

    pub fn remove(&mut self, id: &str) -> Result<HookRecord, RegistryError> {
        let entry = self.installed.remove(id).ok_or(RegistryError::NotFound)?;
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
