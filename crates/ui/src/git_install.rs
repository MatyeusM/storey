//! Git-plugin installation: URL validation, derived-name
//! sanitization, and the shallow clone itself. Kept apart from
//! `plugins` row state so the injection-sensitive surface is one
//! small, separately testable module.

use crate::support;

/// Plugin name from a git url (`…/fx.git` → `fx`), sanitized for use
/// as one path component under the plugins dir: `[A-Za-z0-9._-]` only,
/// no leading dot/dash, never `.`/`..`/empty.
pub fn name_from_git_url(url: &str) -> String {
    let tail = url
        .trim()
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("");
    // SCP-style `git@host:user/repo` keeps the repo after the last '/';
    // a bare `host:repo` tail may still carry the host — drop it.
    let tail = tail.rsplit(':').next().unwrap_or(tail);
    let tail = tail.trim_end_matches(".git");
    let cleaned: String = tail
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let cleaned = cleaned.trim_matches(|c| c == '.' || c == '-');
    if cleaned.is_empty() {
        "plugin".to_string()
    } else {
        cleaned.to_string()
    }
}

/// Accept only ordinary remote forms for git install. Anything git
/// would interpret as an option (`-…`) or a `<transport>::` command
/// (`ext::sh -c …` executes at clone time) is rejected, as are
/// credentials embedded in http(s) URLs.
pub fn validate_git_url(url: &str) -> Result<(), String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("enter a git url".into());
    }
    if url.starts_with('-') {
        return Err("git url must not start with '-'".into());
    }
    if url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("git url contains whitespace".into());
    }
    const SCHEMES: &[&str] = &["https://", "http://", "ssh://", "git://"];
    for scheme in SCHEMES {
        if let Some(rest) = url.strip_prefix(scheme) {
            let authority = rest.split('/').next().unwrap_or("");
            // userinfo with a password (`user:pass@host`) would be
            // echoed by git errors and stored in the clone config.
            if let Some(userinfo) = authority
                .split('@')
                .next()
                .filter(|_| authority.contains('@'))
                && *scheme != "ssh://"
                && userinfo.contains(':')
            {
                return Err("credentials in git url are not allowed".into());
            }
            if authority.is_empty() {
                return Err("git url has no host".into());
            }
            return Ok(());
        }
    }
    // SCP-style SSH: `user@host:path`.
    let scp_like = url.split('@').count() == 2
        && url
            .split_once('@')
            .is_some_and(|(user, rest)| !user.is_empty() && rest.contains(':'));
    if scp_like {
        return Ok(());
    }
    Err("unsupported git url (use https://, ssh://, git://, or user@host:path)".into())
}

/// Shallow-clone `url` into `dir`; Ok or a short status detail.
pub(crate) fn clone_plugin(url: &str, dir: &std::path::Path) -> Result<(), String> {
    validate_git_url(url)?;
    if let Some(parent) = dir.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let out = std::process::Command::new("git")
        .args(["clone", "--depth", "1", "--", url])
        .arg(dir)
        .output()
        .map_err(|e| format!("git not found ({e})"))?;
    if out.status.success() {
        return Ok(());
    }
    let tail = String::from_utf8_lossy(&out.stderr);
    let short = support::short_detail(tail.as_ref());
    Err(if short.is_empty() {
        "git clone failed".to_string()
    } else {
        short
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_url_names_fall_back() {
        assert_eq!(name_from_git_url("https://x/fx.git"), "fx");
        assert_eq!(name_from_git_url("https://x/fx/"), "fx");
        assert_eq!(name_from_git_url(""), "plugin");
        assert_eq!(name_from_git_url("git@h:u/repo.git"), "repo");
        assert_eq!(name_from_git_url("https://x/../evil"), "evil");
        assert_eq!(name_from_git_url("https://x/.."), "plugin");
        assert_eq!(name_from_git_url("https://x/-rf"), "rf");
    }

    #[test]
    fn git_url_validation_rejects_injection() {
        for bad in [
            "",
            "-oProxyCommand=touch pwned",
            "--upload-pack=touch pwned",
            "ext::sh -c echo pwned",
            "fd::17",
            "https://user:secret@host/repo.git",
            "https://",
            "repo.git",
            "/local/path/repo",
            "https://host/repo with spaces",
        ] {
            assert!(validate_git_url(bad).is_err(), "{bad:?} must be rejected");
        }
        for good in [
            "https://github.com/u/repo.git",
            "https://github.com/u/repo",
            "ssh://git@github.com/u/repo.git",
            "git@github.com:u/repo.git",
            "git://host/repo",
        ] {
            assert!(validate_git_url(good).is_ok(), "{good:?} must be accepted");
        }
    }
}
