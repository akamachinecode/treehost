//! What a branch holds and what it looks like, end to end: git facts and the
//! "not looked at yet" mark, pictures at two sizes taken by a real browser,
//! the picture kept from the last look, and removing a worktree. Needs Node,
//! and a Chrome-like browser for the pictures.

#![cfg(unix)]

use serde_json::{Value, json};
use std::path::Path;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

struct Service {
    child: Child,
    port: u16,
    token: String,
}

impl Drop for Service {
    fn drop(&mut self) {
        // The apps outlive the service: stop them first.
        if let Some(s) = self.state() {
            for p in s["projects"].as_array().into_iter().flatten() {
                for w in p["worktrees"].as_array().into_iter().flatten() {
                    let path = format!(
                        "/api/projects/{}/worktrees/{}/stop",
                        p["id"].as_str().unwrap(),
                        w["key"].as_str().unwrap()
                    );
                    self.send("POST", &path, json!({}));
                }
            }
            std::thread::sleep(Duration::from_millis(1500));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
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
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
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

    fn get(&self, path: &str) -> (u16, String, Vec<u8>) {
        let mut r = agent()
            .get(&format!("http://127.0.0.1:{}{path}", self.port))
            .header("X-Treehost-Token", &self.token)
            .call()
            .unwrap();
        let kind = r
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_owned();
        (
            r.status().as_u16(),
            kind,
            r.body_mut().read_to_vec().unwrap(),
        )
    }

    fn send(&self, method: &str, path: &str, body: Value) -> (u16, Value) {
        let url = format!("http://127.0.0.1:{}{path}", self.port);
        let a = agent();
        let mut r = match method {
            "DELETE" => a
                .delete(&url)
                .header("X-Treehost-Token", &self.token)
                .call()
                .unwrap(),
            "PUT" => a
                .put(&url)
                .header("X-Treehost-Token", &self.token)
                .send_json(body)
                .unwrap(),
            _ => a
                .post(&url)
                .header("X-Treehost-Token", &self.token)
                .send_json(body)
                .unwrap(),
        };
        let status = r.status().as_u16();
        let text = r.body_mut().read_to_string().unwrap_or_default();
        (status, serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    fn wait<T>(&self, what: &str, secs: u64, mut f: impl FnMut(&Value) -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(secs);
        loop {
            let state = self.state().expect("the service answers");
            if let Some(v) = f(&state) {
                return v;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {what}: {state:#}"
            );
            std::thread::sleep(Duration::from_millis(150));
        }
    }
}

fn worktree(s: &Value, label: &str) -> Option<Value> {
    s["projects"][0]["worktrees"]
        .as_array()?
        .iter()
        .find(|w| w["label"] == label)
        .cloned()
}

/// A page that says its folder's `title.txt`, logs an error, and keeps an
/// event stream open, as many dev servers do.
const SERVER: &str = r#"const http = require("http"), fs = require("fs");
http.createServer((q, s) => {
  if (q.url === "/stream") { s.writeHead(200, { "content-type": "text/event-stream" }); s.write("data: hi\n\n"); return; }
  if (q.url === "/favicon.ico") { s.statusCode = 404; s.end(); return; }
  s.setHeader("content-type", "text/html");
  s.statusCode = q.url === "/broken" ? 500 : 200;
  s.end(`<body style="margin:0;background:${fs.readFileSync("title.txt", "utf8").trim()}"><h1>${q.url}</h1><script>new EventSource("/stream"); console.error("no such thing", 7)</script>`);
}).listen(process.env.PORT, "127.0.0.1");
"#;

#[test]
fn branches_say_what_they_hold_and_look_like() {
    if Command::new("node").arg("--version").output().is_err() {
        eprintln!("node is missing; skipped");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let home = root.join("home");
    let repo = root.join("projects/shop");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    std::fs::write(repo.join("server.js"), SERVER).unwrap();
    std::fs::write(repo.join("title.txt"), "white").unwrap();
    std::fs::write(
        repo.join("package.json"),
        json!({ "name": "shop", "scripts": { "dev": "node server.js" } }).to_string(),
    )
    .unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "first"]);
    let wt = root.join("worktrees/teal");
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "codex/teal-page",
            wt.to_str().unwrap(),
        ],
    );
    // Any free port: other tests may use the usual ones.
    let proxy = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    std::fs::write(
        home.join("settings.json"),
        json!({ "folders": [root.join("projects")], "proxy_port": proxy }).to_string(),
    )
    .unwrap();

    let svc = Service::start(&home);
    let label = "codex-teal-page";
    let project = svc.wait("the project", 20, |s| {
        worktree(s, label)?["work"].as_object()?;
        s["projects"][0]["id"].as_str().map(str::to_owned)
    });
    let at = |rest: &str| format!("/api/projects/{project}/worktrees/{label}{rest}");
    svc.send(
        "PUT",
        &format!("/api/projects/{project}/recipe"),
        json!({ "recipe": { "steps": [
            { "id": "web", "command": { "type": "exec", "argv": ["node", "server.js"] }, "kind": "service", "ready": { "type": "port" }, "main": true }
        ] } }),
    );

    // Just branched off: no news. A commit later than the project's first sight is news.
    let w = worktree(&svc.state().unwrap(), label).unwrap();
    assert_eq!(w["unseen"], false);
    assert_eq!(w["work"]["agent"], "Codex");
    std::thread::sleep(Duration::from_millis(1100));
    std::fs::write(wt.join("title.txt"), "teal").unwrap();
    git(&wt, &["add", "."]);
    git(&wt, &["commit", "-q", "-m", "Make it teal"]);
    let w = svc.wait("the commit", 15, |s| {
        worktree(s, label).filter(|w| w["unseen"] == true)
    });
    assert_eq!(w["work"]["ahead"], 1);
    assert_eq!(w["work"]["subject"], "Make it teal");
    let (_, _, body) = svc.get(&at("/changes"));
    let c: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(c["commits"][0]["subject"], "Make it teal");
    assert_eq!(c["files"][0]["path"], "title.txt");

    // Looking at it settles it.
    assert_eq!(svc.send("POST", &at("/seen"), json!({})).0, 204);
    svc.wait("it to be seen", 5, |s| {
        worktree(s, label).filter(|w| w["unseen"] == false)
    });

    // Pages are paths, whatever is pasted.
    let pages = format!("/api/projects/{project}/pages");
    svc.send(
        "PUT",
        &pages,
        json!({ "pages": ["/", "https://shop.localhost:8443/broken", "/broken"] }),
    );
    assert_eq!(
        svc.state().unwrap()["projects"][0]["pages"],
        json!(["/", "/broken"])
    );
    assert_eq!(svc.send("PUT", &pages, json!({ "pages": ["/a b"] })).0, 422);

    // No picture of what is off.
    let (status, e) = svc.send("POST", &at("/picture"), json!({}));
    let has_browser = treehost_service::camera::find_browser().is_some();
    assert_eq!(status, 422, "{e}");
    if !has_browser {
        eprintln!("no browser; the pictures are skipped");
    } else {
        svc.send("POST", &at("/start"), json!({}));
        let w = svc.wait("the pictures", 90, |s| {
            worktree(s, label).filter(|w| w["pictures"].as_array().is_some_and(|p| p.len() == 2))
        });
        let first = &w["pictures"][0];
        assert_eq!(
            (first["page"].as_str(), first["status"].as_u64()),
            (Some("/"), Some(200))
        );
        assert_eq!(first["errors"], json!(["no such thing 7"]));
        assert_eq!(first["commit"], w["work"]["commit"]);
        assert_eq!(w["pictures"][1]["status"], 500);
        // It did not count as a visit.
        let (s, kind, desktop) = svc.get(&at("/picture"));
        assert_eq!((s, kind.as_str()), (200, "image/webp"));
        let (_, _, phone) = svc.get(&at("/picture?size=phone"));
        assert_ne!(desktop, phone);
        assert_eq!(svc.get(&at("/picture?when=seen")).0, 404);

        // Looked at, then changed: the old picture stays as "when you last looked".
        svc.send("POST", &at("/seen"), json!({}));
        std::thread::sleep(Duration::from_millis(1100));
        std::fs::write(wt.join("title.txt"), "tomato").unwrap();
        svc.send("POST", &at("/picture"), json!({}));
        svc.wait("a new picture", 60, |s| {
            worktree(s, label).filter(|w| w["pictures"][0]["seen_at"].is_u64())
        });
        let (_, _, seen) = svc.get(&at("/picture?when=seen"));
        let (_, _, new) = svc.get(&at("/picture"));
        assert_eq!(seen, desktop);
        assert_ne!(new, desktop);
        std::fs::write(wt.join("title.txt"), "teal").unwrap();
    }

    // Removing: refused with uncommitted changes, and for the main checkout.
    std::fs::write(wt.join("note.txt"), "mine").unwrap();
    let (s, e) = svc.send("DELETE", &at(""), json!({}));
    assert_eq!(s, 422);
    assert_eq!(e["message"], "1 file has changes that are not committed");
    assert_eq!(
        svc.send(
            "DELETE",
            &format!("/api/projects/{project}/worktrees/main"),
            json!({})
        )
        .0,
        422
    );
    std::fs::remove_file(wt.join("note.txt")).unwrap();
    let (s, e) = svc.send("DELETE", &at(""), json!({}));
    assert_eq!(s, 204, "{e}");
    assert!(!wt.exists());
    svc.wait("it to go", 10, |s| {
        worktree(s, label).is_none().then_some(())
    });
    let left = std::fs::read_dir(home.join("pictures").join(&project)).map_or(0, |d| d.count());
    assert_eq!(left, 0, "its pictures go with it");
}
