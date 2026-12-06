//! SQLite directory for organisations, memberships, agent grants, and audit rows.
//!
//! [`Directory::authorize`] is the policy. With the flag off it allows only the
//! seeded `local` org and does not read roles. With the flag on it scopes by
//! the actor's org and the role or agent grant. Audit rows are insert-only.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OpenFlags};

use crate::error::RbacError;
use crate::flag::{EnterpriseFlags, DEFAULT_ORG_ID};
use crate::model::{
    effective_agent_permissions, AccessDecision, AccessRequest, Actor, Permission, Role,
};
use crate::schema::{migration_sql, MIGRATION_ID};

const DATABASE_FILE_NAME: &str = "enterprise.sqlite";

static AUDIT_SEQ: AtomicU64 = AtomicU64::new(1);

/// One project row. The board is still a projection of the event log. This
/// record is the explicit project the create-project route stores.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectRecord {
    pub org_id: String,
    pub id: String,
    pub name: String,
    pub created_at_ms: i64,
}

/// One append-only audit row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEntry {
    pub id: String,
    pub org_id: String,
    pub ts_ms: i64,
    pub actor_kind: String,
    pub actor_id: String,
    pub action: String,
    pub body: String,
}

/// Open enterprise database. The same path reopens the same directory.
pub struct Directory {
    conn: Connection,
}

impl Directory {
    /// Open `path`, apply migration 1, and seed the `local` organisation once.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, RbacError> {
        let conn = Connection::open(path)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        apply_pragmas(&conn)?;
        conn.execute_batch(&migration_sql())?;
        ensure_project_columns(&conn)?;
        conn.execute_batch(&format!("PRAGMA user_version = {MIGRATION_ID};"))?;
        let directory = Directory { conn };
        directory.seed_local()?;
        Ok(directory)
    }

    /// File name `jarvisd` uses under its data directory.
    pub fn file_name() -> &'static str {
        DATABASE_FILE_NAME
    }

    pub fn user_version(&self) -> Result<i64, RbacError> {
        let version = self
            .conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))?;
        Ok(version)
    }

    pub fn table_names(&self) -> Result<Vec<String>, RbacError> {
        table_names(&self.conn)
    }

    pub fn org_ids(&self) -> Result<Vec<String>, RbacError> {
        let mut stmt = self
            .conn
            .prepare("SELECT org_id FROM organizations ORDER BY org_id ASC")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut ids = Vec::new();
        for id in rows {
            ids.push(id?);
        }
        Ok(ids)
    }

    /// Insert an organisation. A second insert of the same id is a no-op.
    pub fn create_org(&self, org_id: &str, name: &str) -> Result<(), RbacError> {
        if org_id.is_empty() || name.is_empty() {
            return Err(RbacError::InvalidId);
        }
        let tx = self.conn.unchecked_transaction()?;
        let ts = now_ms();
        let inserted = tx.execute(
            "INSERT INTO organizations (org_id, name, created_at_ms) VALUES (?1, ?2, ?3)
             ON CONFLICT(org_id) DO NOTHING",
            params![org_id, name, ts],
        )?;
        if inserted == 1 {
            insert_audit(
                &tx,
                &AuditEntry {
                    id: audit_id("org_created", org_id),
                    org_id: org_id.to_owned(),
                    ts_ms: ts,
                    actor_kind: "system".to_owned(),
                    actor_id: "migration".to_owned(),
                    action: "org_created".to_owned(),
                    body: serde_json::json!({ "name": name }).to_string(),
                },
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn ensure_user(
        &self,
        org_id: &str,
        user_id: &str,
        display_name: &str,
    ) -> Result<(), RbacError> {
        if user_id.is_empty() || display_name.is_empty() {
            return Err(RbacError::InvalidId);
        }
        self.require_org(org_id)?;
        self.conn.execute(
            "INSERT INTO users (org_id, user_id, display_name) VALUES (?1, ?2, ?3)
             ON CONFLICT(org_id, user_id) DO UPDATE SET display_name = excluded.display_name",
            params![org_id, user_id, display_name],
        )?;
        Ok(())
    }

    /// Set the user's role and append an audit row. The membership row is current
    /// state. The audit row is not updated.
    pub fn set_membership(&self, org_id: &str, user_id: &str, role: Role) -> Result<(), RbacError> {
        self.require_org(org_id)?;
        if !self.user_exists(org_id, user_id)? {
            return Err(RbacError::UnknownUser {
                org_id: org_id.to_owned(),
                user_id: user_id.to_owned(),
            });
        }
        let tx = self.conn.unchecked_transaction()?;
        let ts = now_ms();
        tx.execute(
            "INSERT INTO memberships (org_id, user_id, role) VALUES (?1, ?2, ?3)
             ON CONFLICT(org_id, user_id) DO UPDATE SET role = excluded.role",
            params![org_id, user_id, role.as_str()],
        )?;
        insert_audit(
            &tx,
            &AuditEntry {
                id: audit_id("membership_set", org_id),
                org_id: org_id.to_owned(),
                ts_ms: ts,
                actor_kind: "human".to_owned(),
                actor_id: user_id.to_owned(),
                action: "membership_set".to_owned(),
                body: serde_json::json!({ "role": role.as_str() }).to_string(),
            },
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Store an agent grant from `granted_by`. The grant cannot equal that
    /// human's full permission set and cannot include human-only permissions.
    pub fn set_agent_grant(
        &self,
        org_id: &str,
        agent_id: &str,
        granted_by: &str,
        requested: &[Permission],
    ) -> Result<(), RbacError> {
        if agent_id.is_empty() {
            return Err(RbacError::InvalidId);
        }
        self.require_org(org_id)?;
        let role = self
            .role_of(org_id, granted_by)?
            .ok_or_else(|| RbacError::UnknownUser {
                org_id: org_id.to_owned(),
                user_id: granted_by.to_owned(),
            })?;
        if !role.allows(Permission::AgentGrant) {
            return Err(RbacError::GranterCannotGrant { role });
        }
        let permissions = effective_agent_permissions(role, requested)?;
        let body = serde_json::to_string(&permissions)
            .map_err(|err| RbacError::Sqlite(err.to_string()))?;
        let tx = self.conn.unchecked_transaction()?;
        let ts = now_ms();
        tx.execute(
            "INSERT INTO agent_grants (org_id, agent_id, permissions, granted_by)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(org_id, agent_id) DO UPDATE SET
                permissions = excluded.permissions,
                granted_by = excluded.granted_by",
            params![org_id, agent_id, body, granted_by],
        )?;
        insert_audit(
            &tx,
            &AuditEntry {
                id: audit_id("agent_grant_set", org_id),
                org_id: org_id.to_owned(),
                ts_ms: ts,
                actor_kind: "human".to_owned(),
                actor_id: granted_by.to_owned(),
                action: "agent_grant_set".to_owned(),
                body: serde_json::json!({
                    "agent_id": agent_id,
                    "permissions": permissions,
                })
                .to_string(),
            },
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Insert a project for an organisation that already exists.
    ///
    /// A second insert of the same `(org_id, id)` fails and leaves the stored
    /// name and `created_at_ms` as they were. This does not write the event log.
    pub fn create_project(
        &self,
        org_id: &str,
        id: &str,
        name: &str,
    ) -> Result<ProjectRecord, RbacError> {
        let id = id.trim();
        let name = name.trim();
        if id.is_empty() {
            return Err(RbacError::InvalidProject {
                reason: "project id is empty",
            });
        }
        if !valid_project_id(id) {
            return Err(RbacError::InvalidProject {
                reason: PROJECT_ID_RULE,
            });
        }
        if name.is_empty() {
            return Err(RbacError::InvalidProject {
                reason: "project name is empty",
            });
        }
        if !valid_project_name(name) {
            return Err(RbacError::InvalidProject {
                reason: "project name must be 1-200 characters without control characters",
            });
        }
        self.require_org(org_id)?;
        if self.project(org_id, id)?.is_some() {
            return Err(RbacError::Duplicate { id: id.to_owned() });
        }
        let ts = now_ms();
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO projects (org_id, id, name, created_at_ms) VALUES (?1, ?2, ?3, ?4)",
            params![org_id, id, name, ts],
        )
        .map_err(|err| match map_sql(err) {
            RbacError::Duplicate { .. } => RbacError::Duplicate { id: id.to_owned() },
            other => other,
        })?;
        insert_audit(
            &tx,
            &AuditEntry {
                id: audit_id("project_created", org_id),
                org_id: org_id.to_owned(),
                ts_ms: ts,
                actor_kind: "operator".to_owned(),
                actor_id: "localhost".to_owned(),
                action: "project_created".to_owned(),
                body: serde_json::json!({ "id": id, "name": name }).to_string(),
            },
        )?;
        tx.commit()?;
        Ok(ProjectRecord {
            org_id: org_id.to_owned(),
            id: id.to_owned(),
            name: name.to_owned(),
            created_at_ms: ts,
        })
    }

    /// Projects in `org_id`, ordered by id. The organisation must exist.
    pub fn list_projects(&self, org_id: &str) -> Result<Vec<ProjectRecord>, RbacError> {
        self.require_org(org_id)?;
        let mut stmt = self.conn.prepare(
            "SELECT org_id, id, name, created_at_ms FROM projects
             WHERE org_id = ?1 ORDER BY id ASC",
        )?;
        let rows = stmt.query_map(params![org_id], project_row)?;
        let mut projects = Vec::new();
        for project in rows {
            projects.push(project?);
        }
        Ok(projects)
    }

    /// One project, or `None` when that id has not been created.
    pub fn project(&self, org_id: &str, id: &str) -> Result<Option<ProjectRecord>, RbacError> {
        if org_id.is_empty() || id.is_empty() {
            return Ok(None);
        }
        match self.conn.query_row(
            "SELECT org_id, id, name, created_at_ms FROM projects
             WHERE org_id = ?1 AND id = ?2",
            params![org_id, id],
            project_row,
        ) {
            Ok(record) => Ok(Some(record)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(err) => Err(map_sql(err)),
        }
    }

    /// Insert one audit row. A second insert of the same id fails and the stored
    /// row stays as it was. There is no update or delete method.
    pub fn append_audit(&self, entry: &AuditEntry) -> Result<(), RbacError> {
        if entry.id.is_empty() || entry.org_id.is_empty() {
            return Err(RbacError::InvalidId);
        }
        let tx = self.conn.unchecked_transaction()?;
        insert_audit(&tx, entry)?;
        tx.commit()?;
        Ok(())
    }

    pub fn audit_entries(&self, org_id: &str) -> Result<Vec<AuditEntry>, RbacError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, org_id, ts_ms, actor_kind, actor_id, action, body
             FROM audit_entries WHERE org_id = ?1 ORDER BY ts_ms ASC, id ASC",
        )?;
        let rows = stmt.query_map(params![org_id], |row| {
            Ok(AuditEntry {
                id: row.get(0)?,
                org_id: row.get(1)?,
                ts_ms: row.get(2)?,
                actor_kind: row.get(3)?,
                actor_id: row.get(4)?,
                action: row.get(5)?,
                body: row.get(6)?,
            })
        })?;
        let mut entries = Vec::new();
        for entry in rows {
            entries.push(entry?);
        }
        Ok(entries)
    }

    /// Decide access.
    ///
    /// Flag off: the actor and the resource must both be the `local` org, and
    /// the answer is allow. Any other org is not found. Roles are not read.
    /// Flag on: a different org, a missing org, or an unknown principal is not
    /// found. A known principal who lacks the permission is forbidden. The
    /// local-operator actor is not found, because the bypass exists only for
    /// the single-org release.
    pub fn authorize(
        &self,
        flags: EnterpriseFlags,
        request: &AccessRequest,
    ) -> Result<AccessDecision, RbacError> {
        if !flags.multi_org_rbac {
            if request.resource_org_id != DEFAULT_ORG_ID || request.actor.org_id() != DEFAULT_ORG_ID
            {
                return Ok(AccessDecision::NotFound);
            }
            return Ok(AccessDecision::Allow);
        }
        if request.actor.org_id() != request.resource_org_id {
            return Ok(AccessDecision::NotFound);
        }
        let org_id = request.resource_org_id.as_str();
        if !self.org_exists(org_id)? {
            return Ok(AccessDecision::NotFound);
        }
        match &request.actor {
            Actor::LocalOperator => Ok(AccessDecision::NotFound),
            Actor::Human { user_id, .. } => match self.role_of(org_id, user_id)? {
                None => Ok(AccessDecision::NotFound),
                Some(role) if role.allows(request.permission) => Ok(AccessDecision::Allow),
                Some(_) => Ok(AccessDecision::Forbidden),
            },
            Actor::Agent { agent_id, .. } => match self.agent_permissions(org_id, agent_id)? {
                None => Ok(AccessDecision::NotFound),
                Some(permissions) if permissions.contains(&request.permission) => {
                    Ok(AccessDecision::Allow)
                }
                Some(_) => Ok(AccessDecision::Forbidden),
            },
        }
    }

    fn seed_local(&self) -> Result<(), RbacError> {
        self.create_org(DEFAULT_ORG_ID, "Local")
    }

    fn require_org(&self, org_id: &str) -> Result<(), RbacError> {
        if self.org_exists(org_id)? {
            Ok(())
        } else {
            Err(RbacError::UnknownOrg {
                org_id: org_id.to_owned(),
            })
        }
    }

    fn org_exists(&self, org_id: &str) -> Result<bool, RbacError> {
        let mut stmt = self
            .conn
            .prepare("SELECT 1 FROM organizations WHERE org_id = ?1")?;
        let mut rows = stmt.query(params![org_id])?;
        Ok(rows.next()?.is_some())
    }

    fn user_exists(&self, org_id: &str, user_id: &str) -> Result<bool, RbacError> {
        let mut stmt = self
            .conn
            .prepare("SELECT 1 FROM users WHERE org_id = ?1 AND user_id = ?2")?;
        let mut rows = stmt.query(params![org_id, user_id])?;
        Ok(rows.next()?.is_some())
    }

    fn role_of(&self, org_id: &str, user_id: &str) -> Result<Option<Role>, RbacError> {
        match self.conn.query_row(
            "SELECT role FROM memberships WHERE org_id = ?1 AND user_id = ?2",
            params![org_id, user_id],
            |row| row.get::<_, String>(0),
        ) {
            Ok(value) => Role::parse(&value)
                .map(Some)
                .ok_or(RbacError::InvalidRole(value)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(err) => Err(map_sql(err)),
        }
    }

    fn agent_permissions(
        &self,
        org_id: &str,
        agent_id: &str,
    ) -> Result<Option<Vec<Permission>>, RbacError> {
        match self.conn.query_row(
            "SELECT permissions FROM agent_grants WHERE org_id = ?1 AND agent_id = ?2",
            params![org_id, agent_id],
            |row| row.get::<_, String>(0),
        ) {
            Ok(value) => {
                let permissions = serde_json::from_str(&value)
                    .map_err(|err| RbacError::Sqlite(err.to_string()))?;
                Ok(Some(permissions))
            }
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(err) => Err(map_sql(err)),
        }
    }
}

/// Table names in an existing database file. Does not create tables.
pub fn list_tables(path: impl AsRef<Path>) -> Result<Vec<String>, RbacError> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    table_names(&conn)
}

fn table_names(conn: &Connection) -> Result<Vec<String>, RbacError> {
    let mut stmt = conn.prepare(
        "SELECT name FROM sqlite_master
         WHERE type = 'table' AND name NOT LIKE 'sqlite_%'
         ORDER BY name ASC",
    )?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
    let mut names = Vec::new();
    for name in rows {
        names.push(name?);
    }
    Ok(names)
}

fn insert_audit(conn: &Connection, entry: &AuditEntry) -> Result<(), RbacError> {
    conn.execute(
        "INSERT INTO audit_entries (id, org_id, ts_ms, actor_kind, actor_id, action, body)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            entry.id,
            entry.org_id,
            entry.ts_ms,
            entry.actor_kind,
            entry.actor_id,
            entry.action,
            entry.body,
        ],
    )
    .map_err(|err| match map_sql(err) {
        RbacError::Duplicate { .. } => RbacError::Duplicate {
            id: entry.id.clone(),
        },
        other => other,
    })?;
    Ok(())
}

fn apply_pragmas(conn: &Connection) -> Result<(), RbacError> {
    conn.execute("PRAGMA foreign_keys = ON", [])?;
    for sql in ["PRAGMA journal_mode = WAL", "PRAGMA synchronous = FULL"] {
        let mut stmt = conn.prepare(sql)?;
        let mut rows = stmt.query([])?;
        while rows.next()?.is_some() {}
    }
    Ok(())
}

fn now_ms() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(duration) => i64::try_from(duration.as_millis()).unwrap_or(i64::MAX),
        Err(_) => 0,
    }
}

fn audit_id(action: &str, org_id: &str) -> String {
    let n = AUDIT_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{action}:{org_id}:{n}")
}

fn map_sql(err: rusqlite::Error) -> RbacError {
    match &err {
        rusqlite::Error::SqliteFailure(code, Some(message))
            if code.code == rusqlite::ErrorCode::ConstraintViolation
                && message.contains("UNIQUE") =>
        {
            RbacError::Duplicate {
                id: message.clone(),
            }
        }
        _ => RbacError::Sqlite(err.to_string()),
    }
}

impl From<rusqlite::Error> for RbacError {
    fn from(err: rusqlite::Error) -> Self {
        map_sql(err)
    }
}

const PROJECT_ID_RULE: &str = "project id must be 1-64 letters, digits, hyphens, or underscores and start with a letter or digit";

/// Stage 1 created `projects` with only `org_id` and `id`. Add the columns the
/// create-project route reads. A database opened with the current migration
/// already has them, so the alters are skipped.
fn ensure_project_columns(conn: &Connection) -> Result<(), RbacError> {
    let columns = column_names(conn, "projects")?;
    if !columns.iter().any(|name| name == "name") {
        conn.execute(
            "ALTER TABLE projects ADD COLUMN name TEXT NOT NULL DEFAULT ''",
            [],
        )?;
    }
    if !columns.iter().any(|name| name == "created_at_ms") {
        conn.execute(
            "ALTER TABLE projects ADD COLUMN created_at_ms INTEGER NOT NULL DEFAULT 0",
            [],
        )?;
    }
    Ok(())
}

fn column_names(conn: &Connection, table: &str) -> Result<Vec<String>, RbacError> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(1))?;
    let mut names = Vec::new();
    for name in rows {
        names.push(name?);
    }
    Ok(names)
}

fn project_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ProjectRecord> {
    Ok(ProjectRecord {
        org_id: row.get(0)?,
        id: row.get(1)?,
        name: row.get(2)?,
        created_at_ms: row.get(3)?,
    })
}

fn valid_project_id(id: &str) -> bool {
    let mut chars = id.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_alphanumeric() {
        return false;
    }
    let mut len = 1usize;
    for ch in chars {
        if !(ch.is_ascii_alphanumeric() || ch == '-' || ch == '_') {
            return false;
        }
        len += 1;
        if len > 64 {
            return false;
        }
    }
    true
}

fn valid_project_name(name: &str) -> bool {
    let count = name.chars().count();
    (1..=200).contains(&count) && name.chars().all(|ch| !ch.is_control())
}
