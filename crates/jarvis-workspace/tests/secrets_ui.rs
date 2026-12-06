//! Acceptance tests for the workspace provider secrets catalog.
//!
//! Each test names the rule it locks. The catalog holds names. It does not
//! hold credential values.

use jarvis_workspace::{
    injection_preview, provider_catalog, workspace_secrets_document, WorkspaceError,
    WorkspaceSecretsDocument, MOCK_LABEL, SECRETS_STUB_NOTE,
};
use serde_json::Value;

/// FR-7.1: the catalog lists a worktree, a container, a Firecracker microVM, Apple Virtualization, SSH, and the plugin providers.
#[test]
fn fr_7_1_catalog_lists_worktree_container_firecracker_apple_vz_ssh_and_plugin_providers() {
    let providers = provider_catalog();
    let ids: Vec<&str> = providers
        .iter()
        .map(|provider| provider.id.as_str())
        .collect();
    assert_eq!(
        ids,
        vec![
            "worktree",
            "container",
            "firecracker",
            "apple_vz",
            "ssh",
            "daytona",
            "e2b"
        ]
    );
    assert_eq!(
        providers
            .iter()
            .map(|provider| provider.kind.as_str())
            .collect::<Vec<_>>(),
        vec![
            "worktree",
            "container",
            "micro_vm",
            "apple_vz",
            "ssh",
            "plugin",
            "plugin"
        ]
    );
    let worktree = &providers[0];
    assert!(worktree.is_default);
    assert!(worktree.secrets.is_empty());
    assert_eq!(
        providers
            .iter()
            .filter(|provider| provider.is_default)
            .count(),
        1
    );
    assert!(
        providers[2].secrets.is_empty(),
        "firecracker stub has no slot"
    );
    assert!(providers[3].secrets.is_empty(), "apple stub has no slot");
    assert_eq!(providers[4].secrets[0].name, "SSH_KEY");
    assert_eq!(providers[5].secrets[0].name, "DAYTONA_API_KEY");
    assert_eq!(providers[6].secrets[0].name, "E2B_API_KEY");
}

/// FR-7.5: injection keeps manifest names that the provider declares, in manifest order, and leaves every other slot out.
#[test]
fn fr_7_5_injection_preview_injects_only_manifest_names() {
    let preview = injection_preview(
        "card-1",
        &["REGISTRY_TOKEN", "MODEL_TOKEN", "MISSING_SLOT"],
        &["MODEL_TOKEN", "REGISTRY_TOKEN", "SSH_KEY"],
    )
    .expect("names");
    assert_eq!(
        preview.injected_names,
        vec!["REGISTRY_TOKEN".to_string(), "MODEL_TOKEN".to_string()]
    );
    assert_eq!(preview.unavailable_names, vec!["MISSING_SLOT".to_string()]);
    assert_eq!(preview.omitted_names, vec!["SSH_KEY".to_string()]);
    assert_eq!(preview.label, MOCK_LABEL);

    let document = document();
    assert_eq!(document.preview.card_id, "MOCK-card");
    assert_eq!(
        document.preview.injected_names,
        vec!["MODEL_TOKEN".to_string()]
    );
    assert_eq!(
        document.preview.omitted_names,
        vec!["REGISTRY_TOKEN".to_string()]
    );
    assert_eq!(
        document.preview.unavailable_names,
        vec!["MISSING_SLOT".to_string()]
    );
    assert!(!document.copies_user_environment);
}

/// FR-7.5: a card whose manifest names nothing receives nothing, including when the provider has slots.
#[test]
fn fr_7_5_empty_manifest_injects_nothing() {
    let preview =
        injection_preview("card-1", &[], &["MODEL_TOKEN", "REGISTRY_TOKEN"]).expect("names");
    assert!(preview.injected_names.is_empty());
    assert!(preview.unavailable_names.is_empty());
    assert_eq!(
        preview.omitted_names,
        vec!["MODEL_TOKEN".to_string(), "REGISTRY_TOKEN".to_string()]
    );
}

/// The serialized catalog has secret names and no value field.
#[test]
fn catalog_serializes_secret_names_without_values() {
    let document = document();
    let value = serde_json::to_value(&document).expect("json");
    assert_no_secret_keys(&value);
    let json = serde_json::to_string(&value).expect("string");
    assert!(!json.contains("\"value\""));
    assert!(!json.contains("\"bound\":true"));
    assert!(json.contains("\"stores_values\":false"));
    assert!(json.contains("\"writes_git\":false"));
    assert!(json.contains("\"copies_user_environment\":false"));
    assert!(json.contains("MODEL_TOKEN"));
    assert!(!json.contains("sk-"));
    assert!(!json.contains("ghp_"));
    assert!(!json.contains("AKIA"));
    assert!(!json.contains("BEGIN "));
    assert_eq!(document.note, SECRETS_STUB_NOTE);
    assert!(!document.stores_values);
    assert!(!document.writes_git);
}

/// Every provider row is labeled MOCK and every slot is unbound.
#[test]
fn every_provider_stub_is_labeled_mock_and_unbound() {
    let document = document();
    assert_eq!(document.label, MOCK_LABEL);
    assert_eq!(document.preview.label, MOCK_LABEL);
    assert!(!document.providers.is_empty());
    for provider in &document.providers {
        assert_eq!(provider.label, MOCK_LABEL);
        for slot in &provider.secrets {
            assert!(!slot.bound, "{}", slot.name);
            assert!(!slot.purpose.is_empty());
        }
    }
}

/// Secret names follow the container provider's uppercase environment rule.
#[test]
fn secret_slot_names_are_uppercase_environment_names() {
    for provider in provider_catalog() {
        for slot in provider.secrets {
            assert!(
                injection_preview("card", &[slot.name.as_str()], &[slot.name.as_str()]).is_ok(),
                "{}",
                slot.name
            );
        }
    }
    assert!(matches!(
        injection_preview("card", &["model_token"], &[]),
        Err(WorkspaceError::Invalid { .. })
    ));
    assert!(matches!(
        injection_preview("card", &["MODEL_TOKEN", "MODEL_TOKEN"], &[]),
        Err(WorkspaceError::Invalid { .. })
    ));
    assert!(matches!(
        injection_preview("", &[], &[]),
        Err(WorkspaceError::Invalid { .. })
    ));
}

fn document() -> WorkspaceSecretsDocument {
    workspace_secrets_document().expect("catalog")
}

fn assert_no_secret_keys(value: &Value) {
    match value {
        Value::Object(map) => {
            for key in [
                "value",
                "secret_value",
                "api_key",
                "password",
                "private_key",
                "credential",
                "token",
            ] {
                assert!(!map.contains_key(key), "catalog JSON has a {key} field");
            }
            for child in map.values() {
                assert_no_secret_keys(child);
            }
        }
        Value::Array(items) => {
            for child in items {
                assert_no_secret_keys(child);
            }
        }
        _ => {}
    }
}
