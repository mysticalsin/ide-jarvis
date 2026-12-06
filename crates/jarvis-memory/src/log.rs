//! Fold of the append-only lesson log.
//!
//! The log is the record. Replaying it rebuilds the lesson and the baseline
//! counts. A line that skips a count, repeats a sequence, or records a second
//! snapshot is rejected.

use crate::model::{Lesson, LessonLogEntry, LessonLogKind, LessonStatus, MemoryError};
use crate::Result;

/// Lesson rebuilt from the log, plus the baseline counts those lines record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldedLesson {
    pub lesson: Lesson,
    pub before_observations: u32,
    pub before_failures: u32,
}

pub fn fold(entries: &[LessonLogEntry]) -> Result<FoldedLesson> {
    let Some(first) = entries.first() else {
        return Err(MemoryError::Corrupt {
            reason: "lesson log is empty".to_owned(),
        });
    };
    if first.seq == 0 {
        return Err(MemoryError::Corrupt {
            reason: "lesson log sequence starts at 1".to_owned(),
        });
    }
    let LessonLogKind::Recorded { lesson } = &first.kind else {
        return Err(MemoryError::Corrupt {
            reason: "lesson log does not start with the recorded lesson".to_owned(),
        });
    };
    if first.lesson_id != lesson.id {
        return Err(MemoryError::Corrupt {
            reason: "recorded lesson id does not match the log line".to_owned(),
        });
    }
    let mut current = lesson.as_ref().clone();
    let mut before_observations = 0_u32;
    let mut before_failures = 0_u32;
    let mut last_seq = first.seq;
    for entry in entries.iter().skip(1) {
        if entry.seq <= last_seq {
            return Err(MemoryError::Corrupt {
                reason: "lesson log sequence is not increasing".to_owned(),
            });
        }
        last_seq = entry.seq;
        if entry.lesson_id != current.id {
            return Err(MemoryError::Corrupt {
                reason: "lesson log mixes two lesson ids".to_owned(),
            });
        }
        match &entry.kind {
            LessonLogKind::Recorded { .. } => {
                return Err(MemoryError::Corrupt {
                    reason: "lesson log records the lesson twice".to_owned(),
                });
            }
            LessonLogKind::Baseline {
                failure_happened,
                before_observations: next_observations,
                before_failures: next_failures,
            } => {
                let expect_observations = before_observations.saturating_add(1);
                let expect_failures = before_failures.saturating_add(u32::from(*failure_happened));
                if *next_observations != expect_observations || *next_failures != expect_failures {
                    return Err(MemoryError::Corrupt {
                        reason: "baseline counters do not follow the log".to_owned(),
                    });
                }
                if *next_failures > *next_observations {
                    return Err(MemoryError::Corrupt {
                        reason: "baseline failures exceed observations".to_owned(),
                    });
                }
                before_observations = *next_observations;
                before_failures = *next_failures;
            }
            LessonLogKind::InPrompt {
                failure_happened,
                observations,
                failures_in_prompt,
                status,
                version,
            } => {
                let expect_observations = current.observations.saturating_add(1);
                let expect_failures = current
                    .failures_in_prompt
                    .saturating_add(u32::from(*failure_happened));
                if *observations != expect_observations || *failures_in_prompt != expect_failures {
                    return Err(MemoryError::Corrupt {
                        reason: "in-prompt counters do not follow the log".to_owned(),
                    });
                }
                if *failures_in_prompt > *observations {
                    return Err(MemoryError::Corrupt {
                        reason: "in-prompt failures exceed observations".to_owned(),
                    });
                }
                let retracted =
                    *status == LessonStatus::Retracted && current.status != LessonStatus::Retracted;
                if retracted {
                    if *version != current.version.saturating_add(1) {
                        return Err(MemoryError::Corrupt {
                            reason: "retraction did not advance the lesson version".to_owned(),
                        });
                    }
                } else if *status != current.status || *version != current.version {
                    return Err(MemoryError::Corrupt {
                        reason: "in-prompt line changed the lesson without a retraction".to_owned(),
                    });
                }
                current.observations = *observations;
                current.failures_in_prompt = *failures_in_prompt;
                current.status = *status;
                current.version = *version;
            }
        }
    }
    Ok(FoldedLesson {
        lesson: current,
        before_observations,
        before_failures,
    })
}
