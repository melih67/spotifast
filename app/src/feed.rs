//! Everything that is not the music itself: Spotify's own home page, genres, new releases, people,
//! statistics, credits, and changes to playlists and the library.

use anyhow::{Context as _, Result, anyhow, bail};
use librespot_core::SpotifyId;
use librespot_protocol::playlist4_external::{
    Add, CreateListReply, Delta, Item, ItemAttributes, ListAttributes, ListAttributesPartialState, ListChanges, Op,
    UpdateListAttributes, op::Kind as OpKind,
};
use protobuf::{EnumOrUnknown, Message, MessageField};
use reqwest::Method;
use serde_json::{Value, json};

use crate::api::{Api, gql_artists, gql_card, gql_image, gql_track, plain_text};
use crate::model::{Activity, ArtistInfo, Card, Concert, Credits, Feed, Genre, Kind, Link, Person, Shelf, Track};

/// The queries of Spotify's web player, known to the server by these hashes.
mod query {
    pub type Query = (&'static str, &'static str);
    pub const HOME: Query = ("home", "b15801631eddd11480e2ffff75f2e7e68678c3f2fa4e9893829ee6b7dff1ff0b");
    pub const BROWSE: Query = ("browseAll", "dbd8b55e09a58afc52eab438bc228ba28fd72ac2f2148c6c26354980e4579001");
    pub const GENRE: Query = ("browsePage", "f5c4e6d668f5716464a231c1cc8b22c1cbf6ad68b09929fd7de813a30581298b");
    pub const NEW: Query = ("queryWhatsNewFeed", "d889c8c936ab192af8ced595427f5ba2acdf63478fdc0a181c8d477f8322630e");
    pub const TOP: Query = ("userTopContent", "49ee15704de4a7fdeac65a02db20604aa11e46f02e809c55d9a89f6db9754356");
    pub const ARTIST: Query = ("queryArtistOverview", "1ac33ddab5d39a3a9c27802774e6d78b9405cc188c6f75aed007df2a32737c72");
    pub const CREDITS: Query =
        ("queryTrackCreditsGroupedModal", "f135fb9be58a72d041ab5d214d817021a272405d883860468e2627afb01a3ca9");
    pub const PEOPLE: Query = ("searchUsers", "8f358dd82e62f61dd4ceaa9f8cd0889e644c9b707f1b724fbfb356a757cb7e5a");
    pub const ADD: Query = ("addToPlaylist", "b907ad6b088d5bf7680fa81198996d58398c2d55dfcdf59fcc959e0be98a418a");
    pub const REMOVE: Query = ("removeFromPlaylist", "b907ad6b088d5bf7680fa81198996d58398c2d55dfcdf59fcc959e0be98a418a");
    pub const SAVE: Query = ("addToLibrary", "896ebcb47815681340860d121cb5d494e157e2a78d3950385cd54e0393c67148");
    pub const DROP: Query = ("removeFromLibrary", "896ebcb47815681340860d121cb5d494e157e2a78d3950385cd54e0393c67148");
    pub const FOLLOW: Query = ("followUsers", "c00e0cb6c7766e7230fc256cf4fe07aec63b53d1160a323940fce7b664e95596");
    pub const UNFOLLOW: Query = ("unfollowUsers", "c00e0cb6c7766e7230fc256cf4fe07aec63b53d1160a323940fce7b664e95596");
}

const CLIENT: &str = "INTEGRATION_WEB_PLAYER";
/// The periods of the statistics page, in the order of its tabs
const PERIODS: [&str; 3] = ["SHORT_TERM", "MID_TERM", "LONG_TERM"];

fn list<'a>(v: &'a Value) -> impl Iterator<Item = &'a Value> {
    v.as_array().into_iter().flatten()
}

fn string(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

/// Numbers arrive as numbers or as text.
fn number(v: &Value) -> u64 {
    v.as_u64().or_else(|| v.as_str()?.parse().ok()).unwrap_or(0)
}

fn color(hex: &str) -> Option<[u8; 3]> {
    let n = u32::from_str_radix(hex.trim_start_matches('#').get(..6)?, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

/// Sections of the home page and of genres are built the same way. Those with a single cover are
/// gathered in one row at the end.
fn shelves(sections: &Value) -> Vec<Shelf> {
    let all: Vec<Shelf> = list(&sections["items"])
        .filter_map(|s| {
            let title = string(&s["data"]["title"]["transformedLabel"]);
            let cards: Vec<Card> = list(&s["sectionItems"]["items"]).filter_map(|i| gql_card(&i["content"]["data"])).collect();
            (!title.is_empty() && !cards.is_empty()).then(|| Shelf { title, cards, ..Default::default() })
        })
        .collect();
    let (single, mut rows): (Vec<Shelf>, Vec<Shelf>) = all.into_iter().partition(|s| s.cards.len() == 1);
    let mut seen = std::collections::HashSet::new();
    let cards: Vec<Card> = single.into_iter().flat_map(|s| s.cards).filter(|c| seen.insert(c.uri.clone())).collect();
    if !cards.is_empty() {
        rows.push(Shelf { title: "More picks".into(), cards, ..Default::default() });
    }
    rows
}

fn genres(sections: &Value) -> Vec<Genre> {
    list(&sections["items"])
        .flat_map(|s| list(&s["sectionItems"]["items"]))
        .filter_map(|i| {
            let card = &i["content"]["data"]["data"]["cardRepresentation"];
            // Only music can be played here.
            let spoken = |name: &str| ["Podcast", "Audiobook"].iter().any(|s| name.contains(s));
            Some(Genre {
                uri: i["uri"].as_str().filter(|u| u.starts_with("spotify:page:"))?.into(),
                name: card["title"]["transformedLabel"].as_str().filter(|n| !spoken(n))?.into(),
                color: card["backgroundColor"]["hex"].as_str().and_then(color).unwrap_or([90, 90, 90]),
                cover: gql_image(&card["artwork"]["sources"]),
            })
        })
        .collect()
}

/// Someone in a list of followers.
fn profile_card(p: &Value) -> Option<Card> {
    let uri = p["uri"].as_str()?;
    let kind = Kind::of(uri).filter(|k| k.is_round())?;
    Some(Card {
        uri: uri.into(),
        kind,
        name: p["name"].as_str().filter(|n| !n.is_empty())?.into(),
        subtitle: kind.label().into(),
        cover: p["image_url"].as_str().map(str::to_string),
        count: 0,
    })
}

fn playlist_card(p: &Value) -> Option<Card> {
    Some(Card {
        uri: p["uri"].as_str()?.into(),
        kind: Kind::Playlist,
        name: p["name"].as_str()?.into(),
        subtitle: string(&p["owner_name"]),
        cover: p["image_url"].as_str().map(picture),
        count: 0,
    })
}

/// Pictures are sometimes named by URI.
fn picture(url: &str) -> String {
    match url.strip_prefix("spotify:image:") {
        Some(id) => format!("https://i.scdn.co/image/{id}"),
        None => url.to_string(),
    }
}

/// `None` for friends who share nothing.
fn activity(f: &Value) -> Option<Activity> {
    let (user, track) = (&f["user"], &f["track"]);
    let link = |v: &Value| Link { uri: string(&v["uri"]), name: string(&v["name"]) };
    let uri = track["uri"].as_str().filter(|u| u.starts_with("spotify:track:"))?;
    Some(Activity {
        friend: Card {
            uri: user["uri"].as_str()?.into(),
            kind: Kind::User,
            name: string(&user["name"]),
            cover: user["imageUrl"].as_str().filter(|u| !u.is_empty()).map(picture),
            ..Default::default()
        },
        track: Track {
            uri: uri.into(),
            title: string(&track["name"]),
            artists: vec![link(&track["artist"])],
            album: link(&track["album"]),
            cover: track["imageUrl"].as_str().filter(|u| !u.is_empty()).map(picture),
            ..Default::default()
        },
        context: link(&track["context"]),
        at: f["timestamp"].as_i64().unwrap_or(0) / 1000,
    })
}

fn artist_info(a: &Value) -> ArtistInfo {
    let (stats, profile, related) = (&a["stats"], &a["profile"], &a["relatedContent"]);
    let cards = |v: &Value| list(&v["items"]).filter_map(|i| gql_card(&i["data"])).collect::<Vec<_>>();
    let mut shelves = vec![
        // These come without a type of their own.
        ("Fans also like", list(&related["relatedArtists"]["items"]).filter_map(|i| {
            Some(Card {
                uri: i["uri"].as_str()?.into(),
                kind: Kind::Artist,
                name: i["profile"]["name"].as_str()?.into(),
                subtitle: "Artist".into(),
                cover: gql_image(&i["visuals"]["avatarImage"]["sources"]),
                count: 0,
            })
        }).collect()),
        ("Featuring", cards(&related["featuringV2"])),
        ("Artist playlists", cards(&profile["playlistsV2"])),
        ("Discovered on", cards(&related["discoveredOnV2"])),
        ("Appears on", list(&related["appearsOn"]["items"]).filter_map(|i| {
            let r = &i["releases"]["items"][0];
            Some(Card {
                uri: r["uri"].as_str()?.into(),
                kind: Kind::Album,
                name: r["name"].as_str()?.into(),
                subtitle: gql_artists(&r["artists"]).into_iter().map(|a| a.name).collect::<Vec<_>>().join(", "),
                cover: gql_image(&r["coverArt"]["sources"]),
                count: 0,
            })
        }).collect()),
    ];
    shelves.retain(|(_, cards): &(&str, Vec<Card>)| !cards.is_empty());
    ArtistInfo {
        monthly_listeners: number(&stats["monthlyListeners"]),
        followers: number(&stats["followers"]),
        rank: number(&stats["worldRank"]) as u32,
        verified: profile["verified"].as_bool().unwrap_or(false),
        about: plain_text(profile["biography"]["text"].as_str().unwrap_or("")),
        header: gql_image(&a["headerImage"]["data"]["sources"]),
        cities: list(&stats["topCities"]["items"])
            .map(|c| (format!("{}, {}", string(&c["city"]), string(&c["country"])), number(&c["numberOfListeners"])))
            .collect(),
        links: list(&profile["externalLinks"]["items"])
            .map(|l| Link { uri: string(&l["url"]), name: string(&l["name"]) })
            .filter(|l| l.uri.starts_with("https://"))
            .collect(),
        concerts: list(&a["goods"]["concerts"]["items"]).filter_map(|c| concert(&c["data"])).collect(),
        shelves: shelves.into_iter().map(|(title, cards)| Shelf { title: title.into(), cards, ..Default::default() }).collect(),
    }
}

fn concert(c: &Value) -> Option<Concert> {
    let place = &c["location"];
    Some(Concert {
        uri: c["uri"].as_str()?.into(),
        title: string(&c["title"]),
        place: [&place["name"], &place["city"]].into_iter().filter_map(|p| p.as_str()).collect::<Vec<_>>().join(", "),
        date: string(&c["startDateIsoString"]),
    })
}

fn credits(uri: &str, t: &Value) -> Credits {
    let c = &t["creditsTrait"];
    let mut roles: Vec<(String, Vec<Link>)> = Vec::new();
    for person in list(&c["contributors"]["items"]) {
        let (role, who) = (string(&person["role"]), Link { uri: string(&person["uri"]), name: string(&person["name"]) });
        match roles.iter_mut().find(|r| r.0 == role) {
            Some((_, all)) if all.iter().any(|l| l.name == who.name) => {}
            Some((_, all)) => all.push(who),
            None => roles.push((role, vec![who])),
        }
    }
    let source = list(&c["sources"]["items"]).filter_map(|s| s["name"].as_str()).collect::<Vec<_>>().join(", ");
    Credits { uri: uri.into(), roles, source }
}

impl Api {
    async fn ask(&self, (name, hash): query::Query, variables: Value) -> Result<Value> {
        let mut v = self.gql(name, hash, variables).await?;
        // Errors come with a success status and usually without data.
        if v["data"].is_null() {
            bail!("{}", v["errors"][0]["message"].as_str().unwrap_or("Spotify did not understand the request"));
        }
        Ok(v["data"].take())
    }

    pub async fn feed(&self, key: &str) -> Result<Feed> {
        let feed = match key {
            "home" => self.home().await?,
            "browse" => self.browse().await?,
            "new" => self.new_releases().await?,
            "friends" => self.friends().await?,
            _ if key.starts_with("top:") => self.top(key).await?,
            _ if key.starts_with("spotify:page:") => self.genre(key).await?,
            _ if Kind::of(key) == Some(Kind::User) => self.person(key).await?,
            _ => bail!("cannot open {key}"),
        };
        let shelves = feed.shelves.into_iter().filter(|s| !s.cards.is_empty() || !s.tracks.is_empty()).collect();
        Ok(Feed { key: key.into(), shelves, ..feed })
    }

    async fn home(&self) -> Result<Feed> {
        let v = self.ask(query::HOME, json!({
            "homeEndUserIntegration": CLIENT,
            "timeZone": time_zone(),
            "sp_t": "",
            "facet": "",
            "sectionItemsLimit": 20,
            "includeEpisodeContentRatingsV2": false,
            "includeHomeChapterVideoCards": false,
        })).await?;
        Ok(Feed { title: "Home".into(), shelves: shelves(&v["home"]["sectionContainer"]["sections"]), ..Default::default() })
    }

    async fn browse(&self) -> Result<Feed> {
        let v = self.ask(query::BROWSE, json!({
            "pagePagination": {"offset": 0, "limit": 10},
            "sectionPagination": {"offset": 0, "limit": 99},
            "browseEndUserIntegration": CLIENT,
        })).await?;
        Ok(Feed { title: "Browse".into(), genres: genres(&v["browseStart"]["sections"]), ..Default::default() })
    }

    async fn genre(&self, uri: &str) -> Result<Feed> {
        let v = self.ask(query::GENRE, json!({
            "uri": uri,
            "pagePagination": {"offset": 0, "limit": 20},
            "sectionPagination": {"offset": 0, "limit": 20},
            "browseEndUserIntegration": CLIENT,
        })).await?;
        let page = &v["browse"];
        Ok(Feed {
            title: string(&page["header"]["title"]["transformedLabel"]),
            shelves: shelves(&page["sections"]),
            genres: genres(&page["sections"]),
            ..Default::default()
        })
    }

    async fn new_releases(&self) -> Result<Feed> {
        let v = self.ask(query::NEW, json!({
            "offset": 0,
            "limit": 50,
            "onlyUnPlayedItems": false,
            "includedContentTypes": [],
            "includeEpisodeContentRatingsV2": false,
        })).await?;
        let now = chrono::Utc::now().timestamp();
        let (mut week, mut earlier) = (Vec::new(), Vec::new());
        for item in list(&v["whatsNewFeedItems"]["items"]) {
            let Some(card) = gql_card(&item["content"]["data"]) else { continue };
            let at = item["timestamp"]["isoString"].as_str().and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok());
            let recent = at.is_some_and(|at| now - at.timestamp() < 7 * 86_400);
            if recent { &mut week } else { &mut earlier }.push(card);
        }
        let shelf = |title: &str, cards| Shelf { title: title.into(), cards, ..Default::default() };
        Ok(Feed {
            title: "New releases".into(),
            shelves: vec![shelf("This week", week), shelf("Earlier", earlier)],
            ..Default::default()
        })
    }

    async fn top(&self, key: &str) -> Result<Feed> {
        let period = key.strip_prefix("top:").and_then(|n| PERIODS.get(n.parse::<usize>().ok()?)).context("no such period")?;
        let range = |limit: u32| json!({"offset": 0, "limit": limit, "sortBy": "AFFINITY", "timeRange": period});
        let v = self.ask(query::TOP, json!({
            "includeTopArtists": true, "topArtistsInput": range(20),
            "includeTopTracks": true, "topTracksInput": range(50),
        })).await?;
        let profile = &v["me"]["profile"];
        Ok(Feed {
            title: "Your top music".into(),
            shelves: vec![
                Shelf {
                    title: "Top artists".into(),
                    cards: list(&profile["topArtists"]["items"]).filter_map(|i| gql_card(&i["data"])).collect(),
                    ..Default::default()
                },
                Shelf {
                    title: "Top songs".into(),
                    tracks: list(&profile["topTracks"]["items"]).filter_map(|i| gql_track(&i["data"])).collect(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        })
    }

    async fn profiles(&self, user: &str, which: &str) -> Vec<Card> {
        let ep = format!("/user-profile-view/v3/profile/{}/{which}", urlencoding::encode(user));
        match self.get_json(&ep).await {
            Ok(v) => list(&v["profiles"]).filter_map(profile_card).collect(),
            Err(e) => {
                log::info!("{which}: {e}");
                Vec::new()
            }
        }
    }

    async fn friends(&self) -> Result<Feed> {
        let (now, following, followers) = tokio::join!(
            self.get_json("/presence-view/v1/buddylist"),
            self.profiles(&self.username, "following"),
            self.profiles(&self.username, "followers"),
        );
        let now = now.map_err(|e| anyhow!("friends: {e}"))?;
        let mut activity: Vec<Activity> = list(&now["friends"]).filter_map(activity).collect();
        activity.sort_by_key(|a| std::cmp::Reverse(a.at));
        let people = |cards: Vec<Card>| cards.into_iter().filter(|c| c.kind == Kind::User).collect::<Vec<_>>();
        Ok(Feed {
            title: "Friends".into(),
            activity,
            shelves: vec![
                Shelf { title: "People you follow".into(), cards: people(following), ..Default::default() },
                Shelf { title: "Followers".into(), cards: people(followers), ..Default::default() },
            ],
            ..Default::default()
        })
    }

    async fn person(&self, uri: &str) -> Result<Feed> {
        let user = urlencoding::decode(uri.rsplit(':').next().unwrap_or(""))?.into_owned();
        let ep = format!("/user-profile-view/v3/profile/{}?playlist_limit=50&artist_limit=20", urlencoding::encode(&user));
        let (profile, following, followers) =
            tokio::join!(self.get_json(&ep), self.profiles(&user, "following"), self.profiles(&user, "followers"));
        let p = profile.map_err(|e| anyhow!("this profile is not available: {e}"))?;
        let (artists, people): (Vec<Card>, Vec<Card>) = following.into_iter().partition(|c| c.kind == Kind::Artist);
        let recent = list(&p["recently_played_artists"]).filter_map(profile_card).collect();
        let shelf = |title: &str, cards| Shelf { title: title.into(), cards, ..Default::default() };
        Ok(Feed {
            title: string(&p["name"]),
            person: Some(Person {
                card: Card {
                    uri: uri.into(),
                    kind: Kind::User,
                    name: p["name"].as_str().unwrap_or(&user).into(),
                    cover: p["image_url"].as_str().map(picture),
                    ..Default::default()
                },
                followers: number(&p["followers_count"]),
                following: number(&p["following_count"]),
                is_followed: p["is_following"].as_bool().unwrap_or(false),
                is_me: user == self.username,
            }),
            shelves: vec![
                shelf("Recently played artists", recent),
                shelf("Public playlists", list(&p["public_playlists"]).filter_map(playlist_card).collect()),
                shelf("Follows these artists", artists),
                shelf("Follows", people),
                shelf("Followers", followers),
            ],
            ..Default::default()
        })
    }

    pub async fn people(&self, name: &str) -> Result<Vec<Card>> {
        let v = self.ask(query::PEOPLE, json!({
            "searchTerm": name, "offset": 0, "limit": 20, "numberOfTopResults": 5,
            "includeAudiobooks": false, "includePreReleases": false, "includeAuthors": false,
        })).await?;
        Ok(list(&v["searchV2"]["users"]["items"])
            .filter_map(|i| {
                let u = &i["data"];
                Some(Card {
                    uri: u["uri"].as_str()?.into(),
                    kind: Kind::User,
                    name: u["displayName"].as_str()?.into(),
                    subtitle: "Profile".into(),
                    cover: gql_image(&u["avatar"]["sources"]),
                    count: 0,
                })
            })
            .collect())
    }

    /// What Spotify knows about an artist, and how often the popular songs were played.
    pub async fn artist_overview(&self, uri: &str) -> Result<(ArtistInfo, Vec<Track>)> {
        let v = self.ask(query::ARTIST, json!({"uri": uri, "locale": "", "preReleaseV2": false})).await?;
        let a = &v["artistUnion"];
        let top = list(&a["discography"]["topTracks"]["items"])
            .filter_map(|i| Some(Track { plays: number(&i["track"]["playcount"]), ..gql_track(&i["track"])? }))
            .collect();
        Ok((artist_info(a), top))
    }

    pub async fn credits(&self, track: &str) -> Result<Credits> {
        let v = self.ask(query::CREDITS, json!({"trackUri": track, "contributorsLimit": 100, "contributorsOffset": 0})).await?;
        Ok(credits(track, &v["trackUnion"]))
    }

    // ───────────── changes ─────────────

    pub async fn set_saved(&self, uri: &str, saved: bool) -> Result<()> {
        if Kind::of(uri) == Some(Kind::User) {
            let name = urlencoding::decode(uri.rsplit(':').next().unwrap_or(""))?.into_owned();
            self.ask(if saved { query::FOLLOW } else { query::UNFOLLOW }, json!({"usernames": [name]})).await?;
        } else {
            self.ask(if saved { query::SAVE } else { query::DROP }, json!({"libraryItemUris": [uri], "interactionId": null})).await?;
        }
        Ok(())
    }

    pub async fn add_to_playlist(&self, playlist: &str, tracks: &[String]) -> Result<()> {
        self.ask(query::ADD, json!({
            "playlistUri": playlist,
            "playlistItemUris": tracks,
            "newPosition": {"moveType": "BOTTOM_OF_PLAYLIST", "fromUid": null},
            "interactionId": null,
        })).await?;
        Ok(())
    }

    pub async fn remove_from_playlist(&self, playlist: &str, uid: &str) -> Result<()> {
        self.ask(query::REMOVE, json!({"playlistUri": playlist, "uids": [uid]})).await?;
        Ok(())
    }

    /// Create a playlist and put it first in the library, as Spotify's own apps do. Returns its URI.
    pub async fn create_playlist(&self, name: &str) -> Result<String> {
        let named = Op {
            kind: Some(EnumOrUnknown::new(OpKind::UPDATE_LIST_ATTRIBUTES)),
            update_list_attributes: MessageField::some(UpdateListAttributes {
                new_attributes: MessageField::some(ListAttributesPartialState {
                    values: MessageField::some(ListAttributes { name: Some(name.into()), ..Default::default() }),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            ..Default::default()
        };
        let delta = Delta { ops: vec![named], ..Default::default() };
        let reply = self.playlist_request("/playlist/v2/playlist", &delta.write_to_bytes()?).await?;
        let uri = CreateListReply::parse_from_bytes(&reply)?.uri().to_string();
        SpotifyId::from_base62(uri.rsplit(':').next().unwrap_or("")).map_err(|_| anyhow!("Spotify created no playlist"))?;

        let entry = Item {
            uri: Some(uri.clone()),
            attributes: MessageField::some(ItemAttributes {
                timestamp: Some(chrono::Utc::now().timestamp_millis()),
                public: Some(false),
                ..Default::default()
            }),
            ..Default::default()
        };
        let listed = Op {
            kind: Some(EnumOrUnknown::new(OpKind::ADD)),
            add: MessageField::some(Add { items: vec![entry], add_first: Some(true), ..Default::default() }),
            ..Default::default()
        };
        let root = self.session.spclient().get_rootlist(0, Some(1)).await.map_err(|e| anyhow!("your library: {e}"))?;
        let root = librespot_protocol::playlist4_external::SelectedListContent::parse_from_bytes(&root)?;
        let changes = ListChanges {
            base_revision: root.revision,
            deltas: vec![Delta { ops: vec![listed], ..Default::default() }],
            ..Default::default()
        };
        let ep = format!("/playlist/v2/user/{}/rootlist/changes", urlencoding::encode(&self.username));
        self.playlist_request(&ep, &changes.write_to_bytes()?).await?;
        Ok(uri)
    }

    async fn playlist_request(&self, endpoint: &str, body: &[u8]) -> Result<Vec<u8>> {
        let mime = http::HeaderValue::from_static("application/x-protobuf");
        let mut headers = http::HeaderMap::new();
        headers.insert(http::header::CONTENT_TYPE, mime.clone());
        headers.insert(http::header::ACCEPT, mime);
        let sent = self.session.spclient().request(&Method::POST, endpoint, Some(headers), Some(body)).await;
        Ok(sent.map_err(|e| anyhow!("Spotify did not accept the playlist: {e}"))?.to_vec())
    }
}

/// Spotify wants the name of a time zone, for "Good morning" and the like. Only the offset is known
/// here; such a zone exists for every full hour, with the sign the other way round.
fn time_zone() -> String {
    let hours = chrono::Local::now().offset().local_minus_utc() / 3600;
    match hours {
        0 => "Etc/UTC".into(),
        h => format!("Etc/GMT{:+}", -h),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn friends_who_share() {
        let f = json!({
            "timestamp": 1_798_116_291_000i64,
            "user": {"uri": "spotify:user:ada", "name": "Ada", "imageUrl": ""},
            "track": {
                "uri": "spotify:track:1", "name": "Song", "imageUrl": "spotify:image:ab",
                "artist": {"uri": "spotify:artist:2", "name": "Band"},
                "album": {"uri": "spotify:album:3", "name": "Record"},
                "context": {"uri": "spotify:playlist:4", "name": "Mix"},
            },
        });
        let a = activity(&f).unwrap();
        assert_eq!((a.friend.name.as_str(), a.friend.cover, a.at), ("Ada", None, 1_798_116_291));
        assert_eq!(a.track.cover.as_deref(), Some("https://i.scdn.co/image/ab"));
        assert_eq!(a.context.name, "Mix");
        assert_eq!(activity(&json!({"user": {"uri": "spotify:user:b"}})), None);
    }

    #[test]
    fn credits_are_grouped() {
        let person = |name: &str, role: &str| json!({"name": name, "role": role, "uri": null});
        let t = json!({"creditsTrait": {"contributors": {"items": [
            person("A", "Producer"), person("B", "Writer"), person("C", "Producer"), person("A", "Producer"),
        ]}, "sources": {"items": [{"name": "Label"}]}}});
        let c = credits("spotify:track:1", &t);
        let names: Vec<(&str, usize)> = c.roles.iter().map(|r| (r.0.as_str(), r.1.len())).collect();
        assert_eq!(names, [("Producer", 2), ("Writer", 1)]);
        assert_eq!(c.source, "Label");
    }

    #[test]
    fn sections_without_music_are_left_out() {
        let sections = json!({"items": [
            {"data": {"title": {"transformedLabel": "Podcasts"}}, "sectionItems": {"items": [{"content": {"data": {"__typename": "Podcast", "uri": "spotify:show:1"}}}]}},
            {"data": {"title": {"transformedLabel": "For you"}}, "sectionItems": {"items": [
                {"content": {"data": {"__typename": "Playlist", "uri": "spotify:playlist:1", "name": "Mix"}}},
            ]}},
        ]});
        let s = shelves(&sections);
        assert_eq!(s.len(), 1);
        assert_eq!((s[0].title.as_str(), s[0].cards[0].name.as_str()), ("More picks", "Mix"));
    }

    #[test]
    fn hex_colors() {
        assert_eq!(color("#ff8000"), Some([255, 128, 0]));
        assert_eq!(color("nope"), None);
    }

    /// Asks Spotify for real, with the account of this computer, and only reads:
    /// `SPOTIFAST_LIVE=1 cargo test --release live -- --ignored --nocapture`
    #[tokio::test]
    #[ignore]
    async fn live() {
        // Reads from the signed-in account, which only exists on a developer's computer.
        if std::env::var_os("SPOTIFAST_LIVE").is_none() {
            return;
        }
        let api = Api::connect().await.unwrap();
        for key in ["home", "browse", "new", "friends", "top:0", "top:1", "top:2"] {
            report(key, api.feed(key).await);
        }
        let browse = api.feed("browse").await.unwrap();
        for g in browse.genres.iter().take(4) {
            report("genre", api.feed(&g.uri).await);
        }
        report("me", api.feed(&format!("spotify:user:{}", api.username)).await);
        println!("people: {}", api.people("daft").await.unwrap().len());
        let page = api.page("spotify:artist:4tZwfgrHOc3mvqYlEYSvVi").await.unwrap();
        let info = page.artist.unwrap();
        println!("artist: {} listeners, {} shelves, {} cities, {} links, {} concerts, about {} long, played {:?}",
            info.monthly_listeners, info.shelves.len(), info.cities.len(), info.links.len(), info.concerts.len(),
            info.about.len(), page.tracks.iter().take(3).map(|t| t.plays).collect::<Vec<_>>());
        let c = api.credits(&page.tracks[0].uri).await.unwrap();
        println!("credits: {} roles from {}", c.roles.len(), c.source);
        let lib = api.library(None).await.unwrap();
        for p in lib.playlists.iter().take(6) {
            let page = api.page(&p.uri).await.unwrap();
            // Removing takes the IDs the web player sees, which must be the ones read here.
            let web = api.gql("fetchPlaylistContents", "5c94045b048151be305a86df3e5c339309cbe07082e2f7975dbf14b055b06e6b",
                json!({"uri": p.uri, "offset": 0, "limit": 25, "includeEpisodeContentRatingsV2": false})).await.unwrap();
            let web: Vec<&str> = list(&web["data"]["playlistV2"]["content"]["items"]).filter_map(|i| i["uid"].as_str()).collect();
            let same = page.tracks.iter().filter(|t| web.contains(&t.uid.as_str())).count();
            println!("playlist: {} songs, editable {}, {same} of {} ids agree", page.tracks.len(), page.editable, web.len());
        }
    }

    fn report(key: &str, feed: Result<Feed>) {
        match feed {
            Ok(f) => println!("{key}: {} genres, {} friends, shelves {:?}", f.genres.len(), f.activity.len(),
                f.shelves.iter().map(|s| s.cards.len() + s.tracks.len()).collect::<Vec<_>>()),
            Err(e) => println!("{key}: FAILED {e:#}"),
        }
    }
}
