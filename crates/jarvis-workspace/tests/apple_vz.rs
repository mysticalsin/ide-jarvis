//! Apple Virtualization provider scaffold.
//!
//! The framework is not linked here, so every successful path is MOCK.
//! Tests do not time a restore and do not treat the under-5-second figure as a measurement.

use jarvis_workspace::{
    linux_guest_host_supported, virtualization_framework_status, AppleVzAction, AppleVzBackend,
    AppleVzProvider, FrameworkGoldenSnapshot, GoldenSnapshotHook, GoldenSnapshotRequest,
    MockGoldenSnapshot, SnapshotReadinessTarget, WorkspaceError, WorkspaceProvider, WorkspaceSpec,
    WorkspaceState, GOLDEN_SNAPSHOT_READY_TARGET_MS, GUEST_OS_LINUX, MOCK_LABEL,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct TempRoot {
    path: PathBuf,
}

impl TempRoot {
    fn new() -> Self {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("jarvis-apple-vz-{}-{n}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn repo(&self) -> PathBuf {
        let path = self.path.join("repo");
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn data(&self) -> PathBuf {
        self.path.join("data")
    }
}

impl Drop for TempRoot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn with_provider<T>(
    provider: &mut AppleVzProvider<MockGoldenSnapshot>,
    body: impl FnOnce(&mut dyn WorkspaceProvider) -> T,
) -> T {
    body(provider)
}

fn spec(repo: &Path, card_id: &str) -> WorkspaceSpec {
    WorkspaceSpec {
        card_id: card_id.to_string(),
        slug: "fix-login".to_string(),
        repo_id: "R".to_string(),
        repo_path: repo.to_path_buf(),
        base_commit: "abc123".to_string(),
    }
}

#[test]
fn virtualization_framework_is_not_linked_and_no_linux_guest_is_available() {
    assert!(!linux_guest_host_supported("linux", "x86_64"));
    assert!(!linux_guest_host_supported("macos", "x86_64"));
    assert!(linux_guest_host_supported("macos", "aarch64"));

    let status = virtualization_framework_status();
    assert!(!status.framework_linked);
    assert!(!status.available);
    assert_eq!(status.os, std::env::consts::OS);
    assert_eq!(status.arch, std::env::consts::ARCH);
    assert_eq!(
        status.host_supported,
        linux_guest_host_supported(status.os, status.arch)
    );
    assert!(
        status.reason.contains("no Linux guest was started"),
        "{}",
        status.reason
    );
}

#[test]
fn framework_backend_refuses_ensure_stop_reset_destroy_and_list_without_starting_a_guest() {
    let root = TempRoot::new();
    let repo = root.repo();
    let mut provider = AppleVzProvider::framework(root.data(), "proj");
    assert_eq!(provider.backend(), AppleVzBackend::Framework);
    let spec = spec(&repo, "c42");

    for err in [
        provider.ensure(&spec).err(),
        provider.stop("apple-vz/R/c42").err(),
        provider.reset("apple-vz/R/c42").err(),
        provider.destroy("apple-vz/R/c42").err(),
        provider.list().err(),
    ] {
        match err.expect("framework call refuses") {
            WorkspaceError::Unavailable { message } => {
                assert!(message.contains("no Linux guest was started"), "{message}");
            }
            other => panic!("expected unavailable, got {other}"),
        }
    }

    let hook = FrameworkGoldenSnapshot;
    let mut hook = hook;
    let refused = hook.restore(&GoldenSnapshotRequest {
        project_id: "proj".to_string(),
        snapshot_id: "gold".to_string(),
        workspace_id: "apple-vz/R/c42".to_string(),
    });
    assert!(matches!(refused, Err(WorkspaceError::Unavailable { .. })));
    assert!(provider.lifecycle().expect("lifecycle").is_empty());
    assert!(!root.data().join("apple-vz").exists());
    assert!(!repo.join(".git").exists());
}

#[test]
fn apple_vz_provider_implements_workspace_provider_and_records_provision_attach_and_destroy_as_mock(
) {
    let root = TempRoot::new();
    let repo = root.repo();
    let mut provider = AppleVzProvider::mock_with_snapshot(root.data(), "proj", "gold-linux");
    let spec = spec(&repo, "c42");

    let created = with_provider(&mut provider, |provider| {
        provider.ensure(&spec).expect("provision")
    });
    assert_eq!(created.id, "apple-vz/R/c42");
    assert_eq!(created.branch, "jarvis/c42-fix-login");
    assert_eq!(created.base_commit, "abc123");
    assert_eq!(created.state, WorkspaceState::Running);
    assert_eq!(created.provider.as_deref(), Some("apple_vz"));
    assert!(created.mock);
    assert_eq!(created.label.as_deref(), Some(MOCK_LABEL));

    let marker = fs::read_to_string(created.path.join(MOCK_LABEL)).expect("MOCK marker");
    assert!(marker.starts_with("MOCK\n"), "{marker}");
    assert!(
        !repo.join(".git").exists(),
        "stub does not create a git repo"
    );

    let restore = provider
        .restore_of(&created.id)
        .expect("restore")
        .expect("hook ran");
    assert_eq!(restore.snapshot_id, "gold-linux");
    assert_eq!(restore.project_id, "proj");
    assert_eq!(restore.workspace_id, created.id);
    assert!(restore.elapsed_ms.is_none());
    assert_eq!(restore.target, SnapshotReadinessTarget::FR_7_3);
    assert_eq!(restore.target.under_ms, GOLDEN_SNAPSHOT_READY_TARGET_MS);
    assert_eq!(GOLDEN_SNAPSHOT_READY_TARGET_MS, 5_000);
    assert!(!restore.target.measured);
    assert!(restore.mock);
    assert_eq!(restore.label, MOCK_LABEL);
    assert_eq!(provider.hook().restores, 1);

    assert_eq!(
        with_provider(&mut provider, |provider| provider.list().expect("list")),
        vec![created.clone()]
    );

    let stopped = with_provider(&mut provider, |provider| {
        provider.stop(&created.id).expect("stop")
    });
    assert_eq!(stopped.state, WorkspaceState::Stopped);
    assert!(created.path.is_dir());
    assert_eq!(provider.lifecycle().expect("lifecycle").len(), 1);

    let attached = with_provider(&mut provider, |provider| {
        provider.ensure(&spec).expect("attach")
    });
    assert_eq!(attached.id, created.id);
    assert_eq!(attached.path, created.path);
    assert_eq!(attached.state, WorkspaceState::Running);
    assert_eq!(
        provider.hook().restores,
        1,
        "attach does not restore the golden snapshot again"
    );

    let reset = with_provider(&mut provider, |provider| {
        provider.reset(&created.id).expect("reset")
    });
    assert_eq!(reset.base_commit, created.base_commit);
    assert!(provider
        .restore_of(&created.id)
        .expect("restore")
        .expect("still recorded")
        .elapsed_ms
        .is_none());

    with_provider(&mut provider, |provider| {
        provider.destroy(&created.id).expect("destroy");
    });
    assert!(!created.path.exists());
    assert!(with_provider(&mut provider, |provider| {
        provider.list().expect("list after destroy")
    })
    .is_empty());
    assert!(matches!(
        with_provider(&mut provider, |provider| provider.destroy(&created.id)),
        Err(WorkspaceError::NotFound { .. })
    ));

    let events = AppleVzProvider::mock(root.data(), "proj")
        .lifecycle()
        .expect("lifecycle from a second provider");
    assert_eq!(
        events.iter().map(|event| event.action).collect::<Vec<_>>(),
        vec![
            AppleVzAction::Provision,
            AppleVzAction::Attach,
            AppleVzAction::Destroy
        ]
    );
    assert_eq!(
        events.iter().map(|event| event.seq).collect::<Vec<_>>(),
        vec![1, 2, 3]
    );
    for event in &events {
        assert!(event.mock);
        assert_eq!(event.label, MOCK_LABEL);
        assert_eq!(event.guest_os, GUEST_OS_LINUX);
        assert_eq!(event.workspace_id, "apple-vz/R/c42");
        assert_eq!(event.branch, "jarvis/c42-fix-login");
    }
    assert_eq!(events[0].snapshot_id.as_deref(), Some("gold-linux"));
    assert_eq!(events[0].snapshot_target_under_ms, Some(5_000));
    assert_eq!(events[0].snapshot_measured, Some(false));
    assert!(events[1].snapshot_id.is_none());
    assert!(events[2].snapshot_id.is_none());

    let raw = fs::read_to_string(root.data().join("apple-vz").join("lifecycle.jsonl")).unwrap();
    assert!(!raw.contains("elapsed"));
    assert!(!raw.contains("agent_started"));
    assert!(!raw.contains("org_id"));
    assert!(raw.contains("\"label\":\"MOCK\""));
    assert!(raw.contains("\"mock\":true"));
}

#[test]
fn given_mock_ensure_runs_twice_then_the_second_call_attaches_the_same_guest() {
    let root = TempRoot::new();
    let repo = root.repo();
    let mut provider = AppleVzProvider::mock(root.data(), "proj");
    let spec = spec(&repo, "c42");

    let first = provider.ensure(&spec).expect("provision");
    let second = provider.ensure(&spec).expect("attach");
    assert_eq!(second.id, first.id);
    assert_eq!(second.path, first.path);
    assert_eq!(provider.list().expect("list").len(), 1);
    assert!(provider.restore_of(&first.id).expect("restore").is_none());

    let events = provider.lifecycle().expect("lifecycle");
    assert_eq!(events[0].action, AppleVzAction::Provision);
    assert_eq!(events[1].action, AppleVzAction::Attach);
    assert!(events[0].snapshot_id.is_none());
}

#[test]
fn golden_snapshot_hook_exposes_an_under_5_second_readiness_target_that_is_not_measured() {
    let mut hook = MockGoldenSnapshot::default();
    let restore = hook
        .restore(&GoldenSnapshotRequest {
            project_id: "proj".to_string(),
            snapshot_id: "gold-linux".to_string(),
            workspace_id: "apple-vz/R/c42".to_string(),
        })
        .expect("mock restore");
    assert_eq!(restore.target.under_ms, 5_000);
    assert!(!restore.target.measured);
    assert!(restore.elapsed_ms.is_none());
    assert_eq!(restore.label, MOCK_LABEL);
    assert_eq!(hook.restores, 1);
    let encoded = serde_json::to_string(&restore).unwrap();
    assert!(encoded.contains("\"measured\":false"), "{encoded}");
    assert!(encoded.contains("\"elapsed_ms\":null"), "{encoded}");
}

#[test]
fn a_path_segment_that_escapes_the_guest_root_is_rejected_and_creates_nothing() {
    let root = TempRoot::new();
    let repo = root.repo();
    let mut provider = AppleVzProvider::mock(root.data(), "proj");
    let mut spec = spec(&repo, "c42");
    spec.card_id = "../escape".to_string();
    let err = provider.ensure(&spec).expect_err("reject traversal");
    assert!(matches!(err, WorkspaceError::Invalid { .. }), "{err}");
    assert!(provider.lifecycle().expect("lifecycle").is_empty());
    assert!(!root.data().join("apple-vz").join("guests").exists());
}
