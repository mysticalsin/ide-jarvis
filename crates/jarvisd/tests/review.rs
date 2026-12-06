//! Acceptance tests for US-019. Each test name states its criterion.
//!
//! Codex is the script named by `JARVIS_CODEX_BIN`. The checkout, git worktree,
//! and `review_verdict` event are real. The prompt file is read from
//! `JARVIS_FACTORY/agents/factory-task-reviewer.md`.

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use jarvis_events::{Correlation, Envelope, EventKind, ModelFamily, TaskSize, Workspace};
use jarvis_store::EventStore;
use serde_json::Value;

const PROJECT: &str = "review";
const ORG: &str = "amaris";
const CARD: &str = "review-card";

/// "Request review" on an In-review card starts a reviewer agent of a different family on a read-only checkout of the head SHA, with the factory's review prompt
#[test]
fn request_review_starts_a_different_family_on_a_read_only_checkout_of_the_head_sha_with_the_factory_prompt(
) {
    let mut fixture = review_fixture("checkout", None);
    let (status, raw) = fixture.daemon.post_review(CARD);
    assert_eq!(status, 201, "{raw}");
    let body: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(body["agent_id"], "codex");
    assert_eq!(
        body["family"], "open_ai",
        "reviewer family differs from anthropic"
    );
    let log: Value = serde_json::from_str(&fs::read_to_string(&fixture.log).unwrap()).unwrap();
    assert_eq!(
        log["prompt"], fixture.prompt,
        "the factory review prompt is passed unchanged"
    );
    assert_eq!(log["sha"], body["head_sha"]);
    assert_eq!(log["sha"], fixture.head);
    assert_eq!(log["writable"], false, "the checkout is read-only");
    assert_eq!(log["branch"], "HEAD", "detached checkout of the head SHA");
    assert_eq!(log["head"], fixture.head);
    let checkout = PathBuf::from(body["checkout"].as_str().unwrap());
    let write = fs::write(checkout.join("should-not-write"), "no");
    assert!(
        write.is_err(),
        "the test process cannot write the checkout either"
    );
}

/// The reviewer's verdict posts `review_verdict` with its family and the SHA
#[test]
fn the_reviewers_verdict_posts_review_verdict_with_its_family_and_the_sha() {
    let mut fixture = review_fixture("verdict", None);
    let (status, raw) = fixture.daemon.post_review(CARD);
    assert_eq!(status, 201, "{raw}");
    let body: Value = serde_json::from_str(&raw).unwrap();
    let events = EventStore::open(fixture.data.join("events.sqlite"))
        .unwrap()
        .read(CARD)
        .unwrap();
    let verdict = events.iter().find_map(|event| match &event.kind {
        EventKind::ReviewVerdict {
            family,
            passed,
            head_sha,
        } => Some((family.clone(), *passed, head_sha.clone())),
        _ => None,
    });
    assert_eq!(
        verdict,
        Some((ModelFamily::OpenAi, true, fixture.head.clone())),
        "review_verdict carries the reviewer family and the head SHA: {events:?}"
    );
    assert_eq!(body["head_sha"], fixture.head);
    let board = fixture.daemon.board();
    assert!(
        lane_has(&board, "qa", CARD),
        "a passing review moves the card to QA: {board}"
    );
}

/// Given no agent of another family is registered, Then the button is disabled with tooltip `no reviewer from another model family`
#[test]
fn given_no_agent_of_another_family_is_registered_the_api_refuses_with_no_reviewer_from_another_model_family(
) {
    let mut fixture = review_fixture("none", Some("claude-code"));
    let (status, agents_raw) = fixture.daemon.get("/v1/agents");
    assert_eq!(status, 200, "{agents_raw}");
    let agents: Value = serde_json::from_str(&agents_raw).unwrap();
    assert_eq!(
        agents["agents"],
        serde_json::json!([{"id": "claude-code", "family": "anthropic"}])
    );
    let (status, raw) = fixture.daemon.post_review(CARD);
    assert_eq!(status, 409, "{raw}");
    let body: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(body["error"], "no reviewer from another model family");
    let board = fixture.daemon.board();
    assert!(
        lane_has(&board, "review", CARD),
        "the card stays In review: {board}"
    );
}

struct Fixture {
    data: PathBuf,
    daemon: Daemon,
    log: PathBuf,
    prompt: String,
    head: String,
}

fn review_fixture(label: &str, agents: Option<&str>) -> Fixture {
    let root = temp_root(label);
    let data = root.join("data");
    fs::create_dir_all(&data).unwrap();
    let repo = root.join("repo");
    let head = init_repo(&repo);
    let prompt = "You review one task's diff for Tony's Software Factory. You change nothing.\n";
    let factory = root.join("factory");
    fs::create_dir_all(factory.join("agents")).unwrap();
    fs::write(factory.join("agents/factory-task-reviewer.md"), prompt).unwrap();
    let log = root.join("review-log.json");
    let codex = root.join("codex");
    fs::write(
        &codex,
        r#"#!/usr/bin/env python3
import json, os, sys
from pathlib import Path
if sys.argv[1:3] == ["auth", "status"]:
    print("logged in")
    raise SystemExit(0)
prompt = Path(sys.argv[1]).read_text()
sha = sys.argv[2]
cwd = Path.cwd()
writable = True
try:
    (cwd / "should-not-write").write_text("no")
except OSError:
    writable = False
head = os.popen("git rev-parse HEAD").read().strip()
branch = os.popen("git rev-parse --abbrev-ref HEAD").read().strip()
Path(os.environ["JARVIS_REVIEW_LOG"]).write_text(json.dumps({
    "prompt": prompt, "sha": sha, "cwd": str(cwd), "writable": writable, "head": head, "branch": branch
}))
print("VERDICT: PASS")
"#,
    )
    .unwrap();
    let mut perms = fs::metadata(&codex).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&codex, perms).unwrap();

    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(&data, port, &codex, &factory, &log, agents);
    daemon.wait_until_listening();
    let (status, raw) = daemon.post_import(&prefix(&repo));
    assert_eq!(status, 200, "{raw}");
    Fixture {
        data,
        daemon,
        log,
        prompt: prompt.to_owned(),
        head,
    }
}

fn init_repo(repo: &Path) -> String {
    fs::create_dir_all(repo).unwrap();
    fs::write(repo.join("README"), "review me\n").unwrap();
    let init = git(repo, &["init", "-b", "main"]);
    assert!(
        init.status.success(),
        "{}",
        String::from_utf8_lossy(&init.stderr)
    );
    let add = git(repo, &["add", "README"]);
    assert!(
        add.status.success(),
        "{}",
        String::from_utf8_lossy(&add.stderr)
    );
    let commit = Command::new("git")
        .current_dir(repo)
        .args([
            "-c",
            "user.email=jarvis@example.com",
            "-c",
            "user.name=Jarvis",
            "commit",
            "-m",
            "init",
        ])
        .output()
        .unwrap();
    assert!(
        commit.status.success(),
        "{}",
        String::from_utf8_lossy(&commit.stderr)
    );
    let head = git(repo, &["rev-parse", "HEAD"]);
    assert!(
        head.status.success(),
        "{}",
        String::from_utf8_lossy(&head.stderr)
    );
    String::from_utf8(head.stdout).unwrap().trim().to_owned()
}

fn git(repo: &Path, args: &[&str]) -> std::process::Output {
    Command::new("git")
        .current_dir(repo)
        .args(args)
        .output()
        .unwrap()
}

fn prefix(repo: &Path) -> String {
    let kinds = [
        EventKind::IdeaCaptured { title: CARD.into() },
        EventKind::SpecApproved {
            spec_ref: "openspec/changes/review".into(),
            size: TaskSize::S,
            touched_paths: vec![],
        },
        EventKind::TaskReady,
        EventKind::AgentStarted {
            family: ModelFamily::Anthropic,
            workspace: Workspace::Worktree {
                path: repo.display().to_string(),
            },
            branch: "jarvis/review-card".into(),
        },
        EventKind::AgentFinished,
    ];
    let mut lines = String::new();
    for (index, kind) in kinds.into_iter().enumerate() {
        let seq = (index as u64) + 1;
        let event = Envelope {
            id: format!("e{seq}"),
            seq,
            ts_ms: seq as i64,
            corr: Correlation {
                org_id: ORG.into(),
                project_id: PROJECT.into(),
                card_id: CARD.into(),
                agent_id: Some("claude-code".into()),
                ..Default::default()
            },
            kind,
        };
        lines.push_str(&serde_json::to_string(&event).unwrap());
        lines.push('\n');
    }
    lines
}

fn lane_has(board: &Value, lane: &str, id: &str) -> bool {
    board["lanes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|column| column["lane"] == lane)
        .and_then(|column| column["cards"].as_array())
        .is_some_and(|cards| cards.iter().any(|card| card["id"] == id))
}

fn temp_root(label: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "jarvis-us019-{label}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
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

struct Daemon {
    port: u16,
    child: Option<Child>,
    stdout: Option<JoinHandle<String>>,
    stderr: Option<JoinHandle<String>>,
}

impl Daemon {
    fn spawn(
        data: &Path,
        port: u16,
        codex: &Path,
        factory: &Path,
        log: &Path,
        agents: Option<&str>,
    ) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_jarvisd"));
        command
            .args([
                "--port",
                &port.to_string(),
                "--data-dir",
                data.to_str().unwrap(),
            ])
            .env("JARVIS_CODEX_BIN", codex)
            .env("JARVIS_FACTORY", factory)
            .env("JARVIS_REVIEW_LOG", log)
            .env_remove("JARVIS_ORG_TOKENS")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        match agents {
            Some(ids) => {
                command.env("JARVIS_AGENTS", ids);
            }
            None => {
                command.env_remove("JARVIS_AGENTS");
            }
        }
        let mut child = command.spawn().expect("spawn jarvisd");
        let stdout = pipe(child.stdout.take().unwrap());
        let stderr = pipe(child.stderr.take().unwrap());
        Self {
            port,
            child: Some(child),
            stdout: Some(stdout),
            stderr: Some(stderr),
        }
    }

    fn wait_until_listening(&mut self) {
        let start = Instant::now();
        loop {
            if self.try_wait().is_some() {
                let (stdout, stderr) = self.output();
                panic!("jarvisd exited\nstdout:\n{stdout}\nstderr:\n{stderr}");
            }
            if TcpStream::connect((Ipv4Addr::LOCALHOST, self.port)).is_ok() {
                return;
            }
            if start.elapsed() > Duration::from_secs(10) {
                let (stdout, stderr) = self.output();
                panic!("jarvisd did not listen\nstdout:\n{stdout}\nstderr:\n{stderr}");
            }
            thread::sleep(Duration::from_millis(30));
        }
    }

    fn post_import(&mut self, body: &str) -> (u16, String) {
        self.exchange(
            "POST",
            &format!("/v1/projects/{PROJECT}/import"),
            Some(body.as_bytes()),
        )
    }

    fn post_review(&mut self, card: &str) -> (u16, String) {
        let body = format!(r#"{{"project_id":"{PROJECT}"}}"#);
        self.exchange(
            "POST",
            &format!("/v1/cards/{card}/review"),
            Some(body.as_bytes()),
        )
    }

    fn get(&mut self, path: &str) -> (u16, String) {
        self.exchange("GET", path, None)
    }

    fn board(&mut self) -> Value {
        let (status, raw) = self.get(&format!("/v1/projects/{PROJECT}/board"));
        assert_eq!(status, 200, "{raw}");
        serde_json::from_str(&raw).unwrap()
    }

    fn exchange(&mut self, method: &str, path: &str, body: Option<&[u8]>) -> (u16, String) {
        http(self.port, method, path, body).unwrap_or_else(|err| {
            let (stdout, stderr) = self.output();
            panic!("{method} {path} failed ({err})\nstdout:\n{stdout}\nstderr:\n{stderr}");
        })
    }

    fn try_wait(&mut self) -> Option<std::process::ExitStatus> {
        self.child.as_mut().unwrap().try_wait().ok().flatten()
    }

    fn output(&mut self) -> (String, String) {
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let stdout = self
            .stdout
            .take()
            .map(|h| h.join().unwrap_or_default())
            .unwrap_or_default();
        let stderr = self
            .stderr
            .take()
            .map(|h| h.join().unwrap_or_default())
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

fn http(port: u16, method: &str, path: &str, body: Option<&[u8]>) -> Result<(u16, String), String> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream =
        TcpStream::connect_timeout(&addr, Duration::from_secs(2)).map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| e.to_string())?;
    let mut head =
        format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n");
    if let Some(body) = body {
        head.push_str("Content-Type: application/json\r\n");
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    head.push_str("\r\n");
    stream
        .write_all(head.as_bytes())
        .map_err(|e| e.to_string())?;
    if let Some(body) = body {
        stream.write_all(body).map_err(|e| e.to_string())?;
    }
    let mut raw = Vec::new();
    let mut chunk = [0_u8; 4096];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => raw.extend_from_slice(&chunk[..n]),
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                if http_complete(&raw) {
                    break;
                }
                return Err(err.to_string());
            }
            Err(err) => return Err(err.to_string()),
        }
        if http_complete(&raw) {
            break;
        }
    }
    let text = String::from_utf8(raw).map_err(|e| e.to_string())?;
    let (headers, rest) = text
        .split_once("\r\n\r\n")
        .ok_or_else(|| format!("bad http: {text}"))?;
    let status = headers
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|c| c.parse().ok())
        .ok_or("no status")?;
    let body = if let Some(len) = content_length(headers) {
        let bytes = rest.as_bytes();
        if bytes.len() < len {
            return Err(format!("short body {}", bytes.len()));
        }
        String::from_utf8(bytes[..len].to_vec()).map_err(|e| e.to_string())?
    } else {
        rest.to_owned()
    };
    Ok((status, body))
}

fn http_complete(raw: &[u8]) -> bool {
    let Some(header_end) = raw.windows(4).position(|window| window == b"\r\n\r\n") else {
        return false;
    };
    let head = String::from_utf8_lossy(&raw[..header_end]);
    let Some(len) = content_length(&head) else {
        return false;
    };
    raw.len() >= header_end + 4 + len
}

fn content_length(head: &str) -> Option<usize> {
    head.lines().skip(1).find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if name.eq_ignore_ascii_case("content-length") {
            value.trim().parse().ok()
        } else {
            None
        }
    })
}
