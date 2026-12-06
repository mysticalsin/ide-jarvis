//! FR-1.4: multi-file diff, accept / reject / comment per hunk, event emission.
//!
//! The diff is `git diff` of a real worktree. Decisions are `hunk_decision`
//! events. With no terminal session the comment handoff is `mock`.

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use jarvis_events::{AgentHandoff, EventKind, HunkAction};
use jarvis_store::EventStore;
use serde_json::Value;

const PROJECT: &str = "hunks";
const ORG: &str = "amaris";
const CARD: &str = "quiet";

/// FR-1.4: the diff lists every changed file, and accept, reject, and comment each emit `hunk_decision` without moving the lane.
#[test]
fn fr_1_4_accept_reject_and_comment_emit_hunk_decision_events_and_a_missing_session_is_mock() {
    let root = temp_root("review");
    let repo = root.join("repo");
    let data = root.join("data");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-b", "main"]);
    git(&repo, &["config", "user.email", "jarvis@example.com"]);
    git(&repo, &["config", "user.name", "Jarvis"]);
    fs::write(repo.join("README"), "base\n").unwrap();
    git(&repo, &["add", "README"]);
    git(&repo, &["commit", "-m", "base"]);
    let base = git_stdout(&repo, &["rev-parse", "HEAD"]);
    let work = data.join("worktrees").join("R").join(CARD);
    fs::create_dir_all(work.parent().unwrap()).unwrap();
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-b",
            "jarvis/quiet-note",
            work.to_str().unwrap(),
            "HEAD",
        ],
    );
    fs::write(work.join("README"), "changed heading\n").unwrap();
    fs::create_dir_all(work.join("src")).unwrap();
    fs::write(work.join("src/a.ts"), "export const a = 1;\n").unwrap();
    fs::write(work.join("src/b.ts"), "export const b = 2;\n").unwrap();
    write_record(&data, &repo, &work, &base);

    let port = free_port();
    let mut daemon = Daemon::spawn(&data, port);
    daemon.wait_until_listening();
    daemon.post_import(&format!(
        "{}\n",
        serde_json::json!({
            "id": "e1",
            "seq": 1,
            "ts_ms": 1,
            "org_id": ORG,
            "project_id": PROJECT,
            "card_id": CARD,
            "kind": {"type": "idea_captured", "title": "Review the diff"}
        })
    ));

    let (status, raw) = daemon.get(&format!("/v1/cards/{CARD}/diff?project_id={PROJECT}"));
    assert_eq!(status, 200, "{raw}");
    let diff: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(
        diff["source"], "worktree",
        "the diff is the worktree, not a sample"
    );
    let files = diff["files"].as_array().expect("files");
    let paths: Vec<&str> = files
        .iter()
        .filter_map(|file| file["path"].as_str())
        .collect();
    assert!(
        paths.contains(&"README"),
        "README is in the diff: {paths:?}"
    );
    assert!(
        paths.contains(&"src/a.ts"),
        "src/a.ts is in the diff: {paths:?}"
    );
    assert!(
        paths.contains(&"src/b.ts"),
        "src/b.ts is in the diff: {paths:?}"
    );
    assert!(
        files.iter().all(|file| file["hunks"]
            .as_array()
            .is_some_and(|hunks| !hunks.is_empty())),
        "each file has a hunk: {diff}"
    );

    let accept = daemon.post_hunk("src/a.ts", "src/a.ts#1", "accept", None);
    assert_eq!(accept["action"], "accept");
    assert!(accept.get("agent_handoff").is_none() || accept["agent_handoff"].is_null());
    let reject = daemon.post_hunk("src/b.ts", "src/b.ts#1", "reject", None);
    assert_eq!(reject["action"], "reject");
    let comment = daemon.post_hunk("README", "README#1", "comment", Some("keep the heading"));
    assert_eq!(comment["action"], "comment");
    assert_eq!(
        comment["agent_handoff"], "mock",
        "no live session: the handoff is mock"
    );
    assert_eq!(comment["lane"], "ideas", "the lane does not move");

    let events = EventStore::open(data.join("events.sqlite"))
        .unwrap()
        .read(CARD)
        .unwrap();
    let decisions: Vec<_> = events
        .iter()
        .filter_map(|event| match &event.kind {
            EventKind::HunkDecision {
                path,
                hunk_id,
                action,
                comment,
                agent_handoff,
            } => Some((
                path.as_str(),
                hunk_id.as_str(),
                *action,
                comment.clone(),
                *agent_handoff,
            )),
            _ => None,
        })
        .collect();
    assert_eq!(
        decisions,
        vec![
            ("src/a.ts", "src/a.ts#1", HunkAction::Accept, None, None),
            ("src/b.ts", "src/b.ts#1", HunkAction::Reject, None, None),
            (
                "README",
                "README#1",
                HunkAction::Comment,
                Some("keep the heading".into()),
                Some(AgentHandoff::Mock),
            ),
        ],
        "each decision is an event: {events:?}"
    );

    let board = daemon.board();
    assert!(
        lane_has(&board, "ideas", CARD),
        "hunk decisions leave the card in Ideas: {board}"
    );
    let (status, raw) = daemon.get(&format!("/v1/cards/{CARD}/diff?project_id={PROJECT}"));
    assert_eq!(status, 200, "{raw}");
    let again: Value = serde_json::from_str(&raw).unwrap();
    let readme = again["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|file| file["path"] == "README")
        .expect("README");
    assert_eq!(readme["hunks"][0]["decision"]["action"], "comment");
    assert_eq!(readme["hunks"][0]["decision"]["agent_handoff"], "mock");
}

fn write_record(data: &Path, repo: &Path, work: &Path, base: &str) {
    let dir = data.join("records").join("R");
    fs::create_dir_all(&dir).unwrap();
    let record = serde_json::json!({
        "id": format!("R/{CARD}"),
        "card_id": CARD,
        "repo_id": "R",
        "slug": "note",
        "path": work,
        "branch": "jarvis/quiet-note",
        "base_commit": base.trim(),
        "repo_path": repo,
        "state": "running"
    });
    fs::write(dir.join(format!("{CARD}.json")), format!("{record}\n")).unwrap();
}

fn lane_has(board: &Value, lane: &str, card: &str) -> bool {
    board["lanes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["lane"] == lane)
        .flat_map(|entry| entry["cards"].as_array().into_iter().flatten())
        .any(|found| found["id"] == card)
}

fn temp_root(name: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!("jarvis-hunk-{name}-{nanos}"));
    fs::create_dir_all(&path).unwrap();
    path
}

fn git(cwd: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .status()
        .unwrap_or_else(|err| panic!("git {args:?}: {err}"));
    assert!(status.success(), "git {args:?} failed");
}

fn git_stdout(cwd: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap();
    assert!(output.status.success(), "{args:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn free_port() -> u16 {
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
    fn spawn(data: &Path, port: u16) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
            .args([
                "--port",
                &port.to_string(),
                "--data-dir",
                data.to_str().expect("utf-8"),
            ])
            .env_remove("JARVIS_ORG_TOKENS")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn jarvisd");
        let stdout = pipe(child.stdout.take().expect("stdout"));
        let stderr = pipe(child.stderr.take().expect("stderr"));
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
                panic!("jarvisd exited before listen\nstdout:\n{stdout}\nstderr:\n{stderr}");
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

    fn post_import(&mut self, body: &str) {
        let path = format!("/v1/projects/{PROJECT}/import");
        let (status, raw) = http(
            self.port,
            "POST",
            &path,
            Some(body.as_bytes()),
            "application/x-ndjson",
        )
        .unwrap_or_else(|err| panic!("import ({err})"));
        assert_eq!(status, 200, "{raw}");
    }

    fn post_hunk(
        &mut self,
        path: &str,
        hunk_id: &str,
        action: &str,
        comment: Option<&str>,
    ) -> Value {
        let body = serde_json::json!({
            "project_id": PROJECT,
            "path": path,
            "hunk_id": hunk_id,
            "action": action,
            "comment": comment,
        })
        .to_string();
        let (status, raw) = http(
            self.port,
            "POST",
            &format!("/v1/cards/{CARD}/hunks"),
            Some(body.as_bytes()),
            "application/json",
        )
        .unwrap_or_else(|err| panic!("hunk ({err})"));
        assert_eq!(status, 201, "{raw}");
        serde_json::from_str(&raw).unwrap()
    }

    fn get(&mut self, path: &str) -> (u16, String) {
        http(self.port, "GET", path, None, "application/json").unwrap_or_else(|err| {
            let (stdout, stderr) = self.output();
            panic!("get {path} ({err})\nstdout:\n{stdout}\nstderr:\n{stderr}");
        })
    }

    fn board(&mut self) -> Value {
        let (status, raw) = self.get(&format!("/v1/projects/{PROJECT}/board"));
        assert_eq!(status, 200, "{raw}");
        serde_json::from_str(&raw).unwrap()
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

fn http(
    port: u16,
    method: &str,
    path: &str,
    body: Option<&[u8]>,
    content_type: &str,
) -> Result<(u16, String), String> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream =
        TcpStream::connect_timeout(&addr, Duration::from_secs(2)).map_err(|err| err.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .map_err(|err| err.to_string())?;
    let mut head =
        format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n");
    if let Some(body) = body {
        head.push_str(&format!("Content-Type: {content_type}\r\n"));
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    head.push_str("\r\n");
    stream
        .write_all(head.as_bytes())
        .map_err(|err| err.to_string())?;
    if let Some(body) = body {
        stream.write_all(body).map_err(|err| err.to_string())?;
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
    let text = String::from_utf8(raw).map_err(|err| err.to_string())?;
    let (headers, rest) = text
        .split_once("\r\n\r\n")
        .ok_or_else(|| format!("bad http: {text}"))?;
    let status = headers
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| format!("no status: {headers}"))?;
    let body = if let Some(len) = content_length(headers) {
        let bytes = rest.as_bytes();
        if bytes.len() < len {
            return Err(format!("short body: have {} want {len}", bytes.len()));
        }
        String::from_utf8(bytes[..len].to_vec()).map_err(|err| err.to_string())?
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

fn content_length(headers: &str) -> Option<usize> {
    headers.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if name.eq_ignore_ascii_case("content-length") {
            value.trim().parse().ok()
        } else {
            None
        }
    })
}
