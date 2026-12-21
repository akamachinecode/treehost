//! Processes: start a step in its own process group with its output going to
//! a file, signal the whole group, and tell whether a process still runs.
//!
//! Output goes to a file, not a pipe, so an app keeps running when the
//! service stops or crashes: nothing breaks under it, and the service adopts it
//! when it comes back (ADR-0033).

use std::collections::BTreeMap;
use std::path::Path;
use tokio::process::{Child, Command};

/// Starts `argv` in `cwd` with exactly `env`, in a new process group, with
/// stdout and stderr appended to `log` (emptied first).
pub fn spawn(
    argv: &[String],
    cwd: &Path,
    env: &BTreeMap<String, String>,
    log: &Path,
) -> std::io::Result<Child> {
    let (program, args) = argv
        .split_first()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "empty command"))?;
    if let Some(dir) = log.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let out = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(log)?;
    let err = out.try_clone()?;
    let program = resolve(program, env.get("PATH").map(String::as_str), cwd);
    let mut cmd = Command::new(program);
    cmd.args(args)
        .current_dir(cwd)
        .env_clear()
        .envs(env)
        .stdin(std::process::Stdio::null())
        .stdout(out)
        .stderr(err)
        .kill_on_drop(false);
    #[cfg(unix)]
    cmd.process_group(0);
    #[cfg(windows)]
    {
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
    }
    cmd.spawn()
}

/// Finds a program in the step's own `PATH`, so the user's tools are found even
/// when the service itself started with a short `PATH`.
fn resolve(program: &str, path: Option<&str>, cwd: &Path) -> std::path::PathBuf {
    let p = Path::new(program);
    if p.components().count() > 1 {
        return if p.is_absolute() {
            p.to_path_buf()
        } else {
            cwd.join(p)
        };
    }
    if let Some(path) = path {
        for dir in std::env::split_paths(path) {
            let candidate = dir.join(program);
            if candidate.is_file() {
                return candidate;
            }
            #[cfg(windows)]
            for ext in ["exe", "cmd", "bat"] {
                let c = candidate.with_extension(ext);
                if c.is_file() {
                    return c;
                }
            }
        }
    }
    p.to_path_buf()
}

/// Asks a process group to stop (SIGTERM on Unix).
pub fn terminate(pid: u32) {
    #[cfg(unix)]
    {
        use nix::sys::signal::{Signal, killpg};
        use nix::unistd::Pid;
        let _ = killpg(Pid::from_raw(pid as i32), Signal::SIGTERM);
    }
    #[cfg(windows)]
    taskkill(pid, false);
}

/// Asks a process group to stop, and ends it after `grace` if it is still
/// the same process by then (its start time tells a reused pid apart).
pub fn terminate_then_kill(pid: u32, grace: std::time::Duration) {
    let started = start_time(pid);
    terminate(pid);
    std::thread::spawn(move || {
        std::thread::sleep(grace);
        if started.is_some() && start_time(pid) == started {
            kill(pid);
        }
    });
}

/// Ends a process group at once (SIGKILL on Unix).
pub fn kill(pid: u32) {
    #[cfg(unix)]
    {
        use nix::sys::signal::{Signal, killpg};
        use nix::unistd::Pid;
        let _ = killpg(Pid::from_raw(pid as i32), Signal::SIGKILL);
    }
    #[cfg(windows)]
    taskkill(pid, true);
}

#[cfg(windows)]
fn taskkill(pid: u32, force: bool) {
    let mut c = std::process::Command::new("taskkill");
    c.args(["/PID", &pid.to_string(), "/T"]);
    if force {
        c.arg("/F");
    }
    let _ = c.output();
}

/// Whether a process with this id exists.
pub fn alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        use nix::sys::signal::kill;
        use nix::unistd::Pid;
        match kill(Pid::from_raw(pid as i32), None) {
            Ok(()) => true,
            Err(nix::errno::Errno::EPERM) => true,
            Err(_) => false,
        }
    }
    #[cfg(not(unix))]
    {
        start_time(pid).is_some()
    }
}

/// When a process started, in seconds since the epoch. With the pid, it tells
/// a process apart from a later one that got the same pid.
pub fn start_time(pid: u32) -> Option<u64> {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
    let mut sys = System::new();
    let pid = Pid::from_u32(pid);
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing(),
    );
    sys.process(pid).map(sysinfo::Process::start_time)
}

/// Whether something accepts connections on this port of 127.0.0.1.
pub fn port_in_use(port: u16) -> bool {
    std::net::TcpListener::bind(("127.0.0.1", port)).is_err()
}

/// A free port on 127.0.0.1, other than those in `taken`.
pub fn free_port(taken: &[u16]) -> std::io::Result<u16> {
    for _ in 0..50 {
        let l = std::net::TcpListener::bind(("127.0.0.1", 0))?;
        let p = l.local_addr()?.port();
        if !taken.contains(&p) {
            return Ok(p);
        }
    }
    Err(std::io::Error::other("no free port"))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn spawns_into_a_log_and_kills_the_group() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("x/out.log");
        let mut env = BTreeMap::new();
        env.insert("PATH".to_owned(), std::env::var("PATH").unwrap());
        env.insert("GREETING".to_owned(), "hello".to_owned());
        let argv: Vec<String> = ["sh", "-c", "echo $GREETING; sleep 30 & wait"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let mut child = spawn(&argv, dir.path(), &env, &log).unwrap();
        let pid = child.id().unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert!(alive(pid));
        assert!(start_time(pid).is_some());
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "hello\n");
        terminate(pid);
        let status = tokio::time::timeout(std::time::Duration::from_secs(5), child.wait())
            .await
            .unwrap()
            .unwrap();
        assert!(!status.success());
        // The background sleep was in the same group and is gone too.
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        let out = std::process::Command::new("pgrep")
            .args(["-g", &pid.to_string()])
            .output()
            .unwrap();
        assert!(out.stdout.is_empty(), "group still alive");
    }

    #[test]
    fn ports() {
        let p = free_port(&[]).unwrap();
        assert!(!port_in_use(p));
        let l = std::net::TcpListener::bind(("127.0.0.1", p)).unwrap();
        assert!(port_in_use(p));
        drop(l);
    }
}
