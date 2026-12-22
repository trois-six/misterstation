//! Audius (audius.co): free music, no account. Trending tracks by period
//! and genre, chiptunes, and the trending playlists, streamed as MP3.

use std::collections::HashSet;

use super::net::{Client, Request, Result, StreamError, query};
use super::provider::{self, Playlist, Source, Track};
use crate::app::scrapers::rapid_json::{Document, Value};
use crate::core::http_req::HttpReq;

const API: &str = "https://api.audius.co/v1";
/// Audius asks every program for a name.
const APP_NAME: &str = "MiSTerStation";

const PERIODS: &[(&str, &str)] = &[
    ("week", "this week"),
    ("month", "this month"),
    ("year", "this year"),
    ("allTime", "all time"),
];

/// The genres the uploads are filed under.
const GENRES: &[&str] = &[
    "Electronic",
    "Rock",
    "Metal",
    "Alternative",
    "Hip-Hop/Rap",
    "Experimental",
    "Punk",
    "Folk",
    "Pop",
    "Ambient",
    "Soundtrack",
    "World",
    "Jazz",
    "Acoustic",
    "Funk",
    "R&B/Soul",
    "Devotional",
    "Classical",
    "Reggae",
    "Country",
    "Blues",
    "Latin",
    "Lo-Fi",
    "Hyperpop",
    "Dancehall",
    "Techno",
    "Trap",
    "House",
    "Tech House",
    "Deep House",
    "Disco",
    "Electro",
    "Jungle",
    "Progressive House",
    "Hardstyle",
    "Glitch Hop",
    "Trance",
    "Future Bass",
    "Future House",
    "Tropical House",
    "Downtempo",
    "Drum & Bass",
    "Dubstep",
    "Jersey Club",
    "Vaporwave",
    "Moombahton",
    "Kids",
];

/// Chiptune is not an Audius genre: the uploaders say it in their titles
/// and tags.
const CHIPTUNE: &[&str] = &["chiptune", "8bit", "lsdj"];
const TRENDING_PLAYLISTS: &str = "10";

fn api(client: &Client, path: &str, pairs: &[(&str, &str)]) -> Result<Document> {
    let mut pairs = pairs.to_vec();
    pairs.push(("app_name", APP_NAME));
    client.json(&Request::get(format!("{API}{path}?{}", query(&pairs))))
}

/// The lists that need no request.
pub fn fixed_playlists() -> Vec<Playlist> {
    let mut lists: Vec<Playlist> = PERIODS
        .iter()
        .map(|(p, name)| Playlist::new(format!("audius:trending:{p}"), format!("Trending {name}")))
        .collect();
    lists.push(Playlist::new("audius:underground", "Underground trending"));
    lists.push(Playlist::new("audius:chiptune", "Chiptune"));
    lists.extend(
        GENRES
            .iter()
            .map(|g| Playlist::new(format!("audius:genre:{g}"), *g)),
    );
    lists
}

pub fn playlists(client: &Client) -> Vec<Playlist> {
    let mut lists = fixed_playlists();
    match api(
        client,
        "/playlists/trending",
        &[("limit", TRENDING_PLAYLISTS)],
    ) {
        Ok(found) => {
            for playlist in provider::each(found.root(), "data") {
                let length = provider::count(playlist, "track_count");
                let id = provider::raw(playlist, "id");
                if length > 0 && !id.is_empty() {
                    lists.push(Playlist {
                        uri: format!("audius:playlist:{id}"),
                        name: provider::text(playlist, "playlist_name"),
                        length,
                    });
                }
            }
        }
        Err(e) => log::warn!("Audius: no trending playlists: {e}"),
    }
    lists
}

pub fn tracks(client: &Client, uri: &str) -> Result<Vec<Track>> {
    let mut tracks = Vec::new();
    let mut seen = HashSet::new();
    let mut add = |found: &Document, keep: fn(&Value) -> bool| {
        for track in provider::each(found.root(), "data").filter(|t| keep(t)) {
            if let Some(t) = parse_track(track)
                && seen.insert(t.id.clone())
            {
                tracks.push(t);
            }
        }
    };
    let all = |_: &Value| true;
    let limit = ("limit", "100");
    if let Some(period) = uri.strip_prefix("audius:trending:") {
        add(
            &api(client, "/tracks/trending", &[("time", period), limit])?,
            all,
        );
    } else if uri == "audius:underground" {
        add(&api(client, "/tracks/trending/underground", &[limit])?, all);
    } else if let Some(genre) = uri.strip_prefix("audius:genre:") {
        let pairs = [("genre", genre), ("time", "month"), limit];
        add(&api(client, "/tracks/trending", &pairs)?, all);
    } else if uri == "audius:chiptune" {
        for words in CHIPTUNE {
            let pairs = [("query", *words), ("sort_method", "popular"), limit];
            add(&api(client, "/tracks/search", &pairs)?, is_chiptune);
        }
    } else if let Some(id) = uri.strip_prefix("audius:playlist:") {
        let path = format!("/playlists/{}/tracks", HttpReq::url_encode(id));
        add(&api(client, &path, &[])?, all);
    } else {
        return Err(StreamError::NothingToPlay);
    }
    let n = tracks.len();
    provider::shuffle_head(&mut tracks, n);
    Ok(tracks)
}

/// The search is fuzzy: only the tracks that say they are chiptunes.
fn is_chiptune(track: &Value) -> bool {
    ["title", "tags", "genre", "description"].iter().any(|key| {
        let text = provider::raw(track, key).to_lowercase();
        ["chiptune", "chip tune", "lsdj", "famitracker", "gameboy", "game boy"]
            .iter()
            .any(|word| text.contains(word))
            // "8bit", "8-bit", "8 bit"
            || text.match_indices('8').any(|(i, _)| {
                let rest = &text[i + 1..];
                let mut after = rest.chars();
                rest.starts_with("bit") || (after.next().is_some() && after.as_str().starts_with("bit"))
            })
    })
}

fn parse_track(track: &Value) -> Option<Track> {
    let id = provider::raw(track, "id");
    // paid, follow or token gated tracks only play for the users allowed to
    if id.is_empty()
        || *track.get("is_streamable") == Value::False
        || provider::is_true(track, "is_stream_gated")
    {
        return None;
    }
    let url = format!(
        "{API}/tracks/{}/stream?app_name={APP_NAME}",
        HttpReq::url_encode(&id)
    );
    Some(Track {
        title: provider::text(track, "title"),
        artist: provider::text(track.get("user"), "name"),
        album: String::new(),
        cover: provider::raw(track.get("artwork"), "480x480"),
        duration_ms: provider::number(track, "duration") * 1000,
        live: false,
        source: Source::Url(url),
        id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_that_play() {
        let found = Document::parse(
            br#"{"data":[{"id":"a b","title":"T","user":{"name":"U"},"duration":61,
                 "artwork":{"480x480":"https://c/1.jpg"},"tags":"8-bit"},
                {"id":"g","title":"gated","is_stream_gated":true},
                {"id":"n","title":"no","is_streamable":false},
                {"title":"no id"}]}"#,
        );
        let tracks: Vec<_> = provider::each(found.root(), "data")
            .filter_map(parse_track)
            .collect();
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].name(), "T - U");
        assert_eq!(tracks[0].duration_ms, 61_000);
        assert_eq!(tracks[0].cover, "https://c/1.jpg");
        assert_eq!(
            tracks[0].source,
            Source::Url(format!("{API}/tracks/a%20b/stream?app_name={APP_NAME}"))
        );
        assert!(is_chiptune(found.root().get("data").at(0)));
        assert!(!is_chiptune(found.root().get("data").at(1)));
        // no artwork, no user: null members
        assert!(parse_track(Document::parse(br#"{"id":"z","artwork":null}"#).root()).is_some());
    }
}
