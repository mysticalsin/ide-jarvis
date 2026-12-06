//! Replace secret-shaped text before a log line is written.
//!
//! Field names that mean a secret are replaced wholesale. Free text is scanned
//! for assignments, bearer headers, known token prefixes, JWTs, and PEM
//! private keys. The replacement is always [`REDACTED`].

use serde_json::{Map, Value};

/// Marker written in place of a secret. It is stable so tests can find it.
pub const REDACTED: &str = "[REDACTED]";

/// Replace secret-shaped substrings. Text that is not secret-shaped is kept.
#[must_use]
pub fn redact_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        if let Some(end) = pem_end(input, i) {
            out.push_str(REDACTED);
            i = end;
            continue;
        }
        if let Some((value_start, value_end)) = assignment_value(input, i) {
            out.push_str(&input[i..value_start]);
            out.push_str(REDACTED);
            i = value_end;
            continue;
        }
        if let Some(end) = bearer_end(input, i) {
            out.push_str("Bearer ");
            out.push_str(REDACTED);
            i = end;
            continue;
        }
        if let Some(end) = prefixed_token_end(input, i) {
            out.push_str(REDACTED);
            i = end;
            continue;
        }
        if let Some(end) = jwt_end(input, i) {
            out.push_str(REDACTED);
            i = end;
            continue;
        }
        let ch = input[i..].chars().next().expect("i is on a char boundary");
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Redact a JSON value. A secret-named key replaces the whole value.
#[must_use]
pub fn redact_value(key: Option<&str>, value: &Value) -> Value {
    if key.is_some_and(is_secret_name) {
        return Value::String(REDACTED.to_owned());
    }
    match value {
        Value::String(text) => Value::String(redact_text(text)),
        Value::Array(items) => {
            Value::Array(items.iter().map(|item| redact_value(None, item)).collect())
        }
        Value::Object(map) => {
            let mut redacted = Map::new();
            for (child_key, child) in map {
                redacted.insert(child_key.clone(), redact_value(Some(child_key), child));
            }
            Value::Object(redacted)
        }
        other => other.clone(),
    }
}

fn is_secret_name(name: &str) -> bool {
    let mut norm = String::with_capacity(name.len());
    for ch in name.chars() {
        if ch == '-' || ch == ' ' {
            norm.push('_');
        } else {
            norm.push(ch.to_ascii_lowercase());
        }
    }
    matches!(
        norm.as_str(),
        "password"
            | "passwd"
            | "secret"
            | "token"
            | "api_key"
            | "apikey"
            | "authorization"
            | "credential"
            | "credentials"
            | "private_key"
            | "access_token"
            | "refresh_token"
            | "client_secret"
            | "bearer"
            | "session_token"
            | "auth_token"
            | "id_token"
    ) || norm.ends_with("_password")
        || norm.ends_with("_secret")
        || norm.ends_with("_token")
        || norm.ends_with("_api_key")
        || norm.ends_with("_private_key")
}

fn at_boundary(input: &str, i: usize) -> bool {
    if i == 0 {
        return true;
    }
    let prev = input[..i].chars().next_back().expect("i is not zero");
    !is_ident_char(prev)
}

fn is_ident_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_' || ch == '-'
}

fn read_ident(input: &str, i: usize) -> Option<&str> {
    let rest = &input[i..];
    let mut end = 0;
    for ch in rest.chars() {
        if !is_ident_char(ch) {
            break;
        }
        end += ch.len_utf8();
    }
    if end == 0 {
        return None;
    }
    Some(&rest[..end])
}

fn skip_ws(input: &str, mut j: usize) -> usize {
    while j < input.len() {
        let ch = input[j..].chars().next().expect("j is on a char boundary");
        if !ch.is_whitespace() {
            break;
        }
        j += ch.len_utf8();
    }
    j
}

/// Value span of a secret assignment starting at `i`, not including quotes.
fn assignment_value(input: &str, i: usize) -> Option<(usize, usize)> {
    if !at_boundary(input, i) {
        return None;
    }
    let ident = read_ident(input, i)?;
    if !is_secret_name(ident) {
        return None;
    }
    let mut j = i + ident.len();
    if input[j..].starts_with('"') {
        j += 1;
    }
    j = skip_ws(input, j);
    if !(input[j..].starts_with(':') || input[j..].starts_with('=')) {
        return None;
    }
    j += 1;
    j = skip_ws(input, j);
    let (start, end) = value_bounds(input, j)?;
    if start == end {
        return None;
    }
    Some((start, end))
}

fn value_bounds(input: &str, j: usize) -> Option<(usize, usize)> {
    if j >= input.len() {
        return None;
    }
    let rest = &input[j..];
    if has_bearer_prefix(rest) {
        let token_at = j + bearer_word_len();
        let end = consume_token(input, token_at);
        if end == token_at {
            return None;
        }
        return Some((j, end));
    }
    let ch = rest.chars().next().expect("rest is non-empty");
    if ch == '"' || ch == '\'' {
        let quote = ch;
        let start = j + quote.len_utf8();
        let mut end = start;
        while end < input.len() {
            let next = input[end..]
                .chars()
                .next()
                .expect("end is on a char boundary");
            if next == quote {
                break;
            }
            end += next.len_utf8();
        }
        return Some((start, end));
    }
    let end = consume_unquoted(input, j);
    Some((j, end))
}

fn has_bearer_prefix(rest: &str) -> bool {
    const WORD: &str = "bearer";
    let Some(head) = rest.get(..WORD.len()) else {
        return false;
    };
    head.eq_ignore_ascii_case(WORD) && rest.as_bytes().get(WORD.len()) == Some(&b' ')
}

fn bearer_word_len() -> usize {
    "bearer ".len()
}

fn consume_unquoted(input: &str, mut j: usize) -> usize {
    while j < input.len() {
        let ch = input[j..].chars().next().expect("j is on a char boundary");
        if ch.is_whitespace() || matches!(ch, '&' | ',' | '}' | ']' | ';') {
            break;
        }
        j += ch.len_utf8();
    }
    j
}

fn consume_token(input: &str, mut j: usize) -> usize {
    while j < input.len() {
        let ch = input[j..].chars().next().expect("j is on a char boundary");
        if !is_token_char(ch) {
            break;
        }
        j += ch.len_utf8();
    }
    j
}

fn is_token_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.' | '~' | '+' | '/' | '=')
}

fn bearer_end(input: &str, i: usize) -> Option<usize> {
    if !at_boundary(input, i) {
        return None;
    }
    let rest = &input[i..];
    if !has_bearer_prefix(rest) {
        return None;
    }
    let token_at = i + bearer_word_len();
    let end = consume_token(input, token_at);
    if end - token_at < 8 {
        return None;
    }
    Some(end)
}

struct PrefixRule {
    prefix: &'static str,
    min_body: usize,
    exact_body: Option<usize>,
    body: fn(char) -> bool,
}

fn prefixed_token_end(input: &str, i: usize) -> Option<usize> {
    if !at_boundary(input, i) {
        return None;
    }
    const RULES: &[PrefixRule] = &[
        PrefixRule {
            prefix: "github_pat_",
            min_body: 8,
            exact_body: None,
            body: is_github_body,
        },
        PrefixRule {
            prefix: "ghp_",
            min_body: 8,
            exact_body: None,
            body: is_alnum,
        },
        PrefixRule {
            prefix: "gho_",
            min_body: 8,
            exact_body: None,
            body: is_alnum,
        },
        PrefixRule {
            prefix: "glpat-",
            min_body: 8,
            exact_body: None,
            body: is_dashed_alnum,
        },
        PrefixRule {
            prefix: "xoxb-",
            min_body: 8,
            exact_body: None,
            body: is_dashed_alnum,
        },
        PrefixRule {
            prefix: "xoxp-",
            min_body: 8,
            exact_body: None,
            body: is_dashed_alnum,
        },
        PrefixRule {
            prefix: "xoxa-",
            min_body: 8,
            exact_body: None,
            body: is_dashed_alnum,
        },
        PrefixRule {
            prefix: "xoxr-",
            min_body: 8,
            exact_body: None,
            body: is_dashed_alnum,
        },
        PrefixRule {
            prefix: "xoxs-",
            min_body: 8,
            exact_body: None,
            body: is_dashed_alnum,
        },
        PrefixRule {
            prefix: "sk-",
            min_body: 8,
            exact_body: None,
            body: is_sk_body,
        },
        PrefixRule {
            prefix: "xai-",
            min_body: 8,
            exact_body: None,
            body: is_alnum,
        },
        PrefixRule {
            prefix: "AKIA",
            min_body: 16,
            exact_body: Some(16),
            body: is_akia_body,
        },
        PrefixRule {
            prefix: "AIza",
            min_body: 20,
            exact_body: None,
            body: is_sk_body,
        },
    ];
    for rule in RULES {
        if let Some(end) = match_prefix(input, i, rule) {
            return Some(end);
        }
    }
    None
}

fn match_prefix(input: &str, i: usize, rule: &PrefixRule) -> Option<usize> {
    let rest = &input[i..];
    if !rest.starts_with(rule.prefix) {
        return None;
    }
    let mut j = i + rule.prefix.len();
    let mut count = 0;
    let limit = rule.exact_body.unwrap_or(usize::MAX);
    while j < input.len() && count < limit {
        let ch = input[j..].chars().next().expect("j is on a char boundary");
        if !(rule.body)(ch) {
            break;
        }
        j += ch.len_utf8();
        count += 1;
    }
    if count < rule.min_body {
        return None;
    }
    if let Some(exact) = rule.exact_body {
        if count != exact {
            return None;
        }
        if j < input.len() {
            let ch = input[j..].chars().next().expect("j is on a char boundary");
            if (rule.body)(ch) {
                return None;
            }
        }
    }
    Some(j)
}

fn is_alnum(ch: char) -> bool {
    ch.is_ascii_alphanumeric()
}

fn is_dashed_alnum(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '-' || ch == '_'
}

fn is_sk_body(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_' || ch == '-'
}

fn is_github_body(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

fn is_akia_body(ch: char) -> bool {
    ch.is_ascii_uppercase() || ch.is_ascii_digit()
}

fn jwt_end(input: &str, i: usize) -> Option<usize> {
    if !at_boundary(input, i) {
        return None;
    }
    let rest = &input[i..];
    if !rest.starts_with("eyJ") {
        return None;
    }
    let mut j = i;
    for segment in 0..3 {
        if segment > 0 {
            if !input[j..].starts_with('.') {
                return None;
            }
            j += 1;
        }
        let start = j;
        while j < input.len() {
            let ch = input[j..].chars().next().expect("j is on a char boundary");
            if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
                j += ch.len_utf8();
            } else {
                break;
            }
        }
        if j - start < 8 {
            return None;
        }
    }
    Some(j)
}

fn pem_end(input: &str, i: usize) -> Option<usize> {
    const BEGIN: &str = "-----BEGIN ";
    let rest = &input[i..];
    if !rest.starts_with(BEGIN) {
        return None;
    }
    let header_rel = rest[BEGIN.len()..].find("-----")?;
    let header = &rest[BEGIN.len()..BEGIN.len() + header_rel];
    if !header.contains("PRIVATE KEY") {
        return None;
    }
    let after_header = i + BEGIN.len() + header_rel + "-----".len();
    const END: &str = "-----END ";
    let end_rel = input[after_header..].find(END)?;
    let end_at = after_header + end_rel + END.len();
    let close_rel = input[end_at..].find("-----")?;
    Some(end_at + close_rel + "-----".len())
}
