//! Regression: one card's workspace cannot overwrite another card's.
//!
//! US-007 gives every card its own worktree and branch so agents do not
//! overwrite each other. The worktree cases use a real temporary git
//! repository and `git rev-parse`. The container engine and the Apple
//! Virtualization guest are MOCK records: they do not start a container or a
//! virtual machine.

use jarvis_workspace::{
    container_plan, docker_network_create_args, docker_run_args, AllowedEndpoint, AppleVzProvider,
    CardManifest, ContainerProvider, ContainerRuntime, ContainerSpec, EgressPolicy, EngineMode,
    MapSecretSource, ResourceBudget, WorkspaceError, WorkspaceProvider, WorkspaceSpec,
    WorkspaceState, WorktreeProvider, MOCK_LABEL,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

const IMAGE: &str = "example.invalid/jarvis-agent:test";
const SECRET_A: &str = "card-a-secret-9f3c";
const SECRET_B: &str = "card-b-secret-22aa";
const SECRET_A_NEXT: &str = "card-a-secret-next";
const SECRET_B_OTHER: &str = "card-b-secret-should-not-leak";

struct TempRoot {
    path: PathBuf,
}

impl TempRoot {
    fn new() -> Self {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("jarvis-iso-{}-{n}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn repo(&self, name: &str) -> PathBuf {
        self.path.join(name)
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

fn git(cwd: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(cwd)
        .args(args)
        .env("GIT_AUTHOR_NAME", "Jarvis Test")
        .env("GIT_AUTHOR_EMAIL", "jarvis-test@example.com")
        .env("GIT_COMMITTER_NAME", "Jarvis Test")
        .env("GIT_COMMITTER_EMAIL", "jarvis-test@example.com")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .output()
        .unwrap_or_else(|err| panic!("failed to run git {args:?}: {err}"));
    assert!(
        output.status.success(),
        "git -C {} {args:?} failed: {}",
        cwd.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn git_ok(cwd: &Path, args: &[&str]) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(cwd)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap_or_else(|err| panic!("failed to run git {args:?}: {err}"))
        .success()
}

fn git_rev_parse(cwd: &Path, args: &[&str]) -> String {
    let mut full = vec!["rev-parse"];
    full.extend_from_slice(args);
    git(cwd, &full)
}

fn init_repo(path: &Path) -> String {
    fs::create_dir_all(path).unwrap();
    git(path, &["init", "-b", "main"]);
    git(path, &["config", "--local", "user.name", "Jarvis Test"]);
    git(
        path,
        &["config", "--local", "user.email", "jarvis-test@example.com"],
    );
    git(path, &["config", "--local", "commit.gpgsign", "false"]);
    fs::write(path.join("README"), "base\n").unwrap();
    git(path, &["add", "README"]);
    git(path, &["commit", "-m", "base"]);
    let base = git_rev_parse(path, &["HEAD"]);
    assert_eq!(base.len(), 40, "base commit from git rev-parse");
    base
}

fn spec(repo: &Path, base: &str, card_id: &str, slug: &str, repo_id: &str) -> WorkspaceSpec {
    WorkspaceSpec {
        card_id: card_id.to_string(),
        slug: slug.to_string(),
        repo_id: repo_id.to_string(),
        repo_path: repo.to_path_buf(),
        base_commit: base.to_string(),
    }
}

fn gitdir(worktree: &Path) -> PathBuf {
    let raw = fs::read_to_string(worktree.join(".git")).expect("linked worktree .git file");
    let rest = raw
        .trim()
        .strip_prefix("gitdir:")
        .unwrap_or_else(|| panic!("not a linked worktree: {raw}"))
        .trim();
    PathBuf::from(rest)
}

fn ref_exists(repo: &Path, branch: &str) -> bool {
    git_ok(
        repo,
        &[
            "show-ref",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch}"),
        ],
    )
}

fn files_containing(dir: &Path, needle: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        if !current.exists() {
            continue;
        }
        let entries = fs::read_dir(&current).unwrap_or_else(|err| {
            panic!("read {}: {err}", current.display());
        });
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if let Ok(body) = fs::read_to_string(&path) {
                if body.contains(needle) {
                    found.push(path);
                }
            }
        }
    }
    found.sort();
    found
}

fn endpoint(host: &str, port: u16) -> AllowedEndpoint {
    AllowedEndpoint {
        host: host.to_string(),
        port,
    }
}

fn secrets(pairs: &[(&str, &str)]) -> MapSecretSource {
    let values = pairs
        .iter()
        .map(|(name, value)| ((*name).to_string(), (*value).to_string()))
        .collect::<BTreeMap<_, _>>();
    MapSecretSource::new(values)
}

fn container_spec(card_id: &str, host: &str, secret: &str) -> ContainerSpec {
    ContainerSpec {
        card_id: card_id.to_string(),
        slug: "isolate".to_string(),
        repo_id: "R".to_string(),
        image: IMAGE.to_string(),
        base_commit: "0123456789abcdef".to_string(),
        runtime: ContainerRuntime::Runc,
        egress: EgressPolicy {
            model_gateway: vec![endpoint(host, 443)],
            package_registries: vec![],
            git_hosts: vec![],
        },
        manifest: CardManifest {
            secrets: vec![secret.to_string()],
        },
        budget: ResourceBudget {
            cpu_millicores: 1_000,
            memory_bytes: 1_000,
            time_ms: 1_000,
        },
        now_ms: 1_000,
    }
}

fn assert_mock_container(workspace: &jarvis_workspace::ContainerWorkspace) {
    assert_eq!(workspace.fidelity.label, MOCK_LABEL);
    assert!(!workspace.fidelity.docker_executed);
    assert!(!workspace.fidelity.repo_cloned);
    assert!(!workspace.fidelity.egress_proxy_started);
    assert_eq!(
        workspace.fidelity.engine,
        EngineMode::Mock,
        "this record is MOCK and did not start a container"
    );
}

#[test]
fn two_cards_on_one_repo_keep_separate_worktrees_branches_and_indexes_so_a_write_in_one_does_not_appear_in_the_other_or_the_main_checkout(
) {
    let root = TempRoot::new();
    let repo = root.repo("repo");
    let base = init_repo(&repo);
    fs::write(repo.join("main-only.txt"), "main\n").unwrap();
    let mut provider = WorktreeProvider::new(root.data());
    let card_a = provider
        .ensure(&spec(&repo, &base, "cA", "alpha", "R"))
        .expect("card A");
    let card_b = provider
        .ensure(&spec(&repo, &base, "cB", "beta", "R"))
        .expect("card B");

    assert_ne!(card_a.path, card_b.path);
    assert_ne!(card_a.branch, card_b.branch);
    assert_eq!(card_a.branch, "jarvis/cA-alpha");
    assert_eq!(card_b.branch, "jarvis/cB-beta");
    let data = fs::canonicalize(root.data()).unwrap();
    let path_a = fs::canonicalize(&card_a.path).unwrap();
    let path_b = fs::canonicalize(&card_b.path).unwrap();
    assert!(path_a.starts_with(&data));
    assert!(path_b.starts_with(&data));
    assert_ne!(path_a, path_b);

    let gitdir_a = fs::canonicalize(gitdir(&card_a.path)).unwrap();
    let gitdir_b = fs::canonicalize(gitdir(&card_b.path)).unwrap();
    let main_git = fs::canonicalize(repo.join(".git")).unwrap();
    assert_ne!(gitdir_a, gitdir_b);
    assert_ne!(gitdir_a, main_git);
    assert_ne!(gitdir_b, main_git);
    assert!(gitdir_a.starts_with(&main_git));
    assert!(gitdir_b.starts_with(&main_git));

    fs::write(card_a.path.join("shared-name.txt"), "from-a\n").unwrap();
    fs::write(card_b.path.join("shared-name.txt"), "from-b\n").unwrap();
    fs::write(card_a.path.join("README"), "a-changed\n").unwrap();
    git(&card_a.path, &["add", "shared-name.txt", "README"]);
    git(&card_a.path, &["commit", "-m", "card a"]);

    assert_eq!(
        fs::read_to_string(card_b.path.join("shared-name.txt")).unwrap(),
        "from-b\n"
    );
    assert_eq!(
        fs::read_to_string(card_b.path.join("README")).unwrap(),
        "base\n"
    );
    assert!(!card_b.path.join("main-only.txt").exists());
    assert!(!repo.join("shared-name.txt").exists());
    assert_eq!(fs::read_to_string(repo.join("README")).unwrap(), "base\n");
    assert_eq!(
        fs::read_to_string(repo.join("main-only.txt")).unwrap(),
        "main\n"
    );

    let head_a = git_rev_parse(&card_a.path, &["HEAD"]);
    assert_ne!(
        head_a, base,
        "git rev-parse of card A moved after its commit"
    );
    assert_eq!(git_rev_parse(&card_b.path, &["HEAD"]), base);
    assert_eq!(git_rev_parse(&repo, &["HEAD"]), base);
    assert_eq!(
        git_rev_parse(&repo, &["refs/heads/jarvis/cA-alpha"]),
        head_a
    );
    assert_eq!(git_rev_parse(&repo, &["refs/heads/jarvis/cB-beta"]), base);
    assert_eq!(git(&card_a.path, &["diff", "--cached", "--name-only"]), "");
    assert_eq!(git(&card_b.path, &["diff", "--cached", "--name-only"]), "");
    assert_eq!(git(&repo, &["diff", "--cached", "--name-only"]), "");
    assert_eq!(
        git(&card_b.path, &["status", "--porcelain"]),
        "?? shared-name.txt"
    );
    assert_eq!(git(&repo, &["status", "--porcelain"]), "?? main-only.txt");

    let listed = git(&repo, &["worktree", "list", "--porcelain"]);
    assert!(
        listed.contains("branch refs/heads/jarvis/cA-alpha"),
        "{listed}"
    );
    assert!(
        listed.contains("branch refs/heads/jarvis/cB-beta"),
        "{listed}"
    );
    let worktrees = listed
        .lines()
        .filter(|line| line.starts_with("worktree "))
        .count();
    assert_eq!(
        worktrees, 3,
        "main checkout plus two card worktrees:\n{listed}"
    );
}

#[test]
fn stop_reset_and_destroy_of_one_card_leave_the_other_cards_files_branch_and_head_in_place() {
    let root = TempRoot::new();
    let repo = root.repo("repo");
    let base = init_repo(&repo);
    fs::write(repo.join("main-only.txt"), "main\n").unwrap();
    let mut provider = WorktreeProvider::new(root.data());
    let card_a = provider
        .ensure(&spec(&repo, &base, "cA", "alpha", "R"))
        .expect("card A");
    let card_b = provider
        .ensure(&spec(&repo, &base, "cB", "beta", "R"))
        .expect("card B");

    fs::write(card_a.path.join("README"), "a-changed\n").unwrap();
    git(&card_a.path, &["add", "README"]);
    git(&card_a.path, &["commit", "-m", "card a"]);
    let head_a = git_rev_parse(&card_a.path, &["HEAD"]);
    assert_ne!(head_a, base);
    fs::write(card_b.path.join("shared-name.txt"), "from-b\n").unwrap();
    fs::write(card_b.path.join("README"), "b-changed\n").unwrap();

    let stopped = provider.stop(&card_a.id).expect("stop A");
    assert_eq!(stopped.state, WorkspaceState::Stopped);
    let still_b = provider
        .list()
        .expect("list")
        .into_iter()
        .find(|workspace| workspace.id == card_b.id)
        .expect("card B still recorded");
    assert_eq!(still_b.state, WorkspaceState::Running);
    assert_eq!(
        fs::read_to_string(card_b.path.join("shared-name.txt")).unwrap(),
        "from-b\n"
    );
    assert_eq!(git_rev_parse(&card_b.path, &["HEAD"]), base);
    assert_eq!(git_rev_parse(&repo, &["HEAD"]), base);

    let reset = provider.reset(&card_a.id).expect("reset A");
    assert_eq!(reset.base_commit, base);
    assert_eq!(
        fs::read_to_string(card_a.path.join("README")).unwrap(),
        "base\n"
    );
    assert_eq!(git_rev_parse(&card_a.path, &["HEAD"]), base);
    assert_eq!(git_rev_parse(&repo, &["refs/heads/jarvis/cA-alpha"]), base);
    assert_eq!(
        fs::read_to_string(card_b.path.join("README")).unwrap(),
        "b-changed\n"
    );
    assert_eq!(
        fs::read_to_string(card_b.path.join("shared-name.txt")).unwrap(),
        "from-b\n"
    );
    assert_eq!(git_rev_parse(&card_b.path, &["HEAD"]), base);
    assert_eq!(git_rev_parse(&repo, &["refs/heads/jarvis/cB-beta"]), base);
    assert_eq!(git_rev_parse(&repo, &["HEAD"]), base);
    assert_eq!(
        fs::read_to_string(repo.join("main-only.txt")).unwrap(),
        "main\n"
    );
    assert_eq!(fs::read_to_string(repo.join("README")).unwrap(), "base\n");

    provider.destroy(&card_a.id).expect("destroy A");
    assert!(!card_a.path.exists());
    assert!(!ref_exists(&repo, "jarvis/cA-alpha"));
    assert!(card_b.path.is_dir());
    assert!(ref_exists(&repo, "jarvis/cB-beta"));
    assert_eq!(
        fs::read_to_string(card_b.path.join("shared-name.txt")).unwrap(),
        "from-b\n"
    );
    assert_eq!(git_rev_parse(&card_b.path, &["HEAD"]), base);
    assert_eq!(git_rev_parse(&repo, &["HEAD"]), base);
    assert_eq!(
        fs::read_to_string(repo.join("main-only.txt")).unwrap(),
        "main\n"
    );
    let listed = provider.list().expect("list after destroy");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, card_b.id);
}

#[test]
fn a_path_segment_that_would_escape_a_card_workspace_is_rejected_for_worktree_container_and_apple_vz(
) {
    let root = TempRoot::new();
    let repo = root.repo("repo");
    let base = init_repo(&repo);
    let mut worktrees = WorktreeProvider::new(root.data());
    let mut containers = ContainerProvider::mock(root.data());
    let mut guests = AppleVzProvider::mock(root.data(), "proj");
    let source = secrets(&[]);

    let bad_cards = ["../escape", "..", "c/x", "", "a b"];
    for card_id in bad_cards {
        let err = worktrees
            .ensure(&spec(&repo, &base, card_id, "ok", "R"))
            .expect_err("worktree card");
        assert!(
            matches!(err, WorkspaceError::Invalid { .. }),
            "worktree card `{card_id}`: {err}"
        );
        let err = containers
            .ensure(
                &container_spec(card_id, "a.gateway.invalid", "CARD_A_TOKEN"),
                &source,
            )
            .expect_err("container card");
        assert!(
            matches!(err, WorkspaceError::Invalid { .. }),
            "container card `{card_id}`: {err}"
        );
        let err = guests
            .ensure(&spec(&repo, "abc123", card_id, "ok", "R"))
            .expect_err("guest card");
        assert!(
            matches!(err, WorkspaceError::Invalid { .. }),
            "guest card `{card_id}`: {err}"
        );
    }

    for (kind, repo_id, slug) in [("repo", "../escape", "ok"), ("slug", "R", "../escape")] {
        let err = worktrees
            .ensure(&spec(&repo, &base, "c-ok", slug, repo_id))
            .expect_err("worktree");
        assert!(
            matches!(err, WorkspaceError::Invalid { .. }),
            "worktree {kind}: {err}"
        );
        let mut spec = container_spec("c-ok", "a.gateway.invalid", "CARD_A_TOKEN");
        spec.repo_id = repo_id.to_string();
        spec.slug = slug.to_string();
        let err = containers.ensure(&spec, &source).expect_err("container");
        assert!(
            matches!(err, WorkspaceError::Invalid { .. }),
            "container {kind}: {err}"
        );
        let err = guests
            .ensure(&spec_ws(&repo, "c-ok", slug, repo_id))
            .expect_err("guest");
        assert!(
            matches!(err, WorkspaceError::Invalid { .. }),
            "guest {kind}: {err}"
        );
    }

    assert!(worktrees.list().expect("worktrees").is_empty());
    assert!(containers.list().expect("containers").is_empty());
    assert!(guests.list().expect("guests").is_empty());
    assert_eq!(git_rev_parse(&repo, &["HEAD"]), base);
    assert!(!root.path.join("escape").exists());
    assert!(!root.data().join("worktrees").exists());
    assert!(!root.data().join("container-records").exists());
    assert!(!root.data().join("apple-vz").exists());
    let mut names = fs::read_dir(&root.path)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    names.sort();
    assert_eq!(names, vec!["repo".to_string()]);
}

fn spec_ws(repo: &Path, card_id: &str, slug: &str, repo_id: &str) -> WorkspaceSpec {
    WorkspaceSpec {
        card_id: card_id.to_string(),
        slug: slug.to_string(),
        repo_id: repo_id.to_string(),
        repo_path: repo.to_path_buf(),
        base_commit: "abc123".to_string(),
    }
}

#[test]
fn two_container_cards_keep_separate_secret_files_egress_policies_and_networks_and_are_labeled_mock(
) {
    let root = TempRoot::new();
    let mut provider = ContainerProvider::mock(root.data());
    let spec_a = container_spec("c-a", "a.gateway.invalid", "CARD_A_TOKEN");
    let spec_b = container_spec("c-b", "b.git.invalid", "CARD_B_TOKEN");
    let source = secrets(&[("CARD_A_TOKEN", SECRET_A), ("CARD_B_TOKEN", SECRET_B)]);
    let card_a = provider.ensure(&spec_a, &source).expect("card A");
    let card_b = provider.ensure(&spec_b, &source).expect("card B");
    assert_mock_container(&card_a);
    assert_mock_container(&card_b);
    assert_ne!(card_a.id, card_b.id);

    let env_a = provider.secret_env_path("R", "c-a");
    let env_b = provider.secret_env_path("R", "c-b");
    assert_ne!(env_a, env_b);
    assert_eq!(
        fs::read_to_string(&env_a).unwrap(),
        format!("CARD_A_TOKEN={SECRET_A}\n")
    );
    assert_eq!(
        fs::read_to_string(&env_b).unwrap(),
        format!("CARD_B_TOKEN={SECRET_B}\n")
    );
    assert_eq!(
        files_containing(&root.data(), SECRET_A),
        vec![env_a.clone()]
    );
    assert_eq!(
        files_containing(&root.data(), SECRET_B),
        vec![env_b.clone()]
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&env_a), 0o600);
        assert_eq!(mode(&env_b), 0o600);
    }

    let egress_a = fs::read_to_string(provider.egress_path("R", "c-a")).unwrap();
    let egress_b = fs::read_to_string(provider.egress_path("R", "c-b")).unwrap();
    assert!(egress_a.contains("a.gateway.invalid"));
    assert!(!egress_a.contains("b.git.invalid"));
    assert!(egress_b.contains("b.git.invalid"));
    assert!(!egress_b.contains("a.gateway.invalid"));
    let record_a = fs::read_to_string(provider.record_path("R", "c-a")).unwrap();
    assert!(
        record_a.contains("\"label\": \"MOCK\""),
        "container record must show MOCK: {record_a}"
    );
    assert!(
        record_a.contains("\"docker_executed\": false"),
        "{record_a}"
    );
    assert!(!record_a.contains(SECRET_A), "{record_a}");
    assert!(!record_a.contains(SECRET_B), "{record_a}");
    assert!(provider
        .egress_allows(&card_a.id, "a.gateway.invalid", 443)
        .unwrap());
    assert!(!provider
        .egress_allows(&card_a.id, "b.git.invalid", 443)
        .unwrap());
    assert!(provider
        .egress_allows(&card_b.id, "b.git.invalid", 443)
        .unwrap());
    assert!(!provider
        .egress_allows(&card_b.id, "a.gateway.invalid", 443)
        .unwrap());

    let plan_a = container_plan(&spec_a, EngineMode::Mock).unwrap();
    let plan_b = container_plan(&spec_b, EngineMode::Mock).unwrap();
    assert_ne!(plan_a.name, plan_b.name);
    assert_ne!(plan_a.network, plan_b.network);
    let args_a = docker_run_args(&plan_a, &env_a).unwrap();
    let args_b = docker_run_args(&plan_b, &env_b).unwrap();
    assert!(args_a.iter().any(|arg| arg == &plan_a.network));
    assert!(args_a.iter().any(|arg| arg == &env_a.display().to_string()));
    assert!(!args_a
        .iter()
        .any(|arg| { arg == &plan_b.network || arg.contains(SECRET_A) || arg.contains(SECRET_B) }));
    assert!(!args_b
        .iter()
        .any(|arg| { arg == &plan_a.network || arg.contains(SECRET_A) || arg.contains(SECRET_B) }));
    let network_a = docker_network_create_args(&plan_a.network).unwrap();
    assert!(network_a.iter().any(|arg| arg == "--internal"));
    assert!(!network_a.iter().any(|arg| arg == &plan_b.network));
    assert_eq!(args_a[0], "docker");
    assert_eq!(args_a[1], "run");

    let env_b_before = fs::read_to_string(&env_b).unwrap();
    let next = secrets(&[
        ("CARD_A_TOKEN", SECRET_A_NEXT),
        ("CARD_B_TOKEN", SECRET_B_OTHER),
    ]);
    let reset = provider.reset(&card_a.id, &next).expect("reset A");
    assert_mock_container(&reset);
    assert_eq!(
        fs::read_to_string(&env_a).unwrap(),
        format!("CARD_A_TOKEN={SECRET_A_NEXT}\n")
    );
    assert!(!fs::read_to_string(&env_a).unwrap().contains(SECRET_B));
    assert!(!fs::read_to_string(&env_a).unwrap().contains(SECRET_B_OTHER));
    assert_eq!(fs::read_to_string(&env_b).unwrap(), env_b_before);

    provider.destroy(&card_a.id).expect("destroy A");
    assert!(!env_a.exists());
    assert!(files_containing(&root.data(), SECRET_A).is_empty());
    assert!(files_containing(&root.data(), SECRET_A_NEXT).is_empty());
    assert_eq!(fs::read_to_string(&env_b).unwrap(), env_b_before);
    assert_eq!(
        files_containing(&root.data(), SECRET_B),
        vec![env_b.clone()]
    );
    assert!(provider.egress_path("R", "c-b").is_file());
    assert!(!provider.egress_path("R", "c-a").exists());
    let listed = provider.list().unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, card_b.id);
    assert_eq!(listed[0].fidelity.label, MOCK_LABEL);
}

#[test]
fn two_mock_apple_vz_guests_keep_separate_directories_and_a_file_in_one_does_not_appear_in_the_other(
) {
    let root = TempRoot::new();
    let repo = root.repo("repo");
    fs::create_dir_all(&repo).unwrap();
    let mut provider = AppleVzProvider::mock(root.data(), "proj");
    let card_a = provider
        .ensure(&spec_ws(&repo, "c-a", "alpha", "R"))
        .expect("guest A");
    let card_b = provider
        .ensure(&spec_ws(&repo, "c-b", "beta", "R"))
        .expect("guest B");

    assert!(card_a.mock);
    assert!(card_b.mock);
    assert_eq!(card_a.label.as_deref(), Some(MOCK_LABEL));
    assert_eq!(card_b.label.as_deref(), Some(MOCK_LABEL));
    assert_ne!(card_a.path, card_b.path);
    let guest_root = fs::canonicalize(root.data().join("apple-vz").join("guests")).unwrap();
    let path_a = fs::canonicalize(&card_a.path).unwrap();
    let path_b = fs::canonicalize(&card_b.path).unwrap();
    assert!(path_a.starts_with(&guest_root));
    assert!(path_b.starts_with(&guest_root));
    assert_ne!(path_a, path_b);

    let marker_a = fs::read_to_string(card_a.path.join(MOCK_LABEL)).unwrap();
    let marker_b = fs::read_to_string(card_b.path.join(MOCK_LABEL)).unwrap();
    assert!(marker_a.starts_with("MOCK\n"), "{marker_a}");
    assert!(marker_b.starts_with("MOCK\n"), "{marker_b}");
    assert!(marker_a.contains("not a Linux guest"));
    fs::write(card_a.path.join("only-a.txt"), "guest-a\n").unwrap();
    fs::write(card_b.path.join("only-b.txt"), "guest-b\n").unwrap();
    assert!(!card_b.path.join("only-a.txt").exists());
    assert!(!card_a.path.join("only-b.txt").exists());
    assert!(
        !repo.join(".git").exists(),
        "MOCK guest does not create a git repo"
    );

    provider.destroy(&card_a.id).expect("destroy A");
    assert!(!card_a.path.exists());
    assert!(card_b.path.is_dir());
    assert_eq!(
        fs::read_to_string(card_b.path.join("only-b.txt")).unwrap(),
        "guest-b\n"
    );
    assert!(fs::read_to_string(card_b.path.join(MOCK_LABEL))
        .unwrap()
        .starts_with("MOCK\n"));
    let listed = provider.list().unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, card_b.id);
    assert_eq!(listed[0].label.as_deref(), Some(MOCK_LABEL));
}

#[test]
fn one_worktree_one_mock_container_and_one_mock_apple_vz_guest_do_not_share_files_secrets_or_network_policy(
) {
    let root = TempRoot::new();
    let repo = root.repo("repo");
    let base = init_repo(&repo);
    let mut worktrees = WorktreeProvider::new(root.data());
    let mut containers = ContainerProvider::mock(root.data());
    let mut guests = AppleVzProvider::mock(root.data(), "proj");

    let worktree = worktrees
        .ensure(&spec(&repo, &base, "c-wt", "work", "R"))
        .expect("worktree");
    let container = containers
        .ensure(
            &container_spec("c-ctr", "a.gateway.invalid", "CROSS_TOKEN"),
            &secrets(&[("CROSS_TOKEN", "cross-card-secret-value")]),
        )
        .expect("container");
    let guest = guests
        .ensure(&spec_ws(&repo, "c-vz", "guest", "R"))
        .expect("guest");

    assert!(!worktree.mock);
    assert!(worktree.label.is_none());
    assert_mock_container(&container);
    assert!(guest.mock);
    assert_eq!(guest.label.as_deref(), Some(MOCK_LABEL));
    assert_eq!(worktrees.list().unwrap().len(), 1);
    assert_eq!(containers.list().unwrap().len(), 1);
    assert_eq!(guests.list().unwrap().len(), 1);

    fs::write(
        worktree.path.join("only-worktree.txt"),
        "worktree-only-marker\n",
    )
    .unwrap();
    fs::write(guest.path.join("only-guest.txt"), "guest-only-marker\n").unwrap();
    let secret_path = containers.secret_env_path("R", "c-ctr");
    assert_eq!(
        fs::read_to_string(&secret_path).unwrap(),
        "CROSS_TOKEN=cross-card-secret-value\n"
    );

    assert!(files_containing(&worktree.path, "cross-card-secret-value").is_empty());
    assert!(files_containing(&guest.path, "cross-card-secret-value").is_empty());
    assert!(files_containing(&worktree.path, "guest-only-marker").is_empty());
    assert!(files_containing(&guest.path, "worktree-only-marker").is_empty());
    assert!(files_containing(
        &root.data().join("container-records"),
        "worktree-only-marker"
    )
    .is_empty());
    assert!(
        files_containing(&root.data().join("container-secrets"), "guest-only-marker").is_empty()
    );
    assert!(!provider_allows_other_host(&containers, &container.id));
    assert!(fs::read_to_string(guest.path.join(MOCK_LABEL))
        .unwrap()
        .starts_with("MOCK\n"));

    worktrees.destroy(&worktree.id).expect("destroy worktree");
    assert!(!worktree.path.exists());
    assert_eq!(
        fs::read_to_string(&secret_path).unwrap(),
        "CROSS_TOKEN=cross-card-secret-value\n"
    );
    assert_eq!(
        fs::read_to_string(guest.path.join("only-guest.txt")).unwrap(),
        "guest-only-marker\n"
    );
    assert_eq!(containers.list().unwrap().len(), 1);
    assert_eq!(guests.list().unwrap().len(), 1);

    containers
        .destroy(&container.id)
        .expect("destroy container");
    assert!(files_containing(&root.data(), "cross-card-secret-value").is_empty());
    assert_eq!(
        fs::read_to_string(guest.path.join("only-guest.txt")).unwrap(),
        "guest-only-marker\n"
    );
    assert!(fs::read_to_string(guest.path.join(MOCK_LABEL))
        .unwrap()
        .starts_with("MOCK\n"));
    assert!(guests
        .list()
        .unwrap()
        .iter()
        .all(|workspace| workspace.mock));
}

fn provider_allows_other_host(provider: &ContainerProvider, id: &str) -> bool {
    provider
        .egress_allows(id, "b.git.invalid", 443)
        .expect("egress")
}

#[test]
fn the_same_card_id_on_two_repos_is_ambiguous_and_neither_worktree_is_returned() {
    let root = TempRoot::new();
    let repo_a = root.repo("repo-a");
    let repo_b = root.repo("repo-b");
    let base_a = init_repo(&repo_a);
    let base_b = init_repo(&repo_b);
    let mut provider = WorktreeProvider::new(root.data());
    let card_a = provider
        .ensure(&spec(&repo_a, &base_a, "c42", "alpha", "repo-a"))
        .expect("repo A");
    let card_b = provider
        .ensure(&spec(&repo_b, &base_b, "c42", "beta", "repo-b"))
        .expect("repo B");
    fs::write(card_a.path.join("only-a.txt"), "alpha-tree\n").unwrap();
    fs::write(card_b.path.join("only-b.txt"), "beta-tree\n").unwrap();

    let err = provider.unique_for_card("c42").expect_err("ambiguous");
    assert!(
        matches!(err, WorkspaceError::AmbiguousCard { ref card_id } if card_id == "c42"),
        "{err}"
    );
    assert!(!err.to_string().contains("alpha-tree"));
    assert!(!err.to_string().contains("beta-tree"));
    assert_eq!(
        fs::read_to_string(card_a.path.join("only-a.txt")).unwrap(),
        "alpha-tree\n"
    );
    assert_eq!(
        fs::read_to_string(card_b.path.join("only-b.txt")).unwrap(),
        "beta-tree\n"
    );
    assert!(!card_a.path.join("only-b.txt").exists());
    assert!(!card_b.path.join("only-a.txt").exists());
    assert!(provider.unique_for_card("missing").unwrap().is_none());

    let only = provider.unique_for_card("c-solo").unwrap();
    assert!(only.is_none());
    let solo = provider
        .ensure(&spec(&repo_a, &base_a, "c-solo", "solo", "repo-a"))
        .expect("solo");
    let found = provider.unique_for_card("c-solo").unwrap().expect("one");
    assert_eq!(found.path, solo.path);
    assert_eq!(found.repo_id, "repo-a");
    assert_ne!(found.path, card_b.path);
}
