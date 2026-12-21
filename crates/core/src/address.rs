//! Addresses: `<step>.<worktree>.<project>.localhost`.
//!
//! The main checkout leaves out its worktree label, and the step marked main
//! leaves out its own: the main checkout's web app is `shop.localhost`, the
//! API of the `redesign` worktree is `api.redesign.shop.localhost`.

/// The longest DNS label.
pub const MAX_LABEL: usize = 63;

/// Whether `s` can be a label as it is: 1 to 63 of `a-z`, `0-9` and `-`, not
/// starting or ending with `-`.
pub fn is_label(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_LABEL
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !s.starts_with('-')
        && !s.ends_with('-')
}

/// Turns a branch, folder or project name into a label: `feat/Login_page` gives
/// `feat-login-page`. Too long a name keeps its start and gets a short hash of
/// the whole, so two long names that share a start stay apart. A name with
/// nothing usable gives `x`.
pub fn label(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut dash = false;
    for c in raw.chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        return "x".to_owned();
    }
    if out.len() > MAX_LABEL {
        let hash = format!("{:08x}", fnv1a(raw.as_bytes()) as u32);
        out.truncate(MAX_LABEL - hash.len() - 1);
        while out.ends_with('-') {
            out.pop();
        }
        out.push('-');
        out.push_str(&hash);
    }
    out
}

/// Labels for several names that must not collide, such as a project's
/// worktrees: the second `feat-x` becomes `feat-x-2`. Labels keep the order of
/// `names`, so the first one keeps the plain label.
pub fn unique_labels<S: AsRef<str>>(names: &[S]) -> Vec<String> {
    let mut used: Vec<String> = Vec::with_capacity(names.len());
    for name in names {
        let base = label(name.as_ref());
        let mut candidate = base.clone();
        let mut n = 2;
        while used.contains(&candidate) {
            let suffix = format!("-{n}");
            let mut b = base.clone();
            b.truncate(MAX_LABEL - suffix.len());
            while b.ends_with('-') {
                b.pop();
            }
            candidate = format!("{b}{suffix}");
            n += 1;
        }
        used.push(candidate);
    }
    used
}

/// The host name of a step in a worktree. `worktree` is `None` for the main
/// checkout; `main` says whether the step holds the worktree's own address.
pub fn host(project: &str, worktree: Option<&str>, step: &str, main: bool) -> String {
    let mut parts: Vec<&str> = Vec::with_capacity(4);
    if !main {
        parts.push(step);
    }
    if let Some(w) = worktree {
        parts.push(w);
    }
    parts.push(project);
    parts.push("localhost");
    parts.join(".")
}

/// The full address, with its scheme.
pub fn url(host: &str) -> String {
    format!("https://{host}")
}

/// FNV-1a, 64 bits: a stable hash with no dependency.
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_from_branch_names() {
        assert_eq!(label("main"), "main");
        assert_eq!(label("feat/Login_page"), "feat-login-page");
        assert_eq!(label("--weird//name--"), "weird-name");
        assert_eq!(label("ñandú"), "and");
        assert_eq!(label("///"), "x");
    }

    #[test]
    fn long_labels_keep_a_hash() {
        let a = label(&"a".repeat(100));
        let b = label(&format!("{}b", "a".repeat(99)));
        assert!(is_label(&a) && is_label(&b));
        assert_eq!(a.len(), MAX_LABEL);
        assert_ne!(a, b);
    }

    #[test]
    fn every_label_is_valid() {
        for raw in [
            "Feature/ABC-123",
            "-",
            "1.2.3",
            "a_b",
            "x".repeat(200).as_str(),
        ] {
            assert!(is_label(&label(raw)), "{raw}");
        }
    }

    #[test]
    fn unique_labels_number_collisions() {
        assert_eq!(
            unique_labels(&["feat/x", "feat-x", "Feat_X", "other"]),
            vec!["feat-x", "feat-x-2", "feat-x-3", "other"]
        );
    }

    #[test]
    fn hosts() {
        assert_eq!(host("shop", None, "web", true), "shop.localhost");
        assert_eq!(host("shop", None, "api", false), "api.shop.localhost");
        assert_eq!(
            host("shop", Some("redesign"), "web", true),
            "redesign.shop.localhost"
        );
        assert_eq!(
            host("shop", Some("redesign"), "api", false),
            "api.redesign.shop.localhost"
        );
        assert_eq!(url("shop.localhost"), "https://shop.localhost");
    }
}
