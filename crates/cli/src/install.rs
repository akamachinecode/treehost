//! Starts the service at login: a LaunchAgent on macOS, a systemd user unit on
//! Linux, a logon task on Windows. Each one restarts the service when it exits
//! and leaves the apps running when it stops (ADR-0033).

use portplane_service::home::Home;

/// The service's name while the new app lives beside today's.
pub const LABEL: &str = "dev.portplane.next";

/// Installs and starts the service.
pub fn install(home: &Home) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe = exe.to_string_lossy().into_owned();
    std::fs::create_dir_all(home.root()).map_err(|e| e.to_string())?;
    let log = home
        .root()
        .join("service.log")
        .to_string_lossy()
        .into_owned();
    let home_dir = home.root().to_string_lossy().into_owned();
    platform::install(&exe, &home_dir, &log)
}

/// Stops starting the service at login, and stops it. The apps keep running.
pub fn uninstall() -> Result<(), String> {
    platform::uninstall()
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The LaunchAgent for macOS.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn launch_agent(exe: &str, home: &str, log: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{LABEL}</string>
  <key>ProgramArguments</key><array><string>{}</string><string>service</string></array>
  <key>EnvironmentVariables</key><dict><key>PORTPLANE_HOME</key><string>{}</string></dict>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
  <key>AbandonProcessGroup</key><true/>
  <key>ProcessType</key><string>Interactive</string>
  <key>StandardOutPath</key><string>{}</string>
  <key>StandardErrorPath</key><string>{}</string>
</dict>
</plist>
"#,
        xml(exe),
        xml(home),
        xml(log),
        xml(log)
    )
}

/// The systemd user unit for Linux. `KillMode=process` keeps the apps alive
/// when the service restarts.
#[cfg_attr(any(target_os = "macos", windows), allow(dead_code))]
pub fn systemd_unit(exe: &str, home: &str) -> String {
    format!(
        "[Unit]\nDescription=Portplane (next): every worktree gets an address that always works\n\n[Service]\nExecStart=\"{exe}\" service\nEnvironment=\"PORTPLANE_HOME={home}\"\nRestart=always\nRestartSec=1\nKillMode=process\n\n[Install]\nWantedBy=default.target\n"
    )
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use std::process::Command;

    fn plist() -> Result<std::path::PathBuf, String> {
        let home = dirs::home_dir().ok_or("No home folder")?;
        Ok(home
            .join("Library/LaunchAgents")
            .join(format!("{LABEL}.plist")))
    }

    fn uid() -> String {
        Command::new("id")
            .arg("-u")
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
            .unwrap_or_default()
    }

    pub fn install(exe: &str, home: &str, log: &str) -> Result<(), String> {
        let path = plist()?;
        std::fs::create_dir_all(path.parent().expect("has a parent")).map_err(|e| e.to_string())?;
        std::fs::write(&path, launch_agent(exe, home, log)).map_err(|e| e.to_string())?;
        let domain = format!("gui/{}", uid());
        let _ = Command::new("launchctl")
            .args(["bootout", &format!("{domain}/{LABEL}")])
            .output();
        let out = Command::new("launchctl")
            .args(["bootstrap", &domain, &path.to_string_lossy()])
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
        }
        println!("Portplane's service starts at login and runs now");
        Ok(())
    }

    pub fn uninstall() -> Result<(), String> {
        let path = plist()?;
        let _ = Command::new("launchctl")
            .args(["bootout", &format!("gui/{}/{LABEL}", uid())])
            .output();
        let _ = std::fs::remove_file(&path);
        println!("Portplane's service no longer starts at login");
        Ok(())
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod platform {
    use super::*;
    use std::process::Command;

    fn unit() -> Result<std::path::PathBuf, String> {
        let base = dirs::config_dir().ok_or("No config folder")?;
        Ok(base.join("systemd/user").join(format!("{LABEL}.service")))
    }

    fn systemctl(args: &[&str]) -> Result<(), String> {
        let out = Command::new("systemctl")
            .arg("--user")
            .args(args)
            .output()
            .map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
        }
    }

    pub fn install(exe: &str, home: &str, _log: &str) -> Result<(), String> {
        let path = unit()?;
        std::fs::create_dir_all(path.parent().expect("has a parent")).map_err(|e| e.to_string())?;
        std::fs::write(&path, systemd_unit(exe, home)).map_err(|e| e.to_string())?;
        systemctl(&["daemon-reload"])?;
        systemctl(&["enable", "--now", &format!("{LABEL}.service")])?;
        println!("Portplane's service starts at login and runs now");
        Ok(())
    }

    pub fn uninstall() -> Result<(), String> {
        let _ = systemctl(&["disable", "--now", &format!("{LABEL}.service")]);
        let _ = std::fs::remove_file(unit()?);
        let _ = systemctl(&["daemon-reload"]);
        println!("Portplane's service no longer starts at login");
        Ok(())
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::process::Command;

    const TASK: &str = "Portplane Next";

    pub fn install(exe: &str, _home: &str, _log: &str) -> Result<(), String> {
        let out = Command::new("schtasks")
            .args([
                "/Create",
                "/F",
                "/SC",
                "ONLOGON",
                "/RL",
                "LIMITED",
                "/TN",
                TASK,
                "/TR",
                &format!("\"{exe}\" service"),
            ])
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
        }
        let _ = Command::new("schtasks")
            .args(["/Run", "/TN", TASK])
            .output();
        println!("Portplane's service starts at logon and runs now");
        Ok(())
    }

    pub fn uninstall() -> Result<(), String> {
        let _ = Command::new("schtasks")
            .args(["/Delete", "/F", "/TN", TASK])
            .output();
        println!("Portplane's service no longer starts at logon");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_agent_keeps_apps_alive() {
        let p = launch_agent(
            "/Applications/Portplane.app/Contents/MacOS/portplane",
            "/h & co",
            "/h/service.log",
        );
        assert!(p.contains("<key>KeepAlive</key><true/>"));
        assert!(p.contains("<key>AbandonProcessGroup</key><true/>"));
        assert!(p.contains("/h &amp; co"));
    }

    #[test]
    fn systemd_unit_keeps_apps_alive() {
        let u = systemd_unit("/usr/bin/portplane", "/h");
        assert!(u.contains("KillMode=process"));
        assert!(u.contains("Restart=always"));
    }
}
