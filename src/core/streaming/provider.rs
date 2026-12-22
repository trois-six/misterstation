//! What a network music source gives the player: its playlists, their
//! tracks, and the request that streams one. One file per service
//! ([`radio`], [`audius`], [`plex`], [`jellyfin`]), re-implemented from
//! the behavior of Batocera's `batocera-musicd`.
//!
//! Every function here talks to the network: only the music thread and
//! the menus' background calls use them.

use super::net::{Client, Request, Result, StreamError};
use super::{Service, audius, jellyfin, plex, radio};
use crate::app::scrapers::rapid_json::Value;

/// The most tracks of a playlist kept.
pub const MAX_TRACKS: usize = 500;
/// The most playlists listed.
pub const MAX_PLAYLISTS: usize = 500;

/// A playlist, a library or a list of stations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playlist {
    /// `radio:genre:Jazz`, `plex:playlist:123`... (the value of the
    /// `audio.<service>.playlist` setting, Batocera's).
    pub uri: String,
    pub name: String,
    /// How many tracks it has, when the service says.
    pub length: usize,
}

impl Playlist {
    pub fn new(uri: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            uri: uri.into(),
            name: name.into(),
            length: 0,
        }
    }
}

/// How a track is streamed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// A public address.
    Url(String),
    /// A path of the account's server; the token is added when it is
    /// asked for.
    Server(String),
}

/// A track, or a radio station.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// A public address (never one with a token).
    pub cover: String,
    pub duration_ms: u64,
    /// A radio: no length, its titles come with the stream.
    pub live: bool,
    pub source: Source,
}

impl Track {
    /// The name shown: `title - artist`, as Batocera's.
    pub fn name(&self) -> String {
        if self.artist.is_empty() {
            self.title.clone()
        } else {
            format!("{} - {}", self.title, self.artist)
        }
    }
}

/// A string member shown to the user.
pub fn text(value: &Value, name: &str) -> String {
    value
        .string_member(name)
        .map(|s| super::net::clean_text(&s))
        .unwrap_or_default()
}

/// A string member as it is (an id, an address).
pub fn raw(value: &Value, name: &str) -> String {
    value.string_member(name).unwrap_or_default()
}

/// A member that is a number, or a number in a string; 0 when absent or
/// negative.
pub fn number(value: &Value, name: &str) -> u64 {
    let member = value.get(name);
    match member {
        Value::Int(n) => u64::try_from(*n).unwrap_or(0),
        Value::Number(n) => format!("{n:.0}").parse().unwrap_or(0),
        Value::String(_) => member.get_string().parse().unwrap_or(0),
        _ => 0,
    }
}

/// [`number`], for a count.
pub fn count(value: &Value, name: &str) -> usize {
    usize::try_from(number(value, name)).unwrap_or(usize::MAX)
}

/// The elements of an array member.
pub fn each<'a>(value: &'a Value, name: &str) -> impl Iterator<Item = &'a Value> {
    elements(value.get(name))
}

/// The elements of an array.
pub fn elements(value: &Value) -> impl Iterator<Item = &Value> {
    let len = if value.is_array() { value.size() } else { 0 };
    (0..len).map(|i| value.at(i))
}

/// Whether the member `name` is `true`.
pub fn is_true(value: &Value, name: &str) -> bool {
    *value.get(name) == Value::True
}

/// Shuffles the first `n` elements.
pub fn shuffle_head<T>(items: &mut [T], n: usize) {
    let n = n.min(items.len());
    for i in (1..n).rev() {
        items.swap(i, rand::random_range(0..=i));
    }
}

/// The playlists of `service`.
pub fn playlists(service: Service, client: &Client) -> Result<Vec<Playlist>> {
    let mut lists = match service {
        Service::Radio => Ok(radio::playlists()),
        Service::Plex => plex::playlists(client),
        Service::Jellyfin => jellyfin::playlists(client),
        Service::Audius => Ok(audius::playlists(client)),
    }?;
    lists.truncate(MAX_PLAYLISTS);
    Ok(lists)
}

/// The tracks of a playlist, in the order they play.
pub fn tracks(service: Service, client: &Client, uri: &str) -> Result<Vec<Track>> {
    let mut tracks = match service {
        Service::Radio => radio::tracks(client, uri),
        Service::Plex => plex::tracks(client, uri),
        Service::Jellyfin => jellyfin::tracks(client, uri),
        Service::Audius => audius::tracks(client, uri),
    }?;
    tracks.truncate(MAX_TRACKS);
    if tracks.is_empty() {
        return Err(StreamError::NothingToPlay);
    }
    Ok(tracks)
}

/// The request that streams `track`.
pub fn stream(service: Service, track: &Track) -> Result<Request> {
    match (&track.source, service) {
        (Source::Url(url), _) => Ok(Request::get(url.clone())),
        (Source::Server(path), Service::Plex) => plex::stream(path),
        (Source::Server(path), Service::Jellyfin) => jellyfin::stream(path),
        (Source::Server(_), _) => Err(StreamError::NotLinked),
    }
}
