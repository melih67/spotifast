//! New versions, as published on GitHub.

use anyhow::{Result, anyhow};
use serde::{Deserialize, Serialize};

const LATEST: &str = "https://api.github.com/repos/melih67/spotifast/releases/latest";
/// How often to look without being asked
pub const EVERY_SECS: u64 = 20 * 3600;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Release {
    pub version: String,
    /// What to open to get it: the file for phones, otherwise the page with all of them
    pub link: String,
}

#[derive(Deserialize)]
struct Answer {
    tag_name: String,
    html_url: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

pub async fn latest() -> Result<Release> {
    let client = reqwest::Client::builder().timeout(std::time::Duration::from_secs(20)).build()?;
    // GitHub refuses programs that do not say what they are.
    let answer = client.get(LATEST).header("User-Agent", "spotifast").send().await?;
    if !answer.status().is_success() {
        return Err(anyhow!("GitHub answered {}", answer.status()));
    }
    Ok(pick(answer.json().await?, std::env::consts::OS))
}

fn pick(answer: Answer, system: &str) -> Release {
    let ending = match system {
        "ios" => ".ipa",
        "android" => ".apk",
        _ => "none",
    };
    let file = answer.assets.into_iter().find(|a| a.name.ends_with(ending));
    Release {
        version: answer.tag_name.trim_start_matches('v').to_string(),
        link: file.map_or(answer.html_url, |f| f.browser_download_url),
    }
}

impl Release {
    pub fn is_newer(&self) -> bool {
        newer(&self.version, env!("CARGO_PKG_VERSION"))
    }
}

fn newer(a: &str, b: &str) -> bool {
    let numbers = |v: &str| v.split('.').map(|n| n.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>();
    numbers(a) > numbers(b)
}

/// Start installing. False on iPhones without an app that can install others; iOS lets none replace itself.
pub fn install(release: &Release, ctx: &eframe::egui::Context) -> bool {
    #[cfg(target_os = "ios")]
    {
        let _ = ctx;
        let link = urlencoding::encode(&release.link);
        ["sidestore", "altstore"].iter().any(|app| crate::os::open_app(&format!("{app}://install?url={link}")))
    }
    #[cfg(not(target_os = "ios"))]
    {
        // Trying the iPhone's interface on a computer.
        if crate::webplayer::available() {
            return false;
        }
        ctx.open_url(eframe::egui::OpenUrl::new_tab(&release.link));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        assert!(newer("0.10.0", "0.9.3"));
        assert!(newer("1.0.0", "0.9.3"));
        assert!(!newer("0.9.3", "0.9.3"));
        assert!(!newer("0.9.2", "0.9.3"));
    }

    #[test]
    fn picks_the_file() {
        let answer = || Answer {
            tag_name: "v1.2.3".into(),
            html_url: "page".into(),
            assets: ["a.apk", "b.ipa"].map(|n| Asset { name: n.into(), browser_download_url: format!("get/{n}") }).into(),
        };
        assert_eq!(pick(answer(), "ios"), Release { version: "1.2.3".into(), link: "get/b.ipa".into() });
        assert_eq!(pick(answer(), "android").link, "get/a.apk");
        assert_eq!(pick(answer(), "linux").link, "page");
    }
}
