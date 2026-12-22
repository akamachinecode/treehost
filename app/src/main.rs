//! Treehost's desktop app: a window and a tray (menu-bar) icon, both clients
//! of the background service (ADR-0002). Closing the window or quitting the
//! app never stops an app: the service runs them.
//!
//! On start it makes sure the service runs (installing it to start at login
//! the first time), then shows the service's own page in the window. Links to
//! apps open in the user's browser.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};
#[cfg(target_os = "macos")]
use tauri::RunEvent;
use tauri::image::Image;
use tauri::menu::{CheckMenuItemBuilder, MenuBuilder, MenuItemBuilder};
use tauri::tray::TrayIconBuilder;
use tauri::webview::NewWindowResponse;
use tauri::{AppHandle, Manager, Url, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tauri_plugin_notification::NotificationExt;
use treehost_service::api::ServiceFile;
use treehost_service::home::Home;

const TRAY: &str = "main";

fn main() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            show(app)
        }))
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                .title("Treehost")
                .inner_size(1280.0, 840.0)
                .min_inner_size(400.0, 420.0)
                .on_new_window(|url, _| {
                    open_in_browser(url.as_str());
                    NewWindowResponse::Deny
                })
                .on_navigation(|url| {
                    if is_ours(url) {
                        true
                    } else {
                        open_in_browser(url.as_str());
                        false
                    }
                })
                .build()?;
            tray(app.handle())?;
            let handle = app.handle().clone();
            std::thread::spawn(move || follow(handle));
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the window hides it; the tray brings it back.
            if let WindowEvent::CloseRequested { api, .. } = event {
                let _ = window.hide();
                api.prevent_close();
            }
        })
        .build(tauri::generate_context!())
        .expect("the app starts");
    app.run(|app, event| {
        #[cfg(target_os = "macos")]
        if let RunEvent::Reopen { .. } = event {
            show(app);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (app, event);
    });
}

/// Pages the window may show itself: its own and the service's.
fn is_ours(url: &Url) -> bool {
    match url.scheme() {
        "tauri" | "about" | "data" => true,
        "http" | "https" => matches!(
            url.host_str(),
            Some("127.0.0.1" | "localhost" | "treehost.localhost" | "tauri.localhost")
        ),
        _ => false,
    }
}

fn open_in_browser(url: &str) {
    if let Err(e) = tauri_plugin_opener::open_url(url, None::<&str>) {
        eprintln!("could not open {url}: {e}");
    }
}

fn show(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn tray(app: &AppHandle) -> tauri::Result<()> {
    let icon = Image::from_bytes(include_bytes!("../icons/tray.png"))?;
    TrayIconBuilder::with_id(TRAY)
        .icon(icon)
        .tooltip("Treehost")
        .menu(&menu(app, &[])?)
        .on_menu_event(|app, event| {
            let id = event.id().as_ref();
            match id {
                "open" => show(app),
                "quit" => app.exit(0),
                "login" => {
                    let auto = app.autolaunch();
                    let _ = if auto.is_enabled().unwrap_or(false) {
                        auto.disable()
                    } else {
                        auto.enable()
                    };
                    let _ = refresh_menu(app, &[]);
                }
                _ => {
                    if let Some(url) = id.strip_prefix("url:") {
                        open_in_browser(url);
                    }
                }
            }
        })
        .build(app)?;
    Ok(())
}

/// A running worktree in the tray menu.
#[derive(Clone, PartialEq)]
struct Running {
    name: String,
    url: String,
}

fn menu(app: &AppHandle, running: &[Running]) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    let mut m = MenuBuilder::new(app)
        .text("open", "Open Treehost")
        .separator();
    if running.is_empty() {
        m = m.item(
            &MenuItemBuilder::with_id("none", "Nothing running")
                .enabled(false)
                .build(app)?,
        );
    }
    for r in running.iter().take(12) {
        m = m.text(format!("url:{}", r.url), &r.name);
    }
    let login = app.autolaunch().is_enabled().unwrap_or(false);
    m.separator()
        .item(
            &CheckMenuItemBuilder::with_id("login", "Open at login")
                .checked(login)
                .build(app)?,
        )
        .separator()
        .text("quit", "Quit Treehost")
        .build()
}

fn refresh_menu(app: &AppHandle, running: &[Running]) -> tauri::Result<()> {
    if let Some(tray) = app.tray_by_id(TRAY) {
        tray.set_menu(Some(menu(app, running)?))?;
        let tip = match running.len() {
            0 => "Treehost".to_owned(),
            1 => "Treehost, 1 running".to_owned(),
            n => format!("Treehost, {n} running"),
        };
        tray.set_tooltip(Some(tip))?;
        #[cfg(target_os = "macos")]
        tray.set_title(if running.is_empty() {
            None
        } else {
            Some(running.len().to_string())
        })?;
    }
    Ok(())
}

/// Makes sure the service runs, shows its page, then keeps the tray current.
fn follow(app: AppHandle) {
    let home = Home::default_location();
    let Some((port, token)) = ensure_service(&home) else {
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.eval("document.getElementById('msg').textContent = 'Treehost’s service did not start. Run “treehost service” in a terminal to see why.'");
        }
        return;
    };
    if let (Some(w), Ok(url)) = (
        app.get_webview_window("main"),
        Url::parse(&format!("http://127.0.0.1:{port}/")),
    ) {
        let _ = w.navigate(url);
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(5)))
        .build()
        .into();
    let mut last: Option<Vec<Running>> = None;
    let mut summaries: Option<BTreeMap<String, Seen>> = None;
    let mut tag = String::new();
    loop {
        let snapshot = state(&agent, port, &token, &mut tag);
        // Say once when a worktree stops working; nothing else is worth a notification.
        if let Some(s) = &snapshot {
            let now = summaries_of(s);
            if let Some(before) = &summaries {
                for (key, w) in &now {
                    if w.failed && before.get(key).is_some_and(|b| !b.failed) {
                        let _ = app
                            .notification()
                            .builder()
                            .title(format!("{} didn’t start", w.name))
                            .body(w.why.as_deref().unwrap_or("Open Treehost to see why."))
                            .show();
                    }
                }
            }
            summaries = Some(now);
        }
        let running = snapshot.as_ref().map(running_of);
        if let Some(r) = running
            && last.as_ref() != Some(&r)
        {
            let app2 = app.clone();
            let r2 = r.clone();
            let _ = app.run_on_main_thread(move || {
                let _ = refresh_menu(&app2, &r2);
            });
            last = Some(r);
        }
        std::thread::sleep(Duration::from_secs(3));
    }
}

/// Everything, when something changed since the answer with this `tag`.
fn state(agent: &ureq::Agent, port: u16, token: &str, tag: &mut String) -> Option<Value> {
    let mut r = agent
        .get(&format!("http://127.0.0.1:{port}/api/state"))
        .header("X-Treehost-Token", token)
        .header("If-None-Match", tag.as_str())
        .call()
        .ok()?;
    if r.status() == 304 {
        return None;
    }
    let new = r
        .headers()
        .get("ETag")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let state = r.body_mut().read_json().ok()?;
    *tag = new;
    Some(state)
}

/// What a notification needs of a worktree.
struct Seen {
    name: String,
    failed: bool,
    why: Option<String>,
}

/// The cause of a worktree's failure, as a sentence: "web: port 3000 is
/// already in use".
fn why(w: &Value) -> Option<String> {
    w["instances"].as_object()?.iter().find_map(|(step, i)| {
        let cause = i["cause"].as_str()?;
        (i["state"] == "failed").then(|| format!("{step}: {cause}"))
    })
}

/// Each worktree, by key.
fn summaries_of(state: &Value) -> BTreeMap<String, Seen> {
    let mut out = BTreeMap::new();
    for p in state["projects"].as_array().into_iter().flatten() {
        let label = p["label"].as_str().unwrap_or("");
        for w in p["worktrees"].as_array().into_iter().flatten() {
            let name = if w["main"] == true {
                label.to_owned()
            } else {
                format!("{label} / {}", w["label"].as_str().unwrap_or(""))
            };
            let key = format!(
                "{}/{}",
                p["id"].as_str().unwrap_or(""),
                w["key"].as_str().unwrap_or("")
            );
            out.insert(
                key,
                Seen {
                    name,
                    failed: w["summary"] == "failed",
                    why: why(w),
                },
            );
        }
    }
    out
}

fn running_of(state: &Value) -> Vec<Running> {
    let mut out = Vec::new();
    for p in state["projects"].as_array().into_iter().flatten() {
        for w in p["worktrees"].as_array().into_iter().flatten() {
            if w["summary"] == "running"
                && let Some(url) = w["url"].as_str()
            {
                let label = p["label"].as_str().unwrap_or("");
                let name = if w["main"] == true {
                    label.to_owned()
                } else {
                    format!("{label} / {}", w["label"].as_str().unwrap_or(""))
                };
                out.push(Running {
                    name,
                    url: url.to_owned(),
                });
            }
        }
    }
    out
}

fn connect(home: &Home) -> Option<(u16, String)> {
    let file: ServiceFile = serde_json::from_slice(&std::fs::read(home.service()).ok()?).ok()?;
    let token = std::fs::read_to_string(home.token())
        .ok()?
        .trim()
        .to_owned();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(2)))
        .build()
        .into();
    agent
        .get(&format!("http://127.0.0.1:{}/api/info", file.port))
        .header("X-Treehost-Token", &token)
        .call()
        .ok()?;
    Some((file.port, token))
}

/// The `treehost` binary: beside this app (where the bundle puts it), else on the PATH.
fn cli() -> PathBuf {
    let name = if cfg!(windows) {
        "treehost.exe"
    } else {
        "treehost"
    };
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(PathBuf::from))
    {
        let p = dir.join(name);
        if p.is_file() {
            return p;
        }
    }
    PathBuf::from(name)
}

fn ensure_service(home: &Home) -> Option<(u16, String)> {
    if let Some(c) = connect(home) {
        return Some(c);
    }
    // First run: start at login from now on, and now.
    let installed = std::process::Command::new(cli())
        .arg("install")
        .env("TREEHOST_HOME", home.root())
        .output()
        .is_ok_and(|o| o.status.success());
    if !installed {
        let _ = std::process::Command::new(cli())
            .arg("service")
            .env("TREEHOST_HOME", home.root())
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(250));
        if let Some(c) = connect(home) {
            return Some(c);
        }
    }
    None
}
