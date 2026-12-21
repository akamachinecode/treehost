//! Reads a repository and proposes its first recipe: the install, one service
//! per app with a `dev` script, databases from Compose, and the actions from
//! `package.json` scripts. The user then edits it in the window.

use portplane_core::address::{label, unique_labels};
use portplane_core::launch::PackageManager;
use portplane_core::{Action, Command, Kind, Port, Ready, Recipe, Step, StepId, When};
use serde_json::Value as Json;
use std::collections::BTreeMap;
use std::path::Path;

/// Folder names that usually hold an API, which the web apps wait for.
const API_NAMES: &[&str] = &["api", "server", "backend", "gateway"];
/// Folder names that usually hold the app people open.
const WEB_NAMES: &[&str] = &[
    "web",
    "app",
    "site",
    "www",
    "frontend",
    "client",
    "dashboard",
];
/// Root scripts offered as actions, in this order.
const ACTION_SCRIPTS: &[&str] = &[
    "test",
    "e2e",
    "test:e2e",
    "lint",
    "typecheck",
    "check",
    "build",
];

/// A `package.json` and where it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    /// Its folder relative to the repository, `.` for the root.
    pub folder: String,
    /// Its `name`.
    pub name: Option<String>,
    /// Its scripts.
    pub scripts: BTreeMap<String, String>,
}

/// The package in `folder`, if it has a `package.json`.
pub fn package(root: &Path, folder: &str) -> Option<Package> {
    let text = std::fs::read_to_string(root.join(folder).join("package.json")).ok()?;
    let json: Json = serde_json::from_str(&text).ok()?;
    let scripts = json
        .get("scripts")
        .and_then(Json::as_object)
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                .collect()
        })
        .unwrap_or_default();
    Some(Package {
        folder: folder.to_owned(),
        name: json.get("name").and_then(Json::as_str).map(str::to_owned),
        scripts,
    })
}

/// The project's package manager, from its lockfile.
pub fn package_manager(root: &Path) -> Option<PackageManager> {
    let names: Vec<String> = std::fs::read_dir(root)
        .ok()?
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    PackageManager::from_files(&names)
}

/// The workspace folders of a monorepo, from `pnpm-workspace.yaml` or the
/// `workspaces` field of `package.json`, sorted.
pub fn workspace_folders(root: &Path) -> Vec<String> {
    let mut patterns: Vec<String> = Vec::new();
    if let Ok(text) = std::fs::read_to_string(root.join("pnpm-workspace.yaml"))
        && let Ok(yaml) = serde_yaml_ng::from_str::<serde_yaml_ng::Value>(&text)
        && let Some(list) = yaml.get("packages").and_then(|p| p.as_sequence())
    {
        patterns.extend(list.iter().filter_map(|v| v.as_str().map(str::to_owned)));
    }
    if patterns.is_empty()
        && let Some(json) = std::fs::read_to_string(root.join("package.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<Json>(&t).ok())
    {
        let ws = json.get("workspaces");
        let list = ws
            .and_then(Json::as_array)
            .or_else(|| ws?.get("packages")?.as_array());
        if let Some(list) = list {
            patterns.extend(list.iter().filter_map(|v| v.as_str().map(str::to_owned)));
        }
    }
    let mut out: Vec<String> = Vec::new();
    for p in patterns.iter().filter(|p| !p.starts_with('!')) {
        let segments: Vec<&str> = p
            .trim_end_matches('/')
            .split('/')
            .filter(|s| !s.is_empty() && *s != ".")
            .collect();
        expand(root, "", &segments, &mut out);
    }
    out.sort();
    out.dedup();
    out.retain(|f| root.join(f).join("package.json").is_file());
    out
}

fn expand(root: &Path, prefix: &str, segments: &[&str], out: &mut Vec<String>) {
    let Some((first, rest)) = segments.split_first() else {
        if !prefix.is_empty() {
            out.push(prefix.to_owned());
        }
        return;
    };
    let join = |name: &str| {
        if prefix.is_empty() {
            name.to_owned()
        } else {
            format!("{prefix}/{name}")
        }
    };
    if *first == "**" {
        expand(root, prefix, rest, out);
        for child in children(&root.join(prefix)) {
            expand(root, &join(&child), segments, out);
        }
    } else if first.contains('*') {
        for child in children(&root.join(prefix)) {
            if wildcard(first, &child) {
                expand(root, &join(&child), rest, out);
            }
        }
    } else {
        expand(root, &join(first), rest, out);
    }
}

fn children(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut v: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n != "node_modules" && !n.starts_with('.'))
        .collect();
    v.sort();
    v
}

/// `*` matches any run of characters within one folder name.
fn wildcard(pattern: &str, name: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == name;
    }
    let mut rest = name;
    for (i, part) in parts.iter().enumerate() {
        if i == 0 {
            match rest.strip_prefix(part) {
                Some(r) => rest = r,
                None => return false,
            }
        } else if i == parts.len() - 1 {
            return rest.ends_with(part);
        } else {
            match rest.find(part) {
                Some(at) => rest = &rest[at + part.len()..],
                None => return false,
            }
        }
    }
    true
}

/// The root package and every workspace package.
pub fn packages(root: &Path) -> Vec<Package> {
    let mut list: Vec<Package> = package(root, ".").into_iter().collect();
    list.extend(
        workspace_folders(root)
            .iter()
            .filter_map(|f| package(root, f)),
    );
    list
}

/// Services found in a Compose file that publish a port: `(service, port)`,
/// and the folder of the Compose file.
pub fn compose_services(root: &Path) -> Vec<(String, u16, String)> {
    let candidates = [
        "compose.yaml",
        "compose.yml",
        "docker-compose.yml",
        "docker-compose.yaml",
    ];
    let mut out = Vec::new();
    for folder in [".", "infra", "docker"] {
        for name in candidates {
            let path = root.join(folder).join(name);
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Ok(yaml) = serde_yaml_ng::from_str::<serde_yaml_ng::Value>(&text) else {
                continue;
            };
            let Some(services) = yaml.get("services").and_then(|s| s.as_mapping()) else {
                continue;
            };
            for (k, v) in services {
                let Some(svc) = k.as_str() else { continue };
                let port = v
                    .get("ports")
                    .and_then(|p| p.as_sequence())
                    .and_then(|ports| ports.iter().find_map(host_port));
                if let Some(port) = port {
                    out.push((svc.to_owned(), port, folder.to_owned()));
                }
            }
            if !out.is_empty() {
                return out;
            }
        }
    }
    out
}

/// The host side of a Compose port: `"5432:5432"`, `"127.0.0.1:5432:5432"`,
/// `{published: 5432}`.
fn host_port(v: &serde_yaml_ng::Value) -> Option<u16> {
    if let Some(n) = v.get("published") {
        return n
            .as_u64()
            .map(|n| n as u16)
            .or_else(|| n.as_str()?.parse().ok());
    }
    let s = match v {
        serde_yaml_ng::Value::String(s) => s.clone(),
        serde_yaml_ng::Value::Number(n) => n.to_string(),
        _ => return None,
    };
    let parts: Vec<&str> = s.split(':').collect();
    let host = match parts.len() {
        1 => parts[0],
        2 => parts[0],
        _ => parts[parts.len() - 2],
    };
    host.split('/').next()?.parse().ok()
}

/// The first recipe for a repository. It may be empty, for a project that is
/// not JavaScript: the user then adds steps with "Other…".
pub fn propose(root: &Path) -> Recipe {
    let pm = package_manager(root);
    let all = packages(root);
    let workspace: Vec<&Package> = all.iter().filter(|p| p.folder != ".").collect();
    let apps: Vec<&Package> = if workspace.is_empty() {
        all.iter()
            .filter(|p| p.scripts.contains_key("dev"))
            .collect()
    } else {
        workspace
            .iter()
            .copied()
            .filter(|p| p.scripts.contains_key("dev"))
            .collect()
    };
    let compose = compose_services(root);

    // Names: install, then compose services, then apps, then actions, all unique.
    let app_names: Vec<String> = apps
        .iter()
        .map(|p| {
            if p.folder == "." {
                "web".to_owned()
            } else {
                p.folder.rsplit('/').next().unwrap_or(&p.folder).to_owned()
            }
        })
        .collect();
    let mut wanted: Vec<String> = Vec::new();
    if pm.is_some() {
        wanted.push("install".into());
    }
    wanted.extend(compose.iter().map(|(s, _, _)| s.clone()));
    wanted.extend(app_names.iter().cloned());
    let names = unique_labels(&wanted);
    let mut names = names.into_iter();

    let mut steps: Vec<Step> = Vec::new();
    let install = pm.map(|pm| {
        let id = StepId::new(names.next().unwrap_or_else(|| "install".into()));
        steps.push(Step {
            id: id.clone(),
            folder: ".".into(),
            command: Command::Exec {
                argv: vec![pm.program().into(), "install".into()],
            },
            kind: Kind::Once,
            ready: Ready::Finished,
            needs: vec![],
            main: false,
            port: Port::Auto,
            when: When::FilesChanged {
                files: vec![pm.lockfile().into()],
            },
            env: BTreeMap::new(),
        });
        id
    });
    let mut compose_ids = Vec::new();
    for (svc, port, folder) in &compose {
        let id = StepId::new(names.next().unwrap_or_else(|| label(svc)));
        compose_ids.push(id.clone());
        steps.push(Step {
            id,
            folder: folder.clone(),
            command: Command::Exec {
                argv: vec!["docker".into(), "compose".into(), "up".into(), svc.clone()],
            },
            kind: Kind::Service,
            ready: Ready::Port,
            needs: vec![],
            main: false,
            port: Port::Fixed(*port),
            when: When::EveryStart,
            env: BTreeMap::new(),
        });
    }
    let is_api = |name: &str| {
        API_NAMES
            .iter()
            .any(|a| name == *a || name.ends_with(&format!("-{a}")))
    };
    let app_ids: Vec<StepId> = apps
        .iter()
        .map(|_| StepId::new(names.next().unwrap_or_default()))
        .collect();
    let api_ids: Vec<StepId> = app_ids
        .iter()
        .filter(|id| is_api(id.as_str()))
        .cloned()
        .collect();
    for (pkg, id) in apps.iter().zip(&app_ids) {
        let mut needs: Vec<StepId> = install.iter().cloned().collect();
        if api_ids.contains(id) || api_ids.is_empty() {
            needs.extend(compose_ids.iter().cloned());
        } else {
            needs.extend(api_ids.iter().cloned());
        }
        steps.push(Step {
            id: id.clone(),
            folder: pkg.folder.clone(),
            command: Command::Script { name: "dev".into() },
            kind: Kind::Service,
            ready: Ready::Address { path: None },
            needs,
            main: false,
            port: Port::Auto,
            when: When::EveryStart,
            env: BTreeMap::new(),
        });
    }
    let main = app_ids
        .iter()
        .find(|id| WEB_NAMES.contains(&id.as_str()))
        .or_else(|| app_ids.iter().find(|id| !api_ids.contains(id)))
        .or_else(|| app_ids.first())
        .cloned();
    if let Some(main) = &main
        && let Some(s) = steps.iter_mut().find(|s| &s.id == main)
    {
        s.main = true;
    }

    // Actions from the root's scripts, else from the main app's.
    let root_pkg = all.iter().find(|p| p.folder == ".");
    let main_pkg = main
        .as_ref()
        .and_then(|m| app_ids.iter().position(|id| id == m))
        .map(|i| apps[i]);
    let source = root_pkg
        .filter(|p| ACTION_SCRIPTS.iter().any(|s| p.scripts.contains_key(*s)))
        .or(main_pkg);
    let mut actions = Vec::new();
    if let Some(src) = source {
        let taken: Vec<String> = steps.iter().map(|s| s.id.as_str().to_owned()).collect();
        for script in ACTION_SCRIPTS
            .iter()
            .filter(|s| src.scripts.contains_key(**s))
        {
            let mut id = label(script);
            if taken.contains(&id) || actions.iter().any(|a: &Action| a.id.as_str() == id) {
                id = format!("{id}-run");
            }
            let e2e = script.contains("e2e") || src.scripts[*script].contains("playwright");
            actions.push(Action {
                id: StepId::new(id),
                folder: src.folder.clone(),
                command: Command::Script {
                    name: (*script).to_owned(),
                },
                needs: if e2e {
                    main.iter().cloned().collect()
                } else {
                    vec![]
                },
            });
        }
    }
    let mut recipe = Recipe { steps, actions };
    add_installs(root, &mut recipe);
    recipe
}

/// Makes sure every step that runs through a package manager has an install
/// before it: one once-step per folder with a lockfile (the field notes'
/// rule, which also stops installs racing each other). Steps already
/// waiting for an install are left as they are.
pub fn add_installs(root: &Path, recipe: &mut Recipe) {
    let is_install = |s: &Step| matches!(&s.command, Command::Exec { argv } if argv.get(1).is_some_and(|a| a == "install" || a == "i"));
    let mut added: Vec<(String, StepId)> = recipe
        .steps
        .iter()
        .filter(|s| s.kind == Kind::Once && is_install(s))
        .map(|s| (s.folder.clone(), s.id.clone()))
        .collect();
    let mut new_steps: Vec<Step> = Vec::new();
    let taken: Vec<String> = recipe
        .steps
        .iter()
        .map(|s| s.id.as_str().to_owned())
        .chain(recipe.actions.iter().map(|a| a.id.as_str().to_owned()))
        .collect();
    let mut needs_of: Vec<(usize, StepId)> = Vec::new();
    for (i, s) in recipe.steps.iter().enumerate() {
        if s.kind == Kind::Once && is_install(s) {
            continue;
        }
        let uses_pm = match &s.command {
            Command::Script { .. } => true,
            Command::Exec { argv } => argv.first().is_some_and(|p| {
                matches!(
                    p.rsplit('/').next(),
                    Some("pnpm" | "npm" | "yarn" | "bun" | "npx")
                )
            }),
        };
        if !uses_pm {
            continue;
        }
        // The nearest folder, from the step's up to the root, with a lockfile.
        let mut folder = Path::new(&s.folder).to_path_buf();
        let found = loop {
            if let Some(pm) = package_manager(&root.join(&folder)) {
                break Some((folder.to_string_lossy().replace('\\', "/"), pm));
            }
            if !folder.pop() || folder.as_os_str().is_empty() {
                break package_manager(root).map(|pm| (".".to_owned(), pm));
            }
        };
        let Some((dir, pm)) = found else { continue };
        let dir = if dir.is_empty() { ".".to_owned() } else { dir };
        let id = match added.iter().find(|(f, _)| *f == dir) {
            Some((_, id)) => id.clone(),
            None => {
                let base = if dir == "." {
                    "install".to_owned()
                } else {
                    format!("install-{}", label(dir.rsplit('/').next().unwrap_or(&dir)))
                };
                let mut name = base.clone();
                let mut n = 2;
                while taken.contains(&name) || added.iter().any(|(_, i)| i.as_str() == name) {
                    name = format!("{base}-{n}");
                    n += 1;
                }
                let id = StepId::new(name);
                new_steps.push(Step {
                    id: id.clone(),
                    folder: dir.clone(),
                    command: Command::Exec {
                        argv: vec![pm.program().into(), "install".into()],
                    },
                    kind: Kind::Once,
                    ready: Ready::Finished,
                    needs: vec![],
                    main: false,
                    port: Port::Auto,
                    when: When::FilesChanged {
                        files: vec![pm.lockfile().into()],
                    },
                    env: BTreeMap::new(),
                });
                added.push((dir.clone(), id.clone()));
                id
            }
        };
        needs_of.push((i, id));
    }
    for (i, id) in needs_of {
        let s = &mut recipe.steps[i];
        let already = s.needs.iter().any(|n| added.iter().any(|(_, a)| a == n));
        if !already && !s.needs.contains(&id) {
            s.needs.insert(0, id);
        }
    }
    if !new_steps.is_empty() {
        new_steps.append(&mut recipe.steps);
        recipe.steps = new_steps;
    }
}

/// Folders a step can run in: the root, every package, and folders holding a
/// Compose file. For the recipe page's folder picker.
pub fn folders(root: &Path) -> Vec<String> {
    let mut v = vec![".".to_owned()];
    v.extend(workspace_folders(root));
    for (_, _, f) in compose_services(root) {
        if !v.contains(&f) {
            v.push(f);
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use portplane_core::{check, order::columns};

    fn write(root: &Path, path: &str, text: &str) {
        let p = root.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn monorepo() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        write(
            r,
            "package.json",
            r#"{"name":"shop","scripts":{"test":"turbo test","build":"turbo build","e2e":"playwright test"}}"#,
        );
        write(r, "pnpm-lock.yaml", "");
        write(
            r,
            "pnpm-workspace.yaml",
            "packages:\n  - 'apps/*'\n  - packages/*\n",
        );
        write(
            r,
            "apps/web/package.json",
            r#"{"name":"@shop/web","scripts":{"dev":"next dev","build":"next build"}}"#,
        );
        write(
            r,
            "apps/api/package.json",
            r#"{"name":"@shop/api","scripts":{"dev":"nest start --watch"}}"#,
        );
        write(
            r,
            "apps/admin/package.json",
            r#"{"name":"@shop/admin","scripts":{"dev":"vite"}}"#,
        );
        write(
            r,
            "packages/ui/package.json",
            r#"{"name":"@shop/ui","scripts":{"build":"tsc"}}"#,
        );
        write(
            r,
            "infra/compose.yaml",
            "services:\n  db:\n    image: postgres\n    ports: ['5432:5432']\n  cache:\n    image: redis\n",
        );
        d
    }

    #[test]
    fn workspaces_expand() {
        let d = monorepo();
        assert_eq!(
            workspace_folders(d.path()),
            vec!["apps/admin", "apps/api", "apps/web", "packages/ui"]
        );
        assert!(wildcard("*-app", "web-app"));
        assert!(!wildcard("*-app", "web"));
    }

    #[test]
    fn proposes_a_working_recipe_for_a_monorepo() {
        let d = monorepo();
        let r = propose(d.path());
        assert_eq!(check(&r), vec![]);
        let cols: Vec<Vec<String>> = columns(&r)
            .unwrap()
            .iter()
            .map(|c| c.iter().map(|s| s.as_str().to_owned()).collect())
            .collect();
        assert_eq!(
            cols,
            vec![vec!["install", "db"], vec!["api"], vec!["admin", "web"]]
        );
        assert_eq!(r.main_step().unwrap().id.as_str(), "web");
        assert_eq!(r.step(&"db".into()).unwrap().port, Port::Fixed(5432));
        assert_eq!(r.step(&"db".into()).unwrap().folder, "infra");
        let actions: Vec<&str> = r.actions.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(actions, vec!["test", "e2e", "build"]);
        assert_eq!(
            r.action(&"e2e".into()).unwrap().needs,
            vec![StepId::new("web")]
        );
    }

    #[test]
    fn a_single_app_is_the_web_step() {
        let d = tempfile::tempdir().unwrap();
        write(
            d.path(),
            "package.json",
            r#"{"scripts":{"dev":"vite","test":"vitest run"}}"#,
        );
        write(d.path(), "package-lock.json", "{}");
        let r = propose(d.path());
        assert_eq!(check(&r), vec![]);
        let ids: Vec<&str> = r.steps.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, vec!["install", "web"]);
        assert!(r.steps[1].main);
        assert_eq!(r.actions.len(), 1);
    }

    #[test]
    fn installs_come_before_what_uses_them() {
        let d = tempfile::tempdir().unwrap();
        write(
            d.path(),
            "web/package.json",
            r#"{"scripts":{"dev":"vite"}}"#,
        );
        write(d.path(), "web/pnpm-lock.yaml", "");
        let mut r: Recipe = serde_json::from_str(r#"{"steps":[
            {"id":"web","folder":"web","command":{"type":"script","name":"dev"},"kind":"service","ready":{"type":"address"}},
            {"id":"db","command":{"type":"exec","argv":["docker","compose","up"]},"kind":"service","ready":{"type":"port"}}]}"#).unwrap();
        add_installs(d.path(), &mut r);
        let ids: Vec<&str> = r.steps.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["install-web", "web", "db"]);
        assert_eq!(r.steps[0].folder, "web");
        assert_eq!(r.steps[1].needs, vec![StepId::new("install-web")]);
        assert!(r.steps[2].needs.is_empty());
        // Twice changes nothing.
        let before = r.clone();
        add_installs(d.path(), &mut r);
        assert_eq!(r, before);
        assert_eq!(check(&r), vec![]);
    }

    #[test]
    fn a_project_without_javascript_gets_an_empty_recipe() {
        let d = tempfile::tempdir().unwrap();
        write(d.path(), "Cargo.toml", "[package]");
        assert_eq!(propose(d.path()), Recipe::default());
    }

    #[test]
    fn compose_ports() {
        let y = |s: &str| serde_yaml_ng::from_str::<serde_yaml_ng::Value>(s).unwrap();
        assert_eq!(host_port(&y("'5432:5432'")), Some(5432));
        assert_eq!(host_port(&y("'127.0.0.1:6000:5432'")), Some(6000));
        assert_eq!(host_port(&y("'8080'")), Some(8080));
        assert_eq!(host_port(&y("{published: 9000, target: 80}")), Some(9000));
    }
}
