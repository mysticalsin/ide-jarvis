//! Integration tests for universal LLM connections (`/v1/llm/*`).
//!
//! Spins up a real local multi-protocol HTTP mock server implementing all four
//! wire protocols (OpenAI-compatible, Anthropic, Google Gemini, Ollama) and
//! verifies live model discovery, chat completion, secret redaction/restoration,
//! zero plaintext secrets on disk, retired voice model refusal, and deletion.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

struct MockLlmServer {
    port: u16,
    seen: Arc<Mutex<Vec<(String, String, String)>>>,
}

impl MockLlmServer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock llm");
        let port = listener.local_addr().expect("addr").port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let seen_bg = Arc::clone(&seen);
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let seen_req = Arc::clone(&seen_bg);
                thread::spawn(move || handle_mock_http(stream, seen_req));
            }
        });
        Self { port, seen }
    }

    fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }
}

fn handle_mock_http(mut stream: TcpStream, seen: Arc<Mutex<Vec<(String, String, String)>>>) {
    let mut reader = BufReader::new(stream.try_clone().expect("clone"));
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).is_err() || request_line.is_empty() {
        return;
    }
    let parts: Vec<&str> = request_line.split_whitespace().collect();
    if parts.len() < 2 {
        return;
    }
    let method = parts[0].to_owned();
    let path = parts[1].to_owned();
    let mut content_length = 0usize;
    let mut auth_header = String::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).is_err() || line == "\r\n" || line == "\n" || line.is_empty()
        {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            let lower = k.trim().to_ascii_lowercase();
            let val = v.trim().to_owned();
            if lower == "content-length" {
                content_length = val.parse().unwrap_or(0);
            }
            if matches!(
                lower.as_str(),
                "authorization" | "x-api-key" | "x-goog-api-key"
            ) {
                auth_header = format!("{lower}={val}");
            }
        }
    }
    let mut body_bytes = vec![0u8; content_length];
    if content_length > 0 {
        let _ = reader.read_exact(&mut body_bytes);
    }
    let body = String::from_utf8_lossy(&body_bytes).to_string();
    seen.lock().unwrap().push((
        format!("{method} {path}"),
        auth_header.clone(),
        body.clone(),
    ));

    let (status, resp_json) = match (method.as_str(), path.as_str()) {
        ("GET", "/v1/models") if auth_header.starts_with("x-api-key=") => (
            "200 OK",
            json!({
                "data": [
                    { "id": "claude-sonnet-4-6" },
                    { "id": "claude-opus-4-6" }
                ]
            }),
        ),
        ("GET", "/v1/models") => (
            "200 OK",
            json!({
                "data": [
                    { "id": "gpt-5.4" },
                    { "id": "deepseek-chat" }
                ]
            }),
        ),
        ("POST", "/v1/chat/completions") => {
            let parsed: Value = serde_json::from_str(&body).unwrap_or_default();
            let prompt = parsed
                .pointer("/messages/1/content")
                .or_else(|| parsed.pointer("/messages/0/content"))
                .and_then(Value::as_str)
                .unwrap_or("");
            (
                "200 OK",
                json!({
                    "choices": [{
                        "message": { "role": "assistant", "content": format!("openai-ok:{prompt}") }
                    }],
                    "usage": { "prompt_tokens": 12, "completion_tokens": 7 }
                }),
            )
        }
        ("POST", "/v1/messages") => {
            let parsed: Value = serde_json::from_str(&body).unwrap_or_default();
            let prompt = parsed
                .pointer("/messages/0/content")
                .and_then(Value::as_str)
                .unwrap_or("");
            (
                "200 OK",
                json!({
                    "content": [{ "type": "text", "text": format!("anthropic-ok:{prompt}") }],
                    "usage": { "input_tokens": 10, "output_tokens": 5 }
                }),
            )
        }
        ("GET", "/v1beta/models") => (
            "200 OK",
            json!({
                "models": [
                    { "name": "models/gemini-2.5-pro" },
                    { "name": "models/gemini-2.5-flash" },
                    { "name": "models/gemini-live-2.5-flash-native-audio" }
                ]
            }),
        ),
        ("POST", p) if p.starts_with("/v1beta/models/") && p.ends_with(":generateContent") => {
            let parsed: Value = serde_json::from_str(&body).unwrap_or_default();
            let prompt = parsed
                .pointer("/contents/0/parts/0/text")
                .and_then(Value::as_str)
                .unwrap_or("");
            (
                "200 OK",
                json!({
                    "candidates": [{
                        "content": { "parts": [{ "text": format!("gemini-ok:{prompt}") }] }
                    }],
                    "usageMetadata": { "promptTokenCount": 9, "candidatesTokenCount": 4 }
                }),
            )
        }
        ("GET", "/api/tags") => (
            "200 OK",
            json!({
                "models": [
                    { "name": "llama3.3" },
                    { "name": "qwen2.5-coder:32b" }
                ]
            }),
        ),
        ("POST", "/api/chat") => {
            let parsed: Value = serde_json::from_str(&body).unwrap_or_default();
            let prompt = parsed
                .pointer("/messages/0/content")
                .and_then(Value::as_str)
                .unwrap_or("");
            (
                "200 OK",
                json!({
                    "message": { "role": "assistant", "content": format!("ollama-ok:{prompt}") },
                    "prompt_eval_count": 8,
                    "eval_count": 6
                }),
            )
        }
        _ => ("404 Not Found", json!({ "error": "unhandled route" })),
    };
    let raw = serde_json::to_string(&resp_json).unwrap();
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{raw}",
        raw.len()
    );
    let _ = stream.write_all(response.as_bytes());
}

struct Daemon {
    port: u16,
    data_dir: PathBuf,
    child: Child,
}

impl Daemon {
    fn start(tag: &str) -> Self {
        let port = {
            let l = TcpListener::bind("127.0.0.1:0").expect("free port");
            l.local_addr().unwrap().port()
        };
        let data_dir = std::env::temp_dir().join(format!(
            "jarvis-llm-test-{tag}-{}-{port}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&data_dir);
        let child = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
            .args(["--port", &port.to_string(), "--data-dir"])
            .arg(&data_dir)
            .env("TEST_GEMINI_ENV_KEY", "gem-env-secret-123")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn jarvisd");
        let daemon = Self {
            port,
            data_dir,
            child,
        };
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if daemon.http("GET", "/v1/health", None).0 == 200 {
                return daemon;
            }
            thread::sleep(Duration::from_millis(50));
        }
        panic!("jarvisd did not become healthy");
    }

    fn http(&self, method: &str, path: &str, body: Option<&str>) -> (u16, String) {
        let Ok(mut stream) = TcpStream::connect(("127.0.0.1", self.port)) else {
            return (0, String::new());
        };
        let payload = body.unwrap_or("");
        let request = if body.is_some() {
            format!(
                "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                payload.len()
            )
        } else {
            format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
        };
        let _ = stream.write_all(request.as_bytes());
        let mut raw = String::new();
        let _ = stream.read_to_string(&mut raw);
        let Some((head, body)) = raw.split_once("\r\n\r\n") else {
            return (0, raw);
        };
        let status = head
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|code| code.parse().ok())
            .unwrap_or(0);
        (status, body.to_owned())
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.data_dir);
    }
}

#[test]
fn universal_llm_connector_supports_all_four_protocols_redacts_secrets_and_never_persists_keys() {
    let mock = MockLlmServer::start();
    let daemon = Daemon::start("all-four");
    let base = mock.base_url();

    // 1. Connect OpenAI-compatible provider with API key.
    let (code, body) = daemon.http(
        "POST",
        "/v1/llm/providers",
        Some(
            &json!({
                "id": "custom-oai",
                "name": "Custom OpenAI",
                "protocol": "openai_compatible",
                "family": "open_ai",
                "base_url": format!("{base}/v1"),
                "default_model": "gpt-5.4",
                "auth_mode": "keychain",
                "api_key": "sk-oai-supersecret-42",
                "is_default": true
            })
            .to_string(),
        ),
    );
    assert_eq!(code, 200, "{body}");
    assert!(!body.contains("sk-oai-supersecret-42"));

    // 2. Connect Anthropic provider.
    let (code, body) = daemon.http(
        "POST",
        "/v1/llm/providers",
        Some(
            &json!({
                "id": "my-claude",
                "name": "My Claude",
                "protocol": "anthropic",
                "family": "anthropic",
                "base_url": base,
                "default_model": "claude-sonnet-4-6",
                "auth_mode": "keychain",
                "api_key": "sk-ant-supersecret-99"
            })
            .to_string(),
        ),
    );
    assert_eq!(code, 200, "{body}");

    // 3. Connect Google Gemini provider using an environment variable.
    let (code, body) = daemon.http(
        "POST",
        "/v1/llm/providers",
        Some(
            &json!({
                "id": "my-gemini",
                "name": "My Gemini",
                "protocol": "google_gemini",
                "family": "google",
                "base_url": base,
                "default_model": "gemini-2.5-pro",
                "auth_mode": "env_var",
                "api_key_env": "TEST_GEMINI_ENV_KEY"
            })
            .to_string(),
        ),
    );
    assert_eq!(code, 200, "{body}");

    // 4. Connect local Ollama provider with auth_mode=none.
    let (code, body) = daemon.http(
        "POST",
        "/v1/llm/providers",
        Some(
            &json!({
                "id": "local-ollama",
                "name": "Local Ollama",
                "protocol": "ollama",
                "family": "local",
                "base_url": base,
                "default_model": "llama3.3",
                "auth_mode": "none"
            })
            .to_string(),
        ),
    );
    assert_eq!(code, 200, "{body}");

    // Verify raw keys NEVER appear on disk in llm-providers.json.
    let disk = fs::read_to_string(daemon.data_dir.join("llm-providers.json")).expect("disk json");
    assert!(!disk.contains("sk-oai-supersecret-42"));
    assert!(!disk.contains("sk-ant-supersecret-99"));
    assert!(!disk.contains("gem-env-secret-123"));

    // Verify retired voice model is rejected.
    let (code, refused) = daemon.http(
        "POST",
        "/v1/llm/providers",
        Some(
            &json!({
                "id": "bad-voice",
                "name": "Retired",
                "protocol": "google_gemini",
                "base_url": base,
                "default_model": "gemini-live-2.5-flash-native-audio",
                "auth_mode": "none"
            })
            .to_string(),
        ),
    );
    assert_eq!(code, 400, "{refused}");

    // 5. Run live test & model discovery across all 4 providers.
    for (id, expected_model) in [
        ("custom-oai", "deepseek-chat"),
        ("my-claude", "claude-opus-4-6"),
        ("my-gemini", "gemini-2.5-flash"),
        ("local-ollama", "qwen2.5-coder:32b"),
    ] {
        let (code, raw) = daemon.http("POST", &format!("/v1/llm/providers/{id}/test"), None);
        assert_eq!(code, 200, "test {id}: {raw}");
        let parsed: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(parsed["ok"], true);
        let models = parsed["discovered_models"].as_array().unwrap();
        assert!(
            models.iter().any(|m| m.as_str() == Some(expected_model)),
            "expected {expected_model} in {models:?}"
        );
        // Retired Gemini live audio model must be filtered out during discovery too.
        assert!(!models
            .iter()
            .any(|m| m.as_str() == Some("gemini-live-2.5-flash-native-audio")));
    }

    // 6. Execute live chat through ALL 4 protocols, verifying privacy redaction & restoration!
    let (code, raw) = daemon.http(
        "POST",
        "/v1/llm/chat",
        Some(
            &json!({
                "provider_id": "custom-oai",
                "prompt": "Check key sk-proj-secret99999999 please",
                "scrub_secrets": true
            })
            .to_string(),
        ),
    );
    assert_eq!(code, 200, "{raw}");
    let reply: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(reply["scrubbed_secrets"], 1);
    assert_eq!(
        reply["text"],
        "openai-ok:Check key sk-proj-secret99999999 please"
    );
    assert_eq!(reply["usage"]["tokens_in"], 12);
    assert_eq!(reply["usage"]["tokens_out"], 7);
    // Confirm the wire body sent to OpenAI NEVER contained the raw user secret!
    let seen = mock.seen.lock().unwrap();
    let oai_req = seen
        .iter()
        .find(|(req, _, _)| req == "POST /v1/chat/completions")
        .expect("oai call");
    assert!(oai_req.1.contains("Bearer sk-oai-supersecret-42"));
    assert!(!oai_req.2.contains("sk-proj-secret99999999"));
    assert!(oai_req.2.contains("[[jv:secret:1]]"));
    drop(seen);

    for (id, prefix) in [
        ("my-claude", "anthropic-ok:"),
        ("my-gemini", "gemini-ok:"),
        ("local-ollama", "ollama-ok:"),
    ] {
        let (code, raw) = daemon.http(
            "POST",
            "/v1/llm/chat",
            Some(&json!({ "provider_id": id, "prompt": "hello" }).to_string()),
        );
        assert_eq!(code, 200, "chat {id}: {raw}");
        let parsed: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(parsed["text"], format!("{prefix}hello"));
    }

    // 7. Unified model catalog lists models from all 4 providers.
    let (code, raw) = daemon.http("GET", "/v1/llm/models", None);
    assert_eq!(code, 200, "{raw}");
    let catalog: Value = serde_json::from_str(&raw).unwrap();
    let models = catalog["models"].as_array().unwrap();
    assert!(models.iter().any(|m| m["model"] == "deepseek-chat"));
    assert!(models.iter().any(|m| m["model"] == "claude-opus-4-6"));
    assert!(models.iter().any(|m| m["model"] == "gemini-2.5-flash"));
    assert!(models.iter().any(|m| m["model"] == "qwen2.5-coder:32b"));

    // 8. Delete provider cleanly.
    let (code, raw) = daemon.http("DELETE", "/v1/llm/providers/local-ollama", None);
    assert_eq!(code, 200, "{raw}");
    let (code, raw) = daemon.http("GET", "/v1/llm/providers", None);
    assert_eq!(code, 200);
    assert!(!raw.contains("local-ollama"));
}
