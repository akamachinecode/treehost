//! The supervisor: one task that owns every project, worktree, instance and
//! run. Everything else talks to it through [`Handle`], so changes happen one
//! at a time, in order, and each one is announced at once on the event stream.

use crate::git::{self, id_for};
use crate::home::{Home, read_json, write_json};
use crate::logs;
use crate::procs;
use crate::ready;
use crate::scan;
use crate::settings::Settings;
use crate::store::{Activity, Picture, ProjectFile, RunRecord, RunStatus, log_activity, now};
use crate::view::{
    CameraView, ChangeView, InstanceView, ProblemView, ProjectView, ProxyView, Snapshot, Update,
    WorktreeView,
};
use crate::work::{self, Work};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::{Semaphore, broadcast, mpsc, oneshot};
use treehost_core::address::{host, label, unique_labels};
use treehost_core::launch::{self, PackageManager, Sibling};
use treehost_core::order;
use treehost_core::state::{self, Event, summarize};
use treehost_core::{Command, Kind, Port, Ready, Recipe, State, Step, StepId, When, check};

/// An instance or a run: project id, worktree key, step or action.
pub type Key = (String, String, StepId);

/// How long a stopping process gets before it is killed.
const STOP_GRACE: Duration = Duration::from_secs(5);
/// How deep folders are searched for repositories.
const SEARCH_DEPTH: usize = 4;
/// How many worktrees git looks at at the same time.
const READERS: usize = 4;
/// How often a running worktree's picture is taken again while files change.
const PICTURE_EVERY: u64 = 45;
/// How many pages of a project are pictured at most.
const MAX_PAGES: usize = 8;

/// A way to talk to the supervisor. Cheap to clone.
#[derive(Clone)]
pub struct Handle {
    tx: mpsc::Sender<Cmd>,
    updates: broadcast::Sender<Update>,
    version: Arc<AtomicU64>,
}

/// Why a request was refused.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Refusal {
    /// A short code: not_found, invalid, busy.
    pub code: &'static str,
    /// A sentence for people.
    pub message: String,
}

impl Refusal {
    fn not_found(what: impl Into<String>) -> Self {
        Self {
            code: "not_found",
            message: what.into(),
        }
    }
    fn invalid(what: impl Into<String>) -> Self {
        Self {
            code: "invalid",
            message: what.into(),
        }
    }
}

/// The answer to a recipe change.
#[derive(Clone, Debug, Serialize)]
pub struct RecipeOutcome {
    /// Whether it was saved (false for a dry run or when it has problems).
    pub saved: bool,
    /// The change's id, for undo.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change: Option<u64>,
    /// Its problems.
    pub problems: Vec<ProblemView>,
    /// The start order it gives.
    pub columns: Vec<Vec<StepId>>,
    /// What changed, in a few words.
    pub summary: String,
}

type Reply<T> = oneshot::Sender<Result<T, Refusal>>;

enum Cmd {
    Snapshot(oneshot::Sender<Snapshot>),
    Start {
        project: String,
        worktree: String,
        targets: Option<Vec<StepId>>,
        who: String,
        reply: Reply<()>,
    },
    Stop {
        project: String,
        worktree: String,
        targets: Option<Vec<StepId>>,
        who: String,
        reply: Reply<()>,
    },
    Signal {
        keys: Vec<(Key, u64)>,
        kill: bool,
    },
    AnyActive {
        keys: Vec<(Key, u64)>,
        reply: oneshot::Sender<bool>,
    },
    Restart {
        project: String,
        worktree: String,
        targets: Option<Vec<StepId>>,
        who: String,
        reply: Reply<()>,
    },
    Run {
        project: String,
        worktree: String,
        action: StepId,
        who: String,
        reply: Reply<()>,
    },
    SetRecipe {
        project: String,
        recipe: Recipe,
        who: String,
        dry_run: bool,
        reply: Reply<RecipeOutcome>,
    },
    Undo {
        project: String,
        change: Option<u64>,
        who: String,
        reply: Reply<()>,
    },
    KeepRunning {
        project: String,
        worktree: String,
        keep: bool,
        reply: Reply<()>,
    },
    SetSettings {
        settings: Settings,
        reply: Reply<()>,
    },
    Touch {
        host: String,
    },
    Looked {
        project: String,
        worktree: String,
        reply: Option<Reply<()>>,
    },
    SetPages {
        project: String,
        pages: Vec<String>,
        reply: Reply<()>,
    },
    Work {
        project: String,
        worktree: String,
        work: Option<Work>,
    },
    Settings(oneshot::Sender<Settings>),
    Camera(CameraView),
    WantPicture {
        project: String,
        worktree: String,
        page: Option<String>,
        reply: Reply<()>,
    },
    NextPicture(oneshot::Sender<Option<PictureJob>>),
    PictureTaken {
        job: Box<PictureJob>,
        result: Result<Vec<Picture>, String>,
    },
    Log {
        who: String,
        what: String,
        project: String,
        worktree: Option<String>,
    },
    Resolve {
        host: String,
        reply: oneshot::Sender<Option<Route>>,
    },
    Proxy(ProxyView),
    Repos(Vec<PathBuf>),
    Rescan,
    Exited {
        key: Key,
        generation: u64,
        code: Option<i32>,
        signal: Option<i32>,
    },
    ReadyPassed {
        key: Key,
        generation: u64,
    },
    TimedOut {
        key: Key,
        generation: u64,
        seconds: u64,
    },
    RunExited {
        key: Key,
        generation: u64,
        code: Option<i32>,
    },
    Tick,
}

/// Where the proxy should send a request for a host name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    /// The project's id.
    pub project: String,
    /// The worktree's key.
    pub worktree: String,
    /// The worktree's label.
    pub worktree_label: String,
    /// The step.
    pub step: StepId,
    /// Its port, when it is ready.
    pub port: Option<u16>,
    /// Its state.
    pub state: State,
}

/// A worktree whose pictures are wanted.
#[derive(Clone, Debug)]
pub struct PictureJob {
    /// The project's id.
    pub project: String,
    /// The worktree's key.
    pub worktree: String,
    /// The address of its first page, without a path.
    pub url: String,
    /// The port of its main step.
    pub port: Option<u16>,
    /// The fingerprint of the proxy's key.
    pub pin: Option<String>,
    /// The pages, as paths.
    pub pages: Vec<String>,
    /// The commit it is at.
    pub commit: String,
    /// When the user last looked at it.
    pub seen_at: u64,
    /// The pictures it has.
    pub before: Vec<Picture>,
}

impl Handle {
    /// Starts the supervisor: loads projects, adopts what still runs, and
    /// begins watching folders.
    pub async fn start(home: Home, settings: Settings) -> Handle {
        let base_env = crate::shellenv::login_environment().await;
        let (tx, rx) = mpsc::channel(1024);
        let (updates, _) = broadcast::channel(1024);
        // Never the number another run of the service gave to something else.
        let version = Arc::new(AtomicU64::new(now() << 20));
        let sup = Sup {
            home,
            settings,
            base_env,
            projects: BTreeMap::new(),
            instances: BTreeMap::new(),
            runs: BTreeMap::new(),
            generation: 0,
            proxy: ProxyView::default(),
            tx: tx.clone(),
            updates: updates.clone(),
            version: version.clone(),
            adopted: false,
            last_scan: None,
            dirty_instances: false,
            pending_fingerprints: BTreeMap::new(),
            camera: CameraView::default(),
            readers: Arc::new(Semaphore::new(READERS)),
        };
        tokio::spawn(sup.run(rx));
        let handle = Handle {
            tx,
            updates,
            version,
        };
        let t = handle.tx.clone();
        tokio::spawn(async move {
            let mut every = tokio::time::interval(Duration::from_secs(2));
            loop {
                every.tick().await;
                if t.send(Cmd::Tick).await.is_err() {
                    break;
                }
            }
        });
        handle
    }

    /// Subscribes to updates.
    pub fn subscribe(&self) -> broadcast::Receiver<Update> {
        self.updates.subscribe()
    }

    /// A number that changes with every update.
    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    /// Everything, now.
    pub async fn snapshot(&self) -> Snapshot {
        let (reply, rx) = oneshot::channel();
        let _ = self.tx.send(Cmd::Snapshot(reply)).await;
        rx.await.expect("the supervisor answers")
    }

    async fn ask<T>(&self, make: impl FnOnce(Reply<T>) -> Cmd) -> Result<T, Refusal> {
        let (reply, rx) = oneshot::channel();
        let _ = self.tx.send(make(reply)).await;
        rx.await.unwrap_or_else(|_| {
            Err(Refusal {
                code: "busy",
                message: "The service is stopping".into(),
            })
        })
    }

    /// Starts steps of a worktree and what they need. No targets: the main step.
    pub async fn start_steps(
        &self,
        project: &str,
        worktree: &str,
        targets: Option<Vec<StepId>>,
        who: &str,
    ) -> Result<(), Refusal> {
        self.ask(|reply| Cmd::Start {
            project: project.into(),
            worktree: worktree.into(),
            targets,
            who: who.into(),
            reply,
        })
        .await
    }

    /// Stops steps of a worktree and what waits for them. No targets: everything.
    pub async fn stop_steps(
        &self,
        project: &str,
        worktree: &str,
        targets: Option<Vec<StepId>>,
        who: &str,
    ) -> Result<(), Refusal> {
        self.ask(|reply| Cmd::Stop {
            project: project.into(),
            worktree: worktree.into(),
            targets,
            who: who.into(),
            reply,
        })
        .await
    }

    /// Restarts steps of a worktree (default: what runs), each once it has stopped.
    pub async fn restart_steps(
        &self,
        project: &str,
        worktree: &str,
        targets: Option<Vec<StepId>>,
        who: &str,
    ) -> Result<(), Refusal> {
        self.ask(|reply| Cmd::Restart {
            project: project.into(),
            worktree: worktree.into(),
            targets,
            who: who.into(),
            reply,
        })
        .await
    }

    /// Runs an action in a worktree, starting what it needs first.
    pub async fn run_action(
        &self,
        project: &str,
        worktree: &str,
        action: StepId,
        who: &str,
    ) -> Result<(), Refusal> {
        self.ask(|reply| Cmd::Run {
            project: project.into(),
            worktree: worktree.into(),
            action,
            who: who.into(),
            reply,
        })
        .await
    }

    /// Checks and, unless it is a dry run or has problems, saves a recipe.
    pub async fn set_recipe(
        &self,
        project: &str,
        recipe: Recipe,
        who: &str,
        dry_run: bool,
    ) -> Result<RecipeOutcome, Refusal> {
        self.ask(|reply| Cmd::SetRecipe {
            project: project.into(),
            recipe,
            who: who.into(),
            dry_run,
            reply,
        })
        .await
    }

    /// Undoes the last recipe change, or change `change` and those after it.
    pub async fn undo(&self, project: &str, change: Option<u64>, who: &str) -> Result<(), Refusal> {
        self.ask(|reply| Cmd::Undo {
            project: project.into(),
            change,
            who: who.into(),
            reply,
        })
        .await
    }

    /// Pins or unpins a worktree against idle stops.
    pub async fn keep_running(
        &self,
        project: &str,
        worktree: &str,
        keep: bool,
    ) -> Result<(), Refusal> {
        self.ask(|reply| Cmd::KeepRunning {
            project: project.into(),
            worktree: worktree.into(),
            keep,
            reply,
        })
        .await
    }

    /// Saves new settings and looks for repositories again.
    /// Folders may start with `~`; each must exist.
    pub async fn set_settings(&self, mut settings: Settings) -> Result<(), Refusal> {
        let mut folders = Vec::new();
        for f in &settings.folders {
            let text = f.to_string_lossy();
            let expanded = match (text.strip_prefix("~"), dirs::home_dir()) {
                (Some(rest), Some(home)) => home.join(rest.trim_start_matches(['/', '\\'])),
                _ => f.clone(),
            };
            let real = expanded
                .canonicalize()
                .ok()
                .filter(|p| p.is_dir())
                .ok_or_else(|| Refusal::invalid(format!("{} is not a folder", f.display())))?;
            if !folders.contains(&real) {
                folders.push(real);
            }
        }
        settings.folders = folders;
        self.ask(|reply| Cmd::SetSettings { settings, reply }).await
    }

    /// Tells the supervisor a host had a request, for idle stops.
    pub fn touch(&self, host: &str) {
        let _ = self.tx.try_send(Cmd::Touch {
            host: host.to_owned(),
        });
    }

    /// The user looked at a worktree: what it holds now is no longer news.
    pub fn looked(&self, project: &str, worktree: &str) {
        let _ = self.tx.try_send(Cmd::Looked {
            project: project.to_owned(),
            worktree: worktree.to_owned(),
            reply: None,
        });
    }

    /// The same, for the API: it says when the worktree does not exist.
    pub async fn mark_looked(&self, project: &str, worktree: &str) -> Result<(), Refusal> {
        self.ask(|reply| Cmd::Looked {
            project: project.into(),
            worktree: worktree.into(),
            reply: Some(reply),
        })
        .await
    }

    /// Sets the pages Treehost takes pictures of.
    pub async fn set_pages(&self, project: &str, pages: Vec<String>) -> Result<(), Refusal> {
        self.ask(|reply| Cmd::SetPages {
            project: project.into(),
            pages,
            reply,
        })
        .await
    }

    /// Removes a worktree's folder, once its apps have stopped. Its branch
    /// stays. Git refuses when it holds changes that are not committed.
    pub async fn remove_worktree(
        &self,
        project: &str,
        worktree: &str,
        who: &str,
    ) -> Result<(), Refusal> {
        let find = |snap: Snapshot| {
            let p = snap
                .projects
                .into_iter()
                .find(|p| p.id == project || p.label == project)?;
            let w = p
                .worktrees
                .iter()
                .find(|w| w.key == worktree || w.label == worktree)?
                .clone();
            Some((p, w))
        };
        let (p, w) = find(self.snapshot().await)
            .ok_or_else(|| Refusal::not_found(format!("No worktree “{worktree}”")))?;
        if w.main {
            return Err(Refusal::invalid("The main checkout stays"));
        }
        // Ask first, so a refusal does not stop what runs.
        let folder = w.path.clone();
        let dirty = tokio::task::spawn_blocking(move || work::uncommitted(&folder).len())
            .await
            .unwrap_or(0);
        if dirty > 0 {
            let (files, has) = if dirty == 1 {
                ("file", "has")
            } else {
                ("files", "have")
            };
            return Err(Refusal::invalid(format!(
                "{dirty} {files} {has} changes that are not committed"
            )));
        }
        self.stop_steps(&p.id, &w.key, None, who).await?;
        let deadline = Instant::now() + STOP_GRACE + Duration::from_secs(3);
        while Instant::now() < deadline
            && find(self.snapshot().await).is_some_and(|(_, w)| {
                w.instances
                    .values()
                    .any(|i| (i.state.is_active() || i.state == State::Stopping) && !i.external)
            })
        {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let (main, folder) = (p.path.clone(), w.path.clone());
        tokio::task::spawn_blocking(move || work::remove(&main, &folder))
            .await
            .map_err(|e| Refusal::invalid(e.to_string()))?
            .map_err(Refusal::invalid)?;
        let _ = self
            .tx
            .send(Cmd::Log {
                who: who.to_owned(),
                what: format!("removed the worktree {}", w.label),
                project: p.id.clone(),
                worktree: None,
            })
            .await;
        let _ = self.tx.send(Cmd::Tick).await;
        Ok(())
    }

    /// The settings, or `None` when the service is stopping.
    pub async fn settings(&self) -> Option<Settings> {
        let (reply, rx) = oneshot::channel();
        let _ = self.tx.send(Cmd::Settings(reply)).await;
        rx.await.ok()
    }

    /// Reports which browser takes the pictures.
    pub async fn set_camera(&self, camera: CameraView) {
        let _ = self.tx.send(Cmd::Camera(camera)).await;
    }

    /// Asks for new pictures of a worktree that runs, and of one more page.
    pub async fn want_picture(
        &self,
        project: &str,
        worktree: &str,
        page: Option<String>,
    ) -> Result<(), Refusal> {
        self.ask(|reply| Cmd::WantPicture {
            project: project.into(),
            worktree: worktree.into(),
            page,
            reply,
        })
        .await
    }

    /// The next worktree to picture, if any.
    pub async fn next_picture(&self) -> Option<PictureJob> {
        let (reply, rx) = oneshot::channel();
        let _ = self.tx.send(Cmd::NextPicture(reply)).await;
        rx.await.ok().flatten()
    }

    /// Reports the pictures of a job.
    pub async fn picture_taken(&self, job: PictureJob, result: Result<Vec<Picture>, String>) {
        let _ = self
            .tx
            .send(Cmd::PictureTaken {
                job: Box::new(job),
                result,
            })
            .await;
    }

    /// Where a host name goes.
    pub async fn resolve(&self, host: &str) -> Option<Route> {
        let (reply, rx) = oneshot::channel();
        let _ = self
            .tx
            .send(Cmd::Resolve {
                host: host.to_owned(),
                reply,
            })
            .await;
        rx.await.ok().flatten()
    }

    /// Reports the proxy's state.
    pub async fn set_proxy(&self, proxy: ProxyView) {
        let _ = self.tx.send(Cmd::Proxy(proxy)).await;
    }

    /// Looks for repositories in the settings' folders again, in the background.
    pub fn rescan(&self) {
        let _ = self.tx.try_send(Cmd::Rescan);
    }
}

struct Project {
    id: String,
    label: String,
    name: String,
    common: PathBuf,
    main: PathBuf,
    pm: Option<PackageManager>,
    file: ProjectFile,
    worktrees: Vec<Wt>,
    /// Changes when the main branch may have moved, here or on the server.
    stamp: u64,
    look: Look,
}

/// When to read a project's worktrees again: at once when something moved, for
/// a while after it, since git makes a worktree in several steps, and now and
/// then in case a sign was missed.
#[derive(Clone, Debug)]
struct Look {
    signs: u64,
    settled: Instant,
    again: Instant,
}

const SETTLES: Duration = Duration::from_secs(10);
const LOOK_EVERY: Duration = Duration::from_secs(30);
/// How often git is asked everything about a branch that gives no sign, in seconds.
const READ_ALL_EVERY: u64 = 300;

impl Look {
    fn new() -> Self {
        let now = Instant::now();
        Self {
            signs: 0,
            settled: now,
            again: now,
        }
    }

    fn due(&mut self, signs: u64, now: Instant) -> bool {
        if signs != self.signs {
            self.signs = signs;
            self.settled = now + SETTLES;
        } else if now >= self.settled && now < self.again {
            return false;
        }
        self.again = now + LOOK_EVERY;
        true
    }
}

#[derive(Clone, Debug)]
struct Wt {
    key: String,
    label: String,
    branch: Option<String>,
    path: PathBuf,
    /// The folder where git keeps its state.
    git: PathBuf,
    main: bool,
    last_active: u64,
    /// The last activity the window was told about.
    told_active: u64,
    work: Option<Work>,
    /// What git's files looked like when `work` was read.
    stamp: u64,
    /// When `work` was last read, and when all of it was.
    read_at: u64,
    read_all_at: u64,
    reading: bool,
    picture: PictureState,
}

/// Where a worktree's pictures are.
#[derive(Clone, Debug, Default)]
struct PictureState {
    wanted: bool,
    /// A page asked for once, besides the project's.
    extra: Option<String>,
    taking: bool,
    tries: u32,
    tried_at: u64,
}

#[derive(Debug)]
struct Inst {
    state: State,
    since: u64,
    port: Option<u16>,
    pid: Option<u32>,
    generation: u64,
    external: bool,
    ready_task: Option<tokio::task::AbortHandle>,
    started_at: u64,
    /// Start again once it has stopped: a restart, or a start asked for while it stopped.
    then_start: bool,
}

impl Inst {
    fn new() -> Self {
        Self {
            state: State::Off,
            since: now(),
            port: None,
            pid: None,
            generation: 0,
            external: false,
            ready_task: None,
            started_at: 0,
            then_start: false,
        }
    }
}

struct Run {
    record: RunRecord,
    pid: Option<u32>,
    generation: u64,
}

/// A running process, kept on disk to adopt it after a restart.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct InstanceRecord {
    project: String,
    worktree: String,
    step: StepId,
    pid: u32,
    port: Option<u16>,
    process_start: u64,
    started_at: u64,
}

struct Sup {
    home: Home,
    settings: Settings,
    base_env: BTreeMap<String, String>,
    projects: BTreeMap<String, Project>,
    instances: BTreeMap<Key, Inst>,
    runs: BTreeMap<Key, Run>,
    generation: u64,
    proxy: ProxyView,
    tx: mpsc::Sender<Cmd>,
    updates: broadcast::Sender<Update>,
    version: Arc<AtomicU64>,
    adopted: bool,
    last_scan: Option<Instant>,
    dirty_instances: bool,
    /// Fingerprints of once-steps now running, saved when they succeed.
    pending_fingerprints: BTreeMap<Key, String>,
    camera: CameraView,
    readers: Arc<Semaphore>,
}

impl Sup {
    async fn run(mut self, mut rx: mpsc::Receiver<Cmd>) {
        self.start_scan();
        while let Some(cmd) = rx.recv().await {
            self.handle(cmd);
            if self.dirty_instances {
                self.save_instances();
                self.dirty_instances = false;
            }
        }
    }

    fn handle(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Snapshot(reply) => {
                let _ = reply.send(self.snapshot());
            }
            Cmd::Start {
                project,
                worktree,
                targets,
                who,
                reply,
            } => {
                let r = self.start(&project, &worktree, targets, &who);
                let _ = reply.send(r);
            }
            Cmd::Stop {
                project,
                worktree,
                targets,
                who,
                reply,
            } => {
                let r = self.stop(&project, &worktree, targets, &who, false);
                let _ = reply.send(r);
            }
            Cmd::Restart {
                project,
                worktree,
                targets,
                who,
                reply,
            } => {
                let r = self.restart(&project, &worktree, targets, &who);
                let _ = reply.send(r);
            }
            Cmd::Signal { keys, kill } => self.signal(&keys, kill),
            Cmd::AnyActive { keys, reply } => {
                // Only the launches the stop was for: a new launch is not its business.
                let active = keys.iter().any(|(k, g)| {
                    self.instances
                        .get(k)
                        .is_some_and(|i| i.generation == *g && i.state.is_active() && !i.then_start)
                        || self
                            .instances
                            .get(k)
                            .is_some_and(|i| i.generation == *g && i.state == State::Stopping)
                });
                let _ = reply.send(active);
            }
            Cmd::Run {
                project,
                worktree,
                action,
                who,
                reply,
            } => {
                let r = self.run_action(&project, &worktree, action, &who);
                let _ = reply.send(r);
            }
            Cmd::SetRecipe {
                project,
                recipe,
                who,
                dry_run,
                reply,
            } => {
                let r = self.set_recipe(&project, recipe, &who, dry_run);
                let _ = reply.send(r);
            }
            Cmd::Undo {
                project,
                change,
                who,
                reply,
            } => {
                let r = self.undo(&project, change, &who);
                let _ = reply.send(r);
            }
            Cmd::KeepRunning {
                project,
                worktree,
                keep,
                reply,
            } => {
                let r = self.keep(&project, &worktree, keep);
                let _ = reply.send(r);
            }
            Cmd::SetSettings { settings, reply } => {
                let folders_changed = settings.folders != self.settings.folders;
                self.settings = settings;
                let r = self
                    .settings
                    .save(&self.home)
                    .map_err(|e| Refusal::invalid(e.to_string()));
                let _ = reply.send(r);
                if folders_changed {
                    self.last_scan = None;
                    self.start_scan();
                }
                self.emit_snapshot();
            }
            Cmd::Touch { host } => {
                if let Some((p, w, _)) = self.route_for(&host)
                    && let Some(wt) = self
                        .projects
                        .get_mut(&p)
                        .and_then(|pr| pr.worktrees.iter_mut().find(|x| x.key == w))
                {
                    // The window shows when it stops: tell it now and then, not on
                    // every request.
                    let t = now();
                    let tell = t.saturating_sub(wt.told_active) >= 30;
                    wt.last_active = t;
                    if tell {
                        wt.told_active = t;
                        self.emit_worktree(&p, &w);
                    }
                }
            }
            Cmd::Looked {
                project,
                worktree,
                reply,
            } => {
                let r = self.looked(&project, &worktree);
                if let Some(reply) = reply {
                    let _ = reply.send(r);
                }
            }
            Cmd::SetPages {
                project,
                pages,
                reply,
            } => {
                let r = self.set_pages(&project, pages);
                let _ = reply.send(r);
            }
            Cmd::Work {
                project,
                worktree,
                work,
            } => self.on_work(&project, &worktree, work),
            Cmd::Settings(reply) => {
                let _ = reply.send(self.settings.clone());
            }
            Cmd::Camera(view) => {
                if view != self.camera {
                    self.camera = view;
                    self.emit_snapshot();
                }
            }
            Cmd::WantPicture {
                project,
                worktree,
                page,
                reply,
            } => {
                let r = self.want_picture(&project, &worktree, page);
                let _ = reply.send(r);
            }
            Cmd::NextPicture(reply) => {
                let job = self.next_picture();
                if let Err(Some(job)) = reply.send(job) {
                    self.picture_state(&job.project, &job.worktree, |s| s.taking = false);
                }
            }
            Cmd::PictureTaken { job, result } => self.on_picture(*job, result),
            Cmd::Log {
                who,
                what,
                project,
                worktree,
            } => self.activity(&who, what, Some(&project), worktree, None),
            Cmd::Resolve { host, reply } => {
                let route = self.route_for(&host).map(|(p, w, step)| {
                    let key = (p.clone(), w.clone(), step.clone());
                    let inst = self.instances.get(&key);
                    let label = self.wt(&p, &w).map(|x| x.label.clone()).unwrap_or_default();
                    Route {
                        project: p,
                        worktree: w,
                        worktree_label: label,
                        step,
                        port: inst
                            .filter(|i| i.state == State::Ready)
                            .and_then(|i| i.port),
                        state: inst.map_or(State::Off, |i| i.state.clone()),
                    }
                });
                let _ = reply.send(route);
            }
            Cmd::Proxy(view) => {
                if view != self.proxy {
                    self.proxy = view;
                    self.emit_snapshot();
                }
            }
            Cmd::Repos(repos) => {
                self.reconcile(repos);
                if !self.adopted {
                    self.adopted = true;
                    self.adopt();
                }
            }
            Cmd::Rescan => self.start_scan(),
            Cmd::Exited {
                key,
                generation,
                code,
                signal,
            } => self.on_exit(key, generation, code, signal),
            Cmd::ReadyPassed { key, generation } => {
                if self
                    .instances
                    .get(&key)
                    .is_some_and(|i| i.generation == generation)
                {
                    self.apply(&key, &Event::ReadyCheckPassed);
                    self.advance();
                }
            }
            Cmd::TimedOut {
                key,
                generation,
                seconds,
            } => {
                if self
                    .instances
                    .get(&key)
                    .is_some_and(|i| i.generation == generation && i.state == State::Starting)
                {
                    // Take the pid first: failing clears it.
                    if let Some(pid) = self.instances.get(&key).and_then(|i| i.pid) {
                        procs::kill(pid);
                    }
                    self.apply(&key, &Event::TimedOut { seconds });
                    self.advance();
                }
            }
            Cmd::RunExited {
                key,
                generation,
                code,
            } => self.on_run_exit(key, generation, code),
            Cmd::Tick => self.tick(),
        }
    }

    // ---- projects and worktrees ------------------------------------------

    fn start_scan(&mut self) {
        self.last_scan = Some(Instant::now());
        let folders = self.settings.folders.clone();
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let repos =
                tokio::task::spawn_blocking(move || git::find_repositories(&folders, SEARCH_DEPTH))
                    .await
                    .unwrap_or_default();
            let _ = tx.send(Cmd::Repos(repos)).await;
        });
    }

    fn reconcile(&mut self, repos: Vec<PathBuf>) {
        let wanted: BTreeSet<String> = repos.iter().map(|c| id_for(c)).collect();
        let gone: Vec<String> = self
            .projects
            .keys()
            .filter(|id| !wanted.contains(*id))
            .cloned()
            .collect();
        let mut changed = !gone.is_empty();
        for id in gone {
            self.drop_project(&id);
        }
        for common in repos {
            let id = id_for(&common);
            if self.projects.contains_key(&id) {
                continue;
            }
            let Some(main) = git::main_checkout(&common) else {
                continue;
            };
            let mut file = match ProjectFile::load(&self.home, &id) {
                Some(f) => f,
                None => {
                    let mut f = ProjectFile {
                        common_dir: common.clone(),
                        ..Default::default()
                    };
                    let proposal = scan::propose(&main);
                    // What dekit already runs comes first; the repository adds its actions.
                    if let Some(found) = crate::dekit::import(&main) {
                        let mut imported = found.recipe;
                        imported.actions = proposal.actions;
                        let mut summary = format!("Imported from {}", found.file.display());
                        if !found.skipped.is_empty() {
                            summary.push_str(&format!("; left out {}", found.skipped.join(", ")));
                        }
                        f.change_recipe(imported, "Treehost", summary);
                    } else if !proposal.steps.is_empty() || !proposal.actions.is_empty() {
                        f.change_recipe(
                            proposal,
                            "Treehost",
                            "Proposed from the repository".into(),
                        );
                    }
                    f.save(&self.home, &id);
                    f
                }
            };
            if file.known_since == 0 {
                file.known_since = now();
                file.save(&self.home, &id);
            }
            let name = main
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| id.clone());
            self.projects.insert(
                id.clone(),
                Project {
                    id,
                    label: String::new(),
                    name,
                    common,
                    pm: scan::package_manager(&main),
                    main,
                    file,
                    worktrees: Vec::new(),
                    stamp: 0,
                    look: Look::new(),
                },
            );
            changed = true;
        }
        // A recipe nobody has touched is proposed again, in case the
        // repository could not be read the first time (a broken package.json).
        let untouched: Vec<String> = self
            .projects
            .values()
            .filter(|p| p.file.history.is_empty() && p.file.recipe == Recipe::default())
            .map(|p| p.id.clone())
            .collect();
        for id in untouched {
            let Some(p) = self.projects.get_mut(&id) else {
                continue;
            };
            let proposal = scan::propose(&p.main);
            if proposal != Recipe::default() {
                p.pm = scan::package_manager(&p.main);
                p.file
                    .change_recipe(proposal, "Treehost", "Proposed from the repository".into());
                p.file.save(&self.home, &id);
                self.emit_project(&id);
            }
        }
        if changed {
            // Labels unique across projects, in order of their folders.
            let mut order: Vec<(&PathBuf, &String)> =
                self.projects.values().map(|p| (&p.main, &p.id)).collect();
            order.sort();
            let ids: Vec<String> = order.iter().map(|(_, id)| (*id).clone()).collect();
            let names: Vec<String> = ids
                .iter()
                .map(|id| self.projects[id].name.clone())
                .collect();
            // "treehost.localhost" is Treehost's own address.
            let mut all = vec!["treehost".to_owned()];
            all.extend(names);
            for (id, l) in ids.iter().zip(unique_labels(&all).into_iter().skip(1)) {
                if let Some(p) = self.projects.get_mut(id) {
                    p.label = l;
                }
            }
            for id in ids {
                self.refresh_worktrees(&id, false);
            }
            self.emit_snapshot();
        }
    }

    fn drop_project(&mut self, id: &str) {
        let keys: Vec<Key> = self
            .instances
            .keys()
            .filter(|k| k.0 == id)
            .cloned()
            .collect();
        self.stop_now(&keys);
        let runs: Vec<Key> = self.runs.keys().filter(|k| k.0 == id).cloned().collect();
        for k in runs {
            self.cancel_run(&k);
        }
        self.instances.retain(|k, _| k.0 != id);
        self.runs.retain(|k, _| k.0 != id);
        self.projects.remove(id);
    }

    /// Reads a project's worktrees again. Returns whether they changed.
    fn refresh_worktrees(&mut self, id: &str, emit: bool) -> bool {
        let Some(p) = self.projects.get(id) else {
            return false;
        };
        let infos = git::worktrees(&p.common);
        // A worktree's label must not be a step's name ("api.shop.localhost"
        // is the main checkout's API), nor "treehost".
        let mut names: Vec<String> = vec!["main".to_owned(), "treehost".to_owned()];
        names.extend(p.file.recipe.steps.iter().map(|s| s.id.as_str().to_owned()));
        let reserved = names.len();
        for i in infos.iter().filter(|i| !i.main) {
            let fallback = i
                .path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            names.push(i.branch.clone().unwrap_or(fallback));
        }
        let labels = unique_labels(&names);
        let mut labels_iter = labels.into_iter().skip(reserved);
        let new: Vec<Wt> = infos
            .iter()
            .map(|i| {
                let label = if i.main {
                    "main".to_owned()
                } else {
                    labels_iter
                        .next()
                        .unwrap_or_else(|| label(&i.path.to_string_lossy()))
                };
                let key = id_for(&i.path);
                let old = p.worktrees.iter().find(|w| w.key == key);
                Wt {
                    key,
                    label,
                    branch: i.branch.clone(),
                    path: i.path.clone(),
                    git: i.git.clone(),
                    main: i.main,
                    last_active: old.map_or_else(now, |w| w.last_active),
                    told_active: old.map_or(0, |w| w.told_active),
                    work: old.and_then(|w| w.work.clone()),
                    stamp: old.map_or(0, |w| w.stamp),
                    read_at: old.map_or(0, |w| w.read_at),
                    read_all_at: old.map_or(0, |w| w.read_all_at),
                    reading: old.is_some_and(|w| w.reading),
                    picture: old.map(|w| w.picture.clone()).unwrap_or_default(),
                }
            })
            .collect();
        let same = new.len() == p.worktrees.len()
            && new
                .iter()
                .zip(&p.worktrees)
                .all(|(a, b)| a.key == b.key && a.label == b.label && a.branch == b.branch);
        if same {
            return false;
        }
        let gone: Vec<String> = p
            .worktrees
            .iter()
            .filter(|w| !new.iter().any(|n| n.key == w.key))
            .map(|w| w.key.clone())
            .collect();
        let pid = p.id.clone();
        if let Some(p) = self.projects.get_mut(id) {
            p.worktrees = new;
        }
        for w in gone {
            let keys: Vec<Key> = self
                .instances
                .keys()
                .filter(|k| k.0 == pid && k.1 == w)
                .cloned()
                .collect();
            self.stop_now(&keys);
            let runs: Vec<Key> = self
                .runs
                .keys()
                .filter(|k| k.0 == pid && k.1 == w)
                .cloned()
                .collect();
            for k in runs {
                self.cancel_run(&k);
            }
            self.instances.retain(|k, _| !(k.0 == pid && k.1 == w));
            self.runs.retain(|k, _| !(k.0 == pid && k.1 == w));
            self.forget_worktree(&pid, &w);
        }
        if emit {
            self.emit_project(&pid);
        }
        true
    }

    fn tick(&mut self) {
        // A shared or outside service that stopped answering is off here too.
        let gone: Vec<Key> = self
            .instances
            .iter()
            .filter(|(_, i)| {
                i.external
                    && i.state == State::Ready
                    && i.port.is_some_and(|p| !procs::port_in_use(p))
            })
            .map(|(k, _)| k.clone())
            .collect();
        for k in gone {
            if let Some(i) = self.instances.get_mut(&k) {
                i.state = State::Off;
                i.external = false;
                i.since = now();
            }
            self.emit_worktree(&k.0, &k.1);
        }
        let ids: Vec<String> = self.projects.keys().cloned().collect();
        for id in ids {
            if self.worktrees_moved(&id) {
                self.refresh_worktrees(&id, true);
            }
        }
        self.read_work();
        if self
            .last_scan
            .is_none_or(|t| t.elapsed() > Duration::from_secs(30))
        {
            self.start_scan();
        }
        self.idle_check();
    }

    /// Whether a project's worktrees may not be as they were: one more or one
    /// less, another branch in one of them, or a step whose name takes theirs.
    fn worktrees_moved(&mut self, id: &str) -> bool {
        let Some(p) = self.projects.get_mut(id) else {
            return false;
        };
        let mut h = DefaultHasher::new();
        git::mtime(&p.common.join("worktrees")).hash(&mut h);
        for w in &p.worktrees {
            git::mtime(&w.git.join("HEAD")).hash(&mut h);
            w.path.join(".git").exists().hash(&mut h);
        }
        for s in &p.file.recipe.steps {
            s.id.as_str().hash(&mut h);
        }
        p.look.due(h.finish(), Instant::now())
    }

    // ---- what each branch holds, and looks like --------------------------------

    /// Asks git about the worktrees with news: at once when their git files
    /// changed, and now and then for files saved without a commit, more often
    /// the more recent the work.
    fn read_work(&mut self) {
        let t = now();
        for p in self.projects.values_mut() {
            let shared = work::shared_stamp(&p.common);
            let moved = std::mem::replace(&mut p.stamp, shared) != shared;
            for w in &mut p.worktrees {
                if w.reading {
                    if moved {
                        w.stamp = 0; // what it reads now may be old already
                    }
                    continue;
                }
                let stamp = work::stamp(&w.git);
                let quiet = t.saturating_sub(w.work.as_ref().map_or(0, |x| x.changed_at));
                let every = match quiet {
                    0..3_600 => 20,
                    3_600..86_400 => 120,
                    _ => 1_800,
                };
                let due = t.saturating_sub(w.read_at) >= every;
                let still = stamp == w.stamp && !moved;
                if still && !due {
                    continue;
                }
                // With no sign from git, only files may have been saved. All of
                // it now and then: a push moves the main branch without a sign.
                let before = w
                    .work
                    .clone()
                    .filter(|_| still && t.saturating_sub(w.read_all_at) < READ_ALL_EVERY);
                if before.is_none() {
                    w.read_all_at = t;
                }
                w.stamp = stamp;
                w.read_at = t;
                w.reading = true;
                let (tx, readers) = (self.tx.clone(), self.readers.clone());
                let (project, worktree) = (p.id.clone(), w.key.clone());
                let (path, branch, main) = (w.path.clone(), w.branch.clone(), w.main);
                tokio::spawn(async move {
                    let _turn = readers.acquire_owned().await;
                    let work = tokio::task::spawn_blocking(move || match before {
                        Some(w) => Some(work::read_files(&path, w)),
                        None => work::read(&path, branch.as_deref(), main),
                    })
                    .await
                    .ok()
                    .flatten();
                    let _ = tx
                        .send(Cmd::Work {
                            project,
                            worktree,
                            work,
                        })
                        .await;
                });
            }
        }
    }

    fn on_work(&mut self, project: &str, worktree: &str, work: Option<Work>) {
        let Some(w) = self.wt_mut(project, worktree) else {
            return;
        };
        w.reading = false;
        if w.work != work {
            w.work = work;
            self.emit_worktree(project, worktree);
        }
    }

    fn wt_mut(&mut self, project: &str, key: &str) -> Option<&mut Wt> {
        self.projects
            .get_mut(project)?
            .worktrees
            .iter_mut()
            .find(|w| w.key == key)
    }

    /// Whether something happened here after the user's last look: work of its
    /// own, or a step that failed.
    fn unseen(&self, p: &Project, w: &Wt) -> bool {
        let looked = p.file.seen.get(&w.key).copied().unwrap_or(0);
        if self.instances.iter().any(|(k, i)| {
            k.0 == p.id
                && k.1 == w.key
                && matches!(i.state, State::Failed { .. })
                && i.since > looked
        }) {
            return true;
        }
        let Some(work) = w.work.as_ref().filter(|x| !w.main && !x.merged) else {
            return false;
        };
        (work.ahead > 0 || work.uncommitted > 0) && work.changed_at > looked.max(p.file.known_since)
    }

    fn looked(&mut self, project: &str, worktree: &str) -> Result<(), Refusal> {
        let (pid, wkey) = self.find_wt(project, worktree)?;
        let p = self.projects.get_mut(&pid).expect("found above");
        let t = now();
        let was = p.file.seen.insert(wkey.clone(), t).unwrap_or(0);
        // A page load every few seconds need not write the file each time.
        if t.saturating_sub(was) > 5 {
            p.file.save(&self.home, &pid);
            self.emit_worktree(&pid, &wkey);
        }
        Ok(())
    }

    fn set_pages(&mut self, project: &str, pages: Vec<String>) -> Result<(), Refusal> {
        let id = self.find_project(project)?.id.clone();
        let mut clean: Vec<String> = Vec::new();
        for page in pages {
            if page.trim().is_empty() {
                continue;
            }
            let path = page_path(&page)?;
            if !clean.contains(&path) {
                clean.push(path);
            }
        }
        if clean.len() > MAX_PAGES {
            return Err(Refusal::invalid(format!(
                "Treehost takes pictures of {MAX_PAGES} pages at most"
            )));
        }
        let p = self.projects.get_mut(&id).expect("found above");
        p.file.pages = clean;
        p.file.save(&self.home, &id);
        self.emit_project(&id);
        Ok(())
    }

    fn pages(p: &Project) -> Vec<String> {
        if p.file.pages.is_empty() {
            vec!["/".to_owned()]
        } else {
            p.file.pages.clone()
        }
    }

    fn picture_state(&mut self, project: &str, worktree: &str, f: impl Fn(&mut PictureState)) {
        if let Some(w) = self.wt_mut(project, worktree) {
            f(&mut w.picture);
            self.emit_worktree(project, worktree);
        }
    }

    /// The main step's instance of a worktree, when it is ready.
    fn main_ready(&self, p: &Project, w: &Wt) -> Option<&Inst> {
        let main = p.file.recipe.main_step()?;
        self.instances
            .get(&(p.id.clone(), w.key.clone(), main.id.clone()))
            .filter(|i| i.state == State::Ready)
    }

    fn want_picture(
        &mut self,
        project: &str,
        worktree: &str,
        page: Option<String>,
    ) -> Result<(), Refusal> {
        let page = page.as_deref().map(page_path).transpose()?;
        let (pid, wkey) = self.find_wt(project, worktree)?;
        let p = &self.projects[&pid];
        let w = self.wt(&pid, &wkey).expect("found above");
        if !self.settings.pictures {
            return Err(Refusal::invalid("Pictures are turned off in Settings"));
        }
        if self.camera.browser.is_none() {
            return Err(Refusal::invalid(
                "Pictures need Chrome, Edge, Brave, Chromium or Firefox on this computer",
            ));
        }
        if self.main_ready(p, w).is_none() {
            return Err(Refusal::invalid(
                "It is not running: open it first, and its picture follows",
            ));
        }
        self.picture_state(&pid, &wkey, |s| {
            s.wanted = true;
            s.extra = page.clone();
            s.tries = 0;
        });
        Ok(())
    }

    /// Picks the worktree whose pictures are most out of date, and marks it.
    fn next_picture(&mut self) -> Option<PictureJob> {
        if !self.settings.pictures {
            return None;
        }
        let t = now();
        let mut best: Option<(bool, u64, PictureJob)> = None;
        for p in self.projects.values() {
            for w in &p.worktrees {
                let Some(inst) = self.main_ready(p, w) else {
                    continue;
                };
                let s = &w.picture;
                if s.taking || (s.tries > 0 && (s.tries > 4 || t < s.tried_at + 30)) {
                    continue;
                }
                let mut pages = Self::pages(p);
                let have = p.file.pictures.get(&w.key).map_or(&[][..], Vec::as_slice);
                let oldest = pages
                    .iter()
                    .map(|page| have.iter().find(|h| h.page == *page).map_or(0, |h| h.at))
                    .min()
                    .unwrap_or(0);
                let commit = w
                    .work
                    .as_ref()
                    .map(|x| x.commit.clone())
                    .unwrap_or_default();
                let changed = w.work.as_ref().map_or(0, |x| x.changed_at);
                let due = s.wanted
                    || oldest == 0
                    || (oldest < inst.since && t > inst.since)
                    || (changed > oldest && t >= changed + 3 && t >= oldest + PICTURE_EVERY)
                    || (!commit.is_empty()
                        && have
                            .iter()
                            .any(|h| h.commit != commit && pages.contains(&h.page))
                        && t >= oldest + PICTURE_EVERY);
                if !due {
                    continue;
                }
                let main = p.file.recipe.main_step()?;
                let Some(url) = self.url(&p.id, &w.key, main, inst.port) else {
                    continue;
                };
                if let Some(extra) = s.extra.clone().filter(|x| !pages.contains(x)) {
                    pages.push(extra);
                }
                // Asked for first, then the oldest.
                if best
                    .as_ref()
                    .is_some_and(|(wanted, at, _)| (!wanted, *at) <= (!s.wanted, oldest))
                {
                    continue;
                }
                best = Some((
                    s.wanted,
                    oldest,
                    PictureJob {
                        project: p.id.clone(),
                        worktree: w.key.clone(),
                        url,
                        port: inst.port,
                        pin: self.proxy.pin.clone(),
                        pages,
                        commit,
                        seen_at: p.file.seen.get(&w.key).copied().unwrap_or(0),
                        before: have.to_vec(),
                    },
                ));
            }
        }
        let (_, _, job) = best?;
        self.picture_state(&job.project, &job.worktree, |s| s.taking = true);
        Some(job)
    }

    fn on_picture(&mut self, job: PictureJob, result: Result<Vec<Picture>, String>) {
        let t = now();
        match result {
            Ok(new) => {
                let Some(p) = self.projects.get_mut(&job.project) else {
                    return;
                };
                let pages = Self::pages(p);
                let have = p.file.pictures.entry(job.worktree.clone()).or_default();
                have.retain(|h| pages.contains(&h.page) && !new.iter().any(|n| n.page == h.page));
                have.extend(new);
                have.sort_by_key(|h| {
                    pages
                        .iter()
                        .position(|x| *x == h.page)
                        .unwrap_or(usize::MAX)
                });
                p.file.save(&self.home, &job.project);
                self.picture_state(&job.project, &job.worktree, |s| {
                    *s = PictureState::default();
                });
            }
            Err(_) => self.picture_state(&job.project, &job.worktree, |s| {
                s.taking = false;
                s.wanted = false;
                s.tries += 1;
                s.tried_at = t;
            }),
        }
    }

    /// Drops what is kept about a worktree that is gone.
    fn forget_worktree(&mut self, project: &str, worktree: &str) {
        let _ = std::fs::remove_dir_all(self.home.pictures(project, worktree));
        if let Some(p) = self.projects.get_mut(project) {
            let seen = p.file.seen.remove(worktree).is_some();
            let pictures = p.file.pictures.remove(worktree).is_some();
            if seen || pictures {
                p.file.save(&self.home, project);
            }
        }
    }

    /// How many seconds without a request stop a worktree.
    fn idle_limit(&self) -> u64 {
        // TREEHOST_IDLE_SECONDS shortens the wait, for tests.
        std::env::var("TREEHOST_IDLE_SECONDS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(u64::from(self.settings.idle_minutes) * 60)
    }

    /// When a worktree that runs will stop for being idle.
    fn stops_at(&self, p: &Project, w: &Wt) -> Option<u64> {
        if !self.proxy.running
            || self.settings.idle_minutes == 0
            || p.file.keep_running.contains(&w.key)
        {
            return None;
        }
        self.instances
            .iter()
            .any(|(k, i)| k.0 == p.id && k.1 == w.key && i.state.is_active() && !i.external)
            .then(|| w.last_active + self.idle_limit())
    }

    fn idle_check(&mut self) {
        if !self.proxy.running || self.settings.idle_minutes == 0 {
            return;
        }
        let limit = self.idle_limit();
        let t = now();
        let mut idle: Vec<(String, String)> = Vec::new();
        for p in self.projects.values() {
            for w in &p.worktrees {
                if p.file.keep_running.contains(&w.key) || t.saturating_sub(w.last_active) < limit {
                    continue;
                }
                let active = self.instances.iter().any(|(k, i)| {
                    k.0 == p.id && k.1 == w.key && i.state.is_active() && !i.external
                });
                if active {
                    idle.push((p.id.clone(), w.key.clone()));
                }
            }
        }
        for (p, w) in idle {
            let _ = self.stop(&p, &w, None, "idle", false);
        }
    }

    fn wt(&self, project: &str, key: &str) -> Option<&Wt> {
        self.projects
            .get(project)?
            .worktrees
            .iter()
            .find(|w| w.key == key)
    }

    /// Finds a worktree by key or label.
    fn find_wt(&self, project: &str, worktree: &str) -> Result<(String, String), Refusal> {
        let p = self.find_project(project)?;
        let w = p
            .worktrees
            .iter()
            .find(|w| w.key == worktree || w.label == worktree)
            .ok_or_else(|| {
                Refusal::not_found(format!("{} has no worktree “{worktree}”", p.label))
            })?;
        Ok((p.id.clone(), w.key.clone()))
    }

    /// Finds a project by id or label.
    fn find_project(&self, project: &str) -> Result<&Project, Refusal> {
        self.projects
            .get(project)
            .or_else(|| self.projects.values().find(|p| p.label == project))
            .ok_or_else(|| Refusal::not_found(format!("No project “{project}”")))
    }

    // ---- starting and stopping ------------------------------------------

    fn start(
        &mut self,
        project: &str,
        worktree: &str,
        targets: Option<Vec<StepId>>,
        who: &str,
    ) -> Result<(), Refusal> {
        let (pid, wkey) = self.find_wt(project, worktree)?;
        let p = &self.projects[&pid];
        let recipe = p.file.recipe.clone();
        let targets = match targets {
            Some(t) if !t.is_empty() => {
                if let Some(bad) = t.iter().find(|s| recipe.step(s).is_none()) {
                    return Err(Refusal::not_found(format!("No step “{bad}” in the recipe")));
                }
                t
            }
            _ => match recipe.main_step() {
                Some(s) => vec![s.id.clone()],
                None => return Err(Refusal::invalid("The recipe has no services yet")),
            },
        };
        let plan = order::plan(&recipe, &targets)
            .map_err(|c| Refusal::invalid(treehost_core::Problem::Loop { steps: c.0 }.message()))?;
        // Only problems with what is about to start stop it.
        let planned: Vec<StepId> = plan.iter().flatten().cloned().collect();
        if let Some(problem) = check(&recipe).into_iter().find(|p| p.blocks(&planned)) {
            return Err(Refusal::invalid(problem.message()));
        }
        let fresh = !self
            .instances
            .iter()
            .any(|(k, i)| k.0 == pid && k.1 == wkey && i.state.is_active());
        for id in plan.into_iter().flatten() {
            let key = (pid.clone(), wkey.clone(), id.clone());
            let step = recipe.step(&id).expect("planned steps exist");
            let inst = self.instances.entry(key.clone()).or_insert_with(Inst::new);
            if inst.state == State::Stopping {
                inst.then_start = true;
                continue;
            }
            let rerun = match &inst.state {
                State::Done => fresh && step.kind == Kind::Once,
                State::Off | State::Failed { .. } | State::Blocked { .. } => true,
                _ => false,
            };
            if rerun {
                self.apply(&key, &Event::Start);
            }
        }
        if let Some(w) = self
            .projects
            .get_mut(&pid)
            .and_then(|p| p.worktrees.iter_mut().find(|w| w.key == wkey))
        {
            w.last_active = now();
        }
        if who != "you" {
            let label = self.wt(&pid, &wkey).map(|w| w.label.clone());
            self.activity(
                who,
                format!(
                    "started {}",
                    targets
                        .iter()
                        .map(StepId::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                Some(&pid),
                label,
                None,
            );
        }
        self.advance();
        Ok(())
    }

    fn restart(
        &mut self,
        project: &str,
        worktree: &str,
        targets: Option<Vec<StepId>>,
        who: &str,
    ) -> Result<(), Refusal> {
        let (pid, wkey) = self.find_wt(project, worktree)?;
        let targets = match targets {
            Some(t) if !t.is_empty() => t,
            _ => self
                .instances
                .iter()
                .filter(|(k, i)| k.0 == pid && k.1 == wkey && i.state.is_active())
                .map(|(k, _)| k.2.clone())
                .collect(),
        };
        if targets.is_empty() {
            return self.start(&pid, &wkey, None, who);
        }
        self.stop(&pid, &wkey, Some(targets), who, true)
    }

    fn stop(
        &mut self,
        project: &str,
        worktree: &str,
        targets: Option<Vec<StepId>>,
        who: &str,
        then_start: bool,
    ) -> Result<(), Refusal> {
        let (pid, wkey) = self.find_wt(project, worktree)?;
        let recipe = self.projects[&pid].file.recipe.clone();
        let active: Vec<StepId> = self
            .instances
            .iter()
            .filter(|(k, i)| {
                k.0 == pid
                    && k.1 == wkey
                    && (i.state.is_active() || matches!(i.state, State::Blocked { .. }))
            })
            .map(|(k, _)| k.2.clone())
            .collect();
        let chosen: Vec<StepId> = match &targets {
            Some(t) if !t.is_empty() => {
                // The targets and whatever waits for them.
                let mut set: BTreeSet<StepId> = t.iter().cloned().collect();
                for s in t {
                    set.extend(order::dependents(&recipe, s));
                }
                active.into_iter().filter(|s| set.contains(s)).collect()
            }
            _ => active,
        };
        // Runs of the worktree stop with it, and so do runs that need a stopped step.
        let runs: Vec<Key> = self
            .runs
            .keys()
            .filter(|k| k.0 == pid && k.1 == wkey)
            .filter(|k| {
                targets.is_none()
                    || recipe
                        .action(&k.2)
                        .is_some_and(|a| a.needs.iter().any(|n| chosen.contains(n)))
            })
            .cloned()
            .collect();
        if !then_start {
            for k in runs {
                self.cancel_run(&k);
            }
        }
        // Blocked and waiting ones need no signal.
        for s in &chosen {
            let key = (pid.clone(), wkey.clone(), s.clone());
            let st = self.instances.get(&key).map(|i| i.state.clone());
            if matches!(st, Some(State::Waiting) | Some(State::Blocked { .. })) {
                self.apply(&key, &Event::Stop);
                if then_start {
                    self.apply(&key, &Event::Start);
                }
            } else if then_start && let Some(i) = self.instances.get_mut(&key) {
                i.then_start = true;
            }
        }
        if then_start {
            self.advance();
        }
        let columns = order::stop_order(&recipe, &chosen).unwrap_or_else(|_| vec![chosen.clone()]);
        let columns: Vec<Vec<(Key, u64)>> = columns
            .into_iter()
            .map(|c| {
                c.into_iter()
                    .map(|s| {
                        let key = (pid.clone(), wkey.clone(), s);
                        let g = self.instances.get(&key).map_or(0, |i| i.generation);
                        (key, g)
                    })
                    .collect()
            })
            .collect();
        if who != "you" && !chosen.is_empty() {
            let label = self.wt(&pid, &wkey).map(|w| w.label.clone());
            let what = if then_start {
                "restarted the worktree".to_owned()
            } else if who == "idle" {
                "stopped after being idle".to_owned()
            } else {
                "stopped the worktree".to_owned()
            };
            self.activity(who, what, Some(&pid), label, None);
        }
        let tx = self.tx.clone();
        tokio::spawn(async move {
            for col in columns {
                let _ = tx
                    .send(Cmd::Signal {
                        keys: col.clone(),
                        kill: false,
                    })
                    .await;
                let deadline = Instant::now() + STOP_GRACE;
                loop {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    let (reply, rx) = oneshot::channel();
                    let _ = tx
                        .send(Cmd::AnyActive {
                            keys: col.clone(),
                            reply,
                        })
                        .await;
                    if !rx.await.unwrap_or(false) {
                        break;
                    }
                    if Instant::now() > deadline {
                        let _ = tx
                            .send(Cmd::Signal {
                                keys: col.clone(),
                                kill: true,
                            })
                            .await;
                        break;
                    }
                }
            }
        });
        Ok(())
    }

    /// Sends the stop signal to the launches named by their generation, and
    /// moves them on. A key launched again since is left alone.
    fn signal(&mut self, keys: &[(Key, u64)], kill: bool) {
        for (key, generation) in keys {
            if self
                .instances
                .get(key)
                .is_some_and(|i| i.generation != *generation)
            {
                continue;
            }
            if let Some(inst) = self.instances.get(key) {
                match (&inst.state, inst.pid) {
                    (State::Starting | State::Ready, Some(pid)) => {
                        if kill {
                            procs::kill(pid);
                        } else {
                            procs::terminate(pid);
                        }
                        self.apply(key, &Event::Stop);
                    }
                    (State::Stopping, Some(pid)) => {
                        if kill {
                            procs::kill(pid);
                        }
                    }
                    (State::Ready | State::Starting, None) => {
                        // External: nothing of ours to stop.
                        self.apply(key, &Event::Stop);
                        if let Some(i) = self.instances.get_mut(key) {
                            i.state = State::Off;
                            i.external = false;
                        }
                        self.emit_worktree(&key.0, &key.1);
                    }
                    (State::Waiting | State::Blocked { .. }, _) => {
                        self.apply(key, &Event::Stop);
                    }
                    _ => {}
                }
            }
        }
    }

    /// Stops instances at once, outside a stop's order: their worktree or
    /// project is gone, or their step left the recipe. A process that
    /// ignores SIGTERM is killed after the grace time.
    fn stop_now(&mut self, keys: &[Key]) {
        for key in keys {
            let Some(inst) = self.instances.get(key) else {
                continue;
            };
            if let (true, Some(pid)) = (inst.state.is_active(), inst.pid) {
                procs::terminate_then_kill(pid, STOP_GRACE);
            }
            match inst.state {
                State::Starting | State::Ready | State::Waiting | State::Blocked { .. } => {
                    self.apply(key, &Event::Stop);
                }
                _ => {}
            }
            if let Some(i) = self.instances.get_mut(key) {
                i.then_start = false;
                if i.pid.is_none() {
                    i.state = State::Off;
                }
            }
        }
    }

    /// Applies an event to an instance; announces the change.
    fn apply(&mut self, key: &Key, event: &Event) -> bool {
        let kind = self.step(key).map_or(Kind::Service, |s| s.kind);
        let Some(inst) = self.instances.get_mut(key) else {
            return false;
        };
        let Some(next) = state::next(&inst.state, event, kind) else {
            tracing::debug!(?key, ?event, state = ?inst.state, "event ignored");
            return false;
        };
        tracing::info!(project = %key.0, worktree = %key.1, step = %key.2, from = ?inst.state, to = ?next, "state");
        inst.state = next;
        inst.since = now();
        if !matches!(inst.state, State::Starting)
            && let Some(t) = inst.ready_task.take()
        {
            t.abort();
        }
        if matches!(inst.state, State::Off | State::Failed { .. } | State::Done) {
            inst.pid = None;
            self.dirty_instances = true;
        }
        let (p, w) = (key.0.clone(), key.1.clone());
        self.emit_worktree(&p, &w);
        true
    }

    fn step(&self, key: &Key) -> Option<&Step> {
        self.projects.get(&key.0)?.file.recipe.step(&key.2)
    }

    /// Moves every waiting instance and run as far as it can go.
    fn advance(&mut self) {
        loop {
            let mut moved = false;
            let waiting: Vec<Key> = self
                .instances
                .iter()
                .filter(|(_, i)| i.state == State::Waiting)
                .map(|(k, _)| k.clone())
                .collect();
            for key in waiting {
                let Some(step) = self.step(&key).cloned() else {
                    self.apply(&key, &Event::Stop);
                    continue;
                };
                match self.needs_status(&key.0, &key.1, &step.needs) {
                    NeedStatus::Ready => {
                        self.apply(&key, &Event::NeedsReady);
                        self.launch(&key, &step);
                        moved = true;
                    }
                    NeedStatus::Failed(by) => {
                        self.apply(&key, &Event::NeedFailed(by));
                        moved = true;
                    }
                    NeedStatus::Off(needs) => {
                        for n in needs {
                            let k = (key.0.clone(), key.1.clone(), n);
                            self.instances.entry(k.clone()).or_insert_with(Inst::new);
                            self.apply(&k, &Event::Start);
                        }
                        moved = true;
                    }
                    NeedStatus::Pending => {}
                }
            }
            let runs: Vec<Key> = self
                .runs
                .iter()
                .filter(|(_, r)| r.record.status == RunStatus::Waiting)
                .map(|(k, _)| k.clone())
                .collect();
            for key in runs {
                let Some(action) = self
                    .projects
                    .get(&key.0)
                    .and_then(|p| p.file.recipe.action(&key.2))
                    .cloned()
                else {
                    continue;
                };
                match self.needs_status(&key.0, &key.1, &action.needs) {
                    NeedStatus::Ready => {
                        self.launch_run(&key, &action);
                        moved = true;
                    }
                    NeedStatus::Failed(by) => {
                        self.finish_run(
                            &key,
                            RunStatus::Failed,
                            None,
                            Some(format!("{by} failed, so it did not run")),
                        );
                        moved = true;
                    }
                    NeedStatus::Off(needs) => {
                        // A need was stopped meanwhile: start it again for the run.
                        for n in needs {
                            let k = (key.0.clone(), key.1.clone(), n);
                            self.instances.entry(k.clone()).or_insert_with(Inst::new);
                            self.apply(&k, &Event::Start);
                        }
                        moved = true;
                    }
                    NeedStatus::Pending => {}
                }
            }
            if !moved {
                break;
            }
        }
    }

    fn needs_status(&self, project: &str, worktree: &str, needs: &[StepId]) -> NeedStatus {
        let mut off = Vec::new();
        let mut pending = false;
        for n in needs {
            let key = (project.to_owned(), worktree.to_owned(), n.clone());
            match self.instances.get(&key).map(|i| &i.state) {
                Some(s) if s.lets_dependents_start() => {}
                Some(State::Failed { .. }) => return NeedStatus::Failed(n.clone()),
                Some(State::Blocked { .. }) => return NeedStatus::Failed(n.clone()),
                None | Some(State::Off) => off.push(n.clone()),
                Some(_) => pending = true,
            }
        }
        if !off.is_empty() {
            NeedStatus::Off(off)
        } else if pending {
            NeedStatus::Pending
        } else {
            NeedStatus::Ready
        }
    }

    /// The addresses and ports of a worktree's services, as its steps see them.
    fn siblings(&self, project: &str, worktree: &str) -> Vec<Sibling> {
        let Some(p) = self.projects.get(project) else {
            return Vec::new();
        };
        p.file
            .recipe
            .steps
            .iter()
            .filter(|s| s.kind == Kind::Service)
            .filter_map(|s| {
                let key = (project.to_owned(), worktree.to_owned(), s.id.clone());
                let port = self
                    .instances
                    .get(&key)
                    .and_then(|i| i.port)
                    .or(match s.port {
                        Port::Fixed(p) => Some(p),
                        Port::Auto => None,
                    });
                let url = self.url(project, worktree, s, port)?;
                Some(Sibling {
                    id: s.id.clone(),
                    url,
                    port,
                })
            })
            .collect()
    }

    /// A step's address: through the proxy when it runs, else its port.
    fn url(&self, project: &str, worktree: &str, step: &Step, port: Option<u16>) -> Option<String> {
        let p = self.projects.get(project)?;
        let w = p.worktrees.iter().find(|w| w.key == worktree)?;
        if self.proxy.running {
            let main = p.file.recipe.main_step().is_some_and(|m| m.id == step.id);
            let h = host(
                &p.label,
                (!w.main).then_some(w.label.as_str()),
                step.id.as_str(),
                main,
            );
            Some(match self.proxy.port {
                Some(443) | None => format!("https://{h}"),
                Some(port) => format!("https://{h}:{port}"),
            })
        } else {
            port.map(|p| format!("http://127.0.0.1:{p}"))
        }
    }

    fn launch(&mut self, key: &Key, step: &Step) {
        self.generation += 1;
        let generation = self.generation;
        let Some(p) = self.projects.get(&key.0) else {
            return;
        };
        let Some(w) = p.worktrees.iter().find(|w| w.key == key.1) else {
            return;
        };
        let cwd = w.path.join(&step.folder);
        let pm = p.pm.unwrap_or(PackageManager::Npm);
        let wt_path = w.path.clone();
        let wt_label = w.label.clone();

        // Once-steps whose files did not change are done already.
        let fp_key = format!("{}/{}", key.1, key.2);
        let fingerprint = match &step.when {
            When::FilesChanged { files } => Some(fingerprint(&cwd, files, step)),
            When::EveryStart => None,
        };
        if step.kind == Kind::Once
            && let Some(fpv) = &fingerprint
            && p.file.fingerprints.get(&fp_key) == Some(fpv)
        {
            if let Some(i) = self.instances.get_mut(key) {
                i.generation = generation;
            }
            self.apply(
                key,
                &Event::Exited {
                    code: Some(0),
                    signal: None,
                },
            );
            return;
        }

        // The port.
        let taken: Vec<u16> = self
            .instances
            .iter()
            .filter(|(k, i)| *k != key && i.state.is_active())
            .filter_map(|(_, i)| i.port)
            .collect();
        let previous = self.instances.get(key).and_then(|i| i.port);
        let script = match &step.command {
            Command::Script { name } => {
                scan::package(&wt_path, &step.folder).and_then(|pk| pk.scripts.get(name).cloned())
            }
            Command::Exec { .. } => None,
        };
        // A port written into the script or the command wins over any PORT
        // (field notes), so it is the port to check and to route to.
        let written = match &step.command {
            Command::Script { .. } => script.as_deref().and_then(launch::hardcoded_port),
            Command::Exec { argv } => launch::hardcoded_port(&argv.join(" ")),
        };
        let wanted = match (step.port, written) {
            (Port::Auto, Some(p)) => Port::Fixed(p),
            (p, _) => p,
        };
        let port = match (step.kind, wanted) {
            (Kind::Once, _) => None,
            (Kind::Service, Port::Fixed(port)) => {
                // Another of our instances on this port: the same database step of
                // another worktree is shared (a TCP service any worktree can use);
                // anything else would route this worktree to another one's server.
                let owner = self
                    .instances
                    .iter()
                    .find(|(k, i)| {
                        *k != key && i.state.is_active() && !i.external && i.port == Some(port)
                    })
                    .map(|(k, _)| k.clone());
                if let Some(k) = owner {
                    let shared = k.0 == key.0 && k.2 == key.2 && step.ready == Ready::Port;
                    if !shared {
                        let where_ = self
                            .wt(&k.0, &k.1)
                            .map_or_else(String::new, |w| format!(" in {}", w.label));
                        let msg = format!(
                            "Port {port} is busy with {}{where_}: stop it there first",
                            k.2
                        );
                        self.apply(key, &Event::SpawnFailed(msg));
                        return;
                    }
                }
                if procs::port_in_use(port) {
                    // Already answering: a shared database, or one started by hand.
                    if let Some(i) = self.instances.get_mut(key) {
                        i.generation = generation;
                        i.port = Some(port);
                        i.external = true;
                    }
                    self.apply(key, &Event::ReadyCheckPassed);
                    return;
                }
                Some(port)
            }
            (Kind::Service, Port::Auto) => {
                match previous.filter(|p| !taken.contains(p) && !procs::port_in_use(*p)) {
                    Some(p) => Some(p),
                    None => match procs::free_port(&taken) {
                        Ok(p) => Some(p),
                        Err(e) => {
                            self.apply(key, &Event::SpawnFailed(e.to_string()));
                            return;
                        }
                    },
                }
            }
        };

        let mut argv = launch::argv(&step.command, pm, script.as_deref(), port);
        if uses_mise(&wt_path, &cwd, &self.base_env) {
            argv.splice(
                0..0,
                ["mise".to_owned(), "exec".to_owned(), "--".to_owned()],
            );
        }
        let url = self.url(&key.0, &key.1, step, port);
        let siblings = self.siblings(&key.0, &key.1);
        let ca = self
            .proxy
            .ca_file
            .as_ref()
            .map(|c| c.to_string_lossy().into_owned());
        let env = launch::environment(
            step,
            &launch::Context {
                base: &self.base_env,
                port,
                url: url.as_deref(),
                siblings: &siblings,
                worktree: &wt_label,
                ca_file: ca.as_deref(),
            },
        );
        let log = self.home.log(&key.0, &key.1, key.2.as_str());
        tracing::info!(step = %key.2, ?argv, cwd = %cwd.display(), ?port, "launching");
        let child = match procs::spawn(&argv, &cwd, &env, &log) {
            Ok(c) => c,
            Err(e) => {
                let msg = format!(
                    "Could not start {}: {e}",
                    argv.first().map(String::as_str).unwrap_or("?")
                );
                let _ = std::fs::write(&log, format!("{msg}\n"));
                if let Some(i) = self.instances.get_mut(key) {
                    i.generation = generation;
                }
                self.apply(key, &Event::SpawnFailed(msg));
                return;
            }
        };
        let pid = child.id();
        if let Some(fp) = fingerprint {
            // Remembered on success, in on_exit.
            self.pending_fingerprints.insert(key.clone(), fp);
        }
        let timeout = self.settings.ready_timeout_seconds;
        let inst = self
            .instances
            .get_mut(key)
            .expect("launched instances exist");
        inst.generation = generation;
        inst.pid = pid;
        inst.port = port;
        inst.external = false;
        inst.started_at = now();
        self.dirty_instances = true;

        // Wait for the exit.
        let tx = self.tx.clone();
        let k = key.clone();
        let mut child = child;
        tokio::spawn(async move {
            let status = child.wait().await;
            let (code, signal) = match status {
                Ok(s) => (s.code(), exit_signal(&s)),
                Err(_) => (None, None),
            };
            let _ = tx
                .send(Cmd::Exited {
                    key: k,
                    generation,
                    code,
                    signal,
                })
                .await;
        });
        self.watch_ready(key, generation, &step.ready, port, log, timeout);
        self.emit_worktree(&key.0, &key.1);
    }

    fn watch_ready(
        &mut self,
        key: &Key,
        generation: u64,
        ready: &Ready,
        port: Option<u16>,
        log: PathBuf,
        timeout: u64,
    ) {
        if *ready == Ready::Finished {
            return;
        }
        let tx = self.tx.clone();
        let k = key.clone();
        let ready = ready.clone();
        let task = tokio::spawn(async move {
            let start = Instant::now();
            loop {
                let ok = match &ready {
                    Ready::Address { path } => match port {
                        Some(p) => ready::http(p, path.as_deref()).await,
                        None => false,
                    },
                    Ready::Port => match port {
                        Some(p) => ready::port(p).await,
                        None => false,
                    },
                    Ready::Output { contains } => {
                        let (log, needle) = (log.clone(), contains.clone());
                        tokio::task::spawn_blocking(move || logs::contains(&log, &needle))
                            .await
                            .unwrap_or(false)
                    }
                    Ready::Finished => false,
                };
                if ok {
                    let _ = tx.send(Cmd::ReadyPassed { key: k, generation }).await;
                    return;
                }
                if timeout > 0 && start.elapsed() > Duration::from_secs(timeout) {
                    let _ = tx
                        .send(Cmd::TimedOut {
                            key: k,
                            generation,
                            seconds: timeout,
                        })
                        .await;
                    return;
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        });
        if let Some(i) = self.instances.get_mut(key) {
            i.ready_task = Some(task.abort_handle());
        }
    }

    fn on_exit(&mut self, key: Key, generation: u64, code: Option<i32>, signal: Option<i32>) {
        let Some(inst) = self.instances.get(&key) else {
            return;
        };
        if inst.generation != generation {
            return;
        }
        // Whatever the group left behind goes too.
        if let Some(pid) = inst.pid {
            procs::kill(pid);
        }
        let fp = self.pending_fingerprints.remove(&key);
        let applied = self.apply(&key, &Event::Exited { code, signal });
        if applied
            && code == Some(0)
            && let (Some(fp), Some(p)) = (fp, self.projects.get_mut(&key.0))
            && p.file
                .recipe
                .step(&key.2)
                .is_some_and(|s| s.kind == Kind::Once)
        {
            p.file
                .fingerprints
                .insert(format!("{}/{}", key.1, key.2), fp);
            p.file.save(&self.home, &key.0);
        }
        // A restart, or a start asked for while it was stopping: start it now,
        // as a new launch, so the stop that ended the old one leaves it alone.
        let restart = self
            .instances
            .get(&key)
            .is_some_and(|i| i.then_start && i.state == State::Off);
        if restart {
            self.generation += 1;
            let g = self.generation;
            if let Some(i) = self.instances.get_mut(&key) {
                i.then_start = false;
                i.generation = g;
            }
            self.apply(&key, &Event::Start);
        }
        self.advance();
    }

    // ---- actions ------------------------------------------------------------

    fn run_action(
        &mut self,
        project: &str,
        worktree: &str,
        action: StepId,
        who: &str,
    ) -> Result<(), Refusal> {
        let (pid, wkey) = self.find_wt(project, worktree)?;
        let recipe = self.projects[&pid].file.recipe.clone();
        let a = recipe
            .action(&action)
            .cloned()
            .ok_or_else(|| Refusal::not_found(format!("No action “{action}” in the recipe")))?;
        let key = (pid.clone(), wkey.clone(), action.clone());
        if self
            .runs
            .get(&key)
            .is_some_and(|r| matches!(r.record.status, RunStatus::Waiting | RunStatus::Running))
        {
            return Ok(()); // Joins the run already going.
        }
        // Start what it needs first, so a refusal leaves no run behind.
        if !a.needs.is_empty() {
            self.start(&pid, &wkey, Some(a.needs.clone()), "you")?;
        }
        self.runs.insert(
            key.clone(),
            Run {
                record: RunRecord {
                    status: RunStatus::Waiting,
                    who: who.to_owned(),
                    started_at: now(),
                    finished_at: None,
                    exit_code: None,
                    summary: None,
                    last_lines: vec![],
                    note: None,
                },
                pid: None,
                generation: 0,
            },
        );
        if who != "you" {
            let label = self.wt(&pid, &wkey).map(|w| w.label.clone());
            self.activity(who, format!("ran {action}"), Some(&pid), label, None);
        }
        self.emit_worktree(&pid, &wkey);
        self.advance();
        Ok(())
    }

    fn launch_run(&mut self, key: &Key, action: &treehost_core::Action) {
        self.generation += 1;
        let generation = self.generation;
        let Some(p) = self.projects.get(&key.0) else {
            return;
        };
        let Some(w) = p.worktrees.iter().find(|w| w.key == key.1) else {
            return;
        };
        let cwd = w.path.join(&action.folder);
        let pm = p.pm.unwrap_or(PackageManager::Npm);
        let mut argv = launch::argv(&action.command, pm, None, None);
        if uses_mise(&w.path, &cwd, &self.base_env) {
            argv.splice(
                0..0,
                ["mise".to_owned(), "exec".to_owned(), "--".to_owned()],
            );
        }
        // An action is launched like a once-step, without a port of its own.
        let as_step = Step {
            id: action.id.clone(),
            folder: action.folder.clone(),
            command: action.command.clone(),
            kind: Kind::Once,
            ready: Ready::Finished,
            needs: action.needs.clone(),
            main: false,
            port: Port::Auto,
            when: When::EveryStart,
            env: BTreeMap::new(),
        };
        let siblings = self.siblings(&key.0, &key.1);
        let ca = self
            .proxy
            .ca_file
            .as_ref()
            .map(|c| c.to_string_lossy().into_owned());
        let mut env = launch::environment(
            &as_step,
            &launch::Context {
                base: &self.base_env,
                port: None,
                url: None,
                siblings: &siblings,
                worktree: &w.label,
                ca_file: ca.as_deref(),
            },
        );
        env.insert("CI".into(), "1".into());
        let log = self.home.log(&key.0, &key.1, &format!("action-{}", key.2));
        match procs::spawn(&argv, &cwd, &env, &log) {
            Ok(mut child) => {
                let pid = child.id();
                if let Some(r) = self.runs.get_mut(key) {
                    r.record.status = RunStatus::Running;
                    r.record.started_at = now();
                    r.pid = pid;
                    r.generation = generation;
                }
                let tx = self.tx.clone();
                let k = key.clone();
                tokio::spawn(async move {
                    let code = child.wait().await.ok().and_then(|s| s.code());
                    let _ = tx
                        .send(Cmd::RunExited {
                            key: k,
                            generation,
                            code,
                        })
                        .await;
                });
                self.emit_worktree(&key.0, &key.1);
            }
            Err(e) => {
                let note = format!(
                    "Could not start {}: {e}",
                    argv.first().map(String::as_str).unwrap_or("?")
                );
                self.finish_run(key, RunStatus::Failed, None, Some(note));
            }
        }
    }

    fn on_run_exit(&mut self, key: Key, generation: u64, code: Option<i32>) {
        let Some(r) = self.runs.get(&key) else { return };
        if r.generation != generation || r.record.status != RunStatus::Running {
            return;
        }
        if let Some(pid) = r.pid {
            procs::kill(pid);
        }
        let status = if code == Some(0) {
            RunStatus::Passed
        } else {
            RunStatus::Failed
        };
        self.finish_run(&key, status, code, None);
    }

    fn cancel_run(&mut self, key: &Key) {
        let Some(r) = self.runs.get(key) else { return };
        if !matches!(r.record.status, RunStatus::Waiting | RunStatus::Running) {
            return;
        }
        if let Some(pid) = r.pid {
            procs::terminate_then_kill(pid, STOP_GRACE);
        }
        self.finish_run(key, RunStatus::Cancelled, None, Some("Stopped".into()));
    }

    fn finish_run(
        &mut self,
        key: &Key,
        status: RunStatus,
        code: Option<i32>,
        note: Option<String>,
    ) {
        let log = self.home.log(&key.0, &key.1, &format!("action-{}", key.2));
        let lines = logs::last_lines(&log, 80);
        let Some(r) = self.runs.get_mut(key) else {
            return;
        };
        r.record.status = status;
        r.record.finished_at = Some(now());
        r.record.exit_code = code;
        r.record.summary = logs::test_summary(&lines);
        r.record.last_lines = lines[lines.len().saturating_sub(30)..].to_vec();
        r.record.note = note;
        r.pid = None;
        let record = r.record.clone();
        if let Some(p) = self.projects.get_mut(&key.0) {
            p.file.runs.insert(format!("{}/{}", key.1, key.2), record);
            p.file.save(&self.home, &key.0);
        }
        self.emit_worktree(&key.0, &key.1);
    }

    // ---- recipes ------------------------------------------------------------

    fn set_recipe(
        &mut self,
        project: &str,
        recipe: Recipe,
        who: &str,
        dry_run: bool,
    ) -> Result<RecipeOutcome, Refusal> {
        let pid = self.find_project(project)?.id.clone();
        let problems: Vec<ProblemView> = check(&recipe).iter().map(problem_view).collect();
        let columns = order::columns(&recipe).unwrap_or_default();
        let before = self.projects[&pid].file.recipe.clone();
        let summary = describe_change(&before, &recipe);
        if dry_run || !problems.is_empty() || before == recipe {
            return Ok(RecipeOutcome {
                saved: false,
                change: None,
                problems,
                columns,
                summary,
            });
        }
        let change = {
            let p = self.projects.get_mut(&pid).expect("found above");
            let id = p.file.change_recipe(recipe, who, summary.clone());
            p.file.save(&self.home, &pid);
            id
        };
        self.forget_removed_steps(&pid);
        self.activity(
            who,
            format!("changed the recipe: {summary}"),
            Some(&pid),
            None,
            Some(change),
        );
        self.emit_project(&pid);
        Ok(RecipeOutcome {
            saved: true,
            change: Some(change),
            problems,
            columns,
            summary,
        })
    }

    fn undo(&mut self, project: &str, change: Option<u64>, who: &str) -> Result<(), Refusal> {
        let pid = self.find_project(project)?.id.clone();
        let undone = {
            let p = self.projects.get_mut(&pid).expect("found above");
            let c = p
                .file
                .undo(change)
                .ok_or_else(|| Refusal::not_found("Nothing to undo"))?;
            p.file.save(&self.home, &pid);
            c
        };
        self.forget_removed_steps(&pid);
        self.activity(
            who,
            format!("undid “{}”", undone.summary),
            Some(&pid),
            None,
            None,
        );
        self.emit_project(&pid);
        Ok(())
    }

    /// Stops and forgets instances of steps no longer in the recipe.
    fn forget_removed_steps(&mut self, pid: &str) {
        let recipe = self.projects[pid].file.recipe.clone();
        let gone: Vec<Key> = self
            .instances
            .keys()
            .filter(|k| k.0 == pid && recipe.step(&k.2).is_none())
            .cloned()
            .collect();
        self.stop_now(&gone);
        for k in gone {
            if self.instances.get(&k).is_some_and(|i| !i.state.is_active()) {
                self.instances.remove(&k);
            }
        }
    }

    fn keep(&mut self, project: &str, worktree: &str, keep: bool) -> Result<(), Refusal> {
        let (pid, wkey) = self.find_wt(project, worktree)?;
        let p = self.projects.get_mut(&pid).expect("found above");
        if keep {
            p.file.keep_running.insert(wkey.clone());
        } else {
            p.file.keep_running.remove(&wkey);
        }
        p.file.save(&self.home, &pid);
        self.emit_worktree(&pid, &wkey);
        Ok(())
    }

    // ---- adoption -------------------------------------------------------------

    fn save_instances(&self) {
        let list: Vec<InstanceRecord> = self
            .instances
            .iter()
            .filter_map(|(k, i)| {
                let pid = i.pid?;
                Some(InstanceRecord {
                    project: k.0.clone(),
                    worktree: k.1.clone(),
                    step: k.2.clone(),
                    pid,
                    port: i.port,
                    process_start: procs::start_time(pid).unwrap_or(0),
                    started_at: i.started_at,
                })
            })
            .collect();
        if let Err(e) = write_json(&self.home.instances(), &list) {
            tracing::warn!(error = %e, "could not save running instances");
        }
    }

    /// Adopts processes a previous run of the service started.
    fn adopt(&mut self) {
        let list: Vec<InstanceRecord> = read_json(&self.home.instances()).unwrap_or_default();
        for r in list {
            let key = (r.project.clone(), r.worktree.clone(), r.step.clone());
            let Some(step) = self.step(&key).cloned() else {
                continue;
            };
            if self.wt(&r.project, &r.worktree).is_none() || !procs::alive(r.pid) {
                continue;
            }
            if r.process_start != 0 && procs::start_time(r.pid) != Some(r.process_start) {
                continue; // Another process got the same pid.
            }
            self.generation += 1;
            let generation = self.generation;
            let inst = self.instances.entry(key.clone()).or_insert_with(Inst::new);
            inst.state = State::Starting;
            inst.since = now();
            inst.pid = Some(r.pid);
            inst.port = r.port;
            inst.generation = generation;
            inst.started_at = r.started_at;
            tracing::info!(step = %key.2, pid = r.pid, "adopted");
            // Its idle time starts again from now, not from the service's start.
            if let Some(w) = self
                .projects
                .get_mut(&r.project)
                .and_then(|p| p.worktrees.iter_mut().find(|w| w.key == r.worktree))
            {
                w.last_active = now();
            }
            let log = self.home.log(&key.0, &key.1, key.2.as_str());
            let ready = if step.ready == Ready::Finished {
                Ready::Port
            } else {
                step.ready.clone()
            };
            self.watch_ready(
                &key,
                generation,
                &ready,
                r.port,
                log,
                self.settings.ready_timeout_seconds,
            );
            // Not our child: poll for its exit.
            let tx = self.tx.clone();
            let k = key.clone();
            let pid = r.pid;
            tokio::spawn(async move {
                while procs::alive(pid) {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
                let _ = tx
                    .send(Cmd::Exited {
                        key: k,
                        generation,
                        code: None,
                        signal: None,
                    })
                    .await;
            });
            self.emit_worktree(&key.0, &key.1);
        }
        self.dirty_instances = true;
    }

    // ---- views and updates ----------------------------------------------------

    fn snapshot(&self) -> Snapshot {
        let mut projects: Vec<ProjectView> = self
            .projects
            .values()
            .map(|p| self.project_view(p))
            .collect();
        projects.sort_by(|a, b| a.label.cmp(&b.label));
        Snapshot {
            version: crate::VERSION.into(),
            projects,
            settings: self.settings.clone(),
            proxy: self.proxy.clone(),
            camera: self.camera.clone(),
        }
    }

    fn project_view(&self, p: &Project) -> ProjectView {
        ProjectView {
            id: p.id.clone(),
            label: p.label.clone(),
            name: p.name.clone(),
            path: p.main.clone(),
            package_manager: p.pm.map(PackageManager::program),
            recipe: p.file.recipe.clone(),
            problems: check(&p.file.recipe).iter().map(problem_view).collect(),
            columns: order::columns(&p.file.recipe).unwrap_or_default(),
            history: p
                .file
                .history
                .iter()
                .rev()
                .take(10)
                .map(|c| ChangeView {
                    id: c.id,
                    at: c.at,
                    who: c.who.clone(),
                    summary: c.summary.clone(),
                })
                .collect(),
            pages: Self::pages(p),
            worktrees: p
                .worktrees
                .iter()
                .map(|w| self.worktree_view(p, w))
                .collect(),
        }
    }

    fn worktree_view(&self, p: &Project, w: &Wt) -> WorktreeView {
        let mut instances = BTreeMap::new();
        for s in &p.file.recipe.steps {
            let key = (p.id.clone(), w.key.clone(), s.id.clone());
            let inst = self.instances.get(&key);
            let state = inst.map_or(State::Off, |i| i.state.clone());
            let port = inst.and_then(|i| i.port);
            let url = if s.kind == Kind::Service {
                self.url(&p.id, &w.key, s, port)
            } else {
                None
            };
            let (cause, excerpt) = match &state {
                State::Failed { reason } => {
                    let lines = logs::last_lines(&self.home.log(&p.id, &w.key, s.id.as_str()), 60);
                    (
                        treehost_core::cause::cause(reason, &lines),
                        treehost_core::cause::telling(&lines, 8),
                    )
                }
                _ => (None, Vec::new()),
            };
            instances.insert(
                s.id.clone(),
                InstanceView {
                    state,
                    port: port.filter(|_| inst.is_some_and(|i| i.state.is_active())),
                    url,
                    pid: inst.and_then(|i| i.pid),
                    since: inst.map_or(0, |i| i.since),
                    external: inst.is_some_and(|i| i.external),
                    cause,
                    excerpt,
                },
            );
        }
        let mut runs: BTreeMap<StepId, RunRecord> = BTreeMap::new();
        for a in &p.file.recipe.actions {
            let key = (p.id.clone(), w.key.clone(), a.id.clone());
            if let Some(r) = self.runs.get(&key) {
                runs.insert(a.id.clone(), r.record.clone());
            } else if let Some(r) = p.file.runs.get(&format!("{}/{}", w.key, a.id)) {
                runs.insert(a.id.clone(), r.clone());
            }
        }
        let summary = summarize(instances.values().map(|i| &i.state));
        let url = p.file.recipe.main_step().and_then(|m| {
            let port = self
                .instances
                .get(&(p.id.clone(), w.key.clone(), m.id.clone()))
                .and_then(|i| i.port);
            self.url(&p.id, &w.key, m, port)
        });
        let since = self
            .instances
            .iter()
            .filter(|(k, i)| k.0 == p.id && k.1 == w.key && i.state == State::Ready)
            .map(|(_, i)| i.since)
            .min();
        WorktreeView {
            key: w.key.clone(),
            label: w.label.clone(),
            branch: w.branch.clone(),
            path: w.path.clone(),
            main: w.main,
            summary,
            keep_running: p.file.keep_running.contains(&w.key),
            url,
            since,
            stops_at: self.stops_at(p, w),
            instances,
            runs,
            work: w.work.clone(),
            unseen: self.unseen(p, w),
            pictures: p.file.pictures.get(&w.key).cloned().unwrap_or_default(),
            taking_picture: w.picture.taking || w.picture.wanted,
        }
    }

    /// Tells whoever listens. Without anyone, only that something changed.
    fn emit(&self, update: impl FnOnce() -> Update) {
        self.version.fetch_add(1, Ordering::AcqRel);
        if self.updates.receiver_count() > 0 {
            let _ = self.updates.send(update());
        }
    }

    fn emit_snapshot(&self) {
        self.emit(|| Update::Snapshot {
            snapshot: Box::new(self.snapshot()),
        });
    }

    fn emit_project(&self, id: &str) {
        if let Some(p) = self.projects.get(id) {
            self.emit(|| Update::Project {
                project: Box::new(self.project_view(p)),
            });
        }
    }

    fn emit_worktree(&self, project: &str, worktree: &str) {
        if let Some(p) = self.projects.get(project)
            && let Some(w) = p.worktrees.iter().find(|w| w.key == worktree)
        {
            self.emit(|| Update::Worktree {
                project: project.to_owned(),
                worktree: Box::new(self.worktree_view(p, w)),
            });
        }
    }

    fn activity(
        &self,
        who: &str,
        what: String,
        project: Option<&str>,
        worktree: Option<String>,
        change: Option<u64>,
    ) {
        let a = Activity {
            at: now(),
            who: who.to_owned(),
            what,
            project: project
                .and_then(|id| self.projects.get(id))
                .map(|p| p.label.clone()),
            worktree,
            change,
        };
        log_activity(&self.home, &a);
        self.emit(|| Update::Activity { activity: a });
    }

    /// The project, worktree and step a host name belongs to.
    fn route_for(&self, host_name: &str) -> Option<(String, String, StepId)> {
        let h = host_name
            .split(':')
            .next()?
            .trim_end_matches('.')
            .to_ascii_lowercase();
        let rest = h.strip_suffix(".localhost")?;
        let labels: Vec<&str> = rest.split('.').collect();
        for p in self.projects.values() {
            let Some((&last, before)) = labels.split_last() else {
                continue;
            };
            if last != p.label {
                continue;
            }
            let main_step = p.file.recipe.main_step()?.id.clone();
            let main_wt = p.worktrees.iter().find(|w| w.main)?;
            let by_label = |l: &str| p.worktrees.iter().find(|w| !w.main && w.label == l);
            let step_named = |l: &str| {
                p.file
                    .recipe
                    .step(&StepId::new(l))
                    .filter(|s| s.kind == Kind::Service)
                    .map(|s| s.id.clone())
            };
            return match before {
                [] => Some((p.id.clone(), main_wt.key.clone(), main_step)),
                [one] => {
                    if let Some(w) = by_label(one) {
                        Some((p.id.clone(), w.key.clone(), main_step))
                    } else {
                        step_named(one).map(|s| (p.id.clone(), main_wt.key.clone(), s))
                    }
                }
                [step, wt] => {
                    let w = by_label(wt)?;
                    step_named(step).map(|s| (p.id.clone(), w.key.clone(), s))
                }
                _ => None,
            };
        }
        None
    }
}

/// A page as a path: `/pricing`, from `pricing` or a pasted address.
fn page_path(page: &str) -> Result<String, Refusal> {
    let page = page.trim();
    let path = match page.split_once("://") {
        Some((_, rest)) => rest.find('/').map_or("/", |i| &rest[i..]),
        None => page,
    };
    let path = if path.starts_with('/') {
        path.to_owned()
    } else {
        format!("/{path}")
    };
    if path.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(Refusal::invalid(format!("“{path}” is not a page's path")));
    }
    Ok(path)
}

enum NeedStatus {
    Ready,
    Pending,
    Failed(StepId),
    Off(Vec<StepId>),
}

fn problem_view(p: &treehost_core::Problem) -> ProblemView {
    let code = serde_json::to_value(p)
        .ok()
        .and_then(|v| v.get("code").and_then(|c| c.as_str()).map(str::to_owned))
        .unwrap_or_default();
    ProblemView {
        code,
        message: p.message(),
    }
}

/// A short description of what changed between two recipes.
fn describe_change(before: &Recipe, after: &Recipe) -> String {
    let ids = |r: &Recipe| {
        r.steps
            .iter()
            .map(|s| s.id.clone())
            .chain(r.actions.iter().map(|a| a.id.clone()))
            .collect::<BTreeSet<_>>()
    };
    let (b, a) = (ids(before), ids(after));
    let added: Vec<&str> = a.difference(&b).map(StepId::as_str).collect();
    let removed: Vec<&str> = b.difference(&a).map(StepId::as_str).collect();
    let mut changed: Vec<&str> = Vec::new();
    for s in &after.steps {
        if before.step(&s.id).is_some_and(|old| old != s) {
            changed.push(s.id.as_str());
        }
    }
    for x in &after.actions {
        if before.action(&x.id).is_some_and(|old| old != x) {
            changed.push(x.id.as_str());
        }
    }
    let mut parts = Vec::new();
    if !added.is_empty() {
        parts.push(format!("added {}", added.join(", ")));
    }
    if !removed.is_empty() {
        parts.push(format!("removed {}", removed.join(", ")));
    }
    if !changed.is_empty() {
        parts.push(format!("changed {}", changed.join(", ")));
    }
    if parts.is_empty() {
        let order_b: Vec<_> = before.steps.iter().map(|s| &s.id).collect();
        let order_a: Vec<_> = after.steps.iter().map(|s| &s.id).collect();
        if order_a != order_b {
            return "reordered the steps".into();
        }
        return "no change".into();
    }
    parts.join("; ")
}

/// The fingerprint of a once-step's files: their sizes and contents, and the
/// step itself, so changing the command runs it again.
fn fingerprint(cwd: &Path, files: &[String], step: &Step) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |bytes: &[u8]| {
        for b in bytes {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    feed(
        serde_json::to_string(&step.command)
            .unwrap_or_default()
            .as_bytes(),
    );
    for f in files {
        feed(f.as_bytes());
        match std::fs::read(cwd.join(f)) {
            Ok(bytes) => feed(&bytes),
            Err(_) => feed(b"<missing>"),
        }
    }
    format!("{h:016x}")
}

/// Whether to run a step through `mise exec`, so it gets the tool versions the
/// worktree asks for.
fn uses_mise(root: &Path, cwd: &Path, env: &BTreeMap<String, String>) -> bool {
    let has_config = |d: &Path| {
        ["mise.toml", ".mise.toml", ".tool-versions"]
            .iter()
            .any(|f| d.join(f).is_file())
    };
    if !(has_config(root) || has_config(cwd)) {
        return false;
    }
    env.get("PATH")
        .is_some_and(|path| std::env::split_paths(path).any(|d| d.join("mise").is_file()))
}

fn exit_signal(status: &std::process::ExitStatus) -> Option<i32> {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        status.signal()
    }
    #[cfg(not(unix))]
    {
        let _ = status;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_changes() {
        let mut a = scan_like();
        let b = a.clone();
        a.steps[0].needs.clear();
        assert_eq!(describe_change(&b, &a), "changed web");
        let mut c = b.clone();
        c.steps.pop();
        assert_eq!(describe_change(&b, &c), "removed web");
        assert_eq!(describe_change(&b, &b), "no change");
    }

    #[test]
    fn looks_at_worktrees_when_something_moved() {
        let mut look = Look::new();
        let t = Instant::now();
        let after = |s| t + Duration::from_secs(s);
        assert!(look.due(7, t));
        // Git may still be writing the new worktree.
        assert!(look.due(7, after(2)));
        assert!(look.due(7, after(9)));
        // Then only now and then...
        assert!(!look.due(7, after(12)));
        assert!(!look.due(7, after(38)));
        assert!(look.due(7, after(40)));
        assert!(!look.due(7, after(42)));
        // ...or at once.
        assert!(look.due(8, after(44)));
        assert!(look.due(8, after(46)));
    }

    fn scan_like() -> Recipe {
        serde_json::from_str(
            r#"{"steps":[{"id":"web","command":{"type":"script","name":"dev"},"kind":"service","ready":{"type":"address"},"needs":["x"]}]}"#,
        )
        .unwrap()
    }
}
