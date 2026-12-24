//! Diagnostic: prints the structure (keys/types, short samples) of the JSON metadata endpoints.
use anyhow::{Result, anyhow};
use librespot::core::{SpotifyUri, authentication::Credentials, cache::Cache, config::SessionConfig, session::Session};
use reqwest::Method;
use serde_json::Value;

fn shape(v: &Value, ind: usize, max: usize, out: &mut String) {
    let pad = "  ".repeat(ind);
    match v {
        Value::Object(m) if ind < max => for (k, v) in m {
            match v {
                Value::Object(_) => { out.push_str(&format!("{pad}{k}:\n")); shape(v, ind + 1, max, out) }
                Value::Array(a) => { out.push_str(&format!("{pad}{k}: [{}]\n", a.len())); if let Some(f) = a.first() { shape(f, ind + 1, max, out) } }
                _ => out.push_str(&format!("{pad}{k} = {}\n", v.to_string().chars().take(70).collect::<String>())),
            }
        },
        Value::Array(a) => if let Some(f) = a.first() { shape(f, ind, max, out) },
        _ => out.push_str(&format!("{pad}{}\n", v.to_string().chars().take(70).collect::<String>())),
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let v: Value = serde_json::from_slice(&std::fs::read(dirs::config_dir().unwrap().join("spotifast/tokens.json"))?)?;
    let cache = Cache::new(Some(std::env::temp_dir().join("spotifast-probe")), None::<std::path::PathBuf>, None, None)?;
    let s = Session::new(SessionConfig::default(), Some(cache));
    s.connect(Credentials::with_access_token(v["access_token"].as_str().unwrap()), false).await.map_err(|e| anyhow!("connect: {e}"))?;
    let user = s.username();
    let sp = s.spclient();
    let what = std::env::args().nth(1).unwrap_or_default();
    if what == "search" {
        let tok = s.login5().auth_token().await.map_err(|e| anyhow!("{e}"))?;
        let ct = sp.client_token().await.map_err(|e| anyhow!("{e}"))?;
        let body = serde_json::json!({"operationName": "searchDesktop",
            "variables": {"searchTerm": "tarkan", "offset": 0, "limit": 10, "numberOfTopResults": 5, "includeAudiobooks": false,
                "includeArtistHasConcertsField": false, "includePreReleases": false, "includeLocalConcertsField": false, "includeAuthors": false},
            "extensions": {"persistedQuery": {"version": 1, "sha256Hash": "fcad5a3e0d5af727fb76966f06971c19cfa2275e6ff7671196753e008611873c"}}});
        let j: Value = reqwest::Client::new().post("https://api-partner.spotify.com/pathfinder/v2/query").bearer_auth(&tok.access_token)
            .header("client-token", ct).header("app-platform", "Linux").json(&body).send().await?.json().await?;
        for k in ["topResultsV2", "tracksV2", "artists", "albumsV2", "playlists"] {
            let mut o = String::new(); shape(&j["data"]["searchV2"][k], 1, 9, &mut o); println!("## {k}\n{o}");
        }
    } else {
        for ep in [
            format!("/playlist/v2/user/{user}/rootlist?decorate=revision,attributes,length,owner,capabilities,status_code&from=0&length=200"),
            format!("/user-profile-view/v3/profile/{user}?playlist_limit=1&artist_limit=1"),
        ] {
            match sp.request_as_json(&Method::GET, &ep, None, None).await {
                Ok(b) => { let mut o = String::new(); shape(&serde_json::from_slice(&b)?, 0, 7, &mut o); println!("## {}\n{o}", ep.split('?').next().unwrap()) }
                Err(e) => println!("err {e}"),
            }
        }
        match sp.get_radio_for_track(&SpotifyUri::from_uri("spotify:track:44a3EWRqHiOJEGzWgaX8dd").unwrap()).await {
            Ok(b) => println!("radio {}", String::from_utf8_lossy(&b).chars().take(300).collect::<String>()), Err(e) => println!("radio err {e}"),
        }
    }
    Ok(())
}
