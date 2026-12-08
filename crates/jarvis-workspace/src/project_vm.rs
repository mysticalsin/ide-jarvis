//! Real zero-bloat per-project VM & OS-sandbox supervisor.
//!
//! Auto-tiers across the strongest isolation primitive actually present on the host:
//! 1. macOS Apple Silicon: Apple's native `container` CLI (dedicated Linux microVM via
//!    `Virtualization.framework`, Apache 2.0, zero Docker Desktop required).
//! 2. Linux / macOS OCI: `docker` or `podman` persistent container per project with
//!    `--cap-drop=ALL`, `--security-opt=no-new-privileges`, memory/CPU caps, and
//!    network isolation (`--network=none` by default).
//! 3. Linux zero-daemon kernel sandbox: `bwrap` (Bubblewrap) or `unshare` isolating
//!    mount, PID, UTS, and network namespaces with an empty `/home` tmpfs (~10ms boot).
//! 4. macOS zero-dependency kernel sandbox: `/usr/bin/sandbox-exec` (Seatbelt) confining
//!    writes to the project root and denying reads of `~/.ssh`, `~/.aws`, `~/.gnupg`.
//!
//! Security boundary:
//! - Every sandboxed command runs with a cleared environment (`env_clear()` / `--clearenv`);
//!   host API keys, cloud credentials, and Git tokens are NEVER placed inside VM env.
//! - Outbound egress defaults to `Offline`; `check_egress_url` blocks cloud metadata
//!   endpoints (`169.254.169.254`, `metadata.google.internal`) and private RFC1918 IPs.

use crate::WorkspaceError;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

const MAX_EXEC_OUTPUT_BYTES: usize = 65_536;
const MAX_SNAPSHOT_FILE_BYTES: u64 = 2 * 1024 * 1024;
const SKIP_SNAPSHOT_DIRS: &[&str] = &[
    ".git",
    "target",
    "node_modules",
    "dist",
    "build",
    ".next",
    ".venv",
    "__pycache__",
    ".cache",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VmBackendKind {
    AppleContainer,
    StrandsBox,
    Docker,
    Podman,
    LinuxBwrap,
    LinuxUnshare,
    MacosSeatbelt,
}

impl VmBackendKind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AppleContainer => "apple_container",
            Self::StrandsBox => "strands_box",
            Self::Docker => "docker",
            Self::Podman => "podman",
            Self::LinuxBwrap => "bwrap",
            Self::LinuxUnshare => "unshare",
            Self::MacosSeatbelt => "sandbox_exec",
        }
    }

    #[must_use]
    pub fn display_name(self) -> &'static str {
        match self {
            Self::AppleContainer => "Apple Container microVM",
            Self::StrandsBox => "Strands Box (Dogwood Policy)",
            Self::Docker => "Docker OCI VM",
            Self::Podman => "Podman OCI Sandbox",
            Self::LinuxBwrap => "Linux Namespace VM (bwrap)",
            Self::LinuxUnshare => "Linux User Namespace (unshare)",
            Self::MacosSeatbelt => "macOS Seatbelt Sandbox",
        }
    }

    #[must_use]
    pub fn isolation_tier(self) -> &'static str {
        match self {
            Self::AppleContainer => "microvm",
            Self::StrandsBox => "policy_sandbox",
            Self::Docker | Self::Podman => "oci_container",
            Self::LinuxBwrap | Self::LinuxUnshare => "kernel_namespace",
            Self::MacosSeatbelt => "seatbelt_sandbox",
        }
    }

    #[must_use]
    pub fn parse_opt(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "apple_container" | "apple-container" | "apple_vz" | "vz" => Some(Self::AppleContainer),
            "strands_box" | "strands-box" | "box" | "strands" => Some(Self::StrandsBox),
            "docker" => Some(Self::Docker),
            "podman" => Some(Self::Podman),
            "bwrap" | "linux_bwrap" | "bubblewrap" => Some(Self::LinuxBwrap),
            "unshare" | "linux_unshare" => Some(Self::LinuxUnshare),
            "sandbox_exec" | "macos_seatbelt" | "seatbelt" => Some(Self::MacosSeatbelt),
            _ => None,
        }
    }
}

/// Discovery status of `strands-agents/box` Box Core (`box` / `strands-box`) on this host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StrandsBoxProbe {
    pub available: bool,
    pub binary_path: Option<PathBuf>,
    pub version: Option<String>,
    pub helpers_ok: bool,
    pub missing_helpers: Vec<String>,
    pub overridden_by_env: bool,
    pub detail: String,
}

/// Outbound credential injection reference in `box.toml` (`[egress.<name>]`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StrandsBoxSecretRef {
    pub name: String,
    pub destinations: Vec<String>,
    pub env_var: String,
}

/// Complete specification used to generate strict Strands Box `box.toml` and Dogwood `policy.dw`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StrandsBoxConfigSpec {
    pub name: String,
    pub box_dir: PathBuf,
    pub policy_path: PathBuf,
    pub workspace_root: PathBuf,
    pub command: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub read_paths: Vec<PathBuf>,
    pub write_paths: Vec<PathBuf>,
    pub deny_paths: Vec<PathBuf>,
    pub egress_mode: EgressMode,
    pub allowed_hosts: Vec<String>,
    pub secrets: Vec<StrandsBoxSecretRef>,
    pub forbid_env_reads: bool,
    pub forbid_deletes: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum EgressMode {
    #[default]
    Offline,
    Allowlist,
    Bridge,
}

impl EgressMode {
    #[must_use]
    pub fn parse_opt(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "offline" | "none" | "deny" => Some(Self::Offline),
            "allowlist" | "proxy" => Some(Self::Allowlist),
            "bridge" | "open" => Some(Self::Bridge),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectVmState {
    Running,
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VmRuntimeProbe {
    pub backend: VmBackendKind,
    pub id: String,
    pub label: String,
    pub isolation_tier: String,
    pub available: bool,
    pub recommended: bool,
    pub zero_daemon: bool,
    pub version: Option<String>,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VmSnapshot {
    pub id: String,
    pub label: String,
    pub created_at_ms: u64,
    pub file_count: usize,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectVmRecord {
    pub project_id: String,
    pub workspace_root: PathBuf,
    pub backend: VmBackendKind,
    pub backend_label: String,
    pub isolation_tier: String,
    pub state: ProjectVmState,
    pub egress_mode: EgressMode,
    pub allowed_hosts: Vec<String>,
    pub memory_mb: u32,
    pub cpus: u32,
    pub image: String,
    pub container_name: Option<String>,
    pub hostname: String,
    pub started_at_ms: u64,
    pub updated_at_ms: u64,
    pub exec_count: u64,
    pub secrets_isolated: bool,
    pub home_isolated: bool,
    pub snapshots: Vec<VmSnapshot>,
}

#[derive(Debug, Clone)]
pub struct ProjectVmStartSpec {
    pub project_id: String,
    pub workspace_root: PathBuf,
    pub preferred_backend: Option<VmBackendKind>,
    pub egress_mode: EgressMode,
    pub allowed_hosts: Vec<String>,
    pub memory_mb: u32,
    pub cpus: u32,
    pub image: String,
}

impl ProjectVmStartSpec {
    #[must_use]
    pub fn default_for(project_id: impl Into<String>, workspace_root: PathBuf) -> Self {
        Self {
            project_id: project_id.into(),
            workspace_root,
            preferred_backend: None,
            egress_mode: EgressMode::Offline,
            allowed_hosts: vec![
                "crates.io".to_string(),
                "registry.npmjs.org".to_string(),
                "pypi.org".to_string(),
                "github.com".to_string(),
            ],
            memory_mb: 2048,
            cpus: 2,
            image: "debian:bookworm-slim".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VmExecOutput {
    pub project_id: String,
    pub backend: VmBackendKind,
    pub backend_label: String,
    pub isolation_tier: String,
    pub egress_mode: EgressMode,
    pub isolated: bool,
    pub secrets_cleared: bool,
    pub command: String,
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VmShellCommand {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub backend: VmBackendKind,
    pub clear_env: bool,
    pub env: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EgressCheckResult {
    pub allowed: bool,
    pub host: String,
    pub egress_mode: EgressMode,
    pub reason: String,
}

/// Persistent per-project VM & sandbox supervisor rooted at `data_dir/vms/`.
#[derive(Debug, Clone)]
pub struct ProjectVmSupervisor {
    data_dir: PathBuf,
}

impl ProjectVmSupervisor {
    #[must_use]
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
        }
    }

    fn vms_dir(&self) -> PathBuf {
        self.data_dir.join("vms")
    }

    fn project_dir(&self, project_id: &str) -> Result<PathBuf, WorkspaceError> {
        let slug = sanitize_slug(project_id)?;
        Ok(self.vms_dir().join(slug))
    }

    fn state_path(&self, project_id: &str) -> Result<PathBuf, WorkspaceError> {
        Ok(self.project_dir(project_id)?.join("state.json"))
    }

    fn snapshots_dir(&self, project_id: &str) -> Result<PathBuf, WorkspaceError> {
        Ok(self.project_dir(project_id)?.join("snapshots"))
    }

    /// Probes every zero-bloat VM & OS-sandbox runtime actually runnable on this host.
    #[must_use]
    pub fn probe_backends() -> Vec<VmRuntimeProbe> {
        let os = std::env::consts::OS;
        let arch = std::env::consts::ARCH;

        let mut probes = Vec::new();

        // 1. Apple native Containerization microVM (macOS Apple Silicon)
        let apple_ver = if os == "macos" && arch == "aarch64" {
            probe_binary_version("container", &["--version"])
        } else {
            None
        };
        probes.push(VmRuntimeProbe {
            backend: VmBackendKind::AppleContainer,
            id: VmBackendKind::AppleContainer.as_str().to_string(),
            label: VmBackendKind::AppleContainer.display_name().to_string(),
            isolation_tier: VmBackendKind::AppleContainer.isolation_tier().to_string(),
            available: apple_ver.is_some(),
            recommended: false,
            zero_daemon: false,
            version: apple_ver.clone(),
            detail: if apple_ver.is_some() {
                "Dedicated sub-second Linux microVM per project via Apple Virtualization.framework"
                    .to_string()
            } else if os == "macos" {
                "Install Apple `container` CLI (github.com/apple/container) for native microVMs"
                    .to_string()
            } else {
                "macOS Apple Silicon only".to_string()
            },
        });

        // 2. Linux Bubblewrap zero-daemon kernel namespaces
        let bwrap_ver = if os == "linux" {
            probe_bwrap_live()
        } else {
            None
        };
        probes.push(VmRuntimeProbe {
            backend: VmBackendKind::LinuxBwrap,
            id: VmBackendKind::LinuxBwrap.as_str().to_string(),
            label: VmBackendKind::LinuxBwrap.display_name().to_string(),
            isolation_tier: VmBackendKind::LinuxBwrap.isolation_tier().to_string(),
            available: bwrap_ver.is_some(),
            recommended: false,
            zero_daemon: true,
            version: bwrap_ver.clone(),
            detail: if bwrap_ver.is_some() {
                "Zero-daemon Linux mount/PID/UTS/net namespace isolation (~10ms boot, empty /home)"
                    .to_string()
            } else if os == "linux" {
                "bwrap unavailable or user namespaces restricted".to_string()
            } else {
                "Linux only".to_string()
            },
        });

        // 3. Docker OCI daemon
        let docker_ver = probe_docker_daemon("docker");
        probes.push(VmRuntimeProbe {
            backend: VmBackendKind::Docker,
            id: VmBackendKind::Docker.as_str().to_string(),
            label: VmBackendKind::Docker.display_name().to_string(),
            isolation_tier: VmBackendKind::Docker.isolation_tier().to_string(),
            available: docker_ver.is_some(),
            recommended: false,
            zero_daemon: false,
            version: docker_ver.clone(),
            detail: if docker_ver.is_some() {
                "Persistent per-project OCI container with dropped caps, cgroup limits, and isolated net"
                    .to_string()
            } else {
                "Docker daemon not running or not installed".to_string()
            },
        });

        // 4. Podman rootless OCI
        let podman_ver = probe_binary_version("podman", &["--version"]);
        probes.push(VmRuntimeProbe {
            backend: VmBackendKind::Podman,
            id: VmBackendKind::Podman.as_str().to_string(),
            label: VmBackendKind::Podman.display_name().to_string(),
            isolation_tier: VmBackendKind::Podman.isolation_tier().to_string(),
            available: podman_ver.is_some(),
            recommended: false,
            zero_daemon: true,
            version: podman_ver.clone(),
            detail: if podman_ver.is_some() {
                "Daemonless rootless OCI container per project".to_string()
            } else {
                "Podman not installed".to_string()
            },
        });

        // 5. Linux raw kernel `unshare` (zero external binaries)
        let unshare_ok = if os == "linux" {
            probe_unshare_live()
        } else {
            false
        };
        probes.push(VmRuntimeProbe {
            backend: VmBackendKind::LinuxUnshare,
            id: VmBackendKind::LinuxUnshare.as_str().to_string(),
            label: VmBackendKind::LinuxUnshare.display_name().to_string(),
            isolation_tier: VmBackendKind::LinuxUnshare.isolation_tier().to_string(),
            available: unshare_ok,
            recommended: false,
            zero_daemon: true,
            version: unshare_ok.then(|| "kernel-userns".to_string()),
            detail: if unshare_ok {
                "Zero-dependency Linux kernel user/PID/net namespaces via util-linux unshare"
                    .to_string()
            } else {
                "Linux user namespaces unavailable".to_string()
            },
        });

        // 6. macOS built-in Seatbelt sandbox-exec
        let seatbelt_ok = os == "macos" && Path::new("/usr/bin/sandbox-exec").exists();
        probes.push(VmRuntimeProbe {
            backend: VmBackendKind::MacosSeatbelt,
            id: VmBackendKind::MacosSeatbelt.as_str().to_string(),
            label: VmBackendKind::MacosSeatbelt.display_name().to_string(),
            isolation_tier: VmBackendKind::MacosSeatbelt.isolation_tier().to_string(),
            available: seatbelt_ok,
            recommended: false,
            zero_daemon: true,
            version: seatbelt_ok.then(|| "seatbelt".to_string()),
            detail: if seatbelt_ok {
                "Built-in macOS Seatbelt profile confining writes to project root and blocking ~/.ssh"
                    .to_string()
            } else {
                "macOS only".to_string()
            },
        });

        // 7. Strands Agents Box (`strands-agents/box`) with Dogwood Policy + Credential Proxy
        let sb = probe_strands_box_details();
        probes.push(VmRuntimeProbe {
            backend: VmBackendKind::StrandsBox,
            id: VmBackendKind::StrandsBox.as_str().to_string(),
            label: VmBackendKind::StrandsBox.display_name().to_string(),
            isolation_tier: VmBackendKind::StrandsBox.isolation_tier().to_string(),
            available: sb.available,
            recommended: false,
            zero_daemon: true,
            version: sb.version.clone(),
            detail: sb.detail,
        });

        // Mark single best recommended backend according to auto-tiering priority:
        // macOS: AppleContainer -> StrandsBox -> Docker -> Podman -> MacosSeatbelt
        // Linux: LinuxBwrap -> StrandsBox -> Podman -> Docker -> LinuxUnshare
        let priority: &[VmBackendKind] = if os == "macos" {
            &[
                VmBackendKind::AppleContainer,
                VmBackendKind::StrandsBox,
                VmBackendKind::Docker,
                VmBackendKind::Podman,
                VmBackendKind::MacosSeatbelt,
            ]
        } else {
            &[
                VmBackendKind::LinuxBwrap,
                VmBackendKind::StrandsBox,
                VmBackendKind::Podman,
                VmBackendKind::Docker,
                VmBackendKind::LinuxUnshare,
            ]
        };

        for wanted in priority {
            if let Some(entry) = probes
                .iter_mut()
                .find(|p| p.backend == *wanted && p.available)
            {
                entry.recommended = true;
                break;
            }
        }

        probes
    }

    /// Selects the preferred backend if available, otherwise the best recommended host runtime.
    pub fn select_backend(
        preferred: Option<VmBackendKind>,
    ) -> Result<VmBackendKind, WorkspaceError> {
        let probes = Self::probe_backends();
        if let Some(wanted) = preferred {
            if probes.iter().any(|p| p.backend == wanted && p.available) {
                return Ok(wanted);
            }
            return Err(WorkspaceError::unavailable(format!(
                "requested VM backend `{}` is not available on this host",
                wanted.as_str()
            )));
        }
        probes
            .iter()
            .find(|p| p.recommended && p.available)
            .or_else(|| probes.iter().find(|p| p.available))
            .map(|p| p.backend)
            .ok_or_else(|| {
                WorkspaceError::unavailable(
                    "no supported VM or OS sandbox runtime (Apple container, bwrap, docker, podman, unshare, or sandbox-exec) was found on this host",
                )
            })
    }

    pub fn load(&self, project_id: &str) -> Result<Option<ProjectVmRecord>, WorkspaceError> {
        let path = self.state_path(project_id)?;
        if !path.exists() {
            return Ok(None);
        }
        let raw = fs::read_to_string(&path).map_err(|e| WorkspaceError::io(&path, e))?;
        let record: ProjectVmRecord = serde_json::from_str(&raw).map_err(|e| {
            WorkspaceError::invalid(format!("corrupt VM state for {project_id}: {e}"))
        })?;
        Ok(Some(record))
    }

    pub fn list(&self) -> Result<Vec<ProjectVmRecord>, WorkspaceError> {
        let dir = self.vms_dir();
        if !dir.exists() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for entry in fs::read_dir(&dir).map_err(|e| WorkspaceError::io(&dir, e))? {
            let entry = entry.map_err(|e| WorkspaceError::io(&dir, e))?;
            let state = entry.path().join("state.json");
            if state.is_file() {
                if let Ok(raw) = fs::read_to_string(&state) {
                    if let Ok(rec) = serde_json::from_str::<ProjectVmRecord>(&raw) {
                        out.push(rec);
                    }
                }
            }
        }
        out.sort_by(|a, b| a.project_id.cmp(&b.project_id));
        Ok(out)
    }

    fn save(&self, record: &ProjectVmRecord) -> Result<(), WorkspaceError> {
        let dir = self.project_dir(&record.project_id)?;
        fs::create_dir_all(&dir).map_err(|e| WorkspaceError::io(&dir, e))?;
        let path = dir.join("state.json");
        let tmp = dir.join("state.json.tmp");
        let encoded = serde_json::to_string_pretty(record)
            .map_err(|e| WorkspaceError::invalid(format!("serialize VM state: {e}")))?;
        fs::write(&tmp, encoded).map_err(|e| WorkspaceError::io(&tmp, e))?;
        fs::rename(&tmp, &path).map_err(|e| WorkspaceError::io(&path, e))?;
        Ok(())
    }

    /// Boots or ensures a live isolated VM / sandbox for `spec.project_id`.
    pub fn start(&self, spec: &ProjectVmStartSpec) -> Result<ProjectVmRecord, WorkspaceError> {
        let slug = sanitize_slug(&spec.project_id)?;
        if !spec.workspace_root.is_dir() {
            return Err(WorkspaceError::invalid(format!(
                "workspace root does not exist: {}",
                spec.workspace_root.display()
            )));
        }
        let canonical_root =
            fs::canonicalize(&spec.workspace_root).unwrap_or_else(|_| spec.workspace_root.clone());
        let backend = Self::select_backend(spec.preferred_backend)?;
        let now = now_ms();
        let hostname = format!("jarvis-{slug}");
        let existing = self.load(&spec.project_id)?;

        // If switching away from an existing running container, clean up the old container first.
        if let Some(prev) = &existing {
            if prev.state == ProjectVmState::Running
                && (prev.backend != backend
                    || prev.egress_mode != spec.egress_mode
                    || prev.workspace_root != canonical_root)
            {
                if let Some(cname) = &prev.container_name {
                    let _ = stop_oci_container(prev.backend, cname);
                }
            }
        }

        let scope_tag = short_path_hash(&self.data_dir);
        let container_name = match backend {
            VmBackendKind::Docker | VmBackendKind::Podman => {
                let cname = format!("jarvis-vm-{slug}-{scope_tag}");
                ensure_oci_container(
                    backend,
                    &cname,
                    &canonical_root,
                    &spec.image,
                    spec.memory_mb,
                    spec.cpus,
                    spec.egress_mode,
                    &hostname,
                )?;
                Some(cname)
            }
            VmBackendKind::AppleContainer => {
                let cname = format!("jarvis-vm-{slug}-{scope_tag}");
                ensure_apple_container(
                    &cname,
                    &canonical_root,
                    &spec.image,
                    spec.memory_mb,
                    spec.cpus,
                    spec.egress_mode,
                )?;
                Some(cname)
            }
            VmBackendKind::StrandsBox => {
                let probe = probe_strands_box_details();
                if !probe.available {
                    return Err(WorkspaceError::unavailable(format!(
                        "Strands Box unavailable: {}",
                        probe.detail
                    )));
                }
                let strands_dir = self.project_dir(&spec.project_id)?.join("strands-box");
                fs::create_dir_all(&strands_dir)
                    .map_err(|e| WorkspaceError::io(&strands_dir, e))?;
                let shell_cmd = default_strands_shell_bin();
                let spec_cfg = strands_vm_config_spec(
                    &strands_dir,
                    &slug,
                    &canonical_root,
                    vec![shell_cmd, "-i".to_string()],
                    spec.egress_mode,
                    &spec.allowed_hosts,
                    false,
                    &spec.project_id,
                )?;
                let policy_dw = generate_strands_box_policy(&spec_cfg);
                fs::write(&spec_cfg.policy_path, &policy_dw)
                    .map_err(|e| WorkspaceError::io(&spec_cfg.policy_path, e))?;
                let toml_text =
                    generate_strands_box_toml(&spec_cfg).map_err(WorkspaceError::invalid)?;
                let toml_path = strands_dir.join("box.toml");
                fs::write(&toml_path, toml_text).map_err(|e| WorkspaceError::io(&toml_path, e))?;
                None
            }
            VmBackendKind::LinuxBwrap
            | VmBackendKind::LinuxUnshare
            | VmBackendKind::MacosSeatbelt => None,
        };

        let record = ProjectVmRecord {
            project_id: spec.project_id.clone(),
            workspace_root: canonical_root,
            backend,
            backend_label: backend.display_name().to_string(),
            isolation_tier: backend.isolation_tier().to_string(),
            state: ProjectVmState::Running,
            egress_mode: spec.egress_mode,
            allowed_hosts: spec.allowed_hosts.clone(),
            memory_mb: spec.memory_mb.clamp(256, 32_768),
            cpus: spec.cpus.clamp(1, 32),
            image: spec.image.clone(),
            container_name,
            hostname,
            started_at_ms: existing.as_ref().map_or(now, |e| e.started_at_ms),
            updated_at_ms: now,
            exec_count: existing.as_ref().map_or(0, |e| e.exec_count),
            secrets_isolated: true,
            home_isolated: matches!(
                backend,
                VmBackendKind::AppleContainer
                    | VmBackendKind::StrandsBox
                    | VmBackendKind::Docker
                    | VmBackendKind::Podman
                    | VmBackendKind::LinuxBwrap
                    | VmBackendKind::MacosSeatbelt
            ),
            snapshots: existing.map_or_else(Vec::new, |e| e.snapshots),
        };
        self.save(&record)?;
        Ok(record)
    }

    /// Stops a running project VM without destroying workspace files or snapshots.
    pub fn stop(&self, project_id: &str) -> Result<ProjectVmRecord, WorkspaceError> {
        let mut record = self
            .load(project_id)?
            .ok_or_else(|| WorkspaceError::NotFound {
                id: project_id.to_string(),
            })?;
        if let Some(cname) = &record.container_name {
            let _ = stop_oci_container(record.backend, cname);
        }
        record.state = ProjectVmState::Stopped;
        record.updated_at_ms = now_ms();
        self.save(&record)?;
        Ok(record)
    }

    /// Executes a shell command strictly inside the project's isolated VM/sandbox.
    ///
    /// Automatically boots the project VM with the best available host backend if none
    /// was started yet. Host credentials are NEVER passed into the child environment.
    pub fn exec(
        &self,
        project_id: &str,
        workspace_root_fallback: &Path,
        command: &str,
    ) -> Result<VmExecOutput, WorkspaceError> {
        let trimmed = command.trim();
        if trimmed.is_empty() {
            return Err(WorkspaceError::invalid("command cannot be empty"));
        }
        let mut record = self.ensure_running(project_id, workspace_root_fallback)?;
        let project_vm_dir = self.project_dir(project_id)?;

        let started = Instant::now();
        let output = run_command_in_record(&project_vm_dir, &record, trimmed)?;
        let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);

        record.exec_count = record.exec_count.saturating_add(1);
        record.updated_at_ms = now_ms();
        let _ = self.save(&record);

        Ok(VmExecOutput {
            project_id: record.project_id,
            backend: record.backend,
            backend_label: record.backend_label,
            isolation_tier: record.isolation_tier,
            egress_mode: record.egress_mode,
            isolated: true,
            secrets_cleared: true,
            command: trimmed.to_string(),
            exit_code: output.status.code().unwrap_or(-1),
            stdout: truncate_utf8(&output.stdout, MAX_EXEC_OUTPUT_BYTES),
            stderr: truncate_utf8(&output.stderr, MAX_EXEC_OUTPUT_BYTES),
            duration_ms,
        })
    }

    /// Same as [`Self::exec`], but every stdout/stderr line is handed to `on_line` the
    /// moment the command writes it. `cancel` is polled about every 50ms; returning
    /// `true` kills the command (the output then reports exit code -1 or the signal).
    pub fn exec_streaming(
        &self,
        project_id: &str,
        workspace_root_fallback: &Path,
        command: &str,
        on_line: &mut dyn FnMut(VmStream, &str),
        cancel: &dyn Fn() -> bool,
    ) -> Result<VmExecOutput, WorkspaceError> {
        let trimmed = command.trim();
        if trimmed.is_empty() {
            return Err(WorkspaceError::invalid("command cannot be empty"));
        }
        let mut record = self.ensure_running(project_id, workspace_root_fallback)?;
        let project_vm_dir = self.project_dir(project_id)?;
        let started = Instant::now();
        let (exit_code, stdout, stderr, _cancelled) =
            run_command_streaming(&project_vm_dir, &record, trimmed, on_line, cancel)?;
        let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        record.exec_count = record.exec_count.saturating_add(1);
        record.updated_at_ms = now_ms();
        let _ = self.save(&record);
        Ok(VmExecOutput {
            project_id: record.project_id,
            backend: record.backend,
            backend_label: record.backend_label,
            isolation_tier: record.isolation_tier,
            egress_mode: record.egress_mode,
            isolated: true,
            secrets_cleared: true,
            command: trimmed.to_string(),
            exit_code,
            stdout: truncate_utf8(&stdout, MAX_EXEC_OUTPUT_BYTES),
            stderr: truncate_utf8(&stderr, MAX_EXEC_OUTPUT_BYTES),
            duration_ms,
        })
    }

    fn ensure_running(
        &self,
        project_id: &str,
        workspace_root_fallback: &Path,
    ) -> Result<ProjectVmRecord, WorkspaceError> {
        match self.load(project_id)? {
            Some(rec) if rec.state == ProjectVmState::Running => Ok(rec),
            Some(rec) => {
                let spec = ProjectVmStartSpec {
                    project_id: rec.project_id,
                    workspace_root: rec.workspace_root,
                    preferred_backend: Some(rec.backend),
                    egress_mode: rec.egress_mode,
                    allowed_hosts: rec.allowed_hosts,
                    memory_mb: rec.memory_mb,
                    cpus: rec.cpus,
                    image: rec.image,
                };
                self.start(&spec)
            }
            None => self.start(&ProjectVmStartSpec::default_for(
                project_id,
                workspace_root_fallback.to_path_buf(),
            )),
        }
    }

    /// Builds an interactive PTY spawn specification running directly inside the project VM.
    pub fn interactive_shell_command(
        &self,
        project_id: &str,
        workspace_root_fallback: &Path,
    ) -> Result<VmShellCommand, WorkspaceError> {
        let record = match self.load(project_id)? {
            Some(rec) if rec.state == ProjectVmState::Running => rec,
            _ => self.start(&ProjectVmStartSpec::default_for(
                project_id,
                workspace_root_fallback.to_path_buf(),
            ))?,
        };

        let safe_env = sanitized_vm_env(&record);

        match record.backend {
            VmBackendKind::Docker | VmBackendKind::Podman => {
                let bin = if record.backend == VmBackendKind::Docker {
                    "docker"
                } else {
                    "podman"
                };
                let cname = record
                    .container_name
                    .clone()
                    .unwrap_or_else(|| format!("jarvis-vm-{}", record.project_id));
                Ok(VmShellCommand {
                    program: bin.to_string(),
                    args: vec![
                        "exec".into(),
                        "-it".into(),
                        "-w".into(),
                        "/workspace".into(),
                        "-e".into(),
                        "JARVIS_VM=1".into(),
                        "-e".into(),
                        format!("JARVIS_PROJECT={}", record.project_id),
                        "-e".into(),
                        format!("JARVIS_VM_BACKEND={}", record.backend.as_str()),
                        "-e".into(),
                        "TERM=xterm-256color".into(),
                        cname,
                        "/bin/sh".into(),
                    ],
                    cwd: record.workspace_root,
                    backend: record.backend,
                    clear_env: false,
                    // Preserve host HOME / XDG_RUNTIME_DIR / DOCKER_HOST for the host CLI
                    // (rootless Podman looks up containers under $HOME/.local/share/containers);
                    // the container itself enforces an isolated env via the `-e` flags above.
                    env: Vec::new(),
                })
            }
            VmBackendKind::AppleContainer => {
                let cname = record
                    .container_name
                    .clone()
                    .unwrap_or_else(|| format!("jarvis-vm-{}", record.project_id));
                Ok(VmShellCommand {
                    program: "container".to_string(),
                    args: vec!["exec".into(), "-it".into(), cname, "/bin/sh".into()],
                    cwd: record.workspace_root,
                    backend: record.backend,
                    clear_env: false,
                    env: Vec::new(),
                })
            }
            VmBackendKind::StrandsBox => {
                let bin = find_strands_box_bin().ok_or_else(|| {
                    WorkspaceError::unavailable(
                        "Strands Box binary not found (~/.strands/box-core/box)",
                    )
                })?;
                let strands_dir = self.project_dir(project_id)?.join("strands-box");
                fs::create_dir_all(&strands_dir)
                    .map_err(|e| WorkspaceError::io(&strands_dir, e))?;
                let slug = sanitize_slug(project_id)?;
                let shell_bin = default_strands_shell_bin();
                let spec_cfg = strands_vm_config_spec(
                    &strands_dir,
                    &slug,
                    &record.workspace_root,
                    vec![shell_bin, "-i".to_string()],
                    record.egress_mode,
                    &record.allowed_hosts,
                    false,
                    &record.project_id,
                )?;
                let policy_dw = generate_strands_box_policy(&spec_cfg);
                fs::write(&spec_cfg.policy_path, &policy_dw)
                    .map_err(|e| WorkspaceError::io(&spec_cfg.policy_path, e))?;
                let toml_text =
                    generate_strands_box_toml(&spec_cfg).map_err(WorkspaceError::invalid)?;
                let shell_toml = strands_dir.join("shell.toml");
                fs::write(&shell_toml, toml_text)
                    .map_err(|e| WorkspaceError::io(&shell_toml, e))?;
                Ok(VmShellCommand {
                    program: bin.display().to_string(),
                    args: vec![
                        "run".into(),
                        "--config".into(),
                        shell_toml.display().to_string(),
                    ],
                    cwd: record.workspace_root,
                    backend: record.backend,
                    clear_env: true,
                    env: vec![
                        ("BOX_TELEMETRY".into(), "0".into()),
                        ("DO_NOT_TRACK".into(), "1".into()),
                    ],
                })
            }
            VmBackendKind::LinuxBwrap => {
                let shell = if Path::new("/bin/bash").exists() {
                    "/bin/bash"
                } else {
                    "/bin/sh"
                };
                let mut args = build_bwrap_args(&record);
                args.push("--".into());
                args.push(shell.into());
                args.push("-i".into());
                Ok(VmShellCommand {
                    program: "bwrap".to_string(),
                    args,
                    cwd: record.workspace_root,
                    backend: record.backend,
                    clear_env: true,
                    env: safe_env,
                })
            }
            VmBackendKind::LinuxUnshare => {
                let shell = if Path::new("/bin/bash").exists() {
                    "/bin/bash"
                } else {
                    "/bin/sh"
                };
                let mut args = build_unshare_args(&record);
                args.push(shell.into());
                args.push("-i".into());
                Ok(VmShellCommand {
                    program: "unshare".to_string(),
                    args,
                    cwd: record.workspace_root,
                    backend: record.backend,
                    clear_env: true,
                    env: safe_env,
                })
            }
            VmBackendKind::MacosSeatbelt => {
                let profile = build_seatbelt_profile(&record);
                let shell = if Path::new("/bin/zsh").exists() {
                    "/bin/zsh"
                } else {
                    "/bin/sh"
                };
                Ok(VmShellCommand {
                    program: "/usr/bin/sandbox-exec".to_string(),
                    args: vec!["-p".into(), profile, shell.into(), "-i".into()],
                    cwd: record.workspace_root,
                    backend: record.backend,
                    clear_env: true,
                    env: safe_env,
                })
            }
        }
    }

    /// Creates a real filesystem checkpoint snapshot of the project VM workspace.
    pub fn create_snapshot(
        &self,
        project_id: &str,
        workspace_root_fallback: &Path,
        label: &str,
    ) -> Result<VmSnapshot, WorkspaceError> {
        let mut record = match self.load(project_id)? {
            Some(rec) => rec,
            None => self.start(&ProjectVmStartSpec::default_for(
                project_id,
                workspace_root_fallback.to_path_buf(),
            ))?,
        };
        let now = now_ms();
        let snap_id = format!("snap-{now}");
        let snap_root = self.snapshots_dir(project_id)?.join(&snap_id);
        fs::create_dir_all(&snap_root).map_err(|e| WorkspaceError::io(&snap_root, e))?;

        let mut file_count = 0usize;
        let mut total_bytes = 0u64;
        copy_workspace_tree(
            &record.workspace_root,
            &record.workspace_root,
            &snap_root,
            &mut file_count,
            &mut total_bytes,
        )?;

        let snap = VmSnapshot {
            id: snap_id,
            label: if label.trim().is_empty() {
                "Checkpoint".to_string()
            } else {
                label.trim().to_string()
            },
            created_at_ms: now,
            file_count,
            total_bytes,
        };
        record.snapshots.insert(0, snap.clone());
        record.snapshots.truncate(20);
        record.updated_at_ms = now;
        self.save(&record)?;
        Ok(snap)
    }

    /// Restores tracked workspace files from a previously captured VM snapshot.
    pub fn restore_snapshot(
        &self,
        project_id: &str,
        snapshot_id: &str,
    ) -> Result<(ProjectVmRecord, usize), WorkspaceError> {
        let mut record = self
            .load(project_id)?
            .ok_or_else(|| WorkspaceError::NotFound {
                id: project_id.to_string(),
            })?;
        if !record.snapshots.iter().any(|s| s.id == snapshot_id) {
            return Err(WorkspaceError::NotFound {
                id: snapshot_id.to_string(),
            });
        }
        let snap_root = self.snapshots_dir(project_id)?.join(snapshot_id);
        if !snap_root.is_dir() {
            return Err(WorkspaceError::NotFound {
                id: snapshot_id.to_string(),
            });
        }

        // Collect snapshot relative file paths and overwrite cleanly in workspace_root.
        let mut snap_files = BTreeSet::new();
        let mut restored = 0usize;
        restore_tree(
            &snap_root,
            &snap_root,
            &record.workspace_root,
            &mut snap_files,
            &mut restored,
        )?;
        // Remove any extra non-skipped files created after the snapshot so state matches cleanly.
        prune_extra_files(&record.workspace_root, &record.workspace_root, &snap_files)?;

        record.updated_at_ms = now_ms();
        self.save(&record)?;
        Ok((record, restored))
    }

    /// Evaluates host-side SSRF & egress allowlist policy for an outbound URL or host.
    pub fn check_egress_url(
        &self,
        project_id: &str,
        raw_url_or_host: &str,
    ) -> Result<EgressCheckResult, WorkspaceError> {
        let record = self.load(project_id)?;
        let mode = record
            .as_ref()
            .map_or(EgressMode::Offline, |r| r.egress_mode);
        let allowed_hosts = record
            .as_ref()
            .map(|r| r.allowed_hosts.clone())
            .unwrap_or_default();
        Ok(evaluate_egress(mode, &allowed_hosts, raw_url_or_host))
    }
}

/// Pure host-side egress policy evaluator blocking cloud metadata & private RFC1918 targets.
#[must_use]
pub fn evaluate_egress(
    mode: EgressMode,
    allowed_hosts: &[String],
    raw_url_or_host: &str,
) -> EgressCheckResult {
    let host = extract_host(raw_url_or_host);
    if host.is_empty() {
        return EgressCheckResult {
            allowed: false,
            host,
            egress_mode: mode,
            reason: "empty or invalid target host".to_string(),
        };
    }

    let lower = host.to_ascii_lowercase();
    // Always block cloud metadata endpoints regardless of egress mode.
    if lower == "169.254.169.254"
        || lower == "metadata.google.internal"
        || lower == "metadata.goog"
        || lower == "fd00:ec2::254"
        || lower == "100.100.100.200"
    {
        return EgressCheckResult {
            allowed: false,
            host,
            egress_mode: mode,
            reason: "cloud instance metadata endpoint is permanently blocked".to_string(),
        };
    }

    if let Ok(ip) = lower.parse::<IpAddr>() {
        if is_private_or_link_local(ip) {
            return EgressCheckResult {
                allowed: false,
                host,
                egress_mode: mode,
                reason: "private, loopback, or link-local IP blocked by host-side SSRF guard"
                    .to_string(),
            };
        }
    } else if lower == "localhost" || lower.ends_with(".local") || lower.ends_with(".internal") {
        return EgressCheckResult {
            allowed: false,
            host,
            egress_mode: mode,
            reason: "local/internal hostname blocked by host-side SSRF guard".to_string(),
        };
    }

    match mode {
        EgressMode::Offline => EgressCheckResult {
            allowed: false,
            host,
            egress_mode: mode,
            reason: "project VM is in Offline egress mode (zero outbound network)".to_string(),
        },
        EgressMode::Allowlist => {
            let matched = allowed_hosts.iter().any(|allowed| {
                let a = allowed.trim().to_ascii_lowercase();
                !a.is_empty() && (lower == a || lower.ends_with(&format!(".{a}")))
            });
            EgressCheckResult {
                allowed: matched,
                host,
                egress_mode: mode,
                reason: if matched {
                    "host matches project egress allowlist".to_string()
                } else {
                    "host is not in project egress allowlist".to_string()
                },
            }
        }
        EgressMode::Bridge => EgressCheckResult {
            allowed: true,
            host,
            egress_mode: mode,
            reason: "public host allowed in Bridge mode (metadata & private IPs still blocked)"
                .to_string(),
        },
    }
}

fn is_private_or_link_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || (a == 100 && (64..=127).contains(&b))
        }
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                || (v6.segments()[0] & 0xffc0) == 0xfe80
        }
    }
}

fn extract_host(raw: &str) -> String {
    let trimmed = raw.trim();
    let without_scheme = trimmed.split_once("://").map_or(trimmed, |(_, rest)| rest);
    let authority = without_scheme.split('/').next().unwrap_or("");
    let without_auth = authority.rsplit('@').next().unwrap_or(authority);
    if let Some(stripped) = without_auth.strip_prefix('[') {
        stripped.split(']').next().unwrap_or("").to_string()
    } else {
        without_auth.split(':').next().unwrap_or("").to_string()
    }
}

fn sanitize_slug(raw: &str) -> Result<String, WorkspaceError> {
    let slug: String = raw
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = slug.trim_matches('-').to_string();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return Err(WorkspaceError::invalid(format!(
            "invalid project id for VM: `{raw}`"
        )));
    }
    Ok(trimmed)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

fn probe_binary_version(bin: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(bin)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.lines().next().unwrap_or("").trim().to_string();
    if line.is_empty() {
        let err_text = String::from_utf8_lossy(&out.stderr);
        Some(err_text.lines().next().unwrap_or("ok").trim().to_string())
    } else {
        Some(line)
    }
}

fn probe_docker_daemon(bin: &str) -> Option<String> {
    let out = Command::new(bin)
        .args(["info", "--format", "{{.ServerVersion}}"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let ver = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!ver.is_empty()).then_some(ver)
}

fn probe_bwrap_live() -> Option<String> {
    let ver = probe_binary_version("bwrap", &["--version"])?;
    let test = Command::new("bwrap")
        .args([
            "--ro-bind",
            "/usr",
            "/usr",
            "--ro-bind",
            "/bin",
            "/bin",
            "--ro-bind",
            "/lib",
            "/lib",
            "--ro-bind-try",
            "/lib64",
            "/lib64",
            "--proc",
            "/proc",
            "--dev",
            "/dev",
            "--tmpfs",
            "/tmp",
            "--unshare-pid",
            "--unshare-net",
            "--die-with-parent",
            "--",
            "/bin/true",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .ok()?;
    test.success().then_some(ver)
}

fn probe_unshare_live() -> bool {
    Command::new("unshare")
        .args(["--user", "--map-root-user", "--net", "true"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn sanitized_vm_env(record: &ProjectVmRecord) -> Vec<(String, String)> {
    vec![
        (
            "PATH".to_string(),
            "/opt/cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
                .to_string(),
        ),
        ("HOME".to_string(), "/home".to_string()),
        ("TERM".to_string(), "xterm-256color".to_string()),
        ("LANG".to_string(), "C.UTF-8".to_string()),
        ("JARVIS_VM".to_string(), "1".to_string()),
        ("JARVIS_PROJECT".to_string(), record.project_id.clone()),
        (
            "JARVIS_VM_BACKEND".to_string(),
            record.backend.as_str().to_string(),
        ),
    ]
}

fn build_bwrap_args(record: &ProjectVmRecord) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "--ro-bind".into(),
        "/usr".into(),
        "/usr".into(),
        "--ro-bind".into(),
        "/bin".into(),
        "/bin".into(),
        "--ro-bind".into(),
        "/lib".into(),
        "/lib".into(),
        "--ro-bind-try".into(),
        "/lib64".into(),
        "/lib64".into(),
        "--ro-bind-try".into(),
        "/opt".into(),
        "/opt".into(),
        "--ro-bind".into(),
        "/etc".into(),
        "/etc".into(),
        "--proc".into(),
        "/proc".into(),
        "--dev".into(),
        "/dev".into(),
        "--tmpfs".into(),
        "/tmp".into(),
        "--tmpfs".into(),
        "/home".into(),
        "--bind".into(),
        record.workspace_root.display().to_string(),
        "/workspace".into(),
        "--chdir".into(),
        "/workspace".into(),
        "--unshare-pid".into(),
        "--unshare-uts".into(),
        "--hostname".into(),
        record.hostname.clone(),
        "--die-with-parent".into(),
        "--clearenv".into(),
    ];
    if record.egress_mode == EgressMode::Offline {
        args.push("--unshare-net".into());
    }
    for (k, v) in sanitized_vm_env(record) {
        args.push("--setenv".into());
        args.push(k);
        args.push(v);
    }
    args
}

fn build_unshare_args(record: &ProjectVmRecord) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "--user".into(),
        "--map-root-user".into(),
        "--pid".into(),
        "--fork".into(),
        "--mount-proc".into(),
    ];
    if record.egress_mode == EgressMode::Offline {
        args.push("--net".into());
    }
    args
}

fn build_seatbelt_profile(record: &ProjectVmRecord) -> String {
    let ws = record
        .workspace_root
        .display()
        .to_string()
        .replace('"', "\\\"");
    let net_rule = if record.egress_mode == EgressMode::Offline {
        "(deny network-outbound)\n(allow network-outbound (local ip \"localhost:*\"))"
    } else {
        "(allow network-outbound)"
    };
    format!(
        "(version 1)\n\
         (allow default)\n\
         (deny file-write*)\n\
         (allow file-write* (subpath \"{ws}\") (subpath \"/tmp\") (subpath \"/private/tmp\") (subpath \"/dev\"))\n\
         (deny file-read* (regex #\"/\\.ssh(/|$)\") (regex #\"/\\.aws(/|$)\") (regex #\"/\\.gnupg(/|$)\") (regex #\"/\\.config/gh(/|$)\"))\n\
         {net_rule}\n"
    )
}

#[allow(clippy::too_many_arguments)]
fn ensure_oci_container(
    backend: VmBackendKind,
    cname: &str,
    workspace_root: &Path,
    image: &str,
    memory_mb: u32,
    cpus: u32,
    egress: EgressMode,
    hostname: &str,
) -> Result<(), WorkspaceError> {
    let bin = if backend == VmBackendKind::Docker {
        "docker"
    } else {
        "podman"
    };
    // Check if container is already running.
    if let Ok(out) = Command::new(bin)
        .args(["inspect", "-f", "{{.State.Running}}", cname])
        .output()
    {
        if out.status.success() && String::from_utf8_lossy(&out.stdout).trim() == "true" {
            return Ok(());
        }
        // Remove stale stopped container so config/mounts stay exact.
        let _ = Command::new(bin).args(["rm", "-f", cname]).output();
    }

    let mut args = vec![
        "run".to_string(),
        "-d".to_string(),
        "--name".to_string(),
        cname.to_string(),
        "--hostname".to_string(),
        hostname.to_string(),
        "--cap-drop=ALL".to_string(),
        "--security-opt=no-new-privileges".to_string(),
        format!("--memory={}m", memory_mb.clamp(256, 32_768)),
        format!("--cpus={}", cpus.clamp(1, 32)),
        "-v".to_string(),
        format!("{}:/workspace:rw", workspace_root.display()),
        "-w".to_string(),
        "/workspace".to_string(),
        "-e".to_string(),
        "JARVIS_VM=1".to_string(),
    ];
    if egress == EgressMode::Offline {
        args.push("--network=none".to_string());
    }
    args.push(image.to_string());
    args.push("sleep".to_string());
    args.push("infinity".to_string());

    let out = Command::new(bin)
        .args(&args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| WorkspaceError::unavailable(format!("failed to invoke {bin}: {e}")))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(WorkspaceError::unavailable(format!(
            "{bin} run failed for `{cname}` ({image}): {stderr}"
        )));
    }
    Ok(())
}

fn ensure_apple_container(
    cname: &str,
    workspace_root: &Path,
    image: &str,
    memory_mb: u32,
    cpus: u32,
    egress: EgressMode,
) -> Result<(), WorkspaceError> {
    let _ = Command::new("container")
        .args(["delete", "--force", cname])
        .output();
    let mut args = vec![
        "run".to_string(),
        "-d".to_string(),
        "--name".to_string(),
        cname.to_string(),
        "--memory".to_string(),
        format!("{}M", memory_mb.clamp(256, 32_768)),
        "--cpus".to_string(),
        cpus.clamp(1, 32).to_string(),
        "--mount".to_string(),
        format!(
            "type=bind,source={},target=/workspace",
            workspace_root.display()
        ),
        "-w".to_string(),
        "/workspace".to_string(),
    ];
    if egress == EgressMode::Offline {
        args.push("--network".to_string());
        args.push("none".to_string());
    }
    args.push(image.to_string());
    args.push("sleep".to_string());
    args.push("infinity".to_string());

    let out = Command::new("container")
        .args(&args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| WorkspaceError::unavailable(format!("Apple container CLI failed: {e}")))?;
    if !out.status.success() {
        return Err(WorkspaceError::unavailable(format!(
            "Apple container run failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(())
}

fn stop_oci_container(backend: VmBackendKind, cname: &str) -> Result<(), WorkspaceError> {
    let (bin, args): (&str, &[&str]) = match backend {
        VmBackendKind::Docker => ("docker", &["rm", "-f", cname]),
        VmBackendKind::Podman => ("podman", &["rm", "-f", cname]),
        VmBackendKind::AppleContainer => ("container", &["delete", "--force", cname]),
        _ => return Ok(()),
    };
    let _ = Command::new(bin).args(args).output();
    Ok(())
}

/// Builds the backend-specific `Command` for one VM exec (stdin closed, host env
/// cleared where the backend runs on the host). `label` names the backend in errors.
fn build_command_in_record(
    project_vm_dir: &Path,
    record: &ProjectVmRecord,
    command: &str,
) -> Result<(Command, &'static str), WorkspaceError> {
    match record.backend {
        VmBackendKind::Docker | VmBackendKind::Podman => {
            let bin = if record.backend == VmBackendKind::Docker {
                "docker"
            } else {
                "podman"
            };
            let cname = record
                .container_name
                .as_deref()
                .ok_or_else(|| WorkspaceError::invalid("missing container name"))?;
            let mut cmd = Command::new(bin);
            cmd.args(["exec", "-w", "/workspace", cname, "/bin/sh", "-c", command])
                .stdin(Stdio::null());
            Ok((
                cmd,
                if bin == "docker" {
                    "docker exec"
                } else {
                    "podman exec"
                },
            ))
        }
        VmBackendKind::AppleContainer => {
            let cname = record
                .container_name
                .as_deref()
                .ok_or_else(|| WorkspaceError::invalid("missing Apple container name"))?;
            let mut cmd = Command::new("container");
            cmd.args(["exec", cname, "/bin/sh", "-c", command])
                .stdin(Stdio::null());
            Ok((cmd, "container exec"))
        }
        VmBackendKind::StrandsBox => {
            let bin = find_strands_box_bin().ok_or_else(|| {
                WorkspaceError::unavailable(
                    "Strands Box binary not found (~/.strands/box-core/box)",
                )
            })?;
            let strands_dir = project_vm_dir.join("strands-box");
            fs::create_dir_all(&strands_dir).map_err(|e| WorkspaceError::io(&strands_dir, e))?;
            let slug = sanitize_slug(&record.project_id)?;
            let shell_bin = default_strands_shell_bin();
            let seq = next_strands_seq();
            let run_script = strands_dir.join(format!("run-{seq}.sh"));
            fs::write(&run_script, format!("{command}\n"))
                .map_err(|e| WorkspaceError::io(&run_script, e))?;
            let cmd_vec = if shell_bin.ends_with("bash") {
                vec![
                    shell_bin,
                    "--noprofile".to_string(),
                    "--norc".to_string(),
                    run_script.display().to_string(),
                ]
            } else {
                vec![shell_bin, run_script.display().to_string()]
            };
            let mut spec_cfg = strands_vm_config_spec(
                &strands_dir,
                &slug,
                &record.workspace_root,
                cmd_vec,
                record.egress_mode,
                &record.allowed_hosts,
                false,
                &record.project_id,
            )?;
            spec_cfg.read_paths.push(run_script);
            let policy_dw = generate_strands_box_policy(&spec_cfg);
            fs::write(&spec_cfg.policy_path, &policy_dw)
                .map_err(|e| WorkspaceError::io(&spec_cfg.policy_path, e))?;
            let run_toml = strands_dir.join(format!("run-{seq}.toml"));
            let toml_text =
                generate_strands_box_toml(&spec_cfg).map_err(WorkspaceError::invalid)?;
            fs::write(&run_toml, toml_text).map_err(|e| WorkspaceError::io(&run_toml, e))?;

            let mut cmd = Command::new(bin);
            cmd.args(["run", "--config"])
                .arg(&run_toml)
                .current_dir(&record.workspace_root)
                .env_clear()
                .stdin(Stdio::null())
                .env("BOX_TELEMETRY", "0")
                .env("DO_NOT_TRACK", "1")
                .env("TERM", "xterm-256color")
                .env("LANG", "C.UTF-8")
                .env(
                    "PATH",
                    std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".to_string()),
                );
            if let Ok(home) = std::env::var("HOME") {
                cmd.env("HOME", home);
            }
            Ok((cmd, "strands-box exec"))
        }
        VmBackendKind::LinuxBwrap => {
            let mut args = build_bwrap_args(record);
            args.push("--".into());
            args.push("/bin/sh".into());
            args.push("-c".into());
            args.push(command.to_string());
            let mut cmd = Command::new("bwrap");
            cmd.args(&args).env_clear().stdin(Stdio::null());
            Ok((cmd, "bwrap exec"))
        }
        VmBackendKind::LinuxUnshare => {
            let mut args = build_unshare_args(record);
            args.push("/bin/sh".into());
            args.push("-c".into());
            args.push(command.to_string());
            let mut cmd = Command::new("unshare");
            cmd.args(&args)
                .current_dir(&record.workspace_root)
                .env_clear()
                .stdin(Stdio::null());
            for (k, v) in sanitized_vm_env(record) {
                cmd.env(k, v);
            }
            Ok((cmd, "unshare exec"))
        }
        VmBackendKind::MacosSeatbelt => {
            let profile = build_seatbelt_profile(record);
            let mut cmd = Command::new("/usr/bin/sandbox-exec");
            cmd.args(["-p", &profile, "/bin/sh", "-c", command])
                .current_dir(&record.workspace_root)
                .env_clear()
                .stdin(Stdio::null());
            for (k, v) in sanitized_vm_env(record) {
                cmd.env(k, v);
            }
            Ok((cmd, "sandbox-exec"))
        }
    }
}

fn run_command_in_record(
    project_vm_dir: &Path,
    record: &ProjectVmRecord,
    command: &str,
) -> Result<std::process::Output, WorkspaceError> {
    let (mut cmd, label) = build_command_in_record(project_vm_dir, record, command)?;
    cmd.output()
        .map_err(|e| WorkspaceError::unavailable(format!("{label} failed: {e}")))
}

/// Which pipe a streamed VM output line came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VmStream {
    Stdout,
    Stderr,
}

impl VmStream {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stdout => "stdout",
            Self::Stderr => "stderr",
        }
    }
}

/// Spawns the command with piped stdout/stderr and hands every line to `on_line` as it
/// is produced. `cancel` is polled while waiting; when it returns true the child is
/// killed. Returns the exit status plus the full (byte-capped) stdout/stderr.
fn run_command_streaming(
    project_vm_dir: &Path,
    record: &ProjectVmRecord,
    command: &str,
    on_line: &mut dyn FnMut(VmStream, &str),
    cancel: &dyn Fn() -> bool,
) -> Result<(i32, Vec<u8>, Vec<u8>, bool), WorkspaceError> {
    use std::io::{BufRead, BufReader};
    use std::sync::mpsc;
    use std::time::Duration;

    let (mut cmd, label) = build_command_in_record(project_vm_dir, record, command)?;
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| WorkspaceError::unavailable(format!("{label} failed: {e}")))?;
    let (tx, rx) = mpsc::channel::<(VmStream, Vec<u8>)>();
    let mut readers = Vec::new();
    if let Some(out) = child.stdout.take() {
        let tx = tx.clone();
        readers.push(std::thread::spawn(move || {
            let mut reader = BufReader::new(out);
            let mut buf = Vec::new();
            while matches!(reader.read_until(b'\n', &mut buf), Ok(n) if n > 0) {
                if tx
                    .send((VmStream::Stdout, std::mem::take(&mut buf)))
                    .is_err()
                {
                    break;
                }
            }
        }));
    }
    if let Some(err) = child.stderr.take() {
        let tx = tx.clone();
        readers.push(std::thread::spawn(move || {
            let mut reader = BufReader::new(err);
            let mut buf = Vec::new();
            while matches!(reader.read_until(b'\n', &mut buf), Ok(n) if n > 0) {
                if tx
                    .send((VmStream::Stderr, std::mem::take(&mut buf)))
                    .is_err()
                {
                    break;
                }
            }
        }));
    }
    drop(tx);

    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let mut cancelled = false;
    // A background grandchild can keep the pipes open after the command itself exited;
    // stop reading 500ms after exit instead of hanging on it.
    let mut exited_at: Option<Instant> = None;
    let mut drained = false;
    loop {
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok((stream, bytes)) => {
                let target = match stream {
                    VmStream::Stdout => &mut stdout,
                    VmStream::Stderr => &mut stderr,
                };
                if target.len() < MAX_EXEC_OUTPUT_BYTES + 1 {
                    target.extend_from_slice(&bytes);
                }
                let text = String::from_utf8_lossy(&bytes);
                on_line(stream, text.trim_end_matches(['\n', '\r']));
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if exited_at.is_none() && matches!(child.try_wait(), Ok(Some(_))) {
                    exited_at = Some(Instant::now());
                }
                if exited_at.is_some_and(|t| t.elapsed() >= Duration::from_millis(500)) {
                    break;
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                drained = true;
                break;
            }
        }
        if !cancelled && cancel() {
            cancelled = true;
            let _ = child.kill();
        }
    }
    if drained {
        for r in readers {
            let _ = r.join();
        }
    }
    let status = child
        .wait()
        .map_err(|e| WorkspaceError::unavailable(format!("{label} wait failed: {e}")))?;
    Ok((status.code().unwrap_or(-1), stdout, stderr, cancelled))
}

fn truncate_utf8(bytes: &[u8], max: usize) -> String {
    if bytes.len() <= max {
        return String::from_utf8_lossy(bytes).to_string();
    }
    let mut s = String::from_utf8_lossy(&bytes[..max]).to_string();
    s.push_str("\n...[truncated]");
    s
}

fn copy_workspace_tree(
    root: &Path,
    current: &Path,
    dest_root: &Path,
    file_count: &mut usize,
    total_bytes: &mut u64,
) -> Result<(), WorkspaceError> {
    for entry in fs::read_dir(current).map_err(|e| WorkspaceError::io(current, e))? {
        let entry = entry.map_err(|e| WorkspaceError::io(current, e))?;
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        let path = entry.path();
        let meta = fs::symlink_metadata(&path).map_err(|e| WorkspaceError::io(&path, e))?;
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            if SKIP_SNAPSHOT_DIRS.contains(&name_str.as_ref()) {
                continue;
            }
            copy_workspace_tree(root, &path, dest_root, file_count, total_bytes)?;
        } else if meta.is_file() && meta.len() <= MAX_SNAPSHOT_FILE_BYTES {
            let rel = path.strip_prefix(root).unwrap_or(&path);
            let target = dest_root.join(rel);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|e| WorkspaceError::io(parent, e))?;
            }
            fs::copy(&path, &target).map_err(|e| WorkspaceError::io(&target, e))?;
            *file_count += 1;
            *total_bytes += meta.len();
        }
    }
    Ok(())
}

fn restore_tree(
    snap_root: &Path,
    current: &Path,
    ws_root: &Path,
    seen: &mut BTreeSet<PathBuf>,
    restored: &mut usize,
) -> Result<(), WorkspaceError> {
    for entry in fs::read_dir(current).map_err(|e| WorkspaceError::io(current, e))? {
        let entry = entry.map_err(|e| WorkspaceError::io(current, e))?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path).map_err(|e| WorkspaceError::io(&path, e))?;
        if meta.is_dir() {
            restore_tree(snap_root, &path, ws_root, seen, restored)?;
        } else if meta.is_file() {
            let rel = path.strip_prefix(snap_root).unwrap_or(&path).to_path_buf();
            let target = ws_root.join(&rel);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|e| WorkspaceError::io(parent, e))?;
            }
            fs::copy(&path, &target).map_err(|e| WorkspaceError::io(&target, e))?;
            seen.insert(rel);
            *restored += 1;
        }
    }
    Ok(())
}

fn prune_extra_files(
    ws_root: &Path,
    current: &Path,
    snap_files: &BTreeSet<PathBuf>,
) -> Result<(), WorkspaceError> {
    for entry in fs::read_dir(current).map_err(|e| WorkspaceError::io(current, e))? {
        let entry = entry.map_err(|e| WorkspaceError::io(current, e))?;
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        let path = entry.path();
        let meta = fs::symlink_metadata(&path).map_err(|e| WorkspaceError::io(&path, e))?;
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            if SKIP_SNAPSHOT_DIRS.contains(&name_str.as_ref()) {
                continue;
            }
            prune_extra_files(ws_root, &path, snap_files)?;
        } else if meta.is_file() && meta.len() <= MAX_SNAPSHOT_FILE_BYTES {
            let rel = path.strip_prefix(ws_root).unwrap_or(&path);
            if !snap_files.contains(rel) {
                let _ = fs::remove_file(&path);
            }
        }
    }
    Ok(())
}

fn short_path_hash(path: &Path) -> String {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in path.to_string_lossy().as_bytes() {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    format!("{hash:08x}")
}

fn next_strands_seq() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(1);
    SEQ.fetch_add(1, Ordering::Relaxed)
}

/// Validates a Strands Box name: 1..=32 ASCII bytes from `[A-Za-z0-9._-]`, not `.` or `..`.
pub fn validate_strands_box_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return Err("Strands Box name must be a non-empty single path component".to_string());
    }
    if trimmed.len() > 32 {
        return Err(format!(
            "Strands Box name `{trimmed}` exceeds 32 bytes (got {})",
            trimmed.len()
        ));
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(format!(
            "Strands Box name `{trimmed}` contains invalid characters; use only letters, digits, '.', '_', or '-'"
        ));
    }
    Ok(trimmed.to_string())
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn is_regular_executable_file(path: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    if !meta.file_type().is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn which_in_path(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(name);
        if is_executable_file(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn probe_path_version(bin: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new(bin)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let line = stdout
        .lines()
        .next()
        .or_else(|| stderr.lines().next())
        .unwrap_or("")
        .trim()
        .to_string();
    if line.is_empty() {
        Some("strands-box".to_string())
    } else {
        Some(line)
    }
}

/// Probes `strands-agents/box` Core (`box` / `strands-box`) availability, helper binaries, and version.
#[must_use]
pub fn probe_strands_box_details() -> StrandsBoxProbe {
    if let Some(raw_override) = std::env::var_os("JARVIS_STRANDS_BOX_BIN") {
        let override_str = raw_override.to_string_lossy().trim().to_string();
        if !override_str.is_empty() {
            let bin = PathBuf::from(&override_str);
            if !is_executable_file(&bin) {
                return StrandsBoxProbe {
                    available: false,
                    binary_path: Some(bin.clone()),
                    version: None,
                    helpers_ok: false,
                    missing_helpers: Vec::new(),
                    overridden_by_env: true,
                    detail: format!(
                        "JARVIS_STRANDS_BOX_BIN={} is not an executable file",
                        bin.display()
                    ),
                };
            }
            let version = probe_path_version(&bin, &["--version"]);
            let available = version.is_some();
            return StrandsBoxProbe {
                available,
                binary_path: Some(bin.clone()),
                version: version.clone(),
                helpers_ok: available,
                missing_helpers: Vec::new(),
                overridden_by_env: true,
                detail: if available {
                    format!(
                        "Strands Box override ready ({}) at {}",
                        version.unwrap_or_else(|| "custom".to_string()),
                        bin.display()
                    )
                } else {
                    format!(
                        "JARVIS_STRANDS_BOX_BIN={} failed `--version` check",
                        bin.display()
                    )
                },
            };
        }
    }

    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) {
        let core_dir = PathBuf::from(home).join(".strands").join("box-core");
        candidates.push(core_dir.join("box"));
        candidates.push(core_dir.join("strands-box"));
    }
    if let Some(p) = which_in_path("strands-box") {
        if !candidates.contains(&p) {
            candidates.push(p);
        }
    }
    if let Some(p) = which_in_path("box") {
        if !candidates.contains(&p) {
            if let Some(ver) = probe_path_version(&p, &["--version"]) {
                if ver.to_ascii_lowercase().contains("strands-box") {
                    candidates.push(p);
                }
            }
        }
    }

    for candidate in candidates {
        if !is_executable_file(&candidate) {
            continue;
        }
        let mut missing_helpers = Vec::new();
        if cfg!(target_os = "linux") {
            if let Some(parent) = candidate.parent() {
                for helper in ["strands-box-contain-trampoline", "strands-box-sock-alias"] {
                    if !is_regular_executable_file(&parent.join(helper)) {
                        missing_helpers.push(helper.to_string());
                    }
                }
            } else {
                missing_helpers.push("strands-box-contain-trampoline".to_string());
                missing_helpers.push("strands-box-sock-alias".to_string());
            }
        }
        let helpers_ok = missing_helpers.is_empty();
        let version = probe_path_version(&candidate, &["--version"]);
        if !helpers_ok {
            return StrandsBoxProbe {
                available: false,
                binary_path: Some(candidate.clone()),
                version,
                helpers_ok: false,
                missing_helpers: missing_helpers.clone(),
                overridden_by_env: false,
                detail: format!(
                    "Strands Box binary at {} is missing required regular executable helpers: {}",
                    candidate.display(),
                    missing_helpers.join(", ")
                ),
            };
        }
        if let Some(ver) = version {
            return StrandsBoxProbe {
                available: true,
                binary_path: Some(candidate.clone()),
                version: Some(ver.clone()),
                helpers_ok: true,
                missing_helpers: Vec::new(),
                overridden_by_env: false,
                detail: format!("Dogwood policy sandbox + secret-injecting egress proxy ({ver})"),
            };
        }
    }

    StrandsBoxProbe {
        available: false,
        binary_path: None,
        version: None,
        helpers_ok: false,
        missing_helpers: Vec::new(),
        overridden_by_env: false,
        detail: "Strands Box not installed (~/.strands/box-core/box). Download release tarball from github.com/strands-agents/box".to_string(),
    }
}

/// Returns the runnable `strands-box` / `box` binary path if verified on this host.
#[must_use]
pub fn find_strands_box_bin() -> Option<PathBuf> {
    let probe = probe_strands_box_details();
    if probe.available {
        probe.binary_path
    } else {
        None
    }
}

fn default_strands_shell_bin() -> String {
    if Path::new("/usr/bin/bash").exists() {
        "/usr/bin/bash".to_string()
    } else if Path::new("/bin/bash").exists() {
        "/bin/bash".to_string()
    } else {
        "/bin/sh".to_string()
    }
}

/// Resolves a symlink-free `box_dir` short enough that `<box_dir>/run/box.sock` fits well
/// inside platform `AF_UNIX` `sun_path` limits (108 bytes Linux / 104 bytes macOS).
pub fn resolve_strands_box_dir(preferred: &Path) -> Result<PathBuf, String> {
    if preferred.as_os_str().len() <= 72 {
        if let Some(parent) = preferred.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("create box_dir parent {}: {e}", parent.display()))?;
            let canon_parent = fs::canonicalize(parent).unwrap_or_else(|_| parent.to_path_buf());
            if let Some(name) = preferred.file_name() {
                let joined = canon_parent.join(name);
                if joined.as_os_str().len() <= 72 {
                    return Ok(joined);
                }
            }
        } else {
            return Ok(preferred.to_path_buf());
        }
    }

    let raw_tmp = if cfg!(target_os = "macos") {
        PathBuf::from("/private/tmp")
    } else {
        fs::canonicalize("/tmp").unwrap_or_else(|_| PathBuf::from("/tmp"))
    };
    let parent_dir = raw_tmp.join("jbox");
    fs::create_dir_all(&parent_dir)
        .map_err(|e| format!("create short box root {}: {e}", parent_dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&parent_dir, fs::Permissions::from_mode(0o700));
    }
    let tag = short_path_hash(preferred);
    let len_tag = preferred.as_os_str().len();
    Ok(parent_dir.join(format!("b-{tag}-{len_tag:x}")))
}

#[allow(clippy::too_many_arguments)]
fn strands_vm_config_spec(
    strands_dir: &Path,
    slug: &str,
    workspace_root: &Path,
    command: Vec<String>,
    egress_mode: EgressMode,
    allowed_hosts: &[String],
    forbid_deletes: bool,
    project_id: &str,
) -> Result<StrandsBoxConfigSpec, WorkspaceError> {
    let raw_name = format!("vm-{slug}");
    let safe_len = raw_name.len().min(32);
    let box_name =
        validate_strands_box_name(&raw_name[..safe_len]).map_err(WorkspaceError::invalid)?;
    let box_dir =
        resolve_strands_box_dir(&strands_dir.join("state")).map_err(WorkspaceError::invalid)?;
    let policy_path = strands_dir.join("policy.dw");

    let mut env = BTreeMap::new();
    env.insert("PATH".to_string(), "/usr/bin:/bin".to_string());
    env.insert("HOME".to_string(), workspace_root.display().to_string());
    env.insert("TERM".to_string(), "xterm-256color".to_string());
    env.insert("LANG".to_string(), "C.UTF-8".to_string());
    env.insert("JARVIS_VM".to_string(), "1".to_string());
    env.insert("JARVIS_PROJECT".to_string(), project_id.to_string());
    env.insert("JARVIS_VM_BACKEND".to_string(), "strands_box".to_string());

    let mut read_paths = vec![workspace_root.to_path_buf()];
    for util in [
        "/usr/bin/env",
        "/usr/bin/cat",
        "/usr/bin/ls",
        "/usr/bin/head",
        "/usr/bin/tail",
        "/usr/bin/grep",
        "/usr/bin/pwd",
        "/usr/bin/echo",
        "/usr/bin/git",
        "/usr/bin/true",
        "/usr/bin/false",
    ] {
        let p = Path::new(util);
        if p.exists() {
            read_paths.push(p.to_path_buf());
        }
    }

    let mut deny_paths = Vec::new();
    let dot_env = workspace_root.join(".env");
    if dot_env.exists() {
        deny_paths.push(dot_env);
    }

    Ok(StrandsBoxConfigSpec {
        name: box_name,
        box_dir,
        policy_path,
        workspace_root: workspace_root.to_path_buf(),
        command,
        env,
        read_paths,
        write_paths: vec![workspace_root.to_path_buf()],
        deny_paths,
        egress_mode,
        allowed_hosts: allowed_hosts.to_vec(),
        secrets: Vec::new(),
        forbid_env_reads: true,
        forbid_deletes,
    })
}

fn toml_quote(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 2);
    out.push('"');
    for ch in raw.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn toml_array(items: &[String]) -> String {
    let quoted: Vec<String> = items.iter().map(|s| toml_quote(s)).collect();
    format!("[{}]", quoted.join(", "))
}

fn dw_quote(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 2);
    out.push('"');
    for ch in raw.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn dw_display_path(path: &Path) -> String {
    if let Ok(home) = std::env::var("HOME") {
        let home = home.trim_end_matches('/');
        if !home.is_empty() {
            let s = path.display().to_string();
            if s == home {
                return "~".to_string();
            }
            if let Some(rest) = s.strip_prefix(home) {
                if rest.starts_with('/') {
                    return format!("~{rest}");
                }
            }
        }
    }
    path.display().to_string()
}

fn is_home_dir(path: &Path) -> bool {
    let Ok(home) = std::env::var("HOME") else {
        return false;
    };
    let trimmed = home.trim();
    if trimmed.is_empty() {
        return false;
    }
    let home_path = PathBuf::from(trimmed);
    if path == home_path {
        return true;
    }
    if let (Ok(cp), Ok(ch)) = (fs::canonicalize(path), fs::canonicalize(&home_path)) {
        return cp == ch;
    }
    false
}

/// Generates a strict Strands Box `box.toml` file (emitting only `box` v0.4.0-accepted keys).
pub fn generate_strands_box_toml(spec: &StrandsBoxConfigSpec) -> Result<String, String> {
    let name = validate_strands_box_name(&spec.name)?;
    if spec.command.is_empty() || spec.command[0].trim().is_empty() {
        return Err("Strands Box agent command must contain at least one element".to_string());
    }
    if !spec.box_dir.is_absolute() {
        return Err(format!(
            "`box_dir` must be an absolute path, got `{}`",
            spec.box_dir.display()
        ));
    }
    if !spec.workspace_root.is_absolute() {
        return Err(format!(
            "`workspace` must be an absolute path, got `{}`",
            spec.workspace_root.display()
        ));
    }
    if is_home_dir(&spec.workspace_root) {
        return Err(
            "Strands Box refuses the operator's $HOME directory as agent `workspace`; use a project subdirectory"
                .to_string(),
        );
    }
    let canon_ws =
        fs::canonicalize(&spec.workspace_root).unwrap_or_else(|_| spec.workspace_root.clone());
    let canon_box = fs::canonicalize(&spec.box_dir).unwrap_or_else(|_| spec.box_dir.clone());
    if spec.box_dir.starts_with(&spec.workspace_root) || canon_box.starts_with(&canon_ws) {
        return Err(format!(
            "`box_dir` ({}) cannot sit inside or equal agent workspace ({})",
            spec.box_dir.display(),
            spec.workspace_root.display()
        ));
    }

    let mut out = String::new();
    out.push_str(&format!("name = {}\n", toml_quote(&name)));
    out.push_str(&format!(
        "box_dir = {}\n",
        toml_quote(&spec.box_dir.display().to_string())
    ));
    out.push_str(&format!(
        "policy = {}\n\n",
        toml_quote(&spec.policy_path.display().to_string())
    ));

    out.push_str("[agent]\n");
    out.push_str(&format!("command = {}\n", toml_array(&spec.command)));
    out.push_str(&format!(
        "workspace = {}\n",
        toml_quote(&spec.workspace_root.display().to_string())
    ));

    let mut env_map = spec.env.clone();
    env_map
        .entry("PATH".to_string())
        .or_insert_with(|| "/usr/bin:/bin".to_string());
    env_map
        .entry("HOME".to_string())
        .or_insert_with(|| spec.workspace_root.display().to_string());

    out.push_str("\n[agent.env]\n");
    for (k, v) in &env_map {
        let key_clean = k.trim();
        if key_clean.is_empty() || key_clean.starts_with("OTEL_EXPORTER_OTLP_") {
            continue;
        }
        if key_clean
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            out.push_str(&format!("{key_clean} = {}\n", toml_quote(v)));
        } else {
            out.push_str(&format!("{} = {}\n", toml_quote(key_clean), toml_quote(v)));
        }
    }

    let mut read_dirs: BTreeSet<String> = BTreeSet::new();
    let mut read_files: BTreeSet<String> = BTreeSet::new();
    let mut write_dirs: BTreeSet<String> = BTreeSet::new();
    let mut exec_paths: BTreeSet<String> = BTreeSet::new();
    let mut deny_paths: BTreeSet<String> = BTreeSet::new();

    if cfg!(target_os = "linux") {
        for lib_dir in ["/usr/lib", "/usr/lib64"] {
            if Path::new(lib_dir).exists() {
                read_dirs.insert(lib_dir.to_string());
            }
        }
        for sys_file in [
            "/etc/ld.so.cache",
            "/etc/passwd",
            "/etc/group",
            "/etc/ssl/certs/ca-certificates.crt",
            "/etc/pki/tls/certs/ca-bundle.crt",
        ] {
            if Path::new(sys_file).is_file() {
                read_files.insert(sys_file.to_string());
            }
        }
    }

    for p in &spec.read_paths {
        let s = p.display().to_string();
        if s.trim().is_empty() {
            continue;
        }
        if p.is_file() {
            read_files.insert(s.clone());
            if s.starts_with("/usr/bin/") || s.starts_with("/bin/") {
                exec_paths.insert(s);
            }
        } else {
            read_dirs.insert(s);
        }
    }
    if spec.write_paths.is_empty() {
        let ws = spec.workspace_root.display().to_string();
        read_dirs.insert(ws.clone());
        write_dirs.insert(ws);
    } else {
        for p in &spec.write_paths {
            let s = p.display().to_string();
            if !s.trim().is_empty() {
                read_dirs.insert(s.clone());
                write_dirs.insert(s);
            }
        }
    }
    for p in &spec.deny_paths {
        let s = p.display().to_string();
        if !s.trim().is_empty() {
            deny_paths.insert(s);
        }
    }

    out.push_str("\n[agent.filesystem]\n");
    out.push_str(&format!(
        "read = {}\n",
        toml_array(&read_dirs.into_iter().collect::<Vec<_>>())
    ));
    if !read_files.is_empty() {
        out.push_str(&format!(
            "read_file = {}\n",
            toml_array(&read_files.into_iter().collect::<Vec<_>>())
        ));
    }
    out.push_str(&format!(
        "write = {}\n",
        toml_array(&write_dirs.into_iter().collect::<Vec<_>>())
    ));
    if !exec_paths.is_empty() {
        out.push_str(&format!(
            "exec = {}\n",
            toml_array(&exec_paths.into_iter().collect::<Vec<_>>())
        ));
    }
    if !deny_paths.is_empty() {
        out.push_str(&format!(
            "deny = {}\n",
            toml_array(&deny_paths.into_iter().collect::<Vec<_>>())
        ));
    }

    for secret in &spec.secrets {
        let sec_name = validate_strands_box_name(&secret.name)?;
        let env_var = secret.env_var.trim();
        if env_var.is_empty()
            || !env_var
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            return Err(format!(
                "invalid secret env_var identifier `{env_var}` for egress `{sec_name}`"
            ));
        }
        let destinations: Vec<String> = secret
            .destinations
            .iter()
            .map(|d| d.trim().to_string())
            .filter(|d| !d.is_empty())
            .collect();
        if destinations.is_empty() {
            continue;
        }
        out.push_str(&format!("\n[egress.{sec_name}]\n"));
        out.push_str(&format!("destinations = {}\n", toml_array(&destinations)));
        out.push_str(&format!(
            "secret.ref = {}\n",
            toml_quote(&format!("env://{env_var}"))
        ));
    }

    Ok(out)
}

/// Generates a default-deny Dogwood (`policy.dw`) policy enforcing workspace scope,
/// optional `.env`/delete prohibitions, cloud metadata blocking, and explicit egress rules.
#[must_use]
pub fn generate_strands_box_policy(spec: &StrandsBoxConfigSpec) -> String {
    let ws = dw_display_path(&spec.workspace_root);
    let ws_slash = if ws.ends_with('/') {
        ws.clone()
    } else {
        format!("{ws}/")
    };

    let mut out = String::new();
    out.push_str(
        "// Strands Box Dogwood policy (generated by IDE Jarvis)\n\
         // Principal: Box::Agent::\"self\" | Resource: Box::Resource::\"unused\" | Default-deny\n\n",
    );

    out.push_str(
        "@id(\"shell_commands\")\n\
         permit (principal, action == Box::Action::\"shell:exec\", resource);\n\n\
         @id(\"shell_spawns\")\n\
         permit (principal, action == Box::Action::\"shell:spawn\", resource);\n\n",
    );

    let mut read_conditions = vec![
        format!("context.input.path == {}", dw_quote(&ws)),
        format!(
            "context.input.path like {}",
            dw_quote(&format!("{ws_slash}*"))
        ),
    ];
    for extra in &spec.read_paths {
        let ep = dw_display_path(extra);
        if ep.starts_with("/usr/") || ep.starts_with("/etc/") || ep == ws {
            continue;
        }
        let slash = if ep.ends_with('/') {
            ep.clone()
        } else {
            format!("{ep}/")
        };
        read_conditions.push(format!("context.input.path == {}", dw_quote(&ep)));
        read_conditions.push(format!(
            "context.input.path like {}",
            dw_quote(&format!("{slash}*"))
        ));
    }
    out.push_str(&format!(
        "@id(\"project_read\")\n\
         permit (principal, action == Box::Action::\"fs:read\", resource)\n\
         when {{\n  {}\n}};\n\n",
        read_conditions.join(" ||\n  ")
    ));

    let mut write_conditions = vec![format!(
        "context.input.path like {}",
        dw_quote(&format!("{ws_slash}*"))
    )];
    for extra in &spec.write_paths {
        let ep = dw_display_path(extra);
        if ep == ws {
            continue;
        }
        let slash = if ep.ends_with('/') {
            ep.clone()
        } else {
            format!("{ep}/")
        };
        write_conditions.push(format!(
            "context.input.path like {}",
            dw_quote(&format!("{slash}*"))
        ));
    }
    out.push_str(&format!(
        "@id(\"project_write\")\n\
         permit (principal, action == Box::Action::\"fs:write\", resource)\n\
         when {{\n  {}\n}};\n\n",
        write_conditions.join(" ||\n  ")
    ));

    out.push_str(
        "@id(\"dev_null\")\n\
         permit (principal, action in [Box::Action::\"fs:read\", Box::Action::\"fs:write\"], resource)\n\
         when { context.input.path == \"/dev/null\" };\n\n",
    );

    if spec.forbid_env_reads {
        out.push_str(&format!(
            "@id(\"no_env\")\n\
             @description(\"Secret .env files and private keys remain unreadable inside the box.\")\n\
             forbid (principal, action == Box::Action::\"fs:read\", resource)\n\
             when {{\n\
               context.input.path == {} ||\n\
               context.input.path like {} ||\n\
               context.input.path like \"*/.env\" ||\n\
               context.input.path like \"*/.env.*\" ||\n\
               context.input.path like \"*.pem\" ||\n\
               context.input.path like \"*.key\"\n\
             }};\n\n",
            dw_quote(&format!("{ws_slash}.env")),
            dw_quote(&format!("{ws_slash}.env.*")),
        ));
    }

    if spec.forbid_deletes {
        out.push_str(
            "@id(\"no_deletes\")\n\
             @description(\"Prevent destructive file deletion inside the project.\")\n\
             forbid (principal, action == Box::Action::\"fs:delete\", resource);\n\n",
        );
    }

    out.push_str(
        "@id(\"metadata_hosts\")\n\
         @description(\"Refuse cloud metadata services before name resolution.\")\n\
         forbid (principal, action == Box::Action::\"net:connect\", resource)\n\
         when {\n\
           context.input.host == \"metadata.google.internal\" ||\n\
           context.input.host == \"metadata.azure.internal\" ||\n\
           context.input.host == \"metadata.goog\"\n\
         };\n\n\
         @id(\"metadata_addresses\")\n\
         @description(\"Refuse link-local and cloud instance metadata IP ranges.\")\n\
         forbid (principal, action == Box::Action::\"net:connect\", resource)\n\
         when {\n\
           (context.input has ip4 && (\n\
             context.input.ip4 like \"169.254.*\" ||\n\
             context.input.ip4 == \"168.63.129.16\" ||\n\
             context.input.ip4 == \"100.100.100.200\")) ||\n\
           (context.input has ip6 && (\n\
             context.input.ip6 == \"fd00:ec2::254\" ||\n\
             context.input.ip6 like \"fe8*\" || context.input.ip6 like \"fe9*\" ||\n\
             context.input.ip6 like \"fea*\" || context.input.ip6 like \"feb*\"))\n\
         };\n",
    );

    let mut hosts = BTreeSet::new();
    for h in &spec.allowed_hosts {
        let trimmed = h.trim();
        if !trimmed.is_empty() {
            hosts.insert(trimmed.to_string());
        }
    }
    for s in &spec.secrets {
        for d in &s.destinations {
            let trimmed = d.trim();
            if !trimmed.is_empty() {
                hosts.insert(trimmed.to_string());
            }
        }
    }

    match spec.egress_mode {
        EgressMode::Offline => {
            out.push_str(
                "\n// Egress mode: offline (default-deny permits no outbound connections)\n",
            );
        }
        EgressMode::Allowlist => {
            if !hosts.is_empty() {
                let host_list: Vec<String> = hosts.into_iter().map(|h| dw_quote(&h)).collect();
                let list_literal = format!("[{}]", host_list.join(", "));
                out.push_str(&format!(
                    "\n@id(\"allowlist_connect\")\n\
                     permit (principal, action == Box::Action::\"net:connect\", resource)\n\
                     when {{ {list_literal}.contains(context.input.host) }};\n\n\
                     @id(\"allowlist_http\")\n\
                     permit (principal, action == Box::Action::\"http:request\", resource)\n\
                     when {{ {list_literal}.contains(context.input.host) }};\n",
                ));
            } else {
                out.push_str("\n// Egress mode: allowlist with empty host set (default-deny)\n");
            }
        }
        EgressMode::Bridge => {
            out.push_str(
                "\n@id(\"bridge_egress\")\n\
                 permit (principal, action in [Box::Action::\"net:connect\", Box::Action::\"http:request\"], resource);\n",
            );
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "jarvis-project-vm-{label}-{}-{}",
            std::process::id(),
            now_ms()
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn host_side_egress_guard_blocks_metadata_private_ips_and_enforces_allowlist() {
        let meta = evaluate_egress(
            EgressMode::Bridge,
            &[],
            "http://169.254.169.254/latest/meta-data",
        );
        assert!(!meta.allowed, "cloud metadata must always be blocked");

        let gcp_meta = evaluate_egress(
            EgressMode::Bridge,
            &[],
            "http://metadata.google.internal/computeMetadata/v1/",
        );
        assert!(!gcp_meta.allowed, "GCP metadata must always be blocked");

        let priv_ip = evaluate_egress(EgressMode::Bridge, &[], "http://10.0.0.5:8080/secret");
        assert!(!priv_ip.allowed, "RFC1918 private IPs must be blocked");

        let offline = evaluate_egress(
            EgressMode::Offline,
            &["github.com".into()],
            "https://github.com",
        );
        assert!(!offline.allowed, "offline mode denies all outbound traffic");

        let allowed = evaluate_egress(
            EgressMode::Allowlist,
            &["github.com".into()],
            "https://api.github.com/repos",
        );
        assert!(allowed.allowed, "allowlisted subdomain should pass");

        let denied = evaluate_egress(
            EgressMode::Allowlist,
            &["github.com".into()],
            "https://evil.example.org/exfil",
        );
        assert!(!denied.allowed, "non-allowlisted domain must be denied");
    }

    #[test]
    fn oci_interactive_shell_preserves_host_cli_env_and_passes_vm_flags() {
        let base = temp_dir("oci-shell-env");
        let data_dir = base.join("data");
        let ws = base.join("repo");
        fs::create_dir_all(&ws).unwrap();
        let sup = ProjectVmSupervisor::new(&data_dir);
        let rec = ProjectVmRecord {
            project_id: "podman-demo".to_string(),
            workspace_root: ws.clone(),
            backend: VmBackendKind::Podman,
            backend_label: VmBackendKind::Podman.display_name().to_string(),
            isolation_tier: VmBackendKind::Podman.isolation_tier().to_string(),
            state: ProjectVmState::Running,
            egress_mode: EgressMode::Offline,
            allowed_hosts: Vec::new(),
            memory_mb: 1024,
            cpus: 2,
            image: "alpine:3.20".to_string(),
            container_name: Some("jarvis-vm-podman-demo-deadbeef".to_string()),
            hostname: "jarvis-podman-demo".to_string(),
            started_at_ms: 1,
            updated_at_ms: 1,
            exec_count: 0,
            secrets_isolated: true,
            home_isolated: true,
            snapshots: Vec::new(),
        };
        sup.save(&rec).expect("save synthetic podman state");

        let cmd = sup
            .interactive_shell_command("podman-demo", &ws)
            .expect("build podman shell command");
        assert_eq!(cmd.program, "podman");
        assert!(
            cmd.env.is_empty(),
            "OCI host CLI must keep host HOME/XDG_RUNTIME_DIR intact; got {:?}",
            cmd.env
        );
        assert!(cmd.args.contains(&"JARVIS_VM=1".to_string()));
        assert!(cmd
            .args
            .contains(&"jarvis-vm-podman-demo-deadbeef".to_string()));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn real_project_vm_executes_isolated_clears_secrets_and_restores_snapshots() {
        let probes = ProjectVmSupervisor::probe_backends();
        let best = ProjectVmSupervisor::select_backend(None);
        assert!(
            best.is_ok(),
            "expected at least one live VM/sandbox backend on host; probes={probes:?}"
        );

        let base = temp_dir("exec-snap");
        let data_dir = base.join("data");
        let ws = base.join("repo");
        fs::create_dir_all(&ws).unwrap();
        fs::write(ws.join("app.txt"), "v1-original\n").unwrap();

        let sup = ProjectVmSupervisor::new(&data_dir);
        let vm = sup
            .start(&ProjectVmStartSpec::default_for("demo-vm", ws.clone()))
            .expect("start real project VM");
        assert_eq!(vm.state, ProjectVmState::Running);
        assert!(vm.secrets_isolated);

        // Execute real command inside sandbox and verify workspace isolation & secret clearing.
        let out = sup
            .exec("demo-vm", &ws, "echo VM_ALIVE && cat app.txt && env")
            .expect("exec inside VM");
        assert_eq!(out.exit_code, 0, "stderr={}", out.stderr);
        assert!(out.stdout.contains("VM_ALIVE"));
        assert!(out.stdout.contains("v1-original"));
        assert!(out.stdout.contains("JARVIS_VM=1"));
        assert!(
            !out.stdout.contains("OPENAI_API_KEY") && !out.stdout.contains("GITHUB_TOKEN"),
            "host secrets must never leak into VM env"
        );

        // Snapshot, mutate inside VM, verify mutation, then restore snapshot!
        let snap = sup
            .create_snapshot("demo-vm", &ws, "clean-v1")
            .expect("create snapshot");
        assert_eq!(snap.file_count, 1);

        let mut_out = sup
            .exec(
                "demo-vm",
                &ws,
                "echo mutated > app.txt && echo extra > rogue.txt",
            )
            .expect("mutate inside VM");
        assert_eq!(mut_out.exit_code, 0);
        assert_eq!(fs::read_to_string(ws.join("app.txt")).unwrap(), "mutated\n");
        assert!(ws.join("rogue.txt").exists());

        let (_vm2, restored) = sup
            .restore_snapshot("demo-vm", &snap.id)
            .expect("restore snapshot");
        assert_eq!(restored, 1);
        assert_eq!(
            fs::read_to_string(ws.join("app.txt")).unwrap(),
            "v1-original\n"
        );
        assert!(
            !ws.join("rogue.txt").exists(),
            "post-snapshot file must be pruned"
        );

        let stopped = sup.stop("demo-vm").expect("stop VM");
        assert_eq!(stopped.state, ProjectVmState::Stopped);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn exec_streaming_delivers_lines_and_matches_combined_output() {
        let base = temp_dir("exec-stream-lines");
        let data_dir = base.join("data");
        let ws = base.join("repo");
        fs::create_dir_all(&ws).unwrap();

        let sup = ProjectVmSupervisor::new(&data_dir);
        let vm = sup
            .start(&ProjectVmStartSpec::default_for("stream-vm", ws.clone()))
            .expect("start real project VM");
        assert_eq!(vm.state, ProjectVmState::Running);

        let mut seen: Vec<(VmStream, String)> = Vec::new();
        let out = sup
            .exec_streaming(
                "stream-vm",
                &ws,
                "echo alpha; echo warn >&2; echo beta",
                &mut |stream, line| seen.push((stream, line.to_string())),
                &|| false,
            )
            .expect("exec_streaming");
        assert_eq!(out.exit_code, 0, "stderr={}", out.stderr);
        let stdout_lines: Vec<&str> = seen
            .iter()
            .filter(|(s, _)| *s == VmStream::Stdout)
            .map(|(_, l)| l.as_str())
            .collect();
        let stderr_lines: Vec<&str> = seen
            .iter()
            .filter(|(s, _)| *s == VmStream::Stderr)
            .map(|(_, l)| l.as_str())
            .collect();
        assert_eq!(stdout_lines, vec!["alpha", "beta"]);
        assert_eq!(stderr_lines, vec!["warn"]);
        assert!(out.stdout.contains("alpha") && out.stdout.contains("beta"));
        assert!(out.stderr.contains("warn"));

        let _ = sup.stop("stream-vm");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn exec_streaming_cancels_sleeping_command_promptly() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;

        let base = temp_dir("exec-stream-cancel");
        let data_dir = base.join("data");
        let ws = base.join("repo");
        fs::create_dir_all(&ws).unwrap();

        let sup = ProjectVmSupervisor::new(&data_dir);
        let _vm = sup
            .start(&ProjectVmStartSpec::default_for("cancel-vm", ws.clone()))
            .expect("start real project VM");

        let cancelled = Arc::new(AtomicBool::new(false));
        let cancel_flag = Arc::clone(&cancelled);
        let cancel_trigger = Arc::clone(&cancelled);
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(120));
            cancel_trigger.store(true, Ordering::SeqCst);
        });

        let started = Instant::now();
        let out = sup
            .exec_streaming(
                "cancel-vm",
                &ws,
                "echo BEFORE_SLEEP && sleep 20",
                &mut |_stream, _line| {},
                &move || cancel_flag.load(Ordering::SeqCst),
            )
            .expect("cancelled exec_streaming should still return VmExecOutput");
        assert!(
            started.elapsed() < std::time::Duration::from_secs(5),
            "cancel took too long: {:?}",
            started.elapsed()
        );
        assert_ne!(out.exit_code, 0, "killed command must not exit 0");

        let _ = sup.stop("cancel-vm");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn strands_box_name_validation_and_toml_schema() {
        assert_eq!(
            validate_strands_box_name("agent-1_ok.box").unwrap(),
            "agent-1_ok.box"
        );
        assert!(validate_strands_box_name("").is_err());
        assert!(validate_strands_box_name(".").is_err());
        assert!(validate_strands_box_name("..").is_err());
        assert!(validate_strands_box_name("bad/slash").is_err());
        assert!(validate_strands_box_name(&"a".repeat(33)).is_err());

        let base = temp_dir("strands-toml");
        let ws = base.join("project");
        fs::create_dir_all(&ws).unwrap();

        let bad_box_dir_spec = StrandsBoxConfigSpec {
            name: "test-box".to_string(),
            box_dir: ws.join("inside-state"),
            policy_path: base.join("policy.dw"),
            workspace_root: ws.clone(),
            command: vec!["/bin/sh".into(), "-c".into(), "echo hi".into()],
            env: BTreeMap::new(),
            read_paths: Vec::new(),
            write_paths: Vec::new(),
            deny_paths: Vec::new(),
            egress_mode: EgressMode::Offline,
            allowed_hosts: Vec::new(),
            secrets: Vec::new(),
            forbid_env_reads: true,
            forbid_deletes: true,
        };
        assert!(
            generate_strands_box_toml(&bad_box_dir_spec).is_err(),
            "box_dir inside workspace must be refused"
        );

        if let Ok(home) = std::env::var("HOME") {
            let home_ws = PathBuf::from(home);
            if home_ws.is_dir() {
                let mut home_spec = bad_box_dir_spec.clone();
                home_spec.box_dir = base.join("state");
                home_spec.workspace_root = home_ws;
                assert!(
                    generate_strands_box_toml(&home_spec).is_err(),
                    "$HOME cannot be used as agent workspace"
                );
            }
        }

        let good_spec = StrandsBoxConfigSpec {
            name: "claude-box".to_string(),
            box_dir: base.join("state"),
            policy_path: base.join("policy.dw"),
            workspace_root: ws.clone(),
            command: vec!["/bin/sh".into(), "-i".into()],
            env: BTreeMap::from([("CUSTOM_FLAG".into(), "1".into())]),
            read_paths: vec![ws.clone()],
            write_paths: vec![ws.clone()],
            deny_paths: vec![ws.join(".env")],
            egress_mode: EgressMode::Allowlist,
            allowed_hosts: vec!["api.anthropic.com".into()],
            secrets: vec![StrandsBoxSecretRef {
                name: "model".into(),
                destinations: vec!["api.anthropic.com".into()],
                env_var: "ANTHROPIC_API_KEY".into(),
            }],
            forbid_env_reads: true,
            forbid_deletes: true,
        };
        let toml = generate_strands_box_toml(&good_spec).expect("valid TOML");
        assert!(toml.contains("name = \"claude-box\""));
        assert!(toml.contains("box_dir = "));
        assert!(toml.contains("[agent]"));
        assert!(toml.contains("[agent.env]"));
        assert!(toml.contains("CUSTOM_FLAG = \"1\""));
        assert!(toml.contains("[agent.filesystem]"));
        assert!(toml.contains("[egress.model]"));
        assert!(toml.contains("secret.ref = \"env://ANTHROPIC_API_KEY\""));
        assert!(!toml.contains("unknown_key"));

        let short = resolve_strands_box_dir(&PathBuf::from("/tmp/short-box")).unwrap();
        assert!(short.as_os_str().len() <= 72);
        let long_path = PathBuf::from(format!("/tmp/{}/state", "segment-".repeat(12)));
        let shortened = resolve_strands_box_dir(&long_path).unwrap();
        assert!(
            shortened.as_os_str().len() <= 72,
            "shortened box_dir must fit socket limit: {}",
            shortened.display()
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn strands_box_policy_generation_rules() {
        let base = temp_dir("strands-policy");
        let ws = base.join("repo");
        let spec = StrandsBoxConfigSpec {
            name: "policy-box".to_string(),
            box_dir: base.join("state"),
            policy_path: base.join("policy.dw"),
            workspace_root: ws,
            command: vec!["/bin/sh".into()],
            env: BTreeMap::new(),
            read_paths: Vec::new(),
            write_paths: Vec::new(),
            deny_paths: Vec::new(),
            egress_mode: EgressMode::Offline,
            allowed_hosts: vec!["api.openai.com".into()],
            secrets: Vec::new(),
            forbid_env_reads: true,
            forbid_deletes: true,
        };
        let offline = generate_strands_box_policy(&spec);
        assert!(offline.contains("Box::Agent::\"self\""));
        assert!(offline.contains("@id(\"no_env\")"));
        assert!(offline.contains("@id(\"no_deletes\")"));
        assert!(offline.contains("@id(\"metadata_hosts\")"));
        assert!(offline.contains("@id(\"metadata_addresses\")"));
        assert!(!offline.contains("@id(\"allowlist_connect\")"));

        let mut allowlist_spec = spec;
        allowlist_spec.egress_mode = EgressMode::Allowlist;
        let allowlist = generate_strands_box_policy(&allowlist_spec);
        assert!(allowlist.contains("@id(\"allowlist_connect\")"));
        assert!(allowlist.contains("\"api.openai.com\""));
    }

    #[test]
    fn strands_box_real_binary_smoke_if_installed() {
        let probe = probe_strands_box_details();
        if probe.overridden_by_env || !probe.available {
            return;
        }
        let base = temp_dir("strands-live");
        let data_dir = base.join("data");
        let ws = base.join("repo");
        fs::create_dir_all(&ws).unwrap();
        fs::write(ws.join("hello.txt"), "STRANDS_LIVE_FILE\n").unwrap();

        let sup = ProjectVmSupervisor::new(&data_dir);
        let mut spec = ProjectVmStartSpec::default_for("strands-live", ws.clone());
        spec.preferred_backend = Some(VmBackendKind::StrandsBox);
        let vm = sup.start(&spec).expect("start StrandsBox VM");
        assert_eq!(vm.backend, VmBackendKind::StrandsBox);

        let out = sup
            .exec(
                "strands-live",
                &ws,
                "printf WRITTEN_INSIDE > out.txt && cat hello.txt",
            )
            .expect("exec inside Strands Box");
        assert_eq!(out.exit_code, 0, "stderr={}", out.stderr);
        assert!(out.stdout.contains("STRANDS_LIVE_FILE"));
        assert_eq!(
            fs::read_to_string(ws.join("out.txt")).unwrap(),
            "WRITTEN_INSIDE"
        );

        let _ = sup.stop("strands-live");
        if let Ok(short_state) =
            resolve_strands_box_dir(&data_dir.join("vms/strands-live/strands-box/state"))
        {
            let _ = fs::remove_dir_all(short_state);
        }
        let _ = fs::remove_dir_all(&base);
    }
}
