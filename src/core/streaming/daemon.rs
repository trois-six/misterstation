//! Batocera's own music services (`batocera-musicd`, one per source, on
//! local ports), used on a Batocera installation that has them, as its
//! EmulationStation does (`RestMusicService`): the daemon finds, streams
//! and plays the music; this only drives it.
//!
//! One thread while a service is selected: it asks the daemon for its
//! status every second (every five while it does not answer) and runs the
//! commands in between, and posts to the UI thread what changed. None
//! while a game runs, unless the music goes on during it.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use log::warn;

use super::Service;
use super::account::{Details, Step};
use super::net::{Client, Request, Result, StreamError, clean_text};
use super::provider::{self, Playlist};
use crate::app::scrapers::rapid_json::{Document, Value};
use crate::app::services::json;
use crate::core::installation;
use crate::core::window::UiThread;

/// Where Batocera's services are, the user's first.
const SCRIPT_DIRS: &[&str] = &["/userdata/system/services", "/usr/share/batocera/services"];
/// How long a local answer may take.
const TIMEOUT: Duration = Duration::from_secs(5);
const POLL: Duration = Duration::from_secs(1);
const POLL_DOWN: Duration = Duration::from_secs(5);
/// How long the daemon may take to answer, with an account, before the
/// local music plays (`STREAM_WAIT_MS`).
const LATE: Duration = Duration::from_secs(30);
/// How long a code may take to come.
const PAIRING_WAIT: Duration = Duration::from_mins(1);

fn port(service: Service) -> u16 {
    match service {
        Service::Radio => 3679,
        Service::Plex => 3680,
        Service::Jellyfin => 3681,
        Service::Audius => 3682,
    }
}

/// The script of `service`, on a Batocera installation that has it.
fn script(service: Service) -> Option<String> {
    if !installation::is_batocera() {
        return None;
    }
    SCRIPT_DIRS
        .iter()
        .map(|dir| format!("{dir}/{}", service.id()))
        .find(|path| std::path::Path::new(path).is_file())
}

pub fn installed(service: Service) -> bool {
    #[cfg(test)]
    if tests::fake_port(service).is_some() {
        return true;
    }
    script(service).is_some()
}

fn run(program: &str, args: &[&str]) {
    #[cfg(test)]
    if tests::note_command(program, args) {
        return;
    }
    let status = std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    if !status.is_ok_and(|s| s.success()) {
        warn!("{program} {} failed", args.join(" "));
    }
}

/// Starts the service, now and at every boot.
pub fn activate(service: Service) {
    run("batocera-services", &["enable", service.id()]);
    run("batocera-services", &["start", service.id()]);
}

/// Stops the service for good (on a thread of its own: the UI thread does
/// not wait).
pub fn deactivate(service: Service) {
    in_background(move || {
        run("batocera-services", &["stop", service.id()]);
        run("batocera-services", &["disable", service.id()]);
    });
}

/// Forgets the account.
pub fn unlink(service: Service) {
    if let Some(script) = script(service) {
        run(&script, &["unlink"]);
    }
}

fn in_background(work: impl FnOnce() + Send + 'static) {
    let spawned = std::thread::Builder::new()
        .name("music-service".to_owned())
        .stack_size(128 * 1024)
        .spawn(work);
    if let Err(e) = spawned {
        warn!("Music service: {e}");
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Play {
    #[default]
    Stopped,
    Playing,
    Paused,
}

/// Why the daemon cannot play.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    Unplayable,
    Offline,
}

/// What the daemon says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    /// It answers.
    pub reachable: bool,
    /// The linked account; empty: none yet.
    pub account: String,
    pub track_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub cover: String,
    pub context: String,
    pub play: Play,
    pub trouble: Option<Trouble>,
    pub live: bool,
    pub duration_ms: u64,
    /// Nothing can play since [`LATE`].
    pub late: bool,
}

impl Status {
    pub fn linked(&self) -> bool {
        self.reachable && !self.account.is_empty()
    }

    pub fn playing(&self) -> bool {
        self.play == Play::Playing
    }

    pub fn paused(&self) -> bool {
        self.play == Play::Paused
    }

    pub fn info(&self, service: Service, position_ms: u64) -> super::Info {
        super::Info {
            service: Some(service),
            context: self.context.clone(),
            title: self.title.clone(),
            artist: self.artist.clone(),
            album: self.album.clone(),
            cover: self.cover.clone(),
            live: self.live,
            playing: self.playing(),
            paused: self.paused(),
            position_ms,
            duration_ms: self.duration_ms,
        }
    }

    /// The name shown.
    pub fn name(&self) -> String {
        if self.artist.is_empty() {
            self.title.clone()
        } else {
            format!("{} - {}", self.title, self.artist)
        }
    }
}

fn artists(track: &Value) -> String {
    provider::each(track, "artist_names")
        .map(|a| clean_text(&a.get_string()))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The status and the position of the track.
fn parse_status(answer: &Value) -> (Status, u64) {
    let mut status = Status {
        reachable: true,
        ..Status::default()
    };
    // no content: it runs, no account is linked
    if !answer.is_object() {
        return (status, 0);
    }
    status.account = provider::text(answer, "username");
    let track = answer.get("track");
    status.track_id = provider::raw(track, "uri");
    status.title = provider::text(track, "name");
    status.artist = artists(track);
    status.album = provider::text(track, "album_name");
    status.cover = provider::raw(track, "album_cover_url");
    status.duration_ms = provider::number(track, "duration");
    status.play = if provider::is_true(answer, "paused") {
        Play::Paused
    } else if status.track_id.is_empty() || provider::is_true(answer, "stopped") {
        Play::Stopped
    } else {
        Play::Playing
    };
    status.trouble = provider::is_true(answer, "unplayable").then(|| {
        if provider::is_true(answer, "offline") {
            Trouble::Offline
        } else {
            Trouble::Unplayable
        }
    });
    status.live = provider::is_true(answer, "live");
    status.context = provider::text(answer, "context_name");
    (status, provider::number(track, "position"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Play(String),
    Pause,
    Resume,
    Next,
    Previous,
    SkipTo(usize),
    /// 0 to 100.
    Volume(i32),
}

/// One service's REST interface.
struct Rest {
    client: Arc<Client>,
    base: String,
}

impl Rest {
    fn new(service: Service, client: Arc<Client>) -> Self {
        #[cfg(test)]
        let port = tests::fake_port(service).unwrap_or_else(|| port(service));
        #[cfg(not(test))]
        let port = port(service);
        Self {
            client,
            base: format!("http://127.0.0.1:{port}"),
        }
    }

    fn ask(&self, path: &str, body: Option<String>) -> Result<Document> {
        let mut request = Request::get(format!("{}{path}", self.base)).within(TIMEOUT);
        if let Some(body) = body {
            request = request.json(body);
        }
        match self.client.json(&request) {
            // the daemon answers, it has nothing to say
            Err(StreamError::Http(400 | 404)) => Ok(Document::parse(b"null")),
            answer => answer,
        }
    }

    fn command(&self, command: &Command) -> Result<()> {
        let empty = || "{}".to_owned();
        let (path, body) = match command {
            Command::Play(uri) => ("play", format!("{{\"uri\":{}}}", json::string(uri))),
            Command::Pause => ("pause", empty()),
            Command::Resume => ("resume", empty()),
            Command::Next => ("next", empty()),
            Command::Previous => ("prev", empty()),
            Command::SkipTo(index) => ("skipto", format!("{{\"index\":{index}}}")),
            Command::Volume(volume) => ("volume", format!("{{\"volume\":{volume}}}")),
        };
        self.ask(&format!("/player/{path}"), Some(body)).map(|_| ())
    }
}

/// The playlists of a service.
pub fn playlists(service: Service, client: &Arc<Client>) -> Result<Vec<Playlist>> {
    let rest = Rest::new(service, client.clone());
    let mut lists = Vec::new();
    let mut offset = 0;
    while lists.len() < provider::MAX_PLAYLISTS {
        let page = rest.ask(
            &format!("/library/playlists?limit=500&offset={offset}"),
            None,
        )?;
        let count = page.root().get("items").size();
        for item in provider::each(page.root(), "items") {
            let uri = provider::raw(item, "uri");
            if !uri.is_empty() {
                lists.push(Playlist {
                    uri,
                    name: provider::text(item, "name"),
                    length: provider::count(item, "length"),
                });
            }
        }
        offset += count;
        if count == 0 || offset as u64 >= provider::number(page.root(), "total") {
            break;
        }
    }
    Ok(lists)
}

/// The tracks played next: title, artists and cover.
pub fn queue(service: Service, count: usize) -> Vec<(String, String, String)> {
    let rest = Rest::new(service, Client::new());
    let Ok(answer) = rest.ask(&format!("/player/queue?count={count}"), None) else {
        return Vec::new();
    };
    provider::each(answer.root(), "items")
        .take(count)
        .map(|t| {
            (
                provider::text(t, "name"),
                artists(t),
                provider::raw(t, "album_cover_url"),
            )
        })
        .collect()
}

/// Links an account: see [`super::account::pair`].
pub fn pair(
    service: Service,
    client: &Arc<Client>,
    details: &Details,
    show: &mut dyn FnMut(Step),
) -> Result<Step> {
    let rest = Rest::new(service, client.clone());
    let fields: Vec<String> = [
        ("server", &details.server),
        ("username", &details.username),
        ("password", &details.password),
    ]
    .into_iter()
    .filter(|(_, value)| !value.is_empty())
    .map(|(name, value)| format!("\"{name}\":{}", json::string(value)))
    .collect();
    if fields.is_empty() {
        activate(service);
    } else {
        rest.ask("/auth/fields", Some(format!("{{{}}}", fields.join(","))))?;
    }
    let mut start = Instant::now();
    let mut shown = None;
    loop {
        client.wait(POLL)?;
        if let Ok(answer) = rest.ask("/status", None) {
            let (status, _) = parse_status(answer.root());
            if status.linked() {
                return Ok(Step::Linked(status.account));
            }
        }
        if let Ok(answer) = rest.ask("/auth/code", None) {
            let answer = answer.root();
            let (url, code) = (
                provider::text(answer, "url"),
                provider::text(answer, "code"),
            );
            let error = provider::text(answer, "error");
            if !url.is_empty() {
                // the daemon asks for new codes as they expire
                start = Instant::now();
                let step = Step::Code { url, code };
                if shown.as_ref() != Some(&step) {
                    show(step.clone());
                    shown = Some(step);
                }
            } else if !error.is_empty() {
                let asks =
                    |name: &str| provider::each(answer, "fields").any(|f| f.get_string() == name);
                if asks("server") {
                    return Ok(Step::Server(error));
                }
                if asks("username") {
                    return Ok(Step::Login(error));
                }
            }
        }
        if start.elapsed() > PAIRING_WAIT {
            return Err(StreamError::Offline(
                "the service did not answer".to_owned(),
            ));
        }
    }
}

#[derive(Default)]
struct State {
    commands: VecDeque<Command>,
    volume: Option<i32>,
    stopped: bool,
    /// The track's position when it was asked.
    position: Option<(Instant, u64)>,
    status: Status,
}

struct Shared {
    state: Mutex<State>,
    wake: Condvar,
    client: Arc<Client>,
}

fn lock(shared: &Shared) -> MutexGuard<'_, State> {
    shared.state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The thread driving a service; it ends when this is dropped, after the
/// commands already given.
pub struct Daemon {
    pub service: Service,
    shared: Arc<Shared>,
}

impl Daemon {
    /// `activate`: the service is started first (it was just selected).
    pub fn start(service: Service, activate: bool, id: u64, ui: UiThread) -> std::io::Result<Self> {
        let shared = Arc::new(Shared {
            state: Mutex::default(),
            wake: Condvar::new(),
            client: Client::new(),
        });
        let thread_shared = shared.clone();
        std::thread::Builder::new()
            .name("music-service".to_owned())
            .stack_size(256 * 1024)
            .spawn(move || {
                if activate {
                    self::activate(service);
                }
                let rest = Rest::new(service, thread_shared.client.clone());
                drive(&thread_shared, &rest, &|status| {
                    ui.post(move || super::on_daemon(id, &status));
                });
            })?;
        Ok(Self { service, shared })
    }

    pub fn send(&self, command: Command) {
        send(&self.shared, command);
    }

    /// What drives the service from another thread during a game.
    pub fn handle(&self) -> Handle {
        Handle {
            service: self.service,
            shared: self.shared.clone(),
        }
    }

    /// The position in the track while it plays, in milliseconds.
    pub fn position_ms(&self, playing: bool) -> u64 {
        position_ms(&self.shared, playing)
    }
}

/// The music going on during a game (any thread).
#[derive(Clone)]
pub struct Handle {
    pub service: Service,
    shared: Arc<Shared>,
}

impl Handle {
    pub fn send(&self, command: Command) {
        send(&self.shared, command);
    }

    pub fn info(&self) -> super::Info {
        let status = lock(&self.shared).status.clone();
        let position = position_ms(&self.shared, status.playing());
        status.info(self.service, position)
    }
}

fn send(shared: &Shared, command: Command) {
    let mut state = lock(shared);
    match command {
        Command::Volume(volume) => state.volume = Some(volume),
        command => {
            // only the last playlist chosen counts
            if matches!(command, Command::Play(_)) {
                state.commands.clear();
            }
            state.commands.push_back(command);
        }
    }
    drop(state);
    shared.wake.notify_one();
}

fn position_ms(shared: &Shared, playing: bool) -> u64 {
    lock(shared).position.map_or(0, |(at, position)| {
        if playing {
            position.saturating_add(u64::try_from(at.elapsed().as_millis()).unwrap_or(u64::MAX))
        } else {
            position
        }
    })
}

impl Drop for Daemon {
    fn drop(&mut self) {
        lock(&self.shared).stopped = true;
        self.shared.wake.notify_one();
    }
}

/// The thread's loop.
fn drive(shared: &Shared, rest: &Rest, post: &dyn Fn(Status)) {
    let mut last = None;
    let mut volume_set = None;
    let start = Instant::now();
    loop {
        // the commands first
        let (commands, volume, stopped) = {
            let mut s = lock(shared);
            (std::mem::take(&mut s.commands), s.volume, s.stopped)
        };
        for command in &commands {
            if let Err(e) = rest.command(command) {
                warn!("Music service: {command:?}: {e}");
            }
        }
        if let Some(volume) = volume
            && volume_set != Some(volume)
            && rest.command(&Command::Volume(volume)).is_ok()
        {
            volume_set = Some(volume);
        }
        if stopped {
            return;
        }

        let (mut status, position) = rest
            .ask("/status", None)
            .map(|a| parse_status(a.root()))
            .unwrap_or_default();
        let reachable = status.reachable;
        status.late = !status.linked() && start.elapsed() > LATE;
        if !reachable {
            // a daemon started again has forgotten it
            volume_set = None;
        }
        {
            let mut s = lock(shared);
            s.position = Some((Instant::now(), position));
            s.status.clone_from(&status);
        }
        if last.as_ref() != Some(&status) {
            post(status.clone());
            last = Some(status);
        }

        let s = lock(shared);
        let volume_now = s.volume;
        let wait = if reachable { POLL } else { POLL_DOWN };
        drop(
            shared
                .wake
                .wait_timeout_while(s, wait, |s| {
                    s.commands.is_empty() && !s.stopped && s.volume == volume_now
                })
                .unwrap_or_else(PoisonError::into_inner),
        );
    }
}

#[cfg(test)]
pub(crate) mod tests;
