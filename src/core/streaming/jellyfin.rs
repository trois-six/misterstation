//! Jellyfin: the audio playlists and music libraries of a Jellyfin
//! server, found on the local network or typed, linked with Quick Connect
//! (a code approved from a Jellyfin app) or a user name and password.
//!
//! Nothing but the server is needed: no internet. A server with its own
//! certificate, or a machine without a clock, needs `insecure` (the
//! service's ACCEPT ANY CERTIFICATE).
//!
//! MP3, FLAC and Ogg files are played as they are; the server converts the
//! others to MP3.

use std::net::UdpSocket;
use std::time::{Duration, Instant};

use super::Service;
use super::account::{Account, Details, Step};
use super::net::{Client, Request, Result, StreamError, query};
use super::provider::{self, Playlist, Source, Track};
use crate::app::scrapers::rapid_json::{Document, Value};
use crate::app::services::json::string as json_string;
use crate::core::http_req::HttpReq;
use crate::core::locale::n_;

const DISCOVERY_PORT: u16 = 7359;
const DISCOVERY: Duration = Duration::from_secs(3);
/// A Quick Connect code lasts 10 minutes.
const CODE_LASTS: Duration = Duration::from_secs(590);
const LIMIT: &str = "500";

/// `http://host:8096` from what the user typed: `host`, `host:8096`,
/// `https://host/jellyfin/web`...
fn normalize(address: &str) -> String {
    let address = address.trim().trim_end_matches('/');
    let address = address.strip_suffix("/web").unwrap_or(address);
    if address.is_empty() || address.contains("://") {
        return address.to_owned();
    }
    let (host, path) = address
        .find('/')
        .map_or((address, ""), |i| address.split_at(i));
    let has_port = host.rsplit(']').next().is_some_and(|h| h.contains(':'));
    let port = if has_port { "" } else { ":8096" };
    format!("http://{host}{port}{path}")
}

/// The first server answering a broadcast on the local network.
fn discover() -> Option<String> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.set_broadcast(true).ok()?;
    socket
        .send_to(
            b"who is JellyfinServer?",
            ("255.255.255.255", DISCOVERY_PORT),
        )
        .ok()?;
    let start = Instant::now();
    let mut answer = [0; 4096];
    while let Some(left) = DISCOVERY
        .checked_sub(start.elapsed())
        .filter(|d| !d.is_zero())
    {
        socket.set_read_timeout(Some(left)).ok()?;
        let (n, _) = socket.recv_from(&mut answer).ok()?;
        let document = Document::parse(&answer[..n]);
        let address = provider::raw(document.root(), "Address");
        if super::codec::is_http(&address) {
            return Some(normalize(&address));
        }
    }
    None
}

struct Api<'a> {
    client: &'a Client,
    account: Account,
}

impl Api<'_> {
    fn request(&self, path: &str) -> Request {
        let account = &self.account;
        let mut request = Request::get(format!("{}{path}", account.get("server")));
        let mut authorization = format!(
            "MediaBrowser Client=\"MiSTerStation\", Device=\"MiSTerStation\", \
             DeviceId=\"{}\", Version=\"1.0\"",
            account.get("client_id")
        );
        if account.linked() {
            authorization.push_str(", Token=\"");
            authorization.push_str(&HttpReq::url_encode(account.get("token")));
            authorization.push('"');
            request.secret = true;
        }
        request.insecure = account.get("insecure") == "1";
        request.header("Authorization", authorization)
    }

    fn get(&self, path: &str) -> Result<Document> {
        self.client
            .json(&self.request(path).header("Accept", "application/json"))
    }

    fn post(&self, path: &str, body: String) -> Result<Document> {
        let mut request = self.request(path).json(body);
        // a password or a pairing secret
        request.secret = true;
        self.client.json(&request)
    }

    /// Keeps the token of a sign-in.
    fn signed_in(&mut self, answer: &Value) -> Result<Step> {
        let token = provider::raw(answer, "AccessToken");
        let user = answer.get("User");
        let id = provider::raw(user, "Id");
        if token.is_empty() || id.is_empty() {
            return Err(StreamError::BadReply("no token".to_owned()));
        }
        let name = provider::text(user, "Name");
        self.account.set("token", &token);
        self.account.set("user", &id);
        self.account.set("name", &name);
        self.save()?;
        Ok(Step::Linked(if name.is_empty() {
            "Jellyfin".to_owned()
        } else {
            name
        }))
    }

    fn save(&self) -> Result<()> {
        self.account
            .save(Service::Jellyfin)
            .map_err(|_| StreamError::BadReply("the account cannot be saved".to_owned()))
    }
}

/// Finds the server, then links with Quick Connect, or the name and
/// password given.
pub fn pair(client: &Client, details: &Details, show: &mut dyn FnMut(Step)) -> Result<Step> {
    let mut account = Account::load(Service::Jellyfin);
    account.client_id();
    // a new token is asked for
    account.set("token", "");
    let typed = normalize(&details.server);
    if !typed.is_empty() {
        account.set("server", &typed);
    } else if account.get("server").is_empty() {
        let Some(found) = discover() else {
            return Ok(Step::Server(
                n_("NO JELLYFIN SERVER FOUND ON THE NETWORK").to_owned(),
            ));
        };
        account.set("server", &found);
    }
    let mut api = Api { client, account };
    if let Err(e) = api.get("/System/Info/Public") {
        return match e {
            StreamError::Interrupted | StreamError::Certificate | StreamError::Clock => Err(e),
            e => {
                log::warn!("Jellyfin: {e}");
                Ok(Step::Server(n_("THE SERVER DID NOT ANSWER").to_owned()))
            }
        };
    }
    api.save()?;

    if !details.username.is_empty() {
        let body = format!(
            "{{\"Username\":{},\"Pw\":{}}}",
            json_string(&details.username),
            json_string(&details.password)
        );
        return match api.post("/Users/AuthenticateByName", body) {
            Ok(answer) => api.signed_in(answer.root()),
            Err(StreamError::Unauthorized) => {
                Ok(Step::Login(n_("WRONG USER NAME OR PASSWORD").to_owned()))
            }
            Err(e) => Err(e),
        };
    }

    let enabled = match api.get("/QuickConnect/Enabled") {
        Ok(answer) => *answer.root() == Value::True,
        Err(e @ StreamError::Interrupted) => return Err(e),
        Err(_) => false,
    };
    if !enabled {
        return Ok(Step::Login(
            n_("QUICK CONNECT IS OFF ON THIS SERVER").to_owned(),
        ));
    }
    let state = match api.post("/QuickConnect/Initiate", "{}".to_owned()) {
        // a GET before Jellyfin 10.9
        Err(StreamError::Http(404 | 405)) => api.get("/QuickConnect/Initiate"),
        answer => answer,
    }?;
    let secret = provider::raw(state.root(), "Secret");
    let code = provider::text(state.root(), "Code");
    if secret.is_empty() || code.is_empty() {
        return Err(StreamError::BadReply("no code".to_owned()));
    }
    show(Step::Code {
        url: format!("{}/web/#/quickconnect", api.account.get("server")),
        code,
    });
    let start = Instant::now();
    let connect = format!("/QuickConnect/Connect?{}", query(&[("Secret", &secret)]));
    while start.elapsed() < CODE_LASTS {
        client.wait(Duration::from_secs(2))?;
        match api.get(&connect) {
            Ok(state) if provider::is_true(state.root(), "Authenticated") => {
                let body = format!("{{\"Secret\":{}}}", json_string(&secret));
                let answer = api.post("/Users/AuthenticateWithQuickConnect", body)?;
                return api.signed_in(answer.root());
            }
            Err(e @ StreamError::Interrupted) => return Err(e),
            // the code is no longer known
            Err(StreamError::Http(404)) => break,
            _ => {}
        }
    }
    Err(StreamError::Unauthorized)
}

fn linked(client: &Client) -> Result<Api<'_>> {
    let account = Account::load(Service::Jellyfin);
    if !account.linked() || account.get("server").is_empty() {
        return Err(StreamError::NotLinked);
    }
    Ok(Api { client, account })
}

pub fn playlists(client: &Client) -> Result<Vec<Playlist>> {
    let api = linked(client)?;
    let user = api.account.get("user");
    let mut lists = Vec::new();
    let found = api.get(&format!(
        "/Items?{}",
        query(&[
            ("userId", user),
            ("IncludeItemTypes", "Playlist"),
            ("Recursive", "true"),
            ("SortBy", "SortName"),
            ("Fields", "ChildCount"),
            ("Limit", LIMIT),
        ])
    ))?;
    for playlist in provider::each(found.root(), "Items") {
        let length = provider::count(playlist, "ChildCount");
        if provider::raw(playlist, "MediaType") == "Audio" && length > 0 {
            lists.push(Playlist {
                uri: format!("jellyfin:playlist:{}", provider::raw(playlist, "Id")),
                name: provider::text(playlist, "Name"),
                length,
            });
        }
    }
    let views = api.get(&format!("/UserViews?{}", query(&[("userId", user)])))?;
    for view in provider::each(views.root(), "Items") {
        if provider::raw(view, "CollectionType") == "music" {
            lists.push(Playlist::new(
                format!("jellyfin:library:{}", provider::raw(view, "Id")),
                format!("{} (shuffle)", provider::text(view, "Name")),
            ));
        }
    }
    Ok(lists)
}

pub fn tracks(client: &Client, uri: &str) -> Result<Vec<Track>> {
    let api = linked(client)?;
    let mut pairs = vec![
        ("userId", api.account.get("user")),
        ("Fields", "MediaSources"),
        ("EnableUserData", "false"),
        ("Limit", LIMIT),
    ];
    let path = if let Some(id) = uri.strip_prefix("jellyfin:library:") {
        pairs.extend([
            ("ParentId", id),
            ("IncludeItemTypes", "Audio"),
            ("Recursive", "true"),
            ("SortBy", "Random"),
        ]);
        format!("/Items?{}", query(&pairs))
    } else if let Some(id) = uri.strip_prefix("jellyfin:playlist:") {
        let id = HttpReq::url_encode(id);
        format!("/Playlists/{id}/Items?{}", query(&pairs))
    } else {
        return Err(StreamError::NothingToPlay);
    };
    let found = api.get(&path)?;
    let mut tracks: Vec<Track> = provider::each(found.root(), "Items")
        .filter_map(parse_track)
        .collect();
    let n = tracks.len();
    provider::shuffle_head(&mut tracks, n);
    Ok(tracks)
}

fn parse_track(track: &Value) -> Option<Track> {
    let id = provider::raw(track, "Id");
    if id.is_empty() || provider::raw(track, "Type") != "Audio" {
        return None;
    }
    let source = track.get("MediaSources").at(0);
    let container = provider::raw(source, "Container");
    let codec = provider::each(source, "MediaStreams")
        .find(|s| provider::raw(s, "Type") == "Audio")
        .map(|s| provider::raw(s, "Codec"))
        .unwrap_or_default();
    let plays = matches!(
        (container.as_str(), codec.as_str()),
        ("mp3", "mp3" | "") | ("flac", "flac" | "") | ("ogg", "vorbis")
    );
    let item = HttpReq::url_encode(&id);
    let path = if plays {
        format!("/Audio/{item}/stream?static=true")
    } else {
        format!(
            "/Audio/{item}/universal?{}",
            query(&[
                ("Container", "mp3"),
                ("AudioCodec", "mp3"),
                ("TranscodingContainer", "mp3"),
                ("TranscodingProtocol", "http"),
                ("MaxStreamingBitrate", "192000"),
                ("MaxAudioChannels", "2"),
                ("EnableRedirection", "false"),
            ])
        )
    };
    let artists = track.get("Artists");
    let artist = if artists.size() > 0 {
        provider::elements(artists)
            .map(|a| super::net::clean_text(&a.get_string()))
            .collect::<Vec<_>>()
            .join(", ")
    } else {
        provider::text(track, "AlbumArtist")
    };
    Some(Track {
        id,
        title: provider::text(track, "Name"),
        artist,
        album: provider::text(track, "Album"),
        // (the server's pictures need the token)
        cover: String::new(),
        // 100 ns ticks
        duration_ms: provider::number(track, "RunTimeTicks") / 10_000,
        live: false,
        source: Source::Server(path),
    })
}

/// The request for a track.
pub fn stream(path: &str) -> Result<Request> {
    let client = Client::new();
    let api = linked(&client)?;
    Ok(api.request(path))
}

#[cfg(test)]
mod tests;
