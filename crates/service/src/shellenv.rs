//! The environment dev servers start from: the user's login shell's, read once.
//!
//! A service started by launchd or systemd has a short `PATH`, without the
//! user's Node, pnpm or mise. Reading the login shell's environment gives every
//! step the same tools the user has in a terminal, whoever started Portplane.

use std::collections::BTreeMap;

#[cfg_attr(not(unix), allow(dead_code))]
const MARK: &str = "__PORTPLANE_ENV__";

/// The login shell's environment, or this process's own when the shell cannot
/// be read in a few seconds or `PORTPLANE_LOGIN_SHELL=0` (tests).
pub async fn login_environment() -> BTreeMap<String, String> {
    let own: BTreeMap<String, String> = std::env::vars().collect();
    if std::env::var("PORTPLANE_LOGIN_SHELL").is_ok_and(|v| v == "0") {
        return own;
    }
    #[cfg(unix)]
    {
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
        let script = format!("printf '{MARK}'; env -0");
        let run = tokio::process::Command::new(&shell)
            .args(["-l", "-i", "-c", &script])
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .output();
        if let Ok(Ok(out)) = tokio::time::timeout(std::time::Duration::from_secs(8), run).await
            && let Some(env) = parse(&out.stdout)
        {
            return env;
        }
        tracing::warn!(%shell, "could not read the login shell's environment; using the service's own");
    }
    own
}

#[cfg_attr(not(unix), allow(dead_code))]
fn parse(out: &[u8]) -> Option<BTreeMap<String, String>> {
    let text = String::from_utf8_lossy(out);
    let (_, body) = text.split_once(MARK)?;
    let env: BTreeMap<String, String> = body
        .split('\0')
        .filter_map(|kv| kv.split_once('='))
        .filter(|(k, _)| !k.is_empty() && !k.contains('\n'))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    (env.contains_key("PATH")).then_some(env)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_after_the_mark() {
        let out = b"motd noise\n__PORTPLANE_ENV__PATH=/bin:/usr/bin\0HOME=/h\0X=a=b\0";
        let env = parse(out).unwrap();
        assert_eq!(env["PATH"], "/bin:/usr/bin");
        assert_eq!(env["X"], "a=b");
        assert!(parse(b"no mark").is_none());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn reads_something_with_a_path() {
        let env = login_environment().await;
        assert!(env.contains_key("PATH"));
    }
}
