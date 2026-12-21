//! A project's icon: its favicon, app icon or logo, where frameworks keep
//! them (ADR-0030). Only image files are read, never run, and only small ones.

use std::path::{Path, PathBuf};

/// The largest image served.
const MAX: u64 = 512 * 1024;

/// Where projects keep their icon, best first, relative to an app's folder or
/// the repository's root. `.portplane/icon.*` is the choice a team commits.
const KNOWN: &[&str] = &[
    ".portplane/icon.svg",
    ".portplane/icon.png",
    "public/favicon.svg",
    "public/icon.svg",
    "app/icon.svg",
    "src/app/icon.svg",
    "static/favicon.svg",
    "src/favicon.svg",
    "favicon.svg",
    "icon.svg",
    "public/logo.svg",
    "logo.svg",
    "app/icon.png",
    "src/app/icon.png",
    "app/apple-icon.png",
    "public/apple-touch-icon.png",
    "public/icon.png",
    "public/favicon.png",
    "public/favicon-32x32.png",
    "static/favicon.png",
    "public/logo.png",
    "icon.png",
    "logo.png",
    "public/favicon.ico",
    "app/favicon.ico",
    "src/app/favicon.ico",
    "static/favicon.ico",
    "favicon.ico",
];

/// The first icon in `folders` (each relative to `root`), then in `root`.
pub fn find(root: &Path, folders: &[String]) -> Option<(PathBuf, &'static str)> {
    let mut dirs: Vec<PathBuf> = folders
        .iter()
        .filter(|f| *f != ".")
        .map(|f| root.join(f))
        .collect();
    dirs.push(root.to_path_buf());
    for d in dirs {
        for rel in KNOWN {
            let p = d.join(rel);
            let Ok(meta) = std::fs::metadata(&p) else {
                continue;
            };
            if !meta.is_file() || meta.len() == 0 || meta.len() > MAX {
                continue;
            }
            let mime = match p.extension().and_then(|e| e.to_str()) {
                Some("svg") => "image/svg+xml",
                Some("png") => "image/png",
                Some("ico") => "image/x-icon",
                _ => continue,
            };
            return Some((p, mime));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_the_main_app_then_the_root() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        std::fs::create_dir_all(r.join("apps/web/public")).unwrap();
        std::fs::write(r.join("favicon.ico"), b"ico").unwrap();
        assert_eq!(find(r, &["apps/web".into()]).unwrap().1, "image/x-icon");
        std::fs::write(r.join("apps/web/public/favicon.svg"), b"<svg/>").unwrap();
        let (p, mime) = find(r, &["apps/web".into()]).unwrap();
        assert!(p.ends_with("apps/web/public/favicon.svg"));
        assert_eq!(mime, "image/svg+xml");
        assert!(find(&r.join("nothing"), &[]).is_none());
    }
}
