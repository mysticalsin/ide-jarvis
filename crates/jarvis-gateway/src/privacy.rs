//! Deterministic privacy hook.
//!
//! Sits on the prompt path, which is why this crate is Rust: the architecture
//! puts the privacy router in Rust because every controlled prompt passes
//! through it. No speed number is claimed here; there is no benchmark in this
//! change.
//!
//! This is a pattern hook, not a named-entity model. It replaces:
//! - credential-shaped secrets (`sk-`, `ghp_`, `github_pat_`, `AKIA`, `xoxb-`,
//!   `xoxp-`, `Bearer`, and `api_key` / `secret` assignments),
//! - email addresses,
//! - client names listed in the gateway config (word boundaries, exact text).
//!
//! The same original value always becomes the same synthetic token inside one
//! call. [`Redaction::restore`] puts the originals back in the reply the
//! caller sees. The map is not written to the gateway log. A GLiNER (or any
//! other) model is not vendored.

use std::fmt;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Secret = 0,
    Pii = 1,
    Client = 2,
}

impl Class {
    fn label(self) -> &'static str {
        match self {
            Self::Secret => "secret",
            Self::Pii => "pii",
            Self::Client => "client",
        }
    }
}

struct Span {
    start: usize,
    end: usize,
    class: Class,
}

/// Scrubbed prompt plus the in-memory map used to restore one reply.
pub struct Redaction {
    pub outbound: String,
    pairs: Vec<(String, String)>,
}

impl fmt::Debug for Redaction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Redaction")
            .field("outbound", &self.outbound)
            .field("replacements", &self.pairs.len())
            .finish()
    }
}

impl Redaction {
    pub fn replacement_count(&self) -> usize {
        self.pairs.len()
    }

    pub fn restore(&self, response: &str) -> String {
        let mut pairs = self.pairs.clone();
        pairs.sort_by_key(|(token, _)| std::cmp::Reverse(token.len()));
        let mut out = response.to_owned();
        for (token, original) in pairs {
            out = out.replace(&token, &original);
        }
        out
    }
}

pub fn redact(prompt: &str, clients: &[String], enabled: bool) -> Redaction {
    if !enabled {
        return Redaction {
            outbound: prompt.to_owned(),
            pairs: Vec::new(),
        };
    }
    let spans = find_spans(prompt, clients);
    let mut outbound = String::with_capacity(prompt.len());
    let mut pairs = Vec::new();
    let mut assigned: Vec<(String, String)> = Vec::new();
    let mut counts = [0u32; 3];
    let mut cursor = 0usize;
    for span in spans {
        outbound.push_str(&prompt[cursor..span.start]);
        let original = prompt[span.start..span.end].to_owned();
        let token = if let Some((_, token)) = assigned.iter().find(|(prior, _)| prior == &original)
        {
            token.clone()
        } else {
            let index = span.class as usize;
            counts[index] += 1;
            let token = format!("[[jv:{}:{}]]", span.class.label(), counts[index]);
            assigned.push((original.clone(), token.clone()));
            pairs.push((token.clone(), original));
            token
        };
        outbound.push_str(&token);
        cursor = span.end;
    }
    outbound.push_str(&prompt[cursor..]);
    Redaction { outbound, pairs }
}

fn find_spans(prompt: &str, clients: &[String]) -> Vec<Span> {
    let mut spans = Vec::new();
    for (start, end) in find_secrets(prompt) {
        spans.push(Span {
            start,
            end,
            class: Class::Secret,
        });
    }
    for (start, end) in find_emails(prompt) {
        spans.push(Span {
            start,
            end,
            class: Class::Pii,
        });
    }
    for (start, end) in find_clients(prompt, clients) {
        spans.push(Span {
            start,
            end,
            class: Class::Client,
        });
    }
    // Longer span wins when two start together (the whole key, not a suffix).
    spans.sort_by(|a, b| a.start.cmp(&b.start).then(b.end.cmp(&a.end)));
    let mut kept = Vec::new();
    let mut cursor = 0usize;
    for span in spans {
        if span.start < cursor || span.end <= span.start {
            continue;
        }
        cursor = span.end;
        kept.push(span);
    }
    kept
}

fn find_secrets(text: &str) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    found.extend(find_prefixed(text, "github_pat_", 8, None, false));
    found.extend(find_prefixed(text, "sk-ant-", 8, None, false));
    found.extend(find_prefixed(text, "sk-proj-", 8, None, false));
    found.extend(find_prefixed(text, "xoxb-", 8, None, false));
    found.extend(find_prefixed(text, "xoxp-", 8, None, false));
    found.extend(find_prefixed(text, "ghp_", 8, None, false));
    found.extend(find_prefixed(text, "sk-", 8, None, false));
    found.extend(find_prefixed(text, "AKIA", 16, Some(16), true));
    found.extend(find_bearer(text));
    found.extend(find_labeled(text));
    found
}

fn find_prefixed(
    text: &str,
    prefix: &str,
    min_body: usize,
    exact_body: Option<usize>,
    upper_only: bool,
) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut search_from = 0usize;
    while let Some(rel) = text[search_from..].find(prefix) {
        let start = search_from + rel;
        let body_at = start + prefix.len();
        if !boundary_before(text, start) {
            search_from = start + prefix.len();
            continue;
        }
        let body_end = consume_body(text, body_at, upper_only);
        let body_len = body_end - body_at;
        let long_enough = match exact_body {
            Some(exact) => body_len == exact,
            None => body_len >= min_body,
        };
        if long_enough {
            out.push((start, body_end));
            search_from = body_end;
        } else {
            search_from = start + prefix.len();
        }
    }
    out
}

fn consume_body(text: &str, start: usize, upper_only: bool) -> usize {
    let bytes = text.as_bytes();
    let mut end = start;
    while end < bytes.len() && is_body_byte(bytes[end], upper_only) {
        end += 1;
    }
    end
}

fn is_body_byte(byte: u8, upper_only: bool) -> bool {
    if upper_only {
        byte.is_ascii_uppercase() || byte.is_ascii_digit()
    } else {
        byte.is_ascii_alphanumeric()
    }
}

fn find_bearer(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut search_from = 0usize;
    while let Some(rel) = text[search_from..].find("Bearer ") {
        let start = search_from + rel;
        if !boundary_before(text, start) {
            search_from = start + "Bearer ".len();
            continue;
        }
        let body_at = start + "Bearer ".len();
        let bytes = text.as_bytes();
        let mut end = body_at;
        while end < bytes.len() && is_bearer_byte(bytes[end]) {
            end += 1;
        }
        if end - body_at >= 8 {
            out.push((start, end));
            search_from = end;
        } else {
            search_from = start + "Bearer ".len();
        }
    }
    out
}

fn is_bearer_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-' | b'~' | b'+' | b'/')
}

fn find_labeled(text: &str) -> Vec<(usize, usize)> {
    const LABELS: [&str; 5] = ["client_secret", "api_key", "api-key", "apikey", "secret"];
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        let mut matched_label = false;
        for label in LABELS {
            let label_bytes = label.as_bytes();
            if index + label_bytes.len() > bytes.len() {
                continue;
            }
            if !bytes[index..index + label_bytes.len()].eq_ignore_ascii_case(label_bytes) {
                continue;
            }
            if !boundary_before(text, index) {
                continue;
            }
            let after_label = index + label_bytes.len();
            if !boundary_before(text, after_label) && after_label < bytes.len() {
                // "secretive" is not the label "secret".
                let next = bytes[after_label];
                if next.is_ascii_alphanumeric() || next == b'_' {
                    continue;
                }
            }
            let mut cursor = after_label;
            while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            if cursor >= bytes.len() || (bytes[cursor] != b'=' && bytes[cursor] != b':') {
                continue;
            }
            cursor += 1;
            while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            let quote = if cursor < bytes.len() && (bytes[cursor] == b'"' || bytes[cursor] == b'\'')
            {
                let quote = bytes[cursor];
                cursor += 1;
                Some(quote)
            } else {
                None
            };
            let value_start = cursor;
            if let Some(quote) = quote {
                while cursor < bytes.len() && bytes[cursor] != quote {
                    cursor += 1;
                }
            } else {
                while cursor < bytes.len() && is_bearer_byte(bytes[cursor]) {
                    cursor += 1;
                }
            }
            if cursor - value_start >= 8 {
                out.push((value_start, cursor));
            }
            index = cursor.max(index + 1);
            matched_label = true;
            break;
        }
        if !matched_label {
            index += 1;
        }
    }
    out
}

fn find_emails(text: &str) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] != b'@' {
            index += 1;
            continue;
        }
        let mut start = index;
        while start > 0 && is_email_local(bytes[start - 1]) {
            start -= 1;
        }
        let mut end = index + 1;
        while end < bytes.len() && is_email_domain(bytes[end]) {
            end += 1;
        }
        let local_len = index - start;
        let domain = &text[index + 1..end];
        if local_len >= 1 && valid_domain(domain) && boundary_before(text, start) {
            out.push((start, end));
            index = end;
        } else {
            index += 1;
        }
    }
    out
}

fn is_email_local(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'%' | b'+' | b'-')
}

fn is_email_domain(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-')
}

fn valid_domain(domain: &str) -> bool {
    let Some((host, tld)) = domain.rsplit_once('.') else {
        return false;
    };
    !host.is_empty()
        && !host.starts_with('.')
        && !host.ends_with('.')
        && tld.len() >= 2
        && tld.bytes().all(|byte| byte.is_ascii_alphabetic())
}

fn find_clients(text: &str, clients: &[String]) -> Vec<(usize, usize)> {
    let mut names: Vec<&str> = clients.iter().map(String::as_str).collect();
    names.sort_by_key(|name| std::cmp::Reverse(name.len()));
    names.dedup();
    let mut out = Vec::new();
    for name in names {
        if name.is_empty() {
            continue;
        }
        let mut search_from = 0usize;
        while let Some(rel) = text[search_from..].find(name) {
            let start = search_from + rel;
            let end = start + name.len();
            if word_bounded(text, start, end) {
                out.push((start, end));
            }
            search_from = start + name.len();
        }
    }
    out
}

fn boundary_before(text: &str, index: usize) -> bool {
    if index == 0 {
        return true;
    }
    match text[..index].chars().next_back() {
        Some(ch) => !is_ident(ch),
        None => true,
    }
}

fn word_bounded(text: &str, start: usize, end: usize) -> bool {
    if !boundary_before(text, start) {
        return false;
    }
    match text[end..].chars().next() {
        Some(ch) => !is_ident(ch),
        None => true,
    }
}

fn is_ident(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_sk_prefix_is_not_a_secret_and_a_client_inside_a_word_is_kept() {
        let clients = vec!["North".to_owned()];
        let prompt = "sk-short Northwind sk-longenoughvalue";
        let redacted = redact(prompt, &clients, true);
        assert!(redacted.outbound.contains("sk-short"));
        assert!(redacted.outbound.contains("Northwind"));
        assert!(!redacted.outbound.contains("sk-longenoughvalue"));
        assert!(redacted.outbound.contains("[[jv:secret:1]]"));
    }

    #[test]
    fn akia_needs_sixteen_uppercase_characters() {
        let short = redact("AKIAFAKEFAKEFAKE123", &[], true);
        assert_eq!(short.outbound, "AKIAFAKEFAKEFAKE123");
        let full = redact("AKIAFAKEFAKEFAKE1234", &[], true);
        assert_eq!(full.outbound, "[[jv:secret:1]]");
        assert_eq!(full.restore(&full.outbound), "AKIAFAKEFAKEFAKE1234");
    }

    #[test]
    fn repeated_secret_uses_one_token() {
        let prompt = "sk-promptkeyvalue123456 then sk-promptkeyvalue123456";
        let redacted = redact(prompt, &[], true);
        assert_eq!(redacted.outbound, "[[jv:secret:1]] then [[jv:secret:1]]");
        assert_eq!(redacted.restore(&redacted.outbound), prompt);
    }
}
