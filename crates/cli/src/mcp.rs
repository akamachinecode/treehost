//! The MCP server for coding agents (ADR-0001): `treehost mcp`, over stdio.
//!
//! It speaks the small part of the Model Context Protocol that tools need
//! (initialize, tools/list, tools/call, ping) as newline-delimited JSON-RPC,
//! and turns each tool into a call to the service's API. Without a worktree
//! argument, a tool acts on the worktree the agent works in: the folder it
//! started `treehost mcp` from.

use crate::client::{Client, Target, resolve};
use base64::Engine;
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use treehost_service::home::Home;

/// Protocol versions this server answers to, newest first.
const VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const INSTRUCTIONS: &str = "Treehost runs this machine's dev servers. Every git worktree has an address that starts its app: call `preview` to get it (it starts the app and waits until it answers) instead of starting a dev server yourself, which would start a second copy. See what a page looks like, and the errors it logs, with `picture`. Run tests and builds with `run`. Read output with `logs`. A project's recipe says how it starts; change it with `change_recipe`, with dry_run first. Without a `worktree`, tools act on the worktree of the folder you work in.";

/// Serves MCP over stdio until stdin closes.
pub fn serve(home: Home) -> Result<ExitCode, String> {
    let out = Arc::new(Mutex::new(std::io::stdout()));
    let who = Arc::new(Mutex::new("agent".to_owned()));
    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let msg: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => {
                send(
                    &out,
                    json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": e.to_string() } }),
                );
                continue;
            }
        };
        let id = msg.get("id").cloned();
        let method = msg["method"].as_str().unwrap_or("").to_owned();
        let params = msg.get("params").cloned().unwrap_or(Value::Null);
        let Some(id) = id else { continue }; // a notification
        match method.as_str() {
            "initialize" => {
                if let Some(name) = params["clientInfo"]["name"].as_str() {
                    *who.lock().expect("lock") = agent_name(name);
                }
                let asked = params["protocolVersion"].as_str().unwrap_or(VERSIONS[0]);
                let version = if VERSIONS.contains(&asked) {
                    asked
                } else {
                    VERSIONS[0]
                };
                send(
                    &out,
                    json!({ "jsonrpc": "2.0", "id": id, "result": {
                        "protocolVersion": version,
                        "capabilities": { "tools": { "listChanged": false } },
                        "serverInfo": { "name": "treehost", "title": "Treehost", "version": treehost_service::VERSION },
                        "instructions": INSTRUCTIONS,
                    }}),
                );
            }
            "ping" => send(&out, json!({ "jsonrpc": "2.0", "id": id, "result": {} })),
            "tools/list" => send(
                &out,
                json!({ "jsonrpc": "2.0", "id": id, "result": { "tools": tools() } }),
            ),
            "tools/call" => {
                // Long calls (a preview waits for the app) run on their own thread.
                let (out, home, who) =
                    (out.clone(), home.clone(), who.lock().expect("lock").clone());
                std::thread::spawn(move || {
                    let name = params["name"].as_str().unwrap_or("").to_owned();
                    let args = params.get("arguments").cloned().unwrap_or(json!({}));
                    let result = match call(&home, &who, &name, &args) {
                        Ok(mut v) => {
                            let mut content =
                                vec![json!({ "type": "text", "text": summary(&name, &v) })];
                            // A picture goes as an image, not inside the data.
                            if let Some(image) = v.as_object_mut().and_then(|o| o.remove("image")) {
                                content.push(image);
                            }
                            json!({ "content": content, "structuredContent": v, "isError": false })
                        }
                        Err(e) => {
                            json!({ "content": [{ "type": "text", "text": e }], "isError": true })
                        }
                    };
                    send(
                        &out,
                        json!({ "jsonrpc": "2.0", "id": id, "result": result }),
                    );
                });
            }
            _ => send(
                &out,
                json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("Unknown method {method}") } }),
            ),
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn send(out: &Arc<Mutex<std::io::Stdout>>, v: Value) {
    let mut o = out.lock().expect("lock");
    let _ = writeln!(o, "{v}");
    let _ = o.flush();
}

/// "claude-code" → "Claude Code", for the activity log.
fn agent_name(raw: &str) -> String {
    raw.split(['-', '_', ' '])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn worktree_args() -> Value {
    json!({
        "worktree": { "type": "string", "description": "A worktree as `project/worktree`, a worktree label in the current project, or a project (its main checkout). Default: the worktree of the folder you work in." },
        "path": { "type": "string", "description": "A folder inside the worktree, instead of `worktree`." }
    })
}

fn with(extra: Value) -> Value {
    let mut p = worktree_args();
    if let (Some(p), Some(e)) = (p.as_object_mut(), extra.as_object()) {
        for (k, v) in e {
            p.insert(k.clone(), v.clone());
        }
    }
    p
}

fn tools() -> Value {
    let readonly = json!({ "readOnlyHint": true, "openWorldHint": false });
    json!([
        {
            "name": "list_projects",
            "title": "List projects",
            "description": "Every project Treehost knows, with its worktrees, their state and their addresses.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": readonly,
        },
        {
            "name": "preview",
            "title": "Get a worktree's address",
            "description": "Starts a worktree's app (and what it needs) if it is not running, waits until it answers, and returns its address. Use this instead of starting a dev server yourself.",
            "inputSchema": { "type": "object", "properties": with(json!({ "step": { "type": "string", "description": "A service other than the main one, such as `api`." } })) },
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false },
        },
        {
            "name": "picture",
            "title": "See a worktree's page",
            "description": "A picture of a page of a worktree's app as it looks now, with what the page answered and the errors it logged in the console. Starts the app if it is not running. Use it to check your own work.",
            "inputSchema": { "type": "object", "properties": with(json!({
                "page": { "type": "string", "description": "The page's path, such as `/pricing`. Default: the project's first page." },
                "size": { "type": "string", "enum": ["desktop", "phone"], "description": "1280 or 390 pixels wide. Default: desktop." }
            })) },
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false },
        },
        {
            "name": "stop",
            "title": "Stop a worktree",
            "description": "Stops a worktree's apps, or only some steps and what waits for them.",
            "inputSchema": { "type": "object", "properties": with(json!({ "steps": { "type": "array", "items": { "type": "string" } } })) },
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false },
        },
        {
            "name": "run",
            "title": "Run an action",
            "description": "Runs one of the project's actions (tests, a build, a migration…) in a worktree, starting the services it needs, and returns its result and last lines.",
            "inputSchema": { "type": "object", "properties": with(json!({ "action": { "type": "string", "description": "The action's name, as in the recipe: `test`, `e2e`, `build`…" } })), "required": ["action"] },
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "openWorldHint": false },
        },
        {
            "name": "logs",
            "title": "Read output",
            "description": "The last lines of a step's or an action's output in a worktree.",
            "inputSchema": { "type": "object", "properties": with(json!({ "name": { "type": "string", "description": "A step or an action." }, "lines": { "type": "integer", "minimum": 1, "maximum": 2000 } })), "required": ["name"] },
            "annotations": readonly,
        },
        {
            "name": "get_recipe",
            "title": "Read a recipe",
            "description": "How a project starts: its steps (services and once-steps, with what each waits for), its actions, the start order and any problems. Also gives the recipe's JSON shape to use with change_recipe.",
            "inputSchema": { "type": "object", "properties": worktree_args() },
            "annotations": readonly,
        },
        {
            "name": "change_recipe",
            "title": "Change a recipe",
            "description": "Replaces a project's recipe. With dry_run, only checks it and returns the problems, the start order and what would change. Saved changes can be undone with `undo`, and the user sees them.",
            "inputSchema": { "type": "object", "properties": with(json!({ "recipe": { "type": "object", "description": "The whole recipe, as get_recipe returns it." }, "dry_run": { "type": "boolean" } })), "required": ["recipe"] },
            "annotations": { "readOnlyHint": false, "destructiveHint": true, "openWorldHint": false },
        },
        {
            "name": "undo",
            "title": "Undo a recipe change",
            "description": "Puts back the recipe from before the last change, or before change `change`.",
            "inputSchema": { "type": "object", "properties": with(json!({ "change": { "type": "integer" } })) },
            "annotations": { "readOnlyHint": false, "destructiveHint": true, "openWorldHint": false },
        }
    ])
}

fn target(c: &Client, args: &Value) -> Result<Target, String> {
    let state = c.get("/api/state")?;
    let projects = state["projects"].as_array().cloned().unwrap_or_default();
    let cwd = args["path"]
        .as_str()
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .and_then(|p| p.canonicalize().ok());
    resolve(&projects, args["worktree"].as_str(), cwd.as_deref())
}

fn call(home: &Home, who: &str, name: &str, args: &Value) -> Result<Value, String> {
    let c = Client::connect(home, who)?;
    match name {
        "list_projects" => {
            let state = c.get("/api/state")?;
            let projects: Vec<Value> = state["projects"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|p| {
                    json!({
                        "project": p["label"],
                        "path": p["path"],
                        "worktrees": p["worktrees"].as_array().into_iter().flatten().map(|w| json!({
                            "worktree": format!("{}/{}", p["label"].as_str().unwrap_or(""), w["label"].as_str().unwrap_or("")),
                            "branch": w["branch"],
                            "path": w["path"],
                            "state": w["summary"],
                            "url": w["url"],
                        })).collect::<Vec<_>>(),
                        "actions": p["recipe"]["actions"].as_array().into_iter().flatten().map(|a| a["id"].clone()).collect::<Vec<_>>(),
                    })
                })
                .collect();
            Ok(json!({ "projects": projects }))
        }
        "preview" => {
            let t = target(&c, args)?;
            let mut body = json!({ "wait": true });
            if let Some(s) = args["step"].as_str() {
                body["step"] = json!(s);
            }
            let r = c.post(&t.path("preview"), &body)?;
            Ok(
                json!({ "worktree": describe(&t), "url": r["url"], "state": r["state"], "excerpt": r["excerpt"] }),
            )
        }
        "picture" => picture(&c, &target(&c, args)?, args),
        "stop" => {
            let t = target(&c, args)?;
            let body = match args["steps"].as_array() {
                Some(s) if !s.is_empty() => json!({ "steps": s }),
                _ => json!({}),
            };
            c.post(&t.path("stop"), &body)?;
            Ok(json!({ "worktree": describe(&t), "stopping": true }))
        }
        "run" => {
            let t = target(&c, args)?;
            let action = args["action"].as_str().ok_or("Name the action")?;
            let r = c.post(
                &t.path(&format!("actions/{action}")),
                &json!({ "wait": true }),
            )?;
            Ok(
                json!({ "worktree": describe(&t), "action": action, "status": r["status"], "summary": r["summary"], "exit_code": r["exit_code"], "note": r["note"], "last_lines": r["last_lines"] }),
            )
        }
        "logs" => {
            let t = target(&c, args)?;
            let n = args["name"].as_str().ok_or("Name a step or an action")?;
            let lines = args["lines"].as_u64().unwrap_or(200).min(2000);
            let is_action = t.project["recipe"]["actions"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|a| a["id"] == n);
            let q = if is_action {
                format!("action={n}")
            } else {
                format!("step={n}")
            };
            let r = c.get(&format!("{}?{q}&lines={lines}", t.path("logs")))?;
            Ok(json!({ "worktree": describe(&t), "name": n, "lines": r["lines"] }))
        }
        "get_recipe" => {
            let t = target(&c, args)?;
            Ok(json!({
                "project": t.project["label"],
                "recipe": t.project["recipe"],
                "start_order": t.project["columns"],
                "problems": t.project["problems"],
                "shape": RECIPE_SHAPE,
            }))
        }
        "change_recipe" => {
            let t = target(&c, args)?;
            let id = t.project["id"].as_str().unwrap_or_default();
            let recipe = args.get("recipe").cloned().ok_or("Give the whole recipe")?;
            let dry = args["dry_run"].as_bool().unwrap_or(false);
            c.put(
                &format!("/api/projects/{id}/recipe"),
                &json!({ "recipe": recipe, "dry_run": dry }),
            )
        }
        "undo" => {
            let t = target(&c, args)?;
            let id = t.project["id"].as_str().unwrap_or_default();
            let body = args["change"]
                .as_u64()
                .map_or(json!({}), |c| json!({ "change": c }));
            c.post(&format!("/api/projects/{id}/recipe/undo"), &body)?;
            Ok(json!({ "project": t.project["label"], "undone": true }))
        }
        _ => Err(format!("Unknown tool {name}")),
    }
}

/// Starts the app when it is off, asks for a new picture and waits for it.
fn picture(c: &Client, t: &Target, args: &Value) -> Result<Value, String> {
    let started = c.post(&t.path("preview"), &json!({ "wait": true }))?;
    if started["state"] != "ready" {
        return Err(format!(
            "{} is {}, so there is nothing to see. Last lines:\n{}",
            describe(t),
            started["state"].as_str().unwrap_or("not ready"),
            lines(&started["excerpt"])
        ));
    }
    let page = args["page"]
        .as_str()
        .map(|p| format!("/{}", p.trim().trim_start_matches('/')))
        .or_else(|| t.project["pages"][0].as_str().map(str::to_owned))
        .unwrap_or_else(|| "/".into());
    let asked = treehost_service::store::now();
    c.post(&t.path("picture"), &json!({ "page": page }))?;
    let deadline = Instant::now() + Duration::from_secs(120);
    let view = loop {
        std::thread::sleep(Duration::from_millis(300));
        let state = c.get("/api/state")?;
        let view = state["projects"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|p| p["id"] == t.project["id"])
            .flat_map(|p| p["worktrees"].as_array().into_iter().flatten())
            .find(|w| w["key"] == t.worktree["key"])
            .cloned()
            .ok_or("The worktree is gone")?;
        if view["taking_picture"] != true {
            break view;
        }
        if Instant::now() > deadline {
            return Err("The picture took too long".into());
        }
    };
    let taken = view["pictures"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| p["page"] == page.as_str() && p["at"].as_u64().unwrap_or(0) >= asked)
        .ok_or("The page did not open in time to picture it")?;
    let size = match args["size"].as_str() {
        Some("phone") if taken["phone"] == true => "phone",
        _ => "desktop",
    };
    let encoded: String = page
        .bytes()
        .map(|b| match b {
            b'/' | b'-' | b'_' | b'.' => char::from(b).to_string(),
            b if b.is_ascii_alphanumeric() => char::from(b).to_string(),
            b => format!("%{b:02X}"),
        })
        .collect();
    let (kind, bytes) = c.file(&format!("{}?page={encoded}&size={size}", t.path("picture")))?;
    Ok(json!({
        "worktree": describe(t),
        "url": view["url"],
        "page": page,
        "size": size,
        "status": taken["status"],
        "errors": taken["errors"],
        "image": {
            "type": "image",
            "mimeType": kind,
            "data": base64::engine::general_purpose::STANDARD.encode(bytes),
        },
    }))
}

fn lines(v: &Value) -> String {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|l| l.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

fn describe(t: &Target) -> String {
    format!(
        "{}/{}",
        t.project["label"].as_str().unwrap_or(""),
        t.worktree["label"].as_str().unwrap_or("")
    )
}

/// One line for agents that read only the text.
fn summary(tool: &str, v: &Value) -> String {
    match tool {
        "preview" => match v["state"].as_str() {
            Some("ready") => format!(
                "{} is ready at {}",
                v["worktree"].as_str().unwrap_or(""),
                v["url"].as_str().unwrap_or("")
            ),
            Some(s) => format!(
                "{} is {s}. Last lines:\n{}",
                v["worktree"].as_str().unwrap_or(""),
                v["excerpt"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|l| l.as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            ),
            None => v.to_string(),
        },
        "picture" => {
            let mut s = format!(
                "{} {} on a {}",
                v["worktree"].as_str().unwrap_or(""),
                v["page"].as_str().unwrap_or(""),
                v["size"].as_str().unwrap_or("")
            );
            if let Some(status) = v["status"].as_u64() {
                s.push_str(&format!(". It answered {status}"));
            }
            match v["errors"].as_array().map_or(0, Vec::len) {
                0 => s.push_str(", with no errors in the console."),
                _ => s.push_str(&format!(
                    ". Errors in the console:\n{}",
                    lines(&v["errors"])
                )),
            }
            s
        }
        "run" => format!(
            "{} {}{}\n{}",
            v["action"].as_str().unwrap_or(""),
            v["status"].as_str().unwrap_or(""),
            v["summary"]
                .as_str()
                .map(|s| format!(": {s}"))
                .unwrap_or_default(),
            v["last_lines"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|l| l.as_str())
                .collect::<Vec<_>>()
                .join("\n")
        ),
        "logs" => v["lines"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|l| l.as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => serde_json::to_string_pretty(v).unwrap_or_default(),
    }
}

const RECIPE_SHAPE: &str = r#"{ "steps": [ { "id": "web" (lowercase, digits, dashes), "folder": "apps/web" (relative, default "."), "command": {"type":"script","name":"dev"} or {"type":"exec","argv":["php","-S","127.0.0.1:$PORT"]}, "kind": "service" | "once", "ready": {"type":"address","path":"/health"?} | {"type":"port"} | {"type":"output","contains":"ready"} | {"type":"finished"} (once only), "needs": ["api"], "main": true (one service: the worktree's own address), "port": "auto" | {"fixed": 5432}, "when": {"type":"files_changed","files":["pnpm-lock.yaml"]} (once only), "env": {"NAME":"value","UNSET_ME":null} } ], "actions": [ { "id": "test", "folder": ".", "command": {...}, "needs": ["web"] } ] }. Each service gets PORT and HOST, and <OTHER>_URL and <OTHER>_PORT for the other services of its worktree."#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_agents() {
        assert_eq!(agent_name("claude-code"), "Claude Code");
        assert_eq!(agent_name("codex"), "Codex");
    }

    #[test]
    fn tools_have_schemas() {
        let t = tools();
        let names: Vec<&str> = t
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "list_projects",
                "preview",
                "picture",
                "stop",
                "run",
                "logs",
                "get_recipe",
                "change_recipe",
                "undo"
            ]
        );
        for x in t.as_array().unwrap() {
            assert_eq!(x["inputSchema"]["type"], "object");
        }
    }
}
