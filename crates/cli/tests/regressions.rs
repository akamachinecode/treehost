//! Regressions found by an independent review of the code: each test
//! names the bug it keeps away.

#![cfg(unix)]

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

struct Service {
    child: Child,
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
    assert!(out.status.success(), "git {args:?}");
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into()
}

impl Service {
    fn start(home: &Path) -> Service {
        let port = free_port();
        let child = Command::new(env!("CARGO_BIN_EXE_treehost"))
            .args(["service", "--port", &port.to_string()])
            .env("TREEHOST_HOME", home)
            .env("TREEHOST_LOGIN_SHELL", "0")
            .stderr(std::fs::File::create(home.join("service.log")).unwrap())
            .spawn()
            .unwrap();
        let mut s = Service {
            child,
            port,
            token: String::new(),
        };
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if let Ok(t) = std::fs::read_to_string(home.join("token")) {
                s.token = t.trim().to_owned();
                if s.state().is_some() {
                    return s;
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("service did not start");
    }

    fn state(&self) -> Option<Value> {
        let mut r = agent()
            .get(&format!("http://127.0.0.1:{}/api/state", self.port))
            .header("X-Treehost-Token", &self.token)
            .call()
            .ok()?;
        r.body_mut().read_json().ok()
    }

    /// Asks for the state unless it is the one with this tag: the status, and
    /// the tag of what there is now.
    fn state_since(&self, tag: &str) -> (u16, String) {
        let r = agent()
            .get(&format!("http://127.0.0.1:{}/api/state", self.port))
            .header("X-Treehost-Token", &self.token)
            .header("If-None-Match", tag)
            .call()
            .unwrap();
        let tag = r.headers()["etag"].to_str().unwrap().to_owned();
        (r.status().as_u16(), tag)
    }

    fn send(&self, method: &str, path: &str, body: Value) -> (u16, Value) {
        let url = format!("http://127.0.0.1:{}{path}", self.port);
        let req = if method == "PUT" {
            agent().put(&url)
        } else {
            agent().post(&url)
        };
        let mut r = req
            .header("X-Treehost-Token", &self.token)
            .send_json(body)
            .unwrap();
        let status = r.status().as_u16();
        let text = r.body_mut().read_to_string().unwrap_or_default();
        (status, serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    fn wait(&self, what: &str, secs: u64, mut f: impl FnMut(&Value) -> bool) -> Value {
        let deadline = Instant::now() + Duration::from_secs(secs);
        loop {
            if let Some(s) = self.state()
                && f(&s)
            {
                return s;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {what}: {:#}",
                self.state().unwrap_or_default()
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

fn wt<'a>(s: &'a Value, label: &str) -> &'a Value {
    s["projects"][0]["worktrees"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["label"] == label)
        .unwrap_or(&Value::Null)
}

fn inst<'a>(s: &'a Value, label: &str, step: &str) -> &'a Value {
    &wt(s, label)["instances"][step]
}

/// A Node server on `$PORT` (or `port`) that takes `exit_ms` to exit after SIGTERM.
fn server(port: Option<u16>, exit_ms: u64) -> Vec<String> {
    let listen = port.map_or("process.env.PORT".to_owned(), |p| p.to_string());
    let js = format!(
        "const s=require('http').createServer((q,r)=>r.end('ok')).listen({listen},'127.0.0.1');process.on('SIGTERM',()=>setTimeout(()=>process.exit(0),{exit_ms}))"
    );
    vec!["node".into(), "-e".into(), js]
}

fn port_answers(port: u64) -> bool {
    std::net::TcpStream::connect(("127.0.0.1", port as u16)).is_ok()
}

/// A home whose settings name a folder with one repository, `shop`.
fn shop(root: &Path) -> (PathBuf, PathBuf) {
    let home = root.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let repo = root.join("projects/shop");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    std::fs::write(repo.join("README.md"), "x").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "x"]);
    std::fs::write(
        home.join("settings.json"),
        json!({ "folders": [root.join("projects")], "proxy": false, "ready_timeout_seconds": 3 })
            .to_string(),
    )
    .unwrap();
    (home, repo)
}

/// The service reads little while nothing moves, and that must not make it
/// slow to see a new worktree or another branch.
#[test]
fn quiet_until_something_moves() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (home, repo) = shop(&root);
    let svc = Service::start(&home);
    svc.wait("the facts of git", 15, |s| {
        wt(s, "main")["work"]["commit"].is_string()
    });
    // Past the time it keeps looking after a change.
    std::thread::sleep(Duration::from_secs(12));
    let (status, tag) = svc.state_since("");
    assert_eq!(status, 200);
    assert_eq!(svc.state_since(&tag), (304, tag.clone()));

    let path = root.join("elsewhere");
    git(
        &repo,
        &["worktree", "add", "-q", "-b", "one", path.to_str().unwrap()],
    );
    svc.wait("the new worktree", 6, |s| wt(s, "one")["key"].is_string());
    let (status, tag) = svc.state_since(&tag);
    assert_eq!(status, 200);

    std::thread::sleep(Duration::from_secs(12));
    git(&path, &["switch", "-q", "-c", "two"]);
    svc.wait("its other branch", 6, |s| wt(s, "two")["key"].is_string());
    assert_eq!(svc.state_since(&tag).0, 200);

    std::thread::sleep(Duration::from_secs(12));
    std::fs::remove_dir_all(&path).unwrap();
    svc.wait("the worktree to go", 6, |s| wt(s, "two").is_null());
}

#[test]
fn review_regressions() {
    if Command::new("node").arg("--version").output().is_err() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (home, repo) = shop(&root);
    let svc = Service::start(&home);
    let project = svc.wait("the project", 15, |s| s["projects"][0]["id"].is_string())["projects"]
        [0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let fixed = free_port();
    let recipe = json!({
        "steps": [
            { "id": "web", "command": { "type": "exec", "argv": server(None, 150) }, "kind": "service", "ready": { "type": "address" }, "main": true },
            { "id": "mute", "command": { "type": "exec", "argv": server(None, 0) }, "kind": "service", "ready": { "type": "output", "contains": "never printed" } },
            { "id": "pinned", "command": { "type": "exec", "argv": server(Some(fixed), 0) }, "kind": "service", "ready": { "type": "address" }, "port": { "fixed": fixed } }
        ],
        "actions": [
            { "id": "check", "command": { "type": "exec", "argv": ["node", "-e", "setTimeout(()=>{},2000)"] }, "needs": ["web"] }
        ]
    });
    let (status, out) = svc.send(
        "PUT",
        &format!("/api/projects/{project}/recipe"),
        json!({ "recipe": recipe }),
    );
    assert_eq!(status, 200, "{out}");
    let base = format!("/api/projects/{project}/worktrees");

    // 1. A ready check that times out kills its process: no copy is left listening.
    svc.send(
        "POST",
        &format!("{base}/main/start"),
        json!({ "steps": ["mute"] }),
    );
    let s = svc.wait("mute to start", 10, |s| {
        inst(s, "main", "mute")["port"].is_u64()
    });
    let mute_port = inst(&s, "main", "mute")["port"].as_u64().unwrap();
    svc.wait("mute to time out", 15, |s| {
        inst(s, "main", "mute")["state"] == "failed"
    });
    std::thread::sleep(Duration::from_millis(500));
    assert!(
        !port_answers(mute_port),
        "the timed-out server still listens"
    );

    // 2. Restarting several times in a row always ends running.
    svc.send("POST", &format!("{base}/main/start"), json!({}));
    svc.wait("web", 15, |s| inst(s, "main", "web")["state"] == "ready");
    for _ in 0..4 {
        let (status, _) = svc.send("POST", &format!("{base}/main/restart"), json!({}));
        assert_eq!(status, 202);
        std::thread::sleep(Duration::from_millis(60));
    }
    svc.wait("web after restarts", 15, |s| {
        inst(s, "main", "web")["state"] == "ready"
    });
    std::thread::sleep(Duration::from_secs(6)); // longer than the stop grace
    assert_eq!(
        inst(&svc.state().unwrap(), "main", "web")["state"],
        "ready",
        "a late stop killed the restart"
    );

    // 3. Start while stopping: it comes back.
    svc.send("POST", &format!("{base}/main/stop"), json!({}));
    svc.send("POST", &format!("{base}/main/start"), json!({}));
    svc.wait("web back after stop+start", 15, |s| {
        inst(s, "main", "web")["state"] == "ready"
    });

    // 4. A run whose need is stopped does not wait forever.
    svc.send("POST", &format!("{base}/main/actions/check"), json!({}));
    svc.send(
        "POST",
        &format!("{base}/main/stop"),
        json!({ "steps": ["web"] }),
    );
    svc.wait("the run to end", 15, |s| {
        let st = &wt(s, "main")["runs"]["check"]["status"];
        st != "waiting" && st != "running"
    });

    // 5. A fixed port held by another worktree's server is a clash, not a shared service.
    svc.send(
        "POST",
        &format!("{base}/main/start"),
        json!({ "steps": ["pinned"] }),
    );
    svc.wait("pinned", 10, |s| {
        inst(s, "main", "pinned")["state"] == "ready"
    });
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "web",
            root.join("wt/web").to_str().unwrap(),
        ],
    );
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "feat",
            root.join("wt/feat").to_str().unwrap(),
        ],
    );
    svc.wait("feat", 10, |s| wt(s, "feat").is_object());
    svc.send(
        "POST",
        &format!("{base}/feat/start"),
        json!({ "steps": ["pinned"] }),
    );
    let s = svc.wait("the clash", 10, |s| {
        inst(s, "feat", "pinned")["state"] == "failed"
    });
    assert!(
        inst(&s, "feat", "pinned")["reason"]["message"]
            .as_str()
            .unwrap()
            .contains("busy with pinned in main"),
        "{s:#}"
    );

    // 6. A branch named like a step does not take the step's address.
    let s = svc.state().unwrap();
    let labels: Vec<&str> = s["projects"][0]["worktrees"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["label"].as_str().unwrap())
        .collect();
    assert!(
        labels.contains(&"web-2") && !labels.contains(&"web"),
        "{labels:?}"
    );

    for w in ["main", "feat"] {
        svc.send("POST", &format!("{base}/{w}/stop"), json!({}));
    }
    svc.wait("everything off", 15, |s| {
        s["projects"][0]["worktrees"]
            .as_array()
            .unwrap()
            .iter()
            .all(|w| w["summary"] == "off" || w["summary"] == "failed")
    });
}
