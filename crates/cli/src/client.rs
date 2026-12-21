//! Talks to the service's API, starting the service first when it is not
//! running, and works out which worktree a command means.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use treehost_service::api::ServiceFile;
use treehost_service::home::Home;

/// A connection to the running service.
pub struct Client {
    base: String,
    token: String,
    who: String,
    agent: ureq::Agent,
}

/// A worktree, as the API describes it, with its project.
pub struct Target {
    /// The project's view.
    pub project: Value,
    /// The worktree's view.
    pub worktree: Value,
}

impl Target {
    /// An API path under this worktree.
    pub fn path(&self, rest: &str) -> String {
        format!(
            "/api/projects/{}/worktrees/{}/{rest}",
            self.project["id"].as_str().unwrap_or_default(),
            self.worktree["key"].as_str().unwrap_or_default()
        )
    }
}

impl Client {
    /// Connects, starting the service if it does not answer. `who` is how the
    /// service records what this client does: "cli", or an agent's name.
    pub fn connect(home: &Home, who: &str) -> Result<Client, String> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(3600)))
            .build()
            .into();
        if let Some(c) = Self::try_connect(home, who, &agent) {
            return Ok(c);
        }
        start_service(home)?;
        let deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(200));
            if let Some(c) = Self::try_connect(home, who, &agent) {
                return Ok(c);
            }
        }
        Err(format!(
            "Treehost's service did not start. See {}",
            home.root().join("service.log").display()
        ))
    }

    fn try_connect(home: &Home, who: &str, agent: &ureq::Agent) -> Option<Client> {
        let file: ServiceFile =
            serde_json::from_slice(&std::fs::read(home.service()).ok()?).ok()?;
        let token = std::fs::read_to_string(home.token())
            .ok()?
            .trim()
            .to_owned();
        let c = Client {
            base: format!("http://127.0.0.1:{}", file.port),
            token,
            who: who.to_owned(),
            agent: agent.clone(),
        };
        c.get("/api/info").ok().map(|_| c)
    }

    fn call(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
        let url = format!("{}{path}", self.base);
        let res = match (method, body) {
            ("GET", _) => self.req(self.agent.get(&url)).call(),
            ("POST", b) => self
                .req_body(self.agent.post(&url))
                .send_json(b.cloned().unwrap_or(Value::Null)),
            ("PUT", b) => self
                .req_body(self.agent.put(&url))
                .send_json(b.cloned().unwrap_or(Value::Null)),
            _ => unreachable!(),
        };
        let mut res = res.map_err(|e| format!("Could not reach Treehost's service: {e}"))?;
        let status = res.status().as_u16();
        let text = res.body_mut().read_to_string().unwrap_or_default();
        let value: Value = if text.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or(Value::String(text))
        };
        if status >= 400 {
            let msg = value["message"]
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| format!("HTTP {status}"));
            return Err(msg);
        }
        Ok(value)
    }

    fn req(
        &self,
        r: ureq::RequestBuilder<ureq::typestate::WithoutBody>,
    ) -> ureq::RequestBuilder<ureq::typestate::WithoutBody> {
        r.header("X-Treehost-Token", &self.token)
            .header("X-Treehost-Client", &self.who)
    }

    fn req_body(
        &self,
        r: ureq::RequestBuilder<ureq::typestate::WithBody>,
    ) -> ureq::RequestBuilder<ureq::typestate::WithBody> {
        r.header("X-Treehost-Token", &self.token)
            .header("X-Treehost-Client", &self.who)
    }

    /// GET.
    pub fn get(&self, path: &str) -> Result<Value, String> {
        self.call("GET", path, None)
    }

    /// GET a file: its type and its bytes.
    pub fn file(&self, path: &str) -> Result<(String, Vec<u8>), String> {
        let mut res = self
            .req(self.agent.get(&format!("{}{path}", self.base)))
            .call()
            .map_err(|e| format!("Could not reach Treehost's service: {e}"))?;
        if res.status().as_u16() >= 400 {
            return Err(format!("HTTP {}", res.status().as_u16()));
        }
        let kind = res
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("application/octet-stream")
            .to_owned();
        let bytes = res.body_mut().read_to_vec().map_err(|e| e.to_string())?;
        Ok((kind, bytes))
    }

    /// POST with a JSON body.
    pub fn post(&self, path: &str, body: &Value) -> Result<Value, String> {
        self.call("POST", path, Some(body))
    }

    /// PUT with a JSON body.
    pub fn put(&self, path: &str, body: &Value) -> Result<Value, String> {
        self.call("PUT", path, Some(body))
    }

    /// The worktree a command means: `arg` as `project/worktree`, `worktree`
    /// (in this folder's project) or `project` (its main checkout); without
    /// `arg`, the worktree this folder is in.
    pub fn target(&self, arg: Option<&str>) -> Result<Target, String> {
        let state = self.get("/api/state")?;
        let projects = state["projects"].as_array().cloned().unwrap_or_default();
        let cwd = std::env::current_dir()
            .ok()
            .and_then(|d| d.canonicalize().ok());
        resolve(&projects, arg, cwd.as_deref())
    }
}

/// Works out a target from the projects' views. Separate for tests.
pub fn resolve(
    projects: &[Value],
    arg: Option<&str>,
    cwd: Option<&Path>,
) -> Result<Target, String> {
    let here = cwd.and_then(|cwd| {
        let mut best: Option<(usize, Target)> = None;
        for p in projects {
            for w in p["worktrees"].as_array().into_iter().flatten() {
                let path = PathBuf::from(w["path"].as_str().unwrap_or_default());
                if cwd.starts_with(&path) {
                    let depth = path.components().count();
                    if best.as_ref().is_none_or(|(d, _)| depth > *d) {
                        best = Some((
                            depth,
                            Target {
                                project: p.clone(),
                                worktree: w.clone(),
                            },
                        ));
                    }
                }
            }
        }
        best.map(|(_, t)| t)
    });
    let pick = |p: &Value, label: &str| -> Option<Target> {
        p["worktrees"]
            .as_array()?
            .iter()
            .find(|w| w["label"] == label || w["key"] == label)
            .map(|w| Target {
                project: p.clone(),
                worktree: w.clone(),
            })
    };
    let main_of = |p: &Value| pick(p, "main");
    match arg {
        None => here.ok_or_else(|| "This folder is not in a worktree Treehost knows. Name one, as project/worktree, or add its folder: treehost folders add <folder>".to_owned()),
        Some(a) => {
            if let Some((p, w)) = a.split_once('/') {
                let proj = projects.iter().find(|x| x["label"] == p).ok_or_else(|| format!("No project “{p}”"))?;
                return pick(proj, w).ok_or_else(|| format!("{p} has no worktree “{w}”"));
            }
            if let Some(t) = here.as_ref().and_then(|t| pick(&t.project, a)) {
                return Ok(t);
            }
            if let Some(proj) = projects.iter().find(|x| x["label"] == a) {
                return main_of(proj).ok_or_else(|| format!("{a} has no main checkout"));
            }
            let all: Vec<Target> = projects.iter().filter_map(|p| pick(p, a)).collect();
            match all.len() {
                1 => Ok(all.into_iter().next().expect("one")),
                0 => Err(format!("No worktree or project “{a}”")),
                _ => Err(format!("Several projects have a worktree “{a}”: name it as project/{a}")),
            }
        }
    }
}

/// Starts `treehost service` in the background, detached from this terminal.
fn start_service(home: &Home) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(home.root()).map_err(|e| e.to_string())?;
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(home.root().join("service.log"))
        .map_err(|e| e.to_string())?;
    let err = log.try_clone().map_err(|e| e.to_string())?;
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("service")
        .env("TREEHOST_HOME", home.root())
        .stdin(std::process::Stdio::null())
        .stdout(log)
        .stderr(err);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0000_0008 | 0x0000_0200 | 0x0800_0000);
    }
    cmd.spawn()
        .map_err(|e| format!("Could not start Treehost's service: {e}"))?;
    eprintln!("Started Treehost's service");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn projects() -> Vec<Value> {
        vec![
            json!({"id":"1","label":"shop","worktrees":[
                {"key":"a","label":"main","path":"/r/shop"},
                {"key":"b","label":"feat-x","path":"/w/shop-feat"}]}),
            json!({"id":"2","label":"blog","worktrees":[
                {"key":"c","label":"main","path":"/r/blog"},
                {"key":"d","label":"feat-x","path":"/w/blog-feat"}]}),
        ]
    }

    fn label(t: Result<Target, String>) -> String {
        match t {
            Ok(t) => format!(
                "{}/{}",
                t.project["label"].as_str().unwrap(),
                t.worktree["label"].as_str().unwrap()
            ),
            Err(e) => format!("error: {e}"),
        }
    }

    #[test]
    fn resolves_targets() {
        let p = projects();
        assert_eq!(
            label(resolve(&p, None, Some(Path::new("/w/shop-feat/apps/web")))),
            "shop/feat-x"
        );
        assert_eq!(
            label(resolve(&p, None, Some(Path::new("/r/blog")))),
            "blog/main"
        );
        assert!(label(resolve(&p, None, Some(Path::new("/tmp")))).starts_with("error"));
        assert_eq!(label(resolve(&p, Some("shop"), None)), "shop/main");
        assert_eq!(label(resolve(&p, Some("blog/feat-x"), None)), "blog/feat-x");
        // In a project's folder, a bare label means that project's worktree.
        assert_eq!(
            label(resolve(&p, Some("feat-x"), Some(Path::new("/r/blog")))),
            "blog/feat-x"
        );
        assert!(label(resolve(&p, Some("feat-x"), None)).contains("Several"));
    }
}
