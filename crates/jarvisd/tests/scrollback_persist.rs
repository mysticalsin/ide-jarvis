//! The daemon opens the seven-day PTY scrollback file next to the event log.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

#[test]
fn the_daemon_opens_the_scrollback_file_and_archive_search_is_per_session() {
    let dir = std::env::temp_dir().join(format!(
        "jarvisd-scroll-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).expect("data dir");
    let port = ephemeral_port();
    let mut child = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
        .args([
            "--port",
            &port.to_string(),
            "--data-dir",
            &dir.display().to_string(),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn jarvisd");

    let ready = wait_for_port(port, &mut child);
    let result = (|| {
        ready?;
        let archive = dir.join("scrollback.sqlite");
        if !archive.is_file() {
            return Err(format!("missing {}", archive.display()));
        }
        let (status, body) = http_get(port, "/v1/terminals/missing/scrollback/archive?q=needle")?;
        if status != 404 {
            return Err(format!("status {status} {body}"));
        }
        if !body.contains("no archived scrollback missing") {
            return Err(body);
        }
        Ok(())
    })();

    let _ = child.kill();
    let _ = child.wait();
    if let Err(err) = result {
        panic!("{err}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

fn wait_for_port(port: u16, child: &mut std::process::Child) -> Result<(), String> {
    let started = Instant::now();
    loop {
        if child.try_wait().ok().flatten().is_some() {
            let mut stderr = String::new();
            if let Some(pipe) = child.stderr.as_mut() {
                let _ = pipe.read_to_string(&mut stderr);
            }
            return Err(format!("jarvisd exited before listening\n{stderr}"));
        }
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return Ok(());
        }
        if started.elapsed() > Duration::from_secs(8) {
            return Err(format!("jarvisd did not listen on {port}"));
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn http_get(port: u16, path: &str) -> Result<(u16, String), String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).map_err(|err| err.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .map_err(|err| err.to_string())?;
    let request = format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    stream
        .write_all(request.as_bytes())
        .map_err(|err| err.to_string())?;
    let mut raw = String::new();
    stream
        .read_to_string(&mut raw)
        .map_err(|err| err.to_string())?;
    let (head, body) = raw.split_once("\r\n\r\n").unwrap_or(("", raw.as_str()));
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .unwrap_or(0);
    Ok((status, body.to_owned()))
}

fn ephemeral_port() -> u16 {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("bind");
    listener.local_addr().expect("addr").port()
}
