//! First enterprise migration.
//!
//! Identity and RBAC tables have the columns the policy reads. The remaining
//! PRD entities are stubs: `org_id` plus a primary key, with no behavior yet.
//! The event log is not created here. It already lives in `jarvis-store` and
//! already carries `org_id`.

/// Migration id stored as SQLite `user_version`.
pub const MIGRATION_ID: i64 = 1;

const IDENTITY_SQL: &str = "
CREATE TABLE IF NOT EXISTS organizations (
    org_id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS users (
    org_id TEXT NOT NULL,
    user_id TEXT NOT NULL,
    display_name TEXT NOT NULL,
    PRIMARY KEY (org_id, user_id),
    FOREIGN KEY (org_id) REFERENCES organizations(org_id)
);

CREATE TABLE IF NOT EXISTS memberships (
    org_id TEXT NOT NULL,
    user_id TEXT NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('owner', 'admin', 'member', 'viewer')),
    PRIMARY KEY (org_id, user_id),
    FOREIGN KEY (org_id, user_id) REFERENCES users(org_id, user_id)
);

CREATE TABLE IF NOT EXISTS agent_grants (
    org_id TEXT NOT NULL,
    agent_id TEXT NOT NULL,
    permissions JSON NOT NULL,
    granted_by TEXT NOT NULL,
    PRIMARY KEY (org_id, agent_id),
    FOREIGN KEY (org_id) REFERENCES organizations(org_id)
);

CREATE TABLE IF NOT EXISTS audit_entries (
    id TEXT PRIMARY KEY NOT NULL,
    org_id TEXT NOT NULL,
    ts_ms INTEGER NOT NULL,
    actor_kind TEXT NOT NULL,
    actor_id TEXT NOT NULL,
    action TEXT NOT NULL,
    body JSON NOT NULL
);
";

/// A project is created explicitly. Stage 1 only addressed projects through
/// the board path. `name` and `created_at_ms` are part of that record.
const PROJECTS_SQL: &str = "
CREATE TABLE IF NOT EXISTS projects (
    org_id TEXT NOT NULL,
    id TEXT NOT NULL,
    name TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL,
    PRIMARY KEY (org_id, id)
);
";

/// PRD entities other than the identity tables and `projects`. `events` is
/// omitted on purpose: `jarvis-store` owns that table.
const STUB_TABLES: &[&str] = &[
    "repositories",
    "repo_dependencies",
    "cards",
    "missions",
    "agents",
    "agent_versions",
    "harnesses",
    "harness_versions",
    "workflows",
    "workflow_versions",
    "runs",
    "terminal_sessions",
    "workspaces",
    "branches",
    "pull_requests",
    "merge_operations",
    "gates",
    "gate_runs",
    "test_cases",
    "lessons",
    "memory_links",
    "artifacts",
    "plugins",
    "secret_refs",
    "eval_sets",
    "experiments",
    "deployments",
];

/// Full DDL for migration 1. Safe to run more than once.
pub fn migration_sql() -> String {
    let mut sql = String::from(IDENTITY_SQL);
    sql.push_str(PROJECTS_SQL);
    for table in STUB_TABLES {
        debug_assert!(table
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte == b'_'));
        sql.push_str(&format!(
            "CREATE TABLE IF NOT EXISTS {table} (\n    org_id TEXT NOT NULL,\n    id TEXT NOT NULL,\n    PRIMARY KEY (org_id, id)\n);\n"
        ));
    }
    sql
}
