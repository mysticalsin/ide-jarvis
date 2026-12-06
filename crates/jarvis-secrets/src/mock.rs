//! MOCK vault file.
//!
//! The SQLite file is labeled `MOCK` in its `meta` table. Secret values live
//! in `secrets`. `access_notes` has no value column. There is no `events` table.
//! Opening with the flag off does not create the file.

use std::fs;
use std::path::Path;
use std::time::Duration;

use rusqlite::{params, Connection, OptionalExtension, Transaction};

use crate::error::VaultError;
use crate::flag::VaultFlags;
use crate::model::{
    require_scope, validate_secret_name, validate_secret_value, value_from_store_not_environment,
    AccessNote, ResolvedSecret, SecretRef, SecretScope, SecretValue, VaultStatus,
    MAX_MANIFEST_SECRETS, MOCK_LABEL,
};
use crate::source::ScopedVaultSource;

/// File name inside the daemon data directory.
pub const VAULT_FILE: &str = "secrets-vault.sqlite";

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY NOT NULL,
    value TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS secrets (
    org_id TEXT NOT NULL,
    workspace_id TEXT NOT NULL,
    name TEXT NOT NULL,
    value TEXT NOT NULL,
    PRIMARY KEY (org_id, workspace_id, name)
);
CREATE TABLE IF NOT EXISTS access_notes (
    id INTEGER PRIMARY KEY NOT NULL,
    org_id TEXT NOT NULL,
    workspace_id TEXT NOT NULL,
    name TEXT NOT NULL,
    action TEXT NOT NULL,
    label TEXT NOT NULL
);
";

/// What a caller can learn about a MOCK file without reading a secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MockFileInfo {
    pub label: String,
    pub backend: String,
    pub keychain_linked: bool,
    pub tables: Vec<String>,
}

/// Disabled handle, or the MOCK store. The keychain is not a variant.
#[derive(Debug)]
pub enum Vault {
    Disabled,
    Mock(MockStore),
}

/// Open SQLite file for the MOCK backend. Debug output does not read values.
pub struct MockStore {
    conn: Connection,
}

impl std::fmt::Debug for MockStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MockStore")
            .field("label", &MOCK_LABEL)
            .field("backend", &"mock")
            .finish()
    }
}

impl Vault {
    /// Open `path` when `flags` is on. When the flag is off, return
    /// [`Vault::Disabled`] and do not create `path`.
    pub fn open(path: &Path, flags: VaultFlags) -> Result<Self, VaultError> {
        if !flags.enabled {
            return Ok(Self::Disabled);
        }
        Ok(Self::Mock(MockStore::open(path)?))
    }

    #[must_use]
    pub fn status(&self) -> VaultStatus {
        match self {
            Self::Disabled => VaultStatus::disabled(),
            Self::Mock(_) => VaultStatus::mock(),
        }
    }

    pub fn put(
        &self,
        scope: &SecretScope,
        name: &str,
        value: &str,
    ) -> Result<SecretRef, VaultError> {
        let store = self.mock()?;
        require_scope(scope)?;
        validate_secret_name(name)?;
        validate_secret_value(name, value)?;
        store.put(scope, name, value)?;
        Ok(SecretRef {
            org_id: scope.org_id.clone(),
            workspace_id: scope.workspace_id.clone(),
            name: name.to_owned(),
            label: MOCK_LABEL.to_owned(),
            mock: true,
        })
    }

    pub fn lookup(
        &self,
        scope: &SecretScope,
        name: &str,
    ) -> Result<Option<SecretValue>, VaultError> {
        let store = self.mock()?;
        require_scope(scope)?;
        validate_secret_name(name)?;
        Ok(store.lookup(scope, name)?.map(SecretValue::new))
    }

    /// Names stored for `scope`, in order. Values stay in the file.
    pub fn list_names(&self, scope: &SecretScope) -> Result<Vec<String>, VaultError> {
        let store = self.mock()?;
        require_scope(scope)?;
        store.list_names(scope)
    }

    /// Replace is not required. Revoke removes the name for this scope only.
    pub fn revoke(&self, scope: &SecretScope, name: &str) -> Result<(), VaultError> {
        let store = self.mock()?;
        require_scope(scope)?;
        validate_secret_name(name)?;
        store.revoke(scope, name)
    }

    /// FR-7.5. Returns only `names`, in that order, from this scope.
    ///
    /// A missing name fails the whole call, so a card does not start with a
    /// partial set. `process_environment` is ignored: see
    /// [`value_from_store_not_environment`].
    pub fn resolve_manifest(
        &self,
        scope: &SecretScope,
        names: &[String],
    ) -> Result<Vec<ResolvedSecret>, VaultError> {
        let store = self.mock()?;
        require_scope(scope)?;
        if names.len() > MAX_MANIFEST_SECRETS {
            return Err(VaultError::invalid("secrets exceed 16"));
        }
        let mut seen = Vec::new();
        for name in names {
            validate_secret_name(name)?;
            if seen.iter().any(|existing: &String| existing == name) {
                return Err(VaultError::invalid(format!(
                    "secret `{name}` is listed more than once"
                )));
            }
            seen.push(name.clone());
        }
        store.resolve(scope, names)
    }

    /// [`SecretSource`](jarvis_workspace::SecretSource) holding only the resolved names.
    pub fn scoped_source(
        &self,
        scope: &SecretScope,
        names: &[String],
    ) -> Result<ScopedVaultSource, VaultError> {
        let resolved = self.resolve_manifest(scope, names)?;
        Ok(ScopedVaultSource::from_resolved(resolved))
    }

    /// Notes for this scope. Each note's label is [`MOCK_LABEL`].
    pub fn access_notes(&self, scope: &SecretScope) -> Result<Vec<AccessNote>, VaultError> {
        let store = self.mock()?;
        require_scope(scope)?;
        store.access_notes(scope)
    }

    fn mock(&self) -> Result<&MockStore, VaultError> {
        match self {
            Self::Disabled => Err(VaultError::Disabled),
            Self::Mock(store) => Ok(store),
        }
    }
}

impl MockStore {
    fn open(path: &Path) -> Result<Self, VaultError> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|source| VaultError::io(parent, source))?;
            }
        }
        let conn = Connection::open(path)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        apply_pragmas(&conn)?;
        conn.execute_batch(SCHEMA)?;
        ensure_meta(&conn)?;
        Ok(Self { conn })
    }

    fn put(&self, scope: &SecretScope, name: &str, value: &str) -> Result<(), VaultError> {
        with_tx(&self.conn, |tx| {
            tx.execute(
                "INSERT INTO secrets (org_id, workspace_id, name, value) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(org_id, workspace_id, name) DO UPDATE SET value = excluded.value",
                params![scope.org_id, scope.workspace_id, name, value],
            )?;
            insert_note(tx, scope, name, "put")?;
            Ok(())
        })
    }

    fn lookup(&self, scope: &SecretScope, name: &str) -> Result<Option<String>, VaultError> {
        with_tx(&self.conn, |tx| {
            let stored = fetch(tx, scope, name)?;
            let action = if stored.is_some() { "lookup" } else { "denied" };
            insert_note(tx, scope, name, action)?;
            Ok(value_from_store_not_environment(stored, None))
        })
    }

    fn list_names(&self, scope: &SecretScope) -> Result<Vec<String>, VaultError> {
        with_tx(&self.conn, |tx| {
            let mut stmt = tx.prepare(
                "SELECT name FROM secrets WHERE org_id = ?1 AND workspace_id = ?2 ORDER BY name",
            )?;
            let rows =
                stmt.query_map(params![scope.org_id, scope.workspace_id], |row| row.get(0))?;
            let mut names = Vec::new();
            for name in rows {
                names.push(name?);
            }
            drop(stmt);
            insert_note(tx, scope, "*", "list")?;
            Ok(names)
        })
    }

    fn revoke(&self, scope: &SecretScope, name: &str) -> Result<(), VaultError> {
        with_tx(&self.conn, |tx| {
            let stored = fetch(tx, scope, name)?;
            if stored.is_none() {
                insert_note(tx, scope, name, "denied")?;
                return Err(VaultError::NotAvailable {
                    name: name.to_owned(),
                });
            }
            tx.execute(
                "DELETE FROM secrets WHERE org_id = ?1 AND workspace_id = ?2 AND name = ?3",
                params![scope.org_id, scope.workspace_id, name],
            )?;
            insert_note(tx, scope, name, "revoke")?;
            Ok(())
        })
    }

    fn resolve(
        &self,
        scope: &SecretScope,
        names: &[String],
    ) -> Result<Vec<ResolvedSecret>, VaultError> {
        with_tx(&self.conn, |tx| {
            if names.is_empty() {
                insert_note(tx, scope, "*", "resolve")?;
                return Ok(Vec::new());
            }
            let mut stored = Vec::with_capacity(names.len());
            let mut missing = Vec::new();
            for name in names {
                match fetch(tx, scope, name)? {
                    Some(value) => stored.push((name.clone(), value)),
                    None => missing.push(name.clone()),
                }
            }
            if !missing.is_empty() {
                for name in &missing {
                    insert_note(tx, scope, name, "denied")?;
                }
                return Err(VaultError::NotAvailable {
                    name: missing[0].clone(),
                });
            }
            let mut resolved = Vec::with_capacity(stored.len());
            for (name, value) in stored {
                let Some(value) = value_from_store_not_environment(Some(value), None) else {
                    return Err(VaultError::NotAvailable { name });
                };
                insert_note(tx, scope, &name, "resolve")?;
                resolved.push(ResolvedSecret {
                    name,
                    value: SecretValue::new(value),
                });
            }
            Ok(resolved)
        })
    }

    fn access_notes(&self, scope: &SecretScope) -> Result<Vec<AccessNote>, VaultError> {
        let mut stmt = self.conn.prepare(
            "SELECT org_id, workspace_id, name, action, label
             FROM access_notes
             WHERE org_id = ?1 AND workspace_id = ?2
             ORDER BY id",
        )?;
        let rows = stmt.query_map(params![scope.org_id, scope.workspace_id], |row| {
            Ok(AccessNote {
                org_id: row.get(0)?,
                workspace_id: row.get(1)?,
                name: row.get(2)?,
                action: row.get(3)?,
                label: row.get(4)?,
            })
        })?;
        let mut notes = Vec::new();
        for note in rows {
            notes.push(note?);
        }
        Ok(notes)
    }
}

/// Read the MOCK label and table list. Does not select `secrets.value`.
pub fn inspect_mock_file(path: &Path) -> Result<MockFileInfo, VaultError> {
    if !path.is_file() {
        return Err(VaultError::invalid("vault file is absent"));
    }
    let conn = Connection::open(path)?;
    let label = meta(&conn, "label")?;
    let backend = meta(&conn, "backend")?;
    let linked = meta(&conn, "keychain_linked")?;
    let mut stmt = conn.prepare(
        "SELECT name FROM sqlite_master
         WHERE type = 'table' AND name NOT LIKE 'sqlite_%'
         ORDER BY name",
    )?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
    let mut tables = Vec::new();
    for name in rows {
        tables.push(name?);
    }
    Ok(MockFileInfo {
        label,
        backend,
        keychain_linked: linked == "true",
        tables,
    })
}

fn meta(conn: &Connection, key: &str) -> Result<String, VaultError> {
    conn.query_row(
        "SELECT value FROM meta WHERE key = ?1",
        params![key],
        |row| row.get(0),
    )
    .map_err(|_| VaultError::invalid("vault file is not labeled MOCK"))
}

fn ensure_meta(conn: &Connection) -> Result<(), VaultError> {
    let tx = conn.unchecked_transaction()?;
    let label: Option<String> = tx
        .query_row("SELECT value FROM meta WHERE key = 'label'", [], |row| {
            row.get(0)
        })
        .optional()?;
    match label.as_deref() {
        None => {
            tx.execute(
                "INSERT INTO meta (key, value) VALUES ('label', ?1)",
                params![MOCK_LABEL],
            )?;
            tx.execute(
                "INSERT INTO meta (key, value) VALUES ('backend', 'mock')",
                [],
            )?;
            tx.execute(
                "INSERT INTO meta (key, value) VALUES ('keychain_linked', 'false')",
                [],
            )?;
        }
        Some(MOCK_LABEL) => {
            let backend: String =
                tx.query_row("SELECT value FROM meta WHERE key = 'backend'", [], |row| {
                    row.get(0)
                })?;
            let linked: String = tx.query_row(
                "SELECT value FROM meta WHERE key = 'keychain_linked'",
                [],
                |row| row.get(0),
            )?;
            if backend != "mock" || linked != "false" {
                return Err(VaultError::invalid("vault file is not a MOCK store"));
            }
        }
        Some(_) => return Err(VaultError::invalid("vault file is not labeled MOCK")),
    }
    tx.commit()?;
    Ok(())
}

fn fetch(conn: &Connection, scope: &SecretScope, name: &str) -> Result<Option<String>, VaultError> {
    let value = conn
        .query_row(
            "SELECT value FROM secrets WHERE org_id = ?1 AND workspace_id = ?2 AND name = ?3",
            params![scope.org_id, scope.workspace_id, name],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    Ok(value)
}

fn insert_note(
    conn: &Connection,
    scope: &SecretScope,
    name: &str,
    action: &str,
) -> Result<(), VaultError> {
    let id: i64 = conn.query_row(
        "SELECT COALESCE(MAX(id), 0) + 1 FROM access_notes",
        [],
        |row| row.get(0),
    )?;
    conn.execute(
        "INSERT INTO access_notes (id, org_id, workspace_id, name, action, label)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            id,
            scope.org_id,
            scope.workspace_id,
            name,
            action,
            MOCK_LABEL
        ],
    )?;
    Ok(())
}

fn with_tx<T>(
    conn: &Connection,
    body: impl FnOnce(&Transaction<'_>) -> Result<T, VaultError>,
) -> Result<T, VaultError> {
    let tx = conn.unchecked_transaction()?;
    let value = body(&tx)?;
    tx.commit()?;
    Ok(value)
}

fn apply_pragmas(conn: &Connection) -> Result<(), VaultError> {
    for sql in [
        "PRAGMA foreign_keys = ON",
        "PRAGMA journal_mode = WAL",
        "PRAGMA synchronous = FULL",
    ] {
        let mut stmt = conn.prepare(sql)?;
        let mut rows = stmt.query([])?;
        while rows.next()?.is_some() {}
    }
    Ok(())
}
