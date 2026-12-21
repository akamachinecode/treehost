//! How a step is launched: its arguments and its environment.
//!
//! This replaces the patches the field notes collected: `portless` wrapping a
//! command for its port, `sh -c` for tools that ignore `PORT`, and hand-kept
//! lists of agent variables to unset.

use crate::recipe::{Command, Step, StepId};
use std::collections::BTreeMap;

/// Variables that make tools behave as if an agent ran them (Astro 7, for
/// example, moves `astro dev` to the background). A dev server never gets them,
/// whoever started Portplane.
pub const AGENT_VARIABLES: &[&str] = &[
    "AI_AGENT",
    "AGENT",
    "CLAUDECODE",
    "CURSOR_TRACE_ID",
    "CODEX_THREAD_ID",
];

/// Prefixes of variables set by coding agents and the apps that host them.
pub const AGENT_PREFIXES: &[&str] = &["CLAUDE_CODE_", "CODEX_", "T3CODE_", "CURSOR_AGENT"];

/// The package manager a project uses, from its lockfile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackageManager {
    /// `pnpm-lock.yaml`
    Pnpm,
    /// `package-lock.json`
    Npm,
    /// `yarn.lock`
    Yarn,
    /// `bun.lock` or `bun.lockb`
    Bun,
}

impl PackageManager {
    /// Picks the package manager from the files in the project's root.
    pub fn from_files<S: AsRef<str>>(files: &[S]) -> Option<Self> {
        let has = |n: &str| files.iter().any(|f| f.as_ref() == n);
        if has("pnpm-lock.yaml") {
            Some(Self::Pnpm)
        } else if has("bun.lock") || has("bun.lockb") {
            Some(Self::Bun)
        } else if has("yarn.lock") {
            Some(Self::Yarn)
        } else if has("package-lock.json") {
            Some(Self::Npm)
        } else {
            None
        }
    }

    /// The program's name.
    pub fn program(self) -> &'static str {
        match self {
            Self::Pnpm => "pnpm",
            Self::Npm => "npm",
            Self::Yarn => "yarn",
            Self::Bun => "bun",
        }
    }

    /// The lockfile an install step re-runs on.
    pub fn lockfile(self) -> &'static str {
        match self {
            Self::Pnpm => "pnpm-lock.yaml",
            Self::Npm => "package-lock.json",
            Self::Yarn => "yarn.lock",
            Self::Bun => "bun.lock",
        }
    }

    /// The arguments that run `script` with `extra` passed on to it. npm needs
    /// `--` before them; the others pass them on as they are. The field notes'
    /// rule holds: always spell out `run`.
    pub fn run(self, script: &str, extra: &[String]) -> Vec<String> {
        let mut argv = vec![
            self.program().to_owned(),
            "run".to_owned(),
            script.to_owned(),
        ];
        if !extra.is_empty() {
            if self == Self::Npm {
                argv.push("--".to_owned());
            }
            argv.extend(extra.iter().cloned());
        }
        argv
    }
}

/// A dev server whose port Portplane must pass as a flag, because it ignores
/// `PORT`.
#[derive(Debug, PartialEq, Eq)]
pub struct Framework {
    /// A name to show: "Vite".
    pub name: &'static str,
    /// The program the script runs.
    pub program: &'static str,
    /// The subcommands that serve; empty when the program serves without one.
    pub serves: &'static [&'static str],
    /// The flags it needs, with `{port}` for the port.
    pub flags: &'static [&'static str],
}

/// Frameworks that need flags. Frameworks that read `PORT` (Next.js, Nuxt
/// through listhen, most Node servers) need nothing and are not listed.
pub const FRAMEWORKS: &[Framework] = &[
    Framework {
        name: "Vite",
        program: "vite",
        serves: &["", "dev", "serve", "preview"],
        flags: &["--port", "{port}", "--strictPort", "--host", "127.0.0.1"],
    },
    Framework {
        name: "Astro",
        program: "astro",
        serves: &["dev", "preview", "start"],
        flags: &["--port", "{port}", "--host", "127.0.0.1"],
    },
    Framework {
        name: "Sanity",
        program: "sanity",
        serves: &["dev", "start", "preview"],
        flags: &["--port", "{port}", "--host", "127.0.0.1"],
    },
    Framework {
        name: "Remotion",
        program: "remotion",
        serves: &["studio", "preview"],
        flags: &["--port", "{port}"],
    },
    Framework {
        name: "Storybook",
        program: "storybook",
        serves: &["dev"],
        flags: &["--port", "{port}", "--host", "127.0.0.1"],
    },
    Framework {
        name: "Angular",
        program: "ng",
        serves: &["serve"],
        flags: &["--port", "{port}", "--host", "127.0.0.1"],
    },
    Framework {
        name: "React Router",
        program: "react-router",
        serves: &["dev"],
        flags: &["--port", "{port}", "--host", "127.0.0.1"],
    },
];

/// The command a `package.json` script really runs: the last part of a `&&`
/// chain, without leading `VAR=value` assignments or `cross-env`. For
/// `prisma generate && cross-env NODE_ENV=development vite --open` it gives
/// `["vite", "--open"]`.
pub fn server_words(script: &str) -> Vec<&str> {
    let last = script.rsplit("&&").next().unwrap_or(script);
    let words: Vec<&str> = last.split_whitespace().collect();
    let mut i = 0;
    while i < words.len() {
        let w = words[i];
        if w == "cross-env" || w == "env" || is_assignment(w) {
            i += 1;
        } else {
            break;
        }
    }
    words[i..].to_vec()
}

/// The framework a script serves with, if it is one that needs flags.
pub fn framework(script: &str) -> Option<&'static Framework> {
    let words = server_words(script);
    let program = words.first()?;
    let program = program.rsplit('/').next().unwrap_or(program);
    let sub = words
        .get(1)
        .filter(|w| !w.starts_with('-'))
        .copied()
        .unwrap_or("");
    FRAMEWORKS
        .iter()
        .find(|f| f.program == program && f.serves.contains(&sub))
}

/// A port written into a script (`--port 3001`, `--port=3001`, `-p 3001`, or
/// `PORT=3001`). It wins over anything Portplane passes, as the field notes
/// found; the recipe page says so and offers to use it as a fixed port.
pub fn hardcoded_port(script: &str) -> Option<u16> {
    let words: Vec<&str> = script.split_whitespace().collect();
    for (i, w) in words.iter().enumerate() {
        let value = if let Some(v) = w.strip_prefix("--port=") {
            Some(v)
        } else if let Some(v) = w.strip_prefix("PORT=") {
            Some(v)
        } else if *w == "--port" || *w == "-p" {
            words.get(i + 1).copied()
        } else {
            None
        };
        if let Some(p) = value.and_then(|v| v.trim_matches(['"', '\'']).parse().ok()) {
            return Some(p);
        }
    }
    None
}

/// What a step runs: its program and arguments, with no shell.
///
/// - A script runs through the package manager, plus the framework's port
///   flags when the script is a known framework, a port is given, and the
///   script does not set a port itself. `script` is the script's text from
///   `package.json`, when known.
/// - A program's `$PORT` and `${PORT}` are replaced by the port.
pub fn argv(
    command: &Command,
    pm: PackageManager,
    script: Option<&str>,
    port: Option<u16>,
) -> Vec<String> {
    match command {
        Command::Script { name } => {
            let extra = match (script, port) {
                (Some(body), Some(port)) if hardcoded_port(body).is_none() => framework(body)
                    .map(|f| {
                        f.flags
                            .iter()
                            .map(|a| a.replace("{port}", &port.to_string()))
                            .collect()
                    })
                    .unwrap_or_default(),
                _ => Vec::new(),
            };
            pm.run(name, &extra)
        }
        Command::Exec { argv } => match port {
            Some(port) => {
                let p = port.to_string();
                argv.iter()
                    .map(|a| a.replace("${PORT}", &p).replace("$PORT", &p))
                    .collect()
            }
            None => argv.clone(),
        },
    }
}

/// Another service of the same worktree, as a step sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sibling {
    /// Its name.
    pub id: StepId,
    /// Its address, for browsers and for anything that resolves `.localhost`.
    pub url: String,
    /// Its port on 127.0.0.1, for calls from one server to another.
    pub port: Option<u16>,
}

/// What Portplane knows when it launches a step in a worktree.
#[derive(Debug)]
pub struct Context<'a> {
    /// The environment Portplane starts from: the user's login shell's, read
    /// once, not the environment of whoever started Portplane.
    pub base: &'a BTreeMap<String, String>,
    /// The port of this step, when it has one.
    pub port: Option<u16>,
    /// This step's own address, when it has one.
    pub url: Option<&'a str>,
    /// The worktree's other services.
    pub siblings: &'a [Sibling],
    /// The worktree's label (`main` for the main checkout).
    pub worktree: &'a str,
    /// Portplane's CA certificate, so Node trusts the local HTTPS addresses.
    pub ca_file: Option<&'a str>,
}

/// The environment a step runs with:
///
/// 1. the base environment, without agent variables;
/// 2. `PORT` and `HOST=127.0.0.1` when the step has a port;
/// 3. `PORTPLANE_URL` with its own address, and for each other service its
///    address as `<STEP>_URL` and its port as `<STEP>_PORT`;
/// 4. `NODE_EXTRA_CA_CERTS` and `PORTPLANE_WORKTREE`;
/// 5. the step's own variables last: a value replaces, a `null` removes.
pub fn environment(step: &Step, ctx: &Context<'_>) -> BTreeMap<String, String> {
    let mut env: BTreeMap<String, String> = ctx
        .base
        .iter()
        .filter(|(k, _)| !is_agent_variable(k))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    if let Some(port) = ctx.port {
        env.insert("PORT".into(), port.to_string());
        env.insert("HOST".into(), "127.0.0.1".into());
    }
    if let Some(url) = ctx.url {
        env.insert("PORTPLANE_URL".into(), url.to_owned());
    }
    for s in ctx.siblings {
        if s.id != step.id {
            env.insert(s.id.url_variable(), s.url.clone());
            if let Some(port) = s.port {
                let var = s.id.url_variable();
                env.insert(format!("{}_PORT", &var[..var.len() - 4]), port.to_string());
            }
        }
    }
    if let Some(ca) = ctx.ca_file {
        env.insert("NODE_EXTRA_CA_CERTS".into(), ca.to_owned());
    }
    env.insert("PORTPLANE_WORKTREE".into(), ctx.worktree.to_owned());
    for (k, v) in &step.env {
        match v {
            Some(v) => env.insert(k.clone(), v.clone()),
            None => env.remove(k),
        };
    }
    env
}

/// Whether a variable comes from a coding agent.
pub fn is_agent_variable(name: &str) -> bool {
    AGENT_VARIABLES.contains(&name) || AGENT_PREFIXES.iter().any(|p| name.starts_with(p))
}

fn is_assignment(word: &str) -> bool {
    match word.split_once('=') {
        Some((name, _)) => {
            !name.is_empty()
                && name
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recipe::{Kind, Port, Ready, When};

    fn script(name: &str) -> Command {
        Command::Script { name: name.into() }
    }

    #[test]
    fn package_manager_from_lockfiles() {
        assert_eq!(
            PackageManager::from_files(&["package.json", "pnpm-lock.yaml"]),
            Some(PackageManager::Pnpm)
        );
        assert_eq!(
            PackageManager::from_files(&["bun.lockb"]),
            Some(PackageManager::Bun)
        );
        assert_eq!(
            PackageManager::from_files(&["package-lock.json"]),
            Some(PackageManager::Npm)
        );
        assert_eq!(PackageManager::from_files(&["Cargo.toml"]), None);
    }

    #[test]
    fn frameworks_are_found_through_chains_and_wrappers() {
        assert_eq!(framework("vite").unwrap().name, "Vite");
        assert_eq!(framework("vite --open").unwrap().name, "Vite");
        assert_eq!(
            framework("prisma generate && cross-env NODE_ENV=development vite dev")
                .unwrap()
                .name,
            "Vite"
        );
        assert_eq!(framework("astro dev").unwrap().name, "Astro");
        assert_eq!(
            framework("./node_modules/.bin/sanity dev").unwrap().name,
            "Sanity"
        );
        assert!(framework("vite build").is_none());
        assert!(framework("astro build").is_none());
        assert!(framework("next dev").is_none(), "Next.js reads PORT");
        assert!(framework("node server.js").is_none());
    }

    #[test]
    fn hardcoded_ports_are_found() {
        assert_eq!(hardcoded_port("next dev --port 3001"), Some(3001));
        assert_eq!(hardcoded_port("next dev -p 3001"), Some(3001));
        assert_eq!(hardcoded_port("vite --port=5173"), Some(5173));
        assert_eq!(hardcoded_port("PORT=8080 node server.js"), Some(8080));
        assert_eq!(hardcoded_port("vite"), None);
    }

    #[test]
    fn scripts_get_port_flags_only_when_needed() {
        let pm = PackageManager::Pnpm;
        assert_eq!(
            argv(&script("dev"), pm, Some("vite"), Some(4312)),
            [
                "pnpm",
                "run",
                "dev",
                "--port",
                "4312",
                "--strictPort",
                "--host",
                "127.0.0.1"
            ]
        );
        assert_eq!(
            argv(&script("dev"), pm, Some("next dev"), Some(4312)),
            ["pnpm", "run", "dev"]
        );
        assert_eq!(
            argv(&script("dev"), pm, Some("vite --port 5173"), Some(4312)),
            ["pnpm", "run", "dev"]
        );
        assert_eq!(
            argv(&script("codegen"), pm, Some("prisma generate"), Some(4312)),
            ["pnpm", "run", "codegen"]
        );
        assert_eq!(argv(&script("dev"), pm, None, None), ["pnpm", "run", "dev"]);
        assert_eq!(
            argv(
                &script("dev"),
                PackageManager::Npm,
                Some("astro dev"),
                Some(4000)
            ),
            [
                "npm",
                "run",
                "dev",
                "--",
                "--port",
                "4000",
                "--host",
                "127.0.0.1"
            ]
        );
    }

    #[test]
    fn programs_get_their_port_without_a_shell() {
        let cmd = Command::Exec {
            argv: vec![
                "php".into(),
                "-S".into(),
                "127.0.0.1:$PORT".into(),
                "-t".into(),
                "${PORT}".into(),
            ],
        };
        assert_eq!(
            argv(&cmd, PackageManager::Pnpm, None, Some(4100)),
            ["php", "-S", "127.0.0.1:4100", "-t", "4100"]
        );
    }

    fn step() -> Step {
        let mut env = BTreeMap::new();
        env.insert("FEATURE".to_owned(), Some("on".to_owned()));
        env.insert("NODE_OPTIONS".to_owned(), None);
        Step {
            id: "web".into(),
            folder: "apps/web".into(),
            command: script("dev"),
            kind: Kind::Service,
            ready: Ready::Address { path: None },
            needs: vec!["api".into()],
            main: true,
            port: Port::Auto,
            when: When::EveryStart,
            env,
        }
    }

    #[test]
    fn environment_is_clean_and_complete() {
        let base: BTreeMap<String, String> = [
            ("PATH", "/usr/bin"),
            ("CLAUDECODE", "1"),
            ("AI_AGENT", "claude"),
            ("T3CODE_THREAD_ID", "abc"),
            ("CLAUDE_CODE_ENTRYPOINT", "cli"),
            ("NODE_OPTIONS", "--inspect"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        let siblings = vec![
            Sibling {
                id: StepId::new("api"),
                url: "https://api.redesign.shop.localhost".to_owned(),
                port: Some(4100),
            },
            Sibling {
                id: StepId::new("web"),
                url: "https://redesign.shop.localhost".to_owned(),
                port: Some(4312),
            },
        ];
        let env = environment(
            &step(),
            &Context {
                base: &base,
                port: Some(4312),
                url: Some("https://redesign.shop.localhost"),
                siblings: &siblings,
                worktree: "redesign",
                ca_file: Some("/ca.pem"),
            },
        );
        let expect: BTreeMap<String, String> = [
            ("API_PORT", "4100"),
            ("API_URL", "https://api.redesign.shop.localhost"),
            ("FEATURE", "on"),
            ("HOST", "127.0.0.1"),
            ("NODE_EXTRA_CA_CERTS", "/ca.pem"),
            ("PATH", "/usr/bin"),
            ("PORT", "4312"),
            ("PORTPLANE_URL", "https://redesign.shop.localhost"),
            ("PORTPLANE_WORKTREE", "redesign"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        assert_eq!(env, expect);
    }
}
