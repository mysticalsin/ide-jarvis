//! Acceptance tests for the read-only card pull-request diff review.
//!
//! The patch comes from local git. The route does not append events.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use jarvis_events::{Correlation, Envelope, EventKind, ModelFamily, TaskSize, Workspace};
use jarvis_workspace::{WorkspaceProvider, WorkspaceSpec, WorktreeProvider};
use serde_json::Value;

const PROJECT: &str = "jarvis";
const ORG: &str = "amaris";
const PR_URL: &str = "https://github.com/acme/sandbox/pull/7";

/// Given a card pull request and worktree, When the review is read, Then it lists the git diff and writes no events
#[test]
fn given_a_card_pull_request_and_worktree_when_the_review_is_read_then_it_lists_the_git_diff_and_writes_no_events(
) {
    let mut harness = Harness::open("listed");
    let workspace = harness.worktree("with-pr", "login");
    fs::write(workspace.path.join("README"), "changed\n").unwrap();
    fs::write(workspace.path.join("notes.txt"), "review me\n").unwrap();
    harness.import(&working_events(
        "with-pr",
        &workspace.path.display().to_string(),
        &workspace.branch,
        Some(PR_URL),
    ));

    let before = harness.event_ids("with-pr");
    let (status, body) = harness.get("with-pr");
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["read_only"], true);
    assert_eq!(body["mock_actions"], true);
    assert_eq!(body["label"], "MOCK");
    assert_eq!(body["source"], "git");
    assert_eq!(body["pr"], PR_URL);
    assert_eq!(body["base_commit"], workspace.base_commit);
    assert_eq!(body["head_sha"], workspace.base_commit);
    let files = body["files"].as_array().expect("files");
    let readme = files
        .iter()
        .find(|file| file["path"] == "README")
        .expect("README");
    assert_eq!(readme["status"], "modified");
    assert!(
        hunk_has(readme, "del", "base") && hunk_has(readme, "add", "changed"),
        "{readme}"
    );
    let notes = files
        .iter()
        .find(|file| file["path"] == "notes.txt")
        .expect("notes");
    assert_eq!(notes["status"], "added");
    assert!(hunk_has(notes, "add", "review me"), "{notes}");
    assert_eq!(harness.event_ids("with-pr"), before);
    assert!(
        !body.to_string().contains("api.github.com"),
        "the review must not pretend a forge fetch: {body}"
    );
}

/// Given a card with no workspace, When the PR review is opened, Then it shows "no workspace yet"
#[test]
fn given_a_card_with_no_workspace_when_the_pr_review_is_opened_then_it_shows_no_workspace_yet() {
    let harness = Harness::open("empty");
    harness.import(&[event(
        "idea",
        1,
        "plain",
        EventKind::IdeaCaptured {
            title: "No workspace".into(),
        },
    )]);
    let (status, body) = harness.get("plain");
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["empty"], "no workspace yet");
    assert_eq!(body["files"].as_array().map(Vec::len), Some(0));
    assert_eq!(body["source"], "none");
    assert!(body["pr"].is_null());
    assert_eq!(body["label"], "MOCK");
    assert_eq!(body["read_only"], true);
}

/// Given a workspace and no pull request, When the PR review is opened, Then it shows "no pull request" and does not invent a url
#[test]
fn given_a_workspace_and_no_pull_request_when_the_pr_review_is_opened_then_it_shows_no_pull_request_and_does_not_invent_a_url(
) {
    let mut harness = Harness::open("nopr");
    let workspace = harness.worktree("quiet", "quiet");
    fs::write(workspace.path.join("secret-change.txt"), "do not show\n").unwrap();
    harness.import(&working_events(
        "quiet",
        &workspace.path.display().to_string(),
        &workspace.branch,
        None,
    ));
    let (status, body) = harness.get("quiet");
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["empty"], "no pull request");
    assert!(body["pr"].is_null(), "invented url: {body}");
    assert_eq!(body["files"].as_array().map(Vec::len), Some(0));
    assert_eq!(body["source"], "none");
    let text = body.to_string();
    assert!(!text.contains("do not show"), "{text}");
    assert!(!text.contains("github.com"), "{text}");
}

/// Review actions are not a write route: POST does not change the card.
#[test]
fn posting_to_the_pr_review_route_does_not_change_the_card() {
    let mut harness = Harness::open("post");
    let workspace = harness.worktree("with-pr", "login");
    harness.import(&working_events(
        "with-pr",
        &workspace.path.display().to_string(),
        &workspace.branch,
        Some(PR_URL),
    ));
    let before = harness.event_ids("with-pr");
    let (status, _) = harness.raw(
        "POST",
        &format!("/v1/cards/with-pr/pr-review?project_id={PROJECT}"),
        Some(r#"{"action":"accept"}"#),
    );
    assert_eq!(status, 405);
    assert_eq!(harness.event_ids("with-pr"), before);
    let (missing, body) = harness.get("missing");
    assert_eq!(missing, 404, "{body}");
    assert_eq!(body["error"], "unknown card");
}

/// Quality gate passes and scripts/check-no-t3-branding.sh passes
#[test]
fn scripts_check_no_t3_branding_passes() {
    let script =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/check-no-t3-branding.sh");
    let status = Command::new("bash")
        .arg(&script)
        .status()
        .expect("branding script");
    assert!(status.success(), "scripts/check-no-t3-branding.sh failed");
}

fn hunk_has(file: &Value, kind: &str, text: &str) -> bool {
    file["hunks"].as_array().is_some_and(|hunks| {
        hunks.iter().any(|hunk| {
            hunk["lines"].as_array().is_some_and(|lines| {
                lines
                    .iter()
                    .any(|line| line["kind"] == kind && line["text"] == text)
            })
        })
    })
}

fn working_events(card: &str, path: &str, branch: &str, pr: Option<&str>) -> Vec<Envelope> {
    let mut events = vec![
        event(
            &format!("{card}-idea"),
            1,
            card,
            EventKind::IdeaCaptured { title: card.into() },
        ),
        event(
            &format!("{card}-spec"),
            2,
            card,
            EventKind::SpecApproved {
                spec_ref: format!("specs/{card}.md"),
                size: TaskSize::S,
                touched_paths: Vec::new(),
            },
        ),
        event(&format!("{card}-ready"), 3, card, EventKind::TaskReady),
        event(
            &format!("{card}-start"),
            4,
            card,
            EventKind::AgentStarted {
                family: ModelFamily::Anthropic,
                workspace: Workspace::Worktree {
                    path: path.to_owned(),
                },
                branch: branch.to_owned(),
            },
        ),
    ];
    if let Some(url) = pr {
        events.push(event(
            &format!("{card}-pr"),
            5,
            card,
            EventKind::PrOpened {
                number: 7,
                url: url.to_owned(),
            },
        ));
    }
    events
}

fn event(id: &str, seq: u64, card: &str, kind: EventKind) -> Envelope {
    Envelope {
        id: id.to_owned(),
        seq,
        ts_ms: i64::try_from(seq).unwrap_or(0),
        corr: Correlation {
            org_id: ORG.to_owned(),
            project_id: PROJECT.to_owned(),
            card_id: card.to_owned(),
            ..Correlation::default()
        },
        kind,
    }
}

struct Harness {
    daemon: Daemon,
    root: PathBuf,
}

impl Harness {
    fn open(name: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("jarvis-pr-review-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("data")).unwrap();
        let repo = root.join("repo");
        init_repo(&repo);
        let daemon = Daemon::spawn(root.join("data"));
        Self { daemon, root }
    }

    fn worktree(&mut self, card: &str, slug: &str) -> jarvis_workspace::Workspace {
        let base = git(&self.root.join("repo"), &["rev-parse", "HEAD"]);
        let mut provider = WorktreeProvider::new(self.root.join("data"));
        provider
            .ensure(&WorkspaceSpec {
                card_id: card.to_owned(),
                slug: slug.to_owned(),
                repo_id: "R".to_owned(),
                repo_path: self.root.join("repo"),
                base_commit: base,
            })
            .expect("worktree")
    }

    fn import(&self, events: &[Envelope]) {
        let body = events
            .iter()
            .map(|event| serde_json::to_string(event).expect("event json"))
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        let (status, text) = self.daemon.raw(
            "POST",
            &format!("/v1/projects/{PROJECT}/import"),
            Some(&body),
        );
        assert_eq!(status, 200, "{text}");
        let outcome: Value = serde_json::from_str(&text).expect("import json");
        assert_eq!(outcome["rejections"], 0, "{text}");
    }

    fn get(&self, card: &str) -> (u16, Value) {
        let (status, text) = self.raw(
            "GET",
            &format!("/v1/cards/{card}/pr-review?project_id={PROJECT}"),
            None,
        );
        let body = if text.is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or_else(|err| panic!("{err}: {text}"))
        };
        (status, body)
    }

    fn event_ids(&self, card: &str) -> Vec<String> {
        let (status, text) = self.raw(
            "GET",
            &format!("/v1/cards/{card}/inspector?project_id={PROJECT}"),
            None,
        );
        assert_eq!(status, 200, "{text}");
        let body: Value = serde_json::from_str(&text).unwrap();
        body["events"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|event| event["id"].as_str().map(str::to_owned))
            .collect()
    }

    fn raw(&self, method: &str, path: &str, body: Option<&str>) -> (u16, String) {
        self.daemon.raw(method, path, body)
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        self.daemon.kill();
        let _ = fs::remove_dir_all(&self.root);
    }
}

struct Daemon {
    child: std::process::Child,
    port: u16,
}

impl Daemon {
    fn spawn(data: PathBuf) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let child = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
            .args(["--port", &port.to_string(), "--data-dir"])
            .arg(&data)
            .env("JARVIS_ORG_TOKENS", "dev=amaris")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let daemon = Self { child, port };
        daemon.wait_ready();
        daemon
    }

    fn wait_ready(&self) {
        let start = std::time::Instant::now();
        while start.elapsed() < Duration::from_secs(10) {
            if raw_http(self.port, "GET", "/v1/health", None)
                .ok()
                .is_some_and(|(code, _)| code == 200)
            {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        panic!("jarvisd did not become ready");
    }

    fn raw(&self, method: &str, path: &str, body: Option<&str>) -> (u16, String) {
        raw_http(self.port, method, path, body).unwrap_or_else(|err| panic!("{err}"))
    }

    fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn raw_http(
    port: u16,
    method: &str,
    path: &str,
    body: Option<&str>,
) -> Result<(u16, String), String> {
    let mut stream =
        std::net::TcpStream::connect(("127.0.0.1", port)).map_err(|err| err.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|err| err.to_string())?;
    let body = body.unwrap_or("");
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    stream
        .write_all(head.as_bytes())
        .map_err(|err| err.to_string())?;
    stream
        .write_all(body.as_bytes())
        .map_err(|err| err.to_string())?;
    let mut raw = Vec::new();
    let _ = stream.read_to_end(&mut raw);
    let text = String::from_utf8_lossy(&raw);
    let (head, rest) = text
        .split_once("\r\n\r\n")
        .ok_or_else(|| format!("bad response {text}"))?;
    let code = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .ok_or("missing status")?;
    Ok((code, rest.to_owned()))
}

fn init_repo(path: &Path) {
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
