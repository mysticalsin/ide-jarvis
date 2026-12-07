//! FR-6.6 The system shall keep searchable scrollback per session for 7 days by default.
//!
//! The live Control Room search reads the 10,000-line memory window.
//! These tests cover the file beyond that window.

use std::ffi::OsString;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use jarvis_pty::{PtyManager, SessionId, SessionLabel, SessionOwner, Size, SpawnRequest};
use serde_json::Value;

#[test]
fn fr_6_6_pty_scrollback_keeps_lines_the_live_window_dropped_and_reopens_them() {
    let dir = scratch("persist");
    let path = dir.join("scrollback.sqlite");
    let manager = PtyManager::open(&path).expect("open scrollback");
    let cwd = dir.join("cwd");
    std::fs::create_dir_all(&cwd).expect("cwd");
    let seq = spawn(&manager, &cwd, "printf 'DROPPED-EARLY\\n'; seq 1 12000");
    let other = spawn(&manager, &cwd, "printf 'other-session\\n'; sleep 30");
    let tail = spawn(&manager, &cwd, "printf 'TAIL-WITHOUT-NEWLINE'");

    let started = Instant::now();
    let (early, last) = loop {
        let early = manager
            .search_archive(&seq, "DROPPED-EARLY")
            .expect("archive search");
        let last = manager.search_archive(&seq, "12000").expect("last line");
        let snap = manager.inspect(&seq).expect("inspect");
        let tail_hit = manager.search_archive(&tail, "TAIL-WITHOUT-NEWLINE");
        let tail_ready = tail_hit.as_ref().is_ok_and(|search| search.hits.len() == 1);
        if snap.exit_code == Some(0) && early.hits.len() == 1 && last.hits.len() == 1 && tail_ready
        {
            break (early, last);
        }
        if started.elapsed() > Duration::from_secs(20) {
            panic!(
                "archive did not catch up: exit={:?} early={} last={} tail={tail_hit:?}",
                snap.exit_code,
                early.hits.len(),
                last.hits.len()
            );
        }
        std::thread::sleep(Duration::from_millis(30));
    };

    assert_eq!(early.retention_days, 7);
    assert_eq!(early.hits[0].line, 1);
    assert_eq!(early.hits[0].text, "DROPPED-EARLY");
    assert!(early.error.is_none(), "{:?}", early.error);
    assert_eq!(last.hits[0].text, "12000");
    assert_eq!(last.hits[0].line, 12_001);

    let live = manager
        .search_scrollback(&seq, "DROPPED-EARLY")
        .expect("live");
    assert!(
        live.hits.is_empty(),
        "live window still returns the dropped line: {live:?}"
    );
    let live_last = manager.search_scrollback(&seq, "12000").expect("live last");
    assert_eq!(live_last.hits.len(), 1);
    assert_eq!(live_last.hits[0].line, 10_000);
    assert_eq!(live_last.hits[0].text, "12000");

    let isolated = manager.search_archive(&other, "12000").expect("other");
    assert!(
        isolated.hits.is_empty(),
        "archive search leaked across sessions: {isolated:?}"
    );
    let blank = manager.search_archive(&seq, "   ").expect("blank");
    assert!(blank.hits.is_empty());

    let tail_hit = manager
        .search_archive(&tail, "TAIL-WITHOUT-NEWLINE")
        .expect("tail");
    assert_eq!(tail_hit.hits[0].text, "TAIL-WITHOUT-NEWLINE");
    assert_eq!(tail_hit.hits[0].line, 1);

    drop(manager);
    let restored = PtyManager::open(&path).expect("reopen");
    let again = restored
        .search_archive(&seq, "DROPPED-EARLY")
        .expect("reopened search");
    assert_eq!(again.hits[0].line, 1);
    assert_eq!(again.hits[0].text, "DROPPED-EARLY");
    assert_eq!(again.retention_days, 7);
    let listed = restored.list();
    let row = listed
        .iter()
        .find(|row| row.id == seq.as_str())
        .expect("archived session listed");
    assert!(row.archived);
    assert!(!row.running);
    assert_eq!(row.exit_code, Some(0));
    assert_eq!(row.card_id, "card-seq");
}

#[tokio::test]
async fn fr_6_6_archive_route_searches_the_file_and_reports_seven_days() {
    let dir = scratch("route");
    let path = dir.join("scrollback.sqlite");
    let cwd = dir.join("cwd");
    std::fs::create_dir_all(&cwd).expect("cwd");
    let manager = PtyManager::open(&path).expect("open");
    let id = spawn(&manager, &cwd, "printf 'ROUTE-NEEDLE\\n'; sleep 30");
    let addr = serve(manager).await;

    let started = Instant::now();
    let body = loop {
        let (status, body) = http_get(
            addr,
            &format!(
                "/v1/terminals/{}/scrollback/archive?q=route-needle",
                id.as_str()
            ),
        )
        .await;
        if status == 200 && body.contains("ROUTE-NEEDLE") {
            break body;
        }
        if started.elapsed() > Duration::from_secs(5) {
            panic!("archive route did not return the line: {status} {body}");
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    };
    let parsed: Value = serde_json::from_str(&body).expect("json");
    assert_eq!(parsed["source"], "archive");
    assert_eq!(parsed["retention_days"], 7);
    assert_eq!(parsed["truncated"], false);
    assert_eq!(parsed["hits"][0]["text"], "ROUTE-NEEDLE");
    assert_eq!(parsed["hits"][0]["line"], 1);
    assert!(parsed["error"].is_null(), "{body}");

    let memory = PtyManager::new();
    let bare = serve(memory).await;
    let (status, missing) = http_get(bare, "/v1/terminals/1/scrollback/archive?q=needle").await;
    assert_eq!(status, 404, "{missing}");
    assert!(missing.contains("scrollback is not persisted"), "{missing}");

    let (unknown, unknown_body) =
        http_get(addr, "/v1/terminals/missing/scrollback/archive?q=needle").await;
    assert_eq!(unknown, 404, "{unknown_body}");
    assert!(
        unknown_body.contains("no archived scrollback"),
        "{unknown_body}"
    );
}

fn spawn(manager: &PtyManager, cwd: &Path, script: &str) -> SessionId {
    manager
        .spawn(SpawnRequest {
            cwd: cwd.to_path_buf(),
            env: Vec::new(),
            program: OsString::from("sh"),
            args: vec![OsString::from("-c"), OsString::from(script)],
            size: Size { cols: 80, rows: 24 },
            owner: SessionOwner::Agent,
            label: SessionLabel {
                project_id: "jarvis".to_owned(),
                card_id: if script.contains("DROPPED") {
                    "card-seq".to_owned()
                } else if script.contains("other") {
                    "card-other".to_owned()
                } else {
                    "card-route".to_owned()
                },
                agent_id: "codex".to_owned(),
            },
        })
        .unwrap_or_else(|err| panic!("spawn {script}: {err}"))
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
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stream = tokio::net::TcpStream::connect(addr)
        .await
        .unwrap_or_else(|err| panic!("connect {path}: {err}"));
    let request = format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).await.expect("write");
    let mut raw = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(2), stream.read_to_end(&mut raw))
        .await
        .expect("read timeout")
        .expect("read");
    let text = String::from_utf8_lossy(&raw);
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or(("", text.as_ref()));
    let status: u16 = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .unwrap_or(0);
    (status, body.to_owned())
}

fn scratch(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "jarvis-scroll-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::create_dir_all(&path).expect("scratch");
    path
}
