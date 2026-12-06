//! The 50 MB attach test runs in its own binary so its VmRSS is only this process.

use std::ffi::OsString;
use std::time::Duration;

use futures_util::StreamExt;
use jarvis_pty::{PtyManager, SessionLabel, SessionOwner, Size, SpawnRequest};
use tokio::time::timeout;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;

const PAYLOAD_BYTES: u64 = 50_000_000;
const RSS_LIMIT_BYTES: u64 = 300 * 1024 * 1024;

/// Given a session running `yes | head -c 50000000`, When attached, Then all 50 MB arrive and the process stays under 300 MB RSS.
///
/// `yes` writes `y\n`. The PTY maps NL to CR LF, so the socket usually carries
/// more than 50_000_000 bytes. This test counts the original `y` and LF bytes
/// in the frames the WebSocket actually delivered.
#[tokio::test]
async fn given_a_session_running_yes_pipe_head_c_50000000_when_attached_then_all_50_mb_arrive_and_the_process_stays_under_300_mb_rss(
) {
    let manager = PtyManager::new();
    let id = manager
        .spawn(SpawnRequest {
            cwd: std::env::temp_dir(),
            env: Vec::new(),
            program: OsString::from("sh"),
            args: vec![
                OsString::from("-c"),
                OsString::from("yes | head -c 50000000"),
            ],
            size: Size { cols: 80, rows: 24 },
            owner: SessionOwner::Human,
            label: SessionLabel::blank(),
        })
        .expect("spawn yes | head");

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    let served = manager.clone();
    tokio::spawn(async move {
        axum::serve(listener, jarvis_pty::router(served))
            .await
            .expect("serve");
    });

    let url = format!("ws://{addr}/v1/terminals/{}/attach", id.as_str());
    let (mut socket, _) = connect_retry(&url).await;

    let mut checker = Checker::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(120);
    loop {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        if left.is_zero() {
            panic!(
                "timed out before 50 MB (logical {} wire {} rss {})",
                checker.logical, checker.wire, checker.max_rss
            );
        }
        match timeout(left, socket.next()).await {
            Ok(Some(Ok(message))) => match message {
                Message::Binary(bytes) => checker.push(&bytes),
                Message::Text(text) => checker.push(text.as_bytes()),
                Message::Close(_) => break,
                Message::Ping(_) | Message::Pong(_) | Message::Frame(_) => {}
            },
            Ok(Some(Err(err))) => panic!(
                "socket error after {} logical bytes: {err}",
                checker.logical
            ),
            Ok(None) => break,
            Err(_) => panic!(
                "timed out before 50 MB (logical {} wire {} rss {})",
                checker.logical, checker.wire, checker.max_rss
            ),
        }
        checker.note_rss();
    }
    checker.note_rss();

    assert!(
        checker.done_pattern,
        "attachment ended after {} logical bytes, wanted {PAYLOAD_BYTES}; tail {:?}",
        checker.logical,
        String::from_utf8_lossy(&checker.tail)
    );
    assert_eq!(checker.logical, PAYLOAD_BYTES);
    assert_eq!(checker.y_count, PAYLOAD_BYTES / 2);
    assert_eq!(checker.nl_count, PAYLOAD_BYTES / 2);
    assert!(checker.wire >= PAYLOAD_BYTES);
    assert!(
        checker.tail.len() <= 512,
        "unexpected trailer after the 50 MB payload: {:?}",
        String::from_utf8_lossy(&checker.tail)
    );
    assert!(
        checker.max_rss < RSS_LIMIT_BYTES,
        "VmRSS peaked at {} bytes (limit {RSS_LIMIT_BYTES})",
        checker.max_rss
    );
    eprintln!(
        "US008_RSS_BYTES={} US008_WIRE_BYTES={} US008_LOGICAL_BYTES={} US008_TAIL={:?}",
        checker.max_rss,
        checker.wire,
        checker.logical,
        String::from_utf8_lossy(&checker.tail)
    );
}

struct Checker {
    logical: u64,
    y_count: u64,
    nl_count: u64,
    wire: u64,
    expect_y: bool,
    expect_lf: bool,
    done_pattern: bool,
    tail: Vec<u8>,
    max_rss: u64,
}

impl Checker {
    fn new() -> Self {
        Self {
            logical: 0,
            y_count: 0,
            nl_count: 0,
            wire: 0,
            expect_y: true,
            expect_lf: false,
            done_pattern: false,
            tail: Vec::new(),
            max_rss: vm_rss_bytes(),
        }
    }

    fn note_rss(&mut self) {
        self.max_rss = self.max_rss.max(vm_rss_bytes());
    }

    fn push(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.wire += 1;
            if self.done_pattern {
                self.tail.push(byte);
                continue;
            }
            if self.expect_lf {
                assert_eq!(
                    byte, b'\n',
                    "CR not followed by LF at logical byte {}",
                    self.logical
                );
                self.expect_lf = false;
                self.expect_y = true;
                self.nl_count += 1;
                self.logical += 1;
                self.finish_pair();
                continue;
            }
            if self.expect_y {
                assert_eq!(
                    byte, b'y',
                    "expected 'y' at logical byte {} (wire {})",
                    self.logical, self.wire
                );
                self.expect_y = false;
                self.y_count += 1;
                self.logical += 1;
                continue;
            }
            if byte == b'\r' {
                self.expect_lf = true;
                continue;
            }
            assert_eq!(
                byte, b'\n',
                "expected newline at logical byte {} (wire {}), got {byte}",
                self.logical, self.wire
            );
            self.expect_y = true;
            self.nl_count += 1;
            self.logical += 1;
            self.finish_pair();
        }
    }

    fn finish_pair(&mut self) {
        if self.logical == PAYLOAD_BYTES {
            self.done_pattern = true;
        }
    }
}

fn vm_rss_bytes() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").expect("read /proc/self/status");
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            let kb: u64 = rest
                .split_whitespace()
                .next()
                .expect("VmRSS value")
                .parse()
                .expect("VmRSS number");
            return kb * 1024;
        }
    }
    panic!("VmRSS missing from /proc/self/status:\n{status}");
}

async fn connect_retry(
    url: &str,
) -> (
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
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
