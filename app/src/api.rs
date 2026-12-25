//! Library, search and metadata through a librespot session (SpClient only, no playback).

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use anyhow::{Context as _, Result, anyhow, bail};
use futures_util::stream::{self, StreamExt};
use librespot_core::{
    Error, SpotifyId, authentication::Credentials, cache::Cache, config::SessionConfig,
    error::ErrorKind, session::Session,
};
use librespot_protocol::{
    extended_metadata::{BatchedEntityRequest, EntityRequest, ExtensionQuery},
    extension_kind::ExtensionKind,
    metadata as pb,
    playlist4_external::{ListAttributes, SelectedListContent},
};
use protobuf::Message;
use reqwest::Method;
use serde_json::{Value, json};

use crate::analysis::Analysis;
use crate::model::{Card, Kind, Library, Link, Lyrics, Page, Release, SearchResults, Track};

/// Entities per extended-metadata request. The endpoint accepts at least 500; one request per
/// track is what used to trip the rate limiter and lose tracks.
const BATCH: usize = 300;
const MAX_RELEASES: usize = 150;
const SEARCH_HASH: &str = "fcad5a3e0d5af727fb76966f06971c19cfa2275e6ff7671196753e008611873c";

// Spotify accepts our sign-in only from a client that presents itself as a desktop. This fails the
// build for phones if the patched librespot-core is ever lost.
const _: () = assert!(matches!(librespot_core::config::OS.as_bytes(), b"linux" | b"macos" | b"windows"));

pub struct Api {
    pub session: Session,
    http: reqwest::Client,
    pub username: String,
    names: tokio::sync::Mutex<HashMap<String, String>>,
}

fn err(what: &'static str) -> impl Fn(Error) -> anyhow::Error {
    move |e| anyhow!("{what}: {e}")
}

fn id_of(uri: &str) -> &str {
    uri.rsplit(':').next().unwrap_or(uri)
}

fn uri_from_gid(kind: &str, gid: &[u8]) -> Option<String> {
    Some(format!("spotify:{kind}:{}", SpotifyId::from_raw(gid).ok()?.to_base62().ok()?))
}

fn image_url(id: &[u8]) -> Option<String> {
    (!id.is_empty()).then(|| {
        let hex: String = id.iter().map(|b| format!("{b:02x}")).collect();
        format!("https://i.scdn.co/image/{hex}")
    })
}

fn largest(images: &[pb::Image]) -> Option<String> {
    images.iter().max_by_key(|i| i.width()).and_then(|i| image_url(i.file_id()))
}

fn album_cover(a: &pb::Album) -> Option<String> {
    largest(&a.cover_group.image).or_else(|| largest(&a.cover))
}

fn artist_links(artists: &[pb::Artist]) -> Vec<Link> {
    artists
        .iter()
        .filter_map(|a| Some(Link { uri: uri_from_gid("artist", a.gid())?, name: a.name().to_string() }))
        .collect()
}

fn list_cover(a: &ListAttributes) -> Option<String> {
    let sizes = &a.picture_size;
    sizes
        .iter()
        .find(|p| p.target_name() == "large")
        .or_else(|| sizes.iter().find(|p| p.target_name() == "default"))
        .or_else(|| sizes.first())
        .map(|p| p.url().to_string())
        .filter(|u| !u.is_empty())
        .or_else(|| image_url(a.picture()))
}

/// Strip the markup Spotify puts in playlist descriptions.
pub(crate) fn plain_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    [("&quot;", "\""), ("&#x27;", "'"), ("&#39;", "'"), ("&#x2F;", "/"), ("&nbsp;", " "), ("&lt;", "<"), ("&gt;", ">"), ("&amp;", "&")]
        .iter()
        .fold(out, |acc, (from, to)| acc.replace(from, to))
        .trim()
        .to_string()
}

fn track_from(uri: String, t: &pb::Track, added_at: i64) -> Track {
    Track {
        uri,
        title: t.name().to_string(),
        artists: artist_links(&t.artist),
        album: Link {
            uri: uri_from_gid("album", t.album.gid()).unwrap_or_default(),
            name: t.album.name().to_string(),
        },
        cover: album_cover(&t.album),
        duration_ms: t.duration().max(0) as u64,
        explicit: t.explicit(),
        added_at,
        ..Default::default()
    }
}

impl Api {
    pub async fn connect() -> Result<Self> {
        let tokens = crate::auth::access_token().await?;
        let dir = crate::store::cache_dir().join("librespot");
        std::fs::create_dir_all(&dir)?;
        let cache = Cache::new(Some(dir.clone()), Some(dir), None, None).context("librespot cache")?;
        let session = Session::new(SessionConfig::default(), Some(cache));
        tokio::time::timeout(
            Duration::from_secs(20),
            session.connect(Credentials::with_access_token(tokens.access_token), false),
        )
        .await
        .map_err(|_| anyhow!("Spotify did not answer"))?
        .map_err(err("sign-in failed"))?;
        Ok(Self {
            username: session.username(),
            session,
            http: reqwest::Client::builder().timeout(Duration::from_secs(15)).build()?,
            names: Default::default(),
        })
    }

    pub fn is_alive(&self) -> bool {
        !self.session.is_invalid()
    }

    pub fn liked_uri(&self) -> String {
        format!("spotify:user:{}:collection", self.username)
    }

    pub(crate) async fn get_json(&self, endpoint: &str) -> Result<Value, Error> {
        let bytes = self.session.spclient().request_as_json(&Method::GET, endpoint, None, None).await?;
        serde_json::from_slice(&bytes).map_err(|e| Error::internal(e))
    }

    // ───────────── bulk entity metadata ─────────────

    async fn batch<M: Message>(&self, kind: ExtensionKind, uris: &[String]) -> Result<Vec<(String, M)>, Error> {
        let request = BatchedEntityRequest {
            entity_request: uris
                .iter()
                .map(|uri| EntityRequest {
                    entity_uri: uri.clone(),
                    query: vec![ExtensionQuery { extension_kind: kind.into(), ..Default::default() }],
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let response = self.session.spclient().get_extended_metadata(request).await?;
        Ok(response
            .extended_metadata
            .into_iter()
            .flat_map(|a| a.extension_data)
            .filter_map(|d| {
                let data = d.extension_data.into_option()?;
                Some((d.entity_uri, M::parse_from_bytes(&data.value).ok()?))
            })
            .collect())
    }

    /// Fetch metadata for any number of entities. Failed or partial batches are retried with
    /// backoff; an error is returned rather than silently dropping what is still missing.
    async fn entities<M: Message>(&self, kind: ExtensionKind, uris: &[String]) -> Result<HashMap<String, M>> {
        let mut seen = HashSet::new();
        let mut missing: Vec<String> = uris.iter().filter(|u| seen.insert(u.as_str())).cloned().collect();
        let mut found = HashMap::with_capacity(missing.len());
        let mut last_error = None;
        for attempt in 0..4u32 {
            if missing.is_empty() {
                break;
            }
            if attempt > 0 {
                tokio::time::sleep(Duration::from_millis(400 << attempt)).await;
            }
            last_error = None;
            let chunks: Vec<Vec<String>> = missing.chunks(BATCH).map(<[String]>::to_vec).collect();
            let results: Vec<_> = stream::iter(chunks)
                .map(|c| async move { self.batch::<M>(kind, &c).await })
                .buffer_unordered(3)
                .collect()
                .await;
            for r in results {
                match r {
                    Ok(items) => found.extend(items),
                    Err(e) => last_error = Some(e),
                }
            }
            missing.retain(|u| !found.contains_key(u));
            // A clean response without an entity means Spotify no longer has it; one retry is enough.
            if last_error.is_none() && attempt > 0 {
                break;
            }
        }
        if let Some(e) = last_error {
            bail!("metadata unavailable: {e}");
        }
        if !missing.is_empty() {
            log::info!("{} of {} entities no longer exist on Spotify", missing.len(), seen.len());
        }
        Ok(found)
    }

    /// Resolve tracks in order. Input is (uri, added_at).
    pub async fn tracks(&self, items: Vec<(String, i64)>) -> Result<Vec<Track>> {
        let items: Vec<_> = items.into_iter().filter(|(u, _)| u.starts_with("spotify:track:")).collect();
        let uris: Vec<String> = items.iter().map(|i| i.0.clone()).collect();
        let meta = self.entities::<pb::Track>(ExtensionKind::TRACK_V4, &uris).await?;
        Ok(items
            .into_iter()
            .filter_map(|(uri, at)| meta.get(&uri).map(|t| track_from(uri.clone(), t, at)))
            .collect())
    }

    // ───────────── library ─────────────

    async fn user_name(&self, user: &str) -> String {
        if user == "spotify" {
            return "Spotify".into();
        }
        if let Some(n) = self.names.lock().await.get(user) {
            return n.clone();
        }
        let ep = format!("/user-profile-view/v3/profile/{}?playlist_limit=0&artist_limit=0", urlencoding::encode(user));
        match self.get_json(&ep).await {
            Ok(v) => {
                let name = v["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(user).to_string();
                self.names.lock().await.insert(user.into(), name.clone());
                name
            }
            Err(_) => user.to_string(),
        }
    }

    pub async fn library(&self, previous: Option<&Library>) -> Result<Library> {
        let me = format!("/user-profile-view/v3/profile/{}?playlist_limit=0&artist_limit=0", self.username);
        let sp = self.session.spclient();
        let (root, me, saved, followed) = tokio::join!(
            sp.get_rootlist(0, Some(500)),
            self.get_json(&me),
            self.collection("collection"),
            self.collection("artist"),
        );
        let root = SelectedListContent::parse_from_bytes(&root.map_err(err("could not load playlists"))?)?;
        let mut playlists = Vec::new();
        for (item, meta) in root.contents.items.iter().zip(&root.contents.meta_items) {
            if !item.uri().starts_with("spotify:playlist:") || meta.attributes.name().is_empty() {
                continue;
            }
            playlists.push((
                Card {
                    uri: item.uri().to_string(),
                    kind: Kind::Playlist,
                    name: meta.attributes.name().to_string(),
                    subtitle: String::new(),
                    cover: list_cover(&meta.attributes),
                    count: meta.length().max(0) as u32,
                },
                meta.owner_username().to_string(),
            ));
        }

        let owners: HashSet<String> = playlists.iter().map(|p| p.1.clone()).collect();
        let owners: HashMap<String, String> = stream::iter(owners)
            .map(|o| async move { (o.clone(), self.user_name(&o).await) })
            .buffer_unordered(6)
            .collect()
            .await;
        let mut playlists: Vec<Card> = playlists
            .into_iter()
            .map(|(mut c, owner)| {
                c.subtitle = owners.get(&owner).cloned().unwrap_or(owner);
                c
            })
            .collect();
        self.fill_missing_covers(&mut playlists, previous).await;

        let albums: Vec<String> =
            saved.unwrap_or_default().into_iter().map(|i| i.0).filter(|u| u.starts_with("spotify:album:")).collect();
        let artists: Vec<String> = followed.unwrap_or_default().into_iter().map(|i| i.0).collect();
        let me = me.unwrap_or_default();
        Ok(Library {
            username: self.username.clone(),
            display_name: me["name"].as_str().unwrap_or(&self.username).to_string(),
            avatar: me["image_url"].as_str().map(str::to_string),
            playlists,
            albums: self.album_cards(&albums).await.unwrap_or_default().into_iter().map(|r| r.card).collect(),
            artists: self.artist_cards(&artists).await.unwrap_or_default(),
        })
    }

    /// Playlists without their own artwork borrow the cover of their first track.
    async fn fill_missing_covers(&self, playlists: &mut [Card], previous: Option<&Library>) {
        if let Some(prev) = previous {
            for p in playlists.iter_mut().filter(|p| p.cover.is_none()) {
                p.cover = prev.playlists.iter().find(|q| q.uri == p.uri).and_then(|q| q.cover.clone());
            }
        }
        let bare: Vec<String> =
            playlists.iter().filter(|p| p.cover.is_none() && p.count > 0).map(|p| p.uri.clone()).collect();
        let firsts: HashMap<String, String> = stream::iter(bare)
            .map(|uri| async move {
                let list = self.playlist_content(&uri).await.ok()?;
                let first = list.contents.items.iter().find(|i| i.uri().starts_with("spotify:track:"))?;
                Some((uri, first.uri().to_string()))
            })
            .buffer_unordered(4)
            .filter_map(|x| async move { x })
            .collect()
            .await;
        let uris: Vec<String> = firsts.values().cloned().collect();
        let Ok(meta) = self.entities::<pb::Track>(ExtensionKind::TRACK_V4, &uris).await else { return };
        for p in playlists.iter_mut().filter(|p| p.cover.is_none()) {
            p.cover = firsts.get(&p.uri).and_then(|t| meta.get(t)).and_then(|t| album_cover(&t.album));
        }
    }

    async fn album_cards(&self, uris: &[String]) -> Result<Vec<Release>> {
        let meta = self.entities::<pb::Album>(ExtensionKind::ALBUM_V4, uris).await?;
        Ok(uris
            .iter()
            .filter_map(|uri| {
                let a = meta.get(uri)?;
                let count: usize = a.disc.iter().map(|d| d.track.len()).sum();
                Some(Release {
                    card: Card {
                        uri: uri.clone(),
                        kind: Kind::Album,
                        name: a.name().to_string(),
                        subtitle: a.artist.iter().map(|x| x.name()).collect::<Vec<_>>().join(", "),
                        cover: album_cover(a),
                        count: count as u32,
                    },
                    year: a.date.year(),
                    group: String::new(),
                })
            })
            .collect())
    }

    async fn artist_cards(&self, uris: &[String]) -> Result<Vec<Card>> {
        let meta = self.entities::<pb::Artist>(ExtensionKind::ARTIST_V4, uris).await?;
        Ok(uris
            .iter()
            .filter_map(|uri| {
                let a = meta.get(uri)?;
                Some(Card {
                    uri: uri.clone(),
                    kind: Kind::Artist,
                    name: a.name().to_string(),
                    subtitle: "Artist".into(),
                    cover: largest(&a.portrait_group.image).or_else(|| largest(&a.portrait)),
                    count: 0,
                })
            })
            .collect())
    }

    /// Contexts the user played recently, newest first.
    pub async fn recent(&self, library: &Library) -> Result<Vec<Card>> {
        let ep = format!("/recently-played/v3/user/{}/recently-played?format=json&offset=0&limit=50", self.username);
        let v = self.get_json(&ep).await.map_err(err("recently played"))?;
        let mut seen = HashSet::new();
        let uris: Vec<String> = v["playContexts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| c["uri"].as_str())
            .map(|u| if u.ends_with(":collection") { self.liked_uri() } else { u.to_string() })
            .filter(|u| Kind::of(u).is_some_and(|k| k != Kind::User) && seen.insert(u.clone()))
            .take(24)
            .collect();
        let of = |kind| uris.iter().filter(|u| Kind::of(u) == Some(kind)).cloned().collect::<Vec<_>>();
        let (album_uris, artist_uris) = (of(Kind::Album), of(Kind::Artist));
        let unknown: Vec<String> =
            of(Kind::Playlist).into_iter().filter(|u| !library.playlists.iter().any(|p| &p.uri == u)).collect();
        let (albums, artists, others) = tokio::join!(
            self.album_cards(&album_uris),
            self.artist_cards(&artist_uris),
            stream::iter(unknown)
                .map(|uri| async move {
                    let list = self.playlist_content(&uri).await.ok()?;
                    let owner = self.user_name(list.owner_username()).await;
                    Some(Card {
                        uri,
                        kind: Kind::Playlist,
                        name: list.attributes.name().to_string(),
                        subtitle: owner,
                        cover: list_cover(&list.attributes),
                        count: list.length().max(0) as u32,
                    })
                })
                .buffer_unordered(6)
                .filter_map(|x| async move { x })
                .collect::<Vec<_>>(),
        );
        let mut cards: HashMap<String, Card> = library
            .playlists
            .iter()
            .cloned()
            .chain(others)
            .chain(albums.unwrap_or_default().into_iter().map(|r| r.card))
            .chain(artists.unwrap_or_default())
            .map(|c| (c.uri.clone(), c))
            .collect();
        cards.insert(self.liked_uri(), Card {
            uri: self.liked_uri(),
            kind: Kind::Liked,
            name: "Liked Songs".into(),
            subtitle: library.display_name.clone(),
            ..Default::default()
        });
        Ok(uris
            .iter()
            .filter_map(|u| cards.remove(u))
            .filter(|c| !c.name.is_empty())
            // Spotify's own mirror of Liked Songs would show up as a duplicate.
            .filter(|c| c.kind != Kind::Playlist || c.name != "Liked Songs")
            .take(16)
            .collect())
    }

    // ───────────── pages ─────────────

    async fn playlist_content(&self, uri: &str) -> Result<SelectedListContent> {
        let id = SpotifyId::from_base62(id_of(uri)).map_err(err("invalid playlist"))?;
        let bytes = self.session.spclient().get_playlist(&id).await.map_err(err("could not load playlist"))?;
        Ok(SelectedListContent::parse_from_bytes(&bytes)?)
    }

    async fn context_uris(&self, uri: &str) -> Result<Vec<String>> {
        let ctx = self.session.spclient().get_context(uri).await.map_err(err("could not load track list"))?;
        Ok(ctx.pages.iter().flat_map(|p| &p.tracks).filter_map(|t| t.uri.clone()).collect())
    }

    pub async fn page(&self, uri: &str) -> Result<Page> {
        match Kind::of(uri) {
            Some(Kind::Playlist) => self.playlist(uri).await,
            Some(Kind::Album) => self.album(uri).await,
            Some(Kind::Artist) => self.artist(uri).await,
            Some(Kind::Liked) => self.liked().await,
            Some(Kind::User) | None => bail!("cannot open {uri}"),
        }
    }

    async fn playlist(&self, uri: &str) -> Result<Page> {
        let list = self.playlist_content(uri).await?;
        let mut items: Vec<(String, i64)> = list
            .contents
            .items
            .iter()
            .map(|i| (i.uri().to_string(), i.attributes.timestamp() / 1000))
            .collect();
        if list.contents.truncated() || (list.length() as usize) > items.len() {
            let known = items.len();
            let all = self.context_uris(uri).await.unwrap_or_default();
            items.extend(all.into_iter().skip(known).map(|u| (u, 0)));
        }
        let (tracks, owner) = tokio::join!(self.tracks(items), self.user_name(list.owner_username()));
        let mut tracks = tracks?;
        // Songs that are gone from Spotify are missing from `tracks`, so both lists advance on their own.
        let mut entries = list.contents.items.iter();
        for t in &mut tracks {
            match entries.find(|i| i.uri() == t.uri) {
                Some(i) => t.uid = i.attributes.item_id().iter().map(|b| format!("{b:02x}")).collect(),
                None => break,
            }
        }
        Ok(Page {
            uri: uri.to_string(),
            kind: Kind::Playlist,
            editable: list.capabilities.can_edit_items(),
            name: list.attributes.name().to_string(),
            description: plain_text(list.attributes.description()),
            by: vec![Link { uri: format!("spotify:user:{}", list.owner_username()), name: owner }],
            cover: list_cover(&list.attributes).or_else(|| tracks.first().and_then(|t| t.cover.clone())),
            tracks,
            ..Default::default()
        })
    }

    async fn liked(&self) -> Result<Page> {
        let uri = self.liked_uri();
        // The context has the playback order, the collection has the dates.
        let (order, added) = tokio::join!(self.context_uris(&uri), self.collection("collection"));
        let added: HashMap<String, i64> = added.unwrap_or_default().into_iter().collect();
        let items = order?.into_iter().map(|u| { let at = added.get(&u).copied().unwrap_or(0); (u, at) }).collect();
        Ok(Page {
            uri,
            kind: Kind::Liked,
            name: "Liked Songs".into(),
            tracks: self.tracks(items).await?,
            ..Default::default()
        })
    }

    async fn album(&self, uri: &str) -> Result<Page> {
        let mut meta = self.entities::<pb::Album>(ExtensionKind::ALBUM_V4, &[uri.to_string()]).await?;
        let a = meta.remove(uri).ok_or_else(|| anyhow!("this album is not available"))?;
        let items =
            a.disc.iter().flat_map(|d| &d.track).filter_map(|t| Some((uri_from_gid("track", t.gid())?, 0))).collect();
        Ok(Page {
            uri: uri.to_string(),
            kind: Kind::Album,
            name: a.name().to_string(),
            description: a.label().to_string(),
            by: artist_links(&a.artist),
            cover: album_cover(&a),
            year: a.date.as_ref().map(|d| d.year()).filter(|y| *y > 0),
            tracks: self.tracks(items).await?,
            ..Default::default()
        })
    }

    async fn artist(&self, uri: &str) -> Result<Page> {
        let mut meta = self.entities::<pb::Artist>(ExtensionKind::ARTIST_V4, &[uri.to_string()]).await?;
        let a = meta.remove(uri).ok_or_else(|| anyhow!("this artist is not available"))?;
        let country = self.session.country();
        let top = a.top_track.iter().find(|t| t.country() == country).or(a.top_track.first());
        let top: Vec<(String, i64)> = top
            .into_iter()
            .flat_map(|t| &t.track)
            .filter_map(|t| Some((uri_from_gid("track", t.gid())?, 0)))
            .collect();

        let mut uris = Vec::new();
        let mut group_of = HashMap::new();
        for (label, groups) in
            [("Album", &a.album_group), ("Single", &a.single_group), ("Compilation", &a.compilation_group)]
        {
            // Each group lists regional variants of one release; the first is the one to show.
            for album in groups.iter().filter_map(|g| g.album.first()) {
                if let Some(u) = uri_from_gid("album", album.gid()) {
                    group_of.insert(u.clone(), label);
                    uris.push(u);
                }
            }
        }
        uris.truncate(MAX_RELEASES);
        let (tracks, releases, overview) =
            tokio::join!(self.tracks(top), self.album_cards(&uris), self.artist_overview(uri));
        let (artist, top) = match overview {
            Ok((info, top)) => (Some(info), top),
            Err(e) => {
                log::warn!("artist overview: {e:#}");
                Default::default()
            }
        };
        let mut releases = releases?;
        for r in &mut releases {
            r.group = match group_of.get(&r.card.uri).copied() {
                Some("Single") if r.card.count > 3 => "EP",
                Some(g) => g,
                None => "Album",
            }
            .into();
        }
        releases.sort_by_key(|r| std::cmp::Reverse(r.year));
        Ok(Page {
            uri: uri.to_string(),
            kind: Kind::Artist,
            name: a.name().to_string(),
            cover: largest(&a.portrait_group.image).or_else(|| largest(&a.portrait)),
            tracks: if top.is_empty() { tracks? } else { top },
            releases,
            artist,
            ..Default::default()
        })
    }

    // ───────────── search ─────────────

    pub async fn search(&self, query: &str) -> Result<SearchResults> {
        let (found, people) = tokio::join!(self.search_catalogue(query), self.people(query));
        match found {
            Ok(r) => Ok(SearchResults { people: people.unwrap_or_default(), ..r }),
            Err(e) => {
                // The persisted query hash can be retired at any time; tracks still resolve.
                log::warn!("catalogue search failed, falling back to tracks only: {e:#}");
                let ctx = format!("spotify:search:{}", urlencoding::encode(query).replace("%20", "+"));
                let items = self.context_uris(&ctx).await?.into_iter().map(|u| (u, 0)).collect();
                Ok(SearchResults { query: query.into(), tracks: self.tracks(items).await?, ..Default::default() })
            }
        }
    }

    /// Ask one of the queries of Spotify's own apps, which the server knows by their hash.
    pub(crate) async fn gql(&self, name: &str, hash: &str, variables: Value) -> Result<Value> {
        let token = self.session.login5().auth_token().await.map_err(err("auth"))?;
        let client_token = self.session.spclient().client_token().await.map_err(err("client token"))?;
        let body = json!({
            "operationName": name,
            "variables": variables,
            "extensions": {"persistedQuery": {"version": 1, "sha256Hash": hash}},
        });
        Ok(self
            .http
            .post("https://api-partner.spotify.com/pathfinder/v2/query")
            .bearer_auth(&token.access_token)
            .header("client-token", client_token)
            .header("app-platform", "Linux")
            .json(&body)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
    }

    async fn search_catalogue(&self, query: &str) -> Result<SearchResults> {
        let v = self
            .gql("searchDesktop", SEARCH_HASH, json!({
                "searchTerm": query, "offset": 0, "limit": 20, "numberOfTopResults": 5,
                "includeAudiobooks": false, "includeArtistHasConcertsField": false,
                "includePreReleases": false, "includeLocalConcertsField": false, "includeAuthors": false,
            }))
            .await?;
        let root = &v["data"]["searchV2"];
        if !root.is_object() {
            bail!("unexpected search response");
        }
        let list = |key: &str| root[key]["items"].as_array().cloned().unwrap_or_default();
        Ok(SearchResults {
            query: query.into(),
            top: root["topResultsV2"]["itemsV2"]
                .as_array()
                .into_iter()
                .flatten()
                .take(3)
                .find_map(|i| gql_card(&i["item"]["data"])),
            tracks: list("tracksV2").iter().filter_map(|i| gql_track(&i["item"]["data"])).collect(),
            artists: list("artists").iter().filter_map(|i| gql_card(&i["data"])).collect(),
            albums: list("albumsV2").iter().filter_map(|i| gql_card(&i["data"])).collect(),
            playlists: list("playlists").iter().filter_map(|i| gql_card(&i["data"])).collect(),
            people: Vec::new(),
        })
    }

    // ───────────── lyrics, radio ─────────────

    pub async fn lyrics(&self, track_uri: &str) -> Result<Option<Lyrics>> {
        let ep = format!("/color-lyrics/v2/track/{}?format=json&vocalRemoval=false", id_of(track_uri));
        let v = match self.get_json(&ep).await {
            Ok(v) => v,
            Err(e) if e.kind == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(err("lyrics")(e)),
        };
        let l = &v["lyrics"];
        let lines: Vec<(u64, String)> = l["lines"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|x| {
                let at = x["startTimeMs"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0);
                (at, x["words"].as_str().unwrap_or("").trim().to_string())
            })
            .collect();
        Ok((!lines.is_empty()).then(|| Lyrics {
            synced: l["syncType"].as_str() == Some("LINE_SYNCED"),
            provider: l["providerDisplayName"].as_str().unwrap_or("").to_string(),
            lines,
        }))
    }

    /// Spotify's analysis of how a track sounds over time.
    pub async fn analysis(&self, track_uri: &str) -> Result<Analysis> {
        let id = track_uri.strip_prefix("spotify:track:").context("not a track")?;
        let v = self.get_json(&format!("/audio-attributes/v1/audio-analysis/{id}?format=json")).await.map_err(err("no analysis"))?;
        Analysis::parse(&v).context("no analysis")
    }

    /// The radio playlist Spotify generates for a track.
    pub async fn radio(&self, track_uri: &str) -> Result<String> {
        let ep = format!("/inspiredby-mix/v2/seed_to_playlist/{track_uri}?response-format=json");
        let v = self.get_json(&ep).await.map_err(err("no radio for this song"))?;
        v["mediaItems"][0]["uri"].as_str().map(str::to_string).ok_or_else(|| anyhow!("no radio for this song"))
    }

    // ───────────── saved items (collection v2) ─────────────

    /// All (uri, added_at) pairs of a saved-items set.
    async fn collection(&self, set: &str) -> Result<Vec<(String, i64)>> {
        let mut out = Vec::new();
        let mut page_token = String::new();
        loop {
            let mut body = Vec::new();
            wire::string(&mut body, 1, &self.username);
            wire::string(&mut body, 2, set);
            wire::string(&mut body, 3, &page_token);
            wire::varint_field(&mut body, 4, 300);
            let bytes = self.collection_request("paging", &body).await.map_err(err("saved items"))?;
            page_token.clear();
            for (field, value) in wire::fields(&bytes) {
                match (field, value) {
                    (1, wire::Value::Bytes(item)) => {
                        let (mut uri, mut at, mut removed) = (String::new(), 0, false);
                        for (f, v) in wire::fields(item) {
                            match (f, v) {
                                (1, wire::Value::Bytes(b)) => uri = String::from_utf8_lossy(b).into_owned(),
                                (2, wire::Value::Varint(n)) => at = n as i64,
                                (3, wire::Value::Varint(n)) => removed = n != 0,
                                _ => {}
                            }
                        }
                        if !removed && !uri.is_empty() {
                            out.push((uri, at));
                        }
                    }
                    (2, wire::Value::Bytes(b)) => page_token = String::from_utf8_lossy(b).into_owned(),
                    _ => {}
                }
            }
            if page_token.is_empty() || out.len() > 20_000 {
                return Ok(out);
            }
        }
    }

    pub async fn set_liked(&self, uri: &str, liked: bool) -> Result<()> {
        let now = chrono::Utc::now().timestamp();
        let mut item = Vec::new();
        wire::string(&mut item, 1, uri);
        wire::varint_field(&mut item, 2, now as u64);
        wire::varint_field(&mut item, 3, (!liked) as u64);
        let mut body = Vec::new();
        wire::string(&mut body, 1, &self.username);
        wire::string(&mut body, 2, "collection");
        wire::bytes(&mut body, 3, &item);
        wire::string(&mut body, 4, &format!("{:016x}", chrono::Utc::now().timestamp_micros()));
        self.collection_request("write", &body).await.map_err(err("could not update Liked Songs"))?;
        Ok(())
    }

    async fn collection_request(&self, method: &str, body: &[u8]) -> Result<Vec<u8>, Error> {
        let mime = http::HeaderValue::from_static("application/vnd.collection-v2.spotify.proto");
        let mut headers = http::HeaderMap::new();
        headers.insert(http::header::CONTENT_TYPE, mime.clone());
        headers.insert(http::header::ACCEPT, mime);
        let ep = format!("/collection/v2/{method}");
        Ok(self.session.spclient().request(&Method::POST, &ep, Some(headers), Some(body)).await?.to_vec())
    }

    // ───────────── Connect commands ─────────────

    /// Send a player command to a Connect device the way Spotify's own remotes do. Soloist's
    /// WebSocket API cannot start a context at a given track; this can.
    pub async fn player_command(&self, device: &str, command: Value) -> Result<()> {
        let ep = format!("/connect-state/v1/player/command/from/{}/to/{device}", self.session.device_id());
        let body = json!({ "command": command }).to_string();
        let mut attempt = 0;
        loop {
            let sent = self.session.spclient().request_as_json(&Method::POST, &ep, None, Some(&body)).await;
            match sent {
                Ok(_) => return Ok(()),
                // A player that started moments ago is not reachable until Spotify has registered it.
                Err(e) if attempt < 3 => log::debug!("player command: {e}, retrying"),
                Err(e) => return Err(err("playback command rejected")(e)),
            }
            attempt += 1;
            tokio::time::sleep(Duration::from_millis(500 * attempt)).await;
        }
    }

    pub async fn play(&self, device: &str, context: &str, track: Option<&str>, shuffle: Option<bool>) -> Result<()> {
        self.play_from(device, context, track, shuffle, 0).await
    }

    pub async fn play_from(
        &self, device: &str, context: &str, track: Option<&str>, shuffle: Option<bool>, position_ms: u64,
    ) -> Result<()> {
        let mut options = json!({"license": "premium", "player_options_override": {}});
        if position_ms > 0 {
            options["seek_to"] = json!(position_ms);
        }
        if let Some(t) = track {
            options["skip_to"] = json!({"track_uri": t});
        }
        if let Some(s) = shuffle {
            options["player_options_override"] = json!({"shuffling_context": s});
        }
        self.player_command(device, json!({
            "endpoint": "play",
            "context": {"uri": context, "url": format!("context://{context}"), "metadata": {}},
            "play_origin": {"feature_identifier": "spotifast", "feature_version": env!("CARGO_PKG_VERSION")},
            "options": options,
            "logging_params": {},
        }))
        .await
    }

    pub async fn skip_to(&self, device: &str, uri: &str, uid: &str) -> Result<()> {
        self.player_command(device, json!({
            "endpoint": "skip_next",
            "track": {"uri": uri, "uid": uid},
            "logging_params": {},
        }))
        .await
    }
}

pub(crate) fn gql_image(sources: &Value) -> Option<String> {
    sources
        .as_array()?
        .iter()
        .max_by_key(|s| s["width"].as_u64().unwrap_or(0))
        .and_then(|s| s["url"].as_str())
        .map(str::to_string)
}

pub(crate) fn gql_artists(v: &Value) -> Vec<Link> {
    v["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| {
            Some(Link { uri: a["uri"].as_str()?.into(), name: a["profile"]["name"].as_str()?.into() })
        })
        .collect()
}

pub(crate) fn gql_track(d: &Value) -> Option<Track> {
    let album = &d["albumOfTrack"];
    Some(Track {
        uri: d["uri"].as_str().filter(|u| u.starts_with("spotify:track:"))?.into(),
        title: d["name"].as_str()?.into(),
        artists: gql_artists(&d["artists"]),
        album: Link {
            uri: album["uri"].as_str().unwrap_or("").into(),
            name: album["name"].as_str().unwrap_or("").into(),
        },
        cover: gql_image(&album["coverArt"]["sources"]),
        duration_ms: d["duration"]["totalMilliseconds"].as_u64().unwrap_or(0),
        explicit: d["contentRating"]["label"].as_str() == Some("EXPLICIT"),
        ..Default::default()
    })
}

pub(crate) fn gql_card(d: &Value) -> Option<Card> {
    let uri = d["uri"].as_str()?.to_string();
    let name = || d["name"].as_str().map(str::to_string);
    match d["__typename"].as_str()? {
        "Artist" => Some(Card {
            uri,
            kind: Kind::Artist,
            name: d["profile"]["name"].as_str()?.into(),
            subtitle: "Artist".into(),
            cover: gql_image(&d["visuals"]["avatarImage"]["sources"]),
            count: 0,
        }),
        "Album" => {
            let artists = gql_artists(&d["artists"]).iter().map(|a| a.name.clone()).collect::<Vec<_>>().join(", ");
            Some(Card {
                uri,
                kind: Kind::Album,
                name: name()?,
                subtitle: match d["date"]["year"].as_i64() {
                    Some(y) => format!("{y} • {artists}"),
                    None => artists,
                },
                cover: gql_image(&d["coverArt"]["sources"]),
                count: 0,
            })
        }
        "Playlist" => Some(Card {
            uri,
            kind: Kind::Playlist,
            name: name()?,
            subtitle: d["ownerV2"]["data"]["name"].as_str().unwrap_or("Playlist").into(),
            cover: gql_image(&d["images"]["items"][0]["sources"]),
            count: 0,
        }),
        _ => None,
    }
}

/// Just enough protobuf wire format for the collection endpoints, whose schema librespot does
/// not compile.
mod wire {
    pub enum Value<'a> {
        Varint(u64),
        Bytes(&'a [u8]),
    }

    fn varint(out: &mut Vec<u8>, mut v: u64) {
        while v >= 0x80 {
            out.push(v as u8 | 0x80);
            v >>= 7;
        }
        out.push(v as u8);
    }

    pub fn varint_field(out: &mut Vec<u8>, field: u32, v: u64) {
        if v != 0 {
            varint(out, (field << 3) as u64);
            varint(out, v);
        }
    }

    pub fn bytes(out: &mut Vec<u8>, field: u32, v: &[u8]) {
        varint(out, (field << 3 | 2) as u64);
        varint(out, v.len() as u64);
        out.extend_from_slice(v);
    }

    pub fn string(out: &mut Vec<u8>, field: u32, v: &str) {
        if !v.is_empty() {
            bytes(out, field, v.as_bytes());
        }
    }

    fn read_varint(b: &mut &[u8]) -> Option<u64> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let (&byte, rest) = b.split_first()?;
            *b = rest;
            v |= ((byte & 0x7f) as u64) << shift;
            if byte & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    }

    /// Iterate over the fields of a message; stops at the first malformed one.
    pub fn fields(mut b: &[u8]) -> impl Iterator<Item = (u32, Value<'_>)> {
        std::iter::from_fn(move || {
            loop {
                let tag = read_varint(&mut b)?;
                let field = (tag >> 3) as u32;
                let skip = match tag & 7 {
                    0 => return Some((field, Value::Varint(read_varint(&mut b)?))),
                    2 => {
                        let len = read_varint(&mut b)? as usize;
                        let (head, rest) = b.split_at_checked(len)?;
                        b = rest;
                        return Some((field, Value::Bytes(head)));
                    }
                    1 => 8,
                    5 => 4,
                    _ => return None,
                };
                b = b.get(skip..)?;
            }
        })
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn round_trip() {
            let mut m = Vec::new();
            string(&mut m, 1, "spotify:track:x");
            varint_field(&mut m, 2, 1_798_116_291);
            varint_field(&mut m, 3, 0);
            let got: Vec<_> = fields(&m).collect();
            assert_eq!(got.len(), 2);
            assert!(matches!(got[0], (1, Value::Bytes(b"spotify:track:x"))));
            assert!(matches!(got[1], (2, Value::Varint(1_798_116_291))));
        }

        #[test]
        fn malformed_input_terminates() {
            assert_eq!(fields(&[0x0a, 0xff, 0x01, 0x00]).count(), 0);
            assert_eq!(fields(&[0xff; 20]).count(), 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptions_lose_markup() {
        assert_eq!(plain_text("With <a href=\"spotify:x\">Tarkan</a> &amp; more"), "With Tarkan & more");
        assert_eq!(plain_text("a &lt;b&gt; c"), "a <b> c");
    }

    #[test]
    fn kinds() {
        assert_eq!(Kind::of("spotify:user:123:collection"), Some(Kind::Liked));
        assert_eq!(Kind::of("spotify:album:abc"), Some(Kind::Album));
        assert_eq!(Kind::of("spotify:show:abc"), None);
        assert_eq!(Kind::of("spotify:user:abc"), Some(Kind::User));
        assert_eq!(Kind::of("spotify:user:abc:playlist:def"), None);
    }
}
