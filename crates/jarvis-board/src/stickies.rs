//! Sticky notes on the board.
//!
//! Notes are an append-only log of their own. Folding that log is the board
//! overlay. A note never enters the card lane machine and never moves a card.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_NOTES: usize = 12;
pub const MAX_TEXT: usize = 280;
pub const MAX_OFFSET: f64 = 72.0;

const TONES: [StickyTone; 4] = [
    StickyTone::Wait,
    StickyTone::Accent,
    StickyTone::Pass,
    StickyTone::Ink,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StickyTone {
    Wait,
    Accent,
    Pass,
    Ink,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StickyNote {
    pub id: String,
    pub text: String,
    pub x: f64,
    pub y: f64,
    pub tone: StickyTone,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum StickyOp {
    Place {
        note_id: String,
        text: String,
        x: f64,
        y: f64,
        tone: StickyTone,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        card_id: Option<String>,
    },
    Move {
        note_id: String,
        x: f64,
        y: f64,
    },
    Edit {
        note_id: String,
        text: String,
    },
    Remove {
        note_id: String,
    },
}

/// One accepted change. The file is append-only; folding it rebuilds the overlay.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StickyRecord {
    pub id: String,
    pub seq: u64,
    pub ts_ms: i64,
    pub org_id: String,
    pub project_id: String,
    pub op: StickyOp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StickyError {
    Empty,
    Full,
    Missing,
    BadCard,
    Unknown,
}

impl std::fmt::Display for StickyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StickyError::Empty => write!(f, "empty"),
            StickyError::Full => write!(f, "full"),
            StickyError::Missing => write!(f, "missing"),
            StickyError::BadCard => write!(f, "bad card"),
            StickyError::Unknown => write!(f, "unknown command"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ProjectStickies {
    notes: Vec<StickyNote>,
    next_seq: u64,
}

impl ProjectStickies {
    pub fn notes(&self) -> &[StickyNote] {
        &self.notes
    }

    /// Replay records for one project. `seq` order wins over file order.
    pub fn fold(records: &[StickyRecord]) -> Result<Self, String> {
        let mut ordered: Vec<&StickyRecord> = records.iter().collect();
        ordered.sort_by_key(|record| record.seq);
        let mut seen_seq = BTreeSet::new();
        let mut board = ProjectStickies::default();
        for record in ordered {
            if !seen_seq.insert(record.seq) {
                return Err(format!("duplicate sticky seq {}", record.seq));
            }
            board
                .apply_stored(record)
                .map_err(|err| format!("sticky seq {}: {err}", record.seq))?;
            board.next_seq = record.seq.saturating_add(1);
        }
        Ok(board)
    }

    pub fn place(
        &mut self,
        text: &str,
        ts_ms: i64,
        org_id: &str,
        project_id: &str,
        card_id: Option<&str>,
    ) -> Result<StickyRecord, StickyError> {
        let text = trim_text(text);
        if text.is_empty() {
            return Err(StickyError::Empty);
        }
        if self.notes.len() >= MAX_NOTES {
            return Err(StickyError::Full);
        }
        let card_id = normalize_card(card_id)?;
        let index = self.notes.len();
        let note = StickyNote {
            id: next_id(&self.notes, ts_ms),
            text,
            x: clamp_offset(4.0 + (index % 4) as f64 * 18.0),
            y: clamp_offset(8.0 + (index % 3) as f64 * 20.0),
            tone: TONES[index % TONES.len()],
            card_id,
        };
        let op = StickyOp::Place {
            note_id: note.id.clone(),
            text: note.text.clone(),
            x: note.x,
            y: note.y,
            tone: note.tone,
            card_id: note.card_id.clone(),
        };
        self.notes.push(note);
        Ok(self.record(ts_ms, org_id, project_id, op))
    }

    pub fn move_note(
        &mut self,
        note_id: &str,
        x: f64,
        y: f64,
        ts_ms: i64,
        org_id: &str,
        project_id: &str,
    ) -> Result<StickyRecord, StickyError> {
        let note = self
            .notes
            .iter_mut()
            .find(|note| note.id == note_id)
            .ok_or(StickyError::Missing)?;
        note.x = clamp_offset(x);
        note.y = clamp_offset(y);
        let op = StickyOp::Move {
            note_id: note_id.to_owned(),
            x: note.x,
            y: note.y,
        };
        Ok(self.record(ts_ms, org_id, project_id, op))
    }

    pub fn edit(
        &mut self,
        note_id: &str,
        text: &str,
        ts_ms: i64,
        org_id: &str,
        project_id: &str,
    ) -> Result<StickyRecord, StickyError> {
        let text = trim_text(text);
        if text.is_empty() {
            return Err(StickyError::Empty);
        }
        let note = self
            .notes
            .iter_mut()
            .find(|note| note.id == note_id)
            .ok_or(StickyError::Missing)?;
        note.text = text.clone();
        let op = StickyOp::Edit {
            note_id: note_id.to_owned(),
            text,
        };
        Ok(self.record(ts_ms, org_id, project_id, op))
    }

    pub fn remove(
        &mut self,
        note_id: &str,
        ts_ms: i64,
        org_id: &str,
        project_id: &str,
    ) -> Result<StickyRecord, StickyError> {
        if !self.notes.iter().any(|note| note.id == note_id) {
            return Err(StickyError::Missing);
        }
        self.notes.retain(|note| note.id != note_id);
        Ok(self.record(
            ts_ms,
            org_id,
            project_id,
            StickyOp::Remove {
                note_id: note_id.to_owned(),
            },
        ))
    }

    fn record(&mut self, ts_ms: i64, org_id: &str, project_id: &str, op: StickyOp) -> StickyRecord {
        let seq = self.next_seq.max(1);
        self.next_seq = seq.saturating_add(1);
        StickyRecord {
            id: format!("{project_id}#{seq}"),
            seq,
            ts_ms,
            org_id: org_id.to_owned(),
            project_id: project_id.to_owned(),
            op,
        }
    }

    fn apply_stored(&mut self, record: &StickyRecord) -> Result<(), StickyError> {
        match &record.op {
            StickyOp::Place {
                note_id,
                text,
                x,
                y,
                tone,
                card_id,
            } => {
                if self.notes.len() >= MAX_NOTES {
                    return Err(StickyError::Full);
                }
                if self.notes.iter().any(|note| note.id == *note_id) {
                    return Err(StickyError::Missing);
                }
                self.notes.push(StickyNote {
                    id: note_id.clone(),
                    text: text.clone(),
                    x: *x,
                    y: *y,
                    tone: *tone,
                    card_id: card_id.clone(),
                });
                Ok(())
            }
            StickyOp::Move { note_id, x, y } => {
                let note = self
                    .notes
                    .iter_mut()
                    .find(|note| note.id == *note_id)
                    .ok_or(StickyError::Missing)?;
                note.x = *x;
                note.y = *y;
                Ok(())
            }
            StickyOp::Edit { note_id, text } => {
                let note = self
                    .notes
                    .iter_mut()
                    .find(|note| note.id == *note_id)
                    .ok_or(StickyError::Missing)?;
                note.text = text.clone();
                Ok(())
            }
            StickyOp::Remove { note_id } => {
                if !self.notes.iter().any(|note| note.id == *note_id) {
                    return Err(StickyError::Missing);
                }
                self.notes.retain(|note| note.id != *note_id);
                Ok(())
            }
        }
    }
}

pub fn clamp_offset(value: f64) -> f64 {
    if !value.is_finite() {
        return 0.0;
    }
    value.clamp(0.0, MAX_OFFSET)
}

pub fn parse_log(input: &str) -> Result<Vec<StickyRecord>, String> {
    let mut records = Vec::new();
    for (index, line) in input.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let record = serde_json::from_str::<StickyRecord>(line)
            .map_err(|err| format!("line {}: {err}", index + 1))?;
        records.push(record);
    }
    Ok(records)
}

pub fn project_logs(records: &[StickyRecord]) -> Result<BTreeMap<String, ProjectStickies>, String> {
    let mut grouped: BTreeMap<String, Vec<StickyRecord>> = BTreeMap::new();
    for record in records {
        grouped
            .entry(record.project_id.clone())
            .or_default()
            .push(record.clone());
    }
    grouped
        .into_iter()
        .map(|(project, rows)| Ok((project, ProjectStickies::fold(&rows)?)))
        .collect()
}

fn trim_text(text: &str) -> String {
    let trimmed = text.trim();
    trimmed.chars().take(MAX_TEXT).collect()
}

fn normalize_card(card_id: Option<&str>) -> Result<Option<String>, StickyError> {
    let Some(raw) = card_id else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let mut chars = trimmed.chars();
    let Some(first) = chars.next() else {
        return Ok(None);
    };
    if !first.is_ascii_alphanumeric() {
        return Err(StickyError::BadCard);
    }
    let mut count = 1;
    for ch in chars {
        count += 1;
        if count > 64 || !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '-') {
            return Err(StickyError::BadCard);
        }
    }
    Ok(Some(trimmed.to_owned()))
}

fn next_id(notes: &[StickyNote], now_ms: i64) -> String {
    let taken: BTreeSet<&str> = notes.iter().map(|note| note.id.as_str()).collect();
    let mut index = notes.len();
    loop {
        let id = format!("note-{now_ms}-{index}");
        if !taken.contains(id.as_str()) {
            return id;
        }
        index += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn replay(records: &[StickyRecord]) -> ProjectStickies {
        let encoded = records
            .iter()
            .map(|record| serde_json::to_string(record).expect("record json"))
            .collect::<Vec<_>>()
            .join("\n");
        let parsed = parse_log(&encoded).expect("parse");
        ProjectStickies::fold(&parsed).expect("fold")
    }

    #[test]
    fn place_edit_move_and_remove_replay_to_the_same_notes() {
        let mut live = ProjectStickies::default();
        let placed = live
            .place("  hold the merge  ", 10, "amaris", "alpha", Some("ship"))
            .expect("place");
        let id = match &placed.op {
            StickyOp::Place { note_id, .. } => note_id.clone(),
            _ => panic!("place op"),
        };
        let moved = live
            .move_note(&id, 120.0, -4.0, 11, "amaris", "alpha")
            .expect("move");
        let edited = live
            .edit(&id, " hold the merge today ", 12, "amaris", "alpha")
            .expect("edit");
        let folded = replay(&[placed.clone(), moved.clone(), edited.clone()]);
        assert_eq!(folded.notes().len(), 1);
        assert_eq!(folded.notes()[0].text, "hold the merge today");
        assert_eq!(folded.notes()[0].x, MAX_OFFSET);
        assert_eq!(folded.notes()[0].y, 0.0);
        assert_eq!(folded.notes()[0].card_id.as_deref(), Some("ship"));
        let removed = live.remove(&id, 13, "amaris", "alpha").expect("remove");
        let gone = replay(&[placed, moved, edited, removed]);
        assert!(gone.notes().is_empty());
    }

    #[test]
    fn empty_text_is_rejected_and_the_log_is_unchanged() {
        let mut live = ProjectStickies::default();
        let err = live
            .place("   ", 1, "amaris", "alpha", None)
            .expect_err("blank");
        assert_eq!(err, StickyError::Empty);
        assert!(live.notes().is_empty());
        assert_eq!(live.next_seq, 0);
        let placed = live
            .place("keep", 2, "amaris", "alpha", None)
            .expect("place");
        let before = live.notes().to_vec();
        let err = live
            .edit(before[0].id.as_str(), " \n ", 3, "amaris", "alpha")
            .expect_err("blank edit");
        assert_eq!(err, StickyError::Empty);
        assert_eq!(live.notes(), before.as_slice());
        let _ = placed;
    }

    #[test]
    fn the_overlay_keeps_at_most_12_notes() {
        let mut live = ProjectStickies::default();
        for index in 0..MAX_NOTES {
            live.place(
                &format!("note {index}"),
                index as i64,
                "amaris",
                "alpha",
                None,
            )
            .expect("place");
        }
        let err = live
            .place("one more", 99, "amaris", "alpha", None)
            .expect_err("full");
        assert_eq!(err, StickyError::Full);
        assert_eq!(live.notes().len(), MAX_NOTES);
    }

    #[test]
    fn a_note_longer_than_280_characters_is_trimmed() {
        let mut live = ProjectStickies::default();
        let text = "x".repeat(MAX_TEXT + 40);
        live.place(&text, 1, "amaris", "alpha", None)
            .expect("place");
        assert_eq!(live.notes()[0].text.len(), MAX_TEXT);
    }

    #[test]
    fn moving_a_note_clamps_it_onto_the_board() {
        assert_eq!(clamp_offset(f64::NAN), 0.0);
        let mut live = ProjectStickies::default();
        let placed = live
            .place("pin", 1, "amaris", "alpha", None)
            .expect("place");
        let id = match placed.op {
            StickyOp::Place { note_id, .. } => note_id,
            _ => panic!("place"),
        };
        live.move_note(&id, 120.0, -4.0, 2, "amaris", "alpha")
            .expect("move");
        assert_eq!(live.notes()[0].x, MAX_OFFSET);
        assert_eq!(live.notes()[0].y, 0.0);
    }

    #[test]
    fn notes_for_one_project_do_not_appear_on_another() {
        let mut alpha = ProjectStickies::default();
        let mut beta = ProjectStickies::default();
        let left = alpha
            .place("alpha note", 1, "amaris", "alpha", None)
            .expect("alpha");
        let right = beta
            .place("beta note", 1, "amaris", "beta", None)
            .expect("beta");
        let logs = project_logs(&[left, right]).expect("logs");
        assert_eq!(logs["alpha"].notes()[0].text, "alpha note");
        assert_eq!(logs["beta"].notes()[0].text, "beta note");
        assert_eq!(logs["alpha"].notes().len(), 1);
    }

    #[test]
    fn a_bad_card_id_is_rejected() {
        let mut live = ProjectStickies::default();
        let err = live
            .place("note", 1, "amaris", "alpha", Some("../x"))
            .expect_err("card");
        assert_eq!(err, StickyError::BadCard);
        assert!(live.notes().is_empty());
    }
}
