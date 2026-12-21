//! Making the system and the browsers trust Portplane's authority, and (on
//! Linux) letting Portplane serve port 443. These are the only steps that
//! need the user's password; each one asks through the system's own dialog
//! or the terminal's sudo (ADR-0020).

use std::path::Path;
use std::process::Command;

/// The file name the authority gets in system stores.
#[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
const STORE_NAME: &str = "portplane-next";

/// Whether the system trusts the authority, as far as Portplane can tell.
pub fn is_trusted(ca: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        Command::new("security")
            .args(["verify-cert", "-c"])
            .arg(ca)
            .args(["-p", "ssl"])
            .output()
            .is_ok_and(|o| o.status.success())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let ours = std::fs::read(ca).unwrap_or_default();
        linux_anchor_paths()
            .iter()
            .any(|p| std::fs::read(p).is_ok_and(|b| b == ours))
    }
    #[cfg(windows)]
    {
        let _ = ca;
        Command::new("certutil")
            .args(["-user", "-verifystore", "Root", crate::ca::CA_NAME])
            .output()
            .is_ok_and(|o| o.status.success())
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn linux_anchor_paths() -> Vec<std::path::PathBuf> {
    vec![
        format!("/etc/pki/ca-trust/source/anchors/{STORE_NAME}.pem").into(),
        format!("/usr/local/share/ca-certificates/{STORE_NAME}.crt").into(),
        format!("/etc/ca-certificates/trust-source/anchors/{STORE_NAME}.crt").into(),
    ]
}

/// What `trust` did, step by step, for the window and the CLI to show.
#[derive(Debug, Default, serde::Serialize)]
pub struct Report {
    /// Steps that worked.
    pub done: Vec<String>,
    /// Steps that failed or were skipped, with why.
    pub problems: Vec<String>,
}

/// Trusts the authority in the system store and in browsers with their own
/// store, and on Linux lets `exe` bind port 443. Asks for the password once.
pub fn trust(ca: &Path, exe: &Path) -> Report {
    let mut r = Report::default();
    #[cfg(target_os = "macos")]
    {
        let _ = exe;
        // The login keychain: macOS asks for the password in its own dialog.
        let keychain = dirs::home_dir()
            .map(|h| h.join("Library/Keychains/login.keychain-db"))
            .unwrap_or_default();
        let out = Command::new("security")
            .args(["add-trusted-cert", "-r", "trustRoot", "-p", "ssl", "-k"])
            .arg(&keychain)
            .arg(ca)
            .output();
        match out {
            Ok(o) if o.status.success() => r.done.push("Trusted in your login keychain".into()),
            Ok(o) => r.problems.push(format!(
                "Keychain: {}",
                String::from_utf8_lossy(&o.stderr).trim()
            )),
            Err(e) => r.problems.push(format!("Keychain: {e}")),
        }
        firefox(ca, &mut r);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        // One privileged script: the system store, then the port capability.
        // The paths come in as arguments ($1, $2), never inside the script.
        let (dir, update) = if Path::new("/etc/pki/ca-trust/source/anchors").is_dir() {
            (
                "/etc/pki/ca-trust/source/anchors",
                format!(
                    "cp \"$1\" /etc/pki/ca-trust/source/anchors/{STORE_NAME}.pem && update-ca-trust"
                ),
            )
        } else if Path::new("/usr/local/share/ca-certificates").is_dir() {
            (
                "/usr/local/share/ca-certificates",
                format!(
                    "cp \"$1\" /usr/local/share/ca-certificates/{STORE_NAME}.crt && update-ca-certificates"
                ),
            )
        } else {
            (
                "/etc/ca-certificates/trust-source/anchors",
                format!(
                    "cp \"$1\" /etc/ca-certificates/trust-source/anchors/{STORE_NAME}.crt && trust extract-compat"
                ),
            )
        };
        let script =
            format!("{update} || exit 10; setcap cap_net_bind_service=+ep \"$2\" || exit 11");
        let elevate = if std::env::var_os("DISPLAY").is_some()
            || std::env::var_os("WAYLAND_DISPLAY").is_some()
        {
            "pkexec"
        } else {
            "sudo"
        };
        let status = Command::new(elevate)
            .args(["sh", "-c", &script, "sh"])
            .arg(ca)
            .arg(exe)
            .status();
        match status.map(|s| s.code()) {
            Ok(Some(0)) => {
                r.done.push(format!("Trusted in the system store ({dir})"));
                r.done.push("Allowed Portplane to serve port 443".into());
            }
            Ok(Some(11)) => {
                r.done.push(format!("Trusted in the system store ({dir})"));
                r.problems.push("Could not let Portplane serve port 443 (setcap failed); addresses keep a port number".into());
            }
            Ok(Some(10)) => r
                .problems
                .push("Could not add the certificate to the system store".into()),
            Ok(_) => r
                .problems
                .push("The system store was not changed: the password was not given".into()),
            Err(e) => r.problems.push(format!("{elevate}: {e}")),
        }
        nss(ca, &mut r);
    }
    #[cfg(windows)]
    {
        let _ = exe;
        match Command::new("certutil")
            .args(["-user", "-addstore", "Root"])
            .arg(ca)
            .output()
        {
            Ok(o) if o.status.success() => r.done.push("Trusted in your certificate store".into()),
            Ok(o) => r
                .problems
                .push(String::from_utf8_lossy(&o.stdout).trim().to_owned()),
            Err(e) => r.problems.push(e.to_string()),
        }
    }
    r
}

/// Chrome and Firefox on Linux, and Firefox everywhere, keep their own store.
#[cfg(unix)]
fn firefox(ca: &Path, r: &mut Report) {
    let Some(home) = dirs::home_dir() else { return };
    let roots = [
        home.join(".mozilla/firefox"),
        home.join("Library/Application Support/Firefox/Profiles"),
    ];
    let mut found = false;
    for root in roots {
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        for e in entries.filter_map(Result::ok) {
            let p = e.path();
            if p.join("cert9.db").is_file() {
                found = true;
                add_nss(&format!("sql:{}", p.display()), ca, r, "Firefox");
            }
        }
    }
    if !found {
        tracing::debug!("no Firefox profile");
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn nss(ca: &Path, r: &mut Report) {
    if let Some(home) = dirs::home_dir() {
        let db = home.join(".pki/nssdb");
        if db.join("cert9.db").is_file() {
            add_nss(&format!("sql:{}", db.display()), ca, r, "Chrome");
        }
    }
    firefox(ca, r);
}

#[cfg(unix)]
fn add_nss(db: &str, ca: &Path, r: &mut Report, who: &str) {
    match Command::new("certutil")
        .args(["-d", db, "-A", "-t", "C,,", "-n", crate::ca::CA_NAME, "-i"])
        .arg(ca)
        .output()
    {
        Ok(o) if o.status.success() => r.done.push(format!("Trusted in {who}")),
        Ok(o) => r.problems.push(format!(
            "{who}: {}",
            String::from_utf8_lossy(&o.stderr).trim()
        )),
        Err(_) => r.problems.push(format!(
            "{who} keeps its own store; install certutil (nss-tools) and run this again"
        )),
    }
}
