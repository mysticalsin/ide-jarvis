//! Acceptance tests for session ownership and the attach socket.
//!
//! The socket tests bind a real listener and speak WebSocket with
//! tokio-tungstenite. Nothing here is an in-process channel pretending
//! to be that route.

use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use jarvis_pty::{
    OutputStream, PtyManager, SessionId, SessionLabel, SessionOwner, Size, SpawnRequest,
};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{connect_async, MaybeTlsStream, WebSocketStream};

const SHELL: &str = r#"while IFS= read -r line; do eval "$line"; done"#;

/// New crate `jarvis-pty` spawns a PTY in a given cwd with given env, exposes resize, write and an output stream; sessions keyed by id
#[tokio::test]
async fn new_crate_jarvis_pty_spawns_a_pty_in_a_given_cwd_with_given_env_exposes_resize_write_and_an_output_stream_sessions_keyed_by_id(
) {
    let cwd_a = scratch("cwd-a");
    let cwd_b = scratch("cwd-b");
    let manager = PtyManager::new();

    let id_a = manager
        .spawn(request(
            cwd_a.path.clone(),
            "alpha-us008",
            Size { cols: 80, rows: 24 },
        ))
        .expect("spawn a");
    let id_b = manager
        .spawn(request(
            cwd_b.path.clone(),
            "beta-us008",
            Size { cols: 80, rows: 24 },
        ))
        .expect("spawn b");
    assert_ne!(id_a, id_b);
    assert_ne!(id_a.as_str(), id_b.as_str());

    let missing = SessionId::new("missing");
    assert!(manager.output_stream(&missing).is_err());
    assert!(manager.write(&missing, b"nope").is_err());
    assert!(manager
        .resize(&missing, Size { cols: 10, rows: 10 })
        .is_err());

    let mut stream_a = manager.output_stream(&id_a).expect("stream a");
    let mut stream_b = manager.output_stream(&id_b).expect("stream b");

    let probe =
        cmd(r#"printf 'CWD=%s MARKER=%s SIZE=%s\n' "$(pwd)" "$JARVIS_PTY_MARKER" "$(stty size)""#);
    manager.write(&id_a, &probe).expect("write a");
    manager.write(&id_b, &probe).expect("write b");

    let text_a = read_until(&mut stream_a, "MARKER=alpha-us008").await;
    let text_b = read_until(&mut stream_b, "MARKER=beta-us008").await;
    assert!(
        text_a.contains(&format!("CWD={}", cwd_a.path.display()))
            || text_a.contains(cwd_a.path.file_name().unwrap().to_str().unwrap()),
        "{text_a}"
    );
    assert!(text_a.contains("SIZE=24 80"), "{text_a}");
    assert!(!text_a.contains("beta-us008"), "{text_a}");
    assert!(
        text_b.contains(cwd_b.path.file_name().unwrap().to_str().unwrap()),
        "{text_b}"
    );
    assert!(text_b.contains("MARKER=beta-us008"), "{text_b}");
    assert!(!text_b.contains("alpha-us008"), "{text_b}");

    manager
        .resize(
            &id_a,
            Size {
                cols: 100,
                rows: 40,
            },
        )
        .expect("resize a");
    let resized = cmd(r#"printf 'RESIZED=%s\n' "$(stty size)""#);
    manager.write(&id_a, &resized).expect("write resized a");
    manager.write(&id_b, &resized).expect("write resized b");

    let after_a = read_until(&mut stream_a, "RESIZED=40 100").await;
    let after_b = read_until(&mut stream_b, "RESIZED=24 80").await;
    assert!(
        after_a.contains("RESIZED=40 100"),
        "resize did not reach session {}: {after_a}",
        id_a.as_str()
    );
    assert!(
        after_b.contains("RESIZED=24 80"),
        "resize leaked onto session {}: {after_b}",
        id_b.as_str()
    );
}

/// `GET /v1/terminals/{id}/attach` (WebSocket) streams output and accepts input
#[tokio::test]
async fn get_v1_terminals_id_attach_websocket_streams_output_and_accepts_input() {
    let cwd = scratch("ws");
    let manager = PtyManager::new();
    let id = manager
        .spawn(request(
            cwd.path.clone(),
            "ws-us008",
            Size { cols: 80, rows: 24 },
        ))
        .expect("spawn");
    let addr = serve(manager.clone()).await;

    let url = format!("ws://{addr}/v1/terminals/{}/attach", id.as_str());
    let (mut socket, _response) = connect_retry(&url).await;

    let bad = format!("ws://{addr}/v1/terminals/missing-session/attach");
    let err = connect_async(&bad)
        .await
        .expect_err("unknown session must not upgrade");
    let err = err.to_string();
    assert!(err.contains("404"), "attach miss: {err}");
    let input = b"printf 'out-%s\\n' 'from-socket'\n".to_vec();
    assert!(
        !std::str::from_utf8(&input)
            .unwrap()
            .contains("out-from-socket"),
        "the assertion token must be produced by the child, not copied from the input"
    );
    socket
        .send(Message::binary(input))
        .await
        .expect("send input");

    let output = read_socket_until(&mut socket, "out-from-socket").await;
    assert!(output.contains("out-from-socket"), "{output}");
}

/// Given the client disconnects and reconnects, When reattached, Then the last 10,000 lines of scrollback are replayed
#[tokio::test]
async fn given_the_client_disconnects_and_reconnects_when_reattached_then_the_last_10000_lines_of_scrollback_are_replayed(
) {
    let cwd = scratch("scroll");
    let manager = PtyManager::new();
    let id = manager
        .spawn(SpawnRequest {
            cwd: cwd.path.clone(),
            env: Vec::new(),
            program: OsString::from("sh"),
            args: vec![OsString::from("-c"), OsString::from("seq 1 12000")],
            size: Size { cols: 80, rows: 24 },
            owner: SessionOwner::Human,
            label: SessionLabel::blank(),
        })
        .expect("spawn seq");
    let addr = serve(manager.clone()).await;
    let url = format!("ws://{addr}/v1/terminals/{}/attach", id.as_str());

    let (mut first, _) = connect_retry(&url).await;
    let first_bytes = next_data(&mut first).await;
    assert!(
        !first_bytes.is_empty(),
        "first attach produced no output to disconnect from"
    );
    drop(first);

    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        if !manager.is_running(&id).expect("lookup") {
            break;
        }
        if tokio::time::Instant::now() > deadline {
            panic!("seq was still running after disconnect");
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    let (mut again, _) = connect_retry(&url).await;
    let replay = read_socket_all(&mut again).await;
    let lines = terminal_lines(&replay);
    assert_eq!(lines.len(), 10_000, "replayed {} lines", lines.len());
    assert_eq!(lines[0], "2001");
    assert_eq!(lines[1], "2002");
    assert_eq!(lines[5_000], "7001");
    assert_eq!(lines[9_999], "12000");
    assert!(!lines.iter().any(|line| line == "1"));
    assert!(!lines.iter().any(|line| line == "2000"));
}

/// `PtyManager::list` returns each spawned session with its owner and running flag.
#[test]
fn list_returns_each_spawned_session_with_its_owner_and_running_flag() {
    let cwd = scratch("list");
    let manager = PtyManager::new();
    assert!(
        manager.list().is_empty(),
        "a new manager has no sessions to invent"
    );
    let id = manager
        .spawn(SpawnRequest {
            cwd: cwd.path.clone(),
            env: Vec::new(),
            program: OsString::from("sh"),
            args: vec![OsString::from("-c"), OsString::from("sleep 30")],
            size: Size { cols: 80, rows: 24 },
            owner: SessionOwner::Agent,
            label: SessionLabel::blank(),
        })
        .expect("spawn");
    let rows = manager.list();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, id.as_str());
    assert_eq!(rows[0].owner, SessionOwner::Agent);
    assert_eq!(rows[0].owner.as_str(), "agent");
    assert!(rows[0].running);
    assert!(!rows[0].needs_input);
}

fn request(cwd: PathBuf, marker: &str, size: Size) -> SpawnRequest {
    SpawnRequest {
        cwd,
        env: vec![(OsString::from("JARVIS_PTY_MARKER"), OsString::from(marker))],
        program: OsString::from("sh"),
        args: vec![OsString::from("-c"), OsString::from(SHELL)],
        size,
        owner: SessionOwner::Human,
        label: SessionLabel::blank(),
    }
}

fn cmd(body: &str) -> Vec<u8> {
    let mut bytes = body.as_bytes().to_vec();
    bytes.push(b'\n');
    bytes
}

async fn serve(manager: PtyManager) -> std::net::SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("local addr");
    tokio::spawn(async move {
        axum::serve(listener, jarvis_pty::router(manager))
            .await
            .expect("serve");
    });
    addr
}

async fn connect_retry(
    url: &str,
) -> (
    WebSocketStream<MaybeTlsStream<TcpStream>>,
    tokio_tungstenite::tungstenite::handshake::client::Response,
) {
    let mut last = String::new();
    for _ in 0..50 {
        match connect_async(url).await {
            Ok(pair) => return pair,
            Err(err) => {
                last = err.to_string();
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }
    }
    panic!("connect {url}: {last}");
}

async fn read_until(stream: &mut OutputStream, needle: &str) -> String {
    let mut buf = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    loop {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        if left.is_zero() {
            panic!("timed out waiting for {needle:?} in {}", preview(&buf));
        }
        match timeout(left, stream.recv()).await {
            Ok(Some(chunk)) => {
                buf.extend_from_slice(&chunk);
                let text = String::from_utf8_lossy(&buf);
                if text.contains(needle) {
                    return text.into_owned();
                }
            }
            Ok(None) => panic!("PTY closed before {needle:?}: {}", preview(&buf)),
            Err(_) => panic!("timed out waiting for {needle:?} in {}", preview(&buf)),
        }
    }
}

async fn read_socket_until(
    socket: &mut WebSocketStream<MaybeTlsStream<TcpStream>>,
    needle: &str,
) -> String {
    let mut buf = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    loop {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        if left.is_zero() {
            panic!("timed out waiting for {needle:?} in {}", preview(&buf));
        }
        match timeout(left, socket.next()).await {
            Ok(Some(Ok(message))) => {
                if let Some(bytes) = data_frame(message) {
                    buf.extend_from_slice(&bytes);
                    let text = String::from_utf8_lossy(&buf);
                    if text.contains(needle) {
                        return text.into_owned();
                    }
                }
            }
            Ok(Some(Err(err))) => panic!("socket error before {needle:?}: {err}"),
            Ok(None) => panic!("socket closed before {needle:?}: {}", preview(&buf)),
            Err(_) => panic!("timed out waiting for {needle:?} in {}", preview(&buf)),
        }
    }
}

async fn next_data(socket: &mut WebSocketStream<MaybeTlsStream<TcpStream>>) -> Vec<u8> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    loop {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        if left.is_zero() {
            panic!("timed out waiting for the first output frame");
        }
        match timeout(left, socket.next()).await {
            Ok(Some(Ok(message))) => {
                if let Some(bytes) = data_frame(message) {
                    if !bytes.is_empty() {
                        return bytes;
                    }
                }
            }
            Ok(Some(Err(err))) => panic!("socket error: {err}"),
            Ok(None) => panic!("socket closed before any output"),
            Err(_) => panic!("timed out waiting for the first output frame"),
        }
    }
}

async fn read_socket_all(socket: &mut WebSocketStream<MaybeTlsStream<TcpStream>>) -> Vec<u8> {
    let mut buf = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    loop {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        if left.is_zero() {
            panic!("timed out reading replay ({} bytes so far)", buf.len());
        }
        match timeout(left, socket.next()).await {
            Ok(Some(Ok(message))) => match message {
                Message::Close(_) => break,
                other => {
                    if let Some(bytes) = data_frame(other) {
                        buf.extend_from_slice(&bytes);
                    }
                }
            },
            Ok(Some(Err(err))) => panic!("socket error during replay: {err}"),
            Ok(None) => break,
            Err(_) => panic!("timed out reading replay ({} bytes so far)", buf.len()),
        }
    }
    buf
}

fn data_frame(message: Message) -> Option<Vec<u8>> {
    match message {
        Message::Binary(bytes) => Some(bytes.to_vec()),
        Message::Text(text) => Some(text.as_bytes().to_vec()),
        Message::Ping(_) | Message::Pong(_) | Message::Close(_) | Message::Frame(_) => None,
    }
}

fn terminal_lines(bytes: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(bytes)
        .split('\n')
        .map(|line| line.trim_end_matches('\r').to_string())
        .filter(|line| !line.is_empty())
        .collect()
}

fn preview(buf: &[u8]) -> String {
    let end = buf.len().min(400);
    format!(
        "{:?} ({} bytes)",
        String::from_utf8_lossy(&buf[..end]),
        buf.len()
    )
}

struct Scratch {
    path: PathBuf,
}

fn scratch(name: &str) -> Scratch {
    let path = std::env::temp_dir().join(format!(
        "jarvis-pty-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::create_dir_all(&path).expect("mkdir");
    Scratch { path }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}
