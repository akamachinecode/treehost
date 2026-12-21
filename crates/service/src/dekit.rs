//! Imports a project's tasks from dekit, so moving to Treehost keeps what
//! already works (ADR-0002).
//!
//! It reads `dekit.yaml` files from the project's folder and its parents
//! (one file at `~/Repos` often holds every project), with their `load:`
//! fragments. Values written with `!js` cannot be read and are skipped. Tasks
//! inside the project's main checkout become steps: the `portless` wrapper is dropped, `pnpm run x`
//! becomes the script `x`, and ports written into commands or ready checks
//! become fixed ports.

use serde_yaml_ng::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use treehost_core::address::unique_labels;
use treehost_core::launch::hardcoded_port;
use treehost_core::{Command, Kind, Port, Ready, Recipe, Step, StepId, When};

/// A task as declared in dekit.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Task {
    /// Its full path: `shop/web`.
    pub path: String,
    /// `job` or `service`.
    pub job: bool,
    /// Its argv, when known.
    pub cmd: Option<Vec<String>>,
    /// Its folder.
    pub dir: Option<PathBuf>,
    /// Full paths of what it waits for.
    pub deps: Vec<String>,
    /// `ready.tcp`, `ready.http`, `ready.log`.
    pub ready_tcp: Option<String>,
    /// `ready.http`.
    pub ready_http: Option<String>,
    /// `ready.log`.
    pub ready_log: Option<String>,
    /// String values of its env.
    pub env: BTreeMap<String, String>,
}

/// Reads `root/dekit.yaml` and its fragments.
pub fn load(root: &Path) -> Vec<Task> {
    let file = root.join("dekit.yaml");
    let Some(top) = read(&file) else {
        return Vec::new();
    };
    let (def_dir, def_env) = defaults(&top, root);
    let mut out = Vec::new();
    let mut seen = Vec::new();
    load_file(
        &file, &top, "", root, &def_dir, &def_env, &mut out, &mut seen,
    );
    out
}

fn read(file: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(file).ok()?;
    let v: Value = serde_yaml_ng::from_str(&text).ok()?;
    v.is_mapping().then_some(v)
}

fn untag(v: &Value) -> Option<&Value> {
    match v {
        Value::Tagged(_) => None, // !js
        other => Some(other),
    }
}

fn scalar(v: &Value) -> Option<String> {
    match untag(v)? {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn defaults(top: &Value, root: &Path) -> (PathBuf, BTreeMap<String, String>) {
    let d = top.get("defaults");
    let dir = d
        .and_then(|d| d.get("cwd"))
        .and_then(scalar)
        .map_or(root.to_path_buf(), |c| resolve(root, &c));
    let env = d.and_then(|d| d.get("env")).map(env_of).unwrap_or_default();
    (dir, env)
}

fn env_of(v: &Value) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    if let Some(m) = untag(v).and_then(Value::as_mapping) {
        for (k, v) in m {
            if let (Some(k), Some(v)) = (k.as_str(), scalar(v)) {
                out.insert(k.to_owned(), v);
            }
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn load_file(
    file: &Path,
    top: &Value,
    mount: &str,
    root: &Path,
    def_dir: &Path,
    def_env: &BTreeMap<String, String>,
    out: &mut Vec<Task>,
    seen: &mut Vec<PathBuf>,
) {
    if seen.iter().any(|s| s == file) {
        return;
    }
    seen.push(file.to_path_buf());
    let dir = file.parent().unwrap_or(root);
    if let Some(tasks) = top.get("tasks").and_then(Value::as_mapping) {
        for (k, v) in tasks {
            let Some(key) = k.as_str() else { continue };
            if key.ends_with('/') {
                continue;
            }
            out.push(task(&join(mount, key), v, dir, mount, def_dir, def_env));
        }
    }
    let Some(load) = top.get("load").and_then(Value::as_sequence) else {
        return;
    };
    for entry in load {
        let (pattern, at) = match entry {
            Value::String(s) => (s.clone(), String::new()),
            Value::Mapping(_) => (
                entry.get("file").and_then(scalar).unwrap_or_default(),
                entry.get("at").and_then(scalar).unwrap_or_default(),
            ),
            _ => continue,
        };
        if pattern.is_empty() {
            continue;
        }
        for m in glob(dir, &pattern) {
            if let Some(frag) = read(&m) {
                load_file(
                    &m,
                    &frag,
                    &join(mount, &at),
                    root,
                    def_dir,
                    def_env,
                    out,
                    seen,
                );
            }
        }
    }
}

fn task(
    path: &str,
    v: &Value,
    decl_dir: &Path,
    mount: &str,
    def_dir: &Path,
    def_env: &BTreeMap<String, String>,
) -> Task {
    let mut t = Task {
        path: path.to_owned(),
        ..Default::default()
    };
    t.job = v.get("type").and_then(scalar).as_deref() == Some("job");
    t.cmd = v.get("cmd").and_then(|c| match untag(c)? {
        Value::Sequence(items) => items.iter().map(scalar).collect::<Option<Vec<_>>>(),
        Value::String(s) => Some(split_words(s)),
        _ => None,
    });
    t.dir = match v.get("cwd") {
        Some(c) => scalar(c).map(|c| resolve(decl_dir, &c)),
        None => Some(def_dir.to_path_buf()),
    };
    if let Some(deps) = v.get("deps").and_then(Value::as_sequence) {
        for d in deps.iter().filter_map(scalar) {
            t.deps.push(match d.strip_prefix('/') {
                Some(abs) => abs.to_owned(),
                None => join(mount, &d),
            });
        }
    }
    if let Some(r) = v.get("ready") {
        t.ready_tcp = r.get("tcp").and_then(scalar);
        t.ready_http = r.get("http").and_then(scalar);
        t.ready_log = r.get("log").and_then(scalar);
    }
    t.env = match v.get("env") {
        Some(e) => env_of(e),
        None => def_env.clone(),
    };
    t
}

fn join(mount: &str, p: &str) -> String {
    let m = mount.trim_matches('/');
    if m.is_empty() {
        p.to_owned()
    } else {
        format!("{m}/{p}")
    }
}

fn resolve(base: &Path, p: &str) -> PathBuf {
    let p = if p == "~" || p.starts_with("~/") {
        dirs::home_dir().map_or_else(
            || PathBuf::from(p),
            |h| h.join(p.trim_start_matches('~').trim_start_matches('/')),
        )
    } else {
        PathBuf::from(p)
    };
    let full = if p.is_absolute() { p } else { base.join(p) };
    normalize(&full)
}

fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

/// Expands a `load:` pattern: `*` within a folder name, `**` across folders.
fn glob(dir: &Path, pattern: &str) -> Vec<PathBuf> {
    let pattern = pattern.trim_start_matches("./");
    if !pattern.contains(['*', '?']) {
        let p = resolve(dir, pattern);
        return if p.is_file() { vec![p] } else { Vec::new() };
    }
    let parts: Vec<&str> = pattern.split('/').collect();
    let mut out = Vec::new();
    walk(dir, &parts, &mut out);
    out.sort();
    out
}

fn walk(dir: &Path, parts: &[&str], out: &mut Vec<PathBuf>) {
    let Some((first, rest)) = parts.split_first() else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let entries: Vec<_> = entries.filter_map(Result::ok).collect();
    if *first == "**" {
        walk(dir, rest, out);
        for e in &entries {
            let name = e.file_name().to_string_lossy().into_owned();
            if e.path().is_dir() && name != "node_modules" && name != ".git" {
                walk(&e.path(), parts, out);
            }
        }
        return;
    }
    for e in entries {
        let name = e.file_name().to_string_lossy().into_owned();
        if !matches(first, &name) {
            continue;
        }
        let p = e.path();
        if rest.is_empty() {
            if p.is_file() {
                out.push(p);
            }
        } else if p.is_dir() {
            walk(&p, rest, out);
        }
    }
}

fn matches(pattern: &str, name: &str) -> bool {
    fn go(p: &[char], n: &[char]) -> bool {
        match (p.first(), n.first()) {
            (None, None) => true,
            (Some('*'), _) => go(&p[1..], n) || (!n.is_empty() && go(p, &n[1..])),
            (Some('?'), Some(_)) => go(&p[1..], &n[1..]),
            (Some(a), Some(b)) if a == b => go(&p[1..], &n[1..]),
            _ => false,
        }
    }
    go(
        &pattern.chars().collect::<Vec<_>>(),
        &name.chars().collect::<Vec<_>>(),
    )
}

/// Splits a command string the way a shell would, quotes included, without running one.
pub fn split_words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut has = false;
    let mut quote: Option<char> = None;
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match quote {
            Some(q) if c == q => quote = None,
            Some('"') if c == '\\' => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            }
            Some(_) => cur.push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                has = true;
            }
            None if c == '\\' => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            }
            None if c.is_whitespace() => {
                if has || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                has = false;
            }
            None => cur.push(c),
        }
    }
    if has || !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// What a dekit command means for a step.
#[derive(Debug, PartialEq)]
struct Unwrapped {
    argv: Vec<String>,
    port: Option<u16>,
    /// `portless alias <name> <port>`: a route to a fixed port, not a process.
    alias: Option<(String, u16)>,
}

fn unwrap(argv: &[String]) -> Unwrapped {
    let program = argv
        .first()
        .map(|p| p.rsplit('/').next().unwrap_or(p))
        .unwrap_or("");
    let mut port = None;
    let rest: Vec<String> = match program {
        "portless" => {
            let mut i = 1;
            if argv.get(1).map(String::as_str) == Some("alias") {
                let name = argv.get(2).cloned().unwrap_or_default();
                let p = argv.get(3).and_then(|p| p.parse().ok());
                return Unwrapped {
                    argv: Vec::new(),
                    port: p,
                    alias: p.map(|p| (name, p)),
                };
            }
            let run = argv.get(1).map(String::as_str) == Some("run");
            if run {
                i = 2;
            }
            // Options, then (in named mode) the name.
            while let Some(a) = argv.get(i) {
                if let Some(v) = a.strip_prefix("--app-port=") {
                    port = v.parse().ok();
                    i += 1;
                } else if a == "--app-port" {
                    port = argv.get(i + 1).and_then(|v| v.parse().ok());
                    i += 2;
                } else if a == "--name" {
                    i += 2;
                } else if a.starts_with("--") {
                    i += 1;
                } else {
                    break;
                }
            }
            if !run {
                i += 1; // the name
            }
            argv.get(i..).map(<[String]>::to_vec).unwrap_or_default()
        }
        // Portplane, the app before Treehost, wrote this wrapper into its tasks.
        "portplane" if argv.get(1).map(String::as_str) == Some("port-exec") => {
            let start = if argv.get(2).map(String::as_str) == Some("--") {
                3
            } else {
                2
            };
            argv.get(start..)
                .map(<[String]>::to_vec)
                .unwrap_or_default()
        }
        _ => argv.to_vec(),
    };
    Unwrapped {
        argv: rest,
        port,
        alias: None,
    }
}

fn script_of(argv: &[String], scripts: &BTreeMap<String, String>) -> Option<String> {
    let pm = argv.first()?.rsplit('/').next()?;
    let (name, extra) = match (pm, argv.get(1).map(String::as_str)) {
        ("pnpm" | "npm" | "yarn" | "bun", Some("run")) => (argv.get(2)?, argv.get(3..)),
        ("pnpm" | "yarn", Some(_)) => (argv.get(1)?, argv.get(2..)),
        _ => return None,
    };
    (extra.is_none_or(<[String]>::is_empty) && scripts.contains_key(name.as_str()))
        .then(|| name.clone())
}

fn port_in(s: &str) -> Option<u16> {
    s.rsplit(':')
        .next()?
        .trim_end_matches('/')
        .split('/')
        .next()?
        .parse()
        .ok()
}

/// What an import found.
#[derive(Debug)]
pub struct Import {
    /// The recipe.
    pub recipe: Recipe,
    /// The dekit.yaml it came from.
    pub file: PathBuf,
    /// Tasks left out, with why.
    pub skipped: Vec<String>,
}

/// The recipe dekit's tasks give for a project whose main checkout is
/// `main`, or `None` when no task runs there. Searches `main` and its parents.
pub fn import(main: &Path) -> Option<Import> {
    let mut dir = Some(main);
    while let Some(d) = dir {
        if d.join("dekit.yaml").is_file() {
            let tasks: Vec<Task> = load(d)
                .into_iter()
                .filter(|t| t.dir.as_ref().is_some_and(|x| x.starts_with(main)))
                .collect();
            if !tasks.is_empty() {
                let (mut recipe, skipped) = recipe_of(main, &tasks);
                crate::scan::add_installs(main, &mut recipe);
                return Some(Import {
                    recipe,
                    file: d.join("dekit.yaml"),
                    skipped,
                });
            }
        }
        dir = d.parent();
    }
    None
}

/// Turns tasks into a recipe, and says which tasks it left out.
pub fn recipe_of(main: &Path, tasks: &[Task]) -> (Recipe, Vec<String>) {
    let mut skipped: Vec<String> = Vec::new();
    let names: Vec<String> = tasks
        .iter()
        .map(|t| t.path.rsplit('/').next().unwrap_or(&t.path).to_owned())
        .collect();
    let labels = unique_labels(&names);
    let id_of: BTreeMap<&str, StepId> = tasks
        .iter()
        .zip(&labels)
        .map(|(t, l)| (t.path.as_str(), StepId::new(l.clone())))
        .collect();
    let mut steps: Vec<Step> = Vec::new();
    let mut aliases: Vec<(StepId, u16)> = Vec::new();
    for (t, label) in tasks.iter().zip(&labels) {
        let dir = t.dir.clone().unwrap_or_else(|| main.to_path_buf());
        let folder = dir
            .strip_prefix(main)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        let folder = if folder.is_empty() {
            ".".to_owned()
        } else {
            folder
        };
        let Some(argv) = &t.cmd else { continue };
        let u = unwrap(argv);
        if let Some((_, port)) = u.alias {
            aliases.push((StepId::new(label.clone()), port));
            continue;
        }
        if u.argv.is_empty() {
            continue;
        }
        let scripts = crate::scan::package(&dir, ".")
            .map(|p| p.scripts)
            .unwrap_or_default();
        let command = match script_of(&u.argv, &scripts) {
            Some(name) => Command::Script { name },
            None => Command::Exec {
                argv: u.argv.clone(),
            },
        };
        let kind = if t.job { Kind::Once } else { Kind::Service };
        let ready = match (kind, &t.ready_http, &t.ready_tcp, &t.ready_log) {
            (Kind::Once, _, _, Some(log)) => Ready::Output {
                contains: log.clone(),
            },
            (Kind::Once, ..) => Ready::Finished,
            (_, Some(h), _, _) => {
                let path = h
                    .split("://")
                    .nth(1)
                    .and_then(|r| r.find('/').map(|i| r[i..].to_owned()))
                    .filter(|p| p != "/");
                Ready::Address { path }
            }
            (_, None, Some(_), _) => Ready::Port,
            (_, None, None, Some(log)) => Ready::Output {
                contains: log.clone(),
            },
            _ => Ready::Address { path: None },
        };
        // A port written into the command or the ready check is the service's own.
        let written = u
            .port
            .or_else(|| t.ready_tcp.as_deref().and_then(port_in))
            .or_else(|| {
                t.ready_http
                    .as_deref()
                    .filter(|h| !h.contains("PORT"))
                    .and_then(|h| h.split("://").nth(1))
                    .and_then(|r| r.split('/').next())
                    .and_then(port_in)
            })
            .or_else(|| match &command {
                Command::Exec { argv } => hardcoded_port(&argv.join(" ")).or_else(|| {
                    argv.iter()
                        .find_map(|a| a.strip_prefix("127.0.0.1:").and_then(|p| p.parse().ok()))
                }),
                Command::Script { name } => scripts.get(name).and_then(|s| hardcoded_port(s)),
            });
        let port = match (kind, written) {
            (Kind::Service, Some(p)) => Port::Fixed(p),
            _ => Port::Auto,
        };
        // Alternatives that use the same port as a service already in (a
        // production or test mode of the same app) are left out.
        if let Port::Fixed(p) = port
            && let Some(first) = steps.iter().find(|s| s.port == Port::Fixed(p))
        {
            skipped.push(format!("{label} (port {p}, as {})", first.id));
            continue;
        }
        let is_install = matches!(&command, Command::Exec { argv } if argv.get(1).is_some_and(|a| a == "install" || a == "i"));
        let when = if kind == Kind::Once && is_install {
            let lock =
                crate::scan::package_manager(main).map_or("pnpm-lock.yaml", |pm| pm.lockfile());
            When::FilesChanged {
                files: vec![lock.to_owned()],
            }
        } else {
            When::EveryStart
        };
        let env: BTreeMap<String, Option<String>> = t
            .env
            .iter()
            .filter(|(k, _)| {
                !treehost_core::launch::is_agent_variable(k)
                    && !matches!(k.as_str(), "PORT" | "HOST" | "PORTLESS_URL")
            })
            .map(|(k, v)| (k.clone(), Some(v.clone())))
            .collect();
        steps.push(Step {
            id: StepId::new(label.clone()),
            folder,
            command,
            kind,
            ready,
            needs: t
                .deps
                .iter()
                .filter_map(|d| id_of.get(d.as_str()).cloned())
                .collect(),
            main: false,
            port,
            when,
            env,
        });
    }
    // Needs on alias jobs and on skipped tasks go.
    let ids: Vec<StepId> = steps.iter().map(|s| s.id.clone()).collect();
    for s in &mut steps {
        s.needs.retain(|n| ids.contains(n));
    }
    let _ = aliases;
    let main_id = steps
        .iter()
        .find(|s| {
            s.kind == Kind::Service
                && ["web", "app", "site", "www", "frontend"].contains(&s.id.as_str())
        })
        .or_else(|| steps.iter().find(|s| s.kind == Kind::Service))
        .map(|s| s.id.clone());
    if let Some(m) = main_id
        && let Some(s) = steps.iter_mut().find(|s| s.id == m)
    {
        s.main = true;
    }
    (
        Recipe {
            steps,
            actions: Vec::new(),
        },
        skipped,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use treehost_core::check;

    fn write(root: &Path, path: &str, text: &str) {
        let p = root.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    #[test]
    fn splits_words() {
        assert_eq!(
            split_words(r#"sh -c "exec docker compose -p \"x\" up db""#),
            vec!["sh", "-c", r#"exec docker compose -p "x" up db"#]
        );
        assert_eq!(
            split_words("pnpm  run dev ''"),
            vec!["pnpm", "run", "dev", ""]
        );
    }

    #[test]
    fn unwraps_portless_and_scripts() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let u = unwrap(&s(&[
            "portless",
            "run",
            "--name",
            "shop",
            "--app-port",
            "5173",
            "pnpm",
            "dev",
        ]));
        assert_eq!((u.argv, u.port), (s(&["pnpm", "dev"]), Some(5173)));
        let u = unwrap(&s(&["portless", "api.shop", "pnpm", "run", "dev"]));
        assert_eq!(u.argv, s(&["pnpm", "run", "dev"]));
        let u = unwrap(&s(&["portless", "alias", "legacy", "8090", "--force"]));
        assert_eq!(u.alias, Some(("legacy".into(), 8090)));
        let scripts: BTreeMap<String, String> = [
            ("dev".to_owned(), "vite".to_owned()),
            ("dev:api".to_owned(), "nest".to_owned()),
        ]
        .into();
        assert_eq!(
            script_of(&s(&["pnpm", "dev:api"]), &scripts).as_deref(),
            Some("dev:api")
        );
        assert_eq!(
            script_of(&s(&["npm", "run", "dev"]), &scripts).as_deref(),
            Some("dev")
        );
        assert_eq!(script_of(&s(&["pnpm", "exec", "vite"]), &scripts), None);
        assert_eq!(
            script_of(&s(&["pnpm", "dev", "--port", "3"]), &scripts),
            None
        );
    }

    #[test]
    fn imports_a_shared_dekit_file_with_fragments() {
        let d = tempfile::tempdir().unwrap();
        let repos = d.path().canonicalize().unwrap();
        write(
            &repos,
            "dekit.yaml",
            r#"
defaults:
  env: {SHARED: "1"}
tasks:
  shop/:
  shop/install:
    type: job
    cwd: shop
    cmd: [pnpm, install, --frozen-lockfile]
  shop/db:
    cwd: shop
    cmd: ["sh", "-c", "exec docker compose up db"]
    ready: {tcp: "127.0.0.1:5432"}
  shop/api:
    cwd: shop/apps/api
    cmd: "portless api.shop pnpm run dev"
    deps: [shop/install, shop/db]
    ready: {http: "http://127.0.0.1:${PORT}/health"}
    env: {FEATURE: "on", CLAUDECODE: null, OTHER: !js "1"}
  shop/web:
    cwd: shop/apps/web
    cmd: [portless, run, --name, shop, --app-port, "5173", pnpm, dev]
    deps: [shop/api]
    ready: {log: "ready in"}
  other/web:
    cwd: other
    cmd: [pnpm, dev]
load:
  - {file: "shop/.portplane/*.yaml", at: shop}
"#,
        );
        write(
            &repos,
            "shop/.portplane/tasks.yaml",
            "tasks:\n  docs:\n    cwd: ..\n    cmd: [pnpm, exec, astro, dev, --port, \"4321\"]\n    deps: [install]\n",
        );
        write(
            &repos,
            "shop/apps/api/package.json",
            r#"{"scripts":{"dev":"nest start --watch"}}"#,
        );
        write(
            &repos,
            "shop/apps/web/package.json",
            r#"{"scripts":{"dev":"vite --port 5173"}}"#,
        );
        write(&repos, "shop/pnpm-lock.yaml", "");
        let main = repos.join("shop");
        let found = import(&main).unwrap();
        let (r, file) = (found.recipe, found.file);
        assert_eq!(file, repos.join("dekit.yaml"));
        assert!(found.skipped.is_empty());
        let ids: Vec<&str> = r.steps.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["install", "db", "api", "web", "docs"]);
        let get = |id: &str| r.step(&StepId::new(id)).unwrap();
        assert_eq!(get("install").kind, Kind::Once);
        assert_eq!(
            get("install").when,
            When::FilesChanged {
                files: vec!["pnpm-lock.yaml".into()]
            }
        );
        assert_eq!(get("db").port, Port::Fixed(5432));
        assert_eq!(get("db").ready, Ready::Port);
        assert_eq!(get("api").command, Command::Script { name: "dev".into() });
        assert_eq!(get("api").folder, "apps/api");
        assert_eq!(
            get("api").ready,
            Ready::Address {
                path: Some("/health".into())
            }
        );
        assert_eq!(get("api").port, Port::Auto);
        assert_eq!(
            get("api").needs,
            vec![StepId::new("install"), StepId::new("db")]
        );
        assert_eq!(get("api").env.get("FEATURE"), Some(&Some("on".into())));
        assert!(
            !get("api").env.contains_key("CLAUDECODE") && !get("api").env.contains_key("OTHER")
        );
        assert_eq!(get("web").port, Port::Fixed(5173));
        assert_eq!(
            get("web").ready,
            Ready::Output {
                contains: "ready in".into()
            }
        );
        assert!(get("web").main);
        assert_eq!(get("docs").port, Port::Fixed(4321));
        assert_eq!(get("docs").needs, vec![StepId::new("install")]);
        assert_eq!(check(&r), vec![]);
        // The other project's task is not this project's.
        assert!(import(&repos.join("nothing")).is_none());
    }
}
