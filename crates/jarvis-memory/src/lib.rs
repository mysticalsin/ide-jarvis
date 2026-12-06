//! Memory banks, the lesson register, and the brain-fold projection.
//!
//! The traits in [`port`] are the contract: retain, recall, and reflect over
//! banks, plus a lesson register the agent does not get to dump. [`StubStore`]
//! is the local SQLite engine behind that contract. It persists rows under the
//! daemon data directory and builds the brain fold from those rows.
//!
//! The split follows the contract packages in mysticalsin/t4code: the interface
//! is separate from the engine, a read the caller is not allowed to make fails
//! closed, and state stays in this process's directory. This crate does not
//! open a socket and it does not write the event log. A later daemon can point
//! the same traits at a Hindsight process without changing the fold's shape.
//!
//! Lessons stay in this register (ADR-007). Banks are the long-term memory.

#![forbid(unsafe_code)]

mod fold;
mod log;
mod model;
mod port;
mod rank;
mod stub;

pub use fold::{BrainFold, Lobe, Neuron, NeuronKind, Spark, Synapse, SynapseKind};
pub use log::{fold as fold_lesson_log, FoldedLesson};
pub use model::{
    Bank, BankScope, Caller, EffectMetric, EffectPhase, EffectSample, EffectWindow, LearnedSummary,
    Lesson, LessonDraft, LessonLogEntry, LessonLogKind, LessonQuery, LessonScope, LessonStatus,
    Memory, MemoryError, MemoryKind, NewMemory, PersistenceKind, Recall, RecallQuery, Reflection,
    DEFAULT_LESSON_LIMIT, DEFAULT_RECALL_LIMIT, EFFECT_STUB_LABEL,
};
pub use port::{
    BrainFoldSource, LearnedMemory, LessonEffects, LessonRegister, MemoryAdmin, MemoryBanks,
};
pub use stub::{StubStore, STUB_FILE};

pub type Result<T> = std::result::Result<T, MemoryError>;
