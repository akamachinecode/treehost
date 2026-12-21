//! End to end through the proxy (ADR-0001), with curl as the client:
//! certificates from Treehost's authority, an address that starts its app,
//! requests held while it starts, the starting page for browsers, sibling
//! addresses in the environment, HTTP/2, WebSockets, unknown hosts and
//! Treehost's own address.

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
            .env("TREEHOST_IDLE_SECONDS", "6")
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

    fn put(&self, path: &str, body: Value) -> Value {
        let mut r = agent()
            .put(&format!("http://127.0.0.1:{}{path}", self.port))
            .header("X-Treehost-Token", &self.token)
            .send_json(body)
            .unwrap();
        r.body_mut().read_json().unwrap_or(Value::Null)
    }

    fn wait(&self, what: &str, mut f: impl FnMut(&Value) -> bool) -> Value {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(s) = self.state()
                && f(&s)
            {
                return s;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

struct Curl {
    status: u16,
    body: String,
    version: String,
}

fn curl(ca: &Path, url: &str, extra: &[&str]) -> Curl {
    let out = Command::new("curl")
        .args(["-sS", "--max-time", "30", "--cacert"])
        .arg(ca)
        .args(["-w", "\n%{http_code} %{http_version}"])
        .args(extra)
        .arg(url)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let (body, tail) = text.rsplit_once('\n').unwrap_or(("", &text));
    let mut parts = tail.split_whitespace();
    let status = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    Curl {
        status,
        body: body.to_owned(),
        version: parts.next().unwrap_or("").to_owned(),
    }
}

/// A Node server that answers with its name and the API's address, and echoes WebSocket-ish upgrades.
fn server(name: &str, delay: u64) -> Vec<String> {
    let js = format!(
        r#"setTimeout(() => {{
  const s = require('http').createServer((q, r) => r.end({name:?} + ' ' + (process.env.API_URL || '') + ' ' + q.headers.host + ' ' + q.headers['x-forwarded-proto']));
  s.on('upgrade', (q, sock) => {{ sock.write('HTTP/1.1 101 Switching Protocols\r\nUpgrade: echo\r\nConnection: Upgrade\r\n\r\n'); sock.pipe(sock); }});
  s.listen(process.env.PORT, '127.0.0.1');
}}, {delay})"#
    );
    vec!["node".into(), "-e".into(), js]
}

#[test]
fn addresses_that_always_work() {
    if Command::new("node").arg("--version").output().is_err()
        || Command::new("curl").arg("--version").output().is_err()
    {
        eprintln!("node or curl missing; skipped");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root: PathBuf = dir.path().canonicalize().unwrap();
    let home = root.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let repo = root.join("projects/shop");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    std::fs::write(repo.join("README.md"), "x").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "x"]);
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "redesign",
            root.join("wt/redesign").to_str().unwrap(),
        ],
    );
    let proxy_port = free_port();
    std::fs::write(
        home.join("settings.json"),
        json!({ "folders": [root.join("projects")], "proxy": true, "proxy_port": proxy_port })
            .to_string(),
    )
    .unwrap();

    let svc = Service::start(&home);
    let state = svc.wait("the proxy and the project", |s| {
        s["proxy"]["running"] == true && s["projects"][0]["id"].is_string()
    });
    assert_eq!(state["proxy"]["port"], proxy_port);
    let project = state["projects"][0]["id"].as_str().unwrap().to_owned();
    let ca = home.join("ca/ca.pem");
    assert!(ca.is_file());
    let recipe = json!({ "steps": [
        { "id": "api", "command": { "type": "exec", "argv": server("api", 500) }, "kind": "service", "ready": { "type": "address" } },
        { "id": "web", "command": { "type": "exec", "argv": server("web", 0) }, "kind": "service", "ready": { "type": "address" }, "needs": ["api"], "main": true }
    ]});
    let out = svc.put(
        &format!("/api/projects/{project}/recipe"),
        json!({ "recipe": recipe }),
    );
    assert_eq!(out["saved"], true, "{out}");

    let p = proxy_port;
    // A request that is not a page load waits for the app, then gets its answer.
    let r = curl(
        &ca,
        &format!("https://shop.localhost:{p}/"),
        &["-H", "Accept: */*"],
    );
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(
        r.body,
        format!("web https://api.shop.localhost:{p} shop.localhost:{p} https")
    );
    // HTTP/2 is offered and used.
    let r = curl(&ca, &format!("https://shop.localhost:{p}/x"), &["--http2"]);
    assert_eq!((r.status, r.version.as_str()), (200, "2"), "{}", r.body);
    // The API has its own address.
    let r = curl(&ca, &format!("https://api.shop.localhost:{p}/"), &[]);
    assert!(r.body.starts_with("api "), "{}", r.body);

    // A browser opening a worktree that is off gets the starting page, then the app.
    let r = curl(
        &ca,
        &format!("https://redesign.shop.localhost:{p}/"),
        &["-H", "Accept: text/html"],
    );
    assert_eq!(r.status, 503);
    assert!(r.body.contains(">Starting</h1>"), "{}", r.body);
    assert!(r.body.contains("redesign.shop.localhost"), "{}", r.body);
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let s = curl(
            &ca,
            &format!("https://redesign.shop.localhost:{p}/.well-known/treehost/status"),
            &[],
        );
        let v: Value = serde_json::from_str(&s.body).unwrap_or(Value::Null);
        if v["state"] == "ready" {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "redesign did not start: {}",
            s.body
        );
        std::thread::sleep(Duration::from_millis(200));
    }
    let r = curl(
        &ca,
        &format!("https://redesign.shop.localhost:{p}/"),
        &["-H", "Accept: text/html"],
    );
    assert_eq!(r.status, 200);
    assert!(
        r.body
            .starts_with(&format!("web https://api.redesign.shop.localhost:{p}")),
        "{}",
        r.body
    );

    // The worktree's own state shows its https address.
    let s = svc.state().unwrap();
    let urls: Vec<&str> = s["projects"][0]["worktrees"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|w| w["url"].as_str())
        .collect();
    assert!(
        urls.contains(&format!("https://redesign.shop.localhost:{p}").as_str()),
        "{urls:?}"
    );

    // An upgrade goes through and becomes a raw stream (WebSockets, hot reload).
    let r = curl(
        &ca,
        &format!("https://shop.localhost:{p}/ws"),
        &[
            "--http1.1",
            "-H",
            "Connection: Upgrade",
            "-H",
            "Upgrade: echo",
            "--max-time",
            "2",
        ],
    );
    assert_eq!(r.status, 101, "{}", r.body);

    // Unknown hosts list what exists; Treehost's address serves the window.
    let r = curl(&ca, &format!("https://nothing.localhost:{p}/"), &[]);
    assert_eq!(r.status, 404);
    assert!(r.body.contains("redesign.shop.localhost"), "{}", r.body);
    let r = curl(
        &ca,
        &format!("https://treehost.localhost:{p}/api/info"),
        &["-H", &format!("X-Treehost-Token: {}", svc.token)],
    );
    assert_eq!(r.status, 200, "{}", r.body);

    // Idle worktrees stop on their own; a kept one does not. Keep redesign, then go quiet.
    agent()
        .put(&format!(
            "http://127.0.0.1:{}/api/projects/{project}/worktrees/redesign/keep",
            svc.port
        ))
        .header("X-Treehost-Token", &svc.token)
        .send_json(json!({ "keep": true }))
        .unwrap();
    let quiet = Instant::now();
    let s = svc.wait("main to stop when idle", |s| {
        s["projects"][0]["worktrees"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w["main"] == true && w["summary"] == "off")
    });
    assert!(
        quiet.elapsed() >= Duration::from_secs(3),
        "stopped too early"
    );
    let redesign = s["projects"][0]["worktrees"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["label"] == "redesign")
        .unwrap()
        .clone();
    assert_eq!(redesign["summary"], "running", "a kept worktree stopped");
    // Opening the address again starts it again.
    let r = curl(
        &ca,
        &format!("https://shop.localhost:{p}/"),
        &["-H", "Accept: */*"],
    );
    assert_eq!(r.status, 200, "{}", r.body);

    // Stop everything.
    for w in ["main", "redesign"] {
        agent()
            .post(&format!(
                "http://127.0.0.1:{}/api/projects/{project}/worktrees/{w}/stop",
                svc.port
            ))
            .header("X-Treehost-Token", &svc.token)
            .send_json(json!({}))
            .unwrap();
    }
    svc.wait("stops", |s| {
        s["projects"][0]["worktrees"]
            .as_array()
            .unwrap()
            .iter()
            .all(|w| w["summary"] == "off")
    });
}

/// Another program (a system-wide proxy) listens on every address of the
/// port in the settings: Treehost must leave it alone and use another one.
#[test]
fn a_port_another_program_serves_stays_its_own() {
    let other = std::net::TcpListener::bind(("0.0.0.0", 0)).unwrap();
    let port = other.local_addr().unwrap().port();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for c in other.incoming() {
            if c.is_err() || tx.send(()).is_err() {
                return;
            }
        }
    });
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("settings.json"),
        json!({"folders": [], "proxy": true, "proxy_port": port}).to_string(),
    )
    .unwrap();
    let svc = Service::start(dir.path());
    let s = svc.wait("the proxy", |s| s["proxy"]["running"] == true);
    assert_ne!(s["proxy"]["port"], port, "{}", s["proxy"]);
    let problem = s["proxy"]["problem"].as_str().unwrap_or_default();
    assert!(problem.starts_with("Another program"), "{problem}");
    // Its clients still reach it.
    while rx.try_recv().is_ok() {}
    std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    rx.recv_timeout(Duration::from_secs(5))
        .expect("the other program got the connection");
}
