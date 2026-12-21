//! Reading the output files of steps and actions.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// How much of the end of a file is read for its last lines.
const TAIL_BYTES: u64 = 256 * 1024;

/// Removes terminal colour and cursor codes.
pub fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            match chars.peek() {
                Some('[') => {
                    chars.next();
                    // CSI: parameters, then one final byte in @..~.
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    // OSC: up to BEL or ESC \.
                    chars.next();
                    while let Some(c) = chars.next() {
                        if c == '\u{7}' {
                            break;
                        }
                        if c == '\u{1b}' {
                            chars.next();
                            break;
                        }
                    }
                }
                _ => {
                    chars.next();
                }
            }
        } else if c != '\r' {
            out.push(c);
        }
    }
    out
}

/// The last `n` lines of a file, without colour codes.
pub fn last_lines(path: &Path, n: usize) -> Vec<String> {
    let Ok(mut f) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let start = len.saturating_sub(TAIL_BYTES);
    if f.seek(SeekFrom::Start(start)).is_err() {
        return Vec::new();
    }
    let mut buf = Vec::new();
    if f.read_to_end(&mut buf).is_err() {
        return Vec::new();
    }
    let text = strip_ansi(&String::from_utf8_lossy(&buf));
    let mut lines: Vec<&str> = text.lines().collect();
    if start > 0 && !lines.is_empty() {
        lines.remove(0); // probably cut in half
    }
    while lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.pop();
    }
    let from = lines.len().saturating_sub(n);
    lines[from..].iter().map(|l| (*l).to_owned()).collect()
}

/// Reads what was appended to a file since `offset`, as text. Returns the text
/// and the new offset. A file that shrank (a restart emptied it) is read from
/// the start.
pub fn read_from(path: &Path, offset: u64) -> (String, u64) {
    let Ok(mut f) = std::fs::File::open(path) else {
        return (String::new(), offset);
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let from = if len < offset { 0 } else { offset };
    if f.seek(SeekFrom::Start(from)).is_err() {
        return (String::new(), offset);
    }
    let mut buf = Vec::new();
    let _ = f.take(4 * 1024 * 1024).read_to_end(&mut buf);
    let new = from + buf.len() as u64;
    (String::from_utf8_lossy(&buf).into_owned(), new)
}

/// Whether the file's text, without colour codes, contains `needle`.
pub fn contains(path: &Path, needle: &str) -> bool {
    let (text, _) = read_from(path, 0);
    strip_ansi(&text).contains(needle)
}

/// A one-line result from a test runner's output, when it prints a summary
/// Portplane knows: Vitest, Jest, Playwright, `cargo test`, `go test`.
pub fn test_summary(lines: &[String]) -> Option<String> {
    for line in lines.iter().rev() {
        let l = line.trim();
        // Vitest: "Tests  2 failed | 126 passed (128)"
        if let Some(rest) = l.strip_prefix("Tests ")
            && (rest.contains("passed") || rest.contains("failed"))
        {
            return Some(rest.trim().replace(" | ", ", "));
        }
        // Jest: "Tests:       2 failed, 126 passed, 128 total"
        if let Some(rest) = l.strip_prefix("Tests:") {
            return Some(rest.trim().to_owned());
        }
        // cargo test: "test result: ok. 38 passed; 0 failed; ..."
        if let Some(rest) = l.strip_prefix("test result:") {
            let rest = rest
                .trim()
                .trim_start_matches("ok.")
                .trim_start_matches("FAILED.");
            let parts: Vec<&str> = rest.split(';').take(2).map(str::trim).collect();
            return Some(parts.join(", "));
        }
        // Playwright: "14 passed (1.2m)" / "2 failed"
        let words: Vec<&str> = l.split_whitespace().collect();
        if words.len() >= 2
            && words[0].parse::<u32>().is_ok()
            && (words[1] == "passed" || words[1] == "failed")
        {
            return Some(format!("{} {}", words[0], words[1]));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_colours() {
        assert_eq!(
            strip_ansi("\u{1b}[32mready\u{1b}[0m in 3ms\r"),
            "ready in 3ms"
        );
        assert_eq!(
            strip_ansi("\u{1b}]8;;http://x\u{7}link\u{1b}]8;;\u{7}"),
            "link"
        );
    }

    #[test]
    fn tails_and_reads_on() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.log");
        std::fs::write(&p, "one\ntwo\n\u{1b}[31mthree\u{1b}[0m\n\n").unwrap();
        assert_eq!(last_lines(&p, 2), vec!["two", "three"]);
        let (t, off) = read_from(&p, 0);
        assert!(t.starts_with("one"));
        std::fs::write(&p, "new\n").unwrap();
        let (t, _) = read_from(&p, off);
        assert_eq!(t, "new\n");
        assert!(contains(&p, "new"));
        assert!(last_lines(&dir.path().join("none"), 3).is_empty());
    }

    #[test]
    fn summaries() {
        let s = |v: &[&str]| test_summary(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(
            s(&[
                " Test Files  3 passed (3)",
                "      Tests  2 failed | 126 passed (128)"
            ])
            .unwrap(),
            "2 failed, 126 passed (128)"
        );
        assert_eq!(
            s(&["Tests:       2 failed, 126 passed, 128 total"]).unwrap(),
            "2 failed, 126 passed, 128 total"
        );
        assert_eq!(
            s(&["test result: ok. 38 passed; 0 failed; 0 ignored"]).unwrap(),
            "38 passed, 0 failed"
        );
        assert_eq!(s(&["  14 passed (1.2m)"]).unwrap(), "14 passed");
        assert_eq!(s(&["nothing here"]), None);
    }
}
