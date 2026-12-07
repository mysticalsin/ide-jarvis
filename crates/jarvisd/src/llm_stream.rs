//! Upstream token-stream parsing for the four provider wire protocols.
//!
//! `llm.rs` reads the provider response line by line from `curl -N` and feeds every
//! line into a [`StreamParser`]. The parser is pure (no I/O), so the unit tests at the
//! bottom of this file replay wire fixtures for each protocol and compare the
//! reassembled text and the reported usage byte for byte.
//!
//! - OpenAI-compatible: SSE `data: {chat.completion.chunk}` lines, `data: [DONE]`,
//!   usage on the final chunk when `stream_options.include_usage` is honoured.
//! - Anthropic Messages: SSE `message_start` / `content_block_delta` / `message_delta`.
//! - Gemini: `streamGenerateContent?alt=sse`, each `data:` is a partial
//!   `GenerateContentResponse` with `usageMetadata`.
//! - Ollama: NDJSON objects from `/api/chat` with `"stream": true`, final `done: true`
//!   object carries `prompt_eval_count` / `eval_count`.
//!
//! Usage and cost are only ever taken from what the provider reports. Nothing here
//! estimates tokens.

use jarvis_gateway::Redaction;
use serde_json::Value;

use crate::llm::LlmProtocol;

/// Cap on non-SSE body bytes kept for the plain-JSON fallback and error extraction.
const MAX_RAW_BODY: usize = 1 << 20;

/// Usage exactly as reported by the provider stream. `None` means "not reported".
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct StreamUsage {
    pub(crate) tokens_in: Option<u64>,
    pub(crate) tokens_out: Option<u64>,
    pub(crate) cost_usd: Option<f64>,
}

/// Incremental parser for one streamed completion.
pub(crate) struct StreamParser {
    protocol: LlmProtocol,
    data_lines: Vec<String>,
    text: String,
    usage: StreamUsage,
    events: usize,
    done: bool,
    error: Option<String>,
    raw_body: String,
}

impl StreamParser {
    pub(crate) fn new(protocol: LlmProtocol) -> Self {
        Self {
            protocol,
            data_lines: Vec::new(),
            text: String::new(),
            usage: StreamUsage::default(),
            events: 0,
            done: false,
            error: None,
            raw_body: String::new(),
        }
    }

    /// Feed one response line (with or without its trailing `\n` / `\r\n`).
    /// Returns the text delta this line completed, if any.
    pub(crate) fn feed_line(&mut self, raw: &str) -> Option<String> {
        let line = raw.strip_suffix('\n').unwrap_or(raw);
        let line = line.strip_suffix('\r').unwrap_or(line);
        if self.protocol == LlmProtocol::Ollama {
            if line.trim().is_empty() {
                return None;
            }
            return match serde_json::from_str::<Value>(line) {
                Ok(value) => self.dispatch(&value),
                Err(_) => {
                    self.push_raw(line);
                    None
                }
            };
        }
        if line.is_empty() {
            return self.flush_event();
        }
        if let Some(rest) = line.strip_prefix("data:") {
            self.data_lines
                .push(rest.strip_prefix(' ').unwrap_or(rest).to_owned());
            return None;
        }
        if line.starts_with(':')
            || line.starts_with("event:")
            || line.starts_with("id:")
            || line.starts_with("retry:")
        {
            return None;
        }
        self.push_raw(line);
        None
    }

    /// Flush a trailing SSE event that was not terminated by a blank line.
    pub(crate) fn finish(&mut self) -> Option<String> {
        self.flush_event()
    }

    #[cfg(test)]
    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    pub(crate) fn usage(&self) -> &StreamUsage {
        &self.usage
    }

    /// Number of protocol events parsed (SSE `data:` JSON objects or NDJSON objects).
    pub(crate) fn events(&self) -> usize {
        self.events
    }

    pub(crate) fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Body lines that were not part of the stream framing (plain JSON replies, errors).
    pub(crate) fn raw_body(&self) -> &str {
        &self.raw_body
    }

    fn push_raw(&mut self, line: &str) {
        if self.raw_body.len() + line.len() < MAX_RAW_BODY {
            if !self.raw_body.is_empty() {
                self.raw_body.push('\n');
            }
            self.raw_body.push_str(line);
        }
    }

    fn flush_event(&mut self) -> Option<String> {
        if self.data_lines.is_empty() {
            return None;
        }
        let data = self.data_lines.join("\n");
        self.data_lines.clear();
        if data.trim() == "[DONE]" {
            self.done = true;
            return None;
        }
        match serde_json::from_str::<Value>(&data) {
            Ok(value) => self.dispatch(&value),
            Err(_) => None,
        }
    }

    fn dispatch(&mut self, value: &Value) -> Option<String> {
        self.events += 1;
        if let Some(message) = error_message(value) {
            self.error = Some(message);
            return None;
        }
        let delta = match self.protocol {
            LlmProtocol::OpenaiCompatible => {
                if let Some(usage) = value.get("usage").filter(|u| u.is_object()) {
                    if let Some(n) = usage.get("prompt_tokens").and_then(Value::as_u64) {
                        self.usage.tokens_in = Some(n);
                    }
                    if let Some(n) = usage.get("completion_tokens").and_then(Value::as_u64) {
                        self.usage.tokens_out = Some(n);
                    }
                    if let Some(c) = usage.get("cost").and_then(Value::as_f64) {
                        self.usage.cost_usd = Some(c);
                    }
                }
                value
                    .pointer("/choices/0/delta/content")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            }
            LlmProtocol::Anthropic => match value.get("type").and_then(Value::as_str) {
                Some("message_start") => {
                    if let Some(n) = value
                        .pointer("/message/usage/input_tokens")
                        .and_then(Value::as_u64)
                    {
                        self.usage.tokens_in = Some(n);
                    }
                    if let Some(n) = value
                        .pointer("/message/usage/output_tokens")
                        .and_then(Value::as_u64)
                    {
                        self.usage.tokens_out = Some(n);
                    }
                    None
                }
                Some("content_block_delta") => {
                    if value.pointer("/delta/type").and_then(Value::as_str) == Some("text_delta") {
                        value
                            .pointer("/delta/text")
                            .and_then(Value::as_str)
                            .map(str::to_owned)
                    } else {
                        None
                    }
                }
                Some("message_delta") => {
                    if let Some(n) = value
                        .pointer("/usage/output_tokens")
                        .and_then(Value::as_u64)
                    {
                        self.usage.tokens_out = Some(n);
                    }
                    if let Some(n) = value.pointer("/usage/input_tokens").and_then(Value::as_u64) {
                        self.usage.tokens_in = Some(n);
                    }
                    None
                }
                Some("message_stop") => {
                    self.done = true;
                    None
                }
                _ => None,
            },
            LlmProtocol::GoogleGemini => {
                if let Some(meta) = value.get("usageMetadata") {
                    if let Some(n) = meta.get("promptTokenCount").and_then(Value::as_u64) {
                        self.usage.tokens_in = Some(n);
                    }
                    if let Some(n) = meta.get("candidatesTokenCount").and_then(Value::as_u64) {
                        self.usage.tokens_out = Some(n);
                    }
                }
                value
                    .pointer("/candidates/0/content/parts")
                    .and_then(Value::as_array)
                    .map(|parts| {
                        parts
                            .iter()
                            .filter(|p| !p.get("thought").and_then(Value::as_bool).unwrap_or(false))
                            .filter_map(|p| p.get("text").and_then(Value::as_str))
                            .collect::<String>()
                    })
            }
            LlmProtocol::Ollama => {
                if value.get("done").and_then(Value::as_bool) == Some(true) {
                    self.done = true;
                    if let Some(n) = value.get("prompt_eval_count").and_then(Value::as_u64) {
                        self.usage.tokens_in = Some(n);
                    }
                    if let Some(n) = value.get("eval_count").and_then(Value::as_u64) {
                        self.usage.tokens_out = Some(n);
                    }
                }
                value
                    .pointer("/message/content")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            }
        };
        let delta = delta.filter(|d| !d.is_empty())?;
        self.text.push_str(&delta);
        Some(delta)
    }
}

fn error_message(value: &Value) -> Option<String> {
    let err = value.get("error")?;
    if err.is_null() {
        return None;
    }
    if let Some(s) = err.as_str() {
        return Some(s.to_owned());
    }
    err.get("message")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| Some(err.to_string()))
}

/// Restores `[[jv:class:n]]` privacy placeholders in streamed text without ever
/// emitting half a placeholder: a trailing `[[jv:...` fragment is held back until
/// the closing `]]` arrives (or the stream ends).
pub(crate) struct DeltaRestorer {
    redactions: Vec<Redaction>,
    pending: String,
    active: bool,
}

/// Longest placeholder we hold back for (`[[jv:client:4294967295]]` is 24 bytes).
const MAX_PLACEHOLDER_HOLD: usize = 48;

impl DeltaRestorer {
    pub(crate) fn new(redactions: Vec<Redaction>) -> Self {
        let active = redactions.iter().any(|r| r.replacement_count() > 0);
        Self {
            redactions,
            pending: String::new(),
            active,
        }
    }

    pub(crate) fn restore_all(&self, text: &str) -> String {
        let mut out = text.to_owned();
        for r in &self.redactions {
            out = r.restore(&out);
        }
        out
    }

    pub(crate) fn push(&mut self, delta: &str) -> String {
        if !self.active {
            return delta.to_owned();
        }
        self.pending.push_str(delta);
        let cut = safe_cut(&self.pending);
        let ready: String = self.pending[..cut].to_owned();
        self.pending.drain(..cut);
        self.restore_all(&ready)
    }

    pub(crate) fn finish(&mut self) -> String {
        let rest = std::mem::take(&mut self.pending);
        if rest.is_empty() {
            return rest;
        }
        self.restore_all(&rest)
    }
}

fn safe_cut(pending: &str) -> usize {
    let len = pending.len();
    if let Some(start) = pending.rfind("[[") {
        if !pending[start..].contains("]]") && len - start <= MAX_PLACEHOLDER_HOLD {
            return start;
        }
    }
    if pending.ends_with('[') {
        return len - 1;
    }
    len
}

const TOOL_OPEN: &str = "<tool_call>";
const TOOL_CLOSE: &str = "</tool_call>";

/// Hides `<tool_call>…</tool_call>` blocks from live agent deltas while passing
/// prose through as soon as it can no longer be the start of a tag.
#[derive(Default)]
pub(crate) struct ToolCallFilter {
    buf: String,
    in_call: bool,
}

impl ToolCallFilter {
    pub(crate) fn push(&mut self, delta: &str) -> String {
        self.buf.push_str(delta);
        let mut out = String::new();
        loop {
            if self.in_call {
                if let Some(end) = self.buf.find(TOOL_CLOSE) {
                    self.buf.drain(..end + TOOL_CLOSE.len());
                    self.in_call = false;
                    continue;
                }
                let keep = partial_suffix(&self.buf, TOOL_CLOSE);
                let cut = self.buf.len() - keep;
                self.buf.drain(..cut);
                break;
            }
            if let Some(start) = self.buf.find(TOOL_OPEN) {
                out.push_str(&self.buf[..start]);
                self.buf.drain(..start + TOOL_OPEN.len());
                self.in_call = true;
                continue;
            }
            let keep = partial_suffix(&self.buf, TOOL_OPEN);
            let cut = self.buf.len() - keep;
            out.push_str(&self.buf[..cut]);
            self.buf.drain(..cut);
            break;
        }
        out
    }

    pub(crate) fn finish(&mut self) -> String {
        if self.in_call {
            self.buf.clear();
            return String::new();
        }
        std::mem::take(&mut self.buf)
    }
}

/// Length of the longest suffix of `buf` that is a proper prefix of `tag`.
fn partial_suffix(buf: &str, tag: &str) -> usize {
    let max = buf.len().min(tag.len() - 1);
    (1..=max)
        .rev()
        .find(|&k| buf.is_char_boundary(buf.len() - k) && tag.starts_with(&buf[buf.len() - k..]))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jarvis_gateway::redact;

    /// Feed a fixture line by line exactly as `curl -N` delivers it.
    fn replay(protocol: LlmProtocol, fixture: &str) -> (StreamParser, Vec<String>) {
        let mut parser = StreamParser::new(protocol);
        let mut deltas = Vec::new();
        for line in fixture.split_inclusive('\n') {
            if let Some(d) = parser.feed_line(line) {
                deltas.push(d);
            }
        }
        if let Some(d) = parser.finish() {
            deltas.push(d);
        }
        (parser, deltas)
    }

    const OPENAI_FIXTURE: &str = include_str!("../tests/fixtures/stream/openai_chat.sse");
    const ANTHROPIC_FIXTURE: &str = include_str!("../tests/fixtures/stream/anthropic_messages.sse");
    const GEMINI_FIXTURE: &str = include_str!("../tests/fixtures/stream/gemini_stream.sse");
    const OLLAMA_FIXTURE: &str = include_str!("../tests/fixtures/stream/ollama_chat.ndjson");

    #[test]
    fn openai_compatible_sse_fixture_reassembles_text_and_usage_byte_for_byte() {
        let (parser, deltas) = replay(LlmProtocol::OpenaiCompatible, OPENAI_FIXTURE);
        assert_eq!(deltas, vec!["Hello", ", wor", "ld!\n", "`ok` \u{2713}"]);
        assert_eq!(parser.text(), "Hello, world!\n`ok` \u{2713}");
        assert_eq!(
            parser.usage(),
            &StreamUsage {
                tokens_in: Some(12),
                tokens_out: Some(7),
                cost_usd: Some(0.000_042),
            }
        );
        assert!(parser.done);
        assert_eq!(parser.error(), None);
        assert_eq!(parser.raw_body(), "");
    }

    #[test]
    fn anthropic_sse_fixture_reassembles_text_and_usage_byte_for_byte() {
        let (parser, deltas) = replay(LlmProtocol::Anthropic, ANTHROPIC_FIXTURE);
        assert_eq!(deltas, vec!["Hi", " there", "\n\nDone."]);
        assert_eq!(parser.text(), "Hi there\n\nDone.");
        assert_eq!(parser.usage().tokens_in, Some(25));
        assert_eq!(parser.usage().tokens_out, Some(9));
        assert_eq!(parser.usage().cost_usd, None);
        assert!(parser.done);
    }

    #[test]
    fn gemini_sse_fixture_reassembles_text_and_usage_byte_for_byte() {
        let (parser, deltas) = replay(LlmProtocol::GoogleGemini, GEMINI_FIXTURE);
        assert_eq!(deltas, vec!["Gem", "ini says", " hi."]);
        assert_eq!(parser.text(), "Gemini says hi.");
        assert_eq!(parser.usage().tokens_in, Some(8));
        assert_eq!(parser.usage().tokens_out, Some(5));
        assert_eq!(parser.usage().cost_usd, None);
    }

    #[test]
    fn ollama_ndjson_fixture_reassembles_text_and_usage_byte_for_byte() {
        let (parser, deltas) = replay(LlmProtocol::Ollama, OLLAMA_FIXTURE);
        assert_eq!(deltas, vec!["The", " sky", " is blue."]);
        assert_eq!(parser.text(), "The sky is blue.");
        assert_eq!(parser.usage().tokens_in, Some(26));
        assert_eq!(parser.usage().tokens_out, Some(4));
        assert!(parser.done);
    }

    #[test]
    fn sse_event_split_across_lines_and_crlf_is_reassembled() {
        let wire = "data: {\"choices\":[{\"delta\":\r\ndata: {\"content\":\"A\"}}]}\r\n\r\ndata: [DONE]\r\n\r\n";
        let (parser, deltas) = replay(LlmProtocol::OpenaiCompatible, wire);
        assert_eq!(deltas, vec!["A"]);
        assert!(parser.done);
    }

    #[test]
    fn plain_json_reply_is_kept_as_raw_body_for_non_stream_fallback() {
        let wire = "{\"choices\":[{\"message\":{\"content\":\"whole\"}}]}";
        let (parser, deltas) = replay(LlmProtocol::OpenaiCompatible, wire);
        assert!(deltas.is_empty());
        assert_eq!(parser.events(), 0);
        assert_eq!(parser.raw_body(), wire);
    }

    #[test]
    fn stream_error_event_is_reported_not_emitted() {
        let wire = "event: error\ndata: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"Overloaded\"}}\n\n";
        let (parser, deltas) = replay(LlmProtocol::Anthropic, wire);
        assert!(deltas.is_empty());
        assert_eq!(parser.error(), Some("Overloaded"));
    }

    #[test]
    fn restorer_never_emits_half_a_placeholder() {
        let r = redact("key sk-abcdefghijklmnop here", &[], true);
        assert_eq!(r.replacement_count(), 1);
        let token = r.outbound.split_whitespace().nth(1).unwrap().to_owned();
        assert!(token.starts_with("[[jv:"));
        let mut restorer = DeltaRestorer::new(vec![r]);
        let (a, b) = token.split_at(6);
        let mut out = String::new();
        out.push_str(&restorer.push("use "));
        let held = restorer.push(a);
        assert_eq!(held, "", "partial placeholder must be held back");
        out.push_str(&held);
        out.push_str(&restorer.push(b));
        out.push_str(&restorer.push(" now"));
        out.push_str(&restorer.finish());
        assert_eq!(out, "use sk-abcdefghijklmnop now");
    }

    #[test]
    fn restorer_passes_through_when_nothing_was_redacted() {
        let mut restorer = DeltaRestorer::new(vec![redact("plain", &[], true)]);
        assert_eq!(restorer.push("a [[b"), "a [[b");
    }

    #[test]
    fn tool_call_filter_hides_tags_split_across_deltas() {
        let mut f = ToolCallFilter::default();
        let mut out = String::new();
        for d in [
            "Looking",
            " now.<tool",
            "_call>{\"name\":\"read_file\"}</tool_",
            "call>\nDone <",
            "b>",
        ] {
            out.push_str(&f.push(d));
        }
        out.push_str(&f.finish());
        assert_eq!(out, "Looking now.\nDone <b>");
    }
}
