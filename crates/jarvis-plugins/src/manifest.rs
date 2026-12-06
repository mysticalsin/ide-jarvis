//! Plugin manifest (FR-12.4).
//!
//! Every plugin, skill pack, and MCP server is one [`PluginManifest`]: id,
//! version, compatibility, permissions, config schema, secrets, a health-check
//! name, and install and remove hook names.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What a plugin is allowed to ask for.
///
/// `shell_on_host`, `network_any_host`, and `secrets` are privileged
/// (FR-12.5). Workspace capabilities stay inside the card workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    WorkspaceRead,
    WorkspaceWrite,
    ShellOnHost,
    NetworkAnyHost,
    Secrets,
}

impl Capability {
    pub fn is_privileged(self) -> bool {
        matches!(
            self,
            Self::ShellOnHost | Self::NetworkAnyHost | Self::Secrets
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginKind {
    Plugin,
    Skill,
    Mcp,
}

/// A secret the plugin names. The value is never stored here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretNeed {
    pub name: String,
}

/// Declared shape of a plugin, skill, or MCP server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginManifest {
    pub id: String,
    pub version: String,
    pub kind: PluginKind,
    pub title: String,
    pub summary: String,
    pub compatibility: String,
    pub permissions: Vec<Permission>,
    pub config_schema: Value,
    pub secrets: Vec<SecretNeed>,
    pub health_check: String,
    pub install_hook: String,
    pub remove_hook: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Permission {
    pub capability: Capability,
}

impl PluginManifest {
    pub fn is_privileged(&self) -> bool {
        !self.secrets.is_empty()
            || self
                .permissions
                .iter()
                .any(|p| p.capability.is_privileged())
    }

    pub fn privileged_capabilities(&self) -> Vec<Capability> {
        let mut caps: Vec<Capability> = self
            .permissions
            .iter()
            .map(|permission| permission.capability)
            .filter(|capability| capability.is_privileged())
            .collect();
        if !self.secrets.is_empty() && !caps.contains(&Capability::Secrets) {
            caps.push(Capability::Secrets);
        }
        caps
    }
}

/// Deserialize and check a manifest. The error names the field that failed.
pub fn parse_manifest(value: Value) -> Result<PluginManifest, String> {
    let manifest: PluginManifest =
        serde_json::from_value(value).map_err(|err| format!("manifest json: {err}"))?;
    validate(&manifest)?;
    Ok(manifest)
}

fn validate(manifest: &PluginManifest) -> Result<(), String> {
    check_id("id", &manifest.id)?;
    check_version(&manifest.version)?;
    check_len("title", &manifest.title, 1, 160)?;
    check_len("summary", &manifest.summary, 1, 1_024)?;
    check_len("compatibility", &manifest.compatibility, 1, 128)?;
    check_id("health_check", &manifest.health_check)?;
    check_id("install_hook", &manifest.install_hook)?;
    check_id("remove_hook", &manifest.remove_hook)?;
    if !manifest.config_schema.is_object() {
        return Err("config_schema must be a JSON object".into());
    }
    if manifest.permissions.len() > 32 {
        return Err("permissions exceed 32".into());
    }
    let mut seen = Vec::new();
    for permission in &manifest.permissions {
        if seen.contains(&permission.capability) {
            return Err(format!(
                "permissions lists {} twice",
                capability_name(permission.capability)
            ));
        }
        seen.push(permission.capability);
    }
    if manifest.secrets.len() > 16 {
        return Err("secrets exceed 16".into());
    }
    let mut secret_names = Vec::new();
    for secret in &manifest.secrets {
        if !is_secret_name(&secret.name) {
            return Err(format!("secret name {} is invalid", secret.name));
        }
        if secret_names.contains(&secret.name) {
            return Err(format!("secrets lists {} twice", secret.name));
        }
        secret_names.push(secret.name.clone());
    }
    Ok(())
}

pub(crate) fn check_id(field: &str, value: &str) -> Result<(), String> {
    if value.len() > 128 || !is_identifier(value) {
        return Err(format!(
            "{field} must be 1-128 characters of [a-z0-9._-] starting with a letter or digit"
        ));
    }
    Ok(())
}

fn check_version(value: &str) -> Result<(), String> {
    let mut parts = value.split('.');
    let ok = parts.clone().count() == 3
        && parts.all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()));
    if !ok || value.len() > 128 {
        return Err("version must be major.minor.patch".into());
    }
    Ok(())
}

fn check_len(field: &str, value: &str, min: usize, max: usize) -> Result<(), String> {
    if value.chars().count() < min || value.chars().count() > max {
        return Err(format!("{field} length must be {min} to {max}"));
    }
    Ok(())
}

fn is_identifier(value: &str) -> bool {
    let mut chars = value.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphanumeric() => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-')
}

fn is_secret_name(value: &str) -> bool {
    let mut chars = value.chars();
    match chars.next() {
        Some(first) if first.is_ascii_uppercase() => {}
        _ => return false,
    }
    !value.is_empty()
        && value.len() <= 64
        && value
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

fn capability_name(capability: Capability) -> &'static str {
    match capability {
        Capability::WorkspaceRead => "workspace_read",
        Capability::WorkspaceWrite => "workspace_write",
        Capability::ShellOnHost => "shell_on_host",
        Capability::NetworkAnyHost => "network_any_host",
        Capability::Secrets => "secrets",
    }
}
