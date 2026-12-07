//! Rate-limit headers on the real `jarvisd` binary.
//!
//! Each test name is an acceptance criterion. Health and event calls are real
//! HTTP. A `429` is the daemon refusing the request. Nothing here is a mock.

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use jarvis_store::EventStore;
use serde_json::{json, Value};

/// Given quota remains, when the daemon responds, then the response carries RateLimit-Policy, RateLimit, and the X-RateLimit headers.
#[test]
fn given_quota_remains_when_the_daemon_responds_then_it_sends_ratelimit_and_x_ratelimit_headers() {
    assert_eq!(jarvisd::DEFAULT_LIMIT, 600);
    assert_eq!(jarvisd::DEFAULT_WINDOW_SECS, 10);
    assert_eq!(jarvisd::POLICY_NAME, "jarvis");

    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(&["--port", &port.to_string()], &[]);
    daemon.wait_until_accepting(port);

    let before = unix_now();
    let (status, headers, body) = http(port, "GET", "/v1/health", &[], None);
    let after = unix_now();
    assert_eq!(status, 200, "{headers}\n{body}");
    assert_eq!(
        body,
        format!(
            r#"{{"status":"ok","version":"{}"}}"#,
            env!("CARGO_PKG_VERSION")
        )
    );
    assert_quota(&headers, 600, 10, 599, before, after.saturating_add(10));
    assert_exposed(&headers);
    assert_eq!(header_value(&headers, "access-control-allow-origin"), "*");
    assert!(
        header_value(&headers, "content-type").contains("application/json"),
        "{headers}"
    );
}

/// Given the quota is spent, when another request arrives, then the daemon returns 429 with Retry-After and remaining zero.
#[test]
fn given_the_quota_is_spent_when_another_request_arrives_then_the_daemon_returns_429_with_retry_after(
) {
    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(
        &["--port", &port.to_string()],
        &[
            (jarvisd::RATE_LIMIT_ENV, "2"),
            (jarvisd::RATE_LIMIT_WINDOW_ENV, "30"),
        ],
    );
    daemon.wait_until_accepting(port);

    let (first, first_headers, _) = http(port, "GET", "/v1/health", &[], None);
    assert_eq!(first, 200, "{first_headers}");
    assert_eq!(header_value(&first_headers, "x-ratelimit-remaining"), "1");

    let (second, second_headers, _) = http(port, "GET", "/v1/health", &[], None);
    assert_eq!(second, 200, "{second_headers}");
    assert_eq!(header_value(&second_headers, "x-ratelimit-remaining"), "0");
    assert!(
        header_line(&second_headers, "retry-after").is_none(),
        "a request inside the quota must not carry Retry-After\n{second_headers}"
    );

    let before = unix_now();
    let (status, headers, body) = http(port, "GET", "/v1/health", &[], None);
    let after = unix_now();
    assert_eq!(status, 429, "{headers}\n{body}");
    assert!(
        header_value(&headers, "content-type").contains("application/json"),
        "{headers}"
    );
    assert_eq!(header_value(&headers, "x-ratelimit-limit"), "2");
    assert_eq!(header_value(&headers, "x-ratelimit-remaining"), "0");
    assert_eq!(field(header_value(&headers, "ratelimit"), "r"), 0);

    let retry_after: u64 = header_value(&headers, "retry-after")
        .parse()
        .expect("retry-after");
    assert!((1..=30).contains(&retry_after), "{retry_after}");
    assert_eq!(field(header_value(&headers, "ratelimit"), "t"), retry_after);

    let payload: Value = serde_json::from_str(&body).expect("429 json");
    assert_eq!(payload["error"], "rate limit exceeded");
    assert_eq!(payload["limit"], 2);
    assert_eq!(payload["window_secs"], 30);
    assert_eq!(payload["remaining"], 0);
    assert_eq!(payload["retry_after_secs"], retry_after);

    let reset: u64 = header_value(&headers, "x-ratelimit-reset")
        .parse()
        .expect("reset");
    assert!(
        reset >= before.saturating_add(retry_after).saturating_sub(2),
        "{reset} before {before}"
    );
    assert!(
        reset <= after.saturating_add(retry_after).saturating_add(2),
        "{reset} after {after}"
    );
    assert_exposed(&headers);
    assert_eq!(header_value(&headers, "access-control-allow-origin"), "*");

    let (again, _, again_body) = http(port, "GET", "/v1/health", &[], None);
    assert_eq!(again, 429, "{again_body}");
    let again_payload: Value = serde_json::from_str(&again_body).expect("429 json");
    assert_eq!(again_payload["remaining"], 0);
}

/// Given two Authorization values, when one window is spent, then the other still has its own quota.
#[test]
fn given_two_authorization_values_when_one_window_is_spent_then_the_other_keeps_its_quota() {
    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(
        &["--port", &port.to_string()],
        &[
            (jarvisd::RATE_LIMIT_ENV, "1"),
            (jarvisd::RATE_LIMIT_WINDOW_ENV, "60"),
        ],
    );
    daemon.wait_until_accepting(port);

    let alpha = ["Authorization: Bearer alpha"];
    let beta = ["Authorization: Bearer beta"];
    let (status, headers, _) = http(port, "GET", "/v1/health", &alpha, None);
    assert_eq!(status, 200, "{headers}");
    assert_eq!(header_value(&headers, "x-ratelimit-remaining"), "0");

    let (status, headers, body) = http(port, "GET", "/v1/health", &alpha, None);
    assert_eq!(status, 429, "{body}");
    assert_eq!(header_value(&headers, "x-ratelimit-remaining"), "0");

    let (status, headers, body) = http(port, "GET", "/v1/health", &beta, None);
    assert_eq!(status, 200, "{body}");
    assert_eq!(header_value(&headers, "x-ratelimit-remaining"), "0");
    assert_eq!(header_value(&headers, "x-ratelimit-limit"), "1");

    let (status, _, body) = http(port, "GET", "/v1/health", &[], None);
    assert_eq!(status, 200, "{body}");
}

/// Given an Authorization header, when the daemon responds, then the token is not copied into the rate-limit headers or body.
#[test]
fn given_an_authorization_header_when_the_daemon_responds_then_the_token_is_not_in_the_response() {
    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(
        &["--port", &port.to_string()],
        &[
            (jarvisd::RATE_LIMIT_ENV, "1"),
            (jarvisd::RATE_LIMIT_WINDOW_ENV, "60"),
        ],
    );
    daemon.wait_until_accepting(port);
    let token = "jarvis-rate-limit-token";
    let auth = [format!("Authorization: Bearer {token}")];
    let auth_ref: Vec<&str> = auth.iter().map(String::as_str).collect();

    let (status, headers, body) = http(port, "GET", "/v1/health", &auth_ref, None);
    assert_eq!(status, 200, "{body}");
    assert!(!headers.contains(token), "{headers}");
    assert!(!body.contains(token), "{body}");

    let (status, headers, body) = http(port, "GET", "/v1/health", &auth_ref, None);
    assert_eq!(status, 429, "{body}");
    assert!(!headers.contains(token), "{headers}");
    assert!(!body.contains(token), "{body}");
    assert_eq!(
        serde_json::from_str::<Value>(&body).expect("json")["error"],
        "rate limit exceeded"
    );
}

/// Given the window elapses, when the next request arrives, then the quota is restored.
#[test]
fn given_the_window_elapses_when_the_next_request_arrives_then_the_quota_is_restored() {
    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(
        &["--port", &port.to_string()],
        &[
            (jarvisd::RATE_LIMIT_ENV, "1"),
            (jarvisd::RATE_LIMIT_WINDOW_ENV, "2"),
        ],
    );
    daemon.wait_until_accepting(port);

    let (status, headers, _) = http(port, "GET", "/v1/health", &[], None);
    assert_eq!(status, 200, "{headers}");
    assert_eq!(header_value(&headers, "x-ratelimit-remaining"), "0");

    let (status, _, body) = http(port, "GET", "/v1/health", &[], None);
    assert_eq!(status, 429, "{body}");

    thread::sleep(Duration::from_millis(2_200));

    let (status, headers, body) = http(port, "GET", "/v1/health", &[], None);
    assert_eq!(status, 200, "{headers}\n{body}");
    assert_eq!(header_value(&headers, "x-ratelimit-remaining"), "0");
    assert_eq!(header_value(&headers, "x-ratelimit-limit"), "1");
    assert_eq!(field(header_value(&headers, "ratelimit-policy"), "w"), 2);
}

/// Given an OPTIONS preflight, when the quota is one, then the preflight does not spend the quota.
#[test]
fn given_an_options_preflight_when_the_quota_is_one_then_the_preflight_does_not_spend_it() {
    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(
        &["--port", &port.to_string()],
        &[
            (jarvisd::RATE_LIMIT_ENV, "1"),
            (jarvisd::RATE_LIMIT_WINDOW_ENV, "60"),
        ],
    );
    daemon.wait_until_accepting(port);

    let (status, headers, _) = http(
        port,
        "OPTIONS",
        "/v1/health",
        &[
            "Access-Control-Request-Method: GET",
            "Origin: http://localhost",
        ],
        None,
    );
    assert_eq!(status, 204, "{headers}");
    assert_eq!(header_value(&headers, "access-control-allow-origin"), "*");

    let (status, headers, body) = http(port, "GET", "/v1/health", &[], None);
    assert_eq!(status, 200, "{body}");
    assert_eq!(header_value(&headers, "x-ratelimit-remaining"), "0");
}

/// Given a rate-limited POST /v1/events, when the daemon exits, then the refused event is not in the log.
#[test]
fn given_a_rate_limited_post_when_the_daemon_exits_then_the_refused_event_is_not_in_the_log() {
    let data = temp_dir("events");
    let port = ephemeral_port();
    let dir = data.display().to_string();
    let mut daemon = Daemon::spawn(
        &["--port", &port.to_string(), "--data-dir", &dir],
        &[
            (jarvisd::RATE_LIMIT_ENV, "1"),
            (jarvisd::RATE_LIMIT_WINDOW_ENV, "60"),
            ("JARVIS_ORG_TOKENS", "alpha=org-a"),
            ("JARVIS_DATA_DIR", &dir),
        ],
    );
    daemon.wait_until_accepting(port);

    let kept = json!({
        "id": "e-rate-1",
        "seq": 1,
        "ts_ms": 0,
        "org_id": "org-a",
        "project_id": "jarvis",
        "card_id": "card-rate-kept",
        "kind": {"type": "idea_captured", "title": "kept"}
    });
    let blocked = json!({
        "id": "e-rate-2",
        "seq": 1,
        "ts_ms": 0,
        "org_id": "org-a",
        "project_id": "jarvis",
        "card_id": "card-rate-blocked",
        "kind": {"type": "idea_captured", "title": "blocked"}
    });
    let auth = ["Authorization: Bearer alpha"];
    let (status, headers, body) = http(port, "POST", "/v1/events", &auth, Some(&kept.to_string()));
    assert_eq!(status, 201, "{headers}\n{body}");
    assert_eq!(header_value(&headers, "x-ratelimit-remaining"), "0");

    let (status, headers, body) = http(
        port,
        "POST",
        "/v1/events",
        &auth,
        Some(&blocked.to_string()),
    );
    assert_eq!(status, 429, "{headers}\n{body}");
    assert_eq!(
        serde_json::from_str::<Value>(&body).expect("429 json")["error"],
        "rate limit exceeded"
    );

    drop(daemon);
    let store = EventStore::open(data.join("events.sqlite")).expect("open log");
    let kept_events = store.read("card-rate-kept").expect("kept");
    assert_eq!(kept_events.len(), 1);
    assert_eq!(kept_events[0].id, "e-rate-1");
    assert!(
        store.read("card-rate-blocked").expect("blocked").is_empty(),
        "a rate-limited POST appended an event"
    );
}

/// Given JARVIS_RATE_LIMIT or the window is not a positive integer, when the daemon starts, then it exits 2.
#[test]
fn given_the_rate_limit_env_is_not_a_positive_integer_when_the_daemon_starts_then_it_exits_2() {
    let cases = [
        (jarvisd::RATE_LIMIT_ENV, "0", jarvisd::RATE_LIMIT_ENV),
        (jarvisd::RATE_LIMIT_ENV, "nope", jarvisd::RATE_LIMIT_ENV),
        (jarvisd::RATE_LIMIT_ENV, "", jarvisd::RATE_LIMIT_ENV),
        (
            jarvisd::RATE_LIMIT_WINDOW_ENV,
            "0",
            jarvisd::RATE_LIMIT_WINDOW_ENV,
        ),
        (
            jarvisd::RATE_LIMIT_WINDOW_ENV,
            "1.5",
            jarvisd::RATE_LIMIT_WINDOW_ENV,
        ),
    ];
    for (name, value, needle) in cases {
        let port = ephemeral_port();
        let mut daemon = Daemon::spawn(&["--port", &port.to_string()], &[(name, value)]);
        let status = daemon.wait_exit();
        let (stdout, stderr) = daemon.output();
        assert_eq!(
            status.code(),
            Some(2),
            "{name}={value}\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        assert!(stderr.contains(needle), "{name}={value}\nstderr:\n{stderr}");
        assert!(
            TcpStream::connect_timeout(
                &SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
                Duration::from_millis(200),
            )
            .is_err(),
            "{name}={value} listened after an invalid quota"
        );
    }
}

fn assert_quota(
    headers: &str,
    limit: u64,
    window: u64,
    remaining: u64,
    reset_min: u64,
    reset_max: u64,
) {
    assert_eq!(
        header_value(headers, "ratelimit-policy"),
        format!(r#""jarvis";q={limit};w={window}"#)
    );
    let rate = header_value(headers, "ratelimit");
    assert!(rate.starts_with(r#""jarvis";r="#), "{rate}");
    assert_eq!(field(rate, "r"), remaining);
    let reset_secs = field(rate, "t");
    assert!((1..=window).contains(&reset_secs), "{rate}");
    assert_eq!(
        header_value(headers, "x-ratelimit-limit"),
        limit.to_string()
    );
    assert_eq!(
        header_value(headers, "x-ratelimit-remaining"),
        remaining.to_string()
    );
    let reset: u64 = header_value(headers, "x-ratelimit-reset")
        .parse()
        .expect("reset");
    assert!(reset >= reset_min, "{reset} < {reset_min}");
    assert!(reset <= reset_max.saturating_add(reset_secs), "{reset}");
}

fn assert_exposed(headers: &str) {
    let expose = header_value(headers, "access-control-expose-headers");
    for name in [
        "ratelimit-policy",
        "ratelimit",
        "retry-after",
        "x-ratelimit-limit",
        "x-ratelimit-remaining",
        "x-ratelimit-reset",
    ] {
        assert!(
            expose.split(',').any(|part| part.trim() == name),
            "missing {name} in {expose}"
        );
    }
}

fn field(header: &str, key: &str) -> u64 {
    header
        .split(';')
        .find_map(|part| {
            let (name, value) = part.trim().split_once('=')?;
            if name == key {
                value.parse().ok()
            } else {
                None
            }
        })
        .unwrap_or_else(|| panic!("missing {key} in {header}"))
}

fn header_value<'a>(headers: &'a str, name: &str) -> &'a str {
    header_line(headers, name).unwrap_or_else(|| panic!("missing {name} in\n{headers}"))
}

fn header_line<'a>(headers: &'a str, name: &str) -> Option<&'a str> {
    headers.lines().skip(1).find_map(|line| {
        let (found, value) = line.split_once(':')?;
        if found.eq_ignore_ascii_case(name) {
            Some(value.trim())
        } else {
            None
        }
    })
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

struct Daemon {
    child: Option<Child>,
    stdout: Option<JoinHandle<String>>,
    stderr: Option<JoinHandle<String>>,
}

impl Daemon {
    fn spawn(args: &[&str], env: &[(&str, &str)]) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_jarvisd"));
        command
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env_remove(jarvisd::RATE_LIMIT_ENV)
            .env_remove(jarvisd::RATE_LIMIT_WINDOW_ENV)
            .env_remove("JARVIS_ORG_TOKENS")
            .env_remove("JARVIS_DATA_DIR")
            .env_remove("JARVIS_ENTERPRISE_RBAC")
            .env_remove("JARVIS_T4_COMMAND");
        for (key, value) in env {
            command.env(key, value);
        }
        let mut child = command.spawn().expect("spawn jarvisd");
        let stdout = pipe_to_string(child.stdout.take().expect("stdout"));
        let stderr = pipe_to_string(child.stderr.take().expect("stderr"));
        Self {
            child: Some(child),
            stdout: Some(stdout),
            stderr: Some(stderr),
        }
    }

    fn wait_until_accepting(&mut self, port: u16) {
        let start = Instant::now();
        loop {
            if self.try_wait().is_some() {
                let (stdout, stderr) = self.output();
                panic!(
                    "jarvisd exited before accepting on 127.0.0.1:{port}\nstdout:\n{stdout}\nstderr:\n{stderr}"
                );
            }
            if TcpStream::connect_timeout(
                &SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
                Duration::from_millis(200),
            )
            .is_ok()
            {
                return;
            }
            if start.elapsed() > Duration::from_secs(5) {
                self.kill_and_reap();
                let (stdout, stderr) = self.output();
                panic!(
                    "jarvisd did not listen on 127.0.0.1:{port}\nstdout:\n{stdout}\nstderr:\n{stderr}"
                );
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn wait_exit(&mut self) -> ExitStatus {
        let start = Instant::now();
        loop {
            if let Some(status) = self.try_wait() {
                return status;
            }
            if start.elapsed() > Duration::from_secs(5) {
                self.kill_and_reap();
                panic!("jarvisd did not exit");
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn output(&mut self) -> (String, String) {
        if let Some(child) = self.child.as_mut() {
            if let Ok(Some(_)) = child.try_wait() {
                let _ = child.wait();
            }
        }
        let stdout = self
            .stdout
            .take()
            .map(|handle| handle.join().expect("stdout thread"))
            .unwrap_or_default();
        let stderr = self
            .stderr
            .take()
            .map(|handle| handle.join().expect("stderr thread"))
            .unwrap_or_default();
        (stdout, stderr)
    }

    fn try_wait(&mut self) -> Option<ExitStatus> {
        self.child
            .as_mut()
            .expect("child")
            .try_wait()
            .expect("try_wait")
    }

    fn kill_and_reap(&mut self) {
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        if let Some(child) = self.child.as_mut() {
            match child.try_wait() {
                Ok(None) => {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                Ok(Some(_)) => {
                    let _ = child.wait();
                }
                Err(_) => {}
            }
        }
        if let Some(handle) = self.stdout.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.stderr.take() {
            let _ = handle.join();
        }
    }
}

fn temp_dir(label: &str) -> PathBuf {
    let nanos = unix_now();
    let path = std::env::temp_dir().join(format!(
        "jarvisd-rate-limit-{label}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&path).expect("temp dir");
    path
}

fn ephemeral_port() -> u16 {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .expect("bind")
        .local_addr()
        .expect("addr")
        .port()
}

fn http(
    port: u16,
    method: &str,
    path: &str,
    extra: &[&str],
    body: Option<&str>,
) -> (u16, String, String) {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .expect("read timeout");
    let payload = body.unwrap_or("");
    let mut request = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nAccept: application/json\r\nContent-Length: {}\r\n",
        payload.len()
    );
    for line in extra {
        request.push_str(line);
        request.push_str("\r\n");
    }
    request.push_str("\r\n");
    request.push_str(payload);
    stream.write_all(request.as_bytes()).expect("write");
    let mut raw = Vec::new();
    let mut chunk = [0_u8; 1024];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => raw.extend_from_slice(&chunk[..n]),
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => break,
            Err(err) => panic!("read: {err}"),
        }
    }
    parse_http(&raw)
}

fn parse_http(raw: &[u8]) -> (u16, String, String) {
    let text = String::from_utf8(raw.to_vec()).expect("utf8");
    let (head, rest) = text.split_once("\r\n\r\n").expect("headers");
    let code = head
        .lines()
        .next()
        .expect("status")
        .split_whitespace()
        .nth(1)
        .expect("code")
        .parse()
        .expect("code number");
    let body = if let Some(len) = content_length(head) {
        let bytes = rest.as_bytes();
        String::from_utf8(bytes[..len.min(bytes.len())].to_vec()).expect("body")
    } else {
        rest.to_owned()
    };
    (code, head.to_owned(), body)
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

fn pipe_to_string(mut pipe: impl Read + Send + 'static) -> JoinHandle<String> {
    thread::spawn(move || {
        let mut buf = String::new();
        let _ = pipe.read_to_string(&mut buf);
        buf
    })
}
