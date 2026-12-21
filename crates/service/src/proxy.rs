//! The proxy: `https://<step>.<worktree>.<project>.localhost` for every
//! worktree, with Treehost's own certificates (ADR-0001).
//!
//! An address whose app is off starts it. A browser gets a page that shows
//! the steps coming up and reloads into the app; other requests wait until
//! the app is ready. Every request counts as activity, so idle worktrees stop.

use crate::ca::{Ca, Resolver};
use crate::home::Home;
use crate::supervisor::{Handle, Route};
use crate::view::ProxyView;
use bytes::Bytes;
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::header::{self, HeaderValue};
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode, Uri, Version};
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::{TokioExecutor, TokioIo};
use hyper_util::server::conn::auto;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;
use treehost_core::State;

type Body = BoxBody<Bytes, hyper::Error>;

/// Ports tried when the one in the settings cannot be used: 443 needs a
/// permission on Linux that `treehost trust` gives.
const FALLBACK_PORTS: &[u16] = &[8443, 9443, 10443];
/// How long a request that is not a page load waits for its app.
const HOLD: Duration = Duration::from_secs(60);
/// The path the starting page asks about its app.
const STATUS_PATH: &str = "/.well-known/treehost/status";
const START_PATH: &str = "/.well-known/treehost/start";

struct Shared {
    sup: Handle,
    client: Client<HttpConnector, Incoming>,
    api_port: u16,
    port: u16,
}

/// Runs the proxy for as long as the service runs, starting and stopping it
/// when the settings change.
pub async fn run(home: Home, sup: Handle, api_port: u16) {
    let ca = match Ca::load_or_create(&home) {
        Ok(ca) => Arc::new(ca),
        Err(e) => {
            sup.set_proxy(ProxyView {
                problem: Some(format!("Could not make the certificate authority: {e}")),
                ..Default::default()
            })
            .await;
            return;
        }
    };
    let resolver = match Resolver::new(ca.clone()) {
        Ok(r) => Arc::new(r),
        Err(e) => {
            sup.set_proxy(ProxyView {
                problem: Some(e),
                ..Default::default()
            })
            .await;
            return;
        }
    };
    let mut running: Option<(u16, u16, Vec<JoinHandle<()>>)> = None; // (wanted, actual, tasks)
    let mut last_trust_check = Instant::now() - Duration::from_secs(3600);
    let mut trusted = false;
    loop {
        let settings = sup.snapshot().await.settings;
        if last_trust_check.elapsed() > Duration::from_secs(30) {
            let path = ca.cert_path.clone();
            trusted = tokio::task::spawn_blocking(move || crate::trust::is_trusted(&path))
                .await
                .unwrap_or(false);
            last_trust_check = Instant::now();
        }
        let wanted = settings.proxy.then_some(settings.proxy_port);
        let current = running.as_ref().map(|(w, _, _)| *w);
        if wanted != current {
            if let Some((_, _, tasks)) = running.take() {
                for t in tasks {
                    t.abort();
                }
            }
            match wanted {
                None => {
                    sup.set_proxy(ProxyView {
                        ca_file: Some(ca.cert_path.clone()),
                        trusted,
                        ..Default::default()
                    })
                    .await
                }
                Some(port) => match listen(port, resolver.clone(), sup.clone(), api_port).await {
                    Ok((actual, taken, tasks)) => {
                        tracing::info!(port = actual, "proxy listening");
                        let problem = (actual != port).then(|| {
                            if taken {
                                format!("Another program already serves port {port}, so addresses use port {actual}.")
                            } else {
                                format!("Port {port} needs a permission this system does not give yet; addresses use port {actual}. Run “treehost trust” once to fix it.")
                            }
                        });
                        sup.set_proxy(ProxyView {
                            running: true,
                            port: Some(actual),
                            pin: Some(resolver.pin()),
                            trusted,
                            problem,
                            ca_file: Some(ca.cert_path.clone()),
                        })
                        .await;
                        running = Some((port, actual, tasks));
                    }
                    Err(e) => {
                        sup.set_proxy(ProxyView {
                            problem: Some(e),
                            ca_file: Some(ca.cert_path.clone()),
                            trusted,
                            ..Default::default()
                        })
                        .await;
                        running = None;
                    }
                },
            }
        } else if let Some((w, actual, _)) = &running {
            // Keep the trust state fresh.
            let snap_proxy = sup.snapshot().await.proxy;
            if snap_proxy.trusted != trusted {
                let problem = (*actual != *w)
                    .then(|| snap_proxy.problem.clone())
                    .flatten();
                sup.set_proxy(ProxyView {
                    running: true,
                    port: Some(*actual),
                    pin: Some(resolver.pin()),
                    trusted,
                    problem,
                    ca_file: Some(ca.cert_path.clone()),
                })
                .await;
            }
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

/// Whether a program already answers on this port. A bind alone does not tell:
/// on macOS, 127.0.0.1 can be bound while another program (a system-wide
/// proxy) listens on every address, and would take its requests away.
async fn is_served(port: u16) -> bool {
    for host in ["127.0.0.1", "::1"] {
        let attempt = tokio::net::TcpStream::connect((host, port));
        if let Ok(Ok(_)) = tokio::time::timeout(Duration::from_millis(500), attempt).await {
            return true;
        }
    }
    false
}

/// Listens on `wanted`, else on the first fallback port that is free. Also
/// returns whether another program had `wanted`.
async fn listen(
    wanted: u16,
    resolver: Arc<Resolver>,
    sup: Handle,
    api_port: u16,
) -> Result<(u16, bool, Vec<JoinHandle<()>>), String> {
    let mut tried = Vec::new();
    let mut taken = false;
    for port in
        std::iter::once(wanted).chain(FALLBACK_PORTS.iter().copied().filter(|p| *p != wanted))
    {
        if is_served(port).await {
            taken |= port == wanted;
            tried.push(format!("{port}: another program serves it"));
            continue;
        }
        match TcpListener::bind(("127.0.0.1", port)).await {
            Ok(v4) => {
                // ring has no post-quantum key exchange; for a proxy on 127.0.0.1 that is
                // fine, and it builds everywhere without a C toolchain.
                #[allow(deprecated)]
                let provider = rustls::crypto::ring::default_provider();
                let mut cfg = rustls::ServerConfig::builder_with_provider(Arc::new(provider))
                    .with_safe_default_protocol_versions()
                    .map_err(|e| e.to_string())?
                    .with_no_client_auth()
                    .with_cert_resolver(resolver.clone());
                cfg.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
                let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(cfg));
                let client = Client::builder(TokioExecutor::new())
                    .pool_idle_timeout(Duration::from_secs(30))
                    .build(HttpConnector::new());
                let shared = Arc::new(Shared {
                    sup: sup.clone(),
                    client,
                    api_port,
                    port,
                });
                let mut tasks = vec![tokio::spawn(accept(v4, acceptor.clone(), shared.clone()))];
                if let Ok(v6) = TcpListener::bind(("::1", port)).await {
                    tasks.push(tokio::spawn(accept(v6, acceptor, shared)));
                }
                return Ok((port, taken, tasks));
            }
            Err(e) => tried.push(format!("{port}: {e}")),
        }
    }
    Err(format!("The proxy could not listen: {}", tried.join("; ")))
}

async fn accept(listener: TcpListener, acceptor: tokio_rustls::TlsAcceptor, shared: Arc<Shared>) {
    loop {
        let Ok((tcp, peer)) = listener.accept().await else {
            continue;
        };
        let acceptor = acceptor.clone();
        let shared = shared.clone();
        tokio::spawn(async move {
            let Ok(tls) = acceptor.accept(tcp).await else {
                return;
            };
            let svc = service_fn(move |req| {
                let shared = shared.clone();
                async move { Ok::<_, Infallible>(handle(shared, req, peer).await) }
            });
            let _ = auto::Builder::new(TokioExecutor::new())
                .serve_connection_with_upgrades(TokioIo::new(tls), svc)
                .await;
        });
    }
}

fn host_of(req: &Request<Incoming>) -> String {
    let h = req
        .uri()
        .authority()
        .map(|a| a.host().to_owned())
        .or_else(|| {
            req.headers()
                .get(header::HOST)
                .and_then(|h| h.to_str().ok())
                .map(|h| h.rsplit_once(':').map_or(h, |(n, _)| n).to_owned())
        })
        .unwrap_or_default();
    h.trim_end_matches('.').to_ascii_lowercase()
}

async fn handle(shared: Arc<Shared>, req: Request<Incoming>, peer: SocketAddr) -> Response<Body> {
    let host = host_of(&req);
    if host == "treehost.localhost" {
        return forward(&shared, req, shared.api_port, peer).await;
    }
    let agent = req
        .headers()
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let camera = agent.contains(crate::camera::MARK);
    // A person at a browser: what they open counts as looked at.
    let person = is_page_load(&req)
        && !agent.contains("Headless")
        && req
            .headers()
            .get("sec-fetch-dest")
            .is_none_or(|d| d == "document");
    if !camera {
        shared.sup.touch(&host);
    }
    let Some(route) = shared.sup.resolve(&host).await else {
        return unknown(&shared, &host).await;
    };
    if camera {
        // Pictures are of what runs: they never start anything.
        return match route.port {
            Some(port) => forward(&shared, req, port, peer).await,
            None => text(StatusCode::SERVICE_UNAVAILABLE, "not running"),
        };
    }
    let path = req.uri().path().to_owned();
    if path == STATUS_PATH {
        return status(&shared, &route).await;
    }
    if path == START_PATH && req.method() == Method::POST {
        let _ = shared
            .sup
            .start_steps(
                &route.project,
                &route.worktree,
                Some(vec![route.step.clone()]),
                "you",
            )
            .await;
        return text(StatusCode::ACCEPTED, "starting");
    }
    if let Some(port) = route.port {
        if person {
            shared.sup.looked(&route.project, &route.worktree);
        }
        return forward(&shared, req, port, peer).await;
    }
    let failed = matches!(route.state, State::Failed { .. } | State::Blocked { .. });
    // Off, done, or on its way down: start it (a stopping app starts again once down).
    if !failed
        && !matches!(route.state, State::Waiting | State::Starting | State::Ready)
        && let Err(e) = shared
            .sup
            .start_steps(
                &route.project,
                &route.worktree,
                Some(vec![route.step.clone()]),
                "you",
            )
            .await
    {
        return page(
            StatusCode::SERVICE_UNAVAILABLE,
            &host,
            &route,
            Some(&e.message),
        );
    }
    if is_page_load(&req) {
        return page(StatusCode::SERVICE_UNAVAILABLE, &host, &route, None);
    }
    if failed {
        return text(
            StatusCode::BAD_GATEWAY,
            &format!(
                "{} failed to start; open {host} in a browser to see why",
                route.step
            ),
        );
    }
    // Hold the request until the app is ready.
    let deadline = Instant::now() + HOLD;
    while Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(200)).await;
        match shared.sup.resolve(&host).await {
            Some(r) if r.port.is_some() => {
                return forward(&shared, req, r.port.unwrap_or_default(), peer).await;
            }
            Some(r) if matches!(r.state, State::Failed { .. } | State::Blocked { .. }) => {
                return text(
                    StatusCode::BAD_GATEWAY,
                    &format!("{} failed to start", r.step),
                );
            }
            None => break,
            _ => {}
        }
    }
    let mut res = text(StatusCode::SERVICE_UNAVAILABLE, "still starting");
    res.headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from_static("5"));
    res
}

fn is_page_load(req: &Request<Incoming>) -> bool {
    req.method() == Method::GET
        && req
            .headers()
            .get(header::ACCEPT)
            .and_then(|a| a.to_str().ok())
            .is_some_and(|a| a.contains("text/html"))
        && !req.headers().contains_key(header::UPGRADE)
}

const HOP: &[&str] = &[
    "connection",
    "keep-alive",
    "proxy-connection",
    "transfer-encoding",
    "te",
    "trailer",
    "upgrade",
    "proxy-authorization",
    "proxy-authenticate",
];

async fn forward(
    shared: &Shared,
    mut req: Request<Incoming>,
    port: u16,
    peer: SocketAddr,
) -> Response<Body> {
    let upgrade = req.headers().contains_key(header::UPGRADE);
    let client_upgrade = upgrade.then(|| hyper::upgrade::on(&mut req));
    let host_header = req.headers().get(header::HOST).cloned().or_else(|| {
        let a = req.uri().authority()?;
        HeaderValue::from_str(a.as_str()).ok()
    });
    let pq = req
        .uri()
        .path_and_query()
        .map_or("/", |p| p.as_str())
        .to_owned();
    let (mut parts, body) = req.into_parts();
    parts.uri = match format!("http://127.0.0.1:{port}{pq}").parse::<Uri>() {
        Ok(u) => u,
        Err(_) => return text(StatusCode::BAD_REQUEST, "bad path"),
    };
    parts.version = Version::HTTP_11;
    let upgrade_value = parts.headers.get(header::UPGRADE).cloned();
    for h in HOP {
        parts.headers.remove(*h);
    }
    if let Some(u) = upgrade_value.filter(|_| upgrade) {
        parts.headers.insert(header::UPGRADE, u);
        parts
            .headers
            .insert(header::CONNECTION, HeaderValue::from_static("upgrade"));
    }
    if let Some(h) = host_header {
        parts.headers.insert(header::HOST, h.clone());
        parts.headers.insert("x-forwarded-host", h);
    }
    parts
        .headers
        .insert("x-forwarded-proto", HeaderValue::from_static("https"));
    if let Ok(v) = HeaderValue::from_str(&peer.ip().to_string()) {
        parts.headers.insert("x-forwarded-for", v);
    }
    let _ = shared.port;
    let res = match shared
        .client
        .request(Request::from_parts(parts, body))
        .await
    {
        Ok(r) => r,
        Err(e) => {
            tracing::debug!(port, error = %e, "upstream");
            return text(
                StatusCode::BAD_GATEWAY,
                &format!("The app on port {port} did not answer"),
            );
        }
    };
    let mut res = res;
    if res.status() == StatusCode::SWITCHING_PROTOCOLS {
        if let Some(client_upgrade) = client_upgrade {
            let server_upgrade = hyper::upgrade::on(&mut res);
            tokio::spawn(async move {
                if let (Ok(a), Ok(b)) = (client_upgrade.await, server_upgrade.await) {
                    let _ =
                        tokio::io::copy_bidirectional(&mut TokioIo::new(a), &mut TokioIo::new(b))
                            .await;
                }
            });
        }
        return res.map(|b| b.boxed());
    }
    for h in HOP {
        res.headers_mut().remove(*h);
    }
    res.map(|b| b.boxed())
}

fn full(status: StatusCode, content_type: &'static str, body: String) -> Response<Body> {
    let mut r = Response::new(
        Full::new(Bytes::from(body))
            .map_err(|never| match never {})
            .boxed(),
    );
    *r.status_mut() = status;
    r.headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

fn text(status: StatusCode, s: &str) -> Response<Body> {
    full(status, "text/plain; charset=utf-8", format!("{s}\n"))
}

async fn status(shared: &Shared, route: &Route) -> Response<Body> {
    let snap = shared.sup.snapshot().await;
    let Some(p) = snap.projects.iter().find(|p| p.id == route.project) else {
        return text(StatusCode::NOT_FOUND, "gone");
    };
    let Some(w) = p.worktrees.iter().find(|w| w.key == route.worktree) else {
        return text(StatusCode::NOT_FOUND, "gone");
    };
    let needed = treehost_core::order::plan(&p.recipe, std::slice::from_ref(&route.step))
        .unwrap_or_default();
    let steps: Vec<serde_json::Value> = needed
        .iter()
        .flatten()
        .filter_map(|id| {
            let i = w.instances.get(id)?;
            Some(serde_json::json!({ "id": id, "state": serde_json::to_value(&i.state).ok()?.get("state") }))
        })
        .collect();
    let me = w.instances.get(&route.step);
    let mut excerpt: Vec<String> = Vec::new();
    for id in needed.iter().flatten() {
        if let Some(i) = w.instances.get(id)
            && !i.excerpt.is_empty()
        {
            excerpt = i.excerpt.clone();
            break;
        }
    }
    let body = serde_json::json!({
        "state": me.and_then(|i| serde_json::to_value(&i.state).ok()).and_then(|v| v.get("state").cloned()),
        "steps": steps,
        "excerpt": excerpt,
    });
    full(StatusCode::OK, "application/json", body.to_string())
}

async fn unknown(shared: &Shared, host: &str) -> Response<Body> {
    let snap = shared.sup.snapshot().await;
    let mut items = String::new();
    for p in &snap.projects {
        for w in &p.worktrees {
            if let Some(url) = &w.url {
                let name = if w.main {
                    p.label.clone()
                } else {
                    format!("{}/{}", p.label, w.label)
                };
                items.push_str(&format!(
                    "<li><a href=\"{}\">{}</a> <span>{}</span></li>",
                    esc(url),
                    esc(url.trim_start_matches("https://")),
                    esc(&name)
                ));
            }
        }
    }
    let body = format!(
        "<h1>No app at {}</h1><p>Treehost serves these addresses:</p><ul>{items}</ul><p><a href=\"https://treehost.localhost{}\">Open Treehost</a></p>",
        esc(host),
        port_suffix(shared.port)
    );
    full(
        StatusCode::NOT_FOUND,
        "text/html; charset=utf-8",
        shell("No app here", &body, ""),
    )
}

fn port_suffix(port: u16) -> String {
    if port == 443 {
        String::new()
    } else {
        format!(":{port}")
    }
}

/// The page a browser sees while an app starts, or when it failed.
fn page(status: StatusCode, host: &str, route: &Route, error: Option<&str>) -> Response<Body> {
    let failed = matches!(route.state, State::Failed { .. } | State::Blocked { .. });
    let title = if failed {
        format!("{} did not start", route.step)
    } else {
        format!("Starting {}", route.worktree_label)
    };
    let body = format!(
        r#"<h1 id="title">{}</h1>
<p class="sub">{}</p>
<ol id="steps"></ol>
<pre id="excerpt" hidden></pre>
<p id="error">{}</p>
<p><button id="retry" hidden>Try again</button></p>"#,
        esc(&title),
        esc(host),
        esc(error.unwrap_or(""))
    );
    let script = format!(
        r#"const S={status:?},T={start:?};
let last=Date.now();
const words={{off:"",waiting:"waiting",starting:"starting…",ready:"ready",done:"done",failed:"failed",blocked:"waiting for a step that failed",stopping:"stopping"}};
async function tick(){{
  try{{
    const r=await fetch(S,{{cache:"no-store"}}); const s=await r.json();
    if(s.state==="ready"){{location.reload();return}}
    document.getElementById("steps").innerHTML=s.steps.map(x=>`<li class="${{x.state}}"><span class="dot"></span>${{x.id}}<em>${{words[x.state]||""}}</em></li>`).join("");
    const bad=s.state==="failed"||s.state==="blocked";
    document.getElementById("retry").hidden=!bad;
    const ex=document.getElementById("excerpt"); ex.hidden=!s.excerpt.length; ex.textContent=s.excerpt.join("\n");
    if(bad){{document.getElementById("title").textContent="It did not start"}}
    if(s.state==="off"&&Date.now()-last>4000){{last=Date.now();fetch(T,{{method:"POST"}})}}
  }}catch(e){{}}
  setTimeout(tick,400);
}}
document.getElementById("retry").onclick=async()=>{{await fetch(T,{{method:"POST"}});document.getElementById("title").textContent="Starting again";}};
tick();"#,
        status = STATUS_PATH,
        start = START_PATH
    );
    let mut r = full(
        status,
        "text/html; charset=utf-8",
        shell(&title, &body, &script),
    );
    r.headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from_static("2"));
    r
}

fn shell(title: &str, body: &str, script: &str) -> String {
    format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta name="color-scheme" content="light dark"><title>{}</title>
<style>
:root{{color-scheme:light dark;--bg:light-dark(#fdfdfd,#121314);--ink:light-dark(#18181b,#ededef);--mute:light-dark(#5b5e67,#a1a4ac);--line:light-dark(#e9e9ec,#222327);--on:light-dark(#0e7843,#3dd68c);--busy:light-dark(#d99a1e,#e8b04e);--bad:light-dark(#bf3030,#f0696b);--code:light-dark(#f2f2f4,#1d1e21)}}
body{{margin:0;background:var(--bg);color:var(--ink);font:15px/1.55 -apple-system,BlinkMacSystemFont,"Segoe UI",Inter,system-ui,sans-serif}}
main{{max-width:620px;margin:14vh auto;padding:0 24px}}h1{{font-size:24px;margin:0 0 4px}}.sub{{color:var(--mute);margin:0 0 24px;font-family:ui-monospace,Menlo,monospace;font-size:13px}}
ol{{list-style:none;padding:0;margin:0 0 20px;display:grid;gap:10px}}li{{display:flex;align-items:center;gap:10px}}li em{{color:var(--mute);font-style:normal;font-size:13px}}
.dot{{width:8px;height:8px;border-radius:50%;background:var(--line)}}.ready .dot,.done .dot{{background:var(--on)}}.starting .dot,.waiting .dot{{background:var(--busy)}}.failed .dot,.blocked .dot{{background:var(--bad)}}
pre{{background:var(--code);padding:12px;border-radius:8px;white-space:pre-wrap;font-size:12.5px;max-height:40vh;overflow:auto}}
button{{font:inherit;padding:6px 14px;border-radius:8px;border:1px solid var(--line);background:var(--on);color:light-dark(#fff,#04190e);cursor:pointer}}
ul{{padding-left:18px}}li span{{color:var(--mute);margin-left:8px}}a{{color:inherit}}#error{{color:var(--bad)}}
</style></head><body><main>{}</main><script>{}</script></body></html>"#,
        esc(title),
        body,
        script
    )
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
