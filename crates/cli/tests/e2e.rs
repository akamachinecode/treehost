//! End to end: the real binary, a real git repository with a worktree, and
//! small Node servers. Checks the promises of ADR-0033 stage 2: steps start in
//! order and only when what they need is ready, failures block their
//! dependents, actions report results, new worktrees appear on their own, and
//! apps survive the service and are adopted again.

#![cfg(unix)]

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

struct Service {
    child: Child,
    home: PathBuf,
    port: u16,
    token: String,
}

impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args([
            "-c",
            "user.email=t@example.com",
            "-c",
            "user.name=t",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn start_service(home: &Path, port: u16) -> Service {
    let child = Command::new(env!("CARGO_BIN_EXE_portplane"))
        .args(["service", "--port", &port.to_string()])
        .env("PORTPLANE_HOME", home)
        .env("PORTPLANE_LOGIN_SHELL", "0")
        .env("RUST_LOG", "info")
        .stderr(
            std::fs::File::create(home.join(format!("service-{port}-{}.log", std::process::id())))
                .unwrap(),
        )
        .spawn()
        .unwrap();
    let mut svc = Service {
        child,
        home: home.to_path_buf(),
        port,
        token: String::new(),
    };
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Ok(token) = std::fs::read_to_string(home.join("token")) {
            svc.token = token.trim().to_owned();
            if svc.try_get("/api/info").is_some() {
                return svc;
            }
        }
        assert!(Instant::now() < deadline, "service did not start");
        std::thread::sleep(Duration::from_millis(100));
    }
}

impl Service {
    fn agent() -> ureq::Agent {
        ureq::Agent::config_builder()
            .http_status_as_error(false)
            .build()
            .into()
    }

    fn try_get(&self, path: &str) -> Option<Value> {
        let mut r = Self::agent()
            .get(&format!("http://127.0.0.1:{}{path}", self.port))
            .header("X-Portplane-Token", &self.token)
            .call()
            .ok()?;
        if r.status() != 200 {
            return None;
        }
        r.body_mut().read_json().ok()
    }

    fn get(&self, path: &str) -> Value {
        self.try_get(path)
            .unwrap_or_else(|| panic!("GET {path} failed"))
    }

    fn send(&self, method: &str, path: &str, body: Value) -> (u16, Value) {
        let url = format!("http://127.0.0.1:{}{path}", self.port);
        let a = Self::agent();
        let req = if method == "PUT" {
            a.put(&url)
        } else {
            a.post(&url)
        };
        let mut r = req
            .header("X-Portplane-Token", &self.token)
            .header("X-Portplane-Client", "e2e")
            .send_json(body)
            .unwrap();
        let status = r.status().as_u16();
        let text = r.body_mut().read_to_string().unwrap_or_default();
        (status, serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    fn wait<T>(&self, what: &str, secs: u64, mut f: impl FnMut(&Value) -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(secs);
        loop {
            let state = self.get("/api/state");
            if let Some(v) = f(&state) {
                return v;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {what}: {state:#}"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

fn worktree<'a>(state: &'a Value, label: &str) -> Option<&'a Value> {
    state["projects"][0]["worktrees"]
        .as_array()?
        .iter()
        .find(|w| w["label"] == label)
}

fn http_get(url: &str) -> Option<String> {
    let mut r = ureq::get(url).call().ok()?;
    r.body_mut().read_to_string().ok()
}

/// A Node server on $PORT that answers with `text` and, after `delay` ms, starts listening.
fn server(text: &str, delay: u64) -> Vec<String> {
    let js = format!(
        "setTimeout(() => require('http').createServer((q, s) => s.end({text:?} + ' ' + (process.env.API_URL || '') + ' ' + (process.env.API_PORT || ''))).listen(process.env.PORT, '127.0.0.1'), {delay})"
    );
    vec!["node".into(), "-e".into(), js]
}

#[test]
fn stage_two_end_to_end() {
    if Command::new("node").arg("--version").output().is_err() {
        eprintln!("node is missing; skipped");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let home = root.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let repo = root.join("projects/shop");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    std::fs::write(repo.join("README.md"), "shop").unwrap();
    std::fs::write(repo.join("lock.txt"), "v1").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "first"]);
    std::fs::write(
        home.join("settings.json"),
        json!({ "folders": [root.join("projects")], "proxy": false }).to_string(),
    )
    .unwrap();

    let port = free_port();
    let svc = start_service(&home, port);
    let project = svc.wait("the project", 15, |s| {
        s["projects"][0]["id"].as_str().map(str::to_owned)
    });

    // A recipe: install (once, on lockfile change), a slow api, a web that needs both, and a broken step.
    let recipe = json!({
        "steps": [
            { "id": "install", "command": { "type": "exec", "argv": ["node", "-e", "setTimeout(() => console.log('installed'), 300)"] },
              "kind": "once", "ready": { "type": "finished" }, "when": { "type": "files_changed", "files": ["lock.txt"] } },
            { "id": "api", "command": { "type": "exec", "argv": server("api", 800) }, "kind": "service",
              "ready": { "type": "address", "path": "/health" }, "needs": ["install"] },
            { "id": "web", "command": { "type": "exec", "argv": server("web", 0) }, "kind": "service",
              "ready": { "type": "address" }, "needs": ["install", "api"], "main": true },
            { "id": "broken", "command": { "type": "exec", "argv": ["node", "-e", "console.error('boom: no database'); process.exit(3)"] },
              "kind": "service", "ready": { "type": "port" } },
            { "id": "after-broken", "command": { "type": "exec", "argv": server("x", 0) }, "kind": "service",
              "ready": { "type": "port" }, "needs": ["broken"] }
        ],
        "actions": [
            { "id": "test", "command": { "type": "exec", "argv": ["node", "-e", "console.log('      Tests  3 passed (3)')"] } },
            { "id": "e2e", "command": { "type": "exec", "argv": ["node", "-e", "fetch(process.env.WEB_URL).then(r => r.text()).then(t => { console.log(t); process.exit(t.startsWith('web') ? 0 : 1) })"] }, "needs": ["web"] }
        ]
    });
    let (status, out) = svc.send(
        "PUT",
        &format!("/api/projects/{project}/recipe"),
        json!({ "recipe": recipe, "dry_run": true }),
    );
    assert_eq!(status, 200, "{out}");
    assert_eq!(out["saved"], false);
    assert_eq!(
        out["columns"],
        json!([["install", "broken"], ["api", "after-broken"], ["web"]])
    );
    let (status, out) = svc.send(
        "PUT",
        &format!("/api/projects/{project}/recipe"),
        json!({ "recipe": recipe }),
    );
    assert_eq!((status, &out["saved"]), (200, &json!(true)), "{out}");

    // A recipe with a loop is refused.
    let mut bad = recipe.clone();
    bad["steps"][1]["needs"] = json!(["web"]);
    let (status, out) = svc.send(
        "PUT",
        &format!("/api/projects/{project}/recipe"),
        json!({ "recipe": bad }),
    );
    assert_eq!(status, 422);
    assert_eq!(out["problems"][0]["code"], "loop");

    // Preview: install, then api (slow), then web; the answer comes when web is ready.
    let started = Instant::now();
    let (status, out) = svc.send(
        "POST",
        &format!("/api/projects/{project}/worktrees/main/preview"),
        json!({ "wait": true }),
    );
    assert_eq!(status, 200, "{out}");
    assert_eq!(out["state"], "ready", "{out}");
    assert!(
        started.elapsed() >= Duration::from_millis(1000),
        "web started before api was ready"
    );
    let url = out["url"].as_str().unwrap().to_owned();
    let body = http_get(&url).unwrap();
    assert!(
        body.starts_with("web http://127.0.0.1:"),
        "web got the api's address: {body}"
    );
    let state = svc.get("/api/state");
    let main = worktree(&state, "main").unwrap();
    assert_eq!(main["instances"]["install"]["state"], "done");
    assert_eq!(main["instances"]["api"]["state"], "ready");
    assert_eq!(main["summary"], "running");
    let api_port = main["instances"]["api"]["port"].as_u64().unwrap();
    assert!(
        body.trim_end().ends_with(&api_port.to_string()),
        "web got API_PORT: {body}"
    );

    // A failure blocks what waits for it, and shows its last lines.
    svc.send(
        "POST",
        &format!("/api/projects/{project}/worktrees/main/start"),
        json!({ "steps": ["after-broken"] }),
    );
    let st = svc.wait("broken to fail", 10, |s| {
        let w = worktree(s, "main")?;
        (w["instances"]["after-broken"]["state"] == "blocked").then(|| w.clone())
    });
    assert_eq!(st["instances"]["broken"]["state"], "failed");
    assert_eq!(st["instances"]["broken"]["reason"]["code"], 3);
    assert_eq!(st["instances"]["after-broken"]["by"], "broken");
    assert!(
        st["instances"]["broken"]["excerpt"]
            .to_string()
            .contains("boom: no database")
    );
    assert_eq!(st["summary"], "failed");

    // Actions report their result; e2e runs against the web's address.
    let (_, run) = svc.send(
        "POST",
        &format!("/api/projects/{project}/worktrees/main/actions/test"),
        json!({ "wait": true }),
    );
    assert_eq!(run["status"], "passed", "{run}");
    assert_eq!(run["summary"], "3 passed (3)");
    let (_, run) = svc.send(
        "POST",
        &format!("/api/projects/{project}/worktrees/main/actions/e2e"),
        json!({ "wait": true }),
    );
    assert_eq!(run["status"], "passed", "{run}");

    // A new worktree appears on its own, with its own address.
    let wt = root.join("wt/shop-feat");
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "feat/login",
            wt.to_str().unwrap(),
        ],
    );
    svc.wait("the new worktree", 10, |s| {
        worktree(s, "feat-login").map(|_| ())
    });
    let (_, out) = svc.send(
        "POST",
        &format!("/api/projects/{project}/worktrees/feat-login/preview"),
        json!({ "wait": true }),
    );
    assert_eq!(out["state"], "ready", "{out}");
    let feat_url = out["url"].as_str().unwrap().to_owned();
    assert_ne!(feat_url, url);

    // The service dies; the apps do not, and the next service adopts them.
    let web_pid = worktree(&svc.get("/api/state"), "main").unwrap()["instances"]["web"]["pid"]
        .as_u64()
        .unwrap();
    let mut svc = svc;
    unsafe_kill9(svc.child.id());
    let _ = svc.child.wait();
    std::thread::sleep(Duration::from_millis(300));
    assert!(http_get(&url).is_some(), "web died with the service");
    let svc2 = start_service(&home, port);
    let adopted = svc2.wait("adoption", 15, |s| {
        let w = worktree(s, "main")?;
        (w["instances"]["web"]["state"] == "ready").then(|| w["instances"]["web"]["pid"].as_u64())
    });
    assert_eq!(adopted, Some(web_pid));
    std::mem::forget(svc); // already dead

    // Stopping a worktree stops everything in it, web before api.
    svc2.send(
        "POST",
        &format!("/api/projects/{project}/worktrees/main/stop"),
        json!({}),
    );
    svc2.wait("the stop", 15, |s| {
        let w = worktree(s, "main")?;
        (w["summary"] == "off").then_some(())
    });
    std::thread::sleep(Duration::from_millis(200));
    assert!(http_get(&url).is_none(), "web still answers after stop");

    // Removing the worktree stops its apps.
    git(
        &repo,
        &["worktree", "remove", "--force", wt.to_str().unwrap()],
    );
    svc2.wait("the worktree to go", 10, |s| {
        worktree(s, "feat-login").is_none().then_some(())
    });
    std::thread::sleep(Duration::from_millis(500));
    assert!(
        http_get(&feat_url).is_none(),
        "the removed worktree's web still answers"
    );

    // Install does not run again when its lockfile did not change, and does when it did.
    let main_key = worktree(&svc2.get("/api/state"), "main").unwrap()["key"]
        .as_str()
        .unwrap()
        .to_owned();
    let install_log = svc2
        .home
        .join("logs")
        .join(&project)
        .join(&main_key)
        .join("install.log");
    let before = std::fs::metadata(&install_log).unwrap().modified().unwrap();
    svc2.send(
        "POST",
        &format!("/api/projects/{project}/worktrees/main/start"),
        json!({}),
    );
    svc2.wait("web again", 15, |s| {
        (worktree(s, "main")?["instances"]["web"]["state"] == "ready").then_some(())
    });
    assert_eq!(
        std::fs::metadata(&install_log).unwrap().modified().unwrap(),
        before,
        "install ran again"
    );
    svc2.send(
        "POST",
        &format!("/api/projects/{project}/worktrees/main/stop"),
        json!({}),
    );
    svc2.wait("a stop", 15, |s| {
        (worktree(s, "main")?["summary"] == "off").then_some(())
    });
    std::fs::write(repo.join("lock.txt"), "v2").unwrap();
    std::thread::sleep(Duration::from_millis(20));
    svc2.send(
        "POST",
        &format!("/api/projects/{project}/worktrees/main/start"),
        json!({}),
    );
    svc2.wait("web again", 15, |s| {
        (worktree(s, "main")?["instances"]["web"]["state"] == "ready").then_some(())
    });
    assert_ne!(
        std::fs::metadata(&install_log).unwrap().modified().unwrap(),
        before,
        "install did not run after the lockfile changed"
    );
    let activity = svc2.get("/api/activity");
    assert!(
        activity
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["who"] == "e2e")
    );
    svc2.send(
        "POST",
        &format!("/api/projects/{project}/worktrees/main/stop"),
        json!({}),
    );
    svc2.wait("the final stop", 15, |s| {
        (worktree(s, "main")?["summary"] == "off").then_some(())
    });
}

fn unsafe_kill9(pid: u32) {
    Command::new("kill")
        .args(["-9", &pid.to_string()])
        .status()
        .unwrap();
}
