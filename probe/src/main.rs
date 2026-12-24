//! Diagnostic: reports which metadata endpoints work for the signed-in account.
//! Prints counts and short previews only, never tokens.
use std::time::Instant;

use anyhow::{Result, anyhow};
use librespot::core::{
    SpotifyId, authentication::Credentials, cache::Cache, config::SessionConfig, session::Session,
};
use librespot::protocol::{
    extended_metadata::{BatchedEntityRequest, EntityRequest, ExtensionQuery},
    extension_kind::ExtensionKind,
    metadata,
};
use protobuf::Message;
use reqwest::Method;

async fn batch(s: &Session, kind: ExtensionKind, uris: &[String]) -> Result<Vec<(String, i32, Vec<u8>)>> {
    let mut req = BatchedEntityRequest::new();
    for u in uris {
        let mut e = EntityRequest::new();
        e.entity_uri = u.clone();
        let mut q = ExtensionQuery::new();
        q.extension_kind = kind.into();
        e.query.push(q);
        req.entity_request.push(e);
    }
    let r = s.spclient().get_extended_metadata(req).await.map_err(|e| anyhow!("{e}"))?;
    Ok(r.extended_metadata
        .into_iter()
        .flat_map(|a| a.extension_data)
        .map(|d| {
            let st = d.header.as_ref().map(|h| h.status_code).unwrap_or(0);
            (d.entity_uri, st, d.extension_data.into_option().map(|a| a.value).unwrap_or_default())
        })
        .collect())
}

fn field(n: u8, v: &str) -> Vec<u8> {
    let mut o = vec![n << 3 | 2, v.len() as u8];
    o.extend(v.as_bytes());
    o
}

#[tokio::main]
async fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let query = std::env::args().nth(1).unwrap_or("tarkan".into());
    let v: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dirs::config_dir().unwrap().join("spotifast/tokens.json"))?)?;
    let dir = std::env::temp_dir().join("spotifast-probe");
    let cache = Cache::new(Some(dir), None::<std::path::PathBuf>, None, None)?;
    let session = Session::new(SessionConfig::default(), Some(cache));
    session
        .connect(Credentials::with_access_token(v["access_token"].as_str().unwrap()), false)
        .await
        .map_err(|e| anyhow!("connect: {e}"))?;
    let user = session.username();
    let sp = session.spclient();

    let ctx = sp.get_context(&format!("spotify:user:{user}:collection")).await.map_err(|e| anyhow!("{e}"))?;
    let uris: Vec<String> = ctx.pages.iter().flat_map(|p| &p.tracks).filter_map(|t| t.uri.clone()).collect();
    println!(
        "collection context: {} uris, {} tracks, pages {:?}",
        uris.len(),
        uris.iter().filter(|u| u.starts_with("spotify:track:")).count(),
        ctx.pages.iter().map(|p| (p.tracks.len(), p.next_page_url.is_some())).collect::<Vec<_>>()
    );
    for size in [100usize, 300, 500] {
        let t = Instant::now();
        let (mut got, mut bad, mut reqs) = (0, 0, 0);
        for c in uris.chunks(size) {
            reqs += 1;
            match batch(&session, ExtensionKind::TRACK_V4, c).await {
                Ok(r) => r.iter().for_each(|x| if x.2.is_empty() { bad += 1 } else { got += 1 }),
                Err(e) => println!("  batch error: {e}"),
            }
        }
        println!("batch size {size}: {reqs} requests, {got} ok, {bad} empty, {:?}", t.elapsed());
    }

    let r = batch(&session, ExtensionKind::TRACK_V4, &uris[..1]).await?;
    let tr = metadata::Track::parse_from_bytes(&r[0].2)?;
    let id = |gid: &[u8]| SpotifyId::from_raw(gid).unwrap().to_base62().unwrap();
    let al = format!("spotify:album:{}", id(tr.album.gid()));
    let ar = format!("spotify:artist:{}", id(tr.artist[0].gid()));
    let a = metadata::Album::parse_from_bytes(&batch(&session, ExtensionKind::ALBUM_V4, &[al]).await?[0].2)?;
    println!(
        "album {:?}: discs {} tracks {} first name {:?} covers {}/{} year {:?} type {:?}",
        a.name(), a.disc.len(), a.disc.iter().map(|d| d.track.len()).sum::<usize>(),
        a.disc[0].track[0].name, a.cover.len(), a.cover_group.image.len(), a.date.year, a.type_str
    );
    let a = metadata::Artist::parse_from_bytes(&batch(&session, ExtensionKind::ARTIST_V4, &[ar]).await?[0].2)?;
    println!(
        "artist {:?}: top {:?} albums {} singles {} comps {} appears {} portrait {} bio {} related {}",
        a.name(), a.top_track.iter().map(|t| (t.country().to_string(), t.track.len())).take(3).collect::<Vec<_>>(),
        a.album_group.len(), a.single_group.len(), a.compilation_group.len(), a.appears_on_group.len(),
        a.portrait_group.image.len(), a.biography.len(), a.related.len()
    );

    for set in ["collection", "artist"] {
        let mut body = field(1, &user);
        body.extend(field(2, set));
        body.extend([4 << 3, 0xac, 0x02]);
        let mut h = http::HeaderMap::new();
        h.insert("content-type", "application/vnd.collection-v2.spotify.proto".parse()?);
        h.insert("accept", "application/vnd.collection-v2.spotify.proto".parse()?);
        match sp.request(&Method::POST, "/collection/v2/paging", Some(h), Some(&body)).await {
            Ok(b) => {
                let t = String::from_utf8_lossy(&b);
                println!("collection paging {set}: {} bytes, {} tracks, {} albums, {} artists", b.len(),
                    t.matches("spotify:track:").count(), t.matches("spotify:album:").count(), t.matches("spotify:artist:").count());
            }
            Err(e) => println!("collection paging {set}: {e}"),
        }
    }

    let track0 = uris[0].rsplit(':').next().unwrap();
    for ep in [
        format!("/searchview/km/v4/search/{query}?limit=10&entityVersion=2&catalogue=premium&country={}&locale=en&username={user}&imageSize=large", session.country()),
        format!("/searchview/v3/search?query={query}&limit=10"),
        format!("/recently-played/v3/user/{user}/recently-played?format=json&offset=0&limit=20"),
        format!("/color-lyrics/v2/track/{track0}?format=json&vocalRemoval=false"),
        format!("/context-resolve/v1/spotify:search:{query}"),
    ] {
        let short = ep.split('?').next().unwrap().replace(&user, "USER");
        match sp.request_as_json(&Method::GET, &ep, None, None).await {
            Ok(b) => println!("OK  {short}: {} bytes: {}", b.len(),
                String::from_utf8_lossy(&b).chars().take(700).collect::<String>().replace(&user, "USER")),
            Err(e) => println!("ERR {short}: {e}"),
        }
    }

    // Pathfinder GraphQL (what the official desktop client uses for search).
    let tok = session.login5().auth_token().await.map_err(|e| anyhow!("{e}"))?;
    let ct = sp.client_token().await.map_err(|e| anyhow!("{e}"))?;
    let body = serde_json::json!({
        "operationName": "searchDesktop",
        "variables": {"searchTerm": query, "offset": 0, "limit": 10, "numberOfTopResults": 5, "includeAudiobooks": false,
            "includeArtistHasConcertsField": false, "includePreReleases": false, "includeLocalConcertsField": false, "includeAuthors": false},
        "extensions": {"persistedQuery": {"version": 1, "sha256Hash": "fcad5a3e0d5af727fb76966f06971c19cfa2275e6ff7671196753e008611873c"}}
    });
    let r = reqwest::Client::new()
        .post("https://api-partner.spotify.com/pathfinder/v2/query")
        .bearer_auth(&tok.access_token)
        .header("client-token", ct)
        .header("app-platform", "Linux")
        .json(&body)
        .send()
        .await?;
    let st = r.status();
    let t = r.text().await?;
    println!("pathfinder searchDesktop: {st}, {} bytes: {}", t.len(), t.chars().take(500).collect::<String>());
    Ok(())
}
