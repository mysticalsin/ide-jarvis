//! Explicit project records in the enterprise directory.
//!
//! The board stays a projection of the event log. Creating a project writes a
//! directory row and an audit row. It does not write `events`.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use jarvis_rbac::{Directory, ProjectRecord, RbacError, DEFAULT_ORG_ID};

/// create_project stores the trimmed id and name and one project_created audit row.
#[test]
fn create_project_stores_the_row_and_one_audit_entry() {
    let (_tmp, dir) = open_dir("create");
    let created = dir
        .create_project(DEFAULT_ORG_ID, "  jarvis  ", "  Jarvis  ")
        .expect("create");
    assert_eq!(created.org_id, DEFAULT_ORG_ID);
    assert_eq!(created.id, "jarvis");
    assert_eq!(created.name, "Jarvis");
    assert!(created.created_at_ms > 0);

    let stored = dir
        .project(DEFAULT_ORG_ID, "jarvis")
        .expect("read")
        .expect("row");
    assert_eq!(stored, created);

    let audits: Vec<_> = dir
        .audit_entries(DEFAULT_ORG_ID)
        .expect("audit")
        .into_iter()
        .filter(|entry| entry.action == "project_created")
        .collect();
    assert_eq!(audits.len(), 1);
    assert!(audits[0].body.contains("\"id\":\"jarvis\""));
    assert!(audits[0].body.contains("\"name\":\"Jarvis\""));
}

/// A second create of the same id fails and leaves the stored name and timestamp.
#[test]
fn a_second_create_of_the_same_project_id_leaves_the_stored_row_unchanged() {
    let (_tmp, dir) = open_dir("duplicate");
    let first = dir
        .create_project(DEFAULT_ORG_ID, "jarvis", "Jarvis")
        .expect("first");
    let err = dir
        .create_project(DEFAULT_ORG_ID, "jarvis", "Other")
        .expect_err("duplicate");
    assert!(matches!(err, RbacError::Duplicate { ref id } if id == "jarvis"));

    let stored = dir
        .project(DEFAULT_ORG_ID, "jarvis")
        .expect("read")
        .expect("row");
    assert_eq!(stored, first);
    assert_eq!(
        dir.audit_entries(DEFAULT_ORG_ID)
            .expect("audit")
            .iter()
            .filter(|entry| entry.action == "project_created")
            .count(),
        1
    );
}

/// An empty id, an empty name, and a path-like id are rejected.
#[test]
fn an_empty_or_unsafe_project_id_or_name_is_rejected() {
    let (_tmp, dir) = open_dir("invalid");
    let empty_id = dir
        .create_project(DEFAULT_ORG_ID, " ", "Name")
        .expect_err("empty id");
    assert!(matches!(
        empty_id,
        RbacError::InvalidProject { reason } if reason == "project id is empty"
    ));
    let bad_id = dir
        .create_project(DEFAULT_ORG_ID, "../x", "Name")
        .expect_err("path id");
    assert!(matches!(bad_id, RbacError::InvalidProject { .. }));
    let empty_name = dir
        .create_project(DEFAULT_ORG_ID, "jarvis", " ")
        .expect_err("empty name");
    assert!(matches!(
        empty_name,
        RbacError::InvalidProject { reason } if reason == "project name is empty"
    ));
    assert!(dir.list_projects(DEFAULT_ORG_ID).expect("list").is_empty());
}

/// An organisation that has not been created cannot own a project.
#[test]
fn create_project_rejects_an_unknown_org() {
    let (_tmp, dir) = open_dir("unknown-org");
    let err = dir
        .create_project("acme", "jarvis", "Jarvis")
        .expect_err("unknown org");
    assert!(matches!(err, RbacError::UnknownOrg { .. }));
}

/// The same project id may exist in two organisations.
#[test]
fn the_same_project_id_may_exist_in_two_organisations() {
    let (_tmp, dir) = open_dir("two-orgs");
    dir.create_org("acme", "Acme").expect("acme");
    dir.create_project(DEFAULT_ORG_ID, "shared", "Local shared")
        .expect("local");
    dir.create_project("acme", "shared", "Acme shared")
        .expect("acme project");

    let local = dir.list_projects(DEFAULT_ORG_ID).expect("local list");
    let acme = dir.list_projects("acme").expect("acme list");
    assert_eq!(ids_of(&local), vec!["shared".to_owned()]);
    assert_eq!(acme[0].name, "Acme shared");
    assert_eq!(local[0].name, "Local shared");
}

/// Projects are listed in id order.
#[test]
fn list_projects_returns_ids_in_ascending_order() {
    let (_tmp, dir) = open_dir("order");
    dir.create_project(DEFAULT_ORG_ID, "zeta", "Z")
        .expect("zeta");
    dir.create_project(DEFAULT_ORG_ID, "alpha", "A")
        .expect("alpha");
    let listed = dir.list_projects(DEFAULT_ORG_ID).expect("list");
    assert_eq!(ids_of(&listed), vec!["alpha".to_owned(), "zeta".to_owned()]);
}

/// A stage-1 stub table (org_id, id) gains name and created_at_ms without dropping the row.
#[test]
fn opening_a_stage1_projects_stub_adds_name_and_created_at_without_dropping_the_row() {
    let tmp = TempDir::new("upgrade");
    let path = tmp.path.join("enterprise.sqlite");
    {
        let conn = rusqlite::Connection::open(&path).expect("create stub");
        conn.execute_batch(
            "CREATE TABLE projects (
                org_id TEXT NOT NULL,
                id TEXT NOT NULL,
                PRIMARY KEY (org_id, id)
            );
            INSERT INTO projects (org_id, id) VALUES ('local', 'legacy');",
        )
        .expect("seed stub");
    }
    let dir = Directory::open(&path).expect("upgrade");
    let legacy = dir
        .project(DEFAULT_ORG_ID, "legacy")
        .expect("read")
        .expect("legacy row");
    assert_eq!(legacy.name, "");
    assert_eq!(legacy.created_at_ms, 0);

    let err = dir
        .create_project(DEFAULT_ORG_ID, "legacy", "Renamed")
        .expect_err("still the same id");
    assert!(matches!(err, RbacError::Duplicate { .. }));
    let stored = dir
        .project(DEFAULT_ORG_ID, "legacy")
        .expect("read again")
        .expect("row");
    assert_eq!(stored.name, "");
    assert_eq!(stored.created_at_ms, 0);

    let created = dir
        .create_project(DEFAULT_ORG_ID, "jarvis", "Jarvis")
        .expect("new project");
    assert_eq!(created.name, "Jarvis");
}

fn ids_of(projects: &[ProjectRecord]) -> Vec<String> {
    projects.iter().map(|project| project.id.clone()).collect()
}

fn open_dir(label: &str) -> (TempDir, Directory) {
    let tmp = TempDir::new(label);
    let dir = Directory::open(tmp.path.join("enterprise.sqlite")).expect("open directory");
    (tmp, dir)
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
            "jarvis-rbac-projects-{label}-{}-{nanos}-{n}",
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
