//! Apple Virtualization Linux guest for a local Mac.
//!
//! Clean-room stub from FR-7.1 and FR-7.3. This file does not link
//! Virtualization.framework and does not copy another project's VM host.
//! The framework backend refuses every call. The MOCK backend records a
//! guest directory and provision, attach, and destroy observations. Those
//! observations are not board envelopes: `jarvisd` maps adapter output, and
//! this provider never appends to the event log.
//!
//! FR-7.3's "ready in under 5 seconds" figure is [`SnapshotReadinessTarget::FR_7_3`].
//! It is a target. It has not been measured.

use crate::{Workspace, WorkspaceError, WorkspaceProvider, WorkspaceSpec, WorkspaceState};
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Provider id stored on MOCK workspace records.
pub const APPLE_VZ_PROVIDER: &str = "apple_vz";

/// Guest operating system this provider is for.
pub const GUEST_OS_LINUX: &str = "linux";

/// Label on every MOCK workspace, guest marker, and lifecycle event.
pub const MOCK_LABEL: &str = "MOCK";

/// FR-7.3 readiness target, in milliseconds. Not a measurement.
pub const GOLDEN_SNAPSHOT_READY_TARGET_MS: u64 = 5_000;

/// Whether a host is the kind of machine this provider is for.
///
/// Apple's Virtualization framework starts Linux guests on a local Apple
/// silicon Mac. This function does not probe hardware.
#[must_use]
pub fn linux_guest_host_supported(os: &str, arch: &str) -> bool {
    os == "macos" && arch == "aarch64"
}

/// This build does not link Virtualization.framework.
#[must_use]
pub fn framework_is_linked() -> bool {
    false
}

/// What this process can actually start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameworkStatus {
    pub os: &'static str,
    pub arch: &'static str,
    /// `true` when this build calls Virtualization.framework. It does not.
    pub framework_linked: bool,
    /// `true` when `os` and `arch` are an Apple silicon Mac.
    pub host_supported: bool,
    /// `true` only when the framework is linked and the host is supported.
    pub available: bool,
    /// Why a guest was not started. Stable for tests.
    pub reason: &'static str,
}

/// Reports that no Linux guest can be started from this build.
#[must_use]
pub fn virtualization_framework_status() -> FrameworkStatus {
    let host_supported = linux_guest_host_supported(std::env::consts::OS, std::env::consts::ARCH);
    let framework_linked = framework_is_linked();
    FrameworkStatus {
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        framework_linked,
        host_supported,
        available: framework_linked && host_supported,
        reason:
            "Apple Virtualization.framework is not linked in this build; no Linux guest was started",
    }
}

/// Which backend a provider was constructed with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppleVzBackend {
    /// Virtualization.framework. Not linked. Every call refuses.
    Framework,
    /// Disk records only. Workspaces and events are labeled [`MOCK_LABEL`].
    Mock,
}

/// Lifecycle observation. Not a board envelope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppleVzLifecycleEvent {
    pub seq: u64,
    pub action: AppleVzAction,
    pub workspace_id: String,
    pub card_id: String,
    pub repo_id: String,
    pub branch: String,
    pub guest_os: String,
    pub mock: bool,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot_id: Option<String>,
    /// FR-7.3 target copied from the hook when a restore was requested.
    /// This is not a measured duration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot_target_under_ms: Option<u64>,
    /// Present when a restore was requested. `false` until a benchmark records a time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot_measured: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppleVzAction {
    Provision,
    Attach,
    Destroy,
}

/// FR-7.3 readiness target for a golden-snapshot restore.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotReadinessTarget {
    /// Upper bound the product aims for, in milliseconds.
    pub under_ms: u64,
    /// `false` until a benchmark in this repo measures a restore.
    pub measured: bool,
}

impl SnapshotReadinessTarget {
    /// Under 5 seconds. The number is a target from FR-7.3. It has not been measured.
    pub const FR_7_3: Self = Self {
        under_ms: GOLDEN_SNAPSHOT_READY_TARGET_MS,
        measured: false,
    };
}

/// Request to restore one new guest from a project's golden snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoldenSnapshotRequest {
    pub project_id: String,
    pub snapshot_id: String,
    pub workspace_id: String,
}

/// Result of asking the hook to restore. `elapsed_ms` stays empty until measured.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoldenSnapshotRestore {
    pub project_id: String,
    pub snapshot_id: String,
    pub workspace_id: String,
    /// Wall time of a real restore, in milliseconds. The stub never sets this.
    pub elapsed_ms: Option<u64>,
    pub target: SnapshotReadinessTarget,
    pub mock: bool,
    pub label: String,
}

/// Restores a Linux guest from a per-project golden snapshot.
///
/// Implementations must not fill `elapsed_ms` with a duration they did not measure.
pub trait GoldenSnapshotHook {
    fn restore(
        &mut self,
        request: &GoldenSnapshotRequest,
    ) -> Result<GoldenSnapshotRestore, WorkspaceError>;
}

/// MOCK hook. Counts calls and returns the unmeasured FR-7.3 target.
#[derive(Debug, Default, Clone)]
pub struct MockGoldenSnapshot {
    pub restores: u32,
}

impl GoldenSnapshotHook for MockGoldenSnapshot {
    fn restore(
        &mut self,
        request: &GoldenSnapshotRequest,
    ) -> Result<GoldenSnapshotRestore, WorkspaceError> {
        self.restores = self.restores.saturating_add(1);
        Ok(GoldenSnapshotRestore {
            project_id: request.project_id.clone(),
            snapshot_id: request.snapshot_id.clone(),
            workspace_id: request.workspace_id.clone(),
            elapsed_ms: None,
            target: SnapshotReadinessTarget::FR_7_3,
            mock: true,
            label: MOCK_LABEL.to_string(),
        })
    }
}

/// Framework hook. Refuses, because the framework is not linked.
#[derive(Debug, Default, Clone, Copy)]
pub struct FrameworkGoldenSnapshot;

impl GoldenSnapshotHook for FrameworkGoldenSnapshot {
    fn restore(
        &mut self,
        _request: &GoldenSnapshotRequest,
    ) -> Result<GoldenSnapshotRestore, WorkspaceError> {
        Err(WorkspaceError::unavailable(
            virtualization_framework_status().reason,
        ))
    }
}

/// Local-Mac Linux VM supervisor.
///
/// `Framework` performs no disk writes. `Mock` records a labeled guest and
/// lifecycle observations. Neither backend starts a virtual machine.
pub struct AppleVzProvider<H> {
    data_dir: PathBuf,
    backend: AppleVzBackend,
    project_id: String,
    snapshot_id: Option<String>,
    hook: H,
}

impl AppleVzProvider<MockGoldenSnapshot> {
    /// MOCK backend with no golden snapshot configured.
    #[must_use]
    pub fn mock(data_dir: impl Into<PathBuf>, project_id: impl Into<String>) -> Self {
        Self::new(
            data_dir,
            AppleVzBackend::Mock,
            project_id,
            None,
            MockGoldenSnapshot::default(),
        )
    }

    /// MOCK backend that asks the hook to restore `snapshot_id` on provision.
    #[must_use]
    pub fn mock_with_snapshot(
        data_dir: impl Into<PathBuf>,
        project_id: impl Into<String>,
        snapshot_id: impl Into<String>,
    ) -> Self {
        Self::new(
            data_dir,
            AppleVzBackend::Mock,
            project_id,
            Some(snapshot_id.into()),
            MockGoldenSnapshot::default(),
        )
    }
}

impl AppleVzProvider<FrameworkGoldenSnapshot> {
    /// Framework backend. Calls refuse until the framework is linked.
    #[must_use]
    pub fn framework(data_dir: impl Into<PathBuf>, project_id: impl Into<String>) -> Self {
        Self::new(
            data_dir,
            AppleVzBackend::Framework,
            project_id,
            None,
            FrameworkGoldenSnapshot,
        )
    }
}

impl<H> AppleVzProvider<H> {
    fn new(
        data_dir: impl Into<PathBuf>,
        backend: AppleVzBackend,
        project_id: impl Into<String>,
        snapshot_id: Option<String>,
        hook: H,
    ) -> Self {
        Self {
            data_dir: data_dir.into(),
            backend,
            project_id: project_id.into(),
            snapshot_id,
            hook,
        }
    }

    #[must_use]
    pub fn backend(&self) -> AppleVzBackend {
        self.backend
    }

    #[must_use]
    pub fn hook(&self) -> &H {
        &self.hook
    }

    /// Lifecycle observations on disk, in append order.
    pub fn lifecycle(&self) -> Result<Vec<AppleVzLifecycleEvent>, WorkspaceError> {
        let path = self.lifecycle_path();
        if !path.exists() {
            return Ok(Vec::new());
        }
        let raw = fs::read_to_string(&path).map_err(|source| WorkspaceError::io(&path, source))?;
        parse_lifecycle(&raw)
    }

    /// Golden-snapshot restore recorded for `id`, when provision asked the hook.
    pub fn restore_of(&self, id: &str) -> Result<Option<GoldenSnapshotRestore>, WorkspaceError> {
        Ok(self.find(id)?.restore)
    }

    fn refuse_framework(&self) -> Result<(), WorkspaceError> {
        if self.backend == AppleVzBackend::Framework {
            Err(WorkspaceError::unavailable(
                virtualization_framework_status().reason,
            ))
        } else {
            Ok(())
        }
    }

    fn guest_path(&self, repo_id: &str, card_id: &str) -> PathBuf {
        self.data_dir
            .join("apple-vz")
            .join("guests")
            .join(repo_id)
            .join(card_id)
    }

    fn record_path(&self, repo_id: &str, card_id: &str) -> PathBuf {
        self.data_dir
            .join("apple-vz")
            .join("records")
            .join(repo_id)
            .join(format!("{card_id}.json"))
    }

    fn lifecycle_path(&self) -> PathBuf {
        self.data_dir.join("apple-vz").join("lifecycle.jsonl")
    }

    fn guest_root(&self) -> PathBuf {
        self.data_dir.join("apple-vz").join("guests")
    }

    fn load(&self, repo_id: &str, card_id: &str) -> Result<Option<StoredGuest>, WorkspaceError> {
        let path = self.record_path(repo_id, card_id);
        if !path.exists() {
            return Ok(None);
        }
        let raw = fs::read_to_string(&path).map_err(|source| WorkspaceError::io(&path, source))?;
        let stored = serde_json::from_str(&raw).map_err(|err| {
            WorkspaceError::invalid(format!(
                "record {} is not an Apple Virtualization guest: {err}",
                path.display()
            ))
        })?;
        Ok(Some(stored))
    }

    fn save(&self, stored: &StoredGuest) -> Result<(), WorkspaceError> {
        let path = self.record_path(&stored.workspace.repo_id, &stored.workspace.card_id);
        write_json(&path, stored)
    }

    fn delete_record(&self, workspace: &Workspace) -> Result<(), WorkspaceError> {
        let path = self.record_path(&workspace.repo_id, &workspace.card_id);
        if path.exists() {
            fs::remove_file(&path).map_err(|source| WorkspaceError::io(&path, source))?;
        }
        Ok(())
    }

    fn find(&self, id: &str) -> Result<StoredGuest, WorkspaceError> {
        for workspace in self.list_stored()? {
            if workspace.workspace.id == id {
                return Ok(workspace);
            }
        }
        Err(WorkspaceError::NotFound { id: id.to_string() })
    }

    fn list_stored(&self) -> Result<Vec<StoredGuest>, WorkspaceError> {
        let root = self.data_dir.join("apple-vz").join("records");
        if !root.exists() {
            return Ok(Vec::new());
        }
        let mut stored = Vec::new();
        for repo_entry in fs::read_dir(&root).map_err(|source| WorkspaceError::io(&root, source))? {
            let repo_entry = repo_entry.map_err(|source| WorkspaceError::io(&root, source))?;
            let repo_dir = repo_entry.path();
            if !repo_dir.is_dir() {
                continue;
            }
            for file_entry in
                fs::read_dir(&repo_dir).map_err(|source| WorkspaceError::io(&repo_dir, source))?
            {
                let file_entry =
                    file_entry.map_err(|source| WorkspaceError::io(&repo_dir, source))?;
                let path = file_entry.path();
                if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                    continue;
                }
                let raw = fs::read_to_string(&path)
                    .map_err(|source| WorkspaceError::io(&path, source))?;
                let guest: StoredGuest = serde_json::from_str(&raw).map_err(|err| {
                    WorkspaceError::invalid(format!(
                        "record {} is not an Apple Virtualization guest: {err}",
                        path.display()
                    ))
                })?;
                stored.push(guest);
            }
        }
        stored.sort_by(|left, right| left.workspace.id.cmp(&right.workspace.id));
        Ok(stored)
    }

    fn append_lifecycle(
        &self,
        workspace: &Workspace,
        action: AppleVzAction,
        restore: Option<&GoldenSnapshotRestore>,
    ) -> Result<AppleVzLifecycleEvent, WorkspaceError> {
        let existing = self.lifecycle()?;
        let seq = match existing.last() {
            Some(last) => last
                .seq
                .checked_add(1)
                .ok_or_else(|| WorkspaceError::invalid("lifecycle sequence overflow"))?,
            None => 1,
        };
        let (snapshot_id, snapshot_target_under_ms, snapshot_measured) = match restore {
            Some(restore) => (
                Some(restore.snapshot_id.clone()),
                Some(restore.target.under_ms),
                Some(restore.target.measured),
            ),
            None => (None, None, None),
        };
        let event = AppleVzLifecycleEvent {
            seq,
            action,
            workspace_id: workspace.id.clone(),
            card_id: workspace.card_id.clone(),
            repo_id: workspace.repo_id.clone(),
            branch: workspace.branch.clone(),
            guest_os: GUEST_OS_LINUX.to_string(),
            mock: true,
            label: MOCK_LABEL.to_string(),
            snapshot_id,
            snapshot_target_under_ms,
            snapshot_measured,
        };
        let path = self.lifecycle_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|source| WorkspaceError::io(parent, source))?;
        }
        let line = serde_json::to_string(&event).map_err(|err| {
            WorkspaceError::invalid(format!("could not serialise lifecycle event: {err}"))
        })?;
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|source| WorkspaceError::io(&path, source))?;
        writeln!(file, "{line}").map_err(|source| WorkspaceError::io(&path, source))?;
        Ok(event)
    }
}

impl<H: GoldenSnapshotHook> WorkspaceProvider for AppleVzProvider<H> {
    fn ensure(&mut self, spec: &WorkspaceSpec) -> Result<Workspace, WorkspaceError> {
        self.refuse_framework()?;
        validate_spec(spec)?;
        let path = self.guest_path(&spec.repo_id, &spec.card_id);
        let branch = preferred_branch(&spec.card_id, &spec.slug);

        if let Some(existing) = self.load(&spec.repo_id, &spec.card_id)? {
            if existing.workspace.path != path || existing.workspace.branch != branch {
                return Err(WorkspaceError::invalid(format!(
                    "workspace {} is recorded at {} on {}, not {} on {branch}",
                    existing.workspace.id,
                    existing.workspace.path.display(),
                    existing.workspace.branch,
                    path.display()
                )));
            }
            require_mock_guest(&path)?;
            let mut stored = existing;
            stored.workspace.state = WorkspaceState::Running;
            self.save(&stored)?;
            self.append_lifecycle(&stored.workspace, AppleVzAction::Attach, None)?;
            return Ok(stored.workspace);
        }

        if path.exists() {
            return Err(WorkspaceError::invalid(format!(
                "guest path {} already exists",
                path.display()
            )));
        }

        let workspace = Workspace {
            id: format!("apple-vz/{}/{}", spec.repo_id, spec.card_id),
            card_id: spec.card_id.clone(),
            repo_id: spec.repo_id.clone(),
            slug: spec.slug.clone(),
            path: path.clone(),
            branch,
            base_commit: spec.base_commit.clone(),
            repo_path: spec.repo_path.clone(),
            state: WorkspaceState::Running,
            disposition: None,
            destroy_after_ms: None,
            archive_path: None,
            provider: Some(APPLE_VZ_PROVIDER.to_string()),
            mock: true,
            label: Some(MOCK_LABEL.to_string()),
        };

        let restore = match &self.snapshot_id {
            Some(snapshot_id) => {
                let request = GoldenSnapshotRequest {
                    project_id: self.project_id.clone(),
                    snapshot_id: snapshot_id.clone(),
                    workspace_id: workspace.id.clone(),
                };
                let restore = self.hook.restore(&request)?;
                if restore.workspace_id != workspace.id
                    || restore.snapshot_id != *snapshot_id
                    || restore.project_id != self.project_id
                {
                    return Err(WorkspaceError::invalid(
                        "golden snapshot hook returned a restore for a different project, snapshot, or workspace",
                    ));
                }
                if restore.elapsed_ms.is_some() || restore.target.measured {
                    return Err(WorkspaceError::invalid(
                        "golden snapshot hook reported a measurement; this scaffold has not measured restore time",
                    ));
                }
                if restore.target != SnapshotReadinessTarget::FR_7_3 || restore.label != MOCK_LABEL
                {
                    return Err(WorkspaceError::invalid(
                        "golden snapshot hook did not return the unmeasured MOCK target",
                    ));
                }
                Some(restore)
            }
            None => None,
        };

        write_mock_guest(&path)?;
        let stored = StoredGuest {
            workspace: workspace.clone(),
            restore: restore.clone(),
        };
        if let Err(err) = self.save(&stored) {
            let _ = fs::remove_dir_all(&path);
            return Err(err);
        }
        if let Err(err) =
            self.append_lifecycle(&workspace, AppleVzAction::Provision, restore.as_ref())
        {
            let _ = fs::remove_dir_all(&path);
            let _ = self.delete_record(&workspace);
            return Err(err);
        }
        Ok(workspace)
    }

    fn stop(&mut self, id: &str) -> Result<Workspace, WorkspaceError> {
        self.refuse_framework()?;
        let mut stored = self.find(id)?;
        require_mock_guest(&stored.workspace.path)?;
        stored.workspace.state = WorkspaceState::Stopped;
        self.save(&stored)?;
        Ok(stored.workspace)
    }

    fn reset(&mut self, id: &str) -> Result<Workspace, WorkspaceError> {
        self.refuse_framework()?;
        let stored = self.find(id)?;
        require_mock_guest(&stored.workspace.path)?;
        if stored
            .restore
            .as_ref()
            .is_some_and(|restore| restore.elapsed_ms.is_some() || restore.target.measured)
        {
            return Err(WorkspaceError::invalid(
                "recorded golden snapshot restore claims a measurement",
            ));
        }
        Ok(stored.workspace)
    }

    fn destroy(&mut self, id: &str) -> Result<(), WorkspaceError> {
        self.refuse_framework()?;
        let stored = self.find(id)?;
        if stored.workspace.path.exists() {
            require_mock_guest(&stored.workspace.path)?;
            if !stored.workspace.path.starts_with(self.guest_root()) {
                return Err(WorkspaceError::invalid(format!(
                    "refusing to delete {} outside the Apple Virtualization guest root",
                    stored.workspace.path.display()
                )));
            }
            fs::remove_dir_all(&stored.workspace.path)
                .map_err(|source| WorkspaceError::io(&stored.workspace.path, source))?;
        }
        self.delete_record(&stored.workspace)?;
        self.append_lifecycle(&stored.workspace, AppleVzAction::Destroy, None)?;
        Ok(())
    }

    fn list(&self) -> Result<Vec<Workspace>, WorkspaceError> {
        self.refuse_framework()?;
        Ok(self
            .list_stored()?
            .into_iter()
            .map(|stored| stored.workspace)
            .collect())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct StoredGuest {
    workspace: Workspace,
    restore: Option<GoldenSnapshotRestore>,
}

fn validate_spec(spec: &WorkspaceSpec) -> Result<(), WorkspaceError> {
    require_segment("card_id", &spec.card_id)?;
    require_segment("slug", &spec.slug)?;
    require_segment("repo_id", &spec.repo_id)?;
    if spec.base_commit.is_empty() || spec.base_commit.chars().any(char::is_whitespace) {
        return Err(WorkspaceError::invalid(
            "base_commit must be a non-empty rev with no whitespace",
        ));
    }
    if !spec.repo_path.is_dir() {
        return Err(WorkspaceError::invalid(format!(
            "repo {} is not a directory",
            spec.repo_path.display()
        )));
    }
    Ok(())
}

fn require_segment(kind: &str, value: &str) -> Result<(), WorkspaceError> {
    let forbidden = ['/', '\\', '\0', ' ', '\n', '\r', '\t'];
    let ok = !value.is_empty()
        && value != "."
        && value != ".."
        && !value.chars().any(|ch| forbidden.contains(&ch));
    if ok {
        Ok(())
    } else {
        Err(WorkspaceError::invalid(format!(
            "{kind} `{value}` cannot be used in a workspace path or branch"
        )))
    }
}

fn preferred_branch(card_id: &str, slug: &str) -> String {
    format!("jarvis/{card_id}-{slug}")
}

fn write_mock_guest(path: &Path) -> Result<(), WorkspaceError> {
    fs::create_dir_all(path).map_err(|source| WorkspaceError::io(path, source))?;
    let marker = path.join(MOCK_LABEL);
    let body = "MOCK\nThis directory is not a Linux guest. Apple Virtualization.framework did not start a VM.\n";
    fs::write(&marker, body).map_err(|source| WorkspaceError::io(&marker, source))?;
    Ok(())
}

fn require_mock_guest(path: &Path) -> Result<(), WorkspaceError> {
    let marker = path.join(MOCK_LABEL);
    let body = fs::read_to_string(&marker).map_err(|source| WorkspaceError::io(&marker, source))?;
    if body.starts_with(MOCK_LABEL) {
        Ok(())
    } else {
        Err(WorkspaceError::invalid(format!(
            "guest at {} is not labeled MOCK",
            path.display()
        )))
    }
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<(), WorkspaceError> {
    let parent = path.parent().ok_or_else(|| {
        WorkspaceError::invalid(format!("record path {} has no parent", path.display()))
    })?;
    fs::create_dir_all(parent).map_err(|source| WorkspaceError::io(parent, source))?;
    let mut body = serde_json::to_vec_pretty(value).map_err(|err| {
        WorkspaceError::invalid(format!("could not serialise {}: {err}", path.display()))
    })?;
    body.push(b'\n');
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, &body).map_err(|source| WorkspaceError::io(&tmp, source))?;
    fs::rename(&tmp, path).map_err(|source| WorkspaceError::io(path, source))?;
    Ok(())
}

fn parse_lifecycle(raw: &str) -> Result<Vec<AppleVzLifecycleEvent>, WorkspaceError> {
    let mut events = Vec::new();
    let mut last_seq = 0_u64;
    for (index, line) in raw.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let event: AppleVzLifecycleEvent = serde_json::from_str(line).map_err(|err| {
            WorkspaceError::invalid(format!("lifecycle line {}: {err}", index + 1))
        })?;
        if event.seq <= last_seq {
            return Err(WorkspaceError::invalid(format!(
                "lifecycle line {} has seq {} which does not increase",
                index + 1,
                event.seq
            )));
        }
        last_seq = event.seq;
        events.push(event);
    }
    Ok(events)
}
