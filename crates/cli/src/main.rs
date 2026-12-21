//! `treehost`: the CLI, the background service and the MCP server, in one
//! binary (ADR-0002).
//!
//! Inside a worktree's folder, commands act on that worktree:
//! `treehost open`, `treehost run test`, `treehost stop`.

mod client;
mod install;
mod mcp;

use clap::{Parser, Subcommand};
use client::{Client, Target};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::process::ExitCode;
use treehost_service::home::Home;
use treehost_service::settings::Settings;

#[derive(Parser)]
#[command(
    name = "treehost",
    version,
    about = "Every worktree gets an address that always works."
)]
struct Cli {
    /// Where Treehost keeps its files (default: the system's data folder).
    #[arg(long, env = "TREEHOST_HOME", global = true, hide = true)]
    home: Option<PathBuf>,
    /// Print JSON instead of text.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run the background service in this terminal.
    Service {
        /// The API's port on 127.0.0.1.
        #[arg(long)]
        port: Option<u16>,
    },
    /// What runs, project by project.
    Status,
    /// Start a worktree and open its address in the browser.
    Open {
        /// A worktree: `label`, `project/label` or `project`. Default: this folder's.
        worktree: Option<String>,
        /// A step other than the main one.
        #[arg(long)]
        step: Option<String>,
    },
    /// Start a worktree, wait until it is ready, and print its address.
    Preview {
        /// A worktree: `label`, `project/label` or `project`. Default: this folder's.
        worktree: Option<String>,
        /// A step other than the main one.
        #[arg(long)]
        step: Option<String>,
    },
    /// Start steps of a worktree (default: its main step and what it needs).
    Start {
        /// A worktree. Default: this folder's.
        worktree: Option<String>,
        /// Steps to start.
        #[arg(long = "step")]
        steps: Vec<String>,
        /// Every service.
        #[arg(long)]
        all: bool,
    },
    /// Stop a worktree, or some of its steps.
    Stop {
        /// A worktree. Default: this folder's.
        worktree: Option<String>,
        /// Steps to stop, with what waits for them.
        #[arg(long = "step")]
        steps: Vec<String>,
    },
    /// Restart what runs in a worktree.
    Restart {
        /// A worktree. Default: this folder's.
        worktree: Option<String>,
    },
    /// Run an action (tests, a build…) and wait for its result.
    Run {
        /// The action, as named in the recipe.
        action: String,
        /// A worktree. Default: this folder's.
        worktree: Option<String>,
    },
    /// Show a step's or an action's output.
    Logs {
        /// A step or an action.
        name: String,
        /// A worktree. Default: this folder's.
        worktree: Option<String>,
        /// How many lines.
        #[arg(short = 'n', long, default_value_t = 100)]
        lines: usize,
    },
    /// Show, check or change a project's recipe.
    Recipe {
        #[command(subcommand)]
        what: Option<RecipeCmd>,
        /// A project. Default: this folder's.
        #[arg(long, global = true)]
        project: Option<String>,
    },
    /// The folders Treehost looks for projects in.
    Folders {
        #[command(subcommand)]
        what: Option<FoldersCmd>,
    },
    /// Serve the Model Context Protocol over stdio, for coding agents.
    Mcp,
    /// Trust Treehost's certificates (and, on Linux, let it serve port 443). Asks for your password once.
    Trust,
    /// Start the service at login, and now.
    Install,
    /// Stop starting the service at login.
    Uninstall,
}

#[derive(Subcommand)]
enum RecipeCmd {
    /// Print the recipe as JSON.
    Show,
    /// Check a recipe file without saving it.
    Check {
        /// A JSON file.
        file: PathBuf,
    },
    /// Save a recipe file.
    Apply {
        /// A JSON file.
        file: PathBuf,
    },
    /// Undo the last change.
    Undo,
    /// Replace the recipe with the tasks dekit runs in this project.
    ImportDekit,
}

#[derive(Subcommand)]
enum FoldersCmd {
    /// List them.
    List,
    /// Add one.
    Add {
        /// The folder.
        path: PathBuf,
    },
    /// Remove one.
    Remove {
        /// The folder.
        path: PathBuf,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let home = cli
        .home
        .clone()
        .map(Home::at)
        .unwrap_or_else(Home::default_location);
    match run(cli, home) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli, home: Home) -> Result<ExitCode, String> {
    let json = cli.json;
    match cli.cmd {
        Cmd::Service { port } => service(home, port),
        Cmd::Mcp => mcp::serve(home),
        Cmd::Trust => {
            let ca = treehost_service::ca::Ca::load_or_create(&home)?;
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let report = treehost_service::trust::trust(&ca.cert_path, &exe);
            for d in &report.done {
                println!("✓ {d}");
            }
            for p in &report.problems {
                println!("✗ {p}");
            }
            if report.problems.is_empty() {
                println!("Restart the service to use port 443: treehost install");
            }
            Ok(if report.problems.is_empty() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            })
        }
        Cmd::Install => install::install(&home).map(|()| ExitCode::SUCCESS),
        Cmd::Uninstall => install::uninstall().map(|()| ExitCode::SUCCESS),
        Cmd::Folders { what } => {
            let c = Client::connect(&home, "cli")?;
            let mut settings: Settings =
                serde_json::from_value(c.get("/api/settings")?).map_err(|e| e.to_string())?;
            match what.unwrap_or(FoldersCmd::List) {
                FoldersCmd::List => {}
                FoldersCmd::Add { path } => {
                    let p = std::fs::canonicalize(&path)
                        .map_err(|e| format!("{}: {e}", path.display()))?;
                    if !settings.folders.contains(&p) {
                        settings.folders.push(p);
                    }
                    c.put(
                        "/api/settings",
                        &serde_json::to_value(&settings).map_err(|e| e.to_string())?,
                    )?;
                }
                FoldersCmd::Remove { path } => {
                    let p = std::fs::canonicalize(&path).unwrap_or(path);
                    settings.folders.retain(|f| f != &p);
                    c.put(
                        "/api/settings",
                        &serde_json::to_value(&settings).map_err(|e| e.to_string())?,
                    )?;
                }
            }
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&settings.folders).unwrap_or_default()
                );
            } else if settings.folders.is_empty() {
                println!("No folders yet. Add one with: treehost folders add ~/Repos");
            } else {
                for f in &settings.folders {
                    println!("{}", f.display());
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        Cmd::Status => {
            let c = Client::connect(&home, "cli")?;
            let state = c.get("/api/state")?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&state).unwrap_or_default()
                );
            } else {
                print_status(&state);
            }
            Ok(ExitCode::SUCCESS)
        }
        Cmd::Open { worktree, step } => preview(&home, worktree, step, true, json),
        Cmd::Preview { worktree, step } => preview(&home, worktree, step, false, json),
        Cmd::Start {
            worktree,
            steps,
            all,
        } => {
            let c = Client::connect(&home, "cli")?;
            let t = c.target(worktree.as_deref())?;
            let body = if steps.is_empty() {
                json!({ "all": all })
            } else {
                json!({ "steps": steps })
            };
            c.post(&t.path("start"), &body)?;
            println!("Starting {}", t.describe());
            Ok(ExitCode::SUCCESS)
        }
        Cmd::Stop { worktree, steps } => {
            let c = Client::connect(&home, "cli")?;
            let t = c.target(worktree.as_deref())?;
            let body = if steps.is_empty() {
                json!({})
            } else {
                json!({ "steps": steps })
            };
            c.post(&t.path("stop"), &body)?;
            println!("Stopping {}", t.describe());
            Ok(ExitCode::SUCCESS)
        }
        Cmd::Restart { worktree } => {
            let c = Client::connect(&home, "cli")?;
            let t = c.target(worktree.as_deref())?;
            c.post(&t.path("restart"), &json!({}))?;
            println!("Restarted {}", t.describe());
            Ok(ExitCode::SUCCESS)
        }
        Cmd::Run { action, worktree } => {
            let c = Client::connect(&home, "cli")?;
            let t = c.target(worktree.as_deref())?;
            eprintln!("Running {action} in {}…", t.describe());
            let r = c.post(
                &t.path(&format!("actions/{action}")),
                &json!({ "wait": true }),
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&r).unwrap_or_default());
            } else {
                for l in r["last_lines"].as_array().into_iter().flatten() {
                    println!("{}", l.as_str().unwrap_or(""));
                }
                let status = r["status"].as_str().unwrap_or("?");
                let summary = r["summary"]
                    .as_str()
                    .map(|s| format!(" · {s}"))
                    .unwrap_or_default();
                let note = r["note"]
                    .as_str()
                    .map(|s| format!(" · {s}"))
                    .unwrap_or_default();
                println!("\n{action}: {status}{summary}{note}");
            }
            Ok(if r["status"] == "passed" {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            })
        }
        Cmd::Logs {
            name,
            worktree,
            lines,
        } => {
            let c = Client::connect(&home, "cli")?;
            let t = c.target(worktree.as_deref())?;
            let is_action = t.project["recipe"]["actions"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|a| a["id"] == name.as_str());
            let q = if is_action {
                format!("action={name}")
            } else {
                format!("step={name}")
            };
            let r = c.get(&format!("{}?{q}&lines={lines}", t.path("logs")))?;
            for l in r["lines"].as_array().into_iter().flatten() {
                println!("{}", l.as_str().unwrap_or(""));
            }
            Ok(ExitCode::SUCCESS)
        }
        Cmd::Recipe { what, project } => recipe(&home, what.unwrap_or(RecipeCmd::Show), project),
    }
}

fn service(home: Home, port: Option<u16>) -> Result<ExitCode, String> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .with_writer(std::io::stderr)
        .init();
    let rt = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
    rt.block_on(async move {
        std::fs::create_dir_all(home.root()).map_err(|e| e.to_string())?;
        let settings = Settings::load(&home);
        let port = port.unwrap_or(settings.api_port);
        let sup = treehost_service::supervisor::Handle::start(home.clone(), settings).await;
        tokio::spawn(treehost_service::proxy::run(
            home.clone(),
            sup.clone(),
            port,
        ));
        tokio::spawn(treehost_service::camera::run(home.clone(), sup.clone()));
        tokio::select! {
            r = treehost_service::api::serve(home.clone(), sup, port) => r.map_err(|e| {
                if e.kind() == std::io::ErrorKind::AddrInUse {
                    format!("Port {port} is taken: is Treehost's service already running?")
                } else {
                    e.to_string()
                }
            }),
            _ = tokio::signal::ctrl_c() => Ok(()),
        }
    })?;
    // The apps keep running; the next service adopts them.
    Ok(ExitCode::SUCCESS)
}

fn preview(
    home: &Home,
    worktree: Option<String>,
    step: Option<String>,
    open: bool,
    json_out: bool,
) -> Result<ExitCode, String> {
    let c = Client::connect(home, "cli")?;
    let t = c.target(worktree.as_deref())?;
    if !json_out {
        eprintln!("Starting {}…", t.describe());
    }
    let mut body = json!({ "wait": true });
    if let Some(s) = step {
        body["step"] = Value::String(s);
    }
    let r = c.post(&t.path("preview"), &body)?;
    if json_out {
        println!("{}", serde_json::to_string_pretty(&r).unwrap_or_default());
    }
    let state = r["state"].as_str().unwrap_or("");
    if state != "ready" {
        if !json_out {
            for l in r["excerpt"].as_array().into_iter().flatten() {
                eprintln!("  {}", l.as_str().unwrap_or(""));
            }
            let what = match state {
                "failed" => "did not start",
                "blocked" => "did not start: a step it needs failed",
                _ => "is still starting",
            };
            eprintln!("{} {what}", t.describe());
        }
        return Ok(ExitCode::FAILURE);
    }
    let url = r["url"].as_str().unwrap_or("").to_owned();
    if !json_out {
        println!("{url}");
    }
    if open && !url.is_empty() {
        open_url(&url);
    }
    Ok(ExitCode::SUCCESS)
}

fn recipe(home: &Home, what: RecipeCmd, project: Option<String>) -> Result<ExitCode, String> {
    let c = Client::connect(home, "cli")?;
    let p = match project {
        Some(p) => p,
        None => c.target(None)?.project["id"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
    };
    let base = format!("/api/projects/{p}/recipe");
    let read = |file: &PathBuf| -> Result<Value, String> {
        let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))
    };
    let report = |r: &Value| -> ExitCode {
        let problems = r["problems"].as_array().cloned().unwrap_or_default();
        for pr in &problems {
            println!("✗ {}", pr["message"].as_str().unwrap_or(""));
        }
        let cols: Vec<String> = r["columns"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|c| {
                c.as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|s| s.as_str())
                    .collect::<Vec<_>>()
                    .join(" + ")
            })
            .collect();
        if !cols.is_empty() {
            println!("Start order: {}", cols.join(" → "));
        }
        if r["saved"] == true {
            println!("Saved: {}", r["summary"].as_str().unwrap_or(""));
        } else if problems.is_empty() {
            println!("No problems: {}", r["summary"].as_str().unwrap_or(""));
        }
        if problems.is_empty() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        }
    };
    match what {
        RecipeCmd::Show => {
            println!(
                "{}",
                serde_json::to_string_pretty(&c.get(&base)?).unwrap_or_default()
            );
            Ok(ExitCode::SUCCESS)
        }
        RecipeCmd::Check { file } => {
            let r = c.put(&base, &json!({ "recipe": read(&file)?, "dry_run": true }))?;
            Ok(report(&r))
        }
        RecipeCmd::Apply { file } => {
            let r = c.put(&base, &json!({ "recipe": read(&file)?, "dry_run": false }))?;
            Ok(report(&r))
        }
        RecipeCmd::ImportDekit => {
            let found = c.get(&format!("/api/projects/{p}/dekit"))?;
            let mut recipe = found["recipe"].clone();
            let current = c.get(&base)?;
            recipe["actions"] = current["actions"].clone();
            println!("From {}", found["file"].as_str().unwrap_or(""));
            let r = c.put(&base, &json!({ "recipe": recipe, "dry_run": false }))?;
            Ok(report(&r))
        }
        RecipeCmd::Undo => {
            c.post(&format!("{base}/undo"), &json!({}))?;
            println!("Undone");
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn print_status(state: &Value) {
    let projects = state["projects"].as_array().cloned().unwrap_or_default();
    if projects.is_empty() {
        println!("No projects yet. Add a folder with: treehost folders add ~/Repos");
        return;
    }
    for p in projects {
        println!("{}", p["label"].as_str().unwrap_or(""));
        for w in p["worktrees"].as_array().into_iter().flatten() {
            let summary = w["summary"].as_str().unwrap_or("off");
            let dot = match summary {
                "running" => "●",
                "starting" => "◐",
                "failed" => "✗",
                _ => "○",
            };
            let url = if summary == "off" {
                String::new()
            } else {
                w["url"].as_str().unwrap_or("").to_owned()
            };
            println!("  {dot} {:<28} {url}", w["label"].as_str().unwrap_or(""));
        }
    }
}

fn open_url(url: &str) {
    #[cfg(target_os = "macos")]
    let r = std::process::Command::new("open").arg(url).status();
    #[cfg(all(unix, not(target_os = "macos")))]
    let r = std::process::Command::new("xdg-open").arg(url).status();
    #[cfg(windows)]
    let r = std::process::Command::new("cmd")
        .args(["/c", "start", "", url])
        .status();
    if r.is_err() {
        eprintln!("Open {url} in your browser");
    }
}

impl Target {
    fn describe(&self) -> String {
        let p = self.project["label"].as_str().unwrap_or("");
        let w = self.worktree["label"].as_str().unwrap_or("");
        if w == "main" {
            p.to_owned()
        } else {
            format!("{p}/{w}")
        }
    }
}
