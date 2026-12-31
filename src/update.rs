//! Updates: read the latest release on GitHub, download its installer, and match the SHA-256 digest. The repository
//! address comes from `repository` in Cargo.toml.
use crate::google::{download, http, sha256};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone)]
pub struct News {
    pub version: String,
    url: String,
    sha: String,
}

pub enum Msg {
    News(News),
    UpToDate(String),
    CheckFailed(String),
    Ready(PathBuf),
    Failed(String),
    /// Other Levser processes closed, or did not.
    Closed(bool, PathBuf),
}

const SETUP: &str = "LevserBrowserSetup.exe";

/// (release API address, trusted prefix of download addresses)
pub fn source() -> Option<(String, String)> {
    if let Some(t) = option_env!("LEVSER_UJI_UPDATE").or(option_env!("MADIFY_UJI_UPDATE")) {
        return Some((format!("{t}latest"), t.into())); // only for test builds
    }
    let repo = env!("CARGO_PKG_REPOSITORY").trim_end_matches('/');
    let path = repo.strip_prefix("https://github.com/")?;
    Some((format!("https://api.github.com/repos/{path}/releases/latest"), format!("{repo}/releases/download/")))
}

fn numbers(v: &str) -> Option<[u32; 3]> {
    let v = v.trim().trim_start_matches(['v', 'V']);
    let mut n = [0; 3];
    for (i, p) in v.split('.').enumerate() {
        *n.get_mut(i)? = p.parse().ok()?;
    }
    Some(n)
}

/// True when `new` is newer than `now`. An unreadable version does not count as newer.
fn newer(new: &str, now: &str) -> bool {
    matches!((numbers(new), numbers(now)), (Some(a), Some(b)) if a > b)
}

/// The latest release, when it is newer than this version and its installer has a digest.
pub fn check(api: &str, trusted: &str) -> Option<News> {
    match check_manual(api, trusted) {
        Msg::News(n) => Some(n),
        _ => None,
    }
}

/// Interactive check invoked from Settings or Command Palette: reports News, UpToDate, or CheckFailed.
pub fn check_manual(api: &str, trusted: &str) -> Msg {
    let raw = match http("GET", api, "Accept: application/vnd.github+json", &[]) {
        Ok(b) => b,
        Err(e) => return Msg::CheckFailed(e),
    };
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(&raw) else {
        return Msg::CheckFailed("Invalid GitHub response".into());
    };
    let Some(tag) = v.get("tag_name").and_then(|t| t.as_str()) else {
        return Msg::CheckFailed("Missing release tag".into());
    };
    let ver = tag.trim_start_matches(['v', 'V']).to_string();
    if !newer(tag, env!("CARGO_PKG_VERSION")) {
        return Msg::UpToDate(env!("CARGO_PKG_VERSION").to_string());
    }
    let Some(a) = v
        .get("assets")
        .and_then(|a| a.as_array())
        .and_then(|arr| arr.iter().find(|a| a.get("name").and_then(|n| n.as_str()) == Some(SETUP)))
    else {
        return Msg::CheckFailed(format!("Release v{ver} is still building on GitHub Actions"));
    };
    let Some(url) = a.get("browser_download_url").and_then(|u| u.as_str()) else {
        return Msg::CheckFailed("Missing installer URL".into());
    };
    let Some(sha) = a.get("digest").and_then(|d| d.as_str()).and_then(|d| d.strip_prefix("sha256:")) else {
        return Msg::CheckFailed("Missing SHA-256 digest".into());
    };
    if !url.to_ascii_lowercase().starts_with(&trusted.to_ascii_lowercase()) {
        return Msg::CheckFailed("Untrusted download host".into());
    }
    Msg::News(News {
        version: ver,
        url: url.into(),
        sha: sha.to_ascii_lowercase(),
    })
}

/// Pauses between attempts.
pub const WAITS: [Duration; 3] = [Duration::from_secs(1), Duration::from_secs(3), Duration::from_secs(8)];

/// Download the installer that belongs to the latest release. The release is read again before every attempt: its
/// files may have been replaced since Levser last asked, and then the digest remembered from that time fits nothing
/// anymore. `step` receives the percentage.
pub fn get(api: &str, trusted: &str, known: &News, dir: &Path, waits: &[Duration], mut step: impl FnMut(u8)) -> Msg {
    let mut last = String::new();
    for i in 0..=waits.len() {
        // GitHub answers a limited number of questions per hour; without an answer, what is known already is used.
        let n = match check_manual(api, trusted) {
            Msg::News(n) => n,
            Msg::UpToDate(v) => return Msg::UpToDate(v),
            _ => known.clone(),
        };
        match fetch(&n, dir, &mut step) {
            Ok(f) => return Msg::Ready(f),
            Err(e) => last = e,
        }
        if let Some(w) = waits.get(i) {
            std::thread::sleep(*w);
        }
    }
    Msg::Failed(last)
}

/// Download the installer into `dir`. A file whose digest does not match is never written.
fn fetch(n: &News, dir: &Path, step: &mut impl FnMut(u8)) -> Result<PathBuf, String> {
    let mut last = 0;
    let raw = download(&n.url, 100_000_000, |got, all| {
        let p = (got * 100).checked_div(all).unwrap_or(0).min(100) as u8;
        if p != last {
            last = p;
            step(p);
        }
    })?;
    let got: String = sha256(&raw).iter().map(|b| format!("{b:02x}")).collect();
    if got != n.sha {
        return Err(format!("SHA-256: {}… ≠ {}…", &got[..12], n.sha.get(..12).unwrap_or(&n.sha)));
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    // An installer from an earlier attempt may still be open; then this one gets a name of its own.
    let file = dir.join(SETUP);
    let other = dir.join(format!("LevserBrowserSetup-{}.exe", std::process::id()));
    std::fs::write(&file, &raw).map(|_| file).or_else(|_| std::fs::write(&other, &raw).map(|_| other)).map_err(|e| e.to_string())
}

#[cfg(test)]
#[path = "update_test.rs"]
mod tests;
