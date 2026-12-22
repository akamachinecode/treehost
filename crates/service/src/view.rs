//! What the API returns: the state of every project, worktree, instance and
//! run, shaped for the window, the CLI and agents. `ui/src/api/types.ts`
//! mirrors these types.

use crate::settings::Settings;
use crate::store::{Activity, Picture, RunRecord};
use crate::work::Work;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::PathBuf;
use treehost_core::state::Summary;
use treehost_core::{Recipe, State, StepId};

/// Everything, in one answer.
#[derive(Clone, Debug, Serialize)]
pub struct Snapshot {
    /// Treehost's version.
    pub version: String,
    /// Every project, by label.
    pub projects: Vec<ProjectView>,
    /// The settings.
    pub settings: Settings,
    /// The proxy.
    pub proxy: ProxyView,
    /// What takes the pictures.
    pub camera: CameraView,
}

/// A project.
#[derive(Clone, Debug, Serialize)]
pub struct ProjectView {
    /// Stable id.
    pub id: String,
    /// Label used in addresses: `shop`.
    pub label: String,
    /// The main checkout's folder name.
    pub name: String,
    /// The main checkout.
    pub path: PathBuf,
    /// pnpm, npm, yarn or bun.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package_manager: Option<&'static str>,
    /// The recipe.
    pub recipe: Recipe,
    /// Its problems, if any.
    pub problems: Vec<ProblemView>,
    /// The start order, as drawn on the recipe page.
    pub columns: Vec<Vec<StepId>>,
    /// The latest recipe changes, newest first.
    pub history: Vec<ChangeView>,
    /// The pages Treehost takes pictures of, the first one first.
    pub pages: Vec<String>,
    /// Its worktrees, main checkout first.
    pub worktrees: Vec<WorktreeView>,
}

/// A problem in a recipe.
#[derive(Clone, Debug, Serialize)]
pub struct ProblemView {
    /// Its code.
    pub code: String,
    /// A sentence for people.
    pub message: String,
}

/// A recipe change.
#[derive(Clone, Debug, Serialize)]
pub struct ChangeView {
    /// Its id, for undo.
    pub id: u64,
    /// When.
    pub at: u64,
    /// Who.
    pub who: String,
    /// What.
    pub summary: String,
}

/// A worktree.
#[derive(Clone, Debug, Serialize)]
pub struct WorktreeView {
    /// Stable id (from its folder).
    pub key: String,
    /// Label used in addresses; `main` for the main checkout.
    pub label: String,
    /// Its branch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// Its folder.
    pub path: PathBuf,
    /// Whether it is the main checkout.
    pub main: bool,
    /// Its state in one word.
    pub summary: Summary,
    /// Whether it never stops for being idle.
    pub keep_running: bool,
    /// Its own address: the main step's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Since when it has been running, in seconds since the epoch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since: Option<u64>,
    /// When it will stop for being idle, unless someone uses it before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stops_at: Option<u64>,
    /// Every step of the recipe in this worktree.
    pub instances: BTreeMap<StepId, InstanceView>,
    /// The last run of each action.
    pub runs: BTreeMap<StepId, RunRecord>,
    /// What its branch holds, once git has told.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub work: Option<Work>,
    /// Whether it has work the user has not looked at yet.
    pub unseen: bool,
    /// What its pages look like, in the project's order.
    pub pictures: Vec<Picture>,
    /// Whether a picture is being taken.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub taking_picture: bool,
}

/// One step in one worktree.
#[derive(Clone, Debug, Serialize)]
pub struct InstanceView {
    /// Its state.
    #[serde(flatten)]
    pub state: State,
    /// Its port.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// Its address.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Its process.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    /// When it entered its state.
    pub since: u64,
    /// Started outside Treehost: a fixed port that was already answering.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub external: bool,
    /// Why it failed, in a sentence, when its output tells.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cause: Option<String>,
    /// The last lines of its output, when it failed.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub excerpt: Vec<String>,
}

/// The proxy.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ProxyView {
    /// Whether it serves.
    pub running: bool,
    /// Its port.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// Whether the system trusts its certificate authority.
    pub trusted: bool,
    /// Why it does not run, when it does not.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// The certificate authority's file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ca_file: Option<PathBuf>,
    /// The fingerprint of the key its certificates use, for the camera.
    #[serde(skip)]
    pub pin: Option<String>,
}

/// What takes the pictures.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct CameraView {
    /// The browser it uses. None: this computer has none it can use.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub browser: Option<String>,
}

/// What the event stream sends after the first snapshot.
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Update {
    /// Everything changed: projects came or went, or the settings changed.
    Snapshot {
        /// The new state.
        snapshot: Box<Snapshot>,
    },
    /// A project's recipe or worktrees changed.
    Project {
        /// The project.
        project: Box<ProjectView>,
    },
    /// A worktree's instances or runs changed.
    Worktree {
        /// The project's id.
        project: String,
        /// The worktree.
        worktree: Box<WorktreeView>,
    },
    /// Someone did something.
    Activity {
        /// What.
        activity: Activity,
    },
}
