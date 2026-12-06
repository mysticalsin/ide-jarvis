//! Control Room acceptance tests.
//!
//! Each test names a criterion and drives the real PTY router over HTTP.
//! The routes read the session the daemon already owns.

use std::ffi::OsString;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use jarvis_pty::{PtyManager, SessionId, SessionLabel, SessionOwner, Size, SpawnRequest};
use serde_json::Value;

/// The terminal wall lists every PTY labelled with project, card, agent, and owner
#[tokio::test]
async fn the_terminal_wall_lists_every_pty_labelled_with_project_card_agent_and_owner() {
    let cwd = scratch("wall");
    let manager = PtyManager::new();
    let first = spawn(
        &manager,
        &cwd,
        "jarvis",
        "card-a",
        "claude-code",
        "sleep 30",
    );
    let second = spawn(&manager, &cwd, "other", "card-b", "codex", "sleep 30");
    let addr = serve(manager).await;

    let (status, body) = http_get(addr, "/v1/terminals").await;
    assert_eq!(status, 200, "{body}");
    let listed: Value = serde_json::from_str(&body).expect("list json");
    let terminals = listed["terminals"].as_array().expect("terminals");
    assert_eq!(terminals.len(), 2, "{body}");

    assert_eq!(terminals[0]["id"], first.as_str());
    assert_eq!(terminals[0]["project_id"], "jarvis");
    assert_eq!(terminals[0]["card_id"], "card-a");
    assert_eq!(terminals[0]["agent_id"], "claude-code");
    assert_eq!(terminals[0]["owner"], "agent");

    assert_eq!(terminals[1]["id"], second.as_str());
    assert_eq!(terminals[1]["project_id"], "other");
    assert_eq!(terminals[1]["card_id"], "card-b");
    assert_eq!(terminals[1]["agent_id"], "codex");
    assert_eq!(terminals[1]["owner"], "agent");

    let (missing, missing_body) = http_get(addr, "/v1/terminals/missing").await;
    assert_eq!(missing, 404, "{missing_body}");
    assert!(missing_body.contains("no PTY session"), "{missing_body}");
}

/// The process inspector reads pid, cwd, program, and running state from the PTY session
#[tokio::test]
async fn the_process_inspector_reads_pid_cwd_program_and_running_state_from_the_pty_session() {
    let cwd = scratch("inspect");
    let manager = PtyManager::new();
    let live = spawn(&manager, &cwd, "jarvis", "card-live", "codex", "sleep 30");
    let finished = spawn(
        &manager,
        &cwd,
        "jarvis",
        "card-done",
        "codex",
        "printf 'done\\n'",
    );
    let addr = serve(manager).await;

    let live_body = poll_json(addr, &format!("/v1/terminals/{}", live.as_str()), |value| {
        value["running"] == true && value["pid"].as_u64().is_some()
    })
    .await;
    assert_eq!(live_body["cwd"], cwd.display().to_string());
    assert_eq!(live_body["program"], "sh");
    assert_eq!(live_body["running"], true);
    assert_eq!(live_body["owner"], "agent");
    let pid = live_body["pid"].as_u64().expect("pid") as u32;
    assert!(
        PathBuf::from(format!("/proc/{pid}")).is_dir(),
        "pid {pid} is not the live child"
    );

    let done = poll_json(
        addr,
        &format!("/v1/terminals/{}", finished.as_str()),
        |value| value["running"] == false && value["exit_code"] == 0,
    )
    .await;
    assert_eq!(done["program"], "sh");
    assert_eq!(done["cwd"], cwd.display().to_string());
    assert_eq!(done["running"], false);
    assert_eq!(done["exit_code"], 0);
}

/// Searchable scrollback returns matching lines from the daemon buffer
#[tokio::test]
async fn searchable_scrollback_returns_matching_lines_from_the_daemon_buffer() {
    let cwd = scratch("scroll");
    let manager = PtyManager::new();
    let seq = spawn(
        &manager,
        &cwd,
        "jarvis",
        "card-seq",
        "codex",
        "printf 'DROPPED-EARLY\\n'; seq 1 12000",
    );
    let other = spawn(
        &manager,
        &cwd,
        "jarvis",
        "card-other",
        "claude-code",
        "printf 'other-session\\n'; sleep 30",
    );
    let addr = serve(manager).await;

    let _ = poll_json(addr, &format!("/v1/terminals/{}", seq.as_str()), |value| {
        value["running"] == false
    })
    .await;

    let kept = search(addr, seq.as_str(), "2001").await;
    assert_eq!(kept["hits"].as_array().map(Vec::len), Some(1), "{kept}");
    assert_eq!(kept["hits"][0]["line"], 1);
    assert_eq!(kept["hits"][0]["text"], "2001");
    assert_eq!(kept["truncated"], false);

    let last = search(addr, seq.as_str(), "12000").await;
    assert_eq!(last["hits"][0]["text"], "12000");
    assert_eq!(last["hits"][0]["line"], 10_000);

    let dropped = search(addr, seq.as_str(), "DROPPED-EARLY").await;
    assert_eq!(
        dropped["hits"].as_array().map(Vec::len),
        Some(0),
        "dropped line still searchable: {dropped}"
    );

    let blank = search(addr, seq.as_str(), "").await;
    assert_eq!(blank["hits"].as_array().map(Vec::len), Some(0));

    let isolated = search(addr, other.as_str(), "12000").await;
    assert_eq!(
        isolated["hits"].as_array().map(Vec::len),
        Some(0),
        "search leaked across sessions: {isolated}"
    );
    let _ = other;
}

/// A terminal waiting for input is flagged on the wall
#[tokio::test]
async fn a_terminal_waiting_for_input_is_flagged_on_the_wall() {
    let cwd = scratch("wait");
    let manager = PtyManager::new();
    let id = spawn(
        &manager,
        &cwd,
        "jarvis",
        "card-wait",
        "claude-code",
        "printf 'continue?\\n'; sleep 30",
    );
    let addr = serve(manager).await;
    let started = Instant::now();
    let listed = poll_json(addr, "/v1/terminals", |value| {
        value["terminals"]
            .as_array()
            .and_then(|rows| rows.iter().find(|row| row["id"] == id.as_str()))
            .is_some_and(|row| row["needs_input"] == true)
    })
    .await;
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "waiting flag took {:?}",
        started.elapsed()
    );
    let row = listed["terminals"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == id.as_str())
        .unwrap();
    assert_eq!(row["needs_input"], true);
    assert_eq!(row["card_id"], "card-wait");
    assert_eq!(row["owner"], "agent");
}

fn spawn(
    manager: &PtyManager,
    cwd: &Path,
    project: &str,
    card: &str,
    agent: &str,
    script: &str,
) -> SessionId {
    manager
        .spawn(SpawnRequest {
            cwd: cwd.to_path_buf(),
            env: Vec::new(),
            program: OsString::from("sh"),
            args: vec![OsString::from("-c"), OsString::from(script)],
            size: Size { cols: 80, rows: 24 },
            owner: SessionOwner::Agent,
            label: SessionLabel {
                project_id: project.to_owned(),
                card_id: card.to_owned(),
                agent_id: agent.to_owned(),
            },
        })
        .unwrap_or_else(|err| panic!("spawn {script}: {err}"))
}

async fn search(addr: SocketAddr, id: &str, query: &str) -> Value {
    let path = format!("/v1/terminals/{id}/scrollback?q={query}");
    let (status, body) = http_get(addr, &path).await;
    assert_eq!(status, 200, "{path} {body}");
    serde_json::from_str(&body).unwrap_or_else(|err| panic!("{path} {err}: {body}"))
}

async fn poll_json(addr: SocketAddr, path: &str, ready: impl Fn(&Value) -> bool) -> Value {
    let started = Instant::now();
    loop {
        let (status, body) = http_get(addr, path).await;
        assert_eq!(status, 200, "{path} {body}");
        let value: Value =
            serde_json::from_str(&body).unwrap_or_else(|err| panic!("{err}: {body}"));
        if ready(&value) {
            return value;
        }
        if started.elapsed() > Duration::from_secs(5) {
            panic!("timed out waiting for {path}: {body}");
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
}

async fn serve(manager: PtyManager) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        axum::serve(listener, jarvis_pty::router(manager))
            .await
            .expect("serve");
    });
    tokio::task::yield_now().await;
    addr
}

async fn http_get(addr: SocketAddr, path: &str) -> (u16, String) {
    let started = Instant::now();
    loop {
        match http_get_once(addr, path).await {
            Ok(response) => return response,
            Err(_) if started.elapsed() < Duration::from_secs(2) => {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            Err(err) => panic!("GET {path}: {err}"),
        }
    }
}

async fn http_get_once(addr: SocketAddr, path: &str) -> std::io::Result<(u16, String)> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stream = tokio::net::TcpStream::connect(addr).await?;
    let request = format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).await?;
    let mut raw = Vec::new();
    let read = tokio::time::timeout(Duration::from_secs(2), stream.read_to_end(&mut raw)).await;
    let read = read.map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "read"))?;
    read?;
    let text = String::from_utf8_lossy(&raw);
    let Some((head, body)) = text.split_once("\r\n\r\n") else {
        return Err(std::io::Error::other(format!("short response: {text}")));
    };
    let status: u16 = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| std::io::Error::other(format!("no status in {head}")))?;
    let chunked = head
        .to_ascii_lowercase()
        .contains("transfer-encoding: chunked");
    let body = if chunked {
        decode_chunked(body)
    } else {
        body.to_owned()
    };
    Ok((status, body))
}

fn decode_chunked(body: &str) -> String {
    let mut out = String::new();
    let mut offset = 0;
    while offset < body.len() {
        let Some(rel) = body[offset..].find("\r\n") else {
            break;
        };
        let size = &body[offset..offset + rel];
        let len =
            usize::from_str_radix(size.split(';').next().unwrap_or("0").trim(), 16).unwrap_or(0);
        offset += rel + 2;
        if len == 0 {
            break;
        }
        let end = (offset + len).min(body.len());
        out.push_str(&body[offset..end]);
        offset = end;
        if body[offset..].starts_with("\r\n") {
            offset += 2;
        }
    }
    out
}

fn scratch(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "jarvis-control-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::create_dir_all(&path).expect("scratch");
    path
}
