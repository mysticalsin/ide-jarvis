//! Secret-name catalog for workspace providers.
//!
//! The catalog lists names a card manifest may inject. It has no value field.
//! [`workspace_secrets_document`] is the body of `GET /v1/workspace/secrets`.
//! Binding a real credential happens outside this repo.

use serde::{Deserialize, Serialize};

use crate::container::validate_secret_name;
use crate::{WorkspaceError, MOCK_LABEL};

/// On-screen copy for the secrets stub. It names the policy. It is not a credential.
pub const SECRETS_STUB_NOTE: &str = "MOCK. This stub lists secret names for workspace providers. Values stay outside the repo. Git history stays free of secret values. A card receives only the names its manifest lists.";

/// One named slot. `bound` stays false: this stub does not hold a credential.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretSlot {
    pub name: String,
    pub purpose: String,
    pub bound: bool,
}

/// One workspace provider and the secret names it may inject.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderSecretStub {
    pub id: String,
    pub title: String,
    pub kind: String,
    pub summary: String,
    pub label: String,
    pub is_default: bool,
    pub secrets: Vec<SecretSlot>,
}

/// FR-7.5 preview. Names only: manifest names that the provider declares are
/// injected, in manifest order. Other provider slots are omitted. Manifest
/// names with no slot are unavailable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InjectionPreview {
    pub card_id: String,
    pub label: String,
    pub manifest_names: Vec<String>,
    pub injected_names: Vec<String>,
    pub unavailable_names: Vec<String>,
    pub omitted_names: Vec<String>,
}

/// Projection the secrets page renders. The three policy flags are false.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceSecretsDocument {
    pub label: String,
    pub note: String,
    pub stores_values: bool,
    pub writes_git: bool,
    pub copies_user_environment: bool,
    pub providers: Vec<ProviderSecretStub>,
    pub preview: InjectionPreview,
}

/// Providers from FR-7.1. Plugin rows are the Daytona and E2B slots named in ADR-005.
#[must_use]
pub fn provider_catalog() -> Vec<ProviderSecretStub> {
    vec![
        provider(
            "worktree",
            "Git worktree",
            "worktree",
            "Local git worktree, the default provider. This provider has no secret slots.",
            true,
            vec![],
        ),
        provider(
            "container",
            "Container",
            "container",
            "OCI container using runc, or gVisor runsc when the spec asks for it. Slots are names a card manifest may inject.",
            false,
            vec![
                slot(
                    "MODEL_TOKEN",
                    "Model gateway credential named by the card manifest.",
                ),
                slot(
                    "REGISTRY_TOKEN",
                    "Image registry credential named by the card manifest.",
                ),
            ],
        ),
        provider(
            "firecracker",
            "Firecracker microVM",
            "micro_vm",
            "Linux microVM host agent. This stub has no cloud credential slot.",
            false,
            vec![],
        ),
        provider(
            "apple_vz",
            "Apple Virtualization",
            "apple_vz",
            "Local Mac Linux guest. This stub has no credential slot and does not start a guest.",
            false,
            vec![],
        ),
        provider(
            "ssh",
            "Remote SSH host",
            "ssh",
            "Remote host. The key slot is unbound.",
            false,
            vec![slot(
                "SSH_KEY",
                "Remote host key material, bound outside the repo.",
            )],
        ),
        provider(
            "daytona",
            "Daytona",
            "plugin",
            "Third-party workspace plugin. The credential slot is unbound.",
            false,
            vec![slot(
                "DAYTONA_API_KEY",
                "Plugin credential, bound outside the repo.",
            )],
        ),
        provider(
            "e2b",
            "E2B",
            "plugin",
            "Third-party workspace plugin. The credential slot is unbound.",
            false,
            vec![slot(
                "E2B_API_KEY",
                "Plugin credential, bound outside the repo.",
            )],
        ),
    ]
}

/// Catalog plus a fixed MOCK card preview against the container provider.
pub fn workspace_secrets_document() -> Result<WorkspaceSecretsDocument, WorkspaceError> {
    let providers = provider_catalog();
    let mut seen = Vec::new();
    for provider in &providers {
        if provider.id.is_empty() || seen.iter().any(|id: &String| id == &provider.id) {
            return Err(WorkspaceError::invalid("provider id is empty or repeated"));
        }
        seen.push(provider.id.clone());
        if provider.label != MOCK_LABEL {
            return Err(WorkspaceError::invalid(
                "provider stub is missing the MOCK label",
            ));
        }
        for slot in &provider.secrets {
            validate_secret_name(&slot.name)?;
            if slot.bound {
                return Err(WorkspaceError::invalid(
                    "secret slots in this stub stay unbound",
                ));
            }
        }
    }
    let container = providers
        .iter()
        .find(|provider| provider.id == "container")
        .ok_or_else(|| WorkspaceError::invalid("container provider missing"))?;
    let slots: Vec<&str> = container
        .secrets
        .iter()
        .map(|slot| slot.name.as_str())
        .collect();
    let preview = injection_preview("MOCK-card", &["MODEL_TOKEN", "MISSING_SLOT"], &slots)?;
    Ok(WorkspaceSecretsDocument {
        label: MOCK_LABEL.to_string(),
        note: SECRETS_STUB_NOTE.to_string(),
        stores_values: false,
        writes_git: false,
        copies_user_environment: false,
        providers,
        preview,
    })
}

/// Names the card would receive. Values are not an argument.
pub fn injection_preview(
    card_id: &str,
    manifest_names: &[&str],
    provider_slots: &[&str],
) -> Result<InjectionPreview, WorkspaceError> {
    if card_id.is_empty() || card_id.len() > 64 {
        return Err(WorkspaceError::invalid("card id is empty or too long"));
    }
    let manifest_names = unique_names("manifest", manifest_names)?;
    let provider_slots = unique_names("provider slot", provider_slots)?;
    let mut injected_names = Vec::new();
    let mut unavailable_names = Vec::new();
    for name in &manifest_names {
        if provider_slots.iter().any(|slot| slot == name) {
            injected_names.push(name.clone());
        } else {
            unavailable_names.push(name.clone());
        }
    }
    let omitted_names = provider_slots
        .into_iter()
        .filter(|slot| !manifest_names.iter().any(|name| name == slot))
        .collect();
    Ok(InjectionPreview {
        card_id: card_id.to_string(),
        label: MOCK_LABEL.to_string(),
        manifest_names,
        injected_names,
        unavailable_names,
        omitted_names,
    })
}

fn unique_names(kind: &str, names: &[&str]) -> Result<Vec<String>, WorkspaceError> {
    let mut seen = Vec::new();
    for name in names {
        validate_secret_name(name)?;
        if seen.iter().any(|existing| existing == *name) {
            return Err(WorkspaceError::invalid(format!(
                "{kind} `{name}` is listed more than once"
            )));
        }
        seen.push((*name).to_string());
    }
    Ok(seen)
}

fn provider(
    id: &str,
    title: &str,
    kind: &str,
    summary: &str,
    is_default: bool,
    secrets: Vec<SecretSlot>,
) -> ProviderSecretStub {
    ProviderSecretStub {
        id: id.to_string(),
        title: title.to_string(),
        kind: kind.to_string(),
        summary: summary.to_string(),
        label: MOCK_LABEL.to_string(),
        is_default,
        secrets,
    }
}

fn slot(name: &str, purpose: &str) -> SecretSlot {
    SecretSlot {
        name: name.to_string(),
        purpose: purpose.to_string(),
        bound: false,
    }
}
