//! The user's settings: which folders hold their projects, and a few
//! preferences. Changed in the window's Settings, through the API.

use crate::home::{Home, read_json, write_json};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// The API's port when nothing else is set: fixed, so a window or a tab finds
/// the service again after a restart.
pub const DEFAULT_API_PORT: u16 = 17480;

/// Settings, as stored.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Folders to look for git repositories in.
    pub folders: Vec<PathBuf>,
    /// Minutes without a request before a worktree's apps stop. 0 never stops.
    pub idle_minutes: u32,
    /// Seconds a service may take to get ready before it counts as failed.
    pub ready_timeout_seconds: u64,
    /// The API's port on 127.0.0.1.
    pub api_port: u16,
    /// The proxy's HTTPS port. 443 gives addresses without a port.
    pub proxy_port: u16,
    /// Whether the proxy runs.
    pub proxy: bool,
    /// Whether to take pictures of the worktrees' pages.
    pub pictures: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            folders: Vec::new(),
            idle_minutes: 30,
            ready_timeout_seconds: 120,
            api_port: DEFAULT_API_PORT,
            proxy_port: 443,
            proxy: true,
            pictures: true,
        }
    }
}

impl Settings {
    /// Loads the settings. The first time, the folders come from
    /// Portplane's settings (the app before Treehost), if this computer has them.
    pub fn load(home: &Home) -> Self {
        if let Some(s) = read_json(&home.settings()) {
            return s;
        }
        let mut s = Settings::default();
        if let Some(old) = dirs::config_dir().map(|d| d.join("portplane").join("settings.json"))
            && let Some(v) = read_json::<serde_json::Value>(&old)
        {
            s.folders = v["folders"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|f| f.as_str().map(PathBuf::from))
                .filter(|p| p.is_dir())
                .collect();
            if !s.folders.is_empty() {
                tracing::info!(from = %old.display(), "folders taken from Portplane's settings");
                let _ = s.save(home);
            }
        }
        s
    }

    /// Saves the settings.
    pub fn save(&self, home: &Home) -> std::io::Result<()> {
        write_json(&home.settings(), self)
    }
}
