//! A project's recipe: how it starts, and what can be run on demand.
//!
//! The recipe is built in the window and stored as JSON. Its shape is the
//! contract between the window, the CLI, agents (through MCP) and the service.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

/// The name of a step or an action. It is also the first label of the step's
/// address (`api.<worktree>.<project>.localhost`) and the prefix of the
/// variable other steps receive (`API_URL`), so it is a lowercase DNS label.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StepId(String);

impl StepId {
    /// Wraps a name. Whether it is a valid label is for [`crate::check`] to say.
    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }

    /// The name as written.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The environment variable that carries this step's address to the other
    /// steps of its worktree: `web` gives `WEB_URL`, `my-api` gives `MY_API_URL`.
    pub fn url_variable(&self) -> String {
        let mut name: String = self
            .0
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_uppercase()
                } else {
                    '_'
                }
            })
            .collect();
        name.push_str("_URL");
        name
    }
}

impl fmt::Display for StepId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for StepId {
    fn from(name: &str) -> Self {
        Self::new(name)
    }
}

/// How a project starts and what it can run on demand. Every worktree of the
/// project uses the same recipe.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recipe {
    /// Services and once-steps, in the order the user arranged them. The start
    /// order comes from `needs`, not from this order; this order only breaks ties.
    pub steps: Vec<Step>,
    /// Commands run on demand: tests, builds, migrations.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<Action>,
}

impl Recipe {
    /// The step with this id.
    pub fn step(&self, id: &StepId) -> Option<&Step> {
        self.steps.iter().find(|s| &s.id == id)
    }

    /// The action with this id.
    pub fn action(&self, id: &StepId) -> Option<&Action> {
        self.actions.iter().find(|a| &a.id == id)
    }

    /// The step whose address is the worktree's own address: the one marked
    /// main, else the first service.
    pub fn main_step(&self) -> Option<&Step> {
        self.steps
            .iter()
            .find(|s| s.main)
            .or_else(|| self.steps.iter().find(|s| s.kind == Kind::Service))
    }
}

/// One step of a recipe.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    /// Its name.
    pub id: StepId,
    /// The folder it runs in, relative to the worktree's root, with `/`
    /// separators. `.` is the root.
    #[serde(default = "root")]
    pub folder: String,
    /// What it runs.
    pub command: Command,
    /// Whether it keeps running or finishes.
    pub kind: Kind,
    /// When the steps that wait for it may start.
    pub ready: Ready,
    /// The steps that must be ready before this one starts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<StepId>,
    /// Whether its address is the worktree's own address.
    #[serde(default, skip_serializing_if = "is_false")]
    pub main: bool,
    /// The port it listens on.
    #[serde(default, skip_serializing_if = "Port::is_auto")]
    pub port: Port,
    /// For a once-step: when it runs again.
    #[serde(default, skip_serializing_if = "When::is_every_start")]
    pub when: When,
    /// Extra variables. A `null` value removes a variable the step would
    /// otherwise get.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, Option<String>>,
}

/// Something run on demand in a worktree: tests, a build, a migration.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Action {
    /// Its name, shown on its button.
    pub id: StepId,
    /// The folder it runs in, as for a step.
    #[serde(default = "root")]
    pub folder: String,
    /// What it runs.
    pub command: Command,
    /// Steps that must be ready first. End-to-end tests need the web app, and
    /// get its address as `WEB_URL`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<StepId>,
}

/// What a step or an action runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    /// A script of the folder's `package.json`, run with the project's package
    /// manager. Portplane adds the port flags the framework needs.
    Script {
        /// The script's name, such as `dev`.
        name: String,
    },
    /// Any program with its arguments, without a shell. `$PORT` and `${PORT}`
    /// in an argument are replaced by the step's port.
    Exec {
        /// The program and its arguments.
        argv: Vec<String>,
    },
}

/// Whether a step keeps running or finishes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// It keeps running: an API, a web app, a database.
    Service,
    /// It runs before the rest and finishes: an install, code generation.
    Once,
}

/// When a step counts as ready, so the steps that wait for it may start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Ready {
    /// Its address answers an HTTP request, with any status. With a path, that
    /// path must answer with a status below 500.
    Address {
        /// The path to ask, such as `/health`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
    },
    /// Its port accepts a connection.
    Port,
    /// Its output contains this text.
    Output {
        /// The text to wait for.
        contains: String,
    },
    /// It exits with status 0. Only for once-steps.
    Finished,
}

/// The port a service listens on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Port {
    /// Portplane picks a free one and passes it as `PORT` and, for frameworks
    /// that ignore `PORT`, as a flag.
    #[default]
    Auto,
    /// The service always uses this port, such as a database from Compose.
    Fixed(u16),
}

impl Port {
    fn is_auto(&self) -> bool {
        *self == Port::Auto
    }
}

/// When a once-step runs again.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum When {
    /// Every time its worktree starts.
    #[default]
    EveryStart,
    /// Only when one of these files changed since its last success in that
    /// worktree. An install uses its lockfile.
    FilesChanged {
        /// Paths relative to the step's folder.
        files: Vec<String>,
    },
}

impl When {
    fn is_every_start(&self) -> bool {
        *self == When::EveryStart
    }
}

fn root() -> String {
    ".".to_owned()
}

fn is_false(b: &bool) -> bool {
    !b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_variable_is_upper_snake_case() {
        assert_eq!(StepId::new("web").url_variable(), "WEB_URL");
        assert_eq!(StepId::new("my-api").url_variable(), "MY_API_URL");
    }

    #[test]
    fn main_step_falls_back_to_the_first_service() {
        let mut recipe: Recipe = serde_json::from_str(
            r#"{"steps":[
              {"id":"install","command":{"type":"exec","argv":["pnpm","install","--frozen-lockfile"]},"kind":"once","ready":{"type":"finished"}},
              {"id":"api","command":{"type":"script","name":"dev"},"kind":"service","ready":{"type":"address"}},
              {"id":"web","command":{"type":"script","name":"dev"},"kind":"service","ready":{"type":"address"}}
            ]}"#,
        )
        .unwrap();
        assert_eq!(recipe.main_step().unwrap().id.as_str(), "api");
        recipe.steps[2].main = true;
        assert_eq!(recipe.main_step().unwrap().id.as_str(), "web");
    }

    #[test]
    fn defaults_are_left_out_of_json() {
        let step = Step {
            id: "web".into(),
            folder: "apps/web".into(),
            command: Command::Script { name: "dev".into() },
            kind: Kind::Service,
            ready: Ready::Address { path: None },
            needs: vec![],
            main: false,
            port: Port::Auto,
            when: When::EveryStart,
            env: BTreeMap::new(),
        };
        let json = serde_json::to_string(&step).unwrap();
        assert_eq!(
            json,
            r#"{"id":"web","folder":"apps/web","command":{"type":"script","name":"dev"},"kind":"service","ready":{"type":"address"}}"#
        );
    }
}
