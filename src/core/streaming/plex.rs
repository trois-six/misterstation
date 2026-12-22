//! Plex: the audio playlists and music libraries of a Plex Media Server,
//! linked with a code entered on plex.tv/link.
//!
//! plex.tv is only needed to link the account and to find the server: its
//! addresses are kept, and the server is then asked directly, over HTTPS,
//! else over plain HTTP on the local network only (a `plex.direct` name
//! needs an internet DNS, and a certificate needs a clock). The token goes
//! in a header, to a server whose identity was checked first.
//!
//! MP3, FLAC and Ogg files are played as they are; the server converts the
//! others to MP3.

use std::time::{Duration, Instant};

use super::Service;
use super::account::{Account, Step};
use super::codec::is_http;
use super::net::{Client, Request, Result, StreamError, query};
use super::provider::{self, Playlist, Source, Track};
use crate::app::scrapers::rapid_json::{Document, Value};
use crate::core::http_req::HttpReq;

const TV: &str = "https://plex.tv";
/// How long a server may take to say who it is.
const PROBE: Duration = Duration::from_secs(3);
/// The most addresses kept and tried.
const MAX_SERVERS: usize = 8;
const SIZE: &str = "500";

fn with_headers(mut request: Request, client_id: &str, token: &str) -> Request {
    request = request
        .header("Accept", "application/json")
        .header("X-Plex-Product", "MiSTerStation")
        .header("X-Plex-Version", "1.0")
        .header("X-Plex-Client-Identifier", client_id)
        .header("X-Plex-Device-Name", "MiSTerStation")
        .header("X-Plex-Platform", "Linux");
    if !token.is_empty() {
        request = request.header("X-Plex-Token", token);
        request.secret = true;
    }
    request
}

/// Asks for a code, shows it, and waits for its approval.
pub fn pair(client: &Client, show: &mut dyn FnMut(Step)) -> Result<Step> {
    let mut account = Account::load(Service::Plex);
    let id = account.client_id();
    let ask = |r: Request, token: &str| client.json(&with_headers(r, &id, token));
    let bad = || StreamError::BadReply("no code".to_owned());

    let pin = ask(
        Request::get(format!("{TV}/api/v2/pins")).form("strong=false"),
        "",
    )?;
    let pin_id = provider::number(pin.root(), "id");
    let code = provider::text(pin.root(), "code");
    if pin_id == 0 || code.is_empty() {
        return Err(bad());
    }
    let expires = match provider::number(pin.root(), "expiresIn") {
        0 => 900,
        n => n.min(1800),
    };
    show(Step::Code {
        url: "https://plex.tv/link".to_owned(),
        code,
    });
    // (the monotonic clock: the other one may be set meanwhile)
    let start = Instant::now();
    let token = loop {
        client.wait(Duration::from_secs(2))?;
        match ask(Request::get(format!("{TV}/api/v2/pins/{pin_id}")), "") {
            Ok(answer) => {
                let token = provider::raw(answer.root(), "authToken");
                if !token.is_empty() {
                    break token;
                }
            }
            Err(e @ StreamError::Interrupted) => return Err(e),
            Err(_) => {}
        }
        if start.elapsed() > Duration::from_secs(expires) {
            return Err(StreamError::Unauthorized);
        }
    };

    let user = ask(Request::get(format!("{TV}/api/v2/user")), &token)?;
    let name = [
        provider::text(user.root(), "username"),
        provider::text(user.root(), "title"),
        "Plex".to_owned(),
    ]
    .into_iter()
    .find(|n| !n.is_empty())
    .unwrap_or_default();
    account.set("token", &token);
    account.set("name", &name);
    save_servers(&mut account, &find_servers(client, &id, &token)?);
    account
        .save(Service::Plex)
        .map_err(|_| StreamError::BadReply("the account cannot be saved".to_owned()))?;
    Ok(Step::Linked(name))
}

/// An address of a server.
#[derive(Clone, PartialEq, Eq)]
struct Server {
    url: String,
    token: String,
    /// Its `machineIdentifier`.
    id: String,
}

fn save_servers(account: &mut Account, servers: &[Server]) {
    for i in 0..MAX_SERVERS {
        let line = servers
            .get(i)
            .map(|s| format!("{} {} {}", s.id, s.token, s.url))
            .unwrap_or_default();
        account.set(&format!("server{i}"), &line);
    }
}

fn saved_servers(account: &Account) -> Vec<Server> {
    (0..MAX_SERVERS)
        .filter_map(|i| {
            let mut words = account.get(&format!("server{i}")).splitn(3, ' ');
            Some(Server {
                id: words.next()?.to_owned(),
                token: words.next()?.to_owned(),
                url: words.next()?.to_owned(),
            })
        })
        .collect()
}

/// The addresses of the account's servers, the best first.
fn find_servers(client: &Client, id: &str, token: &str) -> Result<Vec<Server>> {
    let found = client.json(&with_headers(
        Request::get(format!(
            "{TV}/api/v2/resources?includeHttps=1&includeRelay=1"
        )),
        id,
        token,
    ))?;
    Ok(parse_servers(found.root(), token))
}

/// The owned servers first; each by its local addresses, then the others,
/// Plex's relay last.
fn parse_servers(resources: &Value, token: &str) -> Vec<Server> {
    let word = |s: &str| !s.is_empty() && !s.contains(char::is_whitespace);
    let mut servers = Vec::new();
    for resource in provider::elements(resources) {
        if !provider::raw(resource, "provides").contains("server") {
            continue;
        }
        let id = provider::raw(resource, "clientIdentifier");
        let access = Some(provider::raw(resource, "accessToken"))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| token.to_owned());
        if !word(&id) || !word(&access) {
            continue;
        }
        let owned = provider::is_true(resource, "owned");
        for connection in provider::each(resource, "connections") {
            let local = provider::is_true(connection, "local");
            let relay = provider::is_true(connection, "relay");
            let mut add = |url: String, plain: bool| {
                if is_http(&url) && word(&url) {
                    let server = Server {
                        url: url.trim_end_matches('/').to_owned(),
                        token: access.clone(),
                        id: id.clone(),
                    };
                    servers.push(((!owned, relay, !local, plain), server));
                }
            };
            add(provider::raw(connection, "uri"), false);
            let address = provider::raw(connection, "address");
            let port = provider::number(connection, "port");
            if local && !address.is_empty() && port > 0 {
                add(format!("http://{address}:{port}"), true);
            }
        }
    }
    servers.sort_by_key(|(order, _)| *order);
    servers.dedup_by(|a, b| a.1 == b.1);
    servers.truncate(MAX_SERVERS);
    servers.into_iter().map(|(_, s)| s).collect()
}

/// The first server of the list that answers and is the one expected.
fn answering(client: &Client, id: &str, servers: &[Server]) -> Result<Option<Server>> {
    for server in servers {
        // without the token: the server is not known yet
        let probe = with_headers(Request::get(format!("{}/identity", server.url)), id, "");
        match client.json(&probe.within(PROBE)) {
            Ok(answer) => {
                let container = answer.root().get("MediaContainer");
                if provider::raw(container, "machineIdentifier") == server.id {
                    return Ok(Some(server.clone()));
                }
            }
            Err(e @ StreamError::Interrupted) => return Err(e),
            Err(_) => {}
        }
    }
    Ok(None)
}

/// The server, found among the addresses kept, else asked to plex.tv
/// again (it moved).
fn connect(client: &Client) -> Result<(String, Server)> {
    let mut account = Account::load(Service::Plex);
    if !account.linked() {
        return Err(StreamError::NotLinked);
    }
    let id = account.client_id();
    let saved = saved_servers(&account);
    let mut server = answering(client, &id, &saved)?;
    if server.is_none() {
        let servers = find_servers(client, &id, account.get("token"))?;
        if servers != saved {
            save_servers(&mut account, &servers);
            server = answering(client, &id, &servers)?;
        }
    }
    let server =
        server.ok_or_else(|| StreamError::Offline("no Plex Media Server answers".to_owned()))?;
    // the streams are asked to the same one
    let line = format!("{} {} {}", server.id, server.token, server.url);
    if account.get("server") != line {
        account.set("server", &line);
        account
            .save(Service::Plex)
            .map_err(|_| StreamError::BadReply("the account cannot be saved".to_owned()))?;
    }
    Ok((id, server))
}

fn api(client: &Client, id: &str, server: &Server, path: &str) -> Result<Document> {
    let url = format!("{}{path}", server.url);
    client.json(&with_headers(Request::get(url), id, &server.token))
}

pub fn playlists(client: &Client) -> Result<Vec<Playlist>> {
    let (id, server) = connect(client)?;
    let mut lists = Vec::new();
    let found = api(client, &id, &server, "/playlists?playlistType=audio")?;
    for playlist in provider::each(found.root().get("MediaContainer"), "Metadata") {
        let key = provider::raw(playlist, "ratingKey");
        let mut length = provider::count(playlist, "leafCount");
        if key.is_empty() {
            continue;
        }
        // the counts of smart playlists are cached: an empty one still has
        // one
        if provider::is_true(playlist, "smart") {
            let path = format!(
                "/playlists/{}/items?X-Plex-Container-Start=0&X-Plex-Container-Size=1",
                HttpReq::url_encode(&key)
            );
            let items = api(client, &id, &server, &path)?;
            if provider::number(items.root().get("MediaContainer"), "size") == 0 {
                length = 0;
            } else {
                length = length.max(1);
            }
        }
        if length > 0 {
            lists.push(Playlist {
                uri: format!("plex:playlist:{key}"),
                name: provider::text(playlist, "title"),
                length,
            });
        }
    }
    let sections = api(client, &id, &server, "/library/sections")?;
    for section in provider::each(sections.root().get("MediaContainer"), "Directory") {
        if provider::raw(section, "type") == "artist" {
            lists.push(Playlist::new(
                format!("plex:library:{}", provider::raw(section, "key")),
                format!("{} (shuffle)", provider::text(section, "title")),
            ));
        }
    }
    Ok(lists)
}

pub fn tracks(client: &Client, uri: &str) -> Result<Vec<Track>> {
    let (id, server) = connect(client)?;
    let encode = HttpReq::url_encode;
    let size = ["X-Plex-Container-Start=0&X-Plex-Container-Size=", SIZE].concat();
    let path = if let Some(key) = uri.strip_prefix("plex:library:") {
        format!(
            "/library/sections/{}/all?type=10&sort=random&{size}",
            encode(key)
        )
    } else if let Some(key) = uri.strip_prefix("plex:playlist:") {
        format!("/playlists/{}/items?{size}", encode(key))
    } else {
        return Err(StreamError::NothingToPlay);
    };
    let found = api(client, &id, &server, &path)?;
    let mut tracks: Vec<Track> = provider::each(found.root().get("MediaContainer"), "Metadata")
        .filter_map(parse_track)
        .collect();
    let n = tracks.len();
    provider::shuffle_head(&mut tracks, n);
    Ok(tracks)
}

fn parse_track(track: &Value) -> Option<Track> {
    let key = provider::raw(track, "ratingKey");
    let media = track.get("Media").at(0);
    let part = provider::raw(media.get("Part").at(0), "key");
    // (a path of the server, not another address)
    if key.is_empty() || !part.starts_with('/') || part.starts_with("//") {
        return None;
    }
    let container = provider::raw(media, "container");
    let codec = provider::raw(media, "audioCodec");
    let plays = matches!(
        (container.as_str(), codec.as_str()),
        ("mp3", "mp3") | ("flac", "flac") | ("ogg", "vorbis")
    );
    let path = if plays {
        part
    } else {
        let source = format!("/library/metadata/{key}");
        let session = format!("{:016x}", rand::random::<u64>());
        format!(
            "/music/:/transcode/universal/start.mp3?{}",
            query(&[
                ("path", source.as_str()),
                ("mediaIndex", "0"),
                ("partIndex", "0"),
                ("protocol", "http"),
                ("directPlay", "0"),
                ("directStream", "0"),
                ("audioChannelCount", "2"),
                ("musicBitrate", "192"),
                ("session", session.as_str()),
                (
                    "X-Plex-Client-Profile-Extra",
                    "add-transcode-target(type=musicProfile&context=streaming\
                     &protocol=http&container=mp3&audioCodec=mp3)",
                ),
            ])
        )
    };
    let artist = [
        provider::text(track, "originalTitle"),
        provider::text(track, "grandparentTitle"),
    ];
    Some(Track {
        id: key,
        title: provider::text(track, "title"),
        artist: artist
            .into_iter()
            .find(|a| !a.is_empty())
            .unwrap_or_default(),
        album: provider::text(track, "parentTitle"),
        // (the server's pictures need the token)
        cover: String::new(),
        duration_ms: provider::number(track, "duration"),
        live: false,
        source: Source::Server(path),
    })
}

/// The request for a track, from the server [`tracks`] found.
pub fn stream(path: &str) -> Result<Request> {
    let mut account = Account::load(Service::Plex);
    let id = account.client_id();
    let line = account.get("server").to_owned();
    let mut words = line.splitn(3, ' ').skip(1);
    let (Some(token), Some(url)) = (words.next(), words.next()) else {
        return Err(StreamError::NotLinked);
    };
    let mut request = with_headers(Request::get(format!("{url}{path}")), &id, token);
    request.headers.retain(|(name, _)| *name != "Accept");
    Ok(request)
}

#[cfg(test)]
mod tests;
