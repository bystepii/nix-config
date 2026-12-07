//! The remote URL recorded in a stub, without credentials.

use std::path::Path;
use std::process::Command;

use crate::error::{Error, Result};
use crate::redact::looks_secret;

/// Path or query keywords that mark a credential (`/token/...`,
/// `?access_token=...`). `x-amz-` is a prefix; the rest must be whole words.
const CREDENTIAL_KEYS: [&str; 8] = [
    "token",
    "access_token",
    "api_key",
    "secret",
    "password",
    "sig",
    "auth",
    "x-amz-",
];

/// A URL safe to store: HTTP(S) userinfo is dropped, and a URL that still
/// carries a credential (a query, a fragment, a token-like path) is rejected
/// rather than recorded. SSH keeps the conventional `git@`.
pub(crate) fn sanitize_url(raw: &str) -> Result<String> {
    let raw = raw.trim();
    let Some((scheme, rest)) = raw.split_once("://") else {
        // scp-style SSH, e.g. git@github.com:owner/repo.git
        return check_scp(raw);
    };
    match scheme.to_ascii_lowercase().as_str() {
        "http" | "https" => sanitize_http(scheme, rest),
        "ssh" | "git+ssh" | "ssh+git" => sanitize_ssh(scheme, rest),
        // file:// and other local schemes carry no network credentials.
        _ => Ok(raw.to_string()),
    }
}

fn sanitize_http(scheme: &str, rest: &str) -> Result<String> {
    let rest = without_query_or_fragment(rest)?;
    let (authority, path) = split_authority(rest);
    let (userinfo, host) = match authority.rsplit_once('@') {
        Some((userinfo, host)) => (Some(userinfo), host),
        None => (None, authority),
    };
    if userinfo.is_some() {
        eprintln!("warning: dropped credentials from the url");
    }
    if host.is_empty() {
        return Err(Error::msg("url has no host"));
    }
    Ok(match path {
        Some(path) => format!("{scheme}://{host}/{path}"),
        None => format!("{scheme}://{host}"),
    })
}

fn sanitize_ssh(scheme: &str, rest: &str) -> Result<String> {
    let rest = without_query_or_fragment(rest)?;
    let (authority, path) = split_authority(rest);
    let (userinfo, host) = split_userinfo(authority);
    if let Some(userinfo) = userinfo {
        check_userinfo(userinfo)?;
    }
    if host.is_empty() {
        return Err(Error::msg("url has no host"));
    }
    if let Some(path) = path {
        check_path(path)?;
    }
    Ok(match (userinfo, path) {
        (Some(userinfo), Some(path)) => format!("{scheme}://{userinfo}@{host}/{path}"),
        (Some(userinfo), None) => format!("{scheme}://{userinfo}@{host}"),
        (None, Some(path)) => format!("{scheme}://{host}/{path}"),
        (None, None) => format!("{scheme}://{host}"),
    })
}

/// scp-style SSH, `[user@]host:path`.
fn check_scp(raw: &str) -> Result<String> {
    let Some((authority, path)) = raw.split_once(':') else {
        return Ok(raw.to_string());
    };
    let (userinfo, host) = split_userinfo(authority);
    if let Some(userinfo) = userinfo {
        check_userinfo(userinfo)?;
    }
    if host.is_empty() {
        return Err(Error::msg("url has no host"));
    }
    check_path(path)?;
    Ok(raw.to_string())
}

fn split_authority(rest: &str) -> (&str, Option<&str>) {
    match rest.split_once('/') {
        Some((authority, path)) => (authority, Some(path)),
        None => (rest, None),
    }
}

fn split_userinfo(authority: &str) -> (Option<&str>, &str) {
    match authority.rsplit_once('@') {
        Some((userinfo, host)) => (Some(userinfo), host),
        None => (None, authority),
    }
}

/// A plain query or fragment is dropped; anything with content is refused,
/// because it is where a token usually rides.
fn without_query_or_fragment(rest: &str) -> Result<&str> {
    let rest = match rest.split_once('#') {
        Some((before, "")) => before,
        Some(_) => return Err(credential("url fragment is not stored")),
        None => rest,
    };
    match rest.split_once('?') {
        Some((before, "")) => Ok(before),
        Some(_) => Err(credential("url query is not stored")),
        None => Ok(rest),
    }
}

fn check_userinfo(userinfo: &str) -> Result<()> {
    if userinfo.contains(':') || looks_secret(userinfo) || keyword_at(userinfo) {
        return Err(credential(
            "url user carries a credential; use a git@ or no user",
        ));
    }
    Ok(())
}

fn check_path(path: &str) -> Result<()> {
    let suspicious = path
        .split(['/', '?', '&', ';'])
        .any(|part| looks_secret(part) || keyword_part(part));
    if suspicious {
        return Err(credential(
            "url path carries a credential; use a plain repository url",
        ));
    }
    Ok(())
}

/// A `key=value` part whose key is a credential name, or a whole part named
/// like one (`/token/...`).
fn keyword_part(part: &str) -> bool {
    if let Some((name, _)) = part.split_once('=') {
        return keyword_at(name);
    }
    CREDENTIAL_KEYS
        .iter()
        .any(|key| part.eq_ignore_ascii_case(key))
}

fn keyword_at(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    CREDENTIAL_KEYS.iter().any(|key| {
        lower.match_indices(key).any(|(start, _)| {
            let before = lower[..start].chars().next_back();
            let after = lower[start + key.len()..].chars().next();
            before.is_none_or(|c| !c.is_ascii_alphanumeric())
                && (key.ends_with('-') || after.is_none_or(|c| !c.is_ascii_alphanumeric()))
        })
    })
}

fn credential(what: &str) -> Error {
    Error::msg(format!(
        "{what}; store a repository url without credentials"
    ))
}

/// The repo's `origin` URL, sanitized; `None` when it has none or the URL
/// carries a credential.
pub(crate) fn origin_url(repo: &Path) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["remote", "get-url", "origin"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let url = String::from_utf8(out.stdout).ok()?;
    match sanitize_url(&url) {
        Ok(url) if !url.is_empty() => Some(url),
        Ok(_) => None,
        Err(e) => {
            eprintln!("warning: not recording the origin url: {e}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_urls_without_credentials() {
        for url in [
            "https://github.com/owner/repo.git",
            "ssh://git@github.com/owner/repo.git",
            "git@github.com:owner/repo.git",
            "https://host",
            "file:///tmp/repo",
            "not a url",
        ] {
            assert_eq!(sanitize_url(url).unwrap(), url);
        }
    }

    #[test]
    fn drops_http_userinfo() {
        let cases = [
            (
                "https://user:pass@host/owner/repo.git",
                "https://host/owner/repo.git",
            ),
            ("http://user@host/repo", "http://host/repo"),
            ("https://user:pass@host", "https://host"),
            ("ssh://git@host/repo", "ssh://git@host/repo"),
        ];
        for (input, expected) in cases {
            assert_eq!(sanitize_url(input).unwrap(), expected, "{input}");
        }
    }

    #[test]
    fn rejects_http_query_and_fragment() {
        for url in [
            "https://host/repo?token=abc",
            "https://host/repo#main",
            "https://host/repo?access_token=abc#x",
        ] {
            assert!(sanitize_url(url).is_err(), "{url}");
        }
        assert_eq!(
            sanitize_url("https://host/repo?#").unwrap(),
            "https://host/repo"
        );
    }

    #[test]
    fn rejects_a_token_in_an_ssh_user_or_path() {
        for url in [
            "ssh://ghp_abcdefghijklmnopqrstuvwxyz@host/repo",
            "ssh://user:pass@host/repo",
            "ssh://git@host/owner/token=abc/repo",
            "git@github.com:owner/ghp_abcdefghijklmnopqrstuvwxyz.git",
            "git@github.com:owner/token/abc.git",
        ] {
            assert!(sanitize_url(url).is_err(), "{url}");
        }
        // Ordinary names that merely contain a keyword are kept.
        for url in [
            "ssh://git@github.com/owner/auth-service.git",
            "git@github.com:owner/design.git",
        ] {
            assert_eq!(sanitize_url(url).unwrap(), url, "{url}");
        }
    }

    #[test]
    fn errors_do_not_echo_the_credential() {
        let err = sanitize_url("https://host/repo?access_token=ghp_secretvalue")
            .unwrap_err()
            .to_string();
        assert!(
            !err.contains("ghp_secretvalue") && !err.contains("access_token"),
            "{err}"
        );
    }

    #[test]
    fn trims_whitespace() {
        assert_eq!(
            sanitize_url("  https://github.com/o/r.git\n").unwrap(),
            "https://github.com/o/r.git"
        );
    }
}
