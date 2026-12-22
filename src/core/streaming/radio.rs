//! Internet radio: the stations of radio-browser.info by genre, country
//! and popularity, and the user's own (`stations.m3u`), which need no
//! directory: a station of the local network plays without the internet.

use std::collections::HashSet;

use super::codec::{HAS_AAC, is_http};
use super::net::{Client, Request, Result, StreamError, clean_text, query};
use super::provider::{self, Playlist, Source, Track};
use crate::app::scrapers::rapid_json::{Document, Value};
use crate::core::settings;

/// The directory's servers behind one name; they answer over HTTP too,
/// for a machine whose clock is not set.
const SERVER: &str = "all.api.radio-browser.info";
/// The user's stations, in the configuration folder.
const STATIONS_FILE: &str = "music-sources/stations.m3u";
/// The largest stations file read.
const MAX_STATIONS_FILE: u64 = 1024 * 1024;
/// How many of the best stations are played in another order each time.
const SHUFFLED: usize = 20;

/// The genres and the directory's tags they gather (Batocera's).
const GENRES: &[(&str, &[&str])] = &[
    (
        "Video game music",
        &[
            "video game music",
            "videogame",
            "video game",
            "videogames",
            "game music",
            "gaming",
        ],
    ),
    ("Chiptune", &["chiptune", "demoscene", "8bit", "8-bit"]),
    ("Synthwave", &["synthwave", "retrowave", "vaporwave"]),
    ("Lofi", &["lofi", "lo-fi"]),
    ("80s", &["80s"]),
    ("90s", &["90s"]),
    ("Rock", &["rock", "classic rock"]),
    ("Pop", &["pop", "top 40"]),
    ("Electronic", &["electronic", "dance"]),
    ("Ambient", &["ambient", "chillout"]),
    ("Jazz", &["jazz"]),
    ("Classical", &["classical"]),
];

/// Where the user's stations are read.
pub fn stations_file() -> String {
    format!(
        "{}/{STATIONS_FILE}",
        crate::core::paths::get().user_emulation_station
    )
}

/// The country of the interface's language (`fr_FR`).
fn country() -> Option<String> {
    let language = settings::get_string("Language");
    let country = language.split_once('_')?.1.get(..2)?.to_ascii_uppercase();
    country
        .bytes()
        .all(|c| c.is_ascii_uppercase())
        .then_some(country)
}

pub fn playlists() -> Vec<Playlist> {
    let mut lists = Vec::new();
    if std::fs::exists(stations_file()).unwrap_or(false) {
        lists.push(Playlist::new("radio:mine", "My stations"));
    }
    for (name, _) in GENRES {
        lists.push(Playlist::new(format!("radio:genre:{name}"), *name));
    }
    if let Some(country) = country() {
        lists.push(Playlist::new(
            format!("radio:country:{country}"),
            format!("Popular in {country}"),
        ));
    }
    lists.push(Playlist::new("radio:topvote", "Top voted"));
    lists.push(Playlist::new("radio:topclick", "Most listened"));
    lists
}

fn api(client: &Client, path: &str) -> Result<Document> {
    let scheme = if client.https_usable() {
        "https"
    } else {
        "http"
    };
    client.json(&Request::get(format!("{scheme}://{SERVER}{path}")))
}

fn search(client: &Client, key: &str, value: &str, exact: bool) -> Result<Document> {
    let mut pairs = vec![
        ("order", "votes"),
        ("reverse", "true"),
        ("hidebroken", "true"),
        ("limit", "100"),
        (key, value),
    ];
    if exact {
        pairs.push(("tagExact", "true"));
    }
    api(client, &format!("/json/stations/search?{}", query(&pairs)))
}

pub fn tracks(client: &Client, uri: &str) -> Result<Vec<Track>> {
    if uri == "radio:mine" {
        return my_stations();
    }
    let mut stations = Stations::default();
    if let Some(genre) = uri.strip_prefix("radio:genre:") {
        let tags = GENRES
            .iter()
            .find(|(name, _)| *name == genre)
            .ok_or(StreamError::NothingToPlay)?
            .1;
        // one after another (Batocera: a thread each); some may fail
        let mut result = Ok(());
        for tag in tags {
            match search(client, "tag", tag, true) {
                Ok(found) => stations.add(found.root()),
                Err(e @ StreamError::Interrupted) => return Err(e),
                Err(e) => {
                    result = Err(e);
                    break;
                }
            }
        }
        if stations.list.is_empty() {
            result?;
        }
    } else if let Some(country) = uri.strip_prefix("radio:country:") {
        stations.add(search(client, "countrycode", country, false)?.root());
    } else {
        let order = if uri == "radio:topclick" {
            "topclick"
        } else {
            "topvote"
        };
        stations.add(
            api(
                client,
                &format!("/json/stations/{order}/100?hidebroken=true"),
            )?
            .root(),
        );
    }
    Ok(stations.into_tracks(uri.starts_with("radio:genre:")))
}

/// The stations of the directory that can be played, each once.
#[derive(Default)]
struct Stations {
    seen: HashSet<String>,
    list: Vec<(u64, Track)>,
}

impl Stations {
    fn add(&mut self, found: &Value) {
        for station in provider::elements(found) {
            let codec = provider::raw(station, "codec").to_ascii_uppercase();
            let plays = match codec.as_str() {
                "AAC" | "AAC+" | "OPUS" => HAS_AAC,
                // the directory does not always know
                "MP3" | "OGG" | "FLAC" | "UNKNOWN" | "" => true,
                _ => false,
            };
            let mut url = provider::raw(station, "url_resolved");
            if url.is_empty() {
                url = provider::raw(station, "url");
            }
            let id = provider::raw(station, "stationuuid");
            if !plays
                || provider::number(station, "hls") != 0
                || !is_http(&url)
                || !self.seen.insert(id.clone())
            {
                continue;
            }
            let favicon = provider::raw(station, "favicon");
            self.list.push((
                provider::number(station, "votes"),
                Track {
                    id,
                    title: provider::text(station, "name"),
                    artist: String::new(),
                    album: String::new(),
                    cover: if is_http(&favicon) {
                        favicon
                    } else {
                        String::new()
                    },
                    duration_ms: 0,
                    live: true,
                    source: Source::Url(url),
                },
            ));
        }
    }

    /// The best voted first, in a different order each time.
    fn into_tracks(mut self, by_votes: bool) -> Vec<Track> {
        if by_votes {
            self.list
                .sort_by_key(|(votes, _)| std::cmp::Reverse(*votes));
            self.list.truncate(100);
        }
        let mut tracks: Vec<Track> = self.list.into_iter().map(|(_, t)| t).collect();
        provider::shuffle_head(&mut tracks, SHUFFLED);
        tracks
    }
}

fn my_stations() -> Result<Vec<Track>> {
    use std::io::Read;

    let mut text = Vec::new();
    std::fs::File::open(stations_file())
        .and_then(|f| f.take(MAX_STATIONS_FILE).read_to_end(&mut text))
        .map_err(|_| StreamError::NothingToPlay)?;
    Ok(parse_stations(&String::from_utf8_lossy(&text)))
}

/// An extended M3U: `#EXTINF:-1 tvg-logo="https://...",Station name` then
/// the address of the stream; the first line is optional.
fn parse_stations(text: &str) -> Vec<Track> {
    let (mut stations, mut name, mut cover) = (Vec::new(), String::new(), String::new());
    for line in text.trim_start_matches('\u{FEFF}').lines().map(str::trim) {
        if let Some(info) = line.strip_prefix("#EXTINF") {
            // the name follows the first comma outside the quotes
            let mut quoted = false;
            let comma = info.find(|c| {
                if c == '"' {
                    quoted = !quoted;
                }
                c == ',' && !quoted
            });
            name = comma.map_or_else(String::new, |i| clean_text(&info[i + 1..]));
            cover = info
                .split_once("tvg-logo=\"")
                .and_then(|(_, rest)| rest.split_once('"'))
                .map(|(logo, _)| logo.to_owned())
                .filter(|logo| is_http(logo))
                .unwrap_or_default();
        } else if is_http(line) {
            let title = std::mem::take(&mut name);
            stations.push(Track {
                id: line.to_owned(),
                title: if title.is_empty() {
                    clean_text(&crate::core::utils::redact::url(line))
                } else {
                    title
                },
                artist: String::new(),
                album: String::new(),
                cover: std::mem::take(&mut cover),
                duration_ms: 0,
                live: true,
                source: Source::Url(line.to_owned()),
            });
        }
    }
    stations
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stations_file() {
        let stations = parse_stations(
            "\u{FEFF}#EXTM3U\r\n#EXTINF:-1 tvg-logo=\"http://h/a,b.png\",Radio, one\r\n\
             http://radio.lan/live\r\n\r\n# a comment\nhttps://b/2\n\
             file:///etc/passwd\n#EXTINF:-1\nhttp://c/3\n",
        );
        let short: Vec<_> = stations
            .iter()
            .map(|s| (s.title.as_str(), s.id.as_str(), s.cover.as_str()))
            .collect();
        assert_eq!(
            short,
            [
                ("Radio, one", "http://radio.lan/live", "http://h/a,b.png"),
                ("https://b/2", "https://b/2", ""),
                ("http://c/3", "http://c/3", ""),
            ]
        );
        assert!(stations.iter().all(|s| s.live));
    }

    #[test]
    fn stations_that_cannot_play_are_left_out() {
        let found = Document::parse(
            br#"[{"stationuuid":"1","name":" A\n","url":"http://a","codec":"MP3","hls":0,"votes":1},
                {"stationuuid":"1","name":"again","url":"http://a","codec":"MP3","hls":0},
                {"stationuuid":"2","name":"hls","url":"http://b","codec":"AAC","hls":1},
                {"stationuuid":"3","name":"video","url":"http://c","codec":"AAC,H.264","hls":0},
                {"stationuuid":"4","name":"file","url":"file:///x","codec":"MP3","hls":0},
                {"stationuuid":"5","name":"B","url":"http://e","url_resolved":"http://e/2","codec":"MP3","votes":9},
                {"stationuuid":"6","name":"aac","url":"http://f","codec":"AAC+","votes":0}, 7, null]"#,
        );
        let mut stations = Stations::default();
        stations.add(found.root());
        let mut names: Vec<_> = stations
            .into_tracks(true)
            .into_iter()
            .map(|t| (t.title, t.source))
            .collect();
        names.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(names[0], ("A".into(), Source::Url("http://a".into())));
        assert_eq!(names[1], ("B".into(), Source::Url("http://e/2".into())));
        assert_eq!(names.len(), if HAS_AAC { 3 } else { 2 });
    }
}
