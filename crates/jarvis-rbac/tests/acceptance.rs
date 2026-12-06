//! Acceptance tests for the E9 multi-org and RBAC data-model stub.
//!
//! Each test name states its criterion. The flag defaults off. The SQLite file
//! is a real database, not a stand-in.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use jarvis_rbac::{
    agent_may_hold, effective_agent_permissions, flags_from_value, list_tables, AccessDecision,
    AccessRequest, Actor, AuditEntry, Directory, EnterpriseFlags, Permission, RbacError, Role,
    DEFAULT_ORG_ID, ENTERPRISE_RBAC_ENV, MIGRATION_ID,
};

const EXPECTED_TABLES: &[&str] = &[
    "agent_grants",
    "agent_versions",
    "agents",
    "artifacts",
    "audit_entries",
    "branches",
    "cards",
    "deployments",
    "eval_sets",
    "experiments",
    "gate_runs",
    "gates",
    "harness_versions",
    "harnesses",
    "lessons",
    "memberships",
    "memory_links",
    "merge_operations",
    "missions",
    "organizations",
    "plugins",
    "projects",
    "pull_requests",
    "repo_dependencies",
    "repositories",
    "runs",
    "secret_refs",
    "terminal_sessions",
    "test_cases",
    "users",
    "workflow_versions",
    "workflows",
    "workspaces",
];

/// The first release feature flag defaults to single-org.
#[test]
fn first_release_feature_flag_defaults_to_single_org() {
    assert_eq!(ENTERPRISE_RBAC_ENV, "JARVIS_ENTERPRISE_RBAC");
    assert_eq!(DEFAULT_ORG_ID, "local");

    let off = EnterpriseFlags::default();
    assert!(!off.multi_org_rbac);
    assert_eq!(off.mode(), "single-org");

    assert!(!flags_from_value(None).multi_org_rbac);
    assert!(!flags_from_value(Some("")).multi_org_rbac);
    assert!(!flags_from_value(Some("0")).multi_org_rbac);
    assert!(!flags_from_value(Some("true")).multi_org_rbac);
    assert!(!flags_from_value(Some("off")).multi_org_rbac);

    let on = flags_from_value(Some(" 1 "));
    assert!(on.multi_org_rbac);
    assert_eq!(on.mode(), "multi-org");

    assert!(
        !EnterpriseFlags::from_env().multi_org_rbac,
        "{ENTERPRISE_RBAC_ENV} is set, so this process is not the single-org release"
    );
}

/// Every table in the first migration carries org_id. The event log is not copied here.
#[test]
fn every_table_in_the_first_migration_carries_org_id() {
    let (tmp, dir) = open_dir("schema");
    assert_eq!(dir.user_version().expect("user_version"), MIGRATION_ID);

    let actual = dir.table_names().expect("tables");
    assert_eq!(actual, expected_tables());
    assert!(
        !actual.iter().any(|name| name == "events"),
        "enterprise migration must not open a second event log"
    );

    let sql = jarvis_rbac::migration_sql().to_ascii_lowercase();
    assert!(!sql.contains("create table if not exists events"));

    let conn = rusqlite::Connection::open(tmp.path.join("enterprise.sqlite")).expect("inspect");
    for table in &actual {
        let columns = table_columns(&conn, table);
        let org = columns
            .iter()
            .find(|column| column.name == "org_id")
            .unwrap_or_else(|| panic!("{table} has no org_id column: {columns:?}"));
        assert!(
            org.notnull,
            "{table}.org_id must be NOT NULL, got {columns:?}"
        );
        assert_eq!(org.declared_type.to_ascii_uppercase(), "TEXT");
    }
}

/// Given the flag is off, when the default org is requested, then access is allowed.
#[test]
fn given_the_flag_is_off_when_the_default_org_is_requested_then_access_is_allowed() {
    let (_tmp, dir) = open_dir("allow-local");
    let decision = dir
        .authorize(EnterpriseFlags::default(), &local_request(Permission::Read))
        .expect("authorize");
    assert_eq!(decision, AccessDecision::Allow);
    assert_eq!(decision.http_status(), 200);

    let human = dir
        .authorize(
            EnterpriseFlags::default(),
            &AccessRequest {
                actor: Actor::Human {
                    org_id: DEFAULT_ORG_ID.to_owned(),
                    user_id: "operator".to_owned(),
                },
                resource_org_id: DEFAULT_ORG_ID.to_owned(),
                permission: Permission::MergeApprove,
            },
        )
        .expect("authorize human");
    assert_eq!(
        human,
        AccessDecision::Allow,
        "single-org release does not apply role checks"
    );
}

/// Given the flag is off, when another org is requested, then the result is not found.
#[test]
fn given_the_flag_is_off_when_another_org_is_requested_then_the_result_is_not_found() {
    let (_tmp, dir) = open_dir("hide-other");
    dir.create_org("acme", "Acme").expect("store acme");

    let decision = dir
        .authorize(
            EnterpriseFlags::default(),
            &AccessRequest {
                actor: Actor::LocalOperator,
                resource_org_id: "acme".to_owned(),
                permission: Permission::Read,
            },
        )
        .expect("authorize");
    assert_eq!(decision, AccessDecision::NotFound);
    assert_eq!(decision.http_status(), 404);

    let outsider = dir
        .authorize(
            EnterpriseFlags::default(),
            &AccessRequest {
                actor: Actor::Human {
                    org_id: "acme".to_owned(),
                    user_id: "ada".to_owned(),
                },
                resource_org_id: DEFAULT_ORG_ID.to_owned(),
                permission: Permission::Read,
            },
        )
        .expect("authorize outsider");
    assert_eq!(outsider, AccessDecision::NotFound);
}

/// Multi-tenancy rows can exist while the flag-off release stays single-org.
#[test]
fn multi_tenancy_rows_can_exist_while_the_flag_off_release_stays_single_org() {
    let (_tmp, dir) = open_dir("rows");
    dir.create_org("acme", "Acme").expect("create acme");
    let orgs = dir.org_ids().expect("orgs");
    assert!(orgs.contains(&DEFAULT_ORG_ID.to_owned()));
    assert!(orgs.contains(&"acme".to_owned()));

    let hidden = dir
        .authorize(
            EnterpriseFlags::default(),
            &AccessRequest {
                actor: Actor::LocalOperator,
                resource_org_id: "acme".to_owned(),
                permission: Permission::Read,
            },
        )
        .expect("authorize");
    assert_eq!(hidden, AccessDecision::NotFound);
}

/// Given an organisation-B record is requested by an organisation-A user, when the flag is on, then the result is not found.
#[test]
fn given_an_organisation_b_record_is_requested_by_an_organisation_a_user_when_the_flag_is_on_then_the_result_is_not_found(
) {
    let (_tmp, dir) = open_dir("cross-org");
    dir.create_org("org-a", "A").expect("org a");
    dir.create_org("org-b", "B").expect("org b");
    dir.ensure_user("org-a", "ada", "Ada").expect("user a");
    dir.set_membership("org-a", "ada", Role::Owner)
        .expect("role a");
    dir.ensure_user("org-b", "ada", "Ada").expect("user b");
    dir.set_membership("org-b", "ada", Role::Owner)
        .expect("role b exists, so the record is real");

    let cross = dir
        .authorize(
            flag_on(),
            &AccessRequest {
                actor: Actor::Human {
                    org_id: "org-a".to_owned(),
                    user_id: "ada".to_owned(),
                },
                resource_org_id: "org-b".to_owned(),
                permission: Permission::Read,
            },
        )
        .expect("authorize cross");
    assert_eq!(cross, AccessDecision::NotFound);
    assert_eq!(cross.http_status(), 404);

    let same = dir
        .authorize(
            flag_on(),
            &AccessRequest {
                actor: Actor::Human {
                    org_id: "org-a".to_owned(),
                    user_id: "ada".to_owned(),
                },
                resource_org_id: "org-a".to_owned(),
                permission: Permission::Read,
            },
        )
        .expect("authorize same");
    assert_eq!(same, AccessDecision::Allow);
}

/// Roles are owner, admin, member, and viewer.
#[test]
fn roles_are_owner_admin_member_and_viewer() {
    assert!(Role::Owner.allows(Permission::OrgManage));
    assert!(!Role::Admin.allows(Permission::OrgManage));
    assert!(Role::Admin.allows(Permission::MemberManage));
    assert!(Role::Admin.allows(Permission::MergeApprove));
    assert!(!Role::Member.allows(Permission::MemberManage));
    assert!(!Role::Member.allows(Permission::MergeApprove));
    assert!(Role::Member.allows(Permission::ProjectWrite));
    assert!(!Role::Viewer.allows(Permission::ProjectWrite));
    assert!(Role::Viewer.allows(Permission::Read));

    for role in [Role::Owner, Role::Admin, Role::Member, Role::Viewer] {
        assert_eq!(Role::parse(role.as_str()), Some(role));
        assert!(!role.permissions().is_empty());
    }
    assert_eq!(Role::parse("root"), None);
}

/// Given a viewer in the same org, when they request merge approval, then the result is forbidden.
#[test]
fn given_a_viewer_in_the_same_org_when_they_request_merge_approve_then_the_result_is_forbidden() {
    let (_tmp, dir) = open_dir("viewer");
    dir.ensure_user(DEFAULT_ORG_ID, "vera", "Vera")
        .expect("user");
    dir.set_membership(DEFAULT_ORG_ID, "vera", Role::Viewer)
        .expect("viewer");

    let decision = dir
        .authorize(
            flag_on(),
            &AccessRequest {
                actor: Actor::Human {
                    org_id: DEFAULT_ORG_ID.to_owned(),
                    user_id: "vera".to_owned(),
                },
                resource_org_id: DEFAULT_ORG_ID.to_owned(),
                permission: Permission::MergeApprove,
            },
        )
        .expect("authorize");
    assert_eq!(decision, AccessDecision::Forbidden);
    assert_eq!(decision.http_status(), 403);

    let read = dir
        .authorize(
            flag_on(),
            &AccessRequest {
                actor: Actor::Human {
                    org_id: DEFAULT_ORG_ID.to_owned(),
                    user_id: "vera".to_owned(),
                },
                resource_org_id: DEFAULT_ORG_ID.to_owned(),
                permission: Permission::Read,
            },
        )
        .expect("read");
    assert_eq!(read, AccessDecision::Allow);
}

/// Agents never inherit the human's full permissions.
#[test]
fn agents_never_inherit_the_humans_full_permissions() {
    for role in [Role::Owner, Role::Admin, Role::Member, Role::Viewer] {
        let err = effective_agent_permissions(role, role.permissions())
            .expect_err("full human set must be refused");
        assert_eq!(err, RbacError::AgentInheritsHuman { role });
    }

    let (_tmp, dir) = open_dir("inherit");
    dir.ensure_user(DEFAULT_ORG_ID, "tony", "Tony")
        .expect("owner user");
    dir.set_membership(DEFAULT_ORG_ID, "tony", Role::Owner)
        .expect("owner");
    let err = dir
        .set_agent_grant(DEFAULT_ORG_ID, "devon", "tony", Role::Owner.permissions())
        .expect_err("stored grant must refuse the full owner set");
    assert_eq!(err, RbacError::AgentInheritsHuman { role: Role::Owner });
}

/// An agent grant cannot include human-only permissions, and a member cannot grant.
#[test]
fn an_agent_grant_cannot_include_human_only_permissions_and_a_member_cannot_grant() {
    for permission in [
        Permission::OrgManage,
        Permission::MemberManage,
        Permission::AgentGrant,
        Permission::MergeApprove,
        Permission::Deploy,
        Permission::SecretAccess,
        Permission::PluginInstall,
    ] {
        assert!(!agent_may_hold(permission), "{permission}");
        let err = effective_agent_permissions(Role::Owner, &[Permission::Read, permission])
            .expect_err("human-only permission");
        assert_eq!(err, RbacError::AgentPermissionDenied { permission });
    }
    assert!(agent_may_hold(Permission::Read));
    assert!(agent_may_hold(Permission::ProjectWrite));

    let (_tmp, dir) = open_dir("grant-ceiling");
    dir.ensure_user(DEFAULT_ORG_ID, "mia", "Mia")
        .expect("member user");
    dir.set_membership(DEFAULT_ORG_ID, "mia", Role::Member)
        .expect("member");
    let err = dir
        .set_agent_grant(DEFAULT_ORG_ID, "devon", "mia", &[Permission::Read])
        .expect_err("member cannot grant");
    assert_eq!(err, RbacError::GranterCannotGrant { role: Role::Member });

    let read_only = effective_agent_permissions(Role::Member, &[Permission::Read])
        .expect("read is a proper subset of member");
    assert_eq!(read_only, BTreeSet::from([Permission::Read]));
    let err =
        effective_agent_permissions(Role::Member, &[Permission::Read, Permission::ProjectWrite])
            .expect_err("that is the member's full set");
    assert_eq!(err, RbacError::AgentInheritsHuman { role: Role::Member });
}

/// An agent grant of read does not allow the human's other permissions.
#[test]
fn an_agent_grant_of_read_does_not_allow_the_humans_other_permissions() {
    let (_tmp, dir) = open_dir("agent-read");
    dir.ensure_user(DEFAULT_ORG_ID, "tony", "Tony")
        .expect("owner user");
    dir.set_membership(DEFAULT_ORG_ID, "tony", Role::Owner)
        .expect("owner");
    dir.set_agent_grant(DEFAULT_ORG_ID, "devon", "tony", &[Permission::Read])
        .expect("grant read");

    let read = dir
        .authorize(
            flag_on(),
            &AccessRequest {
                actor: Actor::Agent {
                    org_id: DEFAULT_ORG_ID.to_owned(),
                    agent_id: "devon".to_owned(),
                },
                resource_org_id: DEFAULT_ORG_ID.to_owned(),
                permission: Permission::Read,
            },
        )
        .expect("agent read");
    assert_eq!(read, AccessDecision::Allow);

    let write = dir
        .authorize(
            flag_on(),
            &AccessRequest {
                actor: Actor::Agent {
                    org_id: DEFAULT_ORG_ID.to_owned(),
                    agent_id: "devon".to_owned(),
                },
                resource_org_id: DEFAULT_ORG_ID.to_owned(),
                permission: Permission::ProjectWrite,
            },
        )
        .expect("agent write");
    assert_eq!(write, AccessDecision::Forbidden);

    let merge = dir
        .authorize(
            flag_on(),
            &AccessRequest {
                actor: Actor::Agent {
                    org_id: DEFAULT_ORG_ID.to_owned(),
                    agent_id: "devon".to_owned(),
                },
                resource_org_id: DEFAULT_ORG_ID.to_owned(),
                permission: Permission::MergeApprove,
            },
        )
        .expect("agent merge");
    assert_eq!(merge, AccessDecision::Forbidden);
}

/// When the flag is on, the local-operator bypass is not found.
#[test]
fn when_the_flag_is_on_the_local_operator_bypass_is_not_found() {
    let (_tmp, dir) = open_dir("no-bypass");
    let decision = dir
        .authorize(flag_on(), &local_request(Permission::Read))
        .expect("authorize");
    assert_eq!(decision, AccessDecision::NotFound);
    assert_eq!(decision.http_status(), 404);
}

/// Audit entries are append-only.
#[test]
fn audit_entries_are_append_only() {
    for source in [
        include_str!("../src/lib.rs"),
        include_str!("../src/directory.rs"),
        include_str!("../src/schema.rs"),
        include_str!("../src/model.rs"),
    ] {
        let lower = source.to_ascii_lowercase();
        assert!(
            !lower.contains("update audit_entries") && !lower.contains("delete from audit_entries"),
            "audit_entries must not be updated or deleted"
        );
    }

    let (_tmp, dir) = open_dir("audit");
    let original = AuditEntry {
        id: "audit-1".to_owned(),
        org_id: DEFAULT_ORG_ID.to_owned(),
        ts_ms: 10,
        actor_kind: "human".to_owned(),
        actor_id: "tony".to_owned(),
        action: "permission_change".to_owned(),
        body: "{\"role\":\"owner\"}".to_owned(),
    };
    dir.append_audit(&original).expect("append");
    let duplicate = AuditEntry {
        body: "{\"role\":\"viewer\"}".to_owned(),
        ..original.clone()
    };
    let err = dir.append_audit(&duplicate).expect_err("duplicate");
    assert_eq!(
        err,
        RbacError::Duplicate {
            id: "audit-1".to_owned()
        }
    );
    let stored = dir
        .audit_entries(DEFAULT_ORG_ID)
        .expect("read")
        .into_iter()
        .find(|entry| entry.id == "audit-1")
        .expect("stored row");
    assert_eq!(stored, original);

    dir.ensure_user(DEFAULT_ORG_ID, "tony", "Tony")
        .expect("user");
    dir.set_membership(DEFAULT_ORG_ID, "tony", Role::Owner)
        .expect("first role");
    dir.set_membership(DEFAULT_ORG_ID, "tony", Role::Admin)
        .expect("role change appends");
    let actions: Vec<_> = dir
        .audit_entries(DEFAULT_ORG_ID)
        .expect("audit")
        .into_iter()
        .filter(|entry| entry.action == "membership_set")
        .map(|entry| entry.body)
        .collect();
    assert_eq!(actions.len(), 2, "role change must append, not overwrite");
    assert!(actions.iter().any(|body| body.contains("owner")));
    assert!(actions.iter().any(|body| body.contains("admin")));
}

/// Opening the directory twice keeps migration 1 and one local org seed.
#[test]
fn opening_the_directory_twice_keeps_migration_1_and_one_local_org_seed() {
    let tmp = TempDir::new("reopen");
    let path = tmp.path.join("enterprise.sqlite");
    let first = Directory::open(&path).expect("first open");
    assert_eq!(first.user_version().expect("version"), MIGRATION_ID);
    assert_eq!(
        first
            .audit_entries(DEFAULT_ORG_ID)
            .expect("audit")
            .iter()
            .filter(|entry| entry.action == "org_created")
            .count(),
        1
    );
    drop(first);

    let second = Directory::open(&path).expect("second open");
    assert_eq!(second.user_version().expect("version"), MIGRATION_ID);
    assert_eq!(second.org_ids().expect("orgs"), vec![DEFAULT_ORG_ID]);
    assert_eq!(
        second
            .audit_entries(DEFAULT_ORG_ID)
            .expect("audit")
            .iter()
            .filter(|entry| entry.action == "org_created")
            .count(),
        1
    );
    assert_eq!(
        list_tables(&path).expect("read-only tables"),
        expected_tables()
    );
}

fn flag_on() -> EnterpriseFlags {
    flags_from_value(Some("1"))
}

fn local_request(permission: Permission) -> AccessRequest {
    AccessRequest {
        actor: Actor::LocalOperator,
        resource_org_id: DEFAULT_ORG_ID.to_owned(),
        permission,
    }
}

fn expected_tables() -> Vec<String> {
    let mut names: Vec<String> = EXPECTED_TABLES
        .iter()
        .map(|name| (*name).to_owned())
        .collect();
    names.sort();
    names
}

fn open_dir(label: &str) -> (TempDir, Directory) {
    let tmp = TempDir::new(label);
    let dir = Directory::open(tmp.path.join("enterprise.sqlite")).expect("open directory");
    (tmp, dir)
}

#[derive(Debug)]
struct Column {
    name: String,
    declared_type: String,
    notnull: bool,
}

fn table_columns(conn: &rusqlite::Connection, table: &str) -> Vec<Column> {
    let mut stmt = conn
        .prepare(&format!("PRAGMA table_info({table})"))
        .expect("pragma");
    let rows = stmt
        .query_map([], |row| {
            Ok(Column {
                name: row.get(1)?,
                declared_type: row.get(2)?,
                notnull: row.get::<_, i64>(3)? == 1,
            })
        })
        .expect("columns");
    rows.map(|row| row.expect("column")).collect()
}

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        static N: AtomicU64 = AtomicU64::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "jarvis-rbac-{label}-{}-{nanos}-{n}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("temp dir");
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}
