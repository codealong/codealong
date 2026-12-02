//! Bounded, whole-line-clamped incremental JSONL file tailer shared across the engine (`turns`,
//! `ledger`, `search`, and harness record readers).
//!
//! Guarantees three invariants every JSONL tailer needs:
//! 1. **Whole-line clamping:** a partial trailing line without a terminating `\n` never advances
//!    the byte offset, so a line being written concurrently is read in full on the next pass.
//! 2. **Bounded memory:** a single line exceeding `max_line_bytes` (e.g., an inline base64 image)
//!    is drained without buffering the whole line in memory; if it is newline-terminated it is
//!    skipped cleanly and following lines still parse, while an incomplete oversized trailing line
//!    leaves the offset unchanged.
//! 3. **Truncation detection:** when `start_offset` exceeds the current file length, `tail_lines`
//!    signals `reset = true` and reads from offset `0`.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Seek, SeekFrom};
use std::path::Path;

/// Default maximum bytes buffered for a single JSONL line (16 MiB, matching `transcript::LINE_MAX`).
pub const MAX_LINE_BYTES: usize = 16 * 1024 * 1024;

/// Result of one incremental tail pass over a newline-delimited file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TailResult {
    /// New byte offset, always positioned immediately after the last complete `\n` consumed
    /// (or unchanged when no complete line was available).
    pub offset: u64,
    /// Number of complete bytes consumed during this pass (including skipped oversized lines).
    pub read: u64,
    /// File length observed on the open descriptor before reading.
    pub file_len: u64,
    /// True when the file was shorter than `start_offset` and reading restarted from byte 0.
    pub reset: bool,
    /// Number of complete lines skipped because they exceeded `max_line_bytes`.
    pub skipped_oversized: u64,
}

enum LineOutcome {
    /// Complete `\n`-terminated line within `max_bytes`.
    Line(usize),
    /// Complete `\n`-terminated line that exceeded `max_bytes` and was drained (`total_bytes`).
    Oversized(u64),
    /// Hit EOF before seeing `\n` (either empty EOF or an incomplete trailing write).
    Eof,
}

/// Reads one newline-terminated line from `reader` into `buf` without allowing `buf` to grow
/// past `max_bytes`. Returns `LineOutcome::Eof` if EOF is reached before `\n` so the caller
/// never advances past an incomplete trailing write.
fn read_line_capped(reader: &mut impl BufRead, buf: &mut Vec<u8>, max_bytes: usize) -> io::Result<LineOutcome> {
    buf.clear();
    let mut total: u64 = 0;
    let mut oversized = false;
    loop {
        let chunk = reader.fill_buf()?;
        if chunk.is_empty() {
            return Ok(LineOutcome::Eof);
        }
        let found = memchr::memchr(b'\n', chunk);
        let take = found.map_or(chunk.len(), |i| i + 1);
        total += take as u64;
        if !oversized {
            if buf.len() + take <= max_bytes {
                buf.extend_from_slice(&chunk[..take]);
            } else {
                buf.clear();
                oversized = true;
            }
        }
        reader.consume(take);
        if found.is_some() {
            return Ok(if oversized { LineOutcome::Oversized(total) } else { LineOutcome::Line(total as usize) });
        }
    }
}

/// An event delivered while tailing a newline-delimited file with [`tail_file`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TailEvent<'a> {
    /// The file was shorter than `start_offset` and reading rewound to byte `0`.
    /// Delivered before any lines from the rewound file so callers can reset parser state.
    Reset,
    /// One complete `\n`-terminated line within `max_line_bytes`.
    Line(&'a [u8]),
}

/// Incrementally tails complete `\n`-terminated lines from an already-opened `file` starting at
/// `start_offset`. If the file shrank below `start_offset`, delivers [`TailEvent::Reset`] before
/// rewinding to byte `0` so stateful parsers can reset on the exact descriptor being read.
pub fn tail_file(mut file: File, start_offset: u64, max_line_bytes: usize, mut on_event: impl FnMut(TailEvent<'_>)) -> io::Result<TailResult> {
    let file_len = file.metadata()?.len();
    let (mut offset, reset) = if start_offset > file_len {
        on_event(TailEvent::Reset);
        (0, true)
    } else {
        (start_offset, false)
    };
    let begin = offset;
    file.seek(SeekFrom::Start(offset))?;
    let mut reader = BufReader::with_capacity(256 * 1024, file);
    let mut buf = Vec::new();
    let mut skipped_oversized = 0;
    loop {
        match read_line_capped(&mut reader, &mut buf, max_line_bytes)? {
            LineOutcome::Line(n) => {
                offset += n as u64;
                on_event(TailEvent::Line(&buf));
            }
            LineOutcome::Oversized(n) => {
                offset += n;
                skipped_oversized += 1;
            }
            LineOutcome::Eof => break,
        }
    }
    Ok(TailResult { offset, read: offset - begin, file_len, reset, skipped_oversized })
}

/// Incrementally tails complete `\n`-terminated lines from `path` starting at `start_offset`
/// (restarting at `0` if the file shrank below `start_offset`). Calls `on_line` with each
/// complete line (including its trailing `\n`) whose length does not exceed `max_line_bytes`.
pub fn tail_whole_lines(path: &Path, start_offset: u64, max_line_bytes: usize, mut on_line: impl FnMut(&[u8])) -> io::Result<TailResult> {
    tail_file(File::open(path)?, start_offset, max_line_bytes, |ev| {
        if let TailEvent::Line(line) = ev {
            on_line(line);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn clamps_partial_trailing_line_and_resumes_cleanly_once_completed() {
        let dir = crate::fixtures::scratch("tailer-partial");
        let path = dir.join("log.jsonl");
        std::fs::write(&path, b"{\"a\":1}\n{\"b\":2").unwrap();

        let mut seen = Vec::new();
        let r1 = tail_whole_lines(&path, 0, MAX_LINE_BYTES, |line| seen.push(String::from_utf8_lossy(line).into_owned())).unwrap();
        assert_eq!(seen, vec!["{\"a\":1}\n"]);
        assert_eq!(r1.offset, 8);
        assert_eq!(r1.read, 8);
        assert!(!r1.reset);

        let mut f = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(b"}\n{\"c\":3}\n").unwrap();
        drop(f);

        seen.clear();
        let r2 = tail_whole_lines(&path, r1.offset, MAX_LINE_BYTES, |line| seen.push(String::from_utf8_lossy(line).into_owned())).unwrap();
        assert_eq!(seen, vec!["{\"b\":2}\n", "{\"c\":3}\n"]);
        assert_eq!(r2.offset, 24);
        assert_eq!(r2.read, 16);
        assert!(!r2.reset);
    }

    #[test]
    fn skips_oversized_complete_lines_without_losing_following_lines_or_partial_tail() {
        let dir = crate::fixtures::scratch("tailer-oversized");
        let path = dir.join("log.jsonl");
        let big = format!("{}\n", "x".repeat(200));
        let partial_big = "y".repeat(200);
        let content = format!("first\n{big}second\n{partial_big}");
        std::fs::write(&path, &content).unwrap();

        let mut seen = Vec::new();
        let r = tail_whole_lines(&path, 0, 64, |line| seen.push(String::from_utf8_lossy(line).into_owned())).unwrap();
        assert_eq!(seen, vec!["first\n", "second\n"]);
        assert_eq!(r.skipped_oversized, 1);
        // Offset stops strictly before the unterminated oversized trailing line.
        assert_eq!(r.offset, (6 + big.len() + 7) as u64);
    }

    #[test]
    fn drains_oversized_line_spanning_multiple_reader_buffers() {
        let dir = crate::fixtures::scratch("tailer-multibuf");
        let path = dir.join("log.jsonl");
        // Larger than 2x the 256 KiB BufReader capacity, with a cap > 256 KiB so the line both
        // fills across a buffer boundary and drains across subsequent buffer refills.
        let cap = 300 * 1024;
        let huge = format!("{}\n", "x".repeat(600 * 1024));
        let partial_huge = "y".repeat(600 * 1024);
        std::fs::write(&path, format!("before\n{huge}after\n{partial_huge}")).unwrap();

        let mut seen = Vec::new();
        let r1 = tail_whole_lines(&path, 0, cap, |line| seen.push(String::from_utf8_lossy(line).into_owned())).unwrap();
        assert_eq!(seen, vec!["before\n", "after\n"]);
        assert_eq!(r1.skipped_oversized, 1);
        let expected_offset = (7 + huge.len() + 6) as u64;
        assert_eq!(r1.offset, expected_offset);

        // Once the oversized trailing line finishes with '\n', the next pass drains it cleanly.
        let mut f = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(b"\nfinal\n").unwrap();
        drop(f);

        seen.clear();
        let r2 = tail_whole_lines(&path, r1.offset, cap, |line| seen.push(String::from_utf8_lossy(line).into_owned())).unwrap();
        assert_eq!(seen, vec!["final\n"]);
        assert_eq!(r2.skipped_oversized, 1);
        assert_eq!(r2.offset, std::fs::metadata(&path).unwrap().len());
    }

    #[test]
    fn restarts_from_zero_when_file_is_truncated() {
        let dir = crate::fixtures::scratch("tailer-truncate");
        let path = dir.join("log.jsonl");
        std::fs::write(&path, b"one\ntwo\nthree\n").unwrap();

        let r1 = tail_whole_lines(&path, 0, MAX_LINE_BYTES, |_| {}).unwrap();
        assert_eq!(r1.offset, 14);

        std::fs::write(&path, b"fresh\n").unwrap();
        let mut seen = Vec::new();
        let r2 = tail_whole_lines(&path, r1.offset, MAX_LINE_BYTES, |line| seen.push(String::from_utf8_lossy(line).into_owned())).unwrap();
        assert!(r2.reset);
        assert_eq!(seen, vec!["fresh\n"]);
        assert_eq!(r2.offset, 6);
    }

    #[test]
    fn tail_file_delivers_reset_event_before_rewound_lines() {
        let dir = crate::fixtures::scratch("tailer-on-reset");
        let path = dir.join("log.jsonl");
        std::fs::write(&path, b"new-first\n").unwrap();

        let mut events = Vec::new();
        let file = File::open(&path).unwrap();
        let r = tail_file(file, 100, MAX_LINE_BYTES, |ev| match ev {
            TailEvent::Reset => events.push("reset".to_string()),
            TailEvent::Line(line) => events.push(String::from_utf8_lossy(line).into_owned()),
        })
        .unwrap();
        assert!(r.reset);
        assert_eq!(r.file_len, 10);
        assert_eq!(events, vec!["reset", "new-first\n"]);
    }

    #[test]
    fn read_line_capped_bounds_buffer_capacity_across_multi_chunk_reads() {
        use std::io::Cursor;

        let cap = 64;
        let under_cap = format!("{}\n", "a".repeat(40));
        let over_cap = format!("{}\n", "b".repeat(1024));
        let after = "tail\n";
        let data = format!("{under_cap}{over_cap}{after}");
        let mut reader = BufReader::with_capacity(16, Cursor::new(data.as_bytes()));
        let mut buf = Vec::new();

        // A line under `cap` that still spans multiple 16-byte reader fills.
        match read_line_capped(&mut reader, &mut buf, cap).unwrap() {
            LineOutcome::Line(n) => {
                assert_eq!(n, under_cap.len());
                assert_eq!(buf, under_cap.as_bytes());
            }
            _ => panic!("expected complete line under cap"),
        }

        // An oversized line spanning many fills must drain without growing `buf` past `cap`.
        match read_line_capped(&mut reader, &mut buf, cap).unwrap() {
            LineOutcome::Oversized(n) => assert_eq!(n, over_cap.len() as u64),
            _ => panic!("expected oversized line"),
        }
        assert!(buf.is_empty());
        assert!(
            buf.capacity() <= cap * 2 && buf.capacity() < over_cap.len(),
            "buf capacity grew to {} bytes for cap {cap}; oversized line was buffered instead of drained",
            buf.capacity()
        );

        // Following line still reads cleanly after draining the oversized one.
        match read_line_capped(&mut reader, &mut buf, cap).unwrap() {
            LineOutcome::Line(n) => {
                assert_eq!(n, after.len());
                assert_eq!(buf, after.as_bytes());
            }
            _ => panic!("expected following line after oversized drain"),
        }
    }
}
