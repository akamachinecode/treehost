//! The API: one surface for the window, the CLI and agents (ADR-0001).
//!
//! It listens on 127.0.0.1 only, at a fixed port, and every `/api` request
//! carries the token from the owner-only token file. The Host header must name
//! this machine, which stops DNS rebinding. The window's page gets the token
//! written into it; cross-site pages cannot read it.

use crate::home::{Home, write_private};
use crate::scan;
use crate::settings::Settings;
use crate::store::{RunRecord, RunStatus, read_activity};
use crate::supervisor::{Handle, RecipeOutcome, Refusal};
use crate::view::WorktreeView;
use axum::extract::{Path as UrlPath, Query, Request, State as AxState};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use rust_embed::RustEmbed;
use serde::{Deserialize, Serialize};
use std::convert::Infallible;
use std::time::{Duration, Instant};
use tokio_stream::StreamExt;
use tokio_stream::wrappers::BroadcastStream;
use treehost_core::{Recipe, State, StepId};

#[derive(RustEmbed)]
#[folder = "../../ui/dist"]
struct Ui;

/// What clients read to find the service.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ServiceFile {
    /// The API's port on 127.0.0.1.
    pub port: u16,
    /// The service's process.
    pub pid: u32,
    /// Its version.
    pub version: String,
}

#[derive(Clone)]
struct App {
    sup: Handle,
    token: String,
    home: Home,
    port: u16,
}

/// Serves the API until the process ends. Fails when the port is taken,
/// which usually means the service already runs.
pub async fn serve(home: Home, sup: Handle, port: u16) -> std::io::Result<()> {
    let token = home.read_or_create_token()?;
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    let port = listener.local_addr()?.port();
    let file = ServiceFile {
        port,
        pid: std::process::id(),
        version: crate::VERSION.into(),
    };
    write_private(
        &home.service(),
        &serde_json::to_vec_pretty(&file).map_err(std::io::Error::other)?,
    )?;
    tracing::info!(port, "API listening on 127.0.0.1");
    axum::serve(
        listener,
        router(App {
            sup,
            token,
            home,
            port,
        }),
    )
    .await
}

fn router(app: App) -> Router {
    let api = Router::new()
        .route("/info", get(info))
        .route("/state", get(state))
        .route("/events", get(events))
        .route("/settings", get(get_settings).put(put_settings))
        .route("/activity", get(activity))
        .route("/rescan", post(rescan))
        .route("/proxy/trust", post(trust))
        .route("/projects/{p}/recipe", get(get_recipe).put(put_recipe))
        .route("/projects/{p}/recipe/undo", post(undo))
        .route("/projects/{p}/proposal", get(proposal))
        .route("/projects/{p}/dekit", get(dekit_import))
        .route("/projects/{p}/icon", get(project_icon))
        .route("/projects/{p}/folders", get(folders))
        .route("/projects/{p}/pages", put(put_pages))
        .route("/projects/{p}/worktrees/{w}", delete(remove))
        .route("/projects/{p}/worktrees/{w}/seen", post(seen))
        .route("/projects/{p}/worktrees/{w}/changes", get(changes))
        .route(
            "/projects/{p}/worktrees/{w}/picture",
            get(picture).post(take_picture),
        )
        .route("/projects/{p}/worktrees/{w}/start", post(start))
        .route("/projects/{p}/worktrees/{w}/stop", post(stop))
        .route("/projects/{p}/worktrees/{w}/restart", post(restart))
        .route("/projects/{p}/worktrees/{w}/preview", post(preview))
        .route("/projects/{p}/worktrees/{w}/keep", put(keep))
        .route("/projects/{p}/worktrees/{w}/actions/{a}", post(run_action))
        .route("/projects/{p}/worktrees/{w}/logs", get(logs))
        .route("/projects/{p}/worktrees/{w}/logs/stream", get(log_stream))
        .layer(middleware::from_fn_with_state(app.clone(), require_token));
    Router::new()
        .nest("/api", api)
        .fallback(get(ui))
        .layer(middleware::from_fn_with_state(app.clone(), check_host))
        .with_state(app)
}

// ---- guards -------------------------------------------------------------------

async fn check_host(AxState(app): AxState<App>, req: Request, next: Next) -> Response {
    let host = req
        .headers()
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .unwrap_or("");
    let name = host.rsplit_once(':').map_or(host, |(n, _)| n);
    let ok = matches!(
        name,
        "127.0.0.1" | "localhost" | "treehost.localhost" | "[::1]"
    );
    let port_ok = host.rsplit_once(':').is_none_or(|(_, p)| {
        p.parse::<u16>()
            .is_ok_and(|p| p == app.port || name == "treehost.localhost")
    });
    if !ok || !port_ok {
        return (StatusCode::FORBIDDEN, "Unknown host").into_response();
    }
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    res
}

async fn require_token(AxState(app): AxState<App>, req: Request, next: Next) -> Response {
    let given = req
        .headers()
        .get("x-treehost-token")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
        .or_else(|| {
            req.headers()
                .get(header::AUTHORIZATION)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.strip_prefix("Bearer "))
                .map(str::to_owned)
        })
        .or_else(|| {
            req.uri().query().and_then(|q| {
                q.split('&')
                    .find_map(|kv| kv.strip_prefix("token=").map(str::to_owned))
            })
        });
    if given
        .as_deref()
        .is_none_or(|g| !constant_time_eq(g.as_bytes(), app.token.as_bytes()))
    {
        return error(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "Missing or wrong token",
        );
    }
    // A cross-site request never carries the token, but refuse foreign origins too.
    if let Some(origin) = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|o| o.to_str().ok())
    {
        let host = origin.split("://").nth(1).unwrap_or("");
        let name = host.rsplit_once(':').map_or(host, |(n, _)| n);
        if !matches!(
            name,
            "127.0.0.1" | "localhost" | "treehost.localhost" | "tauri.localhost"
        ) && !origin.starts_with("tauri://")
        {
            return error(StatusCode::FORBIDDEN, "forbidden", "Foreign origin");
        }
    }
    next.run(req).await
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn who(headers: &HeaderMap) -> String {
    headers
        .get("x-treehost-client")
        .and_then(|v| v.to_str().ok())
        .map(|s| {
            s.chars()
                .filter(|c| !c.is_control())
                .take(60)
                .collect::<String>()
        })
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "api".into())
}

fn error(status: StatusCode, code: &str, message: &str) -> Response {
    (
        status,
        Json(serde_json::json!({ "code": code, "message": message })),
    )
        .into_response()
}

fn refusal(r: Refusal) -> Response {
    let status = match r.code {
        "not_found" => StatusCode::NOT_FOUND,
        "invalid" => StatusCode::UNPROCESSABLE_ENTITY,
        _ => StatusCode::SERVICE_UNAVAILABLE,
    };
    error(status, r.code, &r.message)
}

// ---- reading ------------------------------------------------------------------

async fn info(AxState(app): AxState<App>) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "version": crate::VERSION,
        "pid": std::process::id(),
        "home": app.home.root(),
        "exe": std::env::current_exe().ok(),
        "port": app.port,
    }))
}

/// Everything, with a tag: a program that asks again and again sends it back,
/// and gets an empty answer while nothing changed.
async fn state(AxState(app): AxState<App>, headers: HeaderMap) -> Response {
    // Before the snapshot: a change in between is sent twice, never missed.
    let tag = format!("\"{}\"", app.sup.version());
    let same = headers
        .get(header::IF_NONE_MATCH)
        .is_some_and(|v| v.as_bytes() == tag.as_bytes());
    let tag = [(header::ETAG, tag)];
    if same {
        return (StatusCode::NOT_MODIFIED, tag).into_response();
    }
    (tag, Json(app.sup.snapshot().await)).into_response()
}

async fn events(
    AxState(app): AxState<App>,
) -> Sse<impl tokio_stream::Stream<Item = Result<SseEvent, Infallible>>> {
    let rx = app.sup.subscribe();
    let first = app.sup.snapshot().await;
    let first = tokio_stream::once(Ok(SseEvent::default()
        .event("snapshot")
        .json_data(&first)
        .unwrap_or_default()));
    let sup = app.sup.clone();
    let rest = BroadcastStream::new(rx).then(move |u| {
        let sup = sup.clone();
        async move {
            match u {
                Ok(update) => {
                    let kind = serde_json::to_value(&update)
                        .ok()
                        .and_then(|v| v.get("type").and_then(|t| t.as_str()).map(str::to_owned))
                        .unwrap_or_else(|| "update".into());
                    Ok(SseEvent::default()
                        .event(kind)
                        .json_data(&update)
                        .unwrap_or_default())
                }
                // Missed updates: send everything again.
                Err(_) => Ok(SseEvent::default()
                    .event("snapshot")
                    .json_data(&sup.snapshot().await)
                    .unwrap_or_default()),
            }
        }
    });
    Sse::new(first.chain(rest)).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
}

async fn get_settings(AxState(app): AxState<App>) -> Json<Settings> {
    Json(app.sup.settings().await.unwrap_or_default())
}

async fn put_settings(AxState(app): AxState<App>, Json(s): Json<Settings>) -> Response {
    match app.sup.set_settings(s).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(r) => refusal(r),
    }
}

#[derive(Deserialize)]
struct Limit {
    limit: Option<usize>,
}

async fn activity(AxState(app): AxState<App>, Query(q): Query<Limit>) -> Response {
    let home = app.home.clone();
    let list =
        tokio::task::spawn_blocking(move || read_activity(&home, q.limit.unwrap_or(50).min(500)))
            .await
            .unwrap_or_default();
    Json(list).into_response()
}

/// Runs the trust steps; the system asks for the password in its own dialog.
async fn trust(AxState(app): AxState<App>) -> Response {
    let home = app.home.clone();
    let report = tokio::task::spawn_blocking(move || {
        let ca = crate::ca::Ca::load_or_create(&home)?;
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        Ok::<_, String>(crate::trust::trust(&ca.cert_path, &exe))
    })
    .await;
    match report {
        Ok(Ok(r)) => Json(r).into_response(),
        Ok(Err(e)) => error(StatusCode::INTERNAL_SERVER_ERROR, "failed", &e),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, "failed", &e.to_string()),
    }
}

async fn rescan(AxState(app): AxState<App>) -> StatusCode {
    app.sup.rescan();
    StatusCode::ACCEPTED
}

async fn find_project(app: &App, p: &str) -> Result<crate::view::ProjectView, Response> {
    app.sup
        .snapshot()
        .await
        .projects
        .into_iter()
        .find(|x| x.id == p || x.label == p)
        .ok_or_else(|| {
            error(
                StatusCode::NOT_FOUND,
                "not_found",
                &format!("No project “{p}”"),
            )
        })
}

async fn get_recipe(AxState(app): AxState<App>, UrlPath(p): UrlPath<String>) -> Response {
    match find_project(&app, &p).await {
        Ok(project) => Json(project.recipe).into_response(),
        Err(r) => r,
    }
}

#[derive(Deserialize)]
struct RecipeBody {
    recipe: Recipe,
    #[serde(default)]
    dry_run: bool,
}

async fn put_recipe(
    AxState(app): AxState<App>,
    headers: HeaderMap,
    UrlPath(p): UrlPath<String>,
    Json(b): Json<RecipeBody>,
) -> Response {
    match app
        .sup
        .set_recipe(&p, b.recipe, &who(&headers), b.dry_run)
        .await
    {
        Ok(outcome) => {
            let status = if outcome.saved || b.dry_run || outcome.problems.is_empty() {
                StatusCode::OK
            } else {
                StatusCode::UNPROCESSABLE_ENTITY
            };
            (status, Json::<RecipeOutcome>(outcome)).into_response()
        }
        Err(r) => refusal(r),
    }
}

#[derive(Deserialize, Default)]
struct UndoBody {
    change: Option<u64>,
}

async fn undo(
    AxState(app): AxState<App>,
    headers: HeaderMap,
    UrlPath(p): UrlPath<String>,
    body: Option<Json<UndoBody>>,
) -> Response {
    let change = body.map(|b| b.0.change).unwrap_or_default();
    match app.sup.undo(&p, change, &who(&headers)).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(r) => refusal(r),
    }
}

async fn proposal(AxState(app): AxState<App>, UrlPath(p): UrlPath<String>) -> Response {
    match find_project(&app, &p).await {
        Ok(project) => {
            let path = project.path.clone();
            let r = tokio::task::spawn_blocking(move || scan::propose(&path))
                .await
                .unwrap_or_default();
            Json(r).into_response()
        }
        Err(r) => r,
    }
}

/// The project's own icon, for its tile. An SVG cannot run scripts here.
async fn project_icon(AxState(app): AxState<App>, UrlPath(p): UrlPath<String>) -> Response {
    let project = match find_project(&app, &p).await {
        Ok(p) => p,
        Err(r) => return r,
    };
    let main = project.recipe.main_step().map(|s| s.folder.clone());
    let folders: Vec<String> = main
        .into_iter()
        .chain(project.recipe.steps.iter().map(|s| s.folder.clone()))
        .collect();
    let root = project.path.clone();
    let found = tokio::task::spawn_blocking(move || {
        let (path, mime) = crate::icon::find(&root, &folders)?;
        Some((std::fs::read(path).ok()?, mime))
    })
    .await
    .ok()
    .flatten();
    match found {
        Some((bytes, mime)) => (
            [
                (header::CONTENT_TYPE, mime),
                (header::CACHE_CONTROL, "private, max-age=600"),
                (
                    header::CONTENT_SECURITY_POLICY,
                    "default-src 'none'; style-src 'unsafe-inline'",
                ),
            ],
            bytes,
        )
            .into_response(),
        // Most projects have none, which is no error.
        None => (
            StatusCode::NO_CONTENT,
            [(header::CACHE_CONTROL, "private, max-age=600")],
        )
            .into_response(),
    }
}

/// The recipe the project's dekit.yaml gives, to offer it on the recipe page.
async fn dekit_import(AxState(app): AxState<App>, UrlPath(p): UrlPath<String>) -> Response {
    match find_project(&app, &p).await {
        Ok(project) => {
            let path = project.path.clone();
            match tokio::task::spawn_blocking(move || crate::dekit::import(&path)).await.ok().flatten() {
                Some(found) => Json(serde_json::json!({ "recipe": found.recipe, "file": found.file, "skipped": found.skipped })).into_response(),
                None => error(StatusCode::NOT_FOUND, "not_found", "No dekit task runs in this project"),
            }
        }
        Err(r) => r,
    }
}

#[derive(Serialize)]
struct FolderView {
    folder: String,
    name: Option<String>,
    scripts: std::collections::BTreeMap<String, String>,
}

async fn folders(AxState(app): AxState<App>, UrlPath(p): UrlPath<String>) -> Response {
    match find_project(&app, &p).await {
        Ok(project) => {
            let root = project.path.clone();
            let list = tokio::task::spawn_blocking(move || {
                scan::folders(&root)
                    .into_iter()
                    .map(|f| {
                        let pkg = scan::package(&root, &f);
                        FolderView {
                            name: pkg.as_ref().and_then(|p| p.name.clone()),
                            scripts: pkg.map(|p| p.scripts).unwrap_or_default(),
                            folder: f,
                        }
                    })
                    .collect::<Vec<_>>()
            })
            .await
            .unwrap_or_default();
            Json(list).into_response()
        }
        Err(r) => r,
    }
}

// ---- acting ---------------------------------------------------------------------

#[derive(Deserialize, Default)]
struct StepsBody {
    #[serde(default)]
    steps: Option<Vec<StepId>>,
    /// Every service, not only the main step.
    #[serde(default)]
    all: bool,
}

async fn targets_for(app: &App, p: &str, b: &StepsBody) -> Option<Vec<StepId>> {
    if b.all {
        let snap = app.sup.snapshot().await;
        let project = snap
            .projects
            .into_iter()
            .find(|x| x.id == p || x.label == p)?;
        return Some(
            project
                .recipe
                .steps
                .iter()
                .filter(|s| s.kind == treehost_core::Kind::Service)
                .map(|s| s.id.clone())
                .collect(),
        );
    }
    b.steps.clone()
}

async fn start(
    AxState(app): AxState<App>,
    headers: HeaderMap,
    UrlPath((p, w)): UrlPath<(String, String)>,
    body: Option<Json<StepsBody>>,
) -> Response {
    let b = body.map(|b| b.0).unwrap_or_default();
    let targets = targets_for(&app, &p, &b).await;
    match app.sup.start_steps(&p, &w, targets, &who(&headers)).await {
        Ok(()) => StatusCode::ACCEPTED.into_response(),
        Err(r) => refusal(r),
    }
}

async fn stop(
    AxState(app): AxState<App>,
    headers: HeaderMap,
    UrlPath((p, w)): UrlPath<(String, String)>,
    body: Option<Json<StepsBody>>,
) -> Response {
    let b = body.map(|b| b.0).unwrap_or_default();
    match app.sup.stop_steps(&p, &w, b.steps, &who(&headers)).await {
        Ok(()) => StatusCode::ACCEPTED.into_response(),
        Err(r) => refusal(r),
    }
}

async fn restart(
    AxState(app): AxState<App>,
    headers: HeaderMap,
    UrlPath((p, w)): UrlPath<(String, String)>,
    body: Option<Json<StepsBody>>,
) -> Response {
    let b = body.map(|b| b.0).unwrap_or_default();
    // Each step starts again once it has stopped; nothing waits here.
    match app.sup.restart_steps(&p, &w, b.steps, &who(&headers)).await {
        Ok(()) => StatusCode::ACCEPTED.into_response(),
        Err(r) => refusal(r),
    }
}

async fn worktree(app: &App, p: &str, w: &str) -> Option<WorktreeView> {
    let snap = app.sup.snapshot().await;
    let project = snap
        .projects
        .into_iter()
        .find(|x| x.id == p || x.label == p)?;
    project
        .worktrees
        .into_iter()
        .find(|x| x.key == w || x.label == w)
}

#[derive(Deserialize, Default)]
struct PreviewBody {
    step: Option<StepId>,
    #[serde(default)]
    wait: bool,
    timeout_seconds: Option<u64>,
}

#[derive(Serialize)]
struct PreviewOut {
    url: Option<String>,
    #[serde(flatten)]
    state: State,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    excerpt: Vec<String>,
}

/// Starts a worktree's main step (or `step`) and, with `wait`, answers once it
/// is ready or failed: what an agent calls to get an address.
async fn preview(
    AxState(app): AxState<App>,
    headers: HeaderMap,
    UrlPath((p, w)): UrlPath<(String, String)>,
    body: Option<Json<PreviewBody>>,
) -> Response {
    let b = body.map(|b| b.0).unwrap_or_default();
    let who = who(&headers);
    let step = match &b.step {
        Some(s) => s.clone(),
        None => match find_project(&app, &p).await {
            Ok(pr) => match pr.recipe.main_step() {
                Some(m) => m.id.clone(),
                None => {
                    return error(
                        StatusCode::UNPROCESSABLE_ENTITY,
                        "invalid",
                        "The recipe has no services yet",
                    );
                }
            },
            Err(r) => return r,
        },
    };
    if let Err(r) = app
        .sup
        .start_steps(&p, &w, Some(vec![step.clone()]), &who)
        .await
    {
        return refusal(r);
    }
    let deadline = Instant::now() + Duration::from_secs(b.timeout_seconds.unwrap_or(180).min(900));
    loop {
        let Some(view) = worktree(&app, &p, &w).await else {
            return error(StatusCode::NOT_FOUND, "not_found", "No such worktree");
        };
        let Some(inst) = view.instances.get(&step) else {
            return error(StatusCode::NOT_FOUND, "not_found", "No such step");
        };
        let settled = matches!(
            inst.state,
            State::Ready | State::Failed { .. } | State::Blocked { .. }
        );
        if !b.wait || settled || Instant::now() > deadline {
            let mut excerpt = inst.excerpt.clone();
            if let State::Blocked { by } = &inst.state {
                excerpt = view
                    .instances
                    .get(by)
                    .map(|i| i.excerpt.clone())
                    .unwrap_or_default();
            }
            return Json(PreviewOut {
                url: inst.url.clone(),
                state: inst.state.clone(),
                excerpt,
            })
            .into_response();
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

#[derive(Deserialize)]
struct KeepBody {
    keep: bool,
}

async fn keep(
    AxState(app): AxState<App>,
    UrlPath((p, w)): UrlPath<(String, String)>,
    Json(b): Json<KeepBody>,
) -> Response {
    match app.sup.keep_running(&p, &w, b.keep).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(r) => refusal(r),
    }
}

#[derive(Deserialize)]
struct PagesBody {
    pages: Vec<String>,
}

async fn put_pages(
    AxState(app): AxState<App>,
    UrlPath(p): UrlPath<String>,
    Json(b): Json<PagesBody>,
) -> Response {
    done(app.sup.set_pages(&p, b.pages).await)
}

async fn seen(AxState(app): AxState<App>, UrlPath((p, w)): UrlPath<(String, String)>) -> Response {
    done(app.sup.mark_looked(&p, &w).await)
}

async fn remove(
    AxState(app): AxState<App>,
    headers: HeaderMap,
    UrlPath((p, w)): UrlPath<(String, String)>,
) -> Response {
    done(app.sup.remove_worktree(&p, &w, &who(&headers)).await)
}

/// Everything a branch changes: its commits and its files.
async fn changes(
    AxState(app): AxState<App>,
    UrlPath((p, w)): UrlPath<(String, String)>,
) -> Response {
    let Some(view) = worktree(&app, &p, &w).await else {
        return error(StatusCode::NOT_FOUND, "not_found", "No such worktree");
    };
    match tokio::task::spawn_blocking(move || crate::work::changes(&view.path)).await {
        Ok(c) => Json(c).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, "failed", &e.to_string()),
    }
}

#[derive(Deserialize, Default)]
struct TakeBody {
    page: Option<String>,
}

async fn take_picture(
    AxState(app): AxState<App>,
    UrlPath((p, w)): UrlPath<(String, String)>,
    body: Option<Json<TakeBody>>,
) -> Response {
    let page = body.and_then(|b| b.0.page);
    done(app.sup.want_picture(&p, &w, page).await)
}

#[derive(Deserialize)]
struct PictureQuery {
    /// The page: `/` unless told.
    page: Option<String>,
    /// `phone`, or `desktop` unless told.
    size: Option<String>,
    /// `seen`: how it was when the user last looked.
    when: Option<String>,
}

/// What a worktree's page looks like.
async fn picture(
    AxState(app): AxState<App>,
    UrlPath((p, w)): UrlPath<(String, String)>,
    Query(q): Query<PictureQuery>,
) -> Response {
    let project = match find_project(&app, &p).await {
        Ok(p) => p,
        Err(r) => return r,
    };
    let Some(view) = project
        .worktrees
        .iter()
        .find(|x| x.key == w || x.label == w)
    else {
        return error(StatusCode::NOT_FOUND, "not_found", "No such worktree");
    };
    let page = q
        .page
        .or_else(|| project.pages.first().cloned())
        .unwrap_or_else(|| "/".into());
    let file = crate::camera::file(
        &app.home,
        &project.id,
        &view.key,
        &page,
        q.size.as_deref() == Some("phone"),
        q.when.as_deref() == Some("seen"),
    );
    match tokio::fs::read(&file).await {
        Ok(bytes) => (
            [
                (
                    header::CONTENT_TYPE,
                    crate::camera::mime(&bytes).unwrap_or("application/octet-stream"),
                ),
                // The window adds the picture's time to its address.
                (header::CACHE_CONTROL, "private, max-age=86400"),
            ],
            bytes,
        )
            .into_response(),
        Err(_) => error(StatusCode::NOT_FOUND, "not_found", "No picture yet"),
    }
}

fn done(r: Result<(), Refusal>) -> Response {
    match r {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(r) => refusal(r),
    }
}

#[derive(Deserialize, Default)]
struct RunBody {
    #[serde(default)]
    wait: bool,
    timeout_seconds: Option<u64>,
}

async fn run_action(
    AxState(app): AxState<App>,
    headers: HeaderMap,
    UrlPath((p, w, a)): UrlPath<(String, String, String)>,
    body: Option<Json<RunBody>>,
) -> Response {
    let b = body.map(|b| b.0).unwrap_or_default();
    let action = StepId::new(a);
    if let Err(r) = app
        .sup
        .run_action(&p, &w, action.clone(), &who(&headers))
        .await
    {
        return refusal(r);
    }
    let deadline =
        Instant::now() + Duration::from_secs(b.timeout_seconds.unwrap_or(1800).min(7200));
    loop {
        let run: Option<RunRecord> = worktree(&app, &p, &w)
            .await
            .and_then(|v| v.runs.get(&action).cloned());
        let done = run
            .as_ref()
            .is_some_and(|r| !matches!(r.status, RunStatus::Waiting | RunStatus::Running));
        if !b.wait || done || Instant::now() > deadline {
            return match run {
                Some(r) => Json(r).into_response(),
                None => StatusCode::ACCEPTED.into_response(),
            };
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
}

#[derive(Deserialize)]
struct LogQuery {
    step: Option<String>,
    action: Option<String>,
    lines: Option<usize>,
}

async fn log_path(
    app: &App,
    p: &str,
    w: &str,
    q: &LogQuery,
) -> Result<std::path::PathBuf, Response> {
    let snap = app.sup.snapshot().await;
    let project = snap
        .projects
        .into_iter()
        .find(|x| x.id == p || x.label == p)
        .ok_or_else(|| error(StatusCode::NOT_FOUND, "not_found", "No such project"))?;
    let wt = project
        .worktrees
        .iter()
        .find(|x| x.key == w || x.label == w)
        .ok_or_else(|| error(StatusCode::NOT_FOUND, "not_found", "No such worktree"))?;
    let name = match (&q.step, &q.action) {
        (Some(s), _) if project.recipe.step(&StepId::new(s.as_str())).is_some() => s.clone(),
        (_, Some(a)) if project.recipe.action(&StepId::new(a.as_str())).is_some() => {
            format!("action-{a}")
        }
        _ => {
            return Err(error(
                StatusCode::BAD_REQUEST,
                "invalid",
                "Name a step or an action of the recipe",
            ));
        }
    };
    Ok(app.home.log(&project.id, &wt.key, &name))
}

async fn logs(
    AxState(app): AxState<App>,
    UrlPath((p, w)): UrlPath<(String, String)>,
    Query(q): Query<LogQuery>,
) -> Response {
    let path = match log_path(&app, &p, &w, &q).await {
        Ok(p) => p,
        Err(r) => return r,
    };
    let n = q.lines.unwrap_or(200).min(5000);
    let lines = tokio::task::spawn_blocking(move || crate::logs::last_lines(&path, n))
        .await
        .unwrap_or_default();
    Json(serde_json::json!({ "lines": lines })).into_response()
}

async fn log_stream(
    AxState(app): AxState<App>,
    UrlPath((p, w)): UrlPath<(String, String)>,
    Query(q): Query<LogQuery>,
) -> Response {
    let path = match log_path(&app, &p, &w, &q).await {
        Ok(p) => p,
        Err(r) => return r,
    };
    let stream = async_stream(path);
    Sse::new(stream)
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
        .into_response()
}

/// Sends a log file's text as it grows: the end first, then what is appended.
fn async_stream(
    path: std::path::PathBuf,
) -> impl tokio_stream::Stream<Item = Result<SseEvent, Infallible>> {
    let (tx, rx) = tokio::sync::mpsc::channel::<String>(64);
    tokio::spawn(async move {
        let start = std::fs::metadata(&path)
            .map(|m| m.len().saturating_sub(64 * 1024))
            .unwrap_or(0);
        let mut offset = start;
        loop {
            let p = path.clone();
            let (text, next) =
                tokio::task::spawn_blocking(move || crate::logs::read_from(&p, offset))
                    .await
                    .unwrap_or((String::new(), offset));
            if next < offset && tx.send("\u{1b}c".into()).await.is_err() {
                return;
            }
            offset = next;
            if !text.is_empty() && tx.send(text).await.is_err() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
            if tx.is_closed() {
                return;
            }
        }
    });
    tokio_stream::wrappers::ReceiverStream::new(rx).map(|t| {
        Ok(SseEvent::default()
            .event("output")
            .json_data(&t)
            .unwrap_or_default())
    })
}

// ---- the window's page ------------------------------------------------------------

async fn ui(AxState(app): AxState<App>, uri: axum::http::Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    if path != "index.html"
        && let Some(file) = Ui::get(path)
    {
        let mime = mime_guess::from_path(path).first_or_octet_stream();
        let cache = if path.starts_with("assets/") {
            "public, max-age=31536000, immutable"
        } else {
            "no-cache"
        };
        return (
            [
                (header::CONTENT_TYPE, mime.as_ref().to_owned()),
                (header::CACHE_CONTROL, cache.to_owned()),
            ],
            file.data.into_owned(),
        )
            .into_response();
    }
    // Every other path is the app's: the page routes itself.
    match Ui::get("index.html") {
        Some(file) => {
            let html = String::from_utf8_lossy(&file.data).replace(
                "</head>",
                &format!("<meta name=\"treehost-token\" content=\"{}\"></head>", app.token),
            );
            (
                [
                    (header::CACHE_CONTROL, "no-store"),
                    (header::CONTENT_SECURITY_POLICY, "default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'"),
                ],
                Html(html),
            )
                .into_response()
        }
        None => Html("<!doctype html><title>Treehost</title><p>The UI is not built. Run <code>pnpm -C ui build</code>.</p>").into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_tokens() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"ab"));
    }
}
