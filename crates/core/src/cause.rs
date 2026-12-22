//! Why a step failed, in a sentence, when its output says it in a way
//! Treehost knows. Nothing when it is not sure: a wrong reason costs more time
//! than none.

use crate::state::Failure;

/// The cause of a failure, from the way it ended and the last lines of its
/// output. It completes "web did not start: …".
pub fn cause(reason: &Failure, lines: &[String]) -> Option<String> {
    let text: Vec<String> = lines.iter().map(|l| plain(l)).collect();
    let find = |f: &dyn Fn(&str) -> Option<String>| text.iter().rev().find_map(|l| f(l));

    // The most telling lines first.
    if let Some(port) = find(&port_in_use) {
        return Some(if port.is_empty() {
            "its port is already in use".into()
        } else {
            format!("port {port} is already in use")
        });
    }
    if let Some(m) = find(&missing_module) {
        return Some(format!("the package {m} is not installed"));
    }
    if let Some(v) = find(&missing_variable) {
        return Some(format!("the variable {v} is not set"));
    }
    if let Some(p) = find(&refused) {
        return Some(format!("nothing answers on port {p}, which it needs"));
    }
    if text
        .iter()
        .any(|l| l.contains("ERR_PNPM_OUTDATED_LOCKFILE") || l.contains("npm ci` can only install"))
    {
        return Some("the lockfile does not match package.json".into());
    }
    if let Some(s) = find(&missing_script) {
        return Some(format!("package.json has no script {s}"));
    }
    if let Some(c) = find(&missing_command) {
        return Some(format!("the command {c} was not found"));
    }
    match reason {
        Failure::Exited {
            code: Some(127), ..
        } => Some("a command it runs was not found".into()),
        Failure::Exited {
            code: Some(126), ..
        } => Some("a file it runs is not executable".into()),
        _ => None,
    }
}

/// The part of a failed step's output worth showing: from its last error line
/// on, without what the package manager repeats after it.
pub fn telling(lines: &[String], n: usize) -> Vec<String> {
    let text: Vec<String> = lines.iter().map(|l| plain(l)).collect();
    let noise = |l: &str| {
        let l = l.trim();
        l.is_empty()
            || [
                "npm error",
                "npm ERR!",
                "npm verb",
                "Node.js v",
                "error Command failed",
            ]
            .iter()
            .any(|p| l.starts_with(p))
            || l.contains("ELIFECYCLE")
            || l.contains("ERR_PNPM_RECURSIVE_RUN_FIRST_FAIL")
            || l.starts_with("info Visit https://yarnpkg.com")
    };
    let end = text.iter().rposition(|l| !noise(l)).map_or(0, |i| i + 1);
    if end == 0 {
        // Nothing but the package manager's words: they are the reason.
        return lines[lines.len().saturating_sub(n)..].to_vec();
    }
    let error = text[..end]
        .iter()
        .rposition(|l| l.contains("Error:") || (l.contains("Error [") && l.contains("]:")));
    let last = end.saturating_sub(n);
    let mut from = error.map_or(last, |e| e.min(last));
    while from < end && text[from].trim().is_empty() {
        from += 1;
    }
    lines[from..(from + n).min(end)].to_vec()
}

/// Without colour codes.
fn plain(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut it = line.chars();
    while let Some(c) = it.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        if it.next() == Some('[') {
            for d in it.by_ref() {
                if d.is_ascii_alphabetic() {
                    break;
                }
            }
        }
    }
    out
}

/// The digits right after `at` in `s`.
fn digits(s: &str) -> Option<String> {
    let d: String = s.chars().take_while(char::is_ascii_digit).collect();
    (!d.is_empty() && d.len() <= 5).then_some(d)
}

/// The port that ends the last address in a line: `127.0.0.1:3000`, `:::3000`.
fn last_port(l: &str) -> Option<String> {
    l.rmatch_indices(':').find_map(|(i, _)| digits(&l[i + 1..]))
}

fn port_in_use(l: &str) -> Option<String> {
    let low = l.to_lowercase();
    if low.contains("eaddrinuse")
        || low.contains("address already in use")
        || low.contains("only one usage of each socket address")
    {
        return Some(last_port(l).unwrap_or_default());
    }
    // "Port 3000 is in use", "Port 3000 is already allocated"
    let i = low.find("port ")?;
    let port = digits(&low[i + 5..])?;
    let rest = &low[i + 5 + port.len()..];
    (rest.starts_with(" is in use")
        || rest.starts_with(" is already")
        || rest.starts_with(" is not available"))
    .then_some(port)
}

/// What stands between quotes after `after`.
fn quoted<'a>(l: &'a str, after: &str) -> Option<&'a str> {
    let rest = &l[l.find(after)? + after.len()..];
    let rest = rest.trim_start_matches([' ', ':']);
    let q = rest.chars().next().filter(|c| "'\"`".contains(*c))?;
    let rest = &rest[q.len_utf8()..];
    rest.split(q).next().filter(|s| !s.is_empty())
}

fn missing_module(l: &str) -> Option<String> {
    let m = quoted(l, "Cannot find module")
        .or_else(|| quoted(l, "Cannot find package"))
        .or_else(|| quoted(l, "Module not found: Can't resolve"))
        .or_else(|| quoted(l, "No module named"))?;
    // A path is the project's own file, not a package.
    if m.starts_with(['.', '/', '\\']) || m.contains(":\\") {
        return None;
    }
    // `next/dist/x` is in `next`; `@scope/name/x` is in `@scope/name`.
    let n = if m.starts_with('@') { 2 } else { 1 };
    Some(m.split('/').take(n).collect::<Vec<_>>().join("/"))
}

fn missing_variable(l: &str) -> Option<String> {
    let low = l.to_lowercase();
    if !(low.contains("environment variable") || low.contains("env var")) {
        return None;
    }
    if !(low.contains("missing")
        || low.contains("not set")
        || low.contains("required")
        || low.contains("not found")
        || low.contains("not defined"))
    {
        return None;
    }
    l.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .find(|w| {
            w.contains('_')
                && w.chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        })
        .map(str::to_owned)
}

fn refused(l: &str) -> Option<String> {
    l.contains("ECONNREFUSED").then(|| last_port(l)).flatten()
}

fn missing_script(l: &str) -> Option<String> {
    quoted(l, "Missing script")
        .or_else(|| {
            l.contains("ERR_PNPM_NO_SCRIPT")
                .then(|| l.rsplit("script:").next())
                .flatten()
                .map(str::trim)
        })
        .filter(|s| !s.is_empty() && s.len() < 60)
        .map(str::to_owned)
}

fn missing_command(l: &str) -> Option<String> {
    // "sh: 1: vite: not found", "zsh:1: command not found: vite", "sh: vite: command not found"
    let l = l.trim();
    let word = |s: &str| {
        let s = s.trim();
        (!s.is_empty() && s.len() < 60 && !s.contains(' ')).then(|| s.to_owned())
    };
    if let Some((_, c)) = l.split_once("command not found:") {
        return word(c);
    }
    let shell = ["sh:", "bash:", "zsh:", "/bin/sh:", "/bin/bash:"]
        .iter()
        .any(|p| l.starts_with(p));
    let before = l
        .strip_suffix(": command not found")
        .or_else(|| l.strip_suffix(": not found").filter(|_| shell))?;
    word(before.rsplit(':').next()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(lines: &[&str]) -> Option<String> {
        let lines: Vec<String> = lines.iter().map(|s| (*s).to_owned()).collect();
        cause(
            &Failure::Exited {
                code: Some(1),
                signal: None,
            },
            &lines,
        )
    }

    #[test]
    fn says_what_it_knows() {
        for (line, expected) in [
            (
                "Error: listen EADDRINUSE: address already in use :::3000",
                "port 3000 is already in use",
            ),
            (
                "\u{1b}[31mPort 5173 is in use, trying another one\u{1b}[0m",
                "port 5173 is already in use",
            ),
            (
                "Error: Cannot find module '@acme/ui/button'",
                "the package @acme/ui is not installed",
            ),
            (
                "Module not found: Can't resolve 'next/headers'",
                "the package next is not installed",
            ),
            (
                "Error: Missing required environment variable DATABASE_URL",
                "the variable DATABASE_URL is not set",
            ),
            (
                "Error: connect ECONNREFUSED 127.0.0.1:5432",
                "nothing answers on port 5432, which it needs",
            ),
            ("sh: 1: vite: not found", "the command vite was not found"),
            (
                "zsh:1: command not found: astro",
                "the command astro was not found",
            ),
            (
                "npm error Missing script: \"dev\"",
                "package.json has no script dev",
            ),
            (
                " ERR_PNPM_OUTDATED_LOCKFILE  Cannot install with \"frozen-lockfile\"",
                "the lockfile does not match package.json",
            ),
        ] {
            assert_eq!(
                of(&["starting…", line, ""]).as_deref(),
                Some(expected),
                "{line}"
            );
        }
    }

    fn show(text: &str, n: usize) -> Vec<String> {
        telling(&text.lines().map(str::to_owned).collect::<Vec<_>>(), n)
    }

    #[test]
    fn shows_the_error_and_not_what_npm_says_about_it() {
        let node = "node:internal/modules/package_json_reader:314\n  throw new X();\n\nError [ERR_MODULE_NOT_FOUND]: Cannot find package 'search-index' imported from /p/a.js\n    at one (a.js:1)\n    at two (a.js:2)\n    at three (a.js:3)\n{\n  code: 'ERR_MODULE_NOT_FOUND'\n}\n\nNode.js v26.13.0\nnpm error code 1\nnpm error path /p\n";
        let got = show(node, 4);
        assert!(
            got[0].starts_with("Error [ERR_MODULE_NOT_FOUND]"),
            "{got:?}"
        );
        assert_eq!(got.len(), 4);
        // A trace that ends with the error keeps the lines that lead to it.
        let python = "Traceback:\n  File a.py, line 1\n  File b.py, line 2\nValueError: no";
        assert_eq!(
            show(python, 3).last().map(String::as_str),
            Some("ValueError: no")
        );
        assert_eq!(show(python, 3).len(), 3);
        // Only the package manager spoke.
        assert_eq!(show("npm error Missing script: \"dev\"", 5).len(), 1);
        assert!(show("", 5).is_empty());
    }

    #[test]
    fn says_nothing_when_unsure() {
        assert_eq!(of(&["TypeError: x is not a function"]), None);
        assert_eq!(of(&["Error: Cannot find module './local'"]), None);
        assert_eq!(of(&["GET /users: not found"]), None);
        assert_eq!(of(&[]), None);
        let e = cause(
            &Failure::Exited {
                code: Some(127),
                signal: None,
            },
            &[],
        );
        assert_eq!(e.as_deref(), Some("a command it runs was not found"));
    }
}
