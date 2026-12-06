//! Line-capped scrollback.
//!
//! Chunks share the caller's [`Bytes`] allocation and old lines are dropped
//! as soon as the cap is passed. A multi-megabyte stream therefore leaves
//! only the newest lines resident.

use bytes::Bytes;
use std::collections::VecDeque;

use crate::SCROLLBACK_LINES;

struct Chunk {
    data: Bytes,
    newlines: usize,
}

pub(crate) struct Scrollback {
    chunks: VecDeque<Chunk>,
    lines: usize,
    partial: Vec<u8>,
    max_lines: usize,
}

impl Scrollback {
    pub(crate) fn new() -> Self {
        Self::with_limit(SCROLLBACK_LINES)
    }

    fn with_limit(max_lines: usize) -> Self {
        Self {
            chunks: VecDeque::new(),
            lines: 0,
            partial: Vec::new(),
            max_lines,
        }
    }

    /// Completed lines from this push, without the newline. A trailing partial
    /// stays in memory until a later push or [`Self::partial_line`].
    pub(crate) fn push(&mut self, mut data: Bytes) -> Vec<String> {
        let mut lines = Vec::new();
        while !data.is_empty() {
            if !self.partial.is_empty() {
                if let Some(pos) = data.iter().position(|byte| *byte == b'\n') {
                    self.partial.extend_from_slice(&data[..=pos]);
                    let line = Bytes::from(std::mem::take(&mut self.partial));
                    lines.extend(decode_lines(&line));
                    self.push_chunk(line, 1);
                    data = data.slice(pos + 1..);
                    continue;
                }
                self.partial.extend_from_slice(&data);
                return lines;
            }

            let Some(last) = data.iter().rposition(|byte| *byte == b'\n') else {
                self.partial.extend_from_slice(&data);
                return lines;
            };
            let complete = data.slice(..last + 1);
            let newlines = count_newlines(&complete);
            lines.extend(decode_lines(&complete));
            let rest = data.slice(last + 1..);
            self.push_chunk(complete, newlines);
            if rest.is_empty() {
                return lines;
            }
            self.partial.extend_from_slice(&rest);
            return lines;
        }
        lines
    }

    /// The unfinished line, if the child has not written a newline yet.
    pub(crate) fn partial_line(&self) -> Option<String> {
        if self.partial.is_empty() {
            None
        } else {
            Some(String::from_utf8_lossy(&self.partial).into_owned())
        }
    }

    fn push_chunk(&mut self, data: Bytes, newlines: usize) {
        if newlines == 0 || data.is_empty() {
            return;
        }
        self.lines += newlines;
        self.chunks.push_back(Chunk { data, newlines });
        self.trim();
    }

    fn trim(&mut self) {
        while self.lines > self.max_lines {
            let before = self.lines;
            let drop_n = self.lines - self.max_lines;
            let Some(front_newlines) = self.chunks.front().map(|chunk| chunk.newlines) else {
                self.lines = 0;
                break;
            };
            if front_newlines <= drop_n {
                let chunk = self.chunks.pop_front().expect("front chunk");
                self.lines -= chunk.newlines;
            } else {
                let chunk = self.chunks.pop_front().expect("front chunk");
                let start = split_after_lines(&chunk.data, drop_n);
                self.chunks.push_front(Chunk {
                    data: chunk.data.slice(start..),
                    newlines: chunk.newlines - drop_n,
                });
                self.lines -= drop_n;
            }
            if self.lines >= before {
                break;
            }
        }
    }

    pub(crate) fn snapshot(&self) -> Bytes {
        let mut out = Vec::new();
        for chunk in &self.chunks {
            out.extend_from_slice(&chunk.data);
        }
        out.extend_from_slice(&self.partial);
        Bytes::from(out)
    }

    /// Case-insensitive substring search over the retained lines.
    /// `limit` caps the hit list; further matches set the bool.
    pub(crate) fn search(&self, query: &str, limit: usize) -> (Vec<(usize, String)>, bool) {
        let needle = query.trim();
        if needle.is_empty() || limit == 0 {
            return (Vec::new(), false);
        }
        let needle = needle.to_ascii_lowercase();
        let snapshot = self.snapshot();
        let text = String::from_utf8_lossy(&snapshot);
        let mut hits = Vec::new();
        let mut truncated = false;
        for (index, line) in text.split('\n').enumerate() {
            let cleaned = line.trim_end_matches('\r');
            if cleaned.to_ascii_lowercase().contains(&needle) {
                if hits.len() == limit {
                    truncated = true;
                    break;
                }
                hits.push((index + 1, cleaned.to_owned()));
            }
        }
        (hits, truncated)
    }
}

fn count_newlines(data: &[u8]) -> usize {
    data.iter().filter(|byte| **byte == b'\n').count()
}

/// Lines in a buffer that ends with `\n`. The empty piece after that newline
/// is the terminator, not a stored line. A blank line in the middle is kept
/// so archive line numbers stay aligned with the stream.
fn decode_lines(data: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(data);
    let mut lines: Vec<String> = text
        .split('\n')
        .map(|line| line.trim_end_matches('\r').to_owned())
        .collect();
    if lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    lines
}

fn split_after_lines(data: &[u8], lines: usize) -> usize {
    let mut seen = 0usize;
    for (index, byte) in data.iter().enumerate() {
        if *byte == b'\n' {
            seen += 1;
            if seen == lines {
                return index + 1;
            }
        }
    }
    debug_assert_eq!(seen, lines, "chunk newline count did not match its bytes");
    data.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_lines(bytes: &[u8]) -> Vec<String> {
        String::from_utf8_lossy(bytes)
            .split('\n')
            .map(|line| line.trim_end_matches('\r').to_string())
            .filter(|line| !line.is_empty())
            .collect()
    }

    #[test]
    fn keeps_the_last_10000_lines_and_drops_the_rest() {
        let mut scrollback = Scrollback::with_limit(10_000);
        let mut pending = Vec::new();
        let mut pushed = 0usize;
        for n in 1..=12_000 {
            let line = format!("{n}\n");
            pending.extend_from_slice(line.as_bytes());
            if pending.len() >= 1024 {
                pushed += pending.len();
                scrollback.push(Bytes::from(std::mem::take(&mut pending)));
            }
        }
        if !pending.is_empty() {
            pushed += pending.len();
            scrollback.push(Bytes::from(pending));
        }

        let snap = scrollback.snapshot();
        let lines = text_lines(&snap);
        assert_eq!(lines.len(), 10_000);
        assert_eq!(lines[0], "2001");
        assert_eq!(lines[1], "2002");
        assert_eq!(lines[9_999], "12000");
        assert!(snap.len() < pushed);
    }

    #[test]
    fn search_is_case_insensitive_and_a_blank_query_matches_nothing() {
        let mut scrollback = Scrollback::with_limit(10);
        scrollback.push(Bytes::from_static(b"Hello NEEDLE\r\n"));
        scrollback.push(Bytes::from_static(b"other\n"));
        let (hits, truncated) = scrollback.search("needle", 10);
        assert!(!truncated);
        assert_eq!(hits, vec![(1, "Hello NEEDLE".to_string())]);
        let (none, also) = scrollback.search("   ", 10);
        assert!(none.is_empty());
        assert!(!also);
    }

    #[test]
    fn a_line_split_across_pushes_is_one_line() {
        let mut scrollback = Scrollback::with_limit(10);
        assert!(scrollback.push(Bytes::from_static(b"12")).is_empty());
        assert_eq!(scrollback.partial_line().as_deref(), Some("12"));
        let lines = scrollback.push(Bytes::from_static(b"3\r\n4\r\n"));
        assert_eq!(lines, vec!["123".to_string(), "4".to_string()]);
        let stored = text_lines(&scrollback.snapshot());
        assert_eq!(stored, vec!["123".to_string(), "4".to_string()]);
    }
}
