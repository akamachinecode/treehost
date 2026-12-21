//! The MCP server end to end, as an agent uses it: started from a worktree's
//! folder, it finds that worktree by itself (ADR-0033 stage 5).

#![cfg(unix)]

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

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

struct Mcp {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next: u64,
}

impl Mcp {
    fn request(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        let id = self.next;
        writeln!(
            self.stdin,
            "{}",
            json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
        )
        .unwrap();
        self.stdin.flush().unwrap();
        loop {
            let mut line = String::new();
            assert!(
                self.stdout.read_line(&mut line).unwrap() > 0,
                "the server closed"
            );
            let v: Value = serde_json::from_str(&line).unwrap();
            if v["id"] == id {
                return v;
            }
        }
    }

    fn tool(&mut self, name: &str, args: Value) -> Value {
        let r = self.request("tools/call", json!({ "name": name, "arguments": args }));
        assert_eq!(r["result"]["isError"], false, "{name}: {r}");
        r["result"]["structuredContent"].clone()
    }
}

impl Drop for Mcp {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

#[test]
fn an_agent_gets_its_worktrees_address_and_runs_its_tests() {
    if Command::new("node").arg("--version").output().is_err() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let home = root.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let repo = root.join("projects/shop");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(
        repo.join("package.json"),
        json!({ "name": "shop", "scripts": {
            "dev": "node -e \"require('http').createServer((q,s)=>s.end('shop')).listen(process.env.PORT,'127.0.0.1')\"",
            "test": "node -e \"console.log('Tests:       4 passed, 4 total')\""
        }})
        .to_string(),
    )
    .unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "x"]);
    let wt = root.join("wt/feature");
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "feature/search",
            wt.to_str().unwrap(),
        ],
    );
    let api_port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    std::fs::write(
        home.join("settings.json"),
        json!({ "folders": [root.join("projects")], "proxy": false, "api_port": api_port })
            .to_string(),
    )
    .unwrap();

    // The agent's MCP server starts the service itself when it is not running.
    let mut child = Command::new(env!("CARGO_BIN_EXE_portplane"))
        .arg("mcp")
        .current_dir(wt.join("."))
        .env("PORTPLANE_HOME", &home)
        .env("PORTPLANE_LOGIN_SHELL", "0")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let stdin = child.stdin.take().unwrap();
    let stdout = BufReader::new(child.stdout.take().unwrap());
    let mut mcp = Mcp {
        child,
        stdin,
        stdout,
        next: 0,
    };

    let init = mcp.request("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "claude-code", "version": "1" } }));
    assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
    assert!(
        init["result"]["instructions"]
            .as_str()
            .unwrap()
            .contains("preview")
    );
    let tools = mcp.request("tools/list", json!({}));
    assert_eq!(tools["result"]["tools"].as_array().unwrap().len(), 8);

    // Wait for the project to be found.
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let r = mcp.request(
            "tools/call",
            json!({ "name": "list_projects", "arguments": {} }),
        );
        if r["result"]["structuredContent"]["projects"]
            .as_array()
            .is_some_and(|p| !p.is_empty())
        {
            break;
        }
        assert!(Instant::now() < deadline, "no project: {r}");
        std::thread::sleep(Duration::from_millis(200));
    }

    // No arguments: the worktree of the folder the agent works in.
    let p = mcp.tool("preview", json!({}));
    assert_eq!(p["worktree"], "shop/feature-search");
    assert_eq!(p["state"], "ready", "{p}");
    let url = p["url"].as_str().unwrap();
    let mut r = ureq::get(url).call().unwrap();
    assert_eq!(r.body_mut().read_to_string().unwrap(), "shop");
    // Asking again gives the same address without a second copy.
    assert_eq!(mcp.tool("preview", json!({}))["url"], url);

    let run = mcp.tool("run", json!({ "action": "test" }));
    assert_eq!(run["status"], "passed");
    assert_eq!(run["summary"], "4 passed, 4 total");

    let recipe = mcp.tool("get_recipe", json!({}));
    assert!(recipe["shape"].as_str().unwrap().contains("\"kind\""));
    let mut looped = recipe["recipe"].clone();
    looped["steps"][0]["needs"] = json!(["web"]); // web waits for itself
    let dry = mcp.tool(
        "change_recipe",
        json!({ "recipe": looped, "dry_run": true }),
    );
    assert_eq!(dry["saved"], false);
    assert_eq!(dry["problems"][0]["code"], "loop");

    let logs = mcp.tool("logs", json!({ "name": "test" }));
    assert!(logs["lines"].to_string().contains("4 passed"));

    let stop = mcp.tool("stop", json!({}));
    assert_eq!(stop["stopping"], true);

    // The user sees who did what.
    let token = std::fs::read_to_string(home.join("token")).unwrap();
    let mut r = ureq::get(&format!("http://127.0.0.1:{api_port}/api/activity"))
        .header("X-Portplane-Token", token.trim())
        .call()
        .unwrap();
    let activity: Value = r.body_mut().read_json().unwrap();
    assert!(
        activity
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["who"] == "Claude Code" && a["what"] == "ran test"),
        "{activity}"
    );

    // Stop the service the MCP server started.
    let service: Value =
        serde_json::from_slice(&std::fs::read(home.join("service.json")).unwrap()).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let _ = Command::new("kill")
        .arg(service["pid"].as_u64().unwrap().to_string())
        .status();
}
