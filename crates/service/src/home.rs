//! Where the service keeps its files.
//!
//! ```text
//! <home>/settings.json            folders and preferences
//! <home>/token                    the API token (owner-only), kept across restarts
//! <home>/service.json             where the running service listens, for clients
//! <home>/projects/<id>.json       a project's recipe, its history and its runs
//! <home>/instances.json           running processes, to adopt after a restart
//! <home>/logs/<id>/<wt>/<x>.log   output of each step and action
//! <home>/pictures/<id>/<wt>/…     what each worktree looks like
//! <home>/camera/                  the browser that takes them, while it runs
//! ```
//!
//! `TREEHOST_HOME` overrides the location (tests, development). The default
//! is `treehost` in the system's data directory.

use std::io::Write;
use std::path::{Path, PathBuf};

/// The folder name inside the system's data directory.
pub const APP_DIR: &str = "treehost";

/// The service's files.
#[derive(Clone, Debug)]
pub struct Home {
    root: PathBuf,
}

impl Home {
    /// The home at `root`.
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// `TREEHOST_HOME`, else the system's data directory.
    pub fn default_location() -> Self {
        if let Some(h) = std::env::var_os("TREEHOST_HOME").filter(|h| !h.is_empty()) {
            return Self::at(h);
        }
        let base = dirs::data_dir().unwrap_or_else(|| PathBuf::from("."));
        Self::at(base.join(APP_DIR))
    }

    /// The root folder.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// `settings.json`.
    pub fn settings(&self) -> PathBuf {
        self.root.join("settings.json")
    }

    /// The token file.
    pub fn token(&self) -> PathBuf {
        self.root.join("token")
    }

    /// `service.json`.
    pub fn service(&self) -> PathBuf {
        self.root.join("service.json")
    }

    /// A project's file.
    pub fn project(&self, id: &str) -> PathBuf {
        self.root.join("projects").join(format!("{id}.json"))
    }

    /// `instances.json`.
    pub fn instances(&self) -> PathBuf {
        self.root.join("instances.json")
    }

    /// The log of a step or action in a worktree.
    pub fn log(&self, project: &str, worktree: &str, name: &str) -> PathBuf {
        self.root
            .join("logs")
            .join(project)
            .join(worktree)
            .join(format!("{name}.log"))
    }

    /// The pictures of a worktree's pages.
    pub fn pictures(&self, project: &str, worktree: &str) -> PathBuf {
        self.root.join("pictures").join(project).join(worktree)
    }

    /// Where the browser that takes the pictures keeps its files.
    pub fn camera(&self) -> PathBuf {
        self.root.join("camera")
    }

    /// Reads the token, creating it the first time.
    pub fn read_or_create_token(&self) -> std::io::Result<String> {
        let path = self.token();
        if let Ok(t) = std::fs::read_to_string(&path) {
            let t = t.trim().to_owned();
            if t.len() >= 32 {
                return Ok(t);
            }
        }
        let bytes: [u8; 32] = rand::random();
        let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        write_private(&path, token.as_bytes())?;
        Ok(token)
    }
}

/// Writes a file atomically: to a temporary name, then renamed over the old one.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)
}

/// Writes a file only its owner can read.
pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    write_atomic(path, bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

/// Reads a JSON file, or `None` when it is missing or unreadable.
pub fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    let bytes = std::fs::read(path).ok()?;
    match serde_json::from_slice(&bytes) {
        Ok(v) => Some(v),
        Err(e) => {
            tracing::warn!(path = %path.display(), error = %e, "unreadable file, ignored");
            None
        }
    }
}

/// Writes a JSON file atomically, pretty-printed.
pub fn write_json<T: serde::Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    let bytes = serde_json::to_vec_pretty(value).map_err(std::io::Error::other)?;
    write_atomic(path, &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_is_created_once() {
        let dir = tempfile::tempdir().unwrap();
        let home = Home::at(dir.path());
        let a = home.read_or_create_token().unwrap();
        let b = home.read_or_create_token().unwrap();
        assert_eq!(a, b);
        assert_eq!(a.len(), 64);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(home.token())
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn json_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a/b.json");
        write_json(&p, &vec![1, 2, 3]).unwrap();
        assert_eq!(read_json::<Vec<i32>>(&p), Some(vec![1, 2, 3]));
        assert_eq!(
            read_json::<Vec<i32>>(&dir.path().join("missing.json")),
            None
        );
    }
}
