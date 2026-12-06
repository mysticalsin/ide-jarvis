//! Fixed-window HTTP quota for `jarvisd`.
//!
//! Each response carries the quota so a caller can see what is left and when
//! the window ends. A request past the quota is `429` with `Retry-After`.
//! The refusal is transport policy: it does not append an event.
//!
//! The window is per `Authorization` value. A request with no credential
//! shares the `anonymous` window, so one token cannot spend the board's
//! budget. `OPTIONS` is answered by the CORS layer outside this middleware
//! and does not spend quota.
//!
//! `JARVIS_RATE_LIMIT` and `JARVIS_RATE_LIMIT_WINDOW_SECS` override the
//! default of 600 requests per 10 seconds. Both must be integers greater
//! than or equal to 1. Those numbers are configuration, not a measured
//! throughput.

#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::Response;

/// Requests allowed in one window when `JARVIS_RATE_LIMIT` is unset.
pub const DEFAULT_LIMIT: u32 = 600;

/// Window length in seconds when `JARVIS_RATE_LIMIT_WINDOW_SECS` is unset.
pub const DEFAULT_WINDOW_SECS: u64 = 10;

/// Environment variable for the request quota.
pub const RATE_LIMIT_ENV: &str = "JARVIS_RATE_LIMIT";

/// Environment variable for the window length in seconds.
pub const RATE_LIMIT_WINDOW_ENV: &str = "JARVIS_RATE_LIMIT_WINDOW_SECS";

/// Structured-field policy name on `RateLimit-Policy` and `RateLimit`.
pub const POLICY_NAME: &str = "jarvis";

/// Response headers the browser is allowed to read.
pub const EXPOSE_HEADERS: &str = "ratelimit-policy, ratelimit, retry-after, x-ratelimit-limit, x-ratelimit-remaining, x-ratelimit-reset";

const ANONYMOUS: &str = "anonymous";

/// Quota applied to one daemon process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RateLimitPolicy {
    limit: u32,
    window_secs: u64,
}

impl Default for RateLimitPolicy {
    fn default() -> Self {
        Self {
            limit: DEFAULT_LIMIT,
            window_secs: DEFAULT_WINDOW_SECS,
        }
    }
}

impl RateLimitPolicy {
    /// Read the quota from the environment. Unset variables use the defaults.
    pub fn from_env() -> Result<Self, String> {
        let limit = optional_var(RATE_LIMIT_ENV)?;
        let window = optional_var(RATE_LIMIT_WINDOW_ENV)?;
        Self::parse(limit.as_deref(), window.as_deref())
    }

    /// `None` means the default. A present value must be an integer >= 1.
    fn parse(limit: Option<&str>, window: Option<&str>) -> Result<Self, String> {
        let limit = match limit {
            Some(value) => parse_u32(RATE_LIMIT_ENV, value)?,
            None => DEFAULT_LIMIT,
        };
        let window_secs = match window {
            Some(value) => parse_u64(RATE_LIMIT_WINDOW_ENV, value)?,
            None => DEFAULT_WINDOW_SECS,
        };
        Ok(Self { limit, window_secs })
    }

    pub fn limit(self) -> u32 {
        self.limit
    }

    pub fn window_secs(self) -> u64 {
        self.window_secs
    }
}

/// In-process windows. One daemon has one limiter.
#[derive(Clone)]
pub(crate) struct RateLimiter {
    inner: Arc<Mutex<Inner>>,
}

struct Inner {
    policy: RateLimitPolicy,
    windows: HashMap<String, Window>,
}

struct Window {
    start: Instant,
    count: u32,
}

struct Allowance {
    limit: u32,
    window_secs: u64,
    remaining: u32,
    reset_secs: u64,
    reset_unix: u64,
    allowed: bool,
}

impl RateLimiter {
    pub(crate) fn new(policy: RateLimitPolicy) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                policy,
                windows: HashMap::new(),
            })),
        }
    }

    fn admit(&self, key: &str, now: Instant, now_unix: u64) -> Allowance {
        let mut guard = self.inner.lock().unwrap_or_else(|err| err.into_inner());
        guard.allow_at(key, now, now_unix)
    }
}

impl Inner {
    fn allow_at(&mut self, key: &str, now: Instant, now_unix: u64) -> Allowance {
        let policy = self.policy;
        let window_len = Duration::from_secs(policy.window_secs);
        let window = self.windows.entry(key.to_owned()).or_insert(Window {
            start: now,
            count: 0,
        });
        if now.saturating_duration_since(window.start) >= window_len {
            window.start = now;
            window.count = 0;
        }
        let elapsed = now.saturating_duration_since(window.start);
        let reset_secs = ceil_secs(window_len.saturating_sub(elapsed)).max(1);
        let reset_unix = now_unix.saturating_add(reset_secs);
        if window.count >= policy.limit {
            return Allowance {
                limit: policy.limit,
                window_secs: policy.window_secs,
                remaining: 0,
                reset_secs,
                reset_unix,
                allowed: false,
            };
        }
        window.count += 1;
        Allowance {
            limit: policy.limit,
            window_secs: policy.window_secs,
            remaining: policy.limit - window.count,
            reset_secs,
            reset_unix,
            allowed: true,
        }
    }
}

pub(crate) async fn apply(
    State(limiter): State<RateLimiter>,
    request: Request,
    next: Next,
) -> Response {
    let key = client_key(request.headers());
    let decision = limiter.admit(&key, Instant::now(), unix_now());
    let mut response = if decision.allowed {
        next.run(request).await
    } else {
        rejected(&decision)
    };
    stamp(&mut response, &decision);
    response
}

fn client_key(headers: &HeaderMap) -> String {
    match headers.get(header::AUTHORIZATION) {
        Some(value) => match value.to_str() {
            Ok(text) if !text.trim().is_empty() => text.trim().to_owned(),
            Ok(_) => ANONYMOUS.to_owned(),
            Err(_) => "invalid-authorization".to_owned(),
        },
        None => ANONYMOUS.to_owned(),
    }
}

fn rejected(decision: &Allowance) -> Response {
    let body = format!(
        r#"{{"error":"rate limit exceeded","limit":{},"window_secs":{},"remaining":0,"retry_after_secs":{}}}"#,
        decision.limit, decision.window_secs, decision.reset_secs
    );
    let mut response = Response::new(Body::from(body));
    *response.status_mut() = StatusCode::TOO_MANY_REQUESTS;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    response
}

fn stamp(response: &mut Response, decision: &Allowance) {
    let headers = response.headers_mut();
    insert(
        headers,
        "ratelimit-policy",
        &format!(
            r#""{POLICY_NAME}";q={};w={}"#,
            decision.limit, decision.window_secs
        ),
    );
    insert(
        headers,
        "ratelimit",
        &format!(
            r#""{POLICY_NAME}";r={};t={}"#,
            decision.remaining, decision.reset_secs
        ),
    );
    insert(headers, "x-ratelimit-limit", &decision.limit.to_string());
    insert(
        headers,
        "x-ratelimit-remaining",
        &decision.remaining.to_string(),
    );
    insert(
        headers,
        "x-ratelimit-reset",
        &decision.reset_unix.to_string(),
    );
    if !decision.allowed {
        insert(headers, "retry-after", &decision.reset_secs.to_string());
    }
}

fn insert(headers: &mut HeaderMap, name: &'static str, value: &str) {
    let Ok(value) = HeaderValue::from_str(value) else {
        return;
    };
    headers.insert(HeaderName::from_static(name), value);
}

fn ceil_secs(left: Duration) -> u64 {
    let secs = left.as_secs();
    if left.subsec_nanos() > 0 {
        secs.saturating_add(1)
    } else {
        secs
    }
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

fn optional_var(name: &str) -> Result<Option<String>, String> {
    match std::env::var(name) {
        Ok(value) => Ok(Some(value)),
        Err(std::env::VarError::NotPresent) => Ok(None),
        Err(std::env::VarError::NotUnicode(_)) => Err(format!("{name} is not valid unicode")),
    }
}

fn parse_u32(name: &str, value: &str) -> Result<u32, String> {
    match value.parse::<u32>() {
        Ok(parsed) if parsed >= 1 => Ok(parsed),
        _ => Err(format!("{name} must be an integer >= 1, got {value}")),
    }
}

fn parse_u64(name: &str, value: &str) -> Result<u64, String> {
    match value.parse::<u64>() {
        Ok(parsed) if parsed >= 1 => Ok(parsed),
        _ => Err(format!("{name} must be an integer >= 1, got {value}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(limit: u32, window_secs: u64) -> RateLimitPolicy {
        RateLimitPolicy::parse(Some(&limit.to_string()), Some(&window_secs.to_string()))
            .expect("policy")
    }

    /// Given a fixed window, when requests arrive, the quota decreases, the next one is refused, and the boundary starts a new window.
    #[test]
    fn fixed_window_spends_quota_then_refuses_then_resets_on_the_boundary() {
        let limiter = RateLimiter::new(policy(2, 10));
        let start = Instant::now();

        let first = limiter.admit(ANONYMOUS, start, 1_000);
        assert!(first.allowed);
        assert_eq!(first.remaining, 1);
        assert_eq!(first.reset_secs, 10);
        assert_eq!(first.reset_unix, 1_010);

        let second = limiter.admit(ANONYMOUS, start + Duration::from_secs(1), 1_001);
        assert!(second.allowed);
        assert_eq!(second.remaining, 0);
        assert_eq!(second.reset_secs, 9);

        let denied = limiter.admit(ANONYMOUS, start + Duration::from_millis(1_500), 1_001);
        assert!(!denied.allowed);
        assert_eq!(denied.remaining, 0);
        assert_eq!(denied.reset_secs, 9);

        let flooded = limiter.admit(ANONYMOUS, start + Duration::from_millis(1_600), 1_001);
        assert!(!flooded.allowed);
        assert_eq!(flooded.remaining, 0);

        let restored = limiter.admit(ANONYMOUS, start + Duration::from_secs(10), 1_010);
        assert!(restored.allowed);
        assert_eq!(restored.remaining, 1);
        assert_eq!(restored.reset_secs, 10);
        assert_eq!(restored.reset_unix, 1_020);
    }

    /// Given two Authorization values, when one window is spent, the other still has its own quota.
    #[test]
    fn authorization_values_do_not_share_a_window() {
        let limiter = RateLimiter::new(policy(1, 30));
        let now = Instant::now();
        let spent = limiter.admit("Bearer alpha", now, 50);
        assert!(spent.allowed);
        assert_eq!(spent.remaining, 0);
        let again = limiter.admit("Bearer alpha", now, 50);
        assert!(!again.allowed);
        let other = limiter.admit("Bearer beta", now, 50);
        assert!(other.allowed);
        assert_eq!(other.remaining, 0);
        let anon = limiter.admit(ANONYMOUS, now, 50);
        assert!(anon.allowed);
        assert_eq!(anon.remaining, 0);
    }

    /// Given a missing or invalid quota setting, parsing uses the default or returns the variable name.
    #[test]
    fn parse_uses_defaults_and_rejects_non_positive_integers() {
        let defaults = RateLimitPolicy::parse(None, None).expect("defaults");
        assert_eq!(defaults.limit(), 600);
        assert_eq!(defaults.window_secs(), 10);

        let custom = RateLimitPolicy::parse(Some("4"), Some("15")).expect("custom");
        assert_eq!(custom.limit(), 4);
        assert_eq!(custom.window_secs(), 15);

        for (limit, window) in [
            (Some("0"), None),
            (Some("nope"), None),
            (Some(""), None),
            (Some("-3"), None),
            (None, Some("0")),
            (None, Some("1.5")),
        ] {
            let err = RateLimitPolicy::parse(limit, window).expect_err("invalid");
            let name = if limit.is_some() {
                RATE_LIMIT_ENV
            } else {
                RATE_LIMIT_WINDOW_ENV
            };
            assert!(err.contains(name), "{err}");
            assert!(err.contains(">="), "{err}");
        }
    }
}
