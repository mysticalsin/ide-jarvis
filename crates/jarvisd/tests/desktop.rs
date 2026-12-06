//! Acceptance tests for US-022. Each test name states its criterion.
//!
//! The desktop shell calls [`jarvisd::ensure_daemon`]. These tests use the real
//! `jarvisd` binary.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use jarvisd::ensure_daemon;

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

fn health(port: u16) -> bool {
    let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
    let request =
        format!("GET /v1/health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    if stream.write_all(request.as_bytes()).is_err() {
        return false;
    }
    let mut buf = String::new();
    let _ = stream.read_to_string(&mut buf);
    buf.contains("200") && buf.contains("\"status\":\"ok\"")
}

/// Tauri 2 app bundles the web client and starts `jarvisd` if it is not running.
#[test]
fn tauri_shell_starts_jarvisd_if_it_is_not_running() {
    let port = free_port();
    assert!(!health(port), "port {port} already has a daemon");
    let session = ensure_daemon(std::path::Path::new(env!("CARGO_BIN_EXE_jarvisd")), port)
        .expect("start daemon");
    assert!(session.spawned(), "a missing daemon must be started");
    assert!(health(session.port()));
}

/// Given `jarvisd` is already running (started by another client), Then the app connects to it instead of starting a second one.
#[test]
fn given_jarvisd_is_already_running_the_shell_connects_instead_of_starting_a_second_one() {
    let port = free_port();
    let mut first = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
        .args(["--port", &port.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let started = std::time::Instant::now();
    while !health(port) {
        if started.elapsed() > Duration::from_secs(5) {
            panic!("first daemon did not become ready");
        }
        thread::sleep(Duration::from_millis(20));
    }
    let session =
        ensure_daemon(std::path::Path::new(env!("CARGO_BIN_EXE_jarvisd")), port).expect("attach");
    assert!(!session.spawned(), "must not start a second daemon");
    assert!(health(port));
    drop(session);
    assert!(
        health(port),
        "attaching must not stop the daemon another client started"
    );
    let _ = first.kill();
    let _ = first.wait();
}
