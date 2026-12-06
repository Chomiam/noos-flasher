use serde::Deserialize;
use std::time::Duration;

const LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/Chomiam/noos-flasher/releases/latest";

/// Informations sur une nouvelle version disponible sur GitHub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateInfo {
    pub version: String,
    pub release_url: String,
    pub download_url: String,
}

#[derive(Debug, Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

/// Extrait `(major, minor, patch)` d'un tag SemVer (`v0.3.1`, `0.3.1`, etc.).
pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

/// Retourne `true` si `latest` est strictement supérieure à `current`.
pub fn is_newer_version(current: &str, latest: &str) -> bool {
    match (parse_semver(current), parse_semver(latest)) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => false,
    }
}

/// Interroge l'API GitHub Releases pour savoir si une version plus récente est disponible.
pub async fn check_for_update() -> Result<Option<UpdateInfo>, String> {
    let current = env!("CARGO_PKG_VERSION");

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(6))
        .user_agent(format!("noos-flasher/{current}"))
        .build()
        .map_err(|e| format!("Client HTTP indisponible : {e}"))?;

    let resp = client
        .get(LATEST_RELEASE_API)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("Impossible de contacter GitHub : {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("Réponse GitHub HTTP {}", resp.status().as_u16()));
    }

    let release: GithubRelease = resp
        .json()
        .await
        .map_err(|e| format!("Réponse JSON invalide : {e}"))?;

    if release.draft || release.prerelease {
        return Ok(None);
    }

    if !is_newer_version(current, &release.tag_name) {
        return Ok(None);
    }

    #[cfg(target_os = "windows")]
    let target_ext = ".exe";
    #[cfg(not(target_os = "windows"))]
    let target_ext = ".appimage";

    let download_url = release
        .assets
        .iter()
        .find(|a| a.name.to_ascii_lowercase().ends_with(target_ext))
        .map(|a| a.browser_download_url.clone())
        .unwrap_or_else(|| release.html_url.clone());

    Ok(Some(UpdateInfo {
        version: release.tag_name,
        release_url: release.html_url,
        download_url,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_semver() {
        assert_eq!(parse_semver("v0.3.1"), Some((0, 3, 1)));
        assert_eq!(parse_semver("1.2.3-beta.1"), Some((1, 2, 3)));
        assert_eq!(parse_semver("0.4"), Some((0, 4, 0)));
        assert_eq!(parse_semver("invalid"), None);
    }

    #[test]
    fn test_is_newer_version() {
        assert!(is_newer_version("0.3.0", "v0.3.1"));
        assert!(is_newer_version("0.3.1", "v0.4.0"));
        assert!(is_newer_version("0.3.1", "v1.0.0"));
        assert!(!is_newer_version("0.3.1", "v0.3.1"));
        assert!(!is_newer_version("0.3.1", "v0.3.0"));
        assert!(!is_newer_version("0.3.1", "invalid"));
    }
}
