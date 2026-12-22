//! Finds repositories and their worktrees by reading `.git` files, without
//! running git: cheap enough to look again every few seconds.

use std::path::{Path, PathBuf};

/// Folders never searched for repositories.
const SKIP: &[&str] = &[
    "node_modules",
    "target",
    "dist",
    "build",
    "vendor",
    ".git",
    ".next",
    ".turbo",
];

/// A worktree as git records it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorktreeInfo {
    /// Its folder.
    pub path: PathBuf,
    /// The folder where git keeps its state: `HEAD`, the index.
    pub git: PathBuf,
    /// Its branch, or a short commit id when detached.
    pub branch: Option<String>,
    /// Whether it is the main checkout.
    pub main: bool,
}

/// Every repository under `folders`, as their common git directories (the
/// main checkout's `.git`), sorted and without duplicates. A worktree found in
/// a folder counts as its repository.
pub fn find_repositories(folders: &[PathBuf], max_depth: usize) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for folder in folders {
        walk(folder, 0, max_depth, &mut found);
    }
    let mut commons: Vec<PathBuf> = found.iter().filter_map(|p| common_dir(p)).collect();
    commons.sort();
    commons.dedup();
    commons
}

fn walk(dir: &Path, depth: usize, max: usize, out: &mut Vec<PathBuf>) {
    if dir.join(".git").exists() {
        out.push(dir.to_path_buf());
        return;
    }
    if depth >= max {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut dirs: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .filter(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy();
            !name.starts_with('.') && !SKIP.contains(&name.as_ref())
        })
        .map(|e| e.path())
        .collect();
    dirs.sort();
    for d in dirs {
        walk(&d, depth + 1, max, out);
    }
}

/// The common git directory of the checkout at `path`: `<main>/.git`.
pub fn common_dir(path: &Path) -> Option<PathBuf> {
    let dotgit = path.join(".git");
    if dotgit.is_dir() {
        return dotgit.canonicalize().ok();
    }
    // A linked worktree: `.git` is a file "gitdir: <common>/worktrees/<name>".
    let gitdir = read_gitdir_file(&dotgit)?;
    let commondir = std::fs::read_to_string(gitdir.join("commondir")).ok()?;
    let common = gitdir.join(commondir.trim());
    common.canonicalize().ok()
}

fn read_gitdir_file(file: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(file).ok()?;
    let rel = text.trim().strip_prefix("gitdir:")?.trim();
    let p = PathBuf::from(rel);
    Some(if p.is_absolute() {
        p
    } else {
        file.parent()?.join(p)
    })
}

/// The main checkout of a repository: the folder that holds its `.git`.
pub fn main_checkout(common: &Path) -> Option<PathBuf> {
    if common.file_name()? == ".git" {
        common.parent().map(Path::to_path_buf)
    } else {
        None
    }
}

/// The worktrees of a repository, main checkout first, then the others by
/// path. Worktrees whose folder is gone are left out.
pub fn worktrees(common: &Path) -> Vec<WorktreeInfo> {
    let mut list = Vec::new();
    if let Some(main) = main_checkout(common) {
        list.push(WorktreeInfo {
            branch: head_branch(&common.join("HEAD")),
            path: main,
            git: common.to_path_buf(),
            main: true,
        });
    }
    let mut linked = Vec::new();
    if let Ok(entries) = std::fs::read_dir(common.join("worktrees")) {
        for e in entries.filter_map(Result::ok) {
            let admin = e.path();
            let Ok(gitfile) = std::fs::read_to_string(admin.join("gitdir")) else {
                continue;
            };
            let gitfile = PathBuf::from(gitfile.trim());
            let Some(path) = gitfile.parent() else {
                continue;
            };
            if !path.join(".git").exists() {
                continue;
            }
            let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
            linked.push(WorktreeInfo {
                branch: head_branch(&admin.join("HEAD")),
                path,
                git: admin,
                main: false,
            });
        }
    }
    linked.sort_by(|a, b| a.path.cmp(&b.path));
    list.extend(linked);
    list
}

/// When a file last changed, in nanoseconds; 0 when there is none.
pub fn mtime(file: &Path) -> u64 {
    std::fs::metadata(file)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos() as u64)
}

/// The branch a `HEAD` file points at, or the first 7 characters of its commit.
fn head_branch(head: &Path) -> Option<String> {
    let text = std::fs::read_to_string(head).ok()?;
    let text = text.trim();
    if let Some(r) = text.strip_prefix("ref:") {
        let r = r.trim();
        return Some(r.strip_prefix("refs/heads/").unwrap_or(r).to_owned());
    }
    text.get(..7).map(str::to_owned)
}

/// A stable id for a path: 16 hex digits of its FNV-1a hash.
pub fn id_for(path: &Path) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in path.to_string_lossy().as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::process::Command;

    pub(crate) fn git(dir: &Path, args: &[&str]) {
        let out = Command::new("git")
            .args([
                "-c",
                "user.email=t@example.com",
                "-c",
                "user.name=t",
                "-c",
                "init.defaultBranch=main",
            ])
            .args(args)
            .current_dir(dir)
            .output()
            .expect("git runs");
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// A repository with one commit and a linked worktree on `feat/x`.
    pub(crate) fn repo_with_worktree(root: &Path) -> (PathBuf, PathBuf) {
        let main = root.join("projects/shop");
        std::fs::create_dir_all(&main).unwrap();
        git(&main, &["init", "-q"]);
        std::fs::write(main.join("README.md"), "hi").unwrap();
        git(&main, &["add", "."]);
        git(&main, &["commit", "-q", "-m", "first"]);
        let wt = root.join("worktrees/shop-feat");
        git(
            &main,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "feat/x",
                wt.to_str().unwrap(),
            ],
        );
        (main.canonicalize().unwrap(), wt.canonicalize().unwrap())
    }

    #[test]
    fn finds_repositories_and_their_worktrees() {
        let dir = tempfile::tempdir().unwrap();
        let (main, wt) = repo_with_worktree(dir.path());
        std::fs::create_dir_all(dir.path().join("projects/node_modules/x/.git")).unwrap();

        // Searching only the worktrees folder still finds the repository.
        let repos = find_repositories(&[dir.path().join("worktrees")], 3);
        assert_eq!(repos, vec![main.join(".git")]);
        let repos = find_repositories(&[dir.path().to_path_buf()], 4);
        assert_eq!(repos, vec![main.join(".git")]);

        let list = worktrees(&repos[0]);
        assert_eq!(list.len(), 2);
        assert_eq!(
            list[0],
            WorktreeInfo {
                path: main.clone(),
                git: repos[0].clone(),
                branch: Some("main".into()),
                main: true
            }
        );
        assert_eq!(
            list[1],
            WorktreeInfo {
                path: wt.clone(),
                git: repos[0].join("worktrees").join(wt.file_name().unwrap()),
                branch: Some("feat/x".into()),
                main: false
            }
        );
        assert_eq!(main_checkout(&repos[0]), Some(main));

        // A removed worktree disappears.
        std::fs::remove_dir_all(&wt).unwrap();
        assert_eq!(worktrees(&repos[0]).len(), 1);
    }

    #[test]
    fn ids_are_stable() {
        assert_eq!(id_for(Path::new("/a/b")), id_for(Path::new("/a/b")));
        assert_ne!(id_for(Path::new("/a/b")), id_for(Path::new("/a/c")));
        assert_eq!(id_for(Path::new("/a")).len(), 16);
    }
}
