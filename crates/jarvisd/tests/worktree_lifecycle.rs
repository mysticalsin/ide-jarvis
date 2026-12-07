//! Daemon routes for worktree create and cleanup.
//!
//! The daemon, the git repo, and the worktree are real. Retention is shortened
//! with `JARVIS_WORKTREE_RETENTION_MS` so the test does not wait 24 hours.
//! Nothing here is a MOCK workspace.

use std::fs;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[test]
fn post_v1_worktrees_creates_a_git_worktree_and_reap_removes_it_after_retention_without_a_mock_label(
) {
    let root = temp_root("create");
    let data = root.join("data");
    let repo = root.join("repo");
    let base = init_repo(&repo);
    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(&data, port);
    daemon.wait_until_listening(port);

    let body = serde_json::json!({
        "card_id": "c42",
        "slug": "fix-login",
        "repo_id": "R",
        "repo_path": repo,
        "base_commit": base,
    })
    .to_string();
    let (status, raw) = http(port, "/v1/worktrees", &body);
    assert_eq!(status, 201, "{raw}");
    assert!(!raw.contains("MOCK"), "{raw}");
    let created: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(created["mock"], false);
    assert_eq!(created["id"], "R/c42");
    assert_eq!(created["branch"], "jarvis/c42-fix-login");
    assert_eq!(created["state"], "running");
    assert_eq!(created["base_commit"], base);
    let workspace = PathBuf::from(created["path"].as_str().unwrap());
    let gitdir = fs::read_to_string(workspace.join(".git")).expect("linked worktree");
    assert!(gitdir.starts_with("gitdir:"), "{gitdir}");
    assert_eq!(git_rev_parse(&workspace, &["HEAD"]), base);
    fs::write(workspace.join("README"), "changed\n").unwrap();

    let (status, raw) = http(
        port,
        "/v1/worktrees/archive",
        &serde_json::json!({
            "repo_id": "R",
            "card_id": "c42",
            "disposition": "merged",
            "now_ms": 5_000,
        })
        .to_string(),
    );
    assert_eq!(status, 200, "{raw}");
    assert!(!raw.contains("MOCK"), "{raw}");
    let archived: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(archived["mock"], false);
    assert_eq!(archived["state"], "awaiting_destroy");
    assert_eq!(archived["disposition"], "merged");
    assert_eq!(archived["destroy_after_ms"], 6_000);
    let archive = PathBuf::from(archived["archive_path"].as_str().unwrap());
    assert_eq!(
        fs::read_to_string(archive.join("head.txt")).unwrap().trim(),
        base
    );
    assert!(fs::read_to_string(archive.join("status.txt"))
        .unwrap()
        .contains("README"));
    assert!(fs::read_to_string(archive.join("diffstat.txt"))
        .unwrap()
        .contains("README"));
    let record = fs::read_to_string(archive.join("record.json")).unwrap();
    assert!(!record.contains("MOCK"), "{record}");
    assert!(workspace.exists(), "the worktree stays during retention");

    let (status, raw) = http(
        port,
        "/v1/worktrees/reap",
        &serde_json::json!({"now_ms": 5_999}).to_string(),
    );
    assert_eq!(status, 200, "{raw}");
    let early: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(early["mock"], false);
    assert_eq!(early["reaped"].as_array().unwrap().len(), 0);
    assert!(workspace.exists());

    let (status, raw) = http(
        port,
        "/v1/worktrees/reap",
        &serde_json::json!({"now_ms": 6_000}).to_string(),
    );
    assert_eq!(status, 200, "{raw}");
    assert!(!raw.contains("MOCK"), "{raw}");
    let reaped: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(reaped["reaped"][0]["id"], "R/c42");
    assert!(!workspace.exists(), "reap removed the worktree");
    assert!(!branch_exists(&repo, "jarvis/c42-fix-login"));
    assert!(archive.join("head.txt").is_file(), "the archive stays");
    assert_eq!(git_rev_parse(&repo, &["refs/heads/main"]), base);

    let ghost = data.join("worktrees").join("R").join("ghost");
    fs::create_dir_all(ghost.parent().unwrap()).unwrap();
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-b",
            "jarvis/ghost-orphan",
            ghost.to_str().unwrap(),
            &base,
        ],
    );
    let (status, raw) = http(
        port,
        "/v1/worktrees/cleanup",
        &serde_json::json!({"repo_path": repo}).to_string(),
    );
    assert_eq!(status, 200, "{raw}");
    assert!(!raw.contains("MOCK"), "{raw}");
    let cleaned: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(cleaned["mock"], false);
    let removed = cleaned["removed_unrecorded"].to_string();
    assert!(removed.contains("ghost"), "{removed}");
    assert!(!ghost.exists());
    assert!(!branch_exists(&repo, "jarvis/ghost-orphan"));

    daemon.stop();
}

fn temp_root(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "jarvisd-wt-{}-{}-{}",
        name,
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&path).unwrap();
    path
}

fn ephemeral_port() -> u16 {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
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
    git_rev_parse(path, &["HEAD"])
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

fn git_rev_parse(cwd: &Path, args: &[&str]) -> String {
    let mut full = vec!["rev-parse"];
    full.extend_from_slice(args);
    git(cwd, &full)
}

fn branch_exists(repo: &Path, branch: &str) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(repo)
        .args([
            "show-ref",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch}"),
        ])
        .status()
        .unwrap()
        .success()
}

fn http(port: u16, path: &str, body: &str) -> (u16, String) {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).unwrap();
    let mut raw = String::new();
    stream.read_to_string(&mut raw).unwrap();
    let (head, rest) = raw.split_once("\r\n\r\n").unwrap();
    let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
    (status, rest.to_owned())
}

struct Daemon {
    child: Option<Child>,
    stdout: Option<JoinHandle<String>>,
    stderr: Option<JoinHandle<String>>,
}

impl Daemon {
    fn spawn(data: &Path, port: u16) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
            .args([
                "--port",
                &port.to_string(),
                "--data-dir",
                data.to_str().unwrap(),
            ])
            .env("JARVIS_WORKTREE_RETENTION_MS", "1000")
            .env_remove("JARVIS_T4_COMMAND")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn jarvisd");
        let stdout = pipe(child.stdout.take().unwrap());
        let stderr = pipe(child.stderr.take().unwrap());
        Self {
            child: Some(child),
            stdout: Some(stdout),
            stderr: Some(stderr),
        }
    }

    fn wait_until_listening(&mut self, port: u16) {
        let start = Instant::now();
        loop {
            if TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_ok() {
                return;
            }
            if start.elapsed() > Duration::from_secs(15) {
                let (stdout, stderr) = self.output();
                panic!("jarvisd did not listen\nstdout:\n{stdout}\nstderr:\n{stderr}");
            }
            thread::sleep(Duration::from_millis(30));
        }
    }

    fn stop(&mut self) {
        let _ = self.output();
    }

    fn output(&mut self) -> (String, String) {
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.child = None;
        let stdout = self
            .stdout
            .take()
            .map(|handle| handle.join().unwrap_or_default())
            .unwrap_or_default();
        let stderr = self
            .stderr
            .take()
            .map(|handle| handle.join().unwrap_or_default())
            .unwrap_or_default();
        (stdout, stderr)
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(handle) = self.stdout.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.stderr.take() {
            let _ = handle.join();
        }
    }
}

fn pipe(mut reader: impl Read + Send + 'static) -> JoinHandle<String> {
    thread::spawn(move || {
        let mut buf = String::new();
        let _ = reader.read_to_string(&mut buf);
        buf
    })
}
