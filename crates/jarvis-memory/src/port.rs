//! Contracts for banks, lessons, and the brain fold.
//!
//! Administration (opening a bank, naming the banks an agent may read) is a
//! separate trait from the calls an agent makes. The lesson register is not a
//! bank: effect measurement lives here, and retrieval is capped.

use crate::fold::BrainFold;
use crate::log::FoldedLesson;
use crate::model::{
    Bank, BankScope, Caller, EffectMetric, EffectSample, LearnedSummary, Lesson, LessonDraft,
    LessonLogEntry, LessonQuery, Memory, NewMemory, PersistenceKind, Recall, RecallQuery,
    Reflection,
};
use crate::Result;

/// Open banks and name which ones an agent may read.
pub trait MemoryAdmin {
    fn open_bank(&self, org_id: &str, scope: &BankScope) -> Result<Bank>;
    fn banks(&self, org_id: &str) -> Result<Vec<Bank>>;
    /// Replace the agent's read list. An empty list reads nothing.
    fn set_read_banks(&self, agent_id: &str, bank_ids: &[&str]) -> Result<()>;
    fn read_banks(&self, agent_id: &str) -> Result<Vec<String>>;
}

/// Retain, recall, and reflect. Agents only reach banks on their read list.
pub trait MemoryBanks {
    fn retain(&self, caller: &Caller, bank_id: &str, memory: NewMemory) -> Result<Memory>;
    fn memory(&self, id: &str) -> Result<Memory>;
    fn recall(&self, caller: &Caller, bank_id: &str, query: &RecallQuery) -> Result<Recall>;
    fn reflect(&self, caller: &Caller, bank_id: &str, query: &str) -> Result<Reflection>;
}

/// Lesson rows. Retrieval never returns the whole register.
pub trait LessonRegister {
    fn put_lesson(&self, draft: LessonDraft) -> Result<Lesson>;
    fn lesson(&self, id: &str) -> Result<Lesson>;
    /// `limit: None` uses [`crate::DEFAULT_LESSON_LIMIT`] (5).
    fn observe_lesson(&self, id: &str, failure_still_happened: bool) -> Result<Lesson>;
    fn retrieve_lessons(&self, query: &LessonQuery, limit: Option<usize>) -> Result<Vec<Lesson>>;
}

/// Append-only lesson log and the before/after effect stub.
///
/// Recording a sample appends a line. It does not rewrite earlier lines.
/// The effect numbers are the arithmetic of those lines, labeled as a stub.
pub trait LessonEffects {
    /// Store a lesson for an org. The draft's project scope is required.
    fn capture_lesson(&self, org_id: &str, draft: LessonDraft) -> Result<Lesson>;
    fn lessons_for_project(&self, org_id: &str, project_id: &str) -> Result<Vec<Lesson>>;
    fn record_effect(&self, id: &str, sample: EffectSample) -> Result<EffectMetric>;
    fn effect(&self, id: &str) -> Result<EffectMetric>;
    fn lesson_log(&self, id: &str) -> Result<Vec<LessonLogEntry>>;
    /// Replay the log. The result matches the stored lesson and baseline counts.
    fn replay_lesson(&self, id: &str) -> Result<FoldedLesson>;
}

/// When a card reaches Learned, keep one summary linked to that card's events.
pub trait LearnedMemory {
    fn retain_learned(&self, summary: LearnedSummary) -> Result<Memory>;
}

/// The brain fold is a read of stored banks, lessons, and recalls.
pub trait BrainFoldSource {
    fn persistence_kind(&self) -> PersistenceKind;
    fn brain_fold(&self, org_id: &str, project_id: &str) -> Result<BrainFold>;
}
