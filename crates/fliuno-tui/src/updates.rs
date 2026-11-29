use semver::Version;
use serde::Deserialize;
use std::{process::Command, time::Duration};

pub(crate) const CURRENT: &str = env!("CARGO_PKG_VERSION");
pub(crate) const RELEASES: &str = "https://github.com/AuronaLabs/Fliuno/releases";
const API: &str = "https://api.github.com/repos/AuronaLabs/Fliuno/releases/latest";
const MAX_BODY: usize = 1024 * 1024;

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    state: String,
}

pub(crate) struct Status {
    pub(crate) latest: Version,
    pub(crate) newer: bool,
    asset: Option<String>,
}

impl Status {
    pub(crate) fn page(&self) -> String {
        format!("{RELEASES}/tag/v{}", self.latest)
    }

    pub(crate) fn recommended_asset(&self) -> Option<&str> {
        self.newer.then_some(self.asset.as_deref()).flatten()
    }

    pub(crate) fn summary(&self) -> String {
        if self.newer {
            format!("Update available: {}", self.latest)
        } else {
            format!("No newer stable version (latest: {})", self.latest)
        }
    }
}

fn stable_version(tag: &str) -> Result<Version, String> {
    tag.strip_prefix('v')
        .and_then(|tag| Version::parse(tag).ok())
        .filter(|version| version.pre.is_empty() && version.build.is_empty())
        .ok_or_else(|| "GitHub did not return a stable Fliuno version".into())
}

fn read_status(bytes: &[u8], current: &str, suffix: Option<&str>) -> Result<Status, String> {
    let release: Release =
        serde_json::from_slice(bytes).map_err(|_| "Invalid GitHub release response")?;
    if release.draft || release.prerelease {
        return Err("GitHub did not return a stable Fliuno version".into());
    }
    let latest = stable_version(&release.tag_name)?;
    let asset = suffix
        .map(|suffix| format!("fliuno-v{latest}-{suffix}"))
        .filter(|name| {
            release
                .assets
                .iter()
                .any(|asset| asset.name == *name && asset.state == "uploaded")
        });
    compare(current, latest, asset)
}

fn compare(current: &str, latest: Version, asset: Option<String>) -> Result<Status, String> {
    let current = Version::parse(current).map_err(|_| "Invalid local Fliuno version")?;
    let newer = latest.cmp_precedence(&current).is_gt();
    Ok(Status {
        latest,
        newer,
        asset,
    })
}

fn read_latest_redirect(location: &str, current: &str) -> Result<Status, String> {
    let tag = location
        .strip_prefix(RELEASES)
        .or_else(|| location.strip_prefix("/AuronaLabs/Fliuno/releases"))
        .and_then(|path| path.strip_prefix("/tag/"))
        .ok_or("GitHub did not redirect to a Fliuno release")?;
    compare(current, stable_version(tag)?, None)
}

async fn check_release_page(client: &reqwest::Client) -> Result<Status, String> {
    let response = client
        .get(format!("{RELEASES}/latest"))
        .timeout(Duration::from_secs(5))
        .send()
        .await
        .map_err(|_| "Could not reach the GitHub release page")?;
    if !response.status().is_redirection() {
        return Err(format!(
            "GitHub release page returned HTTP {}",
            response.status().as_u16()
        ));
    }
    let location = response
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|value| value.to_str().ok())
        .ok_or("No redirect from the GitHub release page")?;
    read_latest_redirect(location, CURRENT)
}

pub(crate) fn check() -> Result<Status, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "Could not start the update check")?;
    runtime.block_on(async {
        let client = reqwest::Client::builder()
            .user_agent(concat!("Fliuno/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| "Could not start the GitHub client")?;
        let mut response = client
            .get(API)
            .timeout(Duration::from_secs(5))
            .header(reqwest::header::ACCEPT, "application/vnd.github+json")
            .send()
            .await
            .map_err(|_| "Could not reach GitHub; check your network or proxy")?;
        if matches!(
            response.status(),
            reqwest::StatusCode::FORBIDDEN | reqwest::StatusCode::TOO_MANY_REQUESTS
        ) {
            // The unauthenticated API quota is shared by everyone behind a proxy.
            return check_release_page(&client).await;
        }
        if response.status() != reqwest::StatusCode::OK {
            return Err(format!(
                "GitHub returned HTTP {}",
                response.status().as_u16()
            ));
        }
        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| "Could not read GitHub release")?
        {
            if chunk.len() > MAX_BODY - body.len() {
                return Err("GitHub release response is too large".into());
            }
            body.extend_from_slice(&chunk);
        }
        let suffix = match (std::env::consts::OS, std::env::consts::ARCH) {
            ("windows", "x86_64") => Some("windows-x64.msi"),
            ("linux", "x86_64") => Some("linux-amd64.deb"),
            _ => None,
        };
        read_status(&body, CURRENT, suffix)
    })
}

pub(crate) fn open_page(status: &Status) -> std::io::Result<()> {
    let mut command = match std::env::consts::OS {
        "windows" => {
            let root = std::env::var_os("SystemRoot")
                .ok_or_else(|| std::io::Error::other("SystemRoot unavailable"))?;
            Command::new(std::path::PathBuf::from(root).join("explorer.exe"))
        }
        "macos" => Command::new("/usr/bin/open"),
        _ => Command::new("xdg-open"),
    };
    let mut child = command
        .arg(status.page())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn compares_numeric_versions_and_matches_only_published_platform_package() {
        let response = json!({
            "tag_name": "v0.0.100", "draft": false, "prerelease": false,
            "assets": [{ "name": "fliuno-v0.0.100-windows-x64.msi", "state": "uploaded" }]
        })
        .to_string();
        let check =
            |current, suffix| read_status(response.as_bytes(), current, Some(suffix)).unwrap();
        let windows = check("0.0.99", "windows-x64.msi");
        assert_eq!(
            windows.recommended_asset(),
            Some("fliuno-v0.0.100-windows-x64.msi")
        );
        assert_eq!(windows.page(), format!("{RELEASES}/tag/v0.0.100"));
        assert!(check("0.0.99", "linux-amd64.deb").newer);
        assert_eq!(check("0.0.99", "linux-amd64.deb").recommended_asset(), None);
        for current in ["0.0.100", "0.0.101"] {
            assert!(!check(current, "windows-x64.msi").newer);
        }
    }

    #[test]
    fn fallback_accepts_only_the_official_stable_tag() {
        let official = read_latest_redirect(&format!("{RELEASES}/tag/v0.0.25"), CURRENT).unwrap();
        assert_eq!(official.latest, Version::new(0, 0, 25));
        assert_eq!(official.recommended_asset(), None);
        for url in [
            "https://example.com/AuronaLabs/Fliuno/releases/tag/v0.0.25",
            "/acme/Fliuno/releases/tag/v0.0.25",
            "/AuronaLabs/Fliuno/releases/tag/v0.0.25-rc.1",
        ] {
            assert!(read_latest_redirect(url, CURRENT).is_err());
        }
    }

    #[test]
    fn rejects_unstable_or_untrusted_tag_text() {
        for (tag, draft, prerelease) in [
            ("v0.0.24", true, false),
            ("v0.0.24", false, true),
            ("v0.0.24-rc.1", false, false),
            ("v0.0.24+ignored", false, false),
            ("v0.0.24/../other", false, false),
        ] {
            let response =
                json!({ "tag_name": tag, "draft": draft, "prerelease": prerelease, "assets": [] });
            assert!(read_status(response.to_string().as_bytes(), CURRENT, None).is_err());
        }
    }
}
