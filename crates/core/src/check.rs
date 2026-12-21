//! Checks a recipe before it is saved or run.
//!
//! The recipe page uses these problems to disable choices and explain why; the
//! API refuses to save a recipe with any of them; an agent's dry run returns
//! them.

use crate::address::is_label;
use crate::order::{Cycle, find_cycle};
use crate::recipe::{Command, Kind, Port, Ready, Recipe, StepId, When};
use serde::Serialize;
use std::collections::BTreeMap;

/// Something wrong with a recipe.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum Problem {
    /// A step or action name is not a lowercase DNS label.
    BadName {
        /// The name as written.
        name: String,
    },
    /// Two steps or actions share a name.
    Duplicate {
        /// The shared name.
        name: StepId,
    },
    /// A step or action waits for a step that does not exist.
    UnknownNeed {
        /// The step or action that waits.
        who: StepId,
        /// The missing step.
        need: StepId,
    },
    /// Steps wait for each other in a loop.
    Loop {
        /// The loop, first step repeated at the end.
        steps: Vec<StepId>,
    },
    /// The folder is absolute or leaves the worktree.
    BadFolder {
        /// The step or action.
        who: StepId,
        /// The folder as written.
        folder: String,
    },
    /// The command is empty.
    EmptyCommand {
        /// The step or action.
        who: StepId,
    },
    /// A once-step is marked as the worktree's main address.
    MainOnOnce {
        /// The step.
        step: StepId,
    },
    /// More than one step is marked main.
    TwoMains {
        /// The steps marked main.
        steps: Vec<StepId>,
    },
    /// A service is "ready when it finishes", which never happens while it runs.
    ServiceReadyWhenFinished {
        /// The step.
        step: StepId,
    },
    /// A once-step waits for an address or a port, which it does not have.
    OnceReadyOnAddress {
        /// The step.
        step: StepId,
    },
    /// "Ready when the output says" with no text.
    EmptyOutputText {
        /// The step.
        step: StepId,
    },
    /// A once-step has a fixed port, or a service re-runs on file changes.
    MisplacedSetting {
        /// The step.
        step: StepId,
    },
    /// Two services claim the same fixed port.
    PortTaken {
        /// The port.
        port: u16,
        /// The services that claim it.
        steps: Vec<StepId>,
    },
}

impl Problem {
    /// The steps or actions the problem is about.
    pub fn steps(&self) -> Vec<&StepId> {
        match self {
            Problem::BadName { .. } => Vec::new(),
            Problem::Duplicate { name } => vec![name],
            Problem::UnknownNeed { who, .. }
            | Problem::BadFolder { who, .. }
            | Problem::EmptyCommand { who } => vec![who],
            Problem::Loop { steps }
            | Problem::TwoMains { steps }
            | Problem::PortTaken { steps, .. } => steps.iter().collect(),
            Problem::MainOnOnce { step }
            | Problem::ServiceReadyWhenFinished { step }
            | Problem::OnceReadyOnAddress { step }
            | Problem::EmptyOutputText { step }
            | Problem::MisplacedSetting { step } => vec![step],
        }
    }

    /// Whether the problem stops starting `steps` together. Two services on
    /// one fixed port can live in a recipe as alternatives, as long as they
    /// never start together.
    pub fn blocks(&self, steps: &[StepId]) -> bool {
        let involved = self.steps();
        match self {
            Problem::BadName { name } => steps.iter().any(|s| s.as_str() == name),
            Problem::PortTaken { .. } => involved.iter().filter(|s| steps.contains(s)).count() > 1,
            _ => involved.iter().any(|s| steps.contains(s)),
        }
    }

    /// A sentence for the window, in English like the rest of the UI.
    pub fn message(&self) -> String {
        match self {
            Problem::BadName { name } => format!(
                "“{name}” can’t be part of an address: use lowercase letters, digits and dashes"
            ),
            Problem::Duplicate { name } => format!("Two steps are called “{name}”"),
            Problem::UnknownNeed { who, need } => {
                format!("{who} waits for {need}, which isn’t in the recipe")
            }
            Problem::Loop { steps } => format!(
                "These steps wait for each other: {}",
                steps
                    .iter()
                    .map(StepId::as_str)
                    .collect::<Vec<_>>()
                    .join(" → ")
            ),
            Problem::BadFolder { who, folder } => {
                format!("{who} runs in “{folder}”, which is outside the worktree")
            }
            Problem::EmptyCommand { who } => format!("{who} has no command"),
            Problem::MainOnOnce { step } => {
                format!("{step} runs once, so it can’t be the main address")
            }
            Problem::TwoMains { steps } => format!(
                "Only one step can be the main address: {}",
                steps
                    .iter()
                    .map(StepId::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Problem::ServiceReadyWhenFinished { step } => {
                format!("{step} keeps running, so it never finishes: pick another ready check")
            }
            Problem::OnceReadyOnAddress { step } => {
                format!("{step} runs once and has no address: it’s ready when it finishes")
            }
            Problem::EmptyOutputText { step } => {
                format!("{step} waits for its output, but for no text")
            }
            Problem::MisplacedSetting { step } => {
                format!("{step} has a setting that only fits the other kind of step")
            }
            Problem::PortTaken { port, steps } => format!(
                "Port {port} is used by {}",
                steps
                    .iter()
                    .map(StepId::as_str)
                    .collect::<Vec<_>>()
                    .join(" and ")
            ),
        }
    }
}

/// Every problem in the recipe, in a stable order. An empty list means the
/// recipe can be saved and run.
pub fn check(recipe: &Recipe) -> Vec<Problem> {
    let mut problems = Vec::new();

    // Names: valid, and unique across steps and actions.
    let mut seen: BTreeMap<&StepId, usize> = BTreeMap::new();
    let names = recipe
        .steps
        .iter()
        .map(|s| &s.id)
        .chain(recipe.actions.iter().map(|a| &a.id));
    for id in names {
        if !is_label(id.as_str()) {
            problems.push(Problem::BadName {
                name: id.as_str().to_owned(),
            });
        }
        *seen.entry(id).or_default() += 1;
    }
    for (id, n) in &seen {
        if *n > 1 {
            problems.push(Problem::Duplicate {
                name: (*id).clone(),
            });
        }
    }

    // What every step and action runs, and where.
    let commands = recipe
        .steps
        .iter()
        .map(|s| (&s.id, &s.folder, &s.command, &s.needs))
        .chain(
            recipe
                .actions
                .iter()
                .map(|a| (&a.id, &a.folder, &a.command, &a.needs)),
        );
    for (id, folder, command, needs) in commands {
        if !folder_ok(folder) {
            problems.push(Problem::BadFolder {
                who: id.clone(),
                folder: folder.clone(),
            });
        }
        let empty = match command {
            Command::Script { name } => name.trim().is_empty(),
            Command::Exec { argv } => argv.first().is_none_or(|p| p.trim().is_empty()),
        };
        if empty {
            problems.push(Problem::EmptyCommand { who: id.clone() });
        }
        for need in needs {
            if recipe.step(need).is_none() {
                problems.push(Problem::UnknownNeed {
                    who: id.clone(),
                    need: need.clone(),
                });
            }
        }
    }

    if let Some(Cycle(steps)) = find_cycle(recipe) {
        problems.push(Problem::Loop { steps });
    }

    // Settings that fit only one kind of step.
    for s in &recipe.steps {
        match s.kind {
            Kind::Once => {
                if s.main {
                    problems.push(Problem::MainOnOnce { step: s.id.clone() });
                }
                if matches!(s.ready, Ready::Address { .. } | Ready::Port) {
                    problems.push(Problem::OnceReadyOnAddress { step: s.id.clone() });
                }
                if matches!(s.port, Port::Fixed(_)) {
                    problems.push(Problem::MisplacedSetting { step: s.id.clone() });
                }
            }
            Kind::Service => {
                if s.ready == Ready::Finished {
                    problems.push(Problem::ServiceReadyWhenFinished { step: s.id.clone() });
                }
                if matches!(s.when, When::FilesChanged { .. }) {
                    problems.push(Problem::MisplacedSetting { step: s.id.clone() });
                }
            }
        }
        if let Ready::Output { contains } = &s.ready
            && contains.trim().is_empty()
        {
            problems.push(Problem::EmptyOutputText { step: s.id.clone() });
        }
    }

    let mains: Vec<StepId> = recipe
        .steps
        .iter()
        .filter(|s| s.main)
        .map(|s| s.id.clone())
        .collect();
    if mains.len() > 1 {
        problems.push(Problem::TwoMains { steps: mains });
    }

    let mut ports: BTreeMap<u16, Vec<StepId>> = BTreeMap::new();
    for s in &recipe.steps {
        if let Port::Fixed(p) = s.port {
            ports.entry(p).or_default().push(s.id.clone());
        }
    }
    for (port, steps) in ports {
        if steps.len() > 1 {
            problems.push(Problem::PortTaken { port, steps });
        }
    }

    problems
}

/// A folder relative to the worktree that stays inside it.
fn folder_ok(folder: &str) -> bool {
    let f = folder.replace('\\', "/");
    !f.is_empty()
        && !f.starts_with('/')
        && !(f.len() >= 2 && f.as_bytes()[1] == b':')
        && f.split('/').all(|part| part != "..")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recipe::{Action, Step};

    fn service(id: &str) -> Step {
        Step {
            id: id.into(),
            folder: ".".into(),
            command: Command::Script { name: "dev".into() },
            kind: Kind::Service,
            ready: Ready::Address { path: None },
            needs: vec![],
            main: false,
            port: Port::Auto,
            when: When::EveryStart,
            env: Default::default(),
        }
    }

    fn once(id: &str) -> Step {
        Step {
            kind: Kind::Once,
            ready: Ready::Finished,
            ..service(id)
        }
    }

    fn codes(r: &Recipe) -> Vec<String> {
        check(r).iter().map(serde_json_code).collect()
    }

    fn serde_json_code(p: &Problem) -> String {
        let v = serde_json::to_value(p).unwrap();
        v["code"].as_str().unwrap().to_owned()
    }

    #[test]
    fn a_good_recipe_has_no_problems() {
        let mut web = service("web");
        web.needs = vec!["install".into()];
        web.main = true;
        let r = Recipe {
            steps: vec![once("install"), web],
            actions: vec![Action {
                id: "test".into(),
                folder: "apps/web".into(),
                command: Command::Script {
                    name: "test".into(),
                },
                needs: vec!["web".into()],
            }],
        };
        assert!(check(&r).is_empty(), "{:?}", check(&r));
    }

    #[test]
    fn names_must_be_labels_and_unique() {
        let r = Recipe {
            steps: vec![service("Web"), service("api"), service("api")],
            actions: vec![],
        };
        assert_eq!(codes(&r), vec!["bad_name", "duplicate"]);
    }

    #[test]
    fn needs_must_exist_and_not_loop() {
        let mut a = service("a");
        a.needs = vec!["b".into(), "ghost".into()];
        let mut b = service("b");
        b.needs = vec!["a".into()];
        let r = Recipe {
            steps: vec![a, b],
            actions: vec![],
        };
        assert_eq!(codes(&r), vec!["unknown_need", "loop"]);
    }

    #[test]
    fn settings_must_fit_the_kind() {
        let mut i = once("install");
        i.main = true;
        i.ready = Ready::Port;
        let mut w = service("web");
        w.ready = Ready::Finished;
        let r = Recipe {
            steps: vec![i, w],
            actions: vec![],
        };
        assert_eq!(
            codes(&r),
            vec![
                "main_on_once",
                "once_ready_on_address",
                "service_ready_when_finished"
            ]
        );
    }

    #[test]
    fn folders_stay_inside() {
        for (folder, ok) in [
            (".", true),
            ("apps/web", true),
            ("../x", false),
            ("/abs", false),
            ("C:\\x", false),
            ("a/../../b", false),
            ("", false),
        ] {
            assert_eq!(folder_ok(folder), ok, "{folder}");
        }
    }

    #[test]
    fn one_main_and_one_owner_per_fixed_port() {
        let mut a = service("a");
        a.main = true;
        a.port = Port::Fixed(5432);
        let mut b = service("b");
        b.main = true;
        b.port = Port::Fixed(5432);
        let r = Recipe {
            steps: vec![a, b],
            actions: vec![],
        };
        assert_eq!(codes(&r), vec!["two_mains", "port_taken"]);
    }

    #[test]
    fn problems_block_only_what_they_touch() {
        let p = Problem::PortTaken {
            port: 3000,
            steps: vec!["app".into(), "app-prod".into()],
        };
        assert!(!p.blocks(&["app".into(), "api".into()]));
        assert!(p.blocks(&["app".into(), "app-prod".into()]));
        let l = Problem::Loop {
            steps: vec!["a".into(), "b".into(), "a".into()],
        };
        assert!(l.blocks(&["b".into()]));
        assert!(!l.blocks(&["c".into()]));
    }

    #[test]
    fn messages_read_well() {
        let p = Problem::Loop {
            steps: vec!["api".into(), "web".into(), "api".into()],
        };
        assert_eq!(
            p.message(),
            "These steps wait for each other: api → web → api"
        );
    }

    #[test]
    fn empty_commands_and_output_text() {
        let mut a = service("a");
        a.command = Command::Exec { argv: vec![] };
        a.ready = Ready::Output {
            contains: " ".into(),
        };
        let r = Recipe {
            steps: vec![a],
            actions: vec![],
        };
        assert_eq!(codes(&r), vec!["empty_command", "empty_output_text"]);
    }
}
