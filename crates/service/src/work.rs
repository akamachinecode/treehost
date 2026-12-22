//! What each branch holds: its last commit, how far it is from the main
//! branch, what is not committed yet, and which agent works on it.
//!
//! These facts come from git itself, a few milliseconds per worktree. Git runs
//! without optional locks, so it never gets in the way of an agent that is
//! committing in the same worktree, and without the repository's fsmonitor.

use crate::git::mtime;
use crate::store::now;
use serde::Serialize;
use std::path::Path;
use std::process::Command;

/// How many files with uncommitted changes are looked at to tell when the
/// worktree last changed.
const DIRTY_LOOKED_AT: usize = 200;
/// How many commits and files a branch's list of changes holds at most.
const COMMITS: usize = 50;
const FILES: usize = 300;

/// A worktree's branch at a glance.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Work {
    /// The commit it is at.
    pub commit: String,
    /// The first line of its last commit's message.
    pub subject: String,
    /// When that commit was made, in seconds since the epoch.
    pub committed_at: u64,
    /// When something last changed here: the last commit, or a file saved
    /// after it that is not committed.
    pub changed_at: u64,
    /// The agent that works here, when the branch, the folder or the last
    /// commit says so: "Claude", "Codex".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<&'static str>,
    /// Commits that are not in the main branch.
    pub ahead: u32,
    /// Commits of the main branch that are not here.
    pub behind: u32,
    /// Files with changes that are not committed.
    pub uncommitted: u32,
    /// Files changed since it left the main branch, committed ones only.
    pub files: u32,
    /// Lines added and removed in them.
    pub added: u32,
    /// Lines removed in them.
    pub removed: u32,
    /// Its work is finished: everything is in the main branch, or its branch
    /// was deleted on the server (which is what merging a pull request does).
    pub merged: bool,
    /// The same, for its commits alone.
    #[serde(skip)]
    landed: bool,
}

/// What a branch changes, in full.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Changes {
    /// The branch it is compared with.
    pub base: String,
    /// Its own commits, newest first.
    pub commits: Vec<Commit>,
    /// The files it changes, committed or not.
    pub files: Vec<FileChange>,
    /// Whether there are more files than the list holds.
    pub more: bool,
}

/// A commit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Commit {
    /// Its short id.
    pub id: String,
    /// The first line of its message.
    pub subject: String,
    /// When it was made.
    pub at: u64,
    /// The agent that made it, when the commit says so.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<&'static str>,
}

/// A file a branch changes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FileChange {
    /// Its path from the worktree's root.
    pub path: String,
    /// Lines added, when it is text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub added: Option<u32>,
    /// Lines removed, when it is text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub removed: Option<u32>,
    /// Whether it has changes that are not committed.
    pub uncommitted: bool,
}

/// Something cheap to compare that changes with every commit, checkout or
/// `git add` in a worktree, so git only runs when there is news. `git` is the
/// folder where git keeps the worktree's state.
pub fn stamp(git: &Path) -> u64 {
    changes_of(git, &["HEAD", "logs/HEAD", "index"])
}

/// The same for what a repository's worktrees share: a merge or a fetch
/// changes what every branch is ahead of.
pub fn shared_stamp(common: &Path) -> u64 {
    changes_of(common, &["HEAD", "logs/HEAD", "FETCH_HEAD", "packed-refs"])
}

fn changes_of(dir: &Path, files: &[&str]) -> u64 {
    files.iter().fold(1, |acc, f| {
        acc.wrapping_mul(31).wrapping_add(mtime(&dir.join(f)))
    })
}

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let mut c = Command::new("git");
    c.current_dir(dir)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("LC_ALL", "C")
        .args(["-c", "core.fsmonitor=false", "-c", "core.quotePath=false"])
        .args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // no console window
    }
    let out = c.output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The references a repository's main branch goes by, the server's first:
/// `origin/main` and `main`. A branch's own work is what is in neither.
fn bases(worktree: &Path) -> Vec<String> {
    const HEAD: &str = "refs/remotes/origin/HEAD";
    let pair = |n: &str| {
        [
            format!("refs/remotes/origin/{n}"),
            format!("refs/heads/{n}"),
        ]
    };
    // One question for all of them: this runs for every worktree.
    let ask = |refs: &[String]| -> Vec<(String, String)> {
        let mut args = vec!["for-each-ref", "--format=%(refname) %(symref)"];
        args.extend(refs.iter().map(String::as_str));
        git(worktree, &args)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| l.split_once(' '))
            .map(|(name, to)| (name.to_owned(), to.to_owned()))
            .collect()
    };
    let usual = ["main", "master", "trunk"];
    let mut refs: Vec<String> = usual.iter().flat_map(|n| pair(n)).collect();
    refs.push(HEAD.into());
    let mut found = ask(&refs);
    let default = found
        .iter()
        .find(|(name, _)| name == HEAD)
        .and_then(|(_, to)| to.strip_prefix("refs/remotes/origin/"))
        .map(str::to_owned);
    let names: Vec<String> = match default {
        Some(n) => {
            if !usual.contains(&n.as_str()) {
                found = ask(&pair(&n));
            }
            vec![n]
        }
        None => usual.map(String::from).to_vec(),
    };
    names
        .iter()
        .map(|n| {
            pair(n)
                .into_iter()
                .filter(|r| found.iter().any(|(name, _)| name == r))
                .collect::<Vec<_>>()
        })
        .find(|refs| !refs.is_empty())
        .unwrap_or_default()
}

/// The agent a branch, a folder or a commit's trailers name.
pub fn agent_of(branch: Option<&str>, folder: &Path, trailers: &str) -> Option<&'static str> {
    const NAMES: &[(&str, &str)] = &[
        ("claude", "Claude"),
        ("codex", "Codex"),
        ("cursor", "Cursor"),
        ("copilot", "Copilot"),
        ("gemini", "Gemini"),
        ("jules", "Jules"),
        ("devin", "Devin"),
        ("opencode", "OpenCode"),
        ("amp", "Amp"),
        ("grok", "Grok"),
    ];
    let word = |w: &str| {
        NAMES
            .iter()
            .find(|(k, _)| w.eq_ignore_ascii_case(k))
            .map(|(_, n)| *n)
    };
    // A commit says it best: "Co-Authored-By: Claude <noreply@anthropic.com>".
    let by_trailer = trailers
        .split(|c: char| !c.is_ascii_alphanumeric())
        .find_map(word);
    // Then the branch's first part: "codex/fix-login".
    let by_branch = branch
        .and_then(|b| b.split_once('/'))
        .and_then(|(first, _)| first.split('-').find_map(word));
    // Then the folder the agent keeps its worktrees in: ".claude/worktrees".
    let by_folder = folder.components().find_map(|c| {
        c.as_os_str()
            .to_str()
            .and_then(|s| s.strip_prefix('.'))
            .and_then(word)
    });
    by_trailer.or(by_branch).or(by_folder)
}

/// Reads a worktree's facts. `None` when git cannot read it (a repository
/// with no commits, or no git on this computer).
pub fn read(worktree: &Path, branch: Option<&str>, main: bool) -> Option<Work> {
    let log = git(
        worktree,
        &[
            "log",
            "-1",
            "--format=%H%x00%ct%x00%s%x00%(trailers:key=Co-Authored-By,valueonly,separator=%x20)",
        ],
    )?;
    let mut parts = log.trim_end().split('\0');
    let commit = parts.next()?.to_owned();
    let committed_at: u64 = parts.next()?.parse().ok()?;
    let subject = parts.next().unwrap_or_default().to_owned();
    let trailers = parts.next().unwrap_or_default();
    let mut w = Work {
        agent: agent_of(branch, worktree, trailers),
        commit,
        subject,
        committed_at,
        ..Default::default()
    };
    let bases = if main { Vec::new() } else { bases(worktree) };
    if let Some(base) = bases.first() {
        let mut args = vec!["rev-list", "--count", "HEAD", "--not"];
        args.extend(bases.iter().map(String::as_str));
        w.ahead = count(worktree, &args);
        w.behind = count(worktree, &["rev-list", "--count", base, "--not", "HEAD"]);
        if w.ahead > 0
            && let Some(s) = git(
                worktree,
                &["diff", "--shortstat", &format!("{base}...HEAD")],
            )
        {
            (w.files, w.added, w.removed) = shortstat(&s);
        }
        let gone = branch.is_some_and(|b| {
            git(
                worktree,
                &[
                    "for-each-ref",
                    "--format=%(upstream:track)",
                    &format!("refs/heads/{b}"),
                ],
            )
            .is_some_and(|t| t.trim() == "[gone]")
        });
        // A branch with nothing of its own yet is new, not finished.
        w.landed =
            gone || (w.ahead == 0 && branch.is_some_and(|b| worked_on(worktree, b, w.behind)));
    }
    Some(read_files(worktree, w))
}

/// Reads again only what changes without a commit: the files saved since the
/// last one. One question to git instead of six, for the worktrees whose git
/// files say that nothing else moved.
pub fn read_files(worktree: &Path, mut w: Work) -> Work {
    let dirty = uncommitted(worktree);
    let newest = dirty
        .iter()
        .take(DIRTY_LOOKED_AT)
        .map(|f| mtime(&worktree.join(f)) / 1_000_000_000)
        .max()
        .unwrap_or(0);
    w.uncommitted = dirty.len() as u32;
    // A file dated in the future says nothing.
    w.changed_at = w.committed_at.max(newest.min(now()));
    w.merged = w.landed && w.uncommitted == 0;
    w
}

/// Whether a branch ever had commits of its own, once the main branch holds
/// everything it has. Git's own log of the branch says so; without one, a main
/// branch that moved past it is the best sign.
fn worked_on(dir: &Path, branch: &str, behind: u32) -> bool {
    let log = git(
        dir,
        &[
            "reflog",
            "show",
            "--format=%gs",
            &format!("refs/heads/{branch}"),
            "--",
        ],
    )
    .unwrap_or_default();
    if log.trim().is_empty() {
        return behind > 0;
    }
    log.lines().any(|l| {
        l.starts_with("commit")
            || l.starts_with("rebase")
            || l.starts_with("cherry-pick")
            // Fetched with its work already in it.
            || l.strip_prefix("branch: Created from ")
                .is_some_and(|from| from.ends_with(&format!("/{branch}")))
    })
}

fn count(dir: &Path, args: &[&str]) -> u32 {
    git(dir, args)
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0)
}

/// The files with changes that are not committed, new ones included.
pub fn uncommitted(worktree: &Path) -> Vec<String> {
    let text = git(worktree, &["status", "--porcelain=v1", "-z"]).unwrap_or_default();
    let mut out = Vec::new();
    let mut it = text.split('\0').filter(|s| !s.is_empty());
    while let Some(entry) = it.next() {
        let (Some(code), Some(path)) = (entry.get(..2), entry.get(3..)) else {
            continue;
        };
        out.push(path.to_owned());
        // A rename has its old name in the next entry.
        if code.contains(['R', 'C']) {
            it.next();
        }
    }
    out
}

/// ` 3 files changed, 10 insertions(+), 2 deletions(-)`
fn shortstat(s: &str) -> (u32, u32, u32) {
    let mut r = (0, 0, 0);
    for part in s.split(',') {
        let n: u32 = part
            .split_whitespace()
            .next()
            .and_then(|n| n.parse().ok())
            .unwrap_or(0);
        if part.contains("file") {
            r.0 = n;
        } else if part.contains("insertion") {
            r.1 = n;
        } else if part.contains("deletion") {
            r.2 = n;
        }
    }
    r
}

/// Everything a branch changes against the main branch: its commits, and the
/// files they and the uncommitted changes touch.
pub fn changes(worktree: &Path) -> Changes {
    let bases = bases(worktree);
    let base = bases.first().cloned();
    let mut c = Changes {
        base: base
            .as_deref()
            .and_then(|b| b.rsplit('/').next())
            .unwrap_or("main")
            .to_owned(),
        ..Default::default()
    };
    let mut args = vec![
        "log".to_owned(),
        format!("-{COMMITS}"),
        "--format=%h%x00%ct%x00%s%x00%(trailers:key=Co-Authored-By,valueonly,separator=%x20)"
            .to_owned(),
        "HEAD".to_owned(),
    ];
    if !bases.is_empty() {
        args.push("--not".into());
        args.extend(bases.iter().cloned());
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    for line in git(worktree, &args).unwrap_or_default().lines() {
        let mut p = line.split('\0');
        let (Some(id), Some(at), Some(subject)) = (p.next(), p.next(), p.next()) else {
            continue;
        };
        c.commits.push(Commit {
            id: id.to_owned(),
            at: at.parse().unwrap_or(0),
            subject: subject.to_owned(),
            agent: agent_of(None, Path::new(""), p.next().unwrap_or_default()),
        });
    }
    // From where it left the main branch to the files as they are now.
    let from = base
        .as_deref()
        .and_then(|b| git(worktree, &["merge-base", b, "HEAD"]))
        .map_or_else(|| "HEAD".to_owned(), |s| s.trim().to_owned());
    let dirty = uncommitted(worktree);
    let numstat = git(
        worktree,
        &["diff", "--numstat", "--no-renames", "-z", &from],
    )
    .unwrap_or_default();
    for entry in numstat.split('\0').filter(|s| !s.is_empty()) {
        let mut p = entry.splitn(3, '\t');
        let (Some(added), Some(removed), Some(path)) = (p.next(), p.next(), p.next()) else {
            continue;
        };
        c.files.push(FileChange {
            added: added.parse().ok(),
            removed: removed.parse().ok(),
            uncommitted: dirty.iter().any(|d| d == path),
            path: path.to_owned(),
        });
    }
    // New files git does not track yet are not in the diff.
    for path in dirty {
        if !c.files.iter().any(|f| f.path == path) {
            c.files.push(FileChange {
                path,
                added: None,
                removed: None,
                uncommitted: true,
            });
        }
    }
    c.files.sort_by(|a, b| a.path.cmp(&b.path));
    c.more = c.files.len() > FILES;
    c.files.truncate(FILES);
    c
}

/// Removes a worktree's folder with git, which refuses when it holds changes
/// that are not committed. Its branch stays.
pub fn remove(main: &Path, worktree: &Path) -> Result<(), String> {
    let mut c = Command::new("git");
    c.current_dir(main)
        .env("LC_ALL", "C")
        .args(["worktree", "remove"])
        .arg(worktree);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    let out = c.output().map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(());
    }
    let text = String::from_utf8_lossy(&out.stderr);
    Err(text
        .trim()
        .trim_start_matches("fatal:")
        .trim()
        .replace(", use --force to delete it", ""))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::{git as run, repo_with_worktree};

    #[test]
    fn finds_the_main_branch_by_any_name() {
        let dir = tempfile::tempdir().unwrap();
        let (main, wt) = repo_with_worktree(dir.path());
        assert_eq!(bases(&wt), ["refs/heads/main"]);
        // A server whose main branch has another name.
        run(&main, &["branch", "develop"]);
        run(
            &main,
            &["update-ref", "refs/remotes/origin/develop", "HEAD"],
        );
        run(&main, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
        assert_eq!(bases(&wt), ["refs/remotes/origin/main", "refs/heads/main"]);
        run(
            &main,
            &[
                "symbolic-ref",
                "refs/remotes/origin/HEAD",
                "refs/remotes/origin/develop",
            ],
        );
        assert_eq!(
            bases(&wt),
            ["refs/remotes/origin/develop", "refs/heads/develop"]
        );
    }

    #[test]
    fn reads_a_branchs_work() {
        let dir = tempfile::tempdir().unwrap();
        let (main, wt) = repo_with_worktree(dir.path());

        // Just branched off: nothing of its own, and not finished either.
        let w = read(&wt, Some("feat/x"), false).unwrap();
        assert_eq!((w.ahead, w.behind, w.uncommitted), (0, 0, 0));
        assert_eq!(w.subject, "first");
        assert!(!w.merged);

        std::fs::write(wt.join("a.txt"), "one\ntwo\n").unwrap();
        let own = main.join(".git/worktrees").join(wt.file_name().unwrap());
        let before = stamp(&own);
        run(&wt, &["add", "."]);
        run(
            &wt,
            &[
                "commit",
                "-q",
                "-m",
                "feat: add a\n\nCo-Authored-By: Claude <noreply@example.com>",
            ],
        );
        assert_ne!(stamp(&own), before);
        std::fs::write(wt.join("b c.txt"), "three\n").unwrap();
        let w = read(&wt, Some("feat/x"), false).unwrap();
        assert_eq!((w.ahead, w.behind, w.uncommitted), (1, 0, 1));
        assert_eq!((w.files, w.added, w.removed), (1, 2, 0));
        assert_eq!(w.subject, "feat: add a");
        assert_eq!(w.agent, Some("Claude"));
        assert!(w.changed_at >= w.committed_at);

        // One more file, and the rest as it was.
        std::fs::write(wt.join("d.txt"), "four\n").unwrap();
        let again = read_files(&wt, w.clone());
        assert_eq!(again, read(&wt, Some("feat/x"), false).unwrap());
        assert_eq!(again.uncommitted, 2);
        std::fs::remove_file(wt.join("d.txt")).unwrap();

        let c = changes(&wt);
        assert_eq!(c.base, "main");
        assert_eq!(c.commits.len(), 1);
        assert_eq!(c.commits[0].agent, Some("Claude"));
        assert_eq!(
            c.files,
            vec![
                FileChange {
                    path: "a.txt".into(),
                    added: Some(2),
                    removed: Some(0),
                    uncommitted: false
                },
                FileChange {
                    path: "b c.txt".into(),
                    added: None,
                    removed: None,
                    uncommitted: true
                },
            ]
        );

        // Merged into main, and main moved on.
        std::fs::remove_file(wt.join("b c.txt")).unwrap();
        run(
            &main,
            &["merge", "-q", "--no-ff", "-m", "merge it", "feat/x"],
        );
        let w = read(&wt, Some("feat/x"), false).unwrap();
        assert_eq!((w.ahead, w.behind), (0, 1));
        assert!(w.merged);
    }

    #[test]
    fn a_new_branch_is_not_finished_when_main_moves_on() {
        let dir = tempfile::tempdir().unwrap();
        let (main, wt) = repo_with_worktree(dir.path());
        std::fs::write(main.join("a.txt"), "one\n").unwrap();
        run(&main, &["add", "."]);
        run(&main, &["commit", "-q", "-m", "main moves on"]);
        let w = read(&wt, Some("feat/x"), false).unwrap();
        assert_eq!((w.ahead, w.behind), (0, 1));
        assert!(!w.merged);

        // Merged without a merge commit: level with main, and finished.
        run(&wt, &["merge", "-q", "--ff-only", "main"]);
        assert!(!read(&wt, Some("feat/x"), false).unwrap().merged);
        std::fs::write(wt.join("b.txt"), "two\n").unwrap();
        run(&wt, &["add", "."]);
        run(&wt, &["commit", "-q", "-m", "work"]);
        run(&main, &["merge", "-q", "--ff-only", "feat/x"]);
        let w = read(&wt, Some("feat/x"), false).unwrap();
        assert_eq!((w.ahead, w.behind), (0, 0));
        assert!(w.merged);
    }

    #[test]
    fn removes_a_worktree_unless_it_holds_changes() {
        let dir = tempfile::tempdir().unwrap();
        let (main, wt) = repo_with_worktree(dir.path());
        std::fs::write(wt.join("new.txt"), "x").unwrap();
        let e = remove(&main, &wt).unwrap_err();
        assert!(e.contains("modified or untracked files"), "{e}");
        assert!(wt.exists());
        std::fs::remove_file(wt.join("new.txt")).unwrap();
        remove(&main, &wt).unwrap();
        assert!(!wt.exists());
        // The branch is still there.
        run(&main, &["rev-parse", "--verify", "feat/x"]);
    }

    #[test]
    fn a_repository_without_commits_has_no_work() {
        let dir = tempfile::tempdir().unwrap();
        run(dir.path(), &["init", "-q"]);
        assert_eq!(read(dir.path(), Some("main"), true), None);
    }

    #[test]
    fn names_the_agent() {
        let none = Path::new("/home/me/shop");
        assert_eq!(agent_of(Some("codex/fix-login"), none, ""), Some("Codex"));
        assert_eq!(agent_of(Some("feat/codex-docs"), none, ""), None);
        assert_eq!(agent_of(Some("feat/amp-up"), none, ""), None);
        assert_eq!(
            agent_of(
                Some("fix/x"),
                Path::new("/home/me/shop/.claude/worktrees/x"),
                ""
            ),
            Some("Claude")
        );
        assert_eq!(
            agent_of(Some("codex/x"), none, "Claude Opus <noreply@example.com>"),
            Some("Claude")
        );
        assert_eq!(agent_of(Some("main"), none, "Sam <sam@example.com>"), None);
    }

    #[test]
    fn reads_shortstat() {
        assert_eq!(
            shortstat(" 3 files changed, 10 insertions(+), 2 deletions(-)\n"),
            (3, 10, 2)
        );
        assert_eq!(shortstat(" 1 file changed, 1 deletion(-)"), (1, 0, 1));
        assert_eq!(shortstat(""), (0, 0, 0));
    }
}
