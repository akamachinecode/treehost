//! Treehost's model, as described in ADR-0001.
//!
//! A **project** is a git repository. It has one **recipe** and many **worktrees**.
//! The recipe lists **steps** (services that keep running, and once-steps that
//! finish) and **actions** (tests, builds, migrations, run on demand). One step
//! running in one worktree is an **instance**, with a port and an address.
//!
//! This crate has no input or output: it checks recipes, works out the start
//! order, names addresses, prepares commands and environments, and moves
//! instances between states. The service does the rest.

pub mod address;
pub mod cause;
pub mod check;
pub mod launch;
pub mod order;
pub mod recipe;
pub mod state;

pub use check::{Problem, check};
pub use recipe::{Action, Command, Kind, Port, Ready, Recipe, Step, StepId, When};
pub use state::{Event, Failure, State};
