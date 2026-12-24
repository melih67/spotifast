//! OAuth sign-in through the system browser (PKCE) and token storage for the metadata session.

use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow, bail};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const CLIENT_ID: &str = "65b708073fc0480ea92a077233ca87bd";
const REDIRECT_URI: &str = "http://127.0.0.1:8898/login";
const REDIRECT_PORT: u16 = 8898;
const AUTHORIZE: &str = "https://accounts.spotify.com/authorize";
const DEVICE: &str = "https://accounts.spotify.com/oauth2/device/authorize";
const TOKEN: &str = "https://accounts.spotify.com/api/token";
/// How long the user can take in the browser
const PATIENCE: Duration = Duration::from_secs(600);
const SCOPES: &[&str] = &[
    "app-remote-control",
    "playlist-modify",
    "playlist-modify-private",
    "playlist-modify-public",
    "playlist-read",
    "playlist-read-collaborative",
    "playlist-read-private",
    "streaming",
    "ugc-image-upload",
    "user-follow-modify",
    "user-follow-read",
    "user-library-modify",
    "user-library-read",
    "user-modify",
    "user-modify-playback-state",
    "user-modify-private",
    "user-personalized",
    "user-read-birthdate",
    "user-read-currently-playing",
    "user-read-email",
    "user-read-play-history",
    "user-read-playback-position",
    "user-read-playback-state",
    "user-read-private",
    "user-read-recently-played",
    "user-top-read",
];

// No Debug derive: these must never end up in a log line.
#[derive(Clone, Serialize, Deserialize)]
pub struct StoredTokens {
    pub access_token: String,
    refresh_token: String,
    expires_at: u64,
}

fn tokens_path() -> PathBuf {
    crate::store::config_dir().join("tokens.json")
}

fn now_epoch() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Spotify's answer. No Debug derive, as above.
#[derive(Deserialize)]
struct Granted {
    access_token: String,
    /// Left out when the old one stays valid
    refresh_token: Option<String>,
    expires_in: u64,
}

fn client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder().timeout(Duration::from_secs(20)).build()?)
}

async fn request_tokens(form: &[(&str, &str)]) -> Result<Granted> {
    let client = client()?;
    let answer = client.post(TOKEN).form(form).send().await.context("Spotify could not be reached")?;
    if !answer.status().is_success() {
        bail!("Spotify refused the sign-in ({})", answer.status());
    }
    answer.json().await.map_err(|_| anyhow!("unexpected answer from Spotify"))
}

fn store(granted: Granted, old_refresh: Option<&str>) -> Result<StoredTokens> {
    use std::io::Write;

    let refresh_token = granted.refresh_token.filter(|t| !t.is_empty()).or_else(|| old_refresh.map(String::from));
    let stored = StoredTokens {
        access_token: granted.access_token,
        refresh_token: refresh_token.context("Spotify sent no refresh token")?,
        expires_at: now_epoch() + granted.expires_in,
    };
    let path = tokens_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // Created readable by the user only (on Windows the profile folder already is) and renamed
    // into place, so an interrupted write cannot lose the refresh token.
    let tmp = path.with_extension("json.new");
    let _ = std::fs::remove_file(&tmp);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut f = options.open(&tmp)?;
    f.write_all(&serde_json::to_vec_pretty(&stored)?)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, &path)?;
    Ok(stored)
}

/// What the user enters on another device, or opens on this one.
#[derive(Clone, Debug, PartialEq)]
pub struct Pairing {
    pub code: String,
    /// Short address to type
    pub address: String,
    /// The same with the code filled in
    pub link: String,
}

/// Sign in with a code instead of a browser on this device, as TVs need. Also right for phones,
/// where an app in the background may be stopped before the browser can answer it.
pub async fn pairing_login(show: impl FnOnce(Pairing)) -> Result<()> {
    #[derive(Deserialize)]
    struct Offer {
        device_code: String,
        user_code: String,
        verification_uri: String,
        verification_uri_complete: String,
        expires_in: u64,
        #[serde(default)]
        interval: u64,
    }
    let form = [("client_id", CLIENT_ID), ("scope", &SCOPES.join(" "))];
    let answer = client()?.post(DEVICE).form(&form).send().await.context("Spotify could not be reached")?;
    let offer: Offer = answer.error_for_status()?.json().await.map_err(|_| anyhow!("unexpected answer from Spotify"))?;
    show(Pairing {
        code: offer.user_code,
        address: offer.verification_uri.trim_start_matches("https://").to_string(),
        link: offer.verification_uri_complete,
    });

    let end = tokio::time::Instant::now() + Duration::from_secs(offer.expires_in);
    let mut pause = Duration::from_secs(offer.interval.max(3));
    let form = [
        ("client_id", CLIENT_ID),
        ("device_code", &offer.device_code),
        ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
    ];
    while tokio::time::Instant::now() < end {
        tokio::time::sleep(pause).await;
        // A phone may have lost its connection while the user was elsewhere; keep asking.
        let Ok(answer) = client()?.post(TOKEN).form(&form).send().await else { continue };
        if answer.status().is_success() {
            let granted = answer.json().await.map_err(|_| anyhow!("unexpected answer from Spotify"))?;
            return store(granted, None).map(|_| ());
        }
        let v: serde_json::Value = answer.json().await.unwrap_or_default();
        match v["error"].as_str() {
            Some("authorization_pending") | None => {}
            Some("slow_down") => pause += Duration::from_secs(5),
            Some("access_denied") => bail!("it was declined"),
            Some(_) => bail!("the code expired"),
        }
    }
    bail!("the code expired")
}

fn random_text() -> String {
    URL_SAFE_NO_PAD.encode(rand::random::<[u8; 48]>())
}

/// Sign in through the browser. `open` shows the given address to the user.
pub async fn interactive_login(open: impl FnOnce(String)) -> Result<()> {
    // Listen first, so the browser cannot come back too early.
    let listener = TcpListener::bind(("127.0.0.1", REDIRECT_PORT)).await.context("another sign-in is still open")?;
    let (verifier, state) = (random_text(), random_text());
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let parameters = [
        ("response_type", "code"),
        ("client_id", CLIENT_ID),
        ("redirect_uri", REDIRECT_URI),
        ("scope", &SCOPES.join(" ")),
        ("state", &state),
        ("code_challenge_method", "S256"),
        ("code_challenge", &challenge),
    ];
    let query: Vec<String> = parameters.iter().map(|(k, v)| format!("{k}={}", urlencoding::encode(v))).collect();
    open(format!("{AUTHORIZE}?{}", query.join("&")));

    let code = tokio::time::timeout(PATIENCE, wait_for_code(&listener, &state))
        .await
        .map_err(|_| anyhow!("nobody signed in"))??;
    let granted = request_tokens(&[
        ("grant_type", "authorization_code"),
        ("client_id", CLIENT_ID),
        ("code", &code),
        ("redirect_uri", REDIRECT_URI),
        ("code_verifier", &verifier),
    ])
    .await?;
    store(granted, None).map(|_| ())
}

/// Serve the address Spotify sends the browser back to until it brings the answer.
async fn wait_for_code(listener: &TcpListener, state: &str) -> Result<String> {
    loop {
        let (mut stream, _) = listener.accept().await?;
        let mut request = vec![0u8; 8192];
        let read = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut request)).await;
        let Ok(Ok(n)) = read else { continue };
        let request = String::from_utf8_lossy(&request[..n]);
        // Browsers also ask for an icon, and a request without our state is not from this sign-in.
        let Some(answer) = parse_callback(&request, state) else {
            let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
            continue;
        };
        let text = if answer.is_ok() { "You are signed in. Return to Spotifast." } else { "Sign-in was cancelled." };
        let page = format!(
            "<!doctype html><meta charset=utf-8><meta name=viewport content=\"width=device-width\"><title>Spotifast</title>\
             <body style=\"background:#0b0d0c;color:#fff;font:600 20px system-ui;display:grid;place-items:center;height:90vh\">{text}"
        );
        let head = format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", page.len());
        let _ = stream.write_all((head + &page).as_bytes()).await;
        let _ = stream.shutdown().await;
        return answer.map_err(|e| anyhow!("{e}"));
    }
}

/// The code or the error in the browser's request; None for unrelated requests.
fn parse_callback(request: &str, state: &str) -> Option<Result<String, String>> {
    let target = request.lines().next()?.split(' ').nth(1)?;
    let query = target.strip_prefix("/login?")?;
    let value = |name: &str| {
        let raw = query.split('&').find_map(|p| p.strip_prefix(name)?.strip_prefix('='))?;
        urlencoding::decode(raw).ok().map(|v| v.into_owned())
    };
    if value("state")? != state {
        return None;
    }
    Some(value("code").ok_or_else(|| value("error").unwrap_or_else(|| "no code".into())))
}

/// A valid access token, refreshed when it is about to expire. Never opens a browser.
pub async fn access_token() -> Result<StoredTokens> {
    let stored: StoredTokens = std::fs::read(tokens_path())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .ok_or_else(|| anyhow!("not signed in"))?;
    if stored.expires_at > now_epoch() + 90 {
        return Ok(stored);
    }
    let old = stored.refresh_token;
    let form = [("grant_type", "refresh_token"), ("refresh_token", &old), ("client_id", CLIENT_ID)];
    store(request_tokens(&form).await?, Some(&old))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn answers_the_browser() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let browser = tokio::spawn(async move {
            let ask = |path: &'static str| async move {
                let mut s = tokio::net::TcpStream::connect(address).await.unwrap();
                s.write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes()).await.unwrap();
                let mut answer = String::new();
                s.read_to_string(&mut answer).await.unwrap();
                answer
            };
            (ask("/login?code=evil&state=other").await, ask("/login?code=good&state=mine").await)
        });
        assert_eq!(wait_for_code(&listener, "mine").await.unwrap(), "good");
        let (forged, real) = browser.await.unwrap();
        assert!(forged.starts_with("HTTP/1.1 404"), "{forged}");
        assert!(real.starts_with("HTTP/1.1 200") && real.contains("You are signed in"), "{real}");
    }

    #[test]
    fn reads_the_callback() {
        let request = |q: &str| format!("GET /login?{q} HTTP/1.1\r\nHost: 127.0.0.1\r\n");
        assert_eq!(parse_callback(&request("code=a%2Fb&state=s1"), "s1"), Some(Ok("a/b".into())));
        assert_eq!(parse_callback(&request("error=access_denied&state=s1"), "s1"), Some(Err("access_denied".into())));
        assert_eq!(parse_callback(&request("code=x&state=forged"), "s1"), None);
        assert_eq!(parse_callback(&request("code=x"), "s1"), None);
        assert_eq!(parse_callback("GET /favicon.ico HTTP/1.1", "s1"), None);
        assert_eq!(parse_callback("", "s1"), None);
    }
}
