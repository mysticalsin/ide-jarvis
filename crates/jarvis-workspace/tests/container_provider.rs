//! Acceptance tests for the E4 container workspace provider.
//!
//! Each test names the behaviour it locks. The mock engine is labeled `MOCK`
//! and does not start a container. Docker arguments are inspected as data.
//! These tests do not spawn `docker` or `runsc`.

use jarvis_workspace::{
    budgets_exceeded, classify_egress, container_plan, docker_network_create_args, docker_run_args,
    redact_secret_values, render_egress_rules, AllowedEndpoint, BudgetKind, CardDisposition,
    CardManifest, ContainerProvider, ContainerRuntime, ContainerSpec, ContainerState,
    ContainerSupervisor, EgressClass, EgressEnforcement, EgressPolicy, EngineMode,
    FileSecretSource, GrantSecretSource, MapSecretSource, RecordedEgress, ResourceBudget,
    ResourceUsage, SecretSource, UsageOutcome, WorkspaceError, CONTAINER_PROVIDER_KIND,
    DEFAULT_RETENTION_MS,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

static NEXT: AtomicU64 = AtomicU64::new(0);

const IMAGE: &str = "example.invalid/jarvis-agent:test";
const BASE: &str = "0123456789abcdef";

struct TempRoot {
    path: PathBuf,
}

impl TempRoot {
    fn new() -> Self {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("jarvis-container-{}-{n}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for TempRoot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn endpoint(host: &str, port: u16) -> AllowedEndpoint {
    AllowedEndpoint {
        host: host.to_string(),
        port,
    }
}

fn allowlist() -> EgressPolicy {
    EgressPolicy {
        model_gateway: vec![endpoint("gateway.jarvis.invalid", 443)],
        package_registries: vec![
            endpoint("registry.npmjs.invalid", 443),
            endpoint("pypi.invalid", 443),
            endpoint("crates.invalid", 443),
        ],
        git_hosts: vec![endpoint("git.example.invalid", 443)],
    }
}

fn budget(cpu: u64, memory: u64, time_ms: u64) -> ResourceBudget {
    ResourceBudget {
        cpu_millicores: cpu,
        memory_bytes: memory,
        time_ms,
    }
}

fn spec(
    card_id: &str,
    runtime: ContainerRuntime,
    egress: EgressPolicy,
    secrets: &[&str],
    limits: ResourceBudget,
) -> ContainerSpec {
    ContainerSpec {
        card_id: card_id.to_string(),
        slug: "workspace".to_string(),
        repo_id: "repo".to_string(),
        image: IMAGE.to_string(),
        base_commit: BASE.to_string(),
        runtime,
        egress,
        manifest: CardManifest {
            secrets: secrets.iter().map(|name| (*name).to_string()).collect(),
        },
        budget: limits,
        now_ms: 1_000,
    }
}

fn secrets(pairs: &[(&str, &str)]) -> MapSecretSource {
    let values = pairs
        .iter()
        .map(|(name, value)| ((*name).to_string(), (*value).to_string()))
        .collect::<BTreeMap<_, _>>();
    MapSecretSource::new(values)
}

struct SpySource<S> {
    inner: S,
    looked_up: Mutex<Vec<String>>,
}

impl<S: SecretSource> SecretSource for SpySource<S> {
    fn lookup(&self, name: &str) -> Result<Option<String>, WorkspaceError> {
        self.looked_up.lock().expect("spy").push(name.to_string());
        self.inner.lookup(name)
    }
}

struct SharedCount {
    inner: MapSecretSource,
    calls: std::sync::Arc<Mutex<Vec<String>>>,
}

impl SecretSource for SharedCount {
    fn lookup(&self, name: &str) -> Result<Option<String>, WorkspaceError> {
        self.calls.lock().expect("calls").push(name.to_string());
        self.inner.lookup(name)
    }
}

fn write_private_secret(path: &Path, value: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, value).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
    }
}

fn read_tree(dir: &Path) -> String {
    let mut files = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        if !current.exists() {
            continue;
        }
        for entry in fs::read_dir(&current).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else {
                files.push(path);
            }
        }
    }
    files.sort();
    let mut out = String::new();
    for path in files {
        out.push_str(&path.display().to_string());
        out.push('\n');
        out.push_str(&fs::read_to_string(&path).unwrap_or_default());
        out.push('\n');
    }
    out
}

fn assert_no_event_log(dir: &Path) {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        if !current.exists() {
            continue;
        }
        for entry in fs::read_dir(&current).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let name = path.file_name().unwrap().to_string_lossy();
            assert!(
                !name.ends_with(".jsonl"),
                "provider wrote an event log at {}",
                path.display()
            );
        }
    }
}

fn flag(args: &[String], name: &str, value: &str) -> bool {
    args.windows(2)
        .any(|pair| pair[0] == name && pair[1] == value)
}

#[test]
fn fr_7_1_container_provider_optional_gvisor_runsc_or_runc_and_not_a_microvm() {
    let root = TempRoot::new();
    let mut provider = ContainerProvider::mock(root.path("mock"));
    let limits = budget(1_500, 134_217_728, 60_000);
    let gvisor = provider
        .ensure(
            &spec(
                "gvisor",
                ContainerRuntime::Runsc,
                allowlist(),
                &["MODEL_TOKEN"],
                limits,
            ),
            &secrets(&[("MODEL_TOKEN", "gvisor-secret-value-not-in-argv")]),
        )
        .expect("ensure gvisor");
    let oci = provider
        .ensure(
            &spec(
                "oci",
                ContainerRuntime::Runc,
                allowlist(),
                &["MODEL_TOKEN"],
                limits,
            ),
            &secrets(&[("MODEL_TOKEN", "gvisor-secret-value-not-in-argv")]),
        )
        .expect("ensure runc");

    assert_eq!(gvisor.kind, CONTAINER_PROVIDER_KIND);
    assert_eq!(gvisor.kind, "container");
    assert_ne!(gvisor.kind, "micro_vm");
    assert_eq!(gvisor.runtime, ContainerRuntime::Runsc);
    assert_eq!(oci.runtime, ContainerRuntime::Runc);
    assert!(gvisor.id.starts_with("MOCK/"), "{}", gvisor.id);
    assert_eq!(gvisor.fidelity.label, "MOCK");
    assert_eq!(gvisor.fidelity.engine, EngineMode::Mock);
    assert!(!gvisor.fidelity.docker_executed);
    assert!(!gvisor.fidelity.repo_cloned);
    assert!(!gvisor.fidelity.egress_proxy_started);
    assert_eq!(
        gvisor.fidelity.egress_enforcement,
        EgressEnforcement::Recorded
    );
    assert!(provider.logs(&gvisor.id).unwrap().starts_with("MOCK "));
    assert!(!root.path("mock").join("worktrees").exists());
    assert!(!root.path("mock").join("microvm").exists());

    let secret = "gvisor-secret-value-not-in-argv";
    let env_file = root.path("env-file");
    let gvisor_plan = container_plan(
        &spec(
            "gvisor",
            ContainerRuntime::Runsc,
            allowlist(),
            &["MODEL_TOKEN"],
            limits,
        ),
        EngineMode::Docker,
    )
    .unwrap();
    let gvisor_args = docker_run_args(&gvisor_plan, &env_file).unwrap();
    assert!(flag(&gvisor_args, "--runtime", "runsc"), "{gvisor_args:?}");
    assert!(flag(&gvisor_args, "--cpus", "1.500"), "{gvisor_args:?}");
    assert!(
        flag(&gvisor_args, "--memory", "134217728"),
        "{gvisor_args:?}"
    );
    assert!(flag(&gvisor_args, "--label", "jarvis.kind=container"));
    assert!(flag(&gvisor_args, "--env-file", env_file.to_str().unwrap()));
    assert_eq!(gvisor_args.last().map(String::as_str), Some(IMAGE));
    assert!(!flag(&gvisor_args, "--network", "host"));
    assert!(!gvisor_args.iter().any(|arg| arg == "--privileged"));
    assert!(!gvisor_args
        .iter()
        .any(|arg| arg.to_lowercase().contains("firecracker")));
    assert!(!gvisor_args
        .iter()
        .any(|arg| arg.contains("micro_vm") || arg.contains("microvm")));
    assert!(!gvisor_args.iter().any(|arg| arg.contains(secret)));

    let runc_plan = container_plan(
        &spec(
            "oci",
            ContainerRuntime::Runc,
            allowlist(),
            &["MODEL_TOKEN"],
            limits,
        ),
        EngineMode::Docker,
    )
    .unwrap();
    let runc_args = docker_run_args(&runc_plan, &env_file).unwrap();
    assert!(flag(&runc_args, "--runtime", "runc"), "{runc_args:?}");
    assert!(!runc_args.iter().any(|arg| arg.contains("runsc")));

    let network = docker_network_create_args(&gvisor_plan.network).unwrap();
    assert_eq!(
        network,
        vec![
            "docker".to_string(),
            "network".to_string(),
            "create".to_string(),
            "--internal".to_string(),
            gvisor_plan.network.clone(),
        ]
    );

    let mut docker = ContainerProvider::docker(root.path("docker"));
    let err = docker
        .ensure(
            &spec(
                "gvisor",
                ContainerRuntime::Runsc,
                allowlist(),
                &["MODEL_TOKEN"],
                limits,
            ),
            &secrets(&[("MODEL_TOKEN", secret)]),
        )
        .unwrap_err();
    let text = err.to_string();
    assert!(text.contains("docker was not executed"), "{text}");
    assert!(!text.contains(secret), "{text}");
    assert!(docker.list().unwrap().is_empty());
    assert!(!root.path("docker").exists());

    let record_path = provider.record_path("repo", "gvisor");
    let raw = fs::read_to_string(&record_path).unwrap();
    let marker = "\"kind\": \"container\"";
    assert!(raw.contains(marker), "{raw}");
    fs::write(&record_path, raw.replace(marker, "\"kind\": \"micro_vm\"")).unwrap();
    let err = provider.list().unwrap_err();
    let text = err.to_string();
    assert!(text.contains("not a container"), "{text}");
    assert!(text.contains("micro_vm"), "{text}");
}

#[test]
fn fr_7_4_egress_allowlist_allows_model_gateway_package_registries_and_git_host_only() {
    let root = TempRoot::new();
    let mut provider = ContainerProvider::mock(root.path("data"));
    let workspace = provider
        .ensure(
            &spec(
                "net",
                ContainerRuntime::Runc,
                allowlist(),
                &[],
                budget(1_000, 1_000, 1_000),
            ),
            &secrets(&[]),
        )
        .unwrap();

    for (host, port) in [
        ("gateway.jarvis.invalid", 443u16),
        ("registry.npmjs.invalid", 443),
        ("pypi.invalid", 443),
        ("crates.invalid", 443),
        ("git.example.invalid", 443),
        ("Git.Example.Invalid.", 443),
    ] {
        assert!(
            provider.egress_allows(&workspace.id, host, port).unwrap(),
            "{host}:{port} should be allowed"
        );
    }
    assert_eq!(
        classify_egress(&workspace.egress, "gateway.jarvis.invalid", 443).unwrap(),
        EgressClass::ModelGateway
    );
    assert_eq!(
        classify_egress(&workspace.egress, "pypi.invalid", 443).unwrap(),
        EgressClass::PackageRegistry
    );
    assert_eq!(
        classify_egress(&workspace.egress, "Git.Example.Invalid.", 443).unwrap(),
        EgressClass::GitHost
    );
    assert!(!provider
        .egress_allows(&workspace.id, "evil.example.invalid", 443)
        .unwrap());
    assert!(!provider
        .egress_allows(&workspace.id, "git.example.invalid", 22)
        .unwrap());
    assert_eq!(
        classify_egress(
            &EgressPolicy {
                model_gateway: Vec::new(),
                package_registries: Vec::new(),
                git_hosts: Vec::new(),
            },
            "gateway.jarvis.invalid",
            443
        )
        .unwrap(),
        EgressClass::Denied
    );

    let recorded: RecordedEgress =
        serde_json::from_str(&fs::read_to_string(provider.egress_path("repo", "net")).unwrap())
            .unwrap();
    assert_eq!(recorded.enforcement, EgressEnforcement::Recorded);
    assert!(!recorded.proxy_started);
    assert_eq!(recorded.policy, workspace.egress);
    assert!(!workspace.fidelity.egress_proxy_started);

    let mut wildcard = allowlist();
    wildcard.model_gateway = vec![endpoint("*", 443)];
    let err = provider
        .ensure(
            &spec(
                "wildcard",
                ContainerRuntime::Runc,
                wildcard,
                &[],
                budget(1_000, 1_000, 1_000),
            ),
            &secrets(&[]),
        )
        .unwrap_err();
    assert!(err.to_string().contains("exact hostname"), "{err}");
    assert!(!provider.record_path("repo", "wildcard").exists());
}

#[test]
fn fr_7_5_injects_only_secrets_named_by_the_card_manifest() {
    let root = TempRoot::new();
    let mut provider = ContainerProvider::mock(root.path("data"));
    let token = "model-token-value-9f3c";
    let other = "other-secret-not-in-manifest-22aa";
    let spy = SpySource {
        inner: secrets(&[("MODEL_TOKEN", token), ("OTHER_SECRET", other)]),
        looked_up: Mutex::new(Vec::new()),
    };
    let workspace = provider
        .ensure(
            &spec(
                "scoped",
                ContainerRuntime::Runc,
                allowlist(),
                &["MODEL_TOKEN"],
                budget(1_000, 1_000, 1_000),
            ),
            &spy,
        )
        .unwrap();

    assert_eq!(workspace.injected_secrets, vec!["MODEL_TOKEN".to_string()]);
    assert_eq!(
        spy.looked_up.lock().unwrap().as_slice(),
        ["MODEL_TOKEN".to_string()]
    );
    let env_path = provider.secret_env_path("repo", "scoped");
    let env_file = fs::read_to_string(&env_path).unwrap();
    assert_eq!(env_file, format!("MODEL_TOKEN={token}\n"));
    assert!(!env_file.contains("OTHER_SECRET"));
    assert!(!env_file.contains(other));
    let record = fs::read_to_string(provider.record_path("repo", "scoped")).unwrap();
    let egress = fs::read_to_string(provider.egress_path("repo", "scoped")).unwrap();
    assert!(!record.contains(token), "{record}");
    assert!(!record.contains(other), "{record}");
    assert!(!egress.contains(token));
    assert!(!egress.contains(other));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let file_mode = fs::metadata(&env_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(file_mode, 0o600);
        let dir_mode = fs::metadata(env_path.parent().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(dir_mode, 0o700);
    }

    let missing = provider
        .ensure(
            &spec(
                "missing",
                ContainerRuntime::Runc,
                allowlist(),
                &["MISSING_SECRET"],
                budget(1_000, 1_000, 1_000),
            ),
            &spy,
        )
        .unwrap_err();
    assert!(missing.to_string().contains("MISSING_SECRET"), "{missing}");
    assert!(missing.to_string().contains("not available to this card"));
    assert!(!provider.secret_env_path("repo", "missing").exists());
    assert_eq!(provider.list().unwrap().len(), 1);

    let duplicate = provider
        .ensure(
            &spec(
                "duplicate",
                ContainerRuntime::Runc,
                allowlist(),
                &["MODEL_TOKEN", "MODEL_TOKEN"],
                budget(1_000, 1_000, 1_000),
            ),
            &spy,
        )
        .unwrap_err();
    assert!(
        duplicate.to_string().contains("more than once"),
        "{duplicate}"
    );

    let lowercase = provider
        .ensure(
            &spec(
                "lowercase",
                ContainerRuntime::Runc,
                allowlist(),
                &["model_token"],
                budget(1_000, 1_000, 1_000),
            ),
            &spy,
        )
        .unwrap_err();
    assert!(lowercase.to_string().contains("uppercase"), "{lowercase}");
}

#[test]
fn fr_7_6_merged_or_dropped_archives_then_destroys_after_retention() {
    assert_eq!(DEFAULT_RETENTION_MS, 86_400_000);

    let root = TempRoot::new();
    let mut defaults = ContainerProvider::mock(root.path("default"));
    assert_eq!(defaults.retention_ms(), DEFAULT_RETENTION_MS);
    let sample = defaults
        .ensure(
            &spec(
                "sample",
                ContainerRuntime::Runc,
                allowlist(),
                &[],
                budget(1_000, 1_000, 1_000),
            ),
            &secrets(&[]),
        )
        .unwrap();
    let archived_default = defaults
        .archive_for_disposal(&sample.id, CardDisposition::Merged, 1_000)
        .unwrap();
    assert_eq!(
        archived_default.destroy_after_ms,
        Some(1_000 + DEFAULT_RETENTION_MS)
    );
    assert!(defaults
        .reap(1_000 + DEFAULT_RETENTION_MS - 1)
        .unwrap()
        .is_empty());

    let secret = "retention-secret-value-77";
    let mut provider = ContainerProvider::mock(root.path("data")).with_retention(1_000);
    let limits = budget(1_000, 1_000, 1_000);
    let source = secrets(&[("MODEL_TOKEN", secret)]);
    let merged = provider
        .ensure(
            &spec(
                "merged",
                ContainerRuntime::Runc,
                allowlist(),
                &["MODEL_TOKEN"],
                limits,
            ),
            &source,
        )
        .unwrap();
    let dropped = provider
        .ensure(
            &spec(
                "dropped",
                ContainerRuntime::Runsc,
                allowlist(),
                &["MODEL_TOKEN"],
                limits,
            ),
            &source,
        )
        .unwrap();
    let running = provider
        .ensure(
            &spec(
                "still-running",
                ContainerRuntime::Runc,
                allowlist(),
                &["MODEL_TOKEN"],
                limits,
            ),
            &source,
        )
        .unwrap();

    let merged = provider
        .archive_for_disposal(&merged.id, CardDisposition::Merged, 5_000)
        .unwrap();
    let dropped = provider
        .archive_for_disposal(&dropped.id, CardDisposition::Dropped, 5_000)
        .unwrap();
    assert_eq!(merged.state, ContainerState::AwaitingDestroy);
    assert_eq!(dropped.state, ContainerState::AwaitingDestroy);
    assert_eq!(merged.disposition, Some(CardDisposition::Merged));
    assert_eq!(dropped.disposition, Some(CardDisposition::Dropped));
    assert_eq!(merged.destroy_after_ms, Some(6_000));
    assert_eq!(dropped.destroy_after_ms, Some(6_000));
    assert!(!provider.secret_env_path("repo", "merged").exists());
    assert!(!provider.secret_env_path("repo", "dropped").exists());
    assert!(provider.secret_env_path("repo", "still-running").is_file());

    for card in ["merged", "dropped"] {
        let dir = provider.archive_dir("repo", card);
        let tree = read_tree(&dir);
        assert!(tree.contains("MOCK "), "{tree}");
        assert!(!tree.contains(secret), "{tree}");
        assert!(dir.join("logs.txt").is_file());
        assert!(dir.join("egress.json").is_file());
        assert!(dir.join("egress.rules").is_file());
        assert!(dir.join("record.json").is_file());
        assert!(!dir.join(format!("{card}.env")).exists());
        assert!(fs::read_dir(&dir).unwrap().all(|entry| entry
            .unwrap()
            .path()
            .extension()
            .and_then(|ext| ext.to_str())
            != Some("env")));
    }

    assert!(provider.reap(5_999).unwrap().is_empty());
    assert_eq!(provider.list().unwrap().len(), 3);

    let reaped = provider.reap(6_000).unwrap();
    let mut ids: Vec<_> = reaped.into_iter().map(|item| item.id).collect();
    let mut sorted = ids.clone();
    sorted.sort();
    assert_eq!(ids, sorted);
    ids.sort();
    assert_eq!(ids, vec![dropped.id.clone(), merged.id.clone()]);
    assert!(provider
        .archive_dir("repo", "merged")
        .join("logs.txt")
        .is_file());
    assert!(provider
        .archive_dir("repo", "dropped")
        .join("logs.txt")
        .is_file());
    assert!(!provider.record_path("repo", "merged").exists());
    assert!(!provider.record_path("repo", "dropped").exists());
    let left = provider.list().unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].id, running.id);
    assert_eq!(left[0].state, ContainerState::Running);
}

#[test]
fn fr_7_7_budget_pause_sets_blocked_reason_for_cpu_memory_and_time() {
    let root = TempRoot::new();
    let data = root.path("data");
    let mut provider = ContainerProvider::mock(&data);
    let source = secrets(&[]);
    let wide = budget(1_000_000, 1_000_000, 1_000_000);

    let cpu = provider
        .ensure(
            &spec("cpu", ContainerRuntime::Runc, allowlist(), &[], wide),
            &source,
        )
        .unwrap();
    let memory = provider
        .ensure(
            &spec(
                "memory",
                ContainerRuntime::Runc,
                allowlist(),
                &[],
                budget(1_000_000, 100, 1_000_000),
            ),
            &source,
        )
        .unwrap();
    let time = provider
        .ensure(
            &spec(
                "time",
                ContainerRuntime::Runc,
                allowlist(),
                &[],
                budget(1_000_000, 1_000_000, 50),
            ),
            &source,
        )
        .unwrap();
    let all = provider
        .ensure(
            &spec(
                "all",
                ContainerRuntime::Runsc,
                allowlist(),
                &[],
                budget(1, 1, 1),
            ),
            &source,
        )
        .unwrap();

    let within = provider
        .observe_usage(
            &cpu.id,
            ResourceUsage {
                cpu_millicores: 1_000_000,
                memory_bytes: 1_000_000,
                elapsed_ms: 1_000_000,
            },
        )
        .unwrap();
    assert!(
        matches!(within, UsageOutcome::WithinBudget(ref ws) if ws.state == ContainerState::Running)
    );

    let paused = provider
        .observe_usage(
            &cpu.id,
            ResourceUsage {
                cpu_millicores: 1_000_001,
                memory_bytes: 1_000_000,
                elapsed_ms: 1_000_000,
            },
        )
        .unwrap();
    match paused {
        UsageOutcome::Paused {
            workspace,
            budgets,
            blocked_reason,
        } => {
            assert_eq!(budgets, vec![BudgetKind::Cpu]);
            assert_eq!(blocked_reason, "cpu budget");
            assert_eq!(blocked_reason, jarvis_workspace::blocked_reason(&budgets));
            assert_eq!(workspace.state, ContainerState::Paused);
            assert_eq!(workspace.blocked_reason.as_deref(), Some("cpu budget"));
        }
        other => panic!("cpu sample should pause: {other:?}"),
    }
    let again = provider
        .observe_usage(
            &cpu.id,
            ResourceUsage {
                cpu_millicores: 9,
                memory_bytes: 9,
                elapsed_ms: 9,
            },
        )
        .unwrap();
    match again {
        UsageOutcome::Paused { blocked_reason, .. } => assert_eq!(blocked_reason, "cpu budget"),
        other => panic!("second sample keeps the pause: {other:?}"),
    }
    assert_eq!(
        provider
            .logs(&cpu.id)
            .unwrap()
            .matches("MOCK paused: cpu budget")
            .count(),
        1
    );
    let still = provider
        .ensure(
            &spec("cpu", ContainerRuntime::Runc, allowlist(), &[], wide),
            &source,
        )
        .unwrap();
    assert_eq!(still.state, ContainerState::Paused);
    assert_eq!(still.blocked_reason.as_deref(), Some("cpu budget"));

    let reloaded = ContainerProvider::mock(&data);
    let saved = reloaded
        .list()
        .unwrap()
        .into_iter()
        .find(|workspace| workspace.id == cpu.id)
        .unwrap();
    assert_eq!(saved.state, ContainerState::Paused);
    assert_eq!(saved.blocked_reason.as_deref(), Some("cpu budget"));

    let resumed = provider.resume(&cpu.id).unwrap();
    assert_eq!(resumed.state, ContainerState::Running);
    assert_eq!(resumed.blocked_reason, None);
    assert!(resumed.blocked_budgets.is_empty());
    assert_eq!(resumed.fidelity.label, "MOCK");

    expect_pause(
        &mut provider,
        &memory.id,
        ResourceUsage {
            cpu_millicores: 1,
            memory_bytes: 100,
            elapsed_ms: 1,
        },
        ResourceUsage {
            cpu_millicores: 1,
            memory_bytes: 101,
            elapsed_ms: 1,
        },
        &[BudgetKind::Memory],
        "memory budget",
    );
    expect_pause(
        &mut provider,
        &time.id,
        ResourceUsage {
            cpu_millicores: 1,
            memory_bytes: 1,
            elapsed_ms: 50,
        },
        ResourceUsage {
            cpu_millicores: 1,
            memory_bytes: 1,
            elapsed_ms: 51,
        },
        &[BudgetKind::Time],
        "time budget",
    );
    let tripled = provider
        .observe_usage(
            &all.id,
            ResourceUsage {
                cpu_millicores: 2,
                memory_bytes: 2,
                elapsed_ms: 2,
            },
        )
        .unwrap();
    match tripled {
        UsageOutcome::Paused {
            budgets,
            blocked_reason,
            workspace,
        } => {
            assert_eq!(
                budgets,
                vec![BudgetKind::Memory, BudgetKind::Cpu, BudgetKind::Time]
            );
            assert_eq!(blocked_reason, "memory budget, cpu budget, time budget");
            assert_eq!(workspace.state, ContainerState::Paused);
            assert_eq!(
                budgets_exceeded(
                    &budget(1, 1, 1),
                    &ResourceUsage {
                        cpu_millicores: 2,
                        memory_bytes: 2,
                        elapsed_ms: 2,
                    }
                ),
                budgets
            );
        }
        other => panic!("all three budgets should pause: {other:?}"),
    }

    assert_no_event_log(&data);
}

fn expect_pause(
    provider: &mut ContainerProvider,
    id: &str,
    within: ResourceUsage,
    over: ResourceUsage,
    kinds: &[BudgetKind],
    reason: &str,
) {
    let held = provider.observe_usage(id, within).unwrap();
    assert!(matches!(held, UsageOutcome::WithinBudget(_)), "{held:?}");
    let paused = provider.observe_usage(id, over).unwrap();
    match paused {
        UsageOutcome::Paused {
            budgets,
            blocked_reason,
            workspace,
        } => {
            assert_eq!(budgets, kinds);
            assert_eq!(blocked_reason, reason);
            assert_eq!(workspace.state, ContainerState::Paused);
            assert_eq!(workspace.blocked_reason.as_deref(), Some(reason));
        }
        other => panic!("{id} should pause on {reason}: {other:?}"),
    }
}

#[test]
fn container_supervisor_ensure_stop_reset_destroy_list_and_second_ensure_returns_the_same_workspace(
) {
    let root = TempRoot::new();
    let data = root.path("data");
    let mut provider = ContainerProvider::mock(&data);
    let spec = spec(
        "c-supervisor",
        ContainerRuntime::Runc,
        allowlist(),
        &["MODEL_TOKEN"],
        budget(500, 500, 500),
    );
    let source = secrets(&[("MODEL_TOKEN", "supervisor-secret-value")]);
    let created = ContainerSupervisor::ensure(&mut provider, &spec, &source).unwrap();
    let second = ContainerSupervisor::ensure(&mut provider, &spec, &secrets(&[])).unwrap();
    assert_eq!(second, created);
    assert_eq!(created.branch, "jarvis/c-supervisor-workspace");
    assert!(!created.fidelity.repo_cloned);
    assert_eq!(
        ContainerSupervisor::list(&provider).unwrap(),
        vec![created.clone()]
    );
    assert!(!data.join("worktrees").exists());
    assert!(!data.join("microvm").exists());
    assert!(data.join("container-records").is_dir());

    let stopped = ContainerSupervisor::stop(&mut provider, &created.id).unwrap();
    assert_eq!(stopped.state, ContainerState::Stopped);
    assert!(provider.record_path("repo", "c-supervisor").is_file());

    let restarted = ContainerSupervisor::ensure(&mut provider, &spec, &secrets(&[])).unwrap();
    assert_eq!(restarted, created);

    let reset = ContainerSupervisor::reset(&mut provider, &created.id, &source).unwrap();
    assert_eq!(reset.id, created.id);
    assert_eq!(reset.state, ContainerState::Running);
    assert_eq!(reset.injected_secrets, vec!["MODEL_TOKEN".to_string()]);
    let env_file = fs::read_to_string(provider.secret_env_path("repo", "c-supervisor")).unwrap();
    assert_eq!(env_file, "MODEL_TOKEN=supervisor-secret-value\n");

    ContainerSupervisor::destroy(&mut provider, &created.id).unwrap();
    assert!(ContainerSupervisor::list(&provider).unwrap().is_empty());
    assert!(!provider.secret_env_path("repo", "c-supervisor").exists());
    assert!(!provider.record_path("repo", "c-supervisor").exists());
    assert!(!provider.egress_path("repo", "c-supervisor").exists());
    assert!(!provider.egress_rules_path("repo", "c-supervisor").exists());
}

#[test]
fn fr_7_4_recorded_egress_rules_deny_by_default_and_reject_reserved_hosts() {
    let root = TempRoot::new();
    let data = root.path("data");
    let mut provider = ContainerProvider::mock(&data);
    let secret = "egress-secret-value-not-in-rules";
    let mut policy = allowlist();
    policy.git_hosts.push(endpoint("1.2.3.4", 443));
    policy.git_hosts.push(endpoint("10.1.2.3", 22));
    let workspace = provider
        .ensure(
            &spec(
                "rules",
                ContainerRuntime::Runsc,
                policy,
                &["MODEL_TOKEN"],
                budget(1_500, 134_217_728, 60_000),
            ),
            &secrets(&[("MODEL_TOKEN", secret)]),
        )
        .unwrap();

    assert_eq!(workspace.fidelity.label, "MOCK");
    assert!(!workspace.fidelity.egress_proxy_started);
    assert!(!workspace.fidelity.docker_executed);
    assert_eq!(
        workspace.fidelity.egress_enforcement,
        EgressEnforcement::Recorded
    );
    assert_eq!(workspace.runtime, ContainerRuntime::Runsc);

    let rules = fs::read_to_string(provider.egress_rules_path("repo", "rules")).unwrap();
    let expected = render_egress_rules(&workspace.egress);
    assert_eq!(rules, expected);
    assert!(rules.contains("# proxy_started: false\n"), "{rules}");
    assert!(rules.ends_with("deny\n"), "{rules}");
    assert!(rules.contains("allow model_gateway gateway.jarvis.invalid 443\n"));
    assert!(rules.contains("allow package_registry pypi.invalid 443\n"));
    assert!(rules.contains("allow git_host git.example.invalid 443\n"));
    assert!(rules.contains("allow git_host 1.2.3.4 443\n"));
    assert!(rules.contains("allow git_host 10.1.2.3 22\n"));
    assert!(!rules.contains(secret), "{rules}");
    assert!(!rules
        .lines()
        .any(|line| line.starts_with("allow") && line.contains('*')));

    let recorded: RecordedEgress =
        serde_json::from_str(&fs::read_to_string(provider.egress_path("repo", "rules")).unwrap())
            .unwrap();
    assert_eq!(recorded.enforcement, EgressEnforcement::Recorded);
    assert!(!recorded.proxy_started);
    assert_eq!(recorded.rules, rules);
    assert!(!recorded.rules.contains(secret));

    assert!(provider
        .egress_allows(&workspace.id, "1.2.3.4", 443)
        .unwrap());
    assert!(provider
        .egress_allows(&workspace.id, "10.1.2.3", 22)
        .unwrap());
    assert!(!provider
        .egress_allows(&workspace.id, "10.1.2.3", 443)
        .unwrap());
    assert!(!provider
        .egress_allows(&workspace.id, "localhost", 443)
        .unwrap());
    assert!(!provider
        .egress_allows(&workspace.id, "169.254.169.254", 80)
        .unwrap());
    assert_eq!(
        classify_egress(&workspace.egress, "LocalHost.", 443).unwrap(),
        EgressClass::Denied
    );

    let stuffed = EgressPolicy {
        model_gateway: vec![endpoint("localhost", 443)],
        package_registries: vec![endpoint("169.254.169.254", 80)],
        git_hosts: vec![endpoint("host.docker.internal", 443)],
    };
    assert_eq!(
        classify_egress(&stuffed, "localhost", 443).unwrap(),
        EgressClass::Denied
    );
    assert_eq!(
        classify_egress(&stuffed, "169.254.169.254", 80).unwrap(),
        EgressClass::Denied
    );
    let stuffed_rules = render_egress_rules(&stuffed);
    assert!(!stuffed_rules.contains("allow "));
    assert!(stuffed_rules.ends_with("deny\n"));

    for (card, host) in [
        ("loopback", "localhost"),
        ("loopback-name", "LocalHost"),
        ("loopback-ip", "127.0.0.1"),
        ("metadata-ip", "169.254.169.254"),
        ("unspecified", "0.0.0.0"),
        ("broadcast", "255.255.255.255"),
        ("docker-host", "host.docker.internal"),
        ("metadata-name", "metadata.google.internal"),
        ("ambiguous-ip", "127.0.00.1"),
    ] {
        let mut egress = allowlist();
        egress.git_hosts.push(endpoint(host, 443));
        let err = provider
            .ensure(
                &spec(
                    card,
                    ContainerRuntime::Runsc,
                    egress,
                    &[],
                    budget(1_000, 1_000, 1_000),
                ),
                &secrets(&[]),
            )
            .unwrap_err();
        let text = err.to_string();
        assert!(text.contains("reserved"), "{host}: {text}");
        assert!(!text.contains(secret), "{text}");
        assert!(!provider.record_path("repo", card).exists(), "{card}");
        assert!(!provider.egress_rules_path("repo", card).exists(), "{card}");
    }

    let plan = container_plan(
        &spec(
            "rules",
            ContainerRuntime::Runsc,
            allowlist(),
            &["MODEL_TOKEN"],
            budget(1_500, 134_217_728, 60_000),
        ),
        EngineMode::Docker,
    )
    .unwrap();
    let args = docker_run_args(&plan, &root.path("env-file")).unwrap();
    assert!(flag(&args, "--runtime", "runsc"), "{args:?}");
    assert!(flag(&args, "--cap-drop", "ALL"), "{args:?}");
    assert!(
        flag(&args, "--security-opt", "no-new-privileges:true"),
        "{args:?}"
    );
    assert!(flag(&args, "--label", "jarvis.egress=recorded"), "{args:?}");
    assert!(flag(&args, "--label", "jarvis.egress_proxy=not_started"));
    assert!(flag(&args, "--network", &plan.network));
    assert!(!flag(&args, "--network", "host"));
    assert!(!args.iter().any(|arg| arg == "--privileged"));
    assert!(!args.iter().any(|arg| arg.contains(secret)));
    assert_eq!(args.last().map(String::as_str), Some(IMAGE));

    let archived = provider
        .archive_for_disposal(&workspace.id, CardDisposition::Merged, 2_000)
        .unwrap();
    let archive_rules =
        fs::read_to_string(archived.archive_path.unwrap().join("egress.rules")).unwrap();
    assert_eq!(archive_rules, expected);
    assert!(!archive_rules.contains(secret));
    assert!(!provider.secret_env_path("repo", "rules").exists());
    assert_no_event_log(&data);
}

#[test]
fn fr_7_5_file_secret_provider_injects_only_private_named_files() {
    let root = TempRoot::new();
    let data = root.path("data");
    let vault = root.path("vault");
    let token = "file-token-value=#hash equals\"quote";
    let other = "other-file-secret-22aa";
    let world = "world-readable-secret-value";
    write_private_secret(&vault.join("MODEL_TOKEN"), &format!("{token}\n"));
    write_private_secret(&vault.join("OTHER_SECRET"), other);
    write_private_secret(&vault.join("EMPTY_SECRET"), "\n");
    fs::create_dir_all(vault.join("NOT_A_FILE")).unwrap();

    let files = FileSecretSource::new(&vault);
    let rendered = format!("{files:?}");
    assert!(!rendered.contains(token), "{rendered}");
    assert!(!rendered.contains(other), "{rendered}");

    let spy = SpySource {
        inner: files,
        looked_up: Mutex::new(Vec::new()),
    };
    let mut provider = ContainerProvider::mock(&data);
    let workspace = provider
        .ensure(
            &spec(
                "file-scoped",
                ContainerRuntime::Runsc,
                allowlist(),
                &["MODEL_TOKEN"],
                budget(1_000, 1_000, 1_000),
            ),
            &spy,
        )
        .unwrap();
    assert_eq!(workspace.fidelity.label, "MOCK");
    assert_eq!(workspace.injected_secrets, vec!["MODEL_TOKEN".to_string()]);
    assert_eq!(
        spy.looked_up.lock().unwrap().as_slice(),
        ["MODEL_TOKEN".to_string()]
    );
    let env_path = provider.secret_env_path("repo", "file-scoped");
    let env_file = fs::read_to_string(&env_path).unwrap();
    assert_eq!(env_file, format!("MODEL_TOKEN={token}\n"));
    assert!(!env_file.contains("OTHER_SECRET"));
    assert!(!env_file.contains(other));
    let record = fs::read_to_string(provider.record_path("repo", "file-scoped")).unwrap();
    let rules = fs::read_to_string(provider.egress_rules_path("repo", "file-scoped")).unwrap();
    assert!(!record.contains(token), "{record}");
    assert!(!record.contains(other), "{record}");
    assert!(!rules.contains(token));
    assert!(!rules.contains(other));
    assert!(rules.ends_with("deny\n"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&env_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    let reset = provider.reset(&workspace.id, &spy).unwrap();
    assert_eq!(reset.injected_secrets, vec!["MODEL_TOKEN".to_string()]);
    assert_eq!(
        fs::read_to_string(&env_path).unwrap(),
        format!("MODEL_TOKEN={token}\n")
    );
    assert_eq!(
        spy.looked_up.lock().unwrap().as_slice(),
        ["MODEL_TOKEN".to_string(), "MODEL_TOKEN".to_string()]
    );

    let missing = FileSecretSource::new(&vault)
        .lookup("ABSENT_SECRET")
        .unwrap();
    assert_eq!(missing, None);
    let bad_name = FileSecretSource::new(&vault)
        .lookup("../MODEL_TOKEN")
        .unwrap_err();
    assert!(bad_name.to_string().contains("uppercase"), "{bad_name}");
    assert!(!bad_name.to_string().contains(token));

    let empty = provider
        .ensure(
            &spec(
                "empty-secret",
                ContainerRuntime::Runc,
                allowlist(),
                &["EMPTY_SECRET"],
                budget(1_000, 1_000, 1_000),
            ),
            &FileSecretSource::new(&vault),
        )
        .unwrap_err();
    assert!(empty.to_string().contains("empty"), "{empty}");
    assert!(!provider.secret_env_path("repo", "empty-secret").exists());

    let not_a_file = provider
        .ensure(
            &spec(
                "not-a-file",
                ContainerRuntime::Runc,
                allowlist(),
                &["NOT_A_FILE"],
                budget(1_000, 1_000, 1_000),
            ),
            &FileSecretSource::new(&vault),
        )
        .unwrap_err();
    assert!(
        not_a_file.to_string().contains("not a file"),
        "{not_a_file}"
    );
    assert!(!provider.record_path("repo", "not-a-file").exists());

    let injected = provider
        .ensure(
            &spec(
                "newline",
                ContainerRuntime::Runc,
                allowlist(),
                &["MODEL_TOKEN"],
                budget(1_000, 1_000, 1_000),
            ),
            &secrets(&[("MODEL_TOKEN", "line1\nEVIL_SECRET=pwned")]),
        )
        .unwrap_err();
    let injected_text = injected.to_string();
    assert!(
        injected_text.contains("control character"),
        "{injected_text}"
    );
    assert!(!injected_text.contains("EVIL_SECRET"), "{injected_text}");
    assert!(!injected_text.contains("pwned"), "{injected_text}");
    assert!(!provider.secret_env_path("repo", "newline").exists());

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        use std::os::unix::fs::PermissionsExt;
        let world_path = vault.join("WORLD_SECRET");
        write_private_secret(&world_path, world);
        fs::set_permissions(&world_path, fs::Permissions::from_mode(0o644)).unwrap();
        let world_err = provider
            .ensure(
                &spec(
                    "world",
                    ContainerRuntime::Runc,
                    allowlist(),
                    &["WORLD_SECRET"],
                    budget(1_000, 1_000, 1_000),
                ),
                &FileSecretSource::new(&vault),
            )
            .unwrap_err();
        let world_text = world_err.to_string();
        assert!(world_text.contains("0600"), "{world_text}");
        assert!(!world_text.contains(world), "{world_text}");
        assert!(!provider.secret_env_path("repo", "world").exists());

        let outside = root.path("outside-secret");
        write_private_secret(&outside, "outside-value-should-not-load");
        symlink(&outside, vault.join("LINKED_TOKEN")).unwrap();
        let link_err = FileSecretSource::new(&vault)
            .lookup("LINKED_TOKEN")
            .unwrap_err();
        let link_text = link_err.to_string();
        assert!(link_text.contains("symlink"), "{link_text}");
        assert!(
            !link_text.contains("outside-value-should-not-load"),
            "{link_text}"
        );
    }

    let map = secrets(&[("MODEL_TOKEN", token), ("OTHER_SECRET", other)]);
    let map_debug = format!("{map:?}");
    assert!(map_debug.contains("MODEL_TOKEN"), "{map_debug}");
    assert!(!map_debug.contains(token), "{map_debug}");
    assert!(!map_debug.contains(other), "{map_debug}");

    let calls = std::sync::Arc::new(Mutex::new(Vec::new()));
    let counted = SharedCount {
        inner: secrets(&[("MODEL_TOKEN", token), ("OTHER_SECRET", other)]),
        calls: std::sync::Arc::clone(&calls),
    };
    let grant = GrantSecretSource::new(["MODEL_TOKEN"], counted);
    assert_eq!(grant.lookup("OTHER_SECRET").unwrap(), None);
    assert!(calls.lock().unwrap().is_empty());
    assert_eq!(grant.lookup("MODEL_TOKEN").unwrap().as_deref(), Some(token));
    assert_eq!(
        calls.lock().unwrap().as_slice(),
        ["MODEL_TOKEN".to_string()]
    );
    let grant_debug = format!(
        "{:?}",
        GrantSecretSource::new(
            ["MODEL_TOKEN"],
            secrets(&[("MODEL_TOKEN", token), ("OTHER_SECRET", other)])
        )
    );
    assert!(grant_debug.contains("MODEL_TOKEN"), "{grant_debug}");
    assert!(!grant_debug.contains(token), "{grant_debug}");
    assert!(!grant_debug.contains(other), "{grant_debug}");

    let scrubbed = redact_secret_values(&format!("seen {token} and {other}"), &[other, token]);
    assert_eq!(scrubbed, "seen [REDACTED] and [REDACTED]");
    let nested = redact_secret_values("abcd", &["ab", "abcd"]);
    assert_eq!(nested, "[REDACTED]");
    assert!(!nested.contains("ab"));

    assert_no_event_log(&data);
}
