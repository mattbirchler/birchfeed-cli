use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::platform::{get_secret, set_secret};

pub const DEFAULT_SERVER: &str = "https://birchfeed.app";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Config {
    #[serde(rename = "serverUrl")]
    pub server_url: String,
    /// Present only when the token could not go somewhere better; see `store_token`.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub token: Option<String>,
}

/// XDG on every platform, macOS included: the file has to be findable by
/// someone reading the docs on either OS.
pub fn config_dir() -> PathBuf {
    if let Some(home) = env::var_os("BIRCHFEED_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(home);
    }
    let base = match env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        Some(xdg) => PathBuf::from(xdg),
        None => env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join(".config"),
    };
    base.join("birchfeed")
}

pub fn config_path() -> PathBuf {
    config_dir().join("config.json")
}

/// Accepts what a person would actually paste: a bare domain, a URL with a
/// trailing slash, or a page they were already looking at.
pub fn normalize_server_url(input: &str) -> Result<String, String> {
    let invalid = || "That does not look like a server URL.".to_string();
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(invalid());
    }
    let lower = trimmed.to_ascii_lowercase();
    let with_scheme = if lower.starts_with("http://") || lower.starts_with("https://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    };
    let url = url::Url::parse(&with_scheme).map_err(|_| invalid())?;
    match url.host_str() {
        Some(h) if !h.is_empty() && !h.contains(' ') => Ok(url.origin().ascii_serialization()),
        _ => Err(invalid()),
    }
}

fn load_from(path: &Path) -> Option<Config> {
    // A corrupt file is recoverable by running `birchfeed auth` again.
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

pub fn load_config() -> Option<Config> {
    load_from(&config_path())
}

fn save_to(dir: &Path, config: &Config) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    let body = format!("{}\n", serde_json::to_string_pretty(config).unwrap_or_default());
    let path = dir.join("config.json");
    // 0600 because the file may hold the token on platforms without a keychain.
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let mut f = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&path)?;
        f.write_all(body.as_bytes())?;
        // An existing file keeps its old mode on open; make sure it is private.
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(not(unix))]
    fs::write(&path, body)?;
    Ok(())
}

pub fn save_config(config: &Config) -> std::io::Result<()> {
    save_to(&config_dir(), config)
}

/// The app token, by preference: environment (tests, CI, one-off overrides),
/// then the platform secret store, then the config file.
pub fn get_token(config: Option<&Config>) -> Option<String> {
    if let Ok(t) = env::var("BIRCHFEED_TOKEN") {
        if !t.is_empty() {
            return Some(t);
        }
    }
    get_secret().or_else(|| config.and_then(|c| c.token.clone()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenHome {
    Keychain,
    File,
}

/// Puts the token in the platform secret store when there is one, and in the
/// 0600 config file when there is not. Returns where it went, so `auth` can
/// say so: a person trusting a tool with a credential is owed that answer.
pub fn store_token(config: &mut Config, token: &str) -> std::io::Result<TokenHome> {
    if set_secret(token) {
        // Never leave a stale copy in the file shadowing the store.
        config.token = None;
        save_config(config)?;
        return Ok(TokenHome::Keychain);
    }
    config.token = Some(token.to_string());
    save_config(config)?;
    Ok(TokenHome::File)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_accepts_what_people_paste() {
        let n = |s: &str| normalize_server_url(s).unwrap();
        assert_eq!(n("birchfeed.app"), "https://birchfeed.app");
        assert_eq!(n("https://birchfeed.app/"), "https://birchfeed.app");
        assert_eq!(n("https://birchfeed.app/stream?folder=3"), "https://birchfeed.app");
        assert_eq!(n("http://localhost:3000/settings"), "http://localhost:3000");
        assert_eq!(n("  birchfeed.app  "), "https://birchfeed.app");
        for bad in ["", "   ", "not a url"] {
            assert!(normalize_server_url(bad).is_err());
        }
    }

    #[test]
    fn config_round_trips_privately_and_survives_corruption() {
        let dir = env::temp_dir().join(format!("birchfeed-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("config.json");
        assert_eq!(load_from(&path), None);

        let c = Config { server_url: "https://birchfeed.app".into(), token: Some("bf_test".into()) };
        save_to(&dir, &c).unwrap();
        assert_eq!(load_from(&path), Some(c));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }

        let no_token = Config { server_url: "https://birchfeed.app".into(), token: None };
        save_to(&dir, &no_token).unwrap();
        assert!(!fs::read_to_string(&path).unwrap().contains("token"));

        fs::write(&path, "not json").unwrap();
        assert_eq!(load_from(&path), None);
        fs::remove_dir_all(&dir).unwrap();
    }
}
