//! What the service remembers about each project, and the activity log.

use crate::home::{Home, read_json, write_json};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::PathBuf;
use treehost_core::Recipe;

/// How many earlier recipes are kept for undo.
const HISTORY: usize = 50;
/// How many activity entries are kept.
const ACTIVITY: usize = 500;

/// A project's file.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectFile {
    /// The repository's common git directory.
    pub common_dir: PathBuf,
    /// The recipe.
    pub recipe: Recipe,
    /// Earlier recipes, oldest first, for undo.
    pub history: Vec<Change>,
    /// For once-steps that run when files change: the fingerprint of their
    /// files at their last success, by `worktree/step`.
    pub fingerprints: BTreeMap<String, String>,
    /// Worktrees that never stop for being idle.
    pub keep_running: BTreeSet<String>,
    /// The last run of each action, by `worktree/action`.
    pub runs: BTreeMap<String, RunRecord>,
    /// Since when the project is known. Work older than this is not news.
    pub known_since: u64,
    /// When the user last looked at each worktree.
    pub seen: BTreeMap<String, u64>,
    /// The pages to picture, as paths. None: the first page.
    pub pages: Vec<String>,
    /// The pictures of each worktree.
    pub pictures: BTreeMap<String, Vec<Picture>>,
}

/// A picture of one page of a worktree. The image itself is a file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Picture {
    /// The page: `/pricing`.
    pub page: String,
    /// When it was taken.
    pub at: u64,
    /// The commit the worktree was at.
    #[serde(default)]
    pub commit: String,
    /// Whether there is one at a phone's size too.
    #[serde(default)]
    pub phone: bool,
    /// When the picture from the user's last look was taken, if one is kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen_at: Option<u64>,
    /// What the page answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
    /// The errors it logged.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<String>,
}

/// One change to a recipe.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Change {
    /// Its number, increasing.
    pub id: u64,
    /// When, in seconds since the epoch.
    pub at: u64,
    /// Who: "you", "cli", or an agent's name.
    pub who: String,
    /// What changed, in a few words.
    pub summary: String,
    /// The recipe before the change.
    pub before: Recipe,
}

/// The result of an action's run, kept after the service restarts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunRecord {
    /// passed, failed, running, waiting or cancelled.
    pub status: RunStatus,
    /// Who started it.
    pub who: String,
    /// When it started.
    pub started_at: u64,
    /// When it ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<u64>,
    /// Its exit status.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    /// A test runner's summary, when Treehost could read one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// The last lines of its output.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub last_lines: Vec<String>,
    /// Why it did not run, when it did not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Where a run is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    /// Waiting for the services it needs.
    Waiting,
    /// Running.
    Running,
    /// Exited with 0.
    Passed,
    /// Exited with another status, or could not start.
    Failed,
    /// Stopped before it finished.
    Cancelled,
}

impl ProjectFile {
    /// Loads a project's file.
    pub fn load(home: &Home, id: &str) -> Option<Self> {
        read_json(&home.project(id))
    }

    /// Saves it.
    pub fn save(&self, home: &Home, id: &str) {
        if let Err(e) = write_json(&home.project(id), self) {
            tracing::error!(project = id, error = %e, "could not save the project");
        }
    }

    /// Replaces the recipe, keeping the old one for undo. Returns the change's id.
    pub fn change_recipe(&mut self, recipe: Recipe, who: &str, summary: String) -> u64 {
        let id = self.history.last().map_or(1, |c| c.id + 1);
        let before = std::mem::replace(&mut self.recipe, recipe);
        self.history.push(Change {
            id,
            at: now(),
            who: who.to_owned(),
            summary,
            before,
        });
        if self.history.len() > HISTORY {
            let extra = self.history.len() - HISTORY;
            self.history.drain(..extra);
        }
        id
    }

    /// Puts back the recipe from before the last change, or before change `id`
    /// and every later one. Returns the change undone.
    pub fn undo(&mut self, id: Option<u64>) -> Option<Change> {
        let pos = match id {
            Some(id) => self.history.iter().position(|c| c.id == id)?,
            None => self.history.len().checked_sub(1)?,
        };
        let mut undone: Vec<Change> = self.history.drain(pos..).collect();
        let first = undone.remove(0);
        self.recipe = first.before.clone();
        Some(first)
    }
}

/// One line of the activity log: what a person or an agent did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Activity {
    /// When.
    pub at: u64,
    /// Who: "you", "cli", or an agent's name.
    pub who: String,
    /// What, in a few words: "asked for the preview of redesign".
    pub what: String,
    /// The project's label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// The worktree's label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    /// A recipe change that can be undone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<u64>,
}

/// Appends to the activity log.
pub fn log_activity(home: &Home, a: &Activity) {
    let path = home.root().join("activity.jsonl");
    let Ok(line) = serde_json::to_string(a) else {
        return;
    };
    let ok = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .and_then(|mut f| writeln!(f, "{line}"));
    if let Err(e) = ok {
        tracing::warn!(error = %e, "could not write the activity log");
    }
}

/// The latest activity, newest first.
pub fn read_activity(home: &Home, limit: usize) -> Vec<Activity> {
    let path = home.root().join("activity.jsonl");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let lines: Vec<&str> = text.lines().collect();
    if lines.len() > ACTIVITY * 2 {
        // Keep the file short.
        let keep = lines[lines.len() - ACTIVITY..].join("\n") + "\n";
        let _ = crate::home::write_atomic(&path, keep.as_bytes());
    }
    lines
        .iter()
        .rev()
        .take(limit)
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

/// Seconds since the epoch.
pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use treehost_core::{Action, Command, StepId};

    fn recipe(n: usize) -> Recipe {
        Recipe {
            steps: vec![],
            actions: (0..n)
                .map(|i| Action {
                    id: StepId::new(format!("a{i}")),
                    folder: ".".into(),
                    command: Command::Script {
                        name: "test".into(),
                    },
                    needs: vec![],
                })
                .collect(),
        }
    }

    #[test]
    fn changes_can_be_undone_in_order_or_by_id() {
        let mut f = ProjectFile::default();
        let a = f.change_recipe(recipe(1), "you", "one".into());
        let b = f.change_recipe(recipe(2), "claude", "two".into());
        f.change_recipe(recipe(3), "you", "three".into());
        assert_eq!((a, b), (1, 2));
        assert_eq!(f.undo(None).unwrap().summary, "three");
        assert_eq!(f.recipe, recipe(2));
        f.change_recipe(recipe(4), "you", "four".into());
        // Undoing change 2 also undoes what came after it.
        assert_eq!(f.undo(Some(2)).unwrap().who, "claude");
        assert_eq!(f.recipe, recipe(1));
        assert_eq!(f.history.len(), 1);
        assert!(f.undo(Some(99)).is_none());
    }

    #[test]
    fn activity_is_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        let home = Home::at(dir.path());
        for i in 0..3 {
            log_activity(
                &home,
                &Activity {
                    at: i,
                    who: "you".into(),
                    what: format!("did {i}"),
                    project: None,
                    worktree: None,
                    change: None,
                },
            );
        }
        let a = read_activity(&home, 2);
        assert_eq!(a.iter().map(|x| x.at).collect::<Vec<_>>(), vec![2, 1]);
    }
}
