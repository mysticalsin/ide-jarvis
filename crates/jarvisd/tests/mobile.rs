//! Acceptance tests for the E10 mobile pairing scaffold.
//!
//! The daemon is the real `jarvisd` binary. Pairing, the phone board, and the
//! approval stub are real HTTP calls. A decision stub must not append an event.

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::Value;

const OPERATOR: &str = "desk";

/// `POST /v1/mobile/pairings` with the org token returns a one-time code and a `jarvis://pair` payload.
#[test]
fn post_v1_mobile_pairings_returns_a_one_time_code_and_a_jarvis_pair_qr_payload() {
    let dir = TempDir::new("mint");
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();

    let missing_auth = mint_body("amaris", "http://127.0.0.1:7341", None);
    let (status, body) = daemon.call("POST", "/v1/mobile/pairings", None, Some(&missing_auth));
    assert_eq!(status, 401, "{body}");
    assert_eq!(body["error"], "unauthorized");

    let (status, body) = daemon.call(
        "POST",
        "/v1/mobile/pairings",
        Some(OPERATOR),
        Some(&serde_json::json!({"org_id": "other", "host": "http://127.0.0.1:7341"}).to_string()),
    );
    assert_eq!(status, 404, "{body}");
    assert_eq!(body["error"], "not found");

    let (status, body) = daemon.call(
        "POST",
        "/v1/mobile/pairings",
        Some(OPERATOR),
        Some(&serde_json::json!({"org_id": "amaris", "host": "ftp://127.0.0.1"}).to_string()),
    );
    assert_eq!(status, 400, "{body}");

    let (status, first) = daemon.mint("http://127.0.0.1:7341", None);
    assert_eq!(status, 201, "{first}");
    let code = first["code"].as_str().expect("code");
    assert_eq!(code.len(), 32, "one-time code is 16 random bytes of hex");
    assert_eq!(first["org_id"], "amaris");
    assert_eq!(first["host"], "http://127.0.0.1:7341");
    let payload = first["qr_payload"].as_str().expect("qr payload");
    assert_eq!(
        payload,
        &format!("jarvis://pair?host=http%3A%2F%2F127.0.0.1%3A7341&code={code}")
    );
    assert!(payload.starts_with("jarvis://pair?"), "{payload}");
    assert!(first["expires_at_ms"].as_i64().unwrap_or(0) > 0);

    let (status, second) = daemon.mint("https://phone.example/jarvis", None);
    assert_eq!(status, 201, "{second}");
    assert_ne!(
        second["code"], first["code"],
        "each mint is a new one-time code"
    );
}

/// Given an expired or already redeemed code, When redeem is called, Then no device token is issued.
#[test]
fn given_an_expired_or_already_redeemed_code_when_redeem_is_called_then_no_device_token_is_issued()
{
    let dir = TempDir::new("redeem-refuse");
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();

    let (status, missing) = daemon.redeem("no-such-code", "phone");
    assert_eq!(status, 404, "{missing}");
    assert_eq!(missing["error"], "pairing code not found");
    assert!(missing.get("token").is_none());

    let (status, minted) = daemon.mint("http://127.0.0.1:7341", Some(1));
    assert_eq!(status, 201, "{minted}");
    thread::sleep(Duration::from_millis(30));
    let code = minted["code"].as_str().unwrap();
    let (status, expired) = daemon.redeem(code, "phone");
    assert_eq!(status, 409, "{expired}");
    assert_eq!(expired["error"], "pairing code expired");
    assert!(expired.get("token").is_none());

    let (status, minted) = daemon.mint("http://127.0.0.1:7341", None);
    assert_eq!(status, 201, "{minted}");
    let code = minted["code"].as_str().unwrap().to_owned();
    let (status, first) = daemon.redeem(&code, "phone");
    assert_eq!(status, 201, "{first}");
    assert!(first["token"].as_str().unwrap().len() > 16);
    let (status, again) = daemon.redeem(&code, "phone");
    assert_eq!(status, 409, "{again}");
    assert_eq!(again["error"], "pairing code already used");
    assert!(again.get("token").is_none());

    let (status, devices) = daemon.call("GET", "/v1/mobile/devices", Some(OPERATOR), None);
    assert_eq!(status, 200, "{devices}");
    assert_eq!(devices["devices"].as_array().map(Vec::len), Some(1));
}

/// Given a valid code, When the phone redeems it, Then it receives a device token and the device is listed.
#[test]
fn given_a_valid_code_when_the_phone_redeems_it_then_it_receives_a_device_token_and_the_device_is_listed(
) {
    let dir = TempDir::new("redeem-ok");
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    let (status, minted) = daemon.mint("http://127.0.0.1:7341", None);
    assert_eq!(status, 201, "{minted}");
    let code = minted["code"].as_str().unwrap();
    let (status, redeemed) = daemon.redeem(code, "pocket");
    assert_eq!(status, 201, "{redeemed}");
    let token = redeemed["token"].as_str().expect("device token").to_owned();
    let device_id = redeemed["device_id"]
        .as_str()
        .expect("device id")
        .to_owned();
    assert_eq!(redeemed["org_id"], "amaris");
    assert_eq!(redeemed["label"], "pocket");
    assert!(
        !token.contains(code),
        "the device token is not the pairing code"
    );

    let (status, listed) = daemon.call("GET", "/v1/mobile/devices", Some(OPERATOR), None);
    assert_eq!(status, 200, "{listed}");
    let devices = listed["devices"].as_array().expect("devices");
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0]["id"], device_id);
    assert_eq!(devices[0]["label"], "pocket");
    assert_eq!(devices[0]["org_id"], "amaris");
    assert_eq!(devices[0]["revoked"], false);
    let raw = listed.to_string();
    assert!(
        !raw.contains(&token),
        "the device list must not return the token"
    );
    assert!(!raw.contains("token_hash"));
}

/// Given a paired device, When the mobile board is requested, Then it matches the desktop projection.
/// A project whose events belong to another org is 404.
#[test]
fn given_a_paired_device_when_the_mobile_board_is_requested_then_it_matches_the_desktop_projection_and_a_foreign_org_is_404(
) {
    let dir = TempDir::new("board");
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    let token = daemon.pair("phone");
    daemon.import("mobile", &needs_you("mobile", "ask"));
    daemon.import(
        "secret",
        &line(
            1,
            "secret",
            "other",
            "hid",
            r#"{"type":"idea_captured","title":"Hidden"}"#,
        ),
    );

    let (status, _) = daemon.call("GET", "/v1/mobile/projects/mobile/board", None, None);
    assert_eq!(status, 401);
    let (status, _) = daemon.call(
        "GET",
        "/v1/mobile/projects/mobile/board",
        Some(OPERATOR),
        None,
    );
    assert_eq!(status, 401, "an org token is not a device token");

    let desktop = daemon.desktop_board("mobile");
    let (status, mobile) = daemon.call(
        "GET",
        "/v1/mobile/projects/mobile/board",
        Some(&token),
        None,
    );
    assert_eq!(status, 200, "{mobile}");
    assert_eq!(mobile["surface"], "mobile");
    assert!(desktop.get("surface").is_none());
    assert_eq!(mobile["lanes"], desktop["lanes"]);
    assert_eq!(mobile["project_id"], desktop["project_id"]);
    assert_eq!(mobile["rejected"], desktop["rejected"]);
    let needs = card_ids(&mobile, "needs_you");
    assert_eq!(needs, vec!["ask".to_owned()]);

    let (status, empty) = daemon.call("GET", "/v1/mobile/projects/empty/board", Some(&token), None);
    assert_eq!(status, 200, "{empty}");
    assert_eq!(empty["surface"], "mobile");
    assert_eq!(empty["lanes"].as_array().map(Vec::len), Some(12));

    let (status, hidden) = daemon.call(
        "GET",
        "/v1/mobile/projects/secret/board",
        Some(&token),
        None,
    );
    assert_eq!(status, 404, "{hidden}");
    assert_eq!(hidden["error"], "not found");
    let desktop_secret = daemon.desktop_board("secret");
    assert_eq!(card_ids(&desktop_secret, "ideas"), vec!["hid".to_owned()]);
}

/// Given Needs you and a green Ready-to-merge card, When approvals are listed, Then both appear.
/// A decision returns the stub and writes no event. A card without green CI is not listed.
#[test]
fn given_needs_you_and_a_green_merge_when_approvals_are_listed_then_a_decision_is_a_stub_that_writes_no_event(
) {
    let dir = TempDir::new("approvals");
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    let token = daemon.pair("phone");
    let mut log = needs_you("mobile", "ask");
    log.push('\n');
    log.push_str(&ready_to_merge("mobile", "ship", true));
    log.push('\n');
    log.push_str(&ready_to_merge("mobile", "waitci", false));
    let imported = daemon.import("mobile", &log);
    assert_eq!(imported["rejections"], 0, "{imported}");
    let stored = imported["stored"].as_u64().expect("stored");
    assert_eq!(event_count(dir.path()), stored);

    let (status, listed) = daemon.call(
        "GET",
        "/v1/mobile/projects/mobile/approvals",
        Some(&token),
        None,
    );
    assert_eq!(status, 200, "{listed}");
    let approvals = listed["approvals"].as_array().expect("approvals");
    let kinds: Vec<(&str, &str)> = approvals
        .iter()
        .map(|item| {
            (
                item["card_id"].as_str().unwrap(),
                item["kind"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        kinds,
        vec![("ask", "needs_input"), ("ship", "merge")],
        "waitci has no green CI and must not be listed: {listed}"
    );
    assert_eq!(approvals[0]["reason"], "permission: deploy");
    assert_eq!(approvals[1]["reason"], "CI is green");
    assert_eq!(approvals[1]["ci_passed"], true);

    let before = daemon.desktop_board("mobile");
    let (status, missing_reply) = daemon.call(
        "POST",
        "/v1/mobile/projects/mobile/approvals/ask",
        Some(&token),
        Some(&serde_json::json!({"decision": "reply", "kind": "needs_input"}).to_string()),
    );
    assert_eq!(status, 400, "{missing_reply}");
    let (status, not_listed) = daemon.call(
        "POST",
        "/v1/mobile/projects/mobile/approvals/waitci",
        Some(&token),
        Some(&serde_json::json!({"decision": "approve", "kind": "merge"}).to_string()),
    );
    assert_eq!(status, 404, "{not_listed}");
    assert_eq!(not_listed["error"], "approval not found");

    let (status, stub) = daemon.call(
        "POST",
        "/v1/mobile/projects/mobile/approvals/ask",
        Some(&token),
        Some(&serde_json::json!({"decision": "approve", "kind": "needs_input"}).to_string()),
    );
    assert_eq!(status, 501, "{stub}");
    assert_eq!(stub["status"], "stub");
    assert_eq!(stub["implemented"], false);
    assert_eq!(stub["effect"], "not_applied");
    assert_eq!(stub["card_id"], "ask");
    assert_eq!(stub["decision"], "approve");
    assert_eq!(stub["kind"], "needs_input");
    assert_eq!(
        event_count(dir.path()),
        stored,
        "the stub must not append an event"
    );
    assert_eq!(daemon.desktop_board("mobile"), before);
    assert_eq!(card_ids(&before, "needs_you"), vec!["ask".to_owned()]);
}

/// Given a revoked device, When the mobile board is requested, Then it is unauthorized.
#[test]
fn given_a_revoked_device_when_the_mobile_board_is_requested_then_it_is_unauthorized() {
    let dir = TempDir::new("revoke");
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    let (status, minted) = daemon.mint("http://127.0.0.1:7341", None);
    assert_eq!(status, 201, "{minted}");
    let (status, redeemed) = daemon.redeem(minted["code"].as_str().unwrap(), "phone");
    assert_eq!(status, 201, "{redeemed}");
    let token = redeemed["token"].as_str().unwrap().to_owned();
    let device_id = redeemed["device_id"].as_str().unwrap();
    let (status, board) = daemon.call("GET", "/v1/mobile/projects/empty/board", Some(&token), None);
    assert_eq!(status, 200, "{board}");

    let (status, _) = daemon.call(
        "DELETE",
        &format!("/v1/mobile/devices/{device_id}"),
        Some(OPERATOR),
        None,
    );
    assert_eq!(status, 204);
    let (status, after) = daemon.call("GET", "/v1/mobile/projects/empty/board", Some(&token), None);
    assert_eq!(status, 401, "{after}");
    assert_eq!(after["error"], "unauthorized");
    let (status, listed) = daemon.call("GET", "/v1/mobile/devices", Some(OPERATOR), None);
    assert_eq!(status, 200, "{listed}");
    assert_eq!(listed["devices"][0]["revoked"], true);
}

/// Given the daemon restarts, When a code minted before the restart is redeemed, Then the device token works.
#[test]
fn given_the_daemon_restarts_when_a_code_minted_before_the_restart_is_redeemed_then_the_device_token_works(
) {
    let dir = TempDir::new("restart");
    let code = {
        let mut daemon = Daemon::spawn(dir.path());
        daemon.ready();
        let (status, minted) = daemon.mint("http://127.0.0.1:7341", None);
        assert_eq!(status, 201, "{minted}");
        let code = minted["code"].as_str().unwrap().to_owned();
        daemon.sigkill();
        code
    };
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    let (status, redeemed) = daemon.redeem(&code, "phone");
    assert_eq!(status, 201, "{redeemed}");
    let token = redeemed["token"].as_str().unwrap();
    let (status, board) = daemon.call("GET", "/v1/mobile/projects/empty/board", Some(token), None);
    assert_eq!(status, 200, "{board}");
    assert_eq!(board["surface"], "mobile");
    assert_eq!(board["lanes"].as_array().map(Vec::len), Some(12));
}

struct Daemon {
    data_dir: PathBuf,
    port: u16,
    child: Option<Child>,
    stdout: Option<JoinHandle<String>>,
    stderr: Option<JoinHandle<String>>,
}

impl Daemon {
    fn spawn(data_dir: &Path) -> Self {
        let mut daemon = Self {
            data_dir: data_dir.to_path_buf(),
            port: 0,
            child: None,
            stdout: None,
            stderr: None,
        };
        daemon.launch();
        daemon
    }

    /// Bind an ephemeral port and start `jarvisd`. Parallel tests can take the
    /// port between the probe and this bind; [`Self::ready`] starts again when
    /// that happens.
    fn launch(&mut self) {
        let port = free_port();
        let port_arg = port.to_string();
        let mut child = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
            .args(["--port", &port_arg, "--data-dir"])
            .arg(&self.data_dir)
            .env("JARVIS_ORG_TOKENS", "desk=amaris")
            .current_dir(&self.data_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn jarvisd");
        self.stdout = Some(pipe_to_string(child.stdout.take().expect("stdout")));
        self.stderr = Some(pipe_to_string(child.stderr.take().expect("stderr")));
        self.child = Some(child);
        self.port = port;
    }

    fn ready(&mut self) {
        let mut last = String::from("not tried");
        for attempt in 1..=8 {
            let start = Instant::now();
            let mut retry = false;
            while start.elapsed() < Duration::from_secs(8) {
                if self.try_wait().is_some() {
                    let (stdout, stderr) = self.output();
                    if stderr.contains("in use") && attempt < 8 {
                        self.launch();
                        retry = true;
                        last = stderr;
                        break;
                    }
                    panic!("jarvisd exited before health\nstdout:\n{stdout}\nstderr:\n{stderr}");
                }
                match http(self.port, "GET", "/v1/health", None, None) {
                    Ok((200, _, _)) => return,
                    Ok((status, _, body)) => last = format!("{status} {body}"),
                    Err(err) => last = err,
                }
                thread::sleep(Duration::from_millis(20));
            }
            if retry {
                continue;
            }
            break;
        }
        self.kill_and_reap();
        let (stdout, stderr) = self.output();
        panic!("GET /v1/health failed ({last})\nstdout:\n{stdout}\nstderr:\n{stderr}");
    }

    fn mint(&mut self, host: &str, ttl_ms: Option<u64>) -> (u16, Value) {
        let mut body = serde_json::json!({"org_id": "amaris", "host": host});
        if let Some(ttl_ms) = ttl_ms {
            body["ttl_ms"] = serde_json::json!(ttl_ms);
        }
        self.call(
            "POST",
            "/v1/mobile/pairings",
            Some(OPERATOR),
            Some(&body.to_string()),
        )
    }

    fn redeem(&mut self, code: &str, label: &str) -> (u16, Value) {
        let path = format!("/v1/mobile/pairings/{code}/redeem");
        let body = serde_json::json!({"label": label}).to_string();
        self.call("POST", &path, None, Some(&body))
    }

    fn pair(&mut self, label: &str) -> String {
        let (status, minted) = self.mint("http://127.0.0.1:7341", None);
        assert_eq!(status, 201, "{minted}");
        let (status, redeemed) = self.redeem(minted["code"].as_str().unwrap(), label);
        assert_eq!(status, 201, "{redeemed}");
        redeemed["token"].as_str().expect("token").to_owned()
    }

    fn import(&mut self, project_id: &str, body: &str) -> Value {
        let path = format!("/v1/projects/{project_id}/import");
        let (status, parsed) = self.call("POST", &path, None, Some(body));
        assert_eq!(status, 200, "{parsed}");
        parsed
    }

    fn desktop_board(&mut self, project_id: &str) -> Value {
        let path = format!("/v1/projects/{project_id}/board");
        let (status, board) = self.call("GET", &path, None, None);
        assert_eq!(status, 200, "{board}");
        board
    }

    fn call(
        &mut self,
        method: &str,
        path: &str,
        bearer: Option<&str>,
        body: Option<&str>,
    ) -> (u16, Value) {
        let (status, headers, raw) =
            http(self.port, method, path, bearer, body).unwrap_or_else(|err| {
                self.kill_and_reap();
                let (stdout, stderr) = self.output();
                panic!("{method} {path} failed ({err})\nstdout:\n{stdout}\nstderr:\n{stderr}");
            });
        if raw.is_empty() {
            return (status, Value::Null);
        }
        let parsed = serde_json::from_str(&raw).unwrap_or_else(|err| {
            panic!("json ({err}) status {status} headers:\n{headers}\nbody:\n{raw}")
        });
        (status, parsed)
    }

    fn sigkill(&mut self) {
        let child = self.child.as_mut().expect("child");
        let pid = child.id();
        let status = Command::new("/bin/kill")
            .args(["-9", &pid.to_string()])
            .status()
            .expect("run /bin/kill -9");
        assert!(status.success(), "/bin/kill -9 failed: {status}");
        let exit = child.wait().expect("wait after SIGKILL");
        assert_eq!(
            exit.signal(),
            Some(9),
            "child was not killed with SIGKILL: {exit}"
        );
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

    fn try_wait(&mut self) -> Option<std::process::ExitStatus> {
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
                Ok(Some(_)) => {}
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

fn http(
    port: u16,
    method: &str,
    path: &str,
    bearer: Option<&str>,
    body: Option<&str>,
) -> Result<(u16, String, String), String> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream =
        TcpStream::connect_timeout(&addr, Duration::from_secs(2)).map_err(|err| err.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|err| err.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(2)))
        .map_err(|err| err.to_string())?;
    let mut head = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nAccept: application/json\r\n"
    );
    if let Some(token) = bearer {
        head.push_str(&format!("Authorization: Bearer {token}\r\n"));
    }
    if let Some(body) = body {
        head.push_str("Content-Type: application/json\r\n");
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    head.push_str("\r\n");
    stream
        .write_all(head.as_bytes())
        .map_err(|err| err.to_string())?;
    if let Some(body) = body {
        stream
            .write_all(body.as_bytes())
            .map_err(|err| err.to_string())?;
    }
    let mut raw = Vec::new();
    let mut chunk = [0_u8; 8192];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => raw.extend_from_slice(&chunk[..n]),
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                if raw.is_empty() {
                    return Err(err.to_string());
                }
                break;
            }
            Err(err) => return Err(err.to_string()),
        }
        if response_complete(&raw) {
            break;
        }
    }
    parse_http(&raw)
}

fn response_complete(raw: &[u8]) -> bool {
    let Some(header_end) = find_subsequence(raw, b"\r\n\r\n") else {
        return false;
    };
    let head = String::from_utf8_lossy(&raw[..header_end]);
    let Some(len) = content_length(&head) else {
        return false;
    };
    raw.len() >= header_end + 4 + len
}

fn parse_http(raw: &[u8]) -> Result<(u16, String, String), String> {
    let text = String::from_utf8(raw.to_vec()).map_err(|err| err.to_string())?;
    let (head, rest) = text
        .split_once("\r\n\r\n")
        .ok_or_else(|| format!("incomplete HTTP response: {text:?}"))?;
    let status_line = head.lines().next().ok_or("missing status line")?;
    let code = status_line
        .split_whitespace()
        .nth(1)
        .ok_or("missing status code")?
        .parse::<u16>()
        .map_err(|err| err.to_string())?;
    let body = if let Some(len) = content_length(head) {
        let bytes = rest.as_bytes();
        if bytes.len() < len {
            return Err(format!("short body: have {} want {len}", bytes.len()));
        }
        String::from_utf8(bytes[..len].to_vec()).map_err(|err| err.to_string())?
    } else {
        rest.to_owned()
    };
    Ok((code, head.to_owned(), body))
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

fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn pipe_to_string(mut pipe: impl Read + Send + 'static) -> JoinHandle<String> {
    thread::spawn(move || {
        let mut buf = String::new();
        let _ = pipe.read_to_string(&mut buf);
        buf
    })
}

fn free_port() -> u16 {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind ephemeral port");
    listener.local_addr().expect("ephemeral addr").port()
}

fn event_count(dir: &Path) -> u64 {
    let db = dir.join("events.sqlite");
    let output = Command::new("python3")
        .arg("-c")
        .arg(
            "import sqlite3,sys; c=sqlite3.connect(sys.argv[1], timeout=5); print(c.execute('select count(*) from events').fetchone()[0])",
        )
        .arg(&db)
        .output()
        .expect("python sqlite");
    assert!(
        output.status.success(),
        "sqlite count failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse()
        .expect("event count")
}

fn needs_you(project: &str, card: &str) -> String {
    [
        line(1, project, "amaris", card, r#"{"type":"idea_captured","title":"Ask"}"#),
        line(
            2,
            project,
            "amaris",
            card,
            r#"{"type":"spec_approved","spec_ref":"specs/ask.md","size":"s"}"#,
        ),
        line(3, project, "amaris", card, r#"{"type":"task_ready"}"#),
        line(
            4,
            project,
            "amaris",
            card,
            r#"{"type":"agent_started","family":"anthropic","workspace":{"kind":"worktree","path":"/tmp/ask"},"branch":"jarvis/ask"}"#,
        ),
        line(
            5,
            project,
            "amaris",
            card,
            r#"{"type":"agent_needs_input","reason":"permission: deploy"}"#,
        ),
    ]
    .join("\n")
}

fn ready_to_merge(project: &str, card: &str, ci: bool) -> String {
    let mut lines = vec![
        line(
            1,
            project,
            "amaris",
            card,
            &format!(r#"{{"type":"idea_captured","title":"{card}"}}"#),
        ),
        line(
            2,
            project,
            "amaris",
            card,
            r#"{"type":"spec_approved","spec_ref":"specs/ship.md","size":"m"}"#,
        ),
        line(3, project, "amaris", card, r#"{"type":"task_ready"}"#),
        line(
            4,
            project,
            "amaris",
            card,
            r#"{"type":"agent_started","family":"anthropic","workspace":{"kind":"worktree","path":"/tmp/ship"},"branch":"jarvis/ship"}"#,
        ),
        line(5, project, "amaris", card, r#"{"type":"agent_finished"}"#),
        line(
            6,
            project,
            "amaris",
            card,
            r#"{"type":"review_verdict","family":"open_ai","passed":true,"head_sha":"abc"}"#,
        ),
        line(
            7,
            project,
            "amaris",
            card,
            r#"{"type":"qa_result","passed":true,"evidence":"qa/ship"}"#,
        ),
    ];
    if ci {
        lines.push(line(
            8,
            project,
            "amaris",
            card,
            r#"{"type":"ci_result","passed":true}"#,
        ));
    }
    lines.join("\n")
}

fn line(seq: u64, project: &str, org: &str, card: &str, kind: &str) -> String {
    format!(
        r#"{{"id":"{project}-{card}-{seq}","seq":{seq},"ts_ms":{seq},"org_id":"{org}","project_id":"{project}","card_id":"{card}","kind":{kind}}}"#
    )
}

fn card_ids(board: &Value, lane: &str) -> Vec<String> {
    board["lanes"]
        .as_array()
        .expect("lanes")
        .iter()
        .find(|item| item["lane"] == lane)
        .and_then(|item| item["cards"].as_array())
        .map(|cards| {
            cards
                .iter()
                .filter_map(|card| card["id"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn mint_body(org: &str, host: &str, ttl_ms: Option<u64>) -> String {
    let mut body = serde_json::json!({"org_id": org, "host": host});
    if let Some(ttl_ms) = ttl_ms {
        body["ttl_ms"] = serde_json::json!(ttl_ms);
    }
    body.to_string()
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "jarvis-mobile-{label}-{}-{n}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap_or_else(|err| panic!("create {}: {err}", path.display()));
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
