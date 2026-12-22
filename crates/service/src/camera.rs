//! Pictures of every worktree: what each branch looks like, kept while it is off.
//!
//! When a worktree's main step gets ready, and again when its code changes, the
//! service opens its pages in a browser this computer already has, out of
//! sight, and takes a picture at two sizes: a desktop and a phone. Along the
//! way it notes what the page answered and the errors it logged.
//!
//! The camera's requests carry [`MARK`] in their user agent: the proxy never
//! starts an app for them, nor counts them as activity, so pictures do not keep
//! a worktree running.

use crate::home::Home;
use crate::procs;
use crate::settings::Settings;
use crate::store::{Picture, now};
use crate::supervisor::{Handle, PictureJob};
use crate::view::CameraView;
use base64::Engine;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

/// What the camera adds to its browser's user agent.
pub const MARK: &str = "TreehostCamera";

/// How long a page may take to load: a first visit makes many dev servers compile.
const LOAD: Duration = Duration::from_secs(40);
/// How long to wait, after it loaded, for its requests to end.
const SETTLE: Duration = Duration::from_secs(5);
/// How long without open requests counts as settled.
const QUIET: Duration = Duration::from_millis(500);
/// How long the browser stays open without work.
const LINGER: Duration = Duration::from_secs(15);
/// How many of a page's errors are kept.
const ERRORS: usize = 5;

/// A browser that can take pictures.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// Its name, for people.
    pub name: String,
    /// Its program.
    pub path: PathBuf,
    /// Firefox can only take one plain picture of a page.
    firefox: bool,
}

/// Takes the pictures the supervisor asks for, one worktree at a time.
pub async fn run(home: Home, sup: Handle) {
    end_leftover(&home);
    let mut found: Option<Found> = None;
    let mut looked: Option<Instant> = None;
    let mut browser: Option<Browser> = None;
    let mut enabled = false;
    loop {
        tokio::time::sleep(Duration::from_millis(1000)).await;
        let on = sup.settings().await.is_some_and(|s: Settings| s.pictures);
        if on != enabled || (found.is_none() && looked.is_none_or(|t| t.elapsed().as_secs() > 60)) {
            enabled = on;
            looked = Some(Instant::now());
            found = tokio::task::spawn_blocking(find_browser)
                .await
                .ok()
                .flatten();
            sup.set_camera(CameraView {
                browser: found.as_ref().map(|f| f.name.clone()),
            })
            .await;
        }
        let Some(f) = found.clone().filter(|_| enabled) else {
            browser = None;
            continue;
        };
        let Some(job) = sup.next_picture().await else {
            if browser.as_ref().is_some_and(|b| b.used.elapsed() > LINGER) {
                browser = None;
            }
            continue;
        };
        let result = if f.firefox {
            firefox(&f.path, &home, &job).await
        } else {
            chromium(&mut browser, &f, &home, &job).await
        };
        if let Err(e) = &result {
            tracing::info!(url = %job.url, error = %e, "no picture");
            // A browser in a bad state does not get a second page.
            browser = None;
        }
        sup.picture_taken(job, result).await;
    }
}

/// Which file holds a picture of a page: `seen` is how it was when the user
/// last looked.
pub fn file(
    home: &Home,
    project: &str,
    worktree: &str,
    page: &str,
    phone: bool,
    seen: bool,
) -> PathBuf {
    let id = crate::git::id_for(Path::new(page));
    let size = if phone { "phone" } else { "desktop" };
    let when = if seen { "-seen" } else { "" };
    home.pictures(project, worktree)
        .join(format!("{id}-{size}{when}"))
}

/// A picture's type, from its first bytes.
pub fn mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG") {
        Some("image/png")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else {
        None
    }
}

/// Saves a new picture. The one it replaces is kept as "when you last looked"
/// when the user has looked since it was taken.
fn save(
    home: &Home,
    job: &PictureJob,
    page: &str,
    phone: bool,
    bytes: &[u8],
) -> Result<(), String> {
    let path = file(home, &job.project, &job.worktree, page, phone, false);
    let was_seen = job
        .before
        .iter()
        .any(|p| p.page == page && p.at <= job.seen_at);
    if was_seen && path.exists() {
        let seen = file(home, &job.project, &job.worktree, page, phone, true);
        std::fs::rename(&path, seen).map_err(|e| e.to_string())?;
    }
    crate::home::write_private(&path, bytes).map_err(|e| e.to_string())
}

/// The record that goes with a page's picture.
fn record(job: &PictureJob, page: &str, phone: bool) -> Picture {
    let before = job.before.iter().find(|p| p.page == page);
    Picture {
        page: page.to_owned(),
        at: now(),
        commit: job.commit.clone(),
        phone,
        // The picture from when the user last looked, if this one replaced it.
        seen_at: before.and_then(|b| {
            if b.at <= job.seen_at {
                Some(b.at)
            } else {
                b.seen_at
            }
        }),
        status: None,
        errors: Vec::new(),
    }
}

// ---- Chrome and its family ----------------------------------------------------

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// A browser out of sight, driven through its DevTools protocol.
struct Browser {
    child: tokio::process::Child,
    socket: Socket,
    next: u64,
    pin: Option<String>,
    agent: String,
    profile: PathBuf,
    used: Instant,
    page: Page,
}

/// What a page has done so far.
#[derive(Default)]
struct Page {
    session: String,
    frame: String,
    loaded: bool,
    open: HashSet<String>,
    quiet_since: Option<Instant>,
    status: Option<u16>,
    errors: Vec<String>,
    dialog: bool,
}

impl Drop for Browser {
    fn drop(&mut self) {
        // The whole group: a browser is several processes.
        if let Some(pid) = self.child.id() {
            procs::kill(pid);
        }
        let _ = std::fs::remove_dir_all(&self.profile);
    }
}

/// Ends a browser that outlived the service that opened it.
fn end_leftover(home: &Home) {
    let dir = home.camera();
    if let Some((pid, started)) = crate::home::read_json::<(u32, u64)>(&dir.join("browser.json"))
        && procs::start_time(pid) == Some(started)
    {
        procs::kill(pid);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

async fn chromium(
    slot: &mut Option<Browser>,
    found: &Found,
    home: &Home,
    job: &PictureJob,
) -> Result<Vec<Picture>, String> {
    // The certificate's key changes with every run of the proxy.
    if slot.as_ref().is_none_or(|b| b.pin != job.pin) {
        *slot = None;
        *slot = Some(Browser::open(&found.path, home, job.pin.clone()).await?);
    }
    let browser = slot.as_mut().expect("just opened");
    let all = LOAD * job.pages.len() as u32 + Duration::from_secs(20);
    let taken = tokio::time::timeout(all, browser.worktree(home, job))
        .await
        .map_err(|_| "The page took too long".to_owned())?;
    browser.used = Instant::now();
    taken
}

impl Browser {
    async fn open(program: &Path, home: &Home, pin: Option<String>) -> Result<Browser, String> {
        let dir = home.camera();
        let profile = dir.join(format!("profile-{}", now()));
        std::fs::create_dir_all(&profile).map_err(|e| e.to_string())?;
        // On Unix a shell stands by: it ends the browser when our end of its
        // input closes, however this service ends.
        #[cfg(unix)]
        let mut c = {
            let mut c = tokio::process::Command::new("/bin/sh");
            c.args(["-c", "\"$0\" \"$@\" & read _; kill $!"])
                .arg(program)
                .stdin(Stdio::piped());
            c
        };
        #[cfg(not(unix))]
        let mut c = {
            let mut c = tokio::process::Command::new(program);
            c.stdin(Stdio::null());
            c
        };
        c.args([
            "--headless",
            "--remote-debugging-port=0",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-extensions",
            "--disable-sync",
            "--disable-background-networking",
            "--disable-component-update",
            "--mute-audio",
            // Never ask for the keychain or the wallet.
            "--use-mock-keychain",
            "--password-store=basic",
        ])
        .arg(format!("--user-data-dir={}", profile.display()));
        if let Some(pin) = &pin {
            // Our own certificate, by its key, whether or not the system trusts it.
            c.arg(format!("--ignore-certificate-errors-spki-list={pin}"));
        }
        c.arg("about:blank")
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(unix)]
        c.process_group(0);
        #[cfg(windows)]
        c.creation_flags(0x0800_0000);
        let mut child = c.spawn().map_err(|e| format!("The browser: {e}"))?;
        if let Some(pid) = child.id() {
            let started = procs::start_time(pid).unwrap_or(0);
            let _ = crate::home::write_json(&dir.join("browser.json"), &(pid, started));
        }
        let stderr = child.stderr.take().ok_or("The browser has no output")?;
        let mut lines = BufReader::new(stderr).lines();
        let address = tokio::time::timeout(Duration::from_secs(20), async {
            while let Ok(Some(line)) = lines.next_line().await {
                if let Some(a) = line.strip_prefix("DevTools listening on ") {
                    return Some(a.trim().to_owned());
                }
            }
            None
        })
        .await
        .ok()
        .flatten()
        .ok_or("The browser did not start")?;
        // Keep reading, or a full pipe would stop the browser.
        tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
        let (socket, _) = tokio_tungstenite::connect_async(address.as_str())
            .await
            .map_err(|e| format!("The browser did not answer: {e}"))?;
        let mut b = Browser {
            child,
            socket,
            next: 0,
            pin,
            agent: String::new(),
            profile,
            used: Instant::now(),
            page: Page::default(),
        };
        let v = b.call("Browser.getVersion", json!({})).await?;
        let agent = v["userAgent"].as_str().unwrap_or("Mozilla/5.0");
        b.agent = format!("{} {MARK}", agent.replace("HeadlessChrome", "Chrome"));
        Ok(b)
    }

    /// Pictures of every page of a worktree, in a session of their own.
    async fn worktree(&mut self, home: &Home, job: &PictureJob) -> Result<Vec<Picture>, String> {
        let context = self
            .call("Target.createBrowserContext", json!({}))
            .await?
            .get("browserContextId")
            .cloned()
            .unwrap_or_default();
        let taken = self.pages(home, job, &context).await;
        let _ = self
            .call(
                "Target.disposeBrowserContext",
                json!({ "browserContextId": context }),
            )
            .await;
        taken
    }

    async fn pages(
        &mut self,
        home: &Home,
        job: &PictureJob,
        context: &Value,
    ) -> Result<Vec<Picture>, String> {
        let mut out = Vec::new();
        let mut problem = None;
        for page in &job.pages {
            match self.one(home, job, page, context).await {
                Ok(p) => out.push(p),
                Err(e) => problem = Some(e),
            }
        }
        match problem {
            Some(e) if out.is_empty() => Err(e),
            _ => Ok(out),
        }
    }

    async fn one(
        &mut self,
        home: &Home,
        job: &PictureJob,
        page: &str,
        context: &Value,
    ) -> Result<Picture, String> {
        self.page = Page::default();
        let target = self
            .call(
                "Target.createTarget",
                json!({ "url": "about:blank", "browserContextId": context }),
            )
            .await?["targetId"]
            .clone();
        let session = self
            .call(
                "Target.attachToTarget",
                json!({ "targetId": target, "flatten": true }),
            )
            .await?["sessionId"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        self.page.session = session;
        for domain in ["Page.enable", "Network.enable", "Runtime.enable"] {
            self.call(domain, json!({})).await?;
        }
        let agent = self.agent.clone();
        self.call(
            "Emulation.setUserAgentOverride",
            json!({ "userAgent": agent }),
        )
        .await?;
        // One look for every picture, so two branches can be compared.
        self.call(
            "Emulation.setEmulatedMedia",
            json!({ "features": [
                { "name": "prefers-color-scheme", "value": "light" },
                { "name": "prefers-reduced-motion", "value": "reduce" },
            ]}),
        )
        .await?;
        let _ = self
            .call("Emulation.setScrollbarsHidden", json!({ "hidden": true }))
            .await;
        self.size(1280, 800, 1.25, false).await?;
        let url = format!("{}{}", job.url.trim_end_matches('/'), page);
        let r = self.call("Page.navigate", json!({ "url": url })).await?;
        if let Some(e) = r["errorText"].as_str() {
            return Err(format!("The page did not open: {e}"));
        }
        self.page.frame = r["frameId"].as_str().unwrap_or_default().to_owned();
        self.until(LOAD, |p| p.loaded).await?;
        self.settle().await?;
        let mut picture = record(job, page, true);
        let desktop = self.shoot().await?;
        picture.status = self.page.status;
        picture.errors = self.page.errors.clone();
        self.size(390, 844, 1.5, true).await?;
        self.settle().await?;
        let phone = self.shoot().await?;
        let _ = self
            .call("Target.closeTarget", json!({ "targetId": target }))
            .await;
        save(home, job, page, false, &desktop)?;
        save(home, job, page, true, &phone)?;
        Ok(picture)
    }

    async fn size(
        &mut self,
        width: u32,
        height: u32,
        scale: f64,
        mobile: bool,
    ) -> Result<(), String> {
        self.call(
            "Emulation.setDeviceMetricsOverride",
            json!({ "width": width, "height": height, "deviceScaleFactor": scale, "mobile": mobile }),
        )
        .await
        .map(|_| ())
    }

    async fn shoot(&mut self) -> Result<Vec<u8>, String> {
        let r = self
            .call(
                "Page.captureScreenshot",
                json!({ "format": "webp", "quality": 82 }),
            )
            .await?;
        base64::engine::general_purpose::STANDARD
            .decode(r["data"].as_str().unwrap_or_default())
            .map_err(|e| e.to_string())
    }

    /// Waits until no request has been open for a moment. A page that never
    /// stops asking gets its picture anyway.
    async fn settle(&mut self) -> Result<(), String> {
        self.page.quiet_since = self.page.open.is_empty().then(Instant::now);
        match self
            .until(SETTLE, |p| {
                p.quiet_since.is_some_and(|t| t.elapsed() >= QUIET)
            })
            .await
        {
            Err(e) if e == TOO_LONG => Ok(()),
            r => r,
        }
    }

    async fn until(&mut self, limit: Duration, done: impl Fn(&Page) -> bool) -> Result<(), String> {
        let deadline = Instant::now() + limit;
        while !done(&self.page) {
            if Instant::now() > deadline {
                return Err(TOO_LONG.into());
            }
            if let Ok(m) = tokio::time::timeout(Duration::from_millis(100), self.message()).await {
                m?;
            }
            if std::mem::take(&mut self.page.dialog) {
                // An alert would hold the page for ever.
                self.call("Page.handleJavaScriptDialog", json!({ "accept": true }))
                    .await?;
            }
        }
        Ok(())
    }

    /// Sends a command and waits for its answer, noting events on the way.
    async fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.next += 1;
        let id = self.next;
        let mut m = json!({ "id": id, "method": method, "params": params });
        if !self.page.session.is_empty()
            && !method.starts_with("Target.")
            && !method.starts_with("Browser.")
        {
            m["sessionId"] = json!(self.page.session);
        }
        self.socket
            .send(Message::text(m.to_string()))
            .await
            .map_err(|e| e.to_string())?;
        let answer = async {
            loop {
                if let Some(v) = self.message().await?
                    && v["id"] == json!(id)
                {
                    return match v.get("error") {
                        Some(e) => Err(format!(
                            "{method}: {}",
                            e["message"].as_str().unwrap_or("failed")
                        )),
                        None => Ok(v["result"].clone()),
                    };
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(20), answer)
            .await
            .map_err(|_| format!("{method}: {TOO_LONG}"))?
    }

    /// Reads one message: answers are returned, events are noted.
    async fn message(&mut self) -> Result<Option<Value>, String> {
        let text = match self.socket.next().await {
            Some(Ok(Message::Text(t))) => t,
            Some(Ok(_)) => return Ok(None),
            Some(Err(e)) => return Err(e.to_string()),
            None => return Err("The browser closed".into()),
        };
        let v: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        if v.get("id").is_some() {
            return Ok(Some(v));
        }
        if v["sessionId"].as_str() == Some(&self.page.session) {
            self.page
                .note(v["method"].as_str().unwrap_or(""), &v["params"]);
        }
        Ok(None)
    }
}

const TOO_LONG: &str = "The page took too long";

impl Page {
    fn note(&mut self, method: &str, p: &Value) {
        match method {
            "Page.loadEventFired" => self.loaded = true,
            "Page.javascriptDialogOpening" => self.dialog = true,
            "Network.requestWillBeSent" => {
                // Streams stay open on purpose.
                if !matches!(
                    p["type"].as_str(),
                    Some("EventSource" | "WebSocket" | "Ping")
                ) {
                    self.open
                        .insert(p["requestId"].as_str().unwrap_or("").to_owned());
                    self.quiet_since = None;
                }
            }
            "Network.loadingFinished" | "Network.loadingFailed" => {
                self.open.remove(p["requestId"].as_str().unwrap_or(""));
                if self.open.is_empty() {
                    self.quiet_since = Some(Instant::now());
                }
            }
            "Network.responseReceived" => {
                let status = p["response"]["status"].as_u64().unwrap_or(0) as u16;
                if p["response"]["mimeType"].as_str() == Some("text/event-stream") {
                    self.open.remove(p["requestId"].as_str().unwrap_or(""));
                    if self.open.is_empty() {
                        self.quiet_since = Some(Instant::now());
                    }
                }
                if p["type"].as_str() == Some("Document")
                    && (self.frame.is_empty() || p["frameId"].as_str() == Some(&self.frame))
                {
                    self.status = Some(status);
                } else if status >= 500 {
                    let url = p["response"]["url"].as_str().unwrap_or("");
                    self.error(format!("{} answered {status}", path_of(url)));
                }
            }
            "Runtime.exceptionThrown" => {
                let d = &p["exceptionDetails"];
                let text = d["exception"]["description"]
                    .as_str()
                    .or_else(|| d["text"].as_str())
                    .unwrap_or("An error");
                self.error(text.to_owned());
            }
            "Runtime.consoleAPICalled" if p["type"].as_str() == Some("error") => {
                let words: Vec<String> = p["args"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|a| match &a["value"] {
                        Value::Null => a["description"].as_str().map(str::to_owned),
                        Value::String(s) => Some(s.clone()),
                        other => Some(other.to_string()),
                    })
                    .collect();
                self.error(words.join(" "));
            }
            _ => {}
        }
    }

    /// Keeps the first line of an error, once.
    fn error(&mut self, text: String) {
        let line: String = text
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("")
            .trim()
            .chars()
            .take(200)
            .collect();
        if !line.is_empty() && self.errors.len() < ERRORS && !self.errors.contains(&line) {
            self.errors.push(line);
        }
    }
}

/// `/api/orders` from `https://api.shop.localhost:8443/api/orders?page=2`.
fn path_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let path = rest.find('/').map_or("/", |i| &rest[i..]);
    path.split(['?', '#']).next().unwrap_or(path)
}

// ---- Firefox ------------------------------------------------------------------

/// Firefox takes one picture of one page and leaves. It keeps its own list of
/// trusted certificates, so it goes to the app's port and not to its address.
async fn firefox(program: &Path, home: &Home, job: &PictureJob) -> Result<Vec<Picture>, String> {
    let port = job.port.ok_or("The app has no port")?;
    let dir = home.camera().join(format!("firefox-{}", now()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for page in &job.pages {
        let shot = dir.join("shot.png");
        let mut c = tokio::process::Command::new(program);
        c.args(["--headless", "--no-remote", "--profile"])
            .arg(&dir)
            .args(["--window-size=1280,800", "--screenshot"])
            .arg(&shot)
            .arg(format!("http://127.0.0.1:{port}{page}"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let done = tokio::time::timeout(LOAD, c.status()).await;
        if let Ok(Ok(_)) = done
            && let Ok(bytes) = std::fs::read(&shot)
        {
            save(home, job, page, false, &bytes)?;
            out.push(record(job, page, false));
            let _ = std::fs::remove_file(&shot);
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    if out.is_empty() {
        return Err("Firefox took no picture".into());
    }
    Ok(out)
}

// ---- finding a browser ----------------------------------------------------------

/// The best browser on this computer for taking pictures. `TREEHOST_BROWSER`
/// names one, or `none`.
pub fn find_browser() -> Option<Found> {
    let found = |name: &str, path: PathBuf| Found {
        name: name.to_owned(),
        firefox: name == "Firefox",
        path,
    };
    if let Some(p) = std::env::var_os("TREEHOST_BROWSER") {
        let p = PathBuf::from(p);
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        return p.is_file().then(|| {
            found(
                if name.to_lowercase().contains("firefox") {
                    "Firefox"
                } else {
                    &name
                },
                p,
            )
        });
    }
    candidates()
        .into_iter()
        .find(|(_, p)| p.is_file())
        .map(|(n, p)| found(n, p))
}

fn candidates() -> Vec<(&'static str, PathBuf)> {
    let mut list: Vec<(&'static str, PathBuf)> = Vec::new();
    let mut firefox: Vec<PathBuf> = Vec::new();
    let home = dirs::home_dir().unwrap_or_default();
    #[cfg(target_os = "macos")]
    {
        for apps in [PathBuf::from("/Applications"), home.join("Applications")] {
            for (name, bin) in [
                ("Google Chrome", "Google Chrome"),
                ("Chromium", "Chromium"),
                ("Microsoft Edge", "Microsoft Edge"),
                ("Brave Browser", "Brave Browser"),
                ("Vivaldi", "Vivaldi"),
            ] {
                list.push((name, apps.join(format!("{name}.app/Contents/MacOS/{bin}"))));
            }
            firefox.push(apps.join("Firefox.app/Contents/MacOS/firefox"));
        }
    }
    #[cfg(windows)]
    {
        for var in ["ProgramFiles", "ProgramFiles(x86)", "LocalAppData"] {
            let Some(base) = std::env::var_os(var).map(PathBuf::from) else {
                continue;
            };
            for (name, bin) in [
                ("Google Chrome", "Google/Chrome/Application/chrome.exe"),
                ("Microsoft Edge", "Microsoft/Edge/Application/msedge.exe"),
                (
                    "Brave Browser",
                    "BraveSoftware/Brave-Browser/Application/brave.exe",
                ),
            ] {
                list.push((name, base.join(bin)));
            }
            firefox.push(base.join("Mozilla Firefox/firefox.exe"));
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let mut dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
        dirs.extend(["/usr/bin", "/usr/local/bin"].map(PathBuf::from));
        for (name, bin) in [
            ("Google Chrome", "google-chrome-stable"),
            ("Google Chrome", "google-chrome"),
            ("Chromium", "chromium"),
            ("Chromium", "chromium-browser"),
            ("Microsoft Edge", "microsoft-edge-stable"),
            ("Brave Browser", "brave-browser"),
            ("Vivaldi", "vivaldi-stable"),
        ] {
            list.extend(dirs.iter().map(|d| (name, d.join(bin))));
        }
        firefox.extend(dirs.iter().map(|d| d.join("firefox")));
    }
    // The browsers that Playwright and Puppeteer download for tests.
    list.extend(downloaded(&home).into_iter().map(|p| ("Chromium", p)));
    list.extend(firefox.into_iter().map(|p| ("Firefox", p)));
    list
}

fn downloaded(home: &Path) -> Vec<PathBuf> {
    let mut caches = vec![
        home.join(".cache/ms-playwright"),
        home.join("Library/Caches/ms-playwright"),
        home.join(".cache/puppeteer/chrome"),
    ];
    if let Some(d) = dirs::data_local_dir() {
        caches.push(d.join("ms-playwright"));
    }
    const INSIDE: &[&str] = &[
        "chrome",
        "chrome.exe",
        "Chromium.app/Contents/MacOS/Chromium",
        "Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing",
    ];
    let list = |dir: &Path| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .map(|e| e.path())
            .collect();
        v.sort();
        v.reverse(); // the newest version first
        v
    };
    let mut out = Vec::new();
    for cache in caches {
        for version in list(&cache) {
            let name = version
                .file_name()
                .map(|n| n.to_string_lossy().into_owned());
            // Not "chromium_headless_shell-…" nor "firefox-…".
            if !name.is_some_and(|n| {
                n.starts_with("chromium-")
                    || n.starts_with("linux-")
                    || n.starts_with("mac")
                    || n.starts_with("win")
            }) {
                continue;
            }
            for folder in list(&version) {
                out.extend(
                    INSIDE
                        .iter()
                        .map(|i| folder.join(i))
                        .filter(|p| p.is_file()),
                );
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_what_a_page_does() {
        let mut p = Page {
            frame: "F".into(),
            ..Default::default()
        };
        p.note(
            "Network.requestWillBeSent",
            &json!({ "requestId": "1", "type": "Document" }),
        );
        p.note(
            "Network.requestWillBeSent",
            &json!({ "requestId": "2", "type": "EventSource" }),
        );
        assert!(p.quiet_since.is_none());
        p.note("Network.responseReceived", &json!({ "requestId": "1", "type": "Document", "frameId": "F", "response": { "status": 500, "url": "https://shop.localhost/" } }));
        p.note("Network.loadingFinished", &json!({ "requestId": "1" }));
        // The event stream does not count.
        assert!(p.quiet_since.is_some());
        assert_eq!(p.status, Some(500));
        assert!(p.errors.is_empty());

        p.note("Network.responseReceived", &json!({ "requestId": "3", "type": "Fetch", "frameId": "F", "response": { "status": 502, "url": "https://api.shop.localhost:8443/orders?page=2" } }));
        let thrown = json!({ "exceptionDetails": { "text": "Uncaught", "exception": { "description": "TypeError: x is undefined\n    at a.js:1" } } });
        p.note("Runtime.exceptionThrown", &thrown);
        p.note("Runtime.exceptionThrown", &thrown);
        p.note(
            "Runtime.consoleAPICalled",
            &json!({ "type": "error", "args": [{ "value": "bad" }, { "value": 3 }] }),
        );
        p.note(
            "Runtime.consoleAPICalled",
            &json!({ "type": "log", "args": [{ "value": "hello" }] }),
        );
        assert_eq!(
            p.errors,
            ["/orders answered 502", "TypeError: x is undefined", "bad 3"]
        );
    }

    #[test]
    fn tells_picture_types_apart() {
        assert_eq!(mime(b"\x89PNG\r\n"), Some("image/png"));
        assert_eq!(mime(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(mime(b"<html>"), None);
    }

    #[test]
    fn paths_of_addresses() {
        assert_eq!(path_of("https://a.localhost:1/x/y?z#q"), "/x/y");
        assert_eq!(path_of("https://a.localhost"), "/");
    }
}
