//! Container workspace provider.
//!
//! Each card gets an OCI container. The runtime is `runc`, or gVisor `runsc`
//! when the spec asks for it. This module is not the microVM provider: it
//! does not create a VM, a golden snapshot, or a Firecracker process.
//!
//! [`ContainerProvider::mock`] records a supervisor state and labels it
//! `MOCK`. It does not start a container. [`docker_run_args`] and
//! [`docker_network_create_args`] are the command line a Docker engine would
//! be given; this scaffold does not execute them. Egress allow and deny
//! decisions are computed and stored as a rules file that ends in `deny`.
//! No packet filter and no egress proxy is started (`proxy_started` stays
//! false). Secret values come from a [`SecretSource`]. [`FileSecretSource`]
//! reads only the named private files and does not read the process environment.

mod provider;
mod secrets;

pub use provider::ContainerProvider;
pub use secrets::{
    redact_secret_values, FileSecretSource, GrantSecretSource, MapSecretSource, SecretSource,
};

pub(crate) use secrets::{encode_env_file, resolve_secrets, validate_secret_name};

use serde::{Deserialize, Serialize};
use std::path::Path;

use crate::WorkspaceError;

/// Event-log workspace kind for this provider. The microVM kind is `micro_vm`.
pub const CONTAINER_PROVIDER_KIND: &str = "container";

/// Default time a merged or dropped workspace is kept before [`ContainerProvider::reap`].
pub const DEFAULT_RETENTION_MS: u64 = 24 * 60 * 60 * 1000;

/// Supervisor shape for a container workspace.
///
/// `ensure` creates the workspace or returns the one already recorded for that
/// card. `stop` marks it idle. `reset` recreates it from the same plan.
/// `destroy` removes it. `list` returns what is still recorded.
pub trait ContainerSupervisor {
    fn ensure(
        &mut self,
        spec: &ContainerSpec,
        secrets: &dyn SecretSource,
    ) -> Result<ContainerWorkspace, WorkspaceError>;
    fn stop(&mut self, id: &str) -> Result<ContainerWorkspace, WorkspaceError>;
    fn reset(
        &mut self,
        id: &str,
        secrets: &dyn SecretSource,
    ) -> Result<ContainerWorkspace, WorkspaceError>;
    fn destroy(&mut self, id: &str) -> Result<(), WorkspaceError>;
    fn list(&self) -> Result<Vec<ContainerWorkspace>, WorkspaceError>;
}

/// Names a card may receive. Values are not part of the manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardManifest {
    pub secrets: Vec<String>,
}

/// Where a container workspace comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerSpec {
    pub card_id: String,
    pub slug: String,
    pub repo_id: String,
    pub image: String,
    /// Recorded as the intended base. This scaffold does not resolve or clone it.
    pub base_commit: String,
    pub runtime: ContainerRuntime,
    pub egress: EgressPolicy,
    pub manifest: CardManifest,
    pub budget: ResourceBudget,
    pub now_ms: u64,
}

/// OCI runtime for one container. `Runsc` is gVisor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContainerRuntime {
    Runc,
    Runsc,
}

impl ContainerRuntime {
    /// Docker `--runtime` value.
    #[must_use]
    pub fn docker_runtime(self) -> &'static str {
        match self {
            Self::Runc => "runc",
            Self::Runsc => "runsc",
        }
    }
}

/// Allowlist. A host is reachable only when it is listed in one of the three classes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EgressPolicy {
    pub model_gateway: Vec<AllowedEndpoint>,
    pub package_registries: Vec<AllowedEndpoint>,
    pub git_hosts: Vec<AllowedEndpoint>,
}

/// Exact host and port. No wildcards.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AllowedEndpoint {
    pub host: String,
    pub port: u16,
}

/// Which allowlist class a destination matched, if any.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EgressClass {
    ModelGateway,
    PackageRegistry,
    GitHost,
    Denied,
}

/// How the allowlist is applied. This scaffold only records the decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EgressEnforcement {
    /// [`classify_egress`] decides. No packet filter was installed.
    Recorded,
}

/// Policy file written next to a container record and into its archive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordedEgress {
    pub enforcement: EgressEnforcement,
    pub proxy_started: bool,
    pub policy: EgressPolicy,
    /// Allow lines a future proxy would load, ending in `deny`. No proxy reads this.
    pub rules: String,
}

/// CPU, memory, and wall-time limits for one workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceBudget {
    pub cpu_millicores: u64,
    pub memory_bytes: u64,
    pub time_ms: u64,
}

/// Usage sample supplied by the caller. The provider does not read the host clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourceUsage {
    pub cpu_millicores: u64,
    pub memory_bytes: u64,
    pub elapsed_ms: u64,
}

/// Which budget a sample exceeded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BudgetKind {
    Cpu,
    Memory,
    Time,
}

impl BudgetKind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Memory => "memory",
            Self::Time => "time",
        }
    }
}

/// Result of comparing a sample with the workspace budget.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UsageOutcome {
    WithinBudget(ContainerWorkspace),
    /// The container was paused. `blocked_reason` is what `jarvisd` would put
    /// on a `blocked` event. This provider does not append that event.
    Paused {
        workspace: ContainerWorkspace,
        budgets: Vec<BudgetKind>,
        blocked_reason: String,
    },
}

/// Why a workspace is waiting out its retention clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardDisposition {
    Merged,
    Dropped,
}

/// Supervisor state of a container workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContainerState {
    /// The supervisor has not stopped, paused, or archived the workspace.
    /// When [`Fidelity::label`] is `MOCK`, no container process exists.
    Running,
    Stopped,
    /// A budget was exceeded. The workspace stays here until a human resumes it.
    Paused,
    /// Logs are archived. [`ContainerProvider::reap`] destroys it after `destroy_after_ms`.
    AwaitingDestroy,
}

/// Which engine a record claims. `Mock` never starts a container.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineMode {
    Mock,
    Docker,
}

impl EngineMode {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mock => "mock",
            Self::Docker => "docker",
        }
    }
}

/// What this scaffold actually did, stored on the workspace record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fidelity {
    pub engine: EngineMode,
    /// `MOCK` when no container was started.
    pub label: String,
    pub egress_enforcement: EgressEnforcement,
    pub egress_proxy_started: bool,
    pub repo_cloned: bool,
    pub docker_executed: bool,
}

/// Recorded container workspace. Secret values are never stored here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContainerWorkspace {
    pub id: String,
    pub kind: String,
    pub card_id: String,
    pub repo_id: String,
    pub slug: String,
    /// Intended branch `jarvis/<card>-<slug>`. Not created by this scaffold.
    pub branch: String,
    pub base_commit: String,
    pub image: String,
    pub runtime: ContainerRuntime,
    pub state: ContainerState,
    pub egress: EgressPolicy,
    /// Secret names injected for this card, in manifest order.
    pub injected_secrets: Vec<String>,
    pub budget: ResourceBudget,
    pub blocked_budgets: Vec<BudgetKind>,
    pub blocked_reason: Option<String>,
    pub disposition: Option<CardDisposition>,
    pub destroy_after_ms: Option<u64>,
    pub archive_path: Option<std::path::PathBuf>,
    pub created_at_ms: u64,
    pub fidelity: Fidelity,
}

/// A merged or dropped workspace removed by [`ContainerProvider::reap`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reaped {
    pub id: String,
    pub archive_path: std::path::PathBuf,
}

/// Docker create plan. Secret values are not on the plan; they go in an env file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerPlan {
    pub name: String,
    pub network: String,
    pub image: String,
    pub runtime: ContainerRuntime,
    pub secret_names: Vec<String>,
    pub cpu_millicores: u64,
    pub memory_bytes: u64,
    pub engine: EngineMode,
}

/// Classifies `host:port` against the three allowlist classes.
///
/// The first matching class wins, in the order model gateway, package
/// registry, git host. Anything else is [`EgressClass::Denied`].
pub fn classify_egress(
    policy: &EgressPolicy,
    host: &str,
    port: u16,
) -> Result<EgressClass, WorkspaceError> {
    if port == 0 {
        return Err(WorkspaceError::invalid("egress port must be 1..=65535"));
    }
    let host = normalize_host(host)?;
    if reserved_reason(&host).is_some() {
        return Ok(EgressClass::Denied);
    }
    if listed(&policy.model_gateway, &host, port) {
        return Ok(EgressClass::ModelGateway);
    }
    if listed(&policy.package_registries, &host, port) {
        return Ok(EgressClass::PackageRegistry);
    }
    if listed(&policy.git_hosts, &host, port) {
        return Ok(EgressClass::GitHost);
    }
    Ok(EgressClass::Denied)
}

/// Budgets the sample exceeded. Equal to the limit is within budget.
/// Order is memory, then cpu, then time.
#[must_use]
pub fn budgets_exceeded(budget: &ResourceBudget, usage: &ResourceUsage) -> Vec<BudgetKind> {
    let mut hit = Vec::new();
    if usage.memory_bytes > budget.memory_bytes {
        hit.push(BudgetKind::Memory);
    }
    if usage.cpu_millicores > budget.cpu_millicores {
        hit.push(BudgetKind::Cpu);
    }
    if usage.elapsed_ms > budget.time_ms {
        hit.push(BudgetKind::Time);
    }
    hit
}

/// Reason string for a `blocked` event. The provider does not write the event.
#[must_use]
pub fn blocked_reason(budgets: &[BudgetKind]) -> String {
    budgets
        .iter()
        .map(|kind| format!("{} budget", kind.as_str()))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Validates a spec and returns the Docker plan for `engine`.
pub fn container_plan(
    spec: &ContainerSpec,
    engine: EngineMode,
) -> Result<ContainerPlan, WorkspaceError> {
    Ok(prepare(spec, engine)?.plan)
}

/// `docker run` arguments for a plan.
///
/// The env file path is included. Secret values are not, because they are not
/// on the plan. The argv drops every capability and sets `no-new-privileges`.
/// Labels record that egress is a stored rules file and that no proxy was
/// started. This function does not spawn a process.
pub fn docker_run_args(
    plan: &ContainerPlan,
    env_file: &Path,
) -> Result<Vec<String>, WorkspaceError> {
    let env_file = utf8_path(env_file)?;
    if plan.name.is_empty() || plan.name.starts_with('-') {
        return Err(WorkspaceError::invalid(
            "container name must be a docker name",
        ));
    }
    Ok(vec![
        "docker".into(),
        "run".into(),
        "-d".into(),
        "--name".into(),
        plan.name.clone(),
        "--runtime".into(),
        plan.runtime.docker_runtime().into(),
        "--cpus".into(),
        cpus_flag(plan.cpu_millicores),
        "--memory".into(),
        plan.memory_bytes.to_string(),
        "--network".into(),
        plan.network.clone(),
        "--env-file".into(),
        env_file,
        "--label".into(),
        "jarvis.kind=container".into(),
        "--label".into(),
        format!("jarvis.runtime={}", plan.runtime.docker_runtime()),
        "--label".into(),
        format!("jarvis.engine={}", plan.engine.as_str()),
        "--label".into(),
        "jarvis.egress=recorded".into(),
        "--label".into(),
        "jarvis.egress_proxy=not_started".into(),
        "--cap-drop".into(),
        "ALL".into(),
        "--security-opt".into(),
        "no-new-privileges:true".into(),
        plan.image.clone(),
    ])
}

/// Proxy rules for `policy`. Each allow line is one exact host and port.
///
/// Reserved hosts are omitted. The last line is `deny`. Nothing in this
/// function starts a process.
#[must_use]
pub fn render_egress_rules(policy: &EgressPolicy) -> String {
    let mut lines = vec![
        "# jarvis egress allowlist".to_string(),
        "# enforcement: recorded".to_string(),
        "# proxy_started: false".to_string(),
    ];
    push_allow_lines(&mut lines, "model_gateway", &policy.model_gateway);
    push_allow_lines(&mut lines, "package_registry", &policy.package_registries);
    push_allow_lines(&mut lines, "git_host", &policy.git_hosts);
    lines.push("deny".to_string());
    let mut body = lines.join("\n");
    body.push('\n');
    body
}

/// `docker network create --internal` for the workspace network.
///
/// `--internal` has no default route. This scaffold does not run the command
/// and does not start the proxy that would allow the recorded egress list.
pub fn docker_network_create_args(network: &str) -> Result<Vec<String>, WorkspaceError> {
    if network.is_empty() || network.starts_with('-') {
        return Err(WorkspaceError::invalid(
            "network name must be a docker name",
        ));
    }
    Ok(vec![
        "docker".into(),
        "network".into(),
        "create".into(),
        "--internal".into(),
        network.into(),
    ])
}

pub(crate) struct Prepared {
    pub plan: ContainerPlan,
    pub branch: String,
    pub egress: EgressPolicy,
    pub secret_names: Vec<String>,
    pub engine: EngineMode,
    pub base_commit: String,
    pub budget: ResourceBudget,
}

pub(crate) fn prepare(
    spec: &ContainerSpec,
    engine: EngineMode,
) -> Result<Prepared, WorkspaceError> {
    require_segment("card_id", &spec.card_id)?;
    require_segment("slug", &spec.slug)?;
    require_segment("repo_id", &spec.repo_id)?;
    validate_token("image", &spec.image, 256)?;
    validate_token("base_commit", &spec.base_commit, 128)?;
    let secret_names = validate_manifest(&spec.manifest)?;
    let egress = EgressPolicy {
        model_gateway: normalize_endpoints(&spec.egress.model_gateway)?,
        package_registries: normalize_endpoints(&spec.egress.package_registries)?,
        git_hosts: normalize_endpoints(&spec.egress.git_hosts)?,
    };
    let branch = format!("jarvis/{}-{}", spec.card_id, spec.slug);
    let name = docker_name("ctr", &spec.repo_id, &spec.card_id);
    let network = docker_name("net", &spec.repo_id, &spec.card_id);
    Ok(Prepared {
        plan: ContainerPlan {
            name,
            network,
            image: spec.image.clone(),
            runtime: spec.runtime,
            secret_names: secret_names.clone(),
            cpu_millicores: spec.budget.cpu_millicores,
            memory_bytes: spec.budget.memory_bytes,
            engine,
        },
        branch,
        egress,
        secret_names,
        engine,
        base_commit: spec.base_commit.clone(),
        budget: spec.budget,
    })
}

pub(crate) fn recorded_egress(policy: &EgressPolicy) -> RecordedEgress {
    RecordedEgress {
        enforcement: EgressEnforcement::Recorded,
        proxy_started: false,
        policy: policy.clone(),
        rules: render_egress_rules(policy),
    }
}

pub(crate) fn fidelity_for(engine: EngineMode) -> Fidelity {
    Fidelity {
        engine,
        label: match engine {
            EngineMode::Mock => "MOCK".to_string(),
            EngineMode::Docker => "docker".to_string(),
        },
        egress_enforcement: EgressEnforcement::Recorded,
        egress_proxy_started: false,
        repo_cloned: false,
        docker_executed: false,
    }
}

pub(crate) fn workspace_id(engine: EngineMode, repo_id: &str, card_id: &str) -> String {
    match engine {
        EngineMode::Mock => format!("MOCK/{repo_id}/{card_id}"),
        EngineMode::Docker => format!("docker/{repo_id}/{card_id}"),
    }
}

pub(crate) fn mock_log(id: &str, runtime: ContainerRuntime) -> String {
    format!("MOCK container {id} runtime {}\n", runtime.docker_runtime())
}

fn listed(endpoints: &[AllowedEndpoint], host: &str, port: u16) -> bool {
    endpoints
        .iter()
        .any(|endpoint| endpoint.host == host && endpoint.port == port)
}

fn normalize_endpoints(items: &[AllowedEndpoint]) -> Result<Vec<AllowedEndpoint>, WorkspaceError> {
    let mut out = Vec::new();
    for item in items {
        if item.port == 0 {
            return Err(WorkspaceError::invalid("egress port must be 1..=65535"));
        }
        let host = normalize_host(&item.host)?;
        if let Some(reason) = reserved_reason(&host) {
            return Err(WorkspaceError::invalid(format!(
                "egress host `{host}` is reserved ({reason}) and cannot be allowlisted"
            )));
        }
        let endpoint = AllowedEndpoint {
            host,
            port: item.port,
        };
        if !out.contains(&endpoint) {
            out.push(endpoint);
        }
    }
    out.sort_by(|left, right| left.host.cmp(&right.host).then(left.port.cmp(&right.port)));
    Ok(out)
}

fn normalize_host(host: &str) -> Result<String, WorkspaceError> {
    let trimmed = host.trim().trim_end_matches('.').to_ascii_lowercase();
    let labels: Vec<&str> = trimmed.split('.').collect();
    let ok = !trimmed.is_empty()
        && trimmed.len() <= 253
        && !labels.is_empty()
        && labels.iter().all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || ch == '-')
        });
    if ok {
        Ok(trimmed)
    } else {
        Err(WorkspaceError::invalid(format!(
            "egress host `{host}` is not an exact hostname"
        )))
    }
}

fn validate_manifest(manifest: &CardManifest) -> Result<Vec<String>, WorkspaceError> {
    let mut names = Vec::new();
    for name in &manifest.secrets {
        secrets::validate_secret_name(name)?;
        if names.iter().any(|existing: &String| existing == name) {
            return Err(WorkspaceError::invalid(format!(
                "secret `{name}` is listed more than once"
            )));
        }
        names.push(name.clone());
    }
    Ok(names)
}

fn push_allow_lines(lines: &mut Vec<String>, class: &str, endpoints: &[AllowedEndpoint]) {
    for endpoint in endpoints {
        if reserved_reason(&endpoint.host).is_some() {
            continue;
        }
        lines.push(format!("allow {class} {} {}", endpoint.host, endpoint.port));
    }
}

fn reserved_reason(host: &str) -> Option<&'static str> {
    if matches!(host, "localhost" | "localhost.localdomain") {
        return Some("loopback");
    }
    if matches!(host, "metadata" | "metadata.google.internal") {
        return Some("metadata");
    }
    if matches!(
        host,
        "host.docker.internal"
            | "gateway.docker.internal"
            | "kubernetes"
            | "kubernetes.default"
            | "kubernetes.default.svc"
            | "kubernetes.default.svc.cluster.local"
    ) {
        return Some("host-alias");
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() != 4
        || !labels
            .iter()
            .all(|label| !label.is_empty() && label.bytes().all(|byte| byte.is_ascii_digit()))
    {
        return None;
    }
    if labels
        .iter()
        .any(|label| label.len() > 3 || (label.len() > 1 && label.starts_with('0')))
    {
        return Some("ambiguous-ip");
    }
    let mut octets = [0u8; 4];
    for (slot, label) in octets.iter_mut().zip(labels) {
        match label.parse::<u8>() {
            Ok(value) => *slot = value,
            Err(_) => return Some("ambiguous-ip"),
        }
    }
    reserved_ipv4(octets)
}

fn reserved_ipv4(ip: [u8; 4]) -> Option<&'static str> {
    if ip[0] == 127 {
        Some("loopback")
    } else if ip[0] == 0 {
        Some("unspecified")
    } else if ip[0] == 169 && ip[1] == 254 {
        Some("link-local")
    } else if ip == [255, 255, 255, 255] {
        Some("broadcast")
    } else {
        None
    }
}

fn require_segment(kind: &str, value: &str) -> Result<(), WorkspaceError> {
    let ok = !value.is_empty()
        && value != "."
        && value != ".."
        && value.len() <= 64
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == '.');
    if ok {
        Ok(())
    } else {
        Err(WorkspaceError::invalid(format!(
            "{kind} `{value}` cannot be used in a container name"
        )))
    }
}

fn validate_token(kind: &str, value: &str, max: usize) -> Result<(), WorkspaceError> {
    let ok = !value.is_empty()
        && value.len() <= max
        && !value.starts_with('-')
        && value
            .chars()
            .all(|ch| ch.is_ascii_graphic() && ch != '\'' && ch != '"' && ch != '\\');
    if ok {
        Ok(())
    } else {
        Err(WorkspaceError::invalid(format!(
            "{kind} must be a single ascii token without quotes"
        )))
    }
}

fn docker_name(role: &str, repo_id: &str, card_id: &str) -> String {
    format!(
        "jarvis_{role}_{}_{}_{repo_id}_{card_id}",
        repo_id.len(),
        card_id.len()
    )
}

fn cpus_flag(millicores: u64) -> String {
    format!("{}.{:03}", millicores / 1000, millicores % 1000)
}

fn utf8_path(path: &Path) -> Result<String, WorkspaceError> {
    path.to_str()
        .map(str::to_string)
        .ok_or_else(|| WorkspaceError::invalid(format!("path {} is not utf-8", path.display())))
}
