//! Acceptance tests for structured operational logs.
//!
//! Each test name is the criterion. Secrets in this file are fake fixtures
//! (short, labeled FAKE). They are not credentials.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Write};

use jarvis_log::{render_line, Level, Logger, REDACTED};
use serde_json::Value;

const TS_MS: i64 = 1_735_000_000_000;
const FAKE_API_KEY: &str = "sk-test-FAKEKEY000000000000";
const FAKE_GITHUB: &str = "ghp_FAKEGITHUBTOKENVALUE000000";
const FAKE_GITHUB_PAT: &str = "github_pat_FAKEPATVALUE000000000";
const FAKE_AWS_ACCESS_KEY_ID: &str = "AKIAIOSFODNN7EXAMPLE";
const FAKE_BEARER: &str = "fakebearer.token.value";
const FAKE_PASSWORD: &str = "hunter2-fake-password";
const FAKE_PEM_BODY: &str = "FAKEKEYMATERIALNOTREAL";
const FAKE_JWT: &str = "eyJhbGciOiJub25lIn0.eyJzdWIiOiJ0ZXN0In0.signaturefake";
const FAKE_SLACK: &str = "xoxb-FAKE-SLACK-TOKEN";
const FAKE_XAI: &str = "xai-FAKEXAITOKEN0000";

fn clock() -> i64 {
    TS_MS
}

fn line(message: &str, fields: &BTreeMap<String, Value>) -> String {
    render_line(Level::Error, TS_MS, "jarvis.test", message, fields)
}

fn parsed(message: &str, fields: &BTreeMap<String, Value>) -> Value {
    serde_json::from_str(&line(message, fields)).expect("log line is json")
}

fn assert_absent(haystack: &str, secret: &str) {
    assert!(
        !haystack.contains(secret),
        "secret leaked into the structured log"
    );
}

struct Mem {
    bytes: Vec<u8>,
}

impl Write for Mem {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.bytes.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A structured line is one JSON object with ts_ms, level, target, message, and fields.
#[test]
fn structured_line_is_one_json_object_with_ts_ms_level_target_message_and_fields() {
    let rendered = line("card moved to needs_you", &BTreeMap::new());
    assert!(!rendered.contains('\n'));
    let value = serde_json::from_str::<Value>(&rendered).expect("one json object");
    let keys: BTreeSet<_> = value.as_object().expect("object").keys().cloned().collect();
    assert_eq!(
        keys,
        BTreeSet::from([
            "fields".to_owned(),
            "level".to_owned(),
            "message".to_owned(),
            "target".to_owned(),
            "ts_ms".to_owned(),
        ])
    );
    assert_eq!(value["ts_ms"], TS_MS);
    assert_eq!(value["level"], "error");
    assert_eq!(value["target"], "jarvis.test");
    assert_eq!(value["message"], "card moved to needs_you");
    assert_eq!(value["fields"], serde_json::json!({}));
    assert!(value.get("kind").is_none());
}

/// Given text with no secret, When the line is rendered, Then the message is unchanged.
#[test]
fn text_with_no_secret_is_unchanged() {
    let message = "the session token is missing; card c1 stayed in working";
    let value = parsed(message, &BTreeMap::new());
    assert_eq!(value["message"], message);
    assert!(!value["message"].as_str().unwrap().contains(REDACTED));
}

/// Given an api_key assignment, When the line is written, Then the sink omits the key.
#[test]
fn api_key_assignment_is_redacted_before_the_line_is_written() {
    let message = format!("provider failed api_key={FAKE_API_KEY} after start");
    let logger = Logger::new(Mem { bytes: Vec::new() }, clock);
    logger
        .log(Level::Error, "jarvis.provider", &message, &BTreeMap::new())
        .expect("write");
    logger.with_sink(|sink| {
        let written = String::from_utf8(sink.bytes.clone()).expect("utf-8");
        assert_eq!(written.lines().count(), 1);
        assert!(written.contains(REDACTED));
        assert_absent(&written, FAKE_API_KEY);
        assert!(written.contains("after start"));
    });
}

/// Given a bearer authorization value, When the line is written, Then the token is absent.
#[test]
fn bearer_authorization_value_is_redacted_before_the_line_is_written() {
    let message = format!("upstream said Authorization: Bearer {FAKE_BEARER}");
    let rendered = line(&message, &BTreeMap::new());
    assert!(rendered.contains(REDACTED));
    assert_absent(&rendered, FAKE_BEARER);
    assert!(rendered.contains("upstream said"));
}

/// Given a field named password, When the line is written, Then the value is [REDACTED].
#[test]
fn password_field_value_is_redacted_and_absent_from_the_sink() {
    let mut fields = BTreeMap::new();
    fields.insert(
        "password".to_owned(),
        Value::String(FAKE_PASSWORD.to_owned()),
    );
    fields.insert("card_id".to_owned(), Value::String("c1".to_owned()));
    let rendered = line("memory stub failed", &fields);
    let value = serde_json::from_str::<Value>(&rendered).expect("json");
    assert_eq!(value["fields"]["password"], REDACTED);
    assert_eq!(value["fields"]["card_id"], "c1");
    assert_absent(&rendered, FAKE_PASSWORD);
}

/// Given a PEM private key, When the line is written, Then the key material is absent.
#[test]
fn pem_private_key_is_redacted_before_the_line_is_written() {
    let message =
        format!("-----BEGIN PRIVATE KEY-----\n{FAKE_PEM_BODY}\n-----END PRIVATE KEY-----");
    let rendered = line(&message, &BTreeMap::new());
    assert!(!rendered.contains('\n'));
    assert!(rendered.contains(REDACTED));
    assert_absent(&rendered, FAKE_PEM_BODY);
    assert!(!rendered.contains("BEGIN PRIVATE KEY"));
}

/// Given a JWT, When the line is written, Then the token is absent.
#[test]
fn jwt_is_redacted_before_the_line_is_written() {
    let message = format!("session header {FAKE_JWT} ok");
    let rendered = line(&message, &BTreeMap::new());
    assert!(rendered.contains(REDACTED));
    assert_absent(&rendered, FAKE_JWT);
    assert!(rendered.contains("session header"));
    assert!(rendered.contains(" ok"));
}

/// Given GitHub, OpenAI-style, AWS, Slack, and xai prefixes, When written, Then each value is absent.
#[test]
fn github_openai_aws_slack_and_xai_token_prefixes_are_redacted() {
    let secrets = [
        FAKE_GITHUB,
        FAKE_GITHUB_PAT,
        FAKE_API_KEY,
        FAKE_AWS_ACCESS_KEY_ID,
        FAKE_SLACK,
        FAKE_XAI,
    ];
    let message = secrets.join(" ");
    let rendered = line(&message, &BTreeMap::new());
    for secret in secrets {
        assert!(rendered.contains(REDACTED));
        assert_absent(&rendered, secret);
    }
}

/// Given a query-string secret, When the line is written, Then the secret is absent and the rest remains.
#[test]
fn query_string_secret_is_redacted() {
    let message = format!("GET https://example.test/callback?api_key={FAKE_API_KEY}&next=1");
    let rendered = line(&message, &BTreeMap::new());
    assert_absent(&rendered, FAKE_API_KEY);
    assert!(rendered.contains("next=1"));
    assert!(rendered.contains("https://example.test/callback"));
}

/// Given several secrets in one message, When the line is written, Then every secret is absent.
#[test]
fn multiple_secrets_in_one_message_are_all_absent_from_the_sink() {
    let message = format!("api_key={FAKE_API_KEY} password={FAKE_PASSWORD} token={FAKE_GITHUB}");
    let mut fields = BTreeMap::new();
    fields.insert(
        "note".to_owned(),
        Value::String(format!("nested {FAKE_JWT}")),
    );
    fields.insert(
        "client_secret".to_owned(),
        Value::String(FAKE_PASSWORD.to_owned()),
    );
    let logger = Logger::new(Cursor::new(Vec::new()), clock);
    logger
        .log(Level::Warn, "jarvis.provider", &message, &fields)
        .expect("write");
    logger.with_sink(|sink| {
        let written = String::from_utf8(sink.get_ref().clone()).expect("utf-8");
        for secret in [FAKE_API_KEY, FAKE_PASSWORD, FAKE_GITHUB, FAKE_JWT] {
            assert_absent(&written, secret);
        }
        assert!(written.contains(REDACTED));
        let value: Value = serde_json::from_str(written.trim_end()).expect("json");
        assert_eq!(value["level"], "warn");
        assert_eq!(value["fields"]["client_secret"], REDACTED);
        assert!(value["fields"]["note"]
            .as_str()
            .expect("note")
            .contains(REDACTED));
    });
}

/// Given a nested secret field, When the line is rendered, Then the nested value is absent.
#[test]
fn nested_secret_field_is_redacted() {
    let mut fields = BTreeMap::new();
    fields.insert(
        "env".to_owned(),
        serde_json::json!({
            "api_key": FAKE_API_KEY,
            "lane": "working"
        }),
    );
    let rendered = line("provider bridge failed", &fields);
    assert_absent(&rendered, FAKE_API_KEY);
    let value: Value = serde_json::from_str(&rendered).expect("json");
    assert_eq!(value["fields"]["env"]["api_key"], REDACTED);
    assert_eq!(value["fields"]["env"]["lane"], "working");
}

/// Redaction happens before write: the sink bytes never contain the secret.
#[test]
fn redaction_happens_before_write_so_the_sink_never_receives_the_secret() {
    let secret = FAKE_API_KEY;
    let mut seen = Vec::new();
    {
        let logger = Logger::new(Capture { seen: &mut seen }, clock);
        logger
            .log(
                Level::Info,
                "jarvis.memory",
                &format!("open failed token={secret}"),
                &BTreeMap::new(),
            )
            .expect("write");
    }
    let written = String::from_utf8(seen).expect("utf-8");
    assert_absent(&written, secret);
    assert!(written.contains("\"level\":\"info\""));
}

struct Capture<'a> {
    seen: &'a mut Vec<u8>,
}

impl Write for Capture<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.seen.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
