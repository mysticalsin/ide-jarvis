//! Acceptance tests for the secrets vault stub.
//!
//! Each test name states its criterion. The flag defaults off. The MOCK file
//! is a real SQLite database. The OS keychain is not linked. Secret values in
//! this file are fixtures, not credentials.

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use jarvis_secrets::{
    flags_from_value, inspect_mock_file, keychain_is_linked, value_from_store_not_environment,
    KeychainVault, SecretScope, Vault, VaultFlags, VaultStatus, KEYCHAIN_UNAVAILABLE, MOCK_LABEL,
    SECRETS_VAULT_ENV, VAULT_FILE,
};
use jarvis_workspace::SecretSource;

const SECRET: &str = "mock-value-not-a-credential";
const NEWER: &str = "mock-value-replaced";

/// The vault feature flag defaults off. Only JARVIS_SECRETS_VAULT=1 enables the MOCK store.
#[test]
fn feature_flag_defaults_off_unless_jarvis_secrets_vault_is_1() {
    assert_eq!(SECRETS_VAULT_ENV, "JARVIS_SECRETS_VAULT");

    let off = VaultFlags::default();
    assert!(!off.enabled);
    assert_eq!(off.mode(), "disabled");
    assert_eq!(VaultStatus::from_flags(off), VaultStatus::disabled());
    assert_eq!(
        VaultStatus::disabled().json(),
        r#"{"enabled":false,"mode":"disabled","backend":"none","label":null,"mock":false,"keychain_linked":false}"#
    );

    assert!(!flags_from_value(None).enabled);
    assert!(!flags_from_value(Some("")).enabled);
    assert!(!flags_from_value(Some("0")).enabled);
    assert!(!flags_from_value(Some("true")).enabled);
    assert!(!flags_from_value(Some("on")).enabled);
    assert!(!flags_from_value(Some("yes")).enabled);

    let on = flags_from_value(Some(" 1 "));
    assert!(on.enabled);
    assert_eq!(on.mode(), "mock");
    assert_eq!(VaultStatus::from_flags(on), VaultStatus::mock());
    assert_eq!(
        VaultStatus::mock().json(),
        format!(
            r#"{{"enabled":true,"mode":"mock","backend":"mock","label":"{MOCK_LABEL}","mock":true,"keychain_linked":false}}"#
        )
    );

    assert!(
        !VaultFlags::from_env().enabled,
        "{SECRETS_VAULT_ENV} is set, so this process is not the disabled default"
    );
}

/// Given the flag is off, when put or lookup runs, then the vault refuses and writes no file.
#[test]
fn given_the_flag_is_off_when_put_or_lookup_runs_then_the_vault_refuses_and_writes_no_file() {
    let dir = temp_dir("off");
    let path = dir.join(VAULT_FILE);
    let vault = Vault::open(&path, flags_from_value(None)).expect("disabled open");
    assert_eq!(vault.status(), VaultStatus::disabled());
    assert!(!vault.status().mock);
    assert!(vault.status().label.is_none());

    let scope = scope("local", "card-1");
    let put = vault.put(&scope, "API_TOKEN", SECRET);
    assert!(put.is_err());
    assert!(put.unwrap_err().to_string().contains(SECRETS_VAULT_ENV));
    assert!(vault.lookup(&scope, "API_TOKEN").is_err());
    assert!(vault
        .resolve_manifest(&scope, &["API_TOKEN".to_owned()])
        .is_err());

    assert!(!path.exists(), "disabled vault created {}", path.display());
    assert!(!dir.join(format!("{VAULT_FILE}-wal")).exists());
}

/// Given the flag is on, when a secret is stored, then the record is labeled MOCK and the keychain is not linked.
#[test]
fn given_the_flag_is_on_when_a_secret_is_stored_then_the_record_is_labeled_mock_and_the_keychain_is_not_linked(
) {
    let (path, vault) = open_mock("on");
    let scope = scope("local", "card-1");
    let stored = vault.put(&scope, "API_TOKEN", SECRET).expect("put");

    assert!(stored.mock);
    assert_eq!(stored.label, MOCK_LABEL);
    assert_eq!(stored.name, "API_TOKEN");
    assert_eq!(vault.status(), VaultStatus::mock());
    assert!(!vault.status().keychain_linked);
    assert!(!keychain_is_linked());

    let info = inspect_mock_file(&path).expect("inspect");
    assert_eq!(info.label, MOCK_LABEL);
    assert_eq!(info.backend, "mock");
    assert!(!info.keychain_linked);
    assert!(info.tables.iter().any(|name| name == "secrets"));
    assert!(info.tables.iter().any(|name| name == "access_notes"));
    assert!(
        !info.tables.iter().any(|name| name == "events"),
        "vault file must not be an event log"
    );

    let value = vault
        .lookup(&scope, "API_TOKEN")
        .expect("lookup")
        .expect("stored");
    assert_eq!(value.expose(), SECRET);
}

/// Given a card manifest names one secret, when resolve runs, then only that name is returned.
#[test]
fn given_a_card_manifest_names_one_secret_when_resolve_runs_then_only_that_name_is_returned() {
    let (_path, vault) = open_mock("manifest");
    let scope = scope("local", "card-1");
    vault.put(&scope, "API_TOKEN", SECRET).expect("token");
    vault
        .put(&scope, "OTHER_TOKEN", "other-mock-value")
        .expect("other");

    let resolved = vault
        .resolve_manifest(&scope, &["API_TOKEN".to_owned()])
        .expect("resolve");
    assert_eq!(resolved.len(), 1);
    assert_eq!(resolved[0].name, "API_TOKEN");
    assert_eq!(resolved[0].value.expose(), SECRET);

    let empty = vault.resolve_manifest(&scope, &[]).expect("empty manifest");
    assert!(empty.is_empty());

    let duplicate =
        vault.resolve_manifest(&scope, &["API_TOKEN".to_owned(), "API_TOKEN".to_owned()]);
    assert!(duplicate
        .unwrap_err()
        .to_string()
        .contains("listed more than once"));

    let missing = vault
        .resolve_manifest(
            &scope,
            &["API_TOKEN".to_owned(), "MISSING_TOKEN".to_owned()],
        )
        .unwrap_err();
    assert!(missing
        .to_string()
        .contains("MISSING_TOKEN` is not available"));
    let again = vault
        .resolve_manifest(&scope, &["API_TOKEN".to_owned()])
        .expect("still stored");
    assert_eq!(again[0].value.expose(), SECRET);
}

/// A value present only in an environment map is not injected. The stored value wins when both exist.
#[test]
fn a_value_present_only_in_an_environment_map_is_not_injected() {
    assert_eq!(
        value_from_store_not_environment(None, Some("from-the-environment")),
        None
    );
    assert_eq!(
        value_from_store_not_environment(Some(SECRET.to_owned()), Some("from-the-environment"))
            .as_deref(),
        Some(SECRET)
    );

    let (_path, vault) = open_mock("env");
    let scope = scope("local", "card-1");
    let missing = vault
        .resolve_manifest(&scope, &["API_TOKEN".to_owned()])
        .unwrap_err();
    assert!(!missing.to_string().contains("from-the-environment"));

    vault.put(&scope, "API_TOKEN", SECRET).expect("put");
    let resolved = vault
        .resolve_manifest(&scope, &["API_TOKEN".to_owned()])
        .expect("resolve");
    assert_eq!(resolved[0].value.expose(), SECRET);
    assert_ne!(resolved[0].value.expose(), "from-the-environment");
}

/// The vault reads the process environment only to see if the feature flag is on.
#[test]
fn vault_reads_process_environment_only_to_see_if_the_feature_flag_is_on() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut saw_flag = false;
    for entry in fs::read_dir(&root).expect("src") {
        let path = entry.expect("entry").path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("rs") {
            continue;
        }
        let text = fs::read_to_string(&path).expect("read");
        let name = path.file_name().and_then(|n| n.to_str()).expect("name");
        if name == "flag.rs" {
            saw_flag = true;
            assert!(
                text.contains("std::env::var(SECRETS_VAULT_ENV)"),
                "flag module must read only the vault switch"
            );
            assert!(
                !text.contains("std::env::vars"),
                "flag module must not dump the process environment"
            );
        } else {
            assert!(
                !text.contains("std::env"),
                "{name} reads the process environment"
            );
        }
    }
    assert!(saw_flag, "flag.rs was not scanned");
}

/// Given a secret value, when debug, status, or access notes are read, then the value is absent.
#[test]
fn given_a_secret_value_when_debug_status_or_access_notes_are_read_then_the_value_is_absent() {
    let (path, vault) = open_mock("redact");
    let scope = scope("local", "card-1");
    vault.put(&scope, "API_TOKEN", SECRET).expect("put");
    let resolved = vault
        .resolve_manifest(&scope, &["API_TOKEN".to_owned()])
        .expect("resolve");

    let debug = format!("{vault:?} {resolved:?} {}", resolved[0].value);
    assert!(!debug.contains(SECRET));
    assert!(debug.contains(MOCK_LABEL));
    assert!(!vault.status().json().contains(SECRET));
    assert!(!VaultStatus::mock().json().contains("API_TOKEN"));

    let notes = vault.access_notes(&scope).expect("notes");
    assert!(!notes.is_empty());
    for note in &notes {
        assert_eq!(note.label, MOCK_LABEL);
        assert_ne!(note.name, SECRET);
        assert_ne!(note.action, SECRET);
    }

    let blob = note_blob(&path);
    assert!(
        !blob.contains(SECRET),
        "access notes stored the secret value"
    );
    let columns = note_columns(&path);
    assert!(!columns.iter().any(|name| name == "value"));
    assert_eq!(stored_value(&path), SECRET);
}

/// The OS keychain backend is not linked and refuses every call.
#[test]
fn os_keychain_backend_is_not_linked_and_refuses_every_call() {
    assert!(!keychain_is_linked());
    let opened = KeychainVault::open();
    let message = opened.unwrap_err().to_string();
    assert_eq!(message, KEYCHAIN_UNAVAILABLE);
    assert!(!message.contains(SECRET));
    assert!(!message.contains(MOCK_LABEL));
}

/// Given a lookup, when it is recorded, then the note names the action and is not an event.
#[test]
fn given_a_lookup_when_recorded_then_the_note_names_the_action_and_is_not_an_event() {
    let (path, vault) = open_mock("notes");
    let scope = scope("local", "card-1");
    vault.put(&scope, "API_TOKEN", SECRET).expect("put");
    assert!(vault.lookup(&scope, "API_TOKEN").expect("hit").is_some());
    assert!(vault.lookup(&scope, "OTHER_TOKEN").expect("miss").is_none());

    let notes = vault.access_notes(&scope).expect("notes");
    let actions: Vec<&str> = notes.iter().map(|note| note.action.as_str()).collect();
    assert_eq!(actions, vec!["put", "lookup", "denied"]);
    assert!(notes.iter().all(|note| note.label == MOCK_LABEL));

    let info = inspect_mock_file(&path).expect("inspect");
    assert!(!info.tables.iter().any(|name| name == "events"));
}

/// Given a secret value contains a newline or NUL or is empty, when put runs, then it is rejected.
#[test]
fn given_a_secret_value_contains_a_newline_or_nul_or_is_empty_when_put_runs_then_it_is_rejected() {
    let (path, vault) = open_mock("reject-value");
    let scope = scope("local", "card-1");
    for value in ["", "line\nbreak", "nul\0byte"] {
        let err = vault.put(&scope, "API_TOKEN", value).unwrap_err();
        if !value.is_empty() {
            assert!(
                !err.to_string().contains(value),
                "rejection included the secret value"
            );
        }
    }
    assert!(vault.list_names(&scope).expect("names").is_empty());
    assert_eq!(stored_count(&path), 0);

    let too_long = "a".repeat(4097);
    let err = vault.put(&scope, "API_TOKEN", &too_long).unwrap_err();
    assert!(err.to_string().contains("longer than 4096"));
    assert!(!err.to_string().contains(&too_long));
    assert_eq!(stored_count(&path), 0);
}

/// Given a name is not an uppercase environment name, when put runs, then it is rejected.
#[test]
fn given_a_name_is_not_an_uppercase_environment_name_when_put_runs_then_it_is_rejected() {
    let (_path, vault) = open_mock("reject-name");
    let scope = scope("local", "card-1");
    for name in ["", "api_token", "Api_Token", "API-TOKEN", "1API"] {
        let err = vault.put(&scope, name, SECRET).unwrap_err();
        assert!(!err.to_string().contains(SECRET));
    }
    assert!(vault.list_names(&scope).expect("names").is_empty());
    let bad_scope = vault.put(&SecretScope::new(" ", "card-1"), "API_TOKEN", SECRET);
    assert!(bad_scope.is_err());
}

/// Given two workspaces, when the same name is stored, then lookup stays inside the workspace.
#[test]
fn given_two_workspaces_when_the_same_name_is_stored_then_lookup_stays_inside_the_workspace() {
    let (_path, vault) = open_mock("scope");
    let card_a = scope("local", "card-a");
    let card_b = scope("local", "card-b");
    let other_org = scope("other", "card-a");
    vault.put(&card_a, "API_TOKEN", SECRET).expect("a");
    vault.put(&card_b, "API_TOKEN", NEWER).expect("b");
    vault
        .put(&other_org, "API_TOKEN", "org-b-mock-value")
        .expect("org");

    assert_eq!(
        vault
            .lookup(&card_a, "API_TOKEN")
            .expect("lookup a")
            .expect("a")
            .expose(),
        SECRET
    );
    assert_eq!(
        vault
            .lookup(&card_b, "API_TOKEN")
            .expect("lookup b")
            .expect("b")
            .expose(),
        NEWER
    );
    assert_eq!(
        vault
            .lookup(&other_org, "API_TOKEN")
            .expect("lookup org")
            .expect("org")
            .expose(),
        "org-b-mock-value"
    );
    assert_eq!(
        vault.list_names(&card_a).expect("names"),
        vec!["API_TOKEN".to_owned()]
    );
}

/// Given the same name is put twice, then lookup returns the new value and notes omit both values.
#[test]
fn given_the_same_name_is_put_twice_then_lookup_returns_the_new_value_and_notes_omit_both() {
    let (path, vault) = open_mock("replace");
    let scope = scope("local", "card-1");
    vault.put(&scope, "API_TOKEN", SECRET).expect("first");
    vault.put(&scope, "API_TOKEN", NEWER).expect("second");
    assert_eq!(
        vault
            .lookup(&scope, "API_TOKEN")
            .expect("lookup")
            .expect("value")
            .expose(),
        NEWER
    );
    assert_eq!(stored_value(&path), NEWER);
    let blob = note_blob(&path);
    assert!(!blob.contains(SECRET));
    assert!(!blob.contains(NEWER));
}

/// Given a secret is revoked, when lookup runs, then it is not available to this card.
#[test]
fn given_a_secret_is_revoked_when_lookup_runs_then_it_is_not_available_to_this_card() {
    let (_path, vault) = open_mock("revoke");
    let scope = scope("local", "card-1");
    let other = SecretScope::new("local", "card-2");
    vault.put(&scope, "API_TOKEN", SECRET).expect("put");
    vault.put(&other, "API_TOKEN", NEWER).expect("other");
    vault.revoke(&scope, "API_TOKEN").expect("revoke");
    assert!(vault.lookup(&scope, "API_TOKEN").expect("lookup").is_none());
    assert_eq!(
        vault
            .lookup(&other, "API_TOKEN")
            .expect("other lookup")
            .expect("still there")
            .expose(),
        NEWER
    );
    let missing = vault.revoke(&scope, "API_TOKEN").unwrap_err();
    assert!(missing.to_string().contains("not available"));
    assert!(!missing.to_string().contains(SECRET));
}

/// Scoped source implements SecretSource for manifest names only.
#[test]
fn scoped_source_implements_secret_source_for_manifest_names_only() {
    let (_path, vault) = open_mock("source");
    let scope = scope("local", "card-1");
    vault.put(&scope, "API_TOKEN", SECRET).expect("token");
    vault
        .put(&scope, "OTHER_TOKEN", "other-mock-value")
        .expect("other");

    let source = vault
        .scoped_source(&scope, &["API_TOKEN".to_owned()])
        .expect("source");
    assert_eq!(source.names(), vec!["API_TOKEN"]);
    assert_eq!(
        SecretSource::lookup(&source, "API_TOKEN")
            .expect("lookup")
            .as_deref(),
        Some(SECRET)
    );
    assert_eq!(
        SecretSource::lookup(&source, "OTHER_TOKEN").expect("miss"),
        None
    );
    let debug = format!("{source:?}");
    assert!(debug.contains(MOCK_LABEL));
    assert!(debug.contains("API_TOKEN"));
    assert!(!debug.contains(SECRET));
    assert!(!debug.contains("other-mock-value"));
}

/// Given more than 16 manifest names, when resolve runs, then it is rejected.
#[test]
fn given_more_than_16_manifest_names_when_resolve_runs_then_it_is_rejected() {
    let (_path, vault) = open_mock("cap");
    let scope = scope("local", "card-1");
    let names: Vec<String> = (0..17).map(|n| format!("SECRET_{n}")).collect();
    let err = vault.resolve_manifest(&scope, &names).unwrap_err();
    assert!(err.to_string().contains("secrets exceed 16"));
}

fn open_mock(label: &str) -> (PathBuf, Vault) {
    let dir = temp_dir(label);
    let path = dir.join(VAULT_FILE);
    let vault = Vault::open(&path, flags_from_value(Some("1"))).expect("open");
    assert_eq!(vault.status().label, Some(MOCK_LABEL));
    (path, vault)
}

fn scope(org_id: &str, workspace_id: &str) -> SecretScope {
    SecretScope::new(org_id, workspace_id)
}

fn temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!(
        "jarvis-secrets-{label}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&path).expect("temp dir");
    path
}

fn note_blob(path: &std::path::Path) -> String {
    let conn = rusqlite::Connection::open(path).expect("open");
    let mut stmt = conn
        .prepare(
            "SELECT id, org_id, workspace_id, name, action, label FROM access_notes ORDER BY id",
        )
        .expect("prepare");
    let rows = stmt
        .query_map([], |row| {
            Ok(format!(
                "{} {} {} {} {} {}",
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
            ))
        })
        .expect("query");
    let mut blob = String::new();
    for row in rows {
        blob.push_str(&row.expect("row"));
        blob.push('\n');
    }
    blob
}

fn note_columns(path: &std::path::Path) -> Vec<String> {
    let conn = rusqlite::Connection::open(path).expect("open");
    let stmt = conn.prepare("SELECT * FROM access_notes").expect("prepare");
    stmt.column_names().map(str::to_owned).collect()
}

fn stored_value(path: &std::path::Path) -> String {
    let conn = rusqlite::Connection::open(path).expect("open");
    conn.query_row("SELECT value FROM secrets", [], |row| row.get(0))
        .expect("value")
}

fn stored_count(path: &std::path::Path) -> i64 {
    let conn = rusqlite::Connection::open(path).expect("open");
    conn.query_row("SELECT COUNT(*) FROM secrets", [], |row| row.get(0))
        .expect("count")
}
