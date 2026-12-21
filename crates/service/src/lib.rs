//! Treehost's background service (ADR-0001): it finds projects and their
//! worktrees, keeps their recipes, runs their steps and actions, and serves
//! the API that the window, the CLI and agents use.

pub mod api;
pub mod ca;
pub mod camera;
pub mod dekit;
pub mod git;
pub mod home;
pub mod icon;
pub mod logs;
pub mod procs;
pub mod proxy;
pub mod ready;
pub mod scan;
pub mod settings;
pub mod shellenv;
pub mod store;
pub mod supervisor;
pub mod trust;
pub mod view;
pub mod work;

/// This build's version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
