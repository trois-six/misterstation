//! Batocera's network music sources for the menu music (not in ES): the
//! internet radio, Plex, Jellyfin and Audius, chosen with MUSIC SOURCE.
//! Re-implemented from the behavior of Batocera's `MusicService` and of
//! its `batocera-musicd` daemon. Notes:
//! `docs/porting/batocera-music-sources.md`.
//!
//! Two backends behind the same functions:
//!
//! * [`daemon`]: on a Batocera installation that has them, Batocera's own
//!   services play the music, as with its EmulationStation;
//! * [`player`] elsewhere (MiSTer...): one thread streams and decodes into
//!   a bounded buffer that [`audio_manager`] mixes like a local song.
//!
//! Nothing here exists until a source is selected: no thread, no
//! connection, no file read, one setting looked up when the music starts.
//! The local music plays while the source has no playlist or account, and
//! takes over, with one message, when it fails; a failed source is only
//! tried again when the user asks ([`retry`]).
//!
//! This module is the state of the UI thread; [`audio_manager`] calls
//! [`start`], [`suspend`]... and is called back to mix or to fall back.

pub mod account;
mod audius;
mod codec;
pub mod daemon;
mod icy;
mod jellyfin;
pub mod net;
mod player;
mod plex;
pub mod provider;
mod radio;
pub mod ring;

use std::cell::{Cell, RefCell};
use std::sync::{Arc, Mutex, PoisonError};

use self::daemon::{Command, Daemon};
use self::net::{Client, StreamError};
use self::player::{Queue, Session};
use self::provider::{Playlist, Track};
use self::ring::Mark;
use super::audio::music::MUSIC_RATE;
use super::audio_manager;
use super::locale::{self, tr};
use super::settings;
use super::window;

pub use self::radio::stations_file;

/// `audio.source`: the id of the source, empty for the local files
/// (Batocera's key).
pub const SOURCE: &str = "audio.source";
/// `audio.stream_in_games`: the music goes on during the games
/// (Batocera's key; Batocera's daemons only).
pub const STREAM_IN_GAMES: &str = "audio.stream_in_games";
/// `audio.ingame_volume`: its volume then, in percent (Batocera's key).
pub const INGAME_VOLUME: &str = "audio.ingame_volume";

/// PREVIOUS starts a track again after this long.
const RESTART_AFTER_MS: u64 = 3000;

/// A network music source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Service {
    Radio,
    Plex,
    Jellyfin,
    Audius,
}

impl Service {
    /// In Batocera's order.
    pub const ALL: [Self; 4] = [Self::Radio, Self::Plex, Self::Jellyfin, Self::Audius];

    /// The value of `audio.source`.
    pub fn id(self) -> &'static str {
        match self {
            Self::Radio => "radio",
            Self::Plex => "plex",
            Self::Jellyfin => "jellyfin",
            Self::Audius => "audius",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.id() == id)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Radio => "Internet Radio",
            Self::Plex => "Plex",
            Self::Jellyfin => "Jellyfin",
            Self::Audius => "Audius",
        }
    }

    /// It plays an account's music.
    pub fn needs_account(self) -> bool {
        matches!(self, Self::Plex | Self::Jellyfin)
    }

    fn playlist_key(self) -> &'static str {
        match self {
            Self::Radio => "audio.radio.playlist",
            Self::Plex => "audio.plex.playlist",
            Self::Jellyfin => "audio.jellyfin.playlist",
            Self::Audius => "audio.audius.playlist",
        }
    }

    /// The playlist chosen, empty for none.
    pub fn playlist(self) -> String {
        settings::get_string(self.playlist_key())
    }

    /// Batocera's daemon plays it.
    pub fn uses_daemon(self) -> bool {
        daemon::installed(self)
    }

    fn available(self) -> bool {
        cfg!(feature = "music") || self.uses_daemon()
    }
}

/// What the music thread tells the UI thread.
pub enum Event {
    /// The tracks of the playlist.
    Tracks(Arc<Vec<Track>>),
    /// Enough sound to start.
    Ready,
    /// It gave up.
    Failed(StreamError),
}

enum Output {
    Native(Session),
    Daemon(Daemon),
}

#[derive(Default)]
struct State {
    output: Option<Output>,
    /// Tells the events of an output from an older one's.
    id: u64,
    /// The source failed: the local music plays until the user acts.
    failed: bool,
    /// The user paused it.
    paused: bool,
    /// The playlist played, kept across a game.
    queue: Option<Queue>,
    /// The track heard, and the samples played when it began.
    track_start: u64,
    track_position_ms: u64,
    /// The radio's title.
    title: String,
    /// The daemon's last status.
    status: daemon::Status,
    /// The daemon was asked to play, and answered since.
    daemon_playing: bool,
    /// Counts the changes, for the windows showing them.
    revision: u64,
}

thread_local! {
    /// A stream was started since the program is.
    static STARTED: Cell<bool> = const { Cell::new(false) };
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with_borrow_mut(f)
}

/// The sources that can be chosen here.
pub fn services() -> Vec<Service> {
    Service::ALL.into_iter().filter(|s| s.available()).collect()
}

/// The source selected, `None` for the local files.
pub fn selected() -> Option<Service> {
    Service::from_id(&settings::get_string(SOURCE)).filter(|s| s.available())
}

/// The linked account's name; a service without account has none.
pub fn account_name(service: Service) -> Option<String> {
    if !service.needs_account() {
        return None;
    }
    if service.uses_daemon() {
        return with(|s| {
            let ours = matches!(&s.output, Some(Output::Daemon(d)) if d.service == service);
            (ours && s.status.linked()).then(|| s.status.account.clone())
        });
    }
    account::linked_name(service)
}

/// The name of the playlist chosen, empty when it is not known.
pub fn playlist_name(service: Service) -> String {
    let uri = service.playlist();
    if service.uses_daemon() {
        return with(|s| s.status.context.clone());
    }
    let fixed = match service {
        Service::Radio => radio::playlists(),
        Service::Audius => audius::fixed_playlists(),
        Service::Plex | Service::Jellyfin => {
            return account::Account::load(service).get("playlist").to_owned();
        }
    };
    fixed
        .into_iter()
        .find(|p| p.uri == uri)
        .map(|p| p.name)
        .unwrap_or_default()
}

/// Keeps the name of the playlist chosen, for the services whose lists
/// need a request.
pub fn set_playlist_name(service: Service, name: &str) {
    if service.uses_daemon() || !service.needs_account() {
        return;
    }
    let mut account = account::Account::load(service);
    account.set("playlist", name);
    if let Err(e) = account.save(service) {
        log::warn!("{}: {e}", service.name());
    }
}

/// Links an account (any thread): see [`account::pair`].
pub fn pair(
    service: Service,
    client: &Arc<Client>,
    details: &account::Details,
    show: &mut dyn FnMut(account::Step),
) -> net::Result<account::Step> {
    if service.uses_daemon() {
        daemon::pair(service, client, details, show)
    } else {
        account::pair(service, client, details, show)
    }
}

/// The playlists of `service` (any thread but the UI's).
pub fn playlists(service: Service, client: &Arc<Client>) -> net::Result<Vec<Playlist>> {
    if service.uses_daemon() {
        daemon::playlists(service, client)
    } else {
        provider::playlists(service, client)
    }
}

/// Forgets the account of `service`.
pub fn unlink(service: Service) {
    if selected() == Some(service) {
        stop();
    }
    with(|s| {
        s.queue = None;
        s.revision += 1;
    });
    if service.uses_daemon() {
        daemon::unlink(service);
    } else if let Err(e) = account::unlink(service) {
        log::error!("{}: the account is not forgotten: {e}", service.name());
    }
}

/// What [`start`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Started {
    /// Nothing: the local music plays.
    Local,
    /// The source has the music (or will in a moment).
    Stream,
}

/// Gives the music to the selected source, if it can play; with
/// `continue_if_playing` false, goes to its next track.
pub fn start(continue_if_playing: bool) -> Started {
    // back from a game: the music volume again
    if game_music().is_some() {
        set_game_music(None);
        apply_volume();
    }
    let Some(service) = selected() else {
        return Started::Local;
    };
    if with(|s| s.failed) {
        return Started::Local;
    }
    if with(|s| s.output.is_some() || s.paused) {
        if !continue_if_playing {
            next();
        }
        return Started::Stream;
    }
    if service.uses_daemon() {
        return start_daemon(service, false);
    }
    // nothing chosen, or nobody linked: the service's page asks
    let playlist = service.playlist();
    if playlist.is_empty() || service.needs_account() && account::linked_name(service).is_none() {
        return Started::Local;
    }
    let queue = with(|s| {
        let mut queue = s
            .queue
            .take()
            .filter(|q| q.service == service && q.playlist == playlist)
            .unwrap_or(Queue {
                service,
                playlist,
                tracks: None,
                index: 0,
                wait_for_network: false,
            });
        queue.wait_for_network = !STARTED.get();
        queue
    });
    start_native(queue)
}

fn start_native(queue: Queue) -> Started {
    let id = with(|s| {
        s.id += 1;
        STARTED.set(true);
        s.paused = false;
        s.title.clear();
        s.revision += 1;
        s.queue = Some(queue.clone());
        s.id
    });
    match Session::start(id, queue, window::ui_thread()) {
        Ok(session) => {
            with(|s| s.output = Some(Output::Native(session)));
            Started::Stream
        }
        Err(e) => {
            log::error!("Music: no thread: {e}");
            with(|s| s.failed = true);
            Started::Local
        }
    }
}

/// `activate`: the daemon is started first.
fn start_daemon(service: Service, activate: bool) -> Started {
    let id = with(|s| {
        s.id += 1;
        s.status = daemon::Status::default();
        s.daemon_playing = false;
        s.revision += 1;
        s.id
    });
    match Daemon::start(service, activate, id, window::ui_thread()) {
        Ok(daemon) => {
            with(|s| s.output = Some(Output::Daemon(daemon)));
            apply_volume();
            Started::Stream
        }
        Err(e) => {
            log::error!("Music service: no thread: {e}");
            with(|s| s.failed = true);
            Started::Local
        }
    }
}

/// The source stopped playing: says why once, and gives the music back to
/// the local files. With `end`, the output is stopped (Batocera's daemon
/// is still asked: it tries again by itself).
fn fail(error: &StreamError, end: bool) {
    let Some(service) = selected() else {
        return;
    };
    let already = with(|s| {
        if end {
            s.output = None;
        }
        s.daemon_playing = false;
        s.revision += 1;
        std::mem::replace(&mut s.failed, true)
    });
    if already {
        return;
    }
    let message = match error {
        StreamError::Offline(_) => tr("{} IS NOT ANSWERING"),
        StreamError::Clock => tr("{} NEEDS THE DATE AND TIME TO BE SET"),
        StreamError::Certificate => tr("{}: THE SERVER'S CERTIFICATE IS NOT TRUSTED"),
        StreamError::Unauthorized | StreamError::NotLinked => tr("{}: LINK THE ACCOUNT AGAIN"),
        _ => tr("{} : NOTHING TO PLAY IN THIS PLAYLIST"),
    };
    let message = locale::fmt(message, &[&service.name()]);
    window::display_notification_message(&message, 5000);
    audio_manager::stream_ended();
}

/// An event of the output `id`, on the UI thread.
fn on_event(id: u64, event: Event) {
    if with(|s| s.id != id || !matches!(s.output, Some(Output::Native(_)))) {
        return;
    }
    match event {
        Event::Tracks(tracks) => with(|s| {
            if let Some(q) = &mut s.queue {
                q.tracks = Some(tracks);
            }
        }),
        Event::Ready => {
            let ring = with(|s| match &s.output {
                Some(Output::Native(session)) => Some(session.ring().clone()),
                _ => None,
            });
            if let Some(ring) = ring
                && !audio_manager::play_stream(ring)
            {
                // no sound output: nothing to stream for
                stop();
            }
        }
        Event::Failed(e) => fail(&e, true),
    }
}

/// The device reached a [`Mark`] (posted by the audio thread).
pub fn on_mark() {
    let marks = with(|s| match &s.output {
        Some(Output::Native(session)) => session.ring().take_marks(),
        _ => Vec::new(),
    });
    for (at, mark) in marks {
        let name = with(|s| {
            s.revision += 1;
            match mark {
                Mark::Track { index, position_ms } => {
                    s.track_start = at;
                    s.track_position_ms = position_ms;
                    let queue = s.queue.as_mut()?;
                    // the same station again after a drop
                    if queue.index != index || !queue.tracks.as_ref()?.get(index)?.live {
                        s.title.clear();
                    }
                    queue.index = index;
                    Some(queue.tracks.as_ref()?.get(index)?.name())
                }
                Mark::Title(title) => {
                    s.title.clone_from(&title);
                    Some(title)
                }
            }
        });
        if let Some(name) = name
            && !name.is_empty()
        {
            audio_manager::set_song_name(&name);
        }
    }
}

/// The daemon's status changed.
fn on_daemon(id: u64, status: &daemon::Status) {
    let Some(service) = selected() else {
        return;
    };
    let (linked, was_failed, first) = with(|s| {
        if s.id != id || !matches!(s.output, Some(Output::Daemon(_))) {
            return (None, false, false);
        }
        s.revision += 1;
        s.paused = status.paused();
        s.status = status.clone();
        (Some(status.linked()), s.failed, !s.daemon_playing)
    });
    let Some(linked) = linked else {
        return;
    };
    if !linked || status.trouble.is_some() {
        // (before its first answer, it is starting)
        if !first || status.trouble.is_some() || status.late {
            let error = if status.trouble == Some(daemon::Trouble::Unplayable) {
                StreamError::NothingToPlay
            } else {
                StreamError::Offline(String::new())
            };
            fail(&error, false);
        }
        return;
    }
    if first {
        // it has the music from now on, back from an error too
        with(|s| {
            s.daemon_playing = true;
            s.failed = false;
        });
        audio_manager::stop_local_music();
        if !status.playing() {
            let command = if status.title.is_empty() || was_failed {
                Command::Play(service.playlist())
            } else {
                Command::Resume
            };
            send(command);
        }
    }
    let name = status.name();
    if status.playing() && !name.is_empty() {
        audio_manager::set_song_name(&name);
    }
}

fn send(command: Command) {
    with(|s| {
        if let Some(Output::Daemon(d)) = &s.output {
            d.send(command);
        }
    });
}

/// Batocera's `streamVolume`: the daemons take a volume in percent, on
/// the curve of the local music.
fn stream_volume(linear: i32) -> i32 {
    if linear <= 0 {
        return 0;
    }
    (10f64.powf(f64::from(linear.min(100) - 100) / 40.0) * 100.0).round() as i32
}

/// Gives the daemon the music volume, lower while a video plays. (The
/// native player's sound is mixed at the music volume like a song's.)
pub fn apply_volume() {
    let daemon = STATE
        .try_with(|s| {
            s.try_borrow()
                .is_ok_and(|s| matches!(s.output, Some(Output::Daemon(_))))
        })
        .unwrap_or(false);
    if daemon {
        let volume = stream_volume(settings::get_int("MusicVolume"));
        send(Command::Volume(if audio_manager::video_playing() {
            volume / 5
        } else {
            volume
        }));
    }
}

/// Whether the source has the music (playing, paused or starting).
pub fn is_active() -> bool {
    with(|s| !s.failed && (s.output.is_some() || s.paused))
}

/// Ends the output, and forgets where it was.
pub fn stop() {
    suspend(false);
    with(|s| {
        s.queue = None;
        s.paused = false;
        s.revision += 1;
    });
}

/// Ends the output (a game starts, the screen saver...); [`start`] goes
/// on afterwards: the same station, or the next track. `keep_playing`:
/// Batocera's daemon plays on.
pub fn suspend(keep_playing: bool) {
    let output = with(|s| {
        if keep_playing && let Some(Output::Daemon(d)) = &s.output {
            set_game_music(Some(d.handle()));
            return None;
        }
        let output = s.output.take();
        if output.is_some() {
            s.id += 1;
            s.revision += 1;
            s.daemon_playing = false;
        }
        if matches!(output, Some(Output::Daemon(_))) {
            s.paused = false;
        } else if output.is_some()
            && !s.paused
            && let Some(queue) = &mut s.queue
            && let Some(tracks) = &queue.tracks
            && tracks.get(queue.index).is_some_and(|t| !t.live)
        {
            queue.index = (queue.index + 1) % tracks.len();
        }
        output
    });
    if let Some(Output::Daemon(d)) = &output {
        d.send(Command::Pause);
    }
    drop(output);
}

/// The daemon playing on during a game, for the web API's thread.
static GAME_MUSIC: Mutex<Option<daemon::Handle>> = Mutex::new(None);

fn set_game_music(handle: Option<daemon::Handle>) {
    *GAME_MUSIC.lock().unwrap_or_else(PoisonError::into_inner) = handle;
}

/// The music going on during the game running (any thread).
pub fn game_music() -> Option<daemon::Handle> {
    GAME_MUSIC
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// Before a game: whether the music goes on during it, at its own volume.
pub fn prepare_game_launch() -> bool {
    let keeps = with(|s| s.daemon_playing && matches!(s.output, Some(Output::Daemon(_))))
        && settings::get_bool(STREAM_IN_GAMES);
    if keeps {
        apply_ingame_volume();
    }
    keeps
}

/// Gives the daemon the volume used during a game (a plain percentage).
pub fn apply_ingame_volume() {
    send(Command::Volume(
        settings::get_int(INGAME_VOLUME).clamp(0, 100),
    ));
}

/// The user acted: a source that failed may be tried again.
pub fn retry() {
    with(|s| {
        if s.failed {
            s.failed = false;
            s.output = None;
            s.id += 1;
        }
    });
}

/// MUSIC SOURCE: selects `service` (`None`: the local files) and plays it.
pub fn select_source(service: Option<Service>) {
    let previous = selected();
    if previous == service {
        retry();
    } else {
        stop();
        with(|s| s.failed = false);
        settings::set_string(SOURCE, service.map_or("", Service::id));
        settings::save_file();
        if let Some(previous) = previous.filter(|p| p.uses_daemon()) {
            daemon::deactivate(previous);
        }
        if let Some(service) = service.filter(|s| s.uses_daemon())
            && settings::get_bool("audio.bgmusic")
            && audio_manager::is_initialized()
        {
            audio_manager::stop_local_music();
            start_daemon(service, true);
            return;
        }
    }
    audio_manager::play_random_music(service.is_some());
}

/// PLAYLIST: plays `uri` of `service`.
pub fn select_playlist(service: Service, uri: &str) {
    settings::set_string(service.playlist_key(), uri);
    settings::save_file();
    if selected() != Some(service) {
        return;
    }
    let daemon = with(|s| matches!(s.output, Some(Output::Daemon(_))));
    if daemon {
        with(|s| {
            s.failed = false;
            s.daemon_playing = true;
        });
        audio_manager::stop_local_music();
        send(Command::Play(uri.to_owned()));
        return;
    }
    stop();
    retry();
    with(|s| s.failed = false);
    audio_manager::stop_local_music();
    audio_manager::play_random_music(true);
}

/// Goes to another track, `offset` after the one heard.
fn jump(offset: isize) {
    enum Go {
        Nothing,
        Daemon(Command),
        /// The player was not running (paused).
        Start(Queue),
    }
    let go = with(|s| {
        s.revision += 1;
        match &s.output {
            Some(Output::Daemon(_)) => {
                return Go::Daemon(match offset {
                    1 => Command::Next,
                    ..=0 => Command::Previous,
                    n => Command::SkipTo(n.unsigned_abs() - 1),
                });
            }
            Some(Output::Native(_)) | None => {}
        }
        let Some(queue) = &mut s.queue else {
            return Go::Nothing;
        };
        let Some(tracks) = &queue.tracks else {
            return Go::Nothing;
        };
        let count = tracks.len().max(1);
        let step = offset.unsigned_abs() % count;
        let step = if offset < 0 { count - step } else { step };
        let index = (queue.index + step) % count;
        queue.index = index;
        s.paused = false;
        s.title.clear();
        if let Some(Output::Native(session)) = &s.output {
            session.jump(index);
            return Go::Nothing;
        }
        Go::Start(queue.clone())
    });
    match go {
        Go::Nothing => audio_manager::pause_mixing(false),
        Go::Daemon(command) => send(command),
        Go::Start(queue) => {
            start_native(queue);
        }
    }
}

/// The next track or station.
pub fn next() {
    jump(1);
}

/// The previous one; a track that played for a while starts again.
pub fn previous() {
    let restart = info().is_some_and(|i| !i.live && i.position_ms > RESTART_AFTER_MS)
        && with(|s| matches!(s.output, Some(Output::Native(_))));
    jump(if restart { 0 } else { -1 });
}

/// The track `index` of [`upcoming`].
pub fn skip_to(index: usize) {
    jump(isize::try_from(index).unwrap_or(0).saturating_add(1));
}

/// Pauses the music, or plays it again.
pub fn toggle_pause() {
    enum Go {
        Mixing(bool),
        Daemon(Command),
        StopLive,
        Start(Queue),
        Nothing,
    }
    let go = with(|s| {
        s.revision += 1;
        match &s.output {
            Some(Output::Daemon(_)) if s.status.playing() => Go::Daemon(Command::Pause),
            Some(Output::Daemon(_)) => Go::Daemon(Command::Resume),
            Some(Output::Native(_)) => {
                s.paused = !s.paused;
                let live = s
                    .queue
                    .as_ref()
                    .and_then(|q| q.tracks.as_ref()?.get(q.index))
                    .is_none_or(|t| t.live);
                if live && s.paused {
                    Go::StopLive
                } else {
                    Go::Mixing(s.paused)
                }
            }
            None => match s.queue.clone().filter(|_| s.paused) {
                Some(queue) => Go::Start(queue),
                None => Go::Nothing,
            },
        }
    });
    match go {
        Go::Mixing(paused) => audio_manager::pause_mixing(paused),
        Go::Daemon(command) => send(command),
        // a radio does not wait: it is joined again
        Go::StopLive => {
            suspend(false);
            audio_manager::stop_local_music();
        }
        Go::Start(queue) => {
            start_native(queue);
        }
        Go::Nothing => {}
    }
}

/// What is played.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Info {
    /// `None`: the local files.
    pub service: Option<Service>,
    /// The playlist's name (Batocera's daemons only).
    pub context: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub cover: String,
    pub live: bool,
    pub playing: bool,
    pub paused: bool,
    pub position_ms: u64,
    pub duration_ms: u64,
}

impl Info {
    /// A source that started, nothing heard yet.
    pub fn buffering(&self) -> bool {
        self.service.is_some() && !self.playing && !self.paused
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

/// What the source plays, `None` when the local files have the music.
pub fn info() -> Option<Info> {
    let service = selected()?;
    if !is_active() {
        return None;
    }
    Some(with(|s| {
        if let Some(Output::Daemon(d)) = &s.output {
            return s.status.info(service, d.position_ms(s.status.playing()));
        }
        let mut info = Info {
            service: Some(service),
            paused: s.paused,
            ..Info::default()
        };
        if let Some(track) = s
            .queue
            .as_ref()
            .and_then(|q| q.tracks.as_ref()?.get(q.index))
        {
            info.live = track.live;
            info.title.clone_from(&track.title);
            info.artist.clone_from(&track.artist);
            info.album.clone_from(&track.album);
            info.cover.clone_from(&track.cover);
            info.duration_ms = track.duration_ms;
            // a radio: its title, the station as the album
            if track.live && !s.title.is_empty() {
                info.album = std::mem::replace(&mut info.title, s.title.clone());
            }
        }
        if let Some(Output::Native(session)) = &s.output {
            let ring = session.ring();
            info.playing = !ring.buffering() && !s.paused;
            let played = ring.played().saturating_sub(s.track_start);
            info.position_ms = s.track_position_ms + played * 1000 / (u64::from(MUSIC_RATE) * 2);
        }
        info
    }))
}

/// The `count` tracks played next (title, artist, cover). Batocera's
/// daemon is asked with [`daemon::queue`] instead (it blocks).
pub fn upcoming(count: usize) -> Vec<(String, String, String)> {
    with(|s| {
        let Some((tracks, index)) = s
            .queue
            .as_ref()
            .and_then(|q| Some((q.tracks.clone()?, q.index)))
        else {
            return Vec::new();
        };
        (1..tracks.len())
            .take(count)
            .map(|i| {
                let t = &tracks[(index + i) % tracks.len()];
                (t.title.clone(), t.artist.clone(), t.cover.clone())
            })
            .collect()
    })
}

/// Changes whenever [`info`] does (but for the position).
pub fn revision() -> u64 {
    with(|s| s.revision)
}

#[cfg(test)]
pub(crate) mod tests;
