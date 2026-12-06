//! Waiting-for-input heuristic used by every PTY session.
//!
//! The ending line is compared, case-insensitively, to
//! `(\[y/n\]|\(y/n\)|password:|continue\?|press enter)`.
//! A match arms a 500 ms quiet timer. New output cancels it.
//! After the flag is up, the next output clears it.

use std::time::{Duration, Instant};

/// Quiet time required after a matching line before the flag is raised.
pub(crate) const INPUT_QUIET: Duration = Duration::from_millis(500);

const IDLE: Duration = Duration::from_secs(60);
const LINE_CAP: usize = 1024;
/// Shortest pattern (`[y/n]` / `(y/n)`). Shorter lines cannot match.
const MIN_PROMPT_LEN: usize = 5;

const PROMPTS: [&[u8]; 5] = [
    b"[y/n]",
    b"(y/n)",
    b"password:",
    b"continue?",
    b"press enter",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Esc {
    None,
    Start,
    Csi,
    Osc,
    OscEnd,
}

/// What the session should do after a chunk or a timer tick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Step {
    NeedsInput { reason: String },
    Resumed,
}

/// Line-oriented quiet detector. The session feeds it every PTY chunk.
#[derive(Debug)]
pub(crate) struct Detector {
    current: Vec<u8>,
    completed: Vec<u8>,
    /// `current` is an unfinished line (the bytes since the last newline).
    open: bool,
    pending_cr: bool,
    esc: Esc,
    flagged: bool,
    pending: Option<String>,
    quiet_since: Option<Instant>,
    quiet_elapsed: Option<Duration>,
}

impl Detector {
    pub(crate) fn new() -> Self {
        Self {
            current: Vec::new(),
            completed: Vec::new(),
            open: false,
            pending_cr: false,
            esc: Esc::None,
            flagged: false,
            pending: None,
            quiet_since: None,
            quiet_elapsed: None,
        }
    }

    pub(crate) fn needs_input(&self) -> bool {
        self.flagged
    }

    /// How long the matching line stayed quiet before the flag was raised.
    pub(crate) fn quiet_elapsed(&self) -> Option<Duration> {
        self.quiet_elapsed
    }

    pub(crate) fn has_deadline(&self) -> bool {
        self.quiet_since.is_some() && !self.flagged
    }

    pub(crate) fn time_until_due(&self, now: Instant) -> Duration {
        match self.quiet_since {
            Some(since) if !self.flagged => {
                INPUT_QUIET.saturating_sub(now.saturating_duration_since(since))
            }
            _ => IDLE,
        }
    }

    /// Ingest `chunk` at `now`. `Some(Resumed)` when this output clears the flag.
    pub(crate) fn push(&mut self, chunk: &[u8], now: Instant) -> Option<Step> {
        if chunk.is_empty() {
            return None;
        }
        let resumed = if self.flagged {
            self.flagged = false;
            self.pending = None;
            self.quiet_since = None;
            self.quiet_elapsed = None;
            true
        } else {
            false
        };
        self.ingest(chunk);
        self.sync_pending(now);
        resumed.then_some(Step::Resumed)
    }

    /// Raise the flag once the armed line has been quiet for [`INPUT_QUIET`].
    pub(crate) fn poll(&mut self, now: Instant) -> Option<Step> {
        if self.flagged {
            return None;
        }
        let since = self.quiet_since?;
        if now.saturating_duration_since(since) < INPUT_QUIET {
            return None;
        }
        let Some(reason) = self.pending.take() else {
            self.quiet_since = None;
            return None;
        };
        self.flagged = true;
        self.quiet_since = None;
        self.quiet_elapsed = Some(now.saturating_duration_since(since));
        Some(Step::NeedsInput { reason })
    }

    fn sync_pending(&mut self, now: Instant) {
        if self.flagged {
            return;
        }
        match matching_reason(self.ending_line()) {
            Some(reason) => {
                self.pending = Some(reason);
                self.quiet_since = Some(now);
            }
            None => {
                self.pending = None;
                self.quiet_since = None;
            }
        }
    }

    fn ending_line(&self) -> &[u8] {
        if self.open {
            &self.current
        } else {
            &self.completed
        }
    }

    fn ingest(&mut self, chunk: &[u8]) {
        for &byte in chunk {
            if (self.esc != Esc::None || byte == 0x1b) && self.consume_esc(byte) {
                continue;
            }
            self.ingest_plain(byte);
        }
    }

    fn ingest_plain(&mut self, byte: u8) {
        match byte {
            b'\r' => self.pending_cr = true,
            b'\n' => self.finish_line(),
            byte if byte < 0x20 || byte == 0x7f => self.pending_cr = false,
            byte => {
                if self.pending_cr {
                    self.current.clear();
                    self.pending_cr = false;
                    self.open = false;
                }
                if !self.open {
                    self.current.clear();
                    self.open = true;
                }
                self.current.push(byte);
                if self.current.len() > LINE_CAP {
                    let extra = self.current.len() - LINE_CAP;
                    self.current.drain(..extra);
                }
            }
        }
    }

    fn finish_line(&mut self) {
        self.completed.clear();
        if self.current.len() >= MIN_PROMPT_LEN {
            self.completed.extend_from_slice(&self.current);
        }
        self.current.clear();
        self.open = false;
        self.pending_cr = false;
    }

    /// Returns `true` when `byte` was part of an escape sequence.
    fn consume_esc(&mut self, byte: u8) -> bool {
        match self.esc {
            Esc::None => {
                if byte == 0x1b {
                    self.esc = Esc::Start;
                    true
                } else {
                    false
                }
            }
            Esc::Start => {
                self.esc = match byte {
                    b'[' => Esc::Csi,
                    b']' => Esc::Osc,
                    _ => Esc::None,
                };
                true
            }
            Esc::Csi => match byte {
                b'\n' | b'\r' => {
                    self.esc = Esc::None;
                    false
                }
                b'@'..=b'~' => {
                    self.esc = Esc::None;
                    true
                }
                _ => true,
            },
            Esc::Osc => {
                if byte == 0x07 || byte == 0x1b {
                    self.esc = if byte == 0x1b { Esc::OscEnd } else { Esc::None };
                    true
                } else if byte == b'\n' || byte == b'\r' {
                    self.esc = Esc::None;
                    false
                } else {
                    true
                }
            }
            Esc::OscEnd => {
                self.esc = if byte == b'\\' { Esc::None } else { Esc::Osc };
                true
            }
        }
    }
}

fn matching_reason(line: &[u8]) -> Option<String> {
    let trimmed = trim_ascii(line);
    if trimmed.len() < MIN_PROMPT_LEN {
        return None;
    }
    let matched = PROMPTS
        .iter()
        .any(|needle| contains_ignore_ascii_case(trimmed, needle));
    if !matched {
        return None;
    }
    Some(String::from_utf8_lossy(trimmed).into_owned())
}

fn trim_ascii(bytes: &[u8]) -> &[u8] {
    let start = bytes
        .iter()
        .position(|byte| !byte.is_ascii_whitespace())
        .unwrap_or(bytes.len());
    let end = bytes
        .iter()
        .rposition(|byte| !byte.is_ascii_whitespace())
        .map_or(0, |index| index + 1);
    if start >= end {
        &[]
    } else {
        &bytes[start..end]
    }
}

fn contains_ignore_ascii_case(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || haystack.len() < needle.len() {
        return false;
    }
    haystack.windows(needle.len()).any(|window| {
        window
            .iter()
            .zip(needle.iter())
            .all(|(hay, pat)| hay.eq_ignore_ascii_case(pat))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(base: Instant, ms: u64) -> Instant {
        base + Duration::from_millis(ms)
    }

    #[test]
    fn each_pattern_matches_at_500ms_and_keeps_the_line_case() {
        let lines = [
            "Overwrite? [Y/n]",
            "Proceed (Y/n)",
            "Password:",
            "Continue?",
            "Press Enter",
        ];
        for line in lines {
            let mut detector = Detector::new();
            let start = Instant::now();
            let bytes = format!("{line}\n");
            assert_eq!(detector.push(bytes.as_bytes(), start), None);
            assert_eq!(detector.poll(at(start, 499)), None, "{line}");
            assert!(!detector.needs_input(), "{line}");
            assert_eq!(
                detector.poll(at(start, 500)),
                Some(Step::NeedsInput {
                    reason: line.to_string()
                }),
                "{line}"
            );
            assert!(detector.needs_input(), "{line}");
            let quiet = detector.quiet_elapsed().expect("measured");
            assert!(quiet >= Duration::from_millis(500), "{line}: {quiet:?}");
            assert!(quiet < Duration::from_millis(501), "{line}: {quiet:?}");
        }
    }

    #[test]
    fn a_prompt_without_a_newline_is_still_the_ending_line() {
        let mut detector = Detector::new();
        let start = Instant::now();
        assert_eq!(detector.push(b"Password:", start), None);
        assert_eq!(detector.poll(at(start, 499)), None);
        assert_eq!(
            detector.poll(at(start, 500)),
            Some(Step::NeedsInput {
                reason: "Password:".into()
            })
        );
    }

    #[test]
    fn new_output_before_500ms_restarts_the_quiet_period() {
        let mut detector = Detector::new();
        let start = Instant::now();
        assert_eq!(detector.push(b"Continue?\n", start), None);
        assert_eq!(detector.push(b"still Continue?\n", at(start, 400)), None);
        assert_eq!(detector.poll(at(start, 800)), None);
        assert_eq!(
            detector.poll(at(start, 900)),
            Some(Step::NeedsInput {
                reason: "still Continue?".into()
            })
        );
    }

    #[test]
    fn ordinary_output_cancels_a_pending_prompt() {
        let mut detector = Detector::new();
        let start = Instant::now();
        detector.push(b"Continue?\n", start);
        detector.push(b"working\n", at(start, 100));
        assert_eq!(detector.poll(at(start, 700)), None);
        assert!(!detector.needs_input());
    }

    #[test]
    fn new_output_after_the_flag_clears_it() {
        let mut detector = Detector::new();
        let start = Instant::now();
        detector.push(b"Continue?\n", start);
        assert!(detector.poll(at(start, 500)).is_some());
        assert_eq!(
            detector.push(b"proceeding\n", at(start, 600)),
            Some(Step::Resumed)
        );
        assert!(!detector.needs_input());
        assert!(detector.quiet_elapsed().is_none());
        assert_eq!(detector.poll(at(start, 1_200)), None);
    }

    #[test]
    fn ordinary_output_never_arms_the_timer() {
        let mut detector = Detector::new();
        let start = Instant::now();
        assert_eq!(detector.push(b"build finished\n", start), None);
        assert_eq!(detector.poll(at(start, 2_000)), None);
        assert!(!detector.needs_input());
    }

    #[test]
    fn ansi_color_and_carriage_return_still_see_the_prompt() {
        let start = Instant::now();
        let mut colored = Detector::new();
        colored.push(b"\x1b[32mContinue?\x1b[0m\r\n", start);
        assert_eq!(
            colored.poll(at(start, 500)),
            Some(Step::NeedsInput {
                reason: "Continue?".into()
            })
        );

        let mut rewritten = Detector::new();
        rewritten.push(b"nope\rContinue?\n", start);
        assert_eq!(
            rewritten.poll(at(start, 500)),
            Some(Step::NeedsInput {
                reason: "Continue?".into()
            })
        );

        let mut crlf = Detector::new();
        crlf.push(b"Press Enter\r\n", start);
        assert_eq!(
            crlf.poll(at(start, 500)),
            Some(Step::NeedsInput {
                reason: "Press Enter".into()
            })
        );
    }
}
