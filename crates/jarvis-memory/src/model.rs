//! Records the stub stores. Ranking and the fold are pure functions of these.

use serde::{Deserialize, Serialize};

use crate::Result;

/// How many lessons an agent receives when the caller does not pass a limit.
pub const DEFAULT_LESSON_LIMIT: usize = 5;

/// How many memories a recall returns when the caller does not pass a limit.
pub const DEFAULT_RECALL_LIMIT: usize = 10;

/// This process's SQLite file. Not a Hindsight server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PersistenceKind {
    LocalStub,
}

/// Who is calling. Agents are checked against the read list. System is the daemon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Caller {
    System,
    Agent { agent_id: String },
}

/// A bank is one lobe: a user, a project, or an agent role.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BankScope {
    User { user_id: String },
    Project { project_id: String },
    AgentRole { role: String },
}

impl BankScope {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::User { .. } => "user",
            Self::Project { .. } => "project",
            Self::AgentRole { .. } => "agent_role",
        }
    }

    pub fn key(&self) -> &str {
        match self {
            Self::User { user_id } => user_id,
            Self::Project { project_id } => project_id,
            Self::AgentRole { role } => role,
        }
    }

    pub(crate) fn sort_key(&self) -> u8 {
        match self {
            Self::User { .. } => 0,
            Self::Project { .. } => 1,
            Self::AgentRole { .. } => 2,
        }
    }
}

/// Stable id `kind:org:key`. The same scope in an org always names the same bank.
pub fn bank_id(org_id: &str, scope: &BankScope) -> String {
    format!("{}:{org_id}:{}", scope.kind(), scope.key())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bank {
    pub id: String,
    pub org_id: String,
    pub scope: BankScope,
}

/// Hindsight item kinds the stub stores. Recall does not invent a fourth kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryKind {
    World,
    Experience,
    Observation,
}

impl MemoryKind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::World => "world",
            Self::Experience => "experience",
            Self::Observation => "observation",
        }
    }

    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "world" => Some(Self::World),
            "experience" => Some(Self::Experience),
            "observation" => Some(Self::Observation),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewMemory {
    pub content: String,
    pub context: String,
    pub kind: MemoryKind,
    pub ts_ms: i64,
    pub card_id: Option<String>,
    pub event_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Memory {
    pub id: String,
    pub bank_id: String,
    pub content: String,
    pub context: String,
    pub kind: MemoryKind,
    pub ts_ms: i64,
    pub card_id: Option<String>,
    pub event_ids: Vec<String>,
    pub done: Option<String>,
    pub failed: Option<String>,
    pub why: Option<String>,
}

/// One card that reached Learned. All three sentences and at least one event are required.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LearnedSummary {
    pub org_id: String,
    pub project_id: String,
    pub card_id: String,
    pub done: String,
    pub failed: String,
    pub why: String,
    pub event_ids: Vec<String>,
    pub ts_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecallQuery {
    pub text: String,
    pub limit: Option<usize>,
    pub ts_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recall {
    pub memories: Vec<Memory>,
    /// Set when an agent recall was stored. System recalls do not leave a spark.
    pub spark_id: Option<String>,
}

/// Text is stored memory content joined by newlines. The stub does not write new prose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reflection {
    pub bank_id: String,
    pub query: String,
    pub text: String,
    pub memory_ids: Vec<String>,
    pub engine: PersistenceKind,
}

/// Factory lesson lifecycle. Encoded lessons stay retrievable. Retracted ones do not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LessonStatus {
    Candidate,
    Active,
    Encoded,
    Retracted,
}

impl LessonStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Candidate => "candidate",
            Self::Active => "active",
            Self::Encoded => "encoded",
            Self::Retracted => "retracted",
        }
    }

    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "candidate" => Some(Self::Candidate),
            "active" => Some(Self::Active),
            "encoded" => Some(Self::Encoded),
            "retracted" => Some(Self::Retracted),
            _ => None,
        }
    }

    pub fn retrievable(self) -> bool {
        matches!(self, Self::Active | Self::Encoded)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LessonScope {
    pub project: Option<String>,
    pub repo: Option<String>,
    pub language: Option<String>,
    pub path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LessonDraft {
    pub id: String,
    pub source_run: String,
    pub scope: LessonScope,
    pub root_cause: String,
    pub evidence: String,
    pub corrective_action: String,
    pub status: LessonStatus,
    pub confidence_millis: u32,
    pub version: u32,
    pub date: String,
    pub observations: u32,
    pub failures_in_prompt: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lesson {
    pub id: String,
    pub source_run: String,
    pub scope: LessonScope,
    pub root_cause: String,
    pub evidence: String,
    pub corrective_action: String,
    pub status: LessonStatus,
    /// Confidence as thousandths. 1000 is 1.0.
    pub confidence_millis: u32,
    pub version: u32,
    pub date: String,
    pub observations: u32,
    pub failures_in_prompt: u32,
}

impl Lesson {
    /// Success rate while the lesson was in the prompt, in thousandths.
    /// `None` means the lesson has not been observed yet.
    pub fn effect_millis(&self) -> Option<u32> {
        if self.observations == 0 {
            return None;
        }
        let success = self.observations.saturating_sub(self.failures_in_prompt);
        Some(u32::try_from(u64::from(success) * 1000 / u64::from(self.observations)).unwrap_or(0))
    }

    pub fn measured(&self) -> bool {
        self.observations > 0
    }

    /// Active, inside the window, and already below the effect floor.
    pub fn dim(&self, window: EffectWindow) -> bool {
        self.status == LessonStatus::Active
            && self.observations > 0
            && self.observations < window.min_observations
            && self.effect_millis().unwrap_or(0) < window.min_effect_millis
    }

    pub(crate) fn fails_window(&self, window: EffectWindow) -> bool {
        self.status == LessonStatus::Active
            && self.observations >= window.min_observations
            && self.effect_millis().unwrap_or(0) < window.min_effect_millis
    }
}

/// Scope the card is working in. Missing fields do not constrain.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LessonQuery {
    pub project: Option<String>,
    pub repo: Option<String>,
    pub language: Option<String>,
    pub path: Option<String>,
}

/// Retire an active lesson after this many observations when its effect is below the floor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectWindow {
    pub min_observations: u32,
    pub min_effect_millis: u32,
}

impl Default for EffectWindow {
    fn default() -> Self {
        Self {
            min_observations: 4,
            min_effect_millis: 250,
        }
    }
}

impl EffectWindow {
    pub fn validate(self) -> Result<()> {
        if self.min_observations == 0 {
            return Err(MemoryError::Invalid {
                reason: "effect window needs at least one observation",
            });
        }
        if self.min_effect_millis > 1000 {
            return Err(MemoryError::Invalid {
                reason: "effect floor is above 1000 millis",
            });
        }
        Ok(())
    }
}

/// Which side of the effect comparison a sample belongs to.
///
/// `Before` is the baseline, taken while the lesson is not in the prompt.
/// `After` is taken while the lesson is in the prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectPhase {
    Before,
    After,
}

/// One caller-supplied sample. This is not a live fleet measurement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectSample {
    pub phase: EffectPhase,
    pub failure_happened: bool,
    pub ts_ms: i64,
}

/// On-screen label for an effect that has no live fleet behind it.
pub const EFFECT_STUB_LABEL: &str = "MOCK";

/// Failure rates before and after the lesson was in the prompt, in thousandths.
///
/// `delta_millis` is the baseline failure rate minus the in-prompt failure rate.
/// A positive delta means the warned failure happened less often after.
/// `stub` is always true: the counts are the samples that were recorded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectMetric {
    pub lesson_id: String,
    pub before_observations: u32,
    pub before_failures: u32,
    pub after_observations: u32,
    pub after_failures: u32,
    pub before_failure_millis: Option<u32>,
    pub after_failure_millis: Option<u32>,
    pub delta_millis: Option<i32>,
    pub stub: bool,
    pub label: String,
}

impl EffectMetric {
    pub fn from_counts(
        lesson_id: impl Into<String>,
        before_observations: u32,
        before_failures: u32,
        after_observations: u32,
        after_failures: u32,
    ) -> Result<Self> {
        if before_failures > before_observations || after_failures > after_observations {
            return Err(MemoryError::Invalid {
                reason: "failures exceed observations",
            });
        }
        let before_failure_millis = failure_rate_millis(before_failures, before_observations);
        let after_failure_millis = failure_rate_millis(after_failures, after_observations);
        let delta_millis = match (before_failure_millis, after_failure_millis) {
            (Some(before), Some(after)) => Some(millis_delta(before)? - millis_delta(after)?),
            _ => None,
        };
        Ok(Self {
            lesson_id: lesson_id.into(),
            before_observations,
            before_failures,
            after_observations,
            after_failures,
            before_failure_millis,
            after_failure_millis,
            delta_millis,
            stub: true,
            label: EFFECT_STUB_LABEL.to_owned(),
        })
    }
}

fn millis_delta(rate: u32) -> Result<i32> {
    let rate = u16::try_from(rate).map_err(|_| MemoryError::Invalid {
        reason: "failure rate is above 1000 millis",
    })?;
    Ok(i32::from(rate))
}

fn failure_rate_millis(failures: u32, observations: u32) -> Option<u32> {
    if observations == 0 {
        return None;
    }
    Some(u32::try_from(u64::from(failures) * 1000 / u64::from(observations)).unwrap_or(0))
}

/// One line in the append-only lesson log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LessonLogEntry {
    pub seq: u64,
    pub org_id: String,
    pub project_id: String,
    pub lesson_id: String,
    pub ts_ms: i64,
    pub kind: LessonLogKind,
}

/// Facts the lesson log stores. Later lines do not rewrite earlier ones.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LessonLogKind {
    Recorded {
        lesson: Box<Lesson>,
    },
    Baseline {
        failure_happened: bool,
        before_observations: u32,
        before_failures: u32,
    },
    InPrompt {
        failure_happened: bool,
        observations: u32,
        failures_in_prompt: u32,
        status: LessonStatus,
        version: u32,
    },
}

impl LessonLogKind {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Recorded { .. } => "recorded",
            Self::Baseline { .. } => "baseline",
            Self::InPrompt { .. } => "in_prompt",
        }
    }
}

#[derive(Debug)]
pub enum MemoryError {
    Invalid { reason: &'static str },
    BankNotFound { bank_id: String },
    ReadDenied { agent_id: String, bank_id: String },
    NotFound { kind: &'static str, id: String },
    Duplicate { kind: &'static str, id: String },
    NotMeasurable { id: String, status: LessonStatus },
    Sqlite(rusqlite::Error),
    Json(serde_json::Error),
    Corrupt { reason: String },
}

impl std::fmt::Display for MemoryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid { reason } => write!(f, "{reason}"),
            Self::BankNotFound { bank_id } => write!(f, "bank {bank_id} not found"),
            Self::ReadDenied { agent_id, bank_id } => {
                write!(f, "agent {agent_id} cannot read bank {bank_id}")
            }
            Self::NotFound { kind, id } => write!(f, "{kind} {id} not found"),
            Self::Duplicate { kind, id } => write!(f, "duplicate {kind} {id}"),
            Self::NotMeasurable { id, status } => {
                write!(
                    f,
                    "lesson {id} is {} and is not in the prompt",
                    status.as_str()
                )
            }
            Self::Sqlite(err) => write!(f, "sqlite error: {err}"),
            Self::Json(err) => write!(f, "json error: {err}"),
            Self::Corrupt { reason } => write!(f, "memory stub is corrupt: {reason}"),
        }
    }
}

impl std::error::Error for MemoryError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Sqlite(err) => Some(err),
            Self::Json(err) => Some(err),
            _ => None,
        }
    }
}

impl From<rusqlite::Error> for MemoryError {
    fn from(err: rusqlite::Error) -> Self {
        Self::Sqlite(err)
    }
}

impl From<serde_json::Error> for MemoryError {
    fn from(err: serde_json::Error) -> Self {
        Self::Json(err)
    }
}

pub(crate) fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii() && !c.is_ascii_whitespace() && c != ':')
}

pub(crate) fn valid_path(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-'))
}

pub(crate) fn require_id(value: &str, reason: &'static str) -> Result<()> {
    if valid_id(value) {
        Ok(())
    } else if value.is_empty() || value.chars().all(char::is_whitespace) {
        Err(MemoryError::Invalid { reason })
    } else {
        Err(MemoryError::Invalid {
            reason: "id contains whitespace or a colon",
        })
    }
}

pub(crate) fn require_text(value: &str, reason: &'static str) -> Result<()> {
    if value.chars().any(|c| !c.is_whitespace()) {
        Ok(())
    } else {
        Err(MemoryError::Invalid { reason })
    }
}

pub(crate) fn validate_scope(scope: &LessonScope) -> Result<()> {
    let fields = [
        scope.project.as_deref(),
        scope.repo.as_deref(),
        scope.language.as_deref(),
        scope.path.as_deref(),
    ];
    if fields.iter().all(Option::is_none) {
        return Err(MemoryError::Invalid {
            reason: "lesson is missing a scope",
        });
    }
    for value in [
        scope.project.as_deref(),
        scope.repo.as_deref(),
        scope.language.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        if !valid_id(value) {
            return Err(MemoryError::Invalid {
                reason: "scope field contains whitespace or a colon",
            });
        }
    }
    if let Some(path) = scope.path.as_deref() {
        if !valid_path(path) {
            return Err(MemoryError::Invalid {
                reason: "lesson path contains unsupported characters",
            });
        }
    }
    Ok(())
}

pub(crate) fn valid_date(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return false;
    }
    if !bytes[0..4].iter().all(u8::is_ascii_digit)
        || !bytes[5..7].iter().all(u8::is_ascii_digit)
        || !bytes[8..10].iter().all(u8::is_ascii_digit)
    {
        return false;
    }
    let month: u32 = value[5..7].parse().unwrap_or(0);
    let day: u32 = value[8..10].parse().unwrap_or(0);
    (1..=12).contains(&month) && (1..=31).contains(&day)
}
