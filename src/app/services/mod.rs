//! Batocera's web services (`es-app/src/services/`, feature §25 W1-W5):
//! an HTTP API on port 1234 to list the systems and games, read and write
//! their metadata and media, launch games, show messages, send inputs,
//! reload the game lists, quit or reboot; and a web page using it.
//! Re-implemented from Batocera's behavior; not part of RetroPie ES.
//!
//! Owner's decisions (`docs/research/decisions.md`): off by default
//! (`WebApi`), except on a Batocera installation, where it starts at every
//! start as Batocera's does (Batocera's own services call it on
//! `localhost:1234`, decision of 2026-11-11); localhost only by default;
//! opening it to the network (`PublicWebAccess`, Batocera's switch) needs
//! a token (`WebApiToken`), which the network clients send; the
//! destructive requests (quit, reboot, game deletion) are a separate
//! opt-in (`WebApiDestructive`), which clients of this machine on a
//! Batocera installation do not need (Batocera serves them every route).
//!
//! * [`http_server`]: the HTTP/1.1 server, one thread while on.
//! * [`http_api`]: the routes (`HttpServerThread` + `HttpApi`).
//! * [`http_music`]: the `/music` routes.
//! * [`http_web`]: the `/web` routes of the web page.
//! * [`running_game`]: the running game's save states and achievements.
//! * [`json`]: the JSON writer.
//! * [`menu`]: the OTHER SETTINGS rows.
//!
//! Free when unused: with `WebApi` off nothing exists (no socket, no
//! thread, no UI queue); [`start`] reads one setting. On (the default on a
//! Batocera installation): one thread blocked in `accept` (a few KB of its
//! stack touched, no CPU, no wake-up while no client connects), one
//! listening socket, the UI thread's queue, and one atomic flag read per
//! game launch.
//!
//! Requests needing the game library (thread-local here, where Batocera
//! reads it from its HTTP threads while the UI thread changes it) are
//! posted to the UI thread ([`crate::core::window::UiThread`]) and their
//! answer built there in small parts; files (media, logos, the web page)
//! are read and sent by the server thread. While a game runs, the UI
//! thread is waiting for it: those requests get `503` at once, the
//! others (`/runningGame`, `/emukill`, `/notify`...) are answered.

pub mod http_api;
pub mod http_music;
pub mod http_server;
pub mod http_web;
pub mod json;
pub mod menu;
pub mod running_game;

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use self::running_game::{LoadError, Restart, RunningGame};
use crate::app::file_data::FileDataRef;
use crate::core::{settings, window};

/// Batocera's port.
pub const PORT: u16 = 1234;

/// The web API is on (MiSTerStation; Batocera always runs it). Default:
/// on a Batocera installation only (`settings::added_default`).
pub const WEB_API: &str = "WebApi";
/// Listen on every interface, not only on this machine (Batocera's key).
pub const PUBLIC_WEB_ACCESS: &str = "PublicWebAccess";
/// The token network clients must send; public access stays off without
/// one.
pub const WEB_API_TOKEN: &str = "WebApiToken";
/// The destructive requests (quit, reboot, deletion) are allowed.
pub const WEB_API_DESTRUCTIVE: &str = "WebApiDestructive";
/// The shortest token public access takes (a shorter one is guessed
/// online); the generated ones have 19 characters.
pub const MIN_TOKEN_LEN: usize = 12;

/// Whether a token is long enough for public access ([`MIN_TOKEN_LEN`]).
pub fn is_strong_token(token: &str) -> bool {
    token.chars().count() >= MIN_TOKEN_LEN
}

/// What the server was started with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApiConfig {
    /// Listening on every interface (public access with a token).
    pub public: bool,
    /// The token network clients send; empty: none.
    pub token: String,
    /// The destructive routes are allowed.
    pub destructive: bool,
    /// The destructive routes are allowed for the clients of this machine
    /// without [`destructive`](Self::destructive): a Batocera
    /// installation, whose own services quit and restart through the API
    /// (Batocera serves every route to them).
    pub local_destructive: bool,
}

impl ApiConfig {
    /// The configuration in the settings, `None` when the API is off.
    /// Public access without a token, or with a token shorter than
    /// [`MIN_TOKEN_LEN`] (set by hand), stays local.
    pub fn from_settings() -> Option<Self> {
        // (an added key: its default is the installation's)
        if !settings::get_bool_or(WEB_API, false) {
            return None;
        }
        let token = settings::get_string_or(WEB_API_TOKEN, "").trim().to_owned();
        let mut public = settings::get_bool_or(PUBLIC_WEB_ACCESS, false);
        if public && !is_strong_token(&token) {
            log::warn!(
                "HttpServer : public access needs a token of at least {MIN_TOKEN_LEN} characters, listening on 127.0.0.1 only"
            );
            public = false;
        }
        Some(Self {
            public,
            token,
            destructive: settings::get_bool_or(WEB_API_DESTRUCTIVE, false),
            local_destructive: crate::core::installation::is_batocera(),
        })
    }

    /// Whether the destructive routes are allowed for a client, `local`
    /// when it is on this machine.
    pub fn allows_destructive(&self, local: bool) -> bool {
        self.destructive || (local && self.local_destructive)
    }

    /// The address to listen on.
    pub fn bind_address(&self, port: u16) -> (std::net::Ipv4Addr, u16) {
        let ip = if self.public {
            std::net::Ipv4Addr::UNSPECIFIED
        } else {
            std::net::Ipv4Addr::LOCALHOST
        };
        (ip, port)
    }
}

thread_local! {
    /// The running server (UI thread).
    static SERVER: RefCell<Option<(http_server::Server, ApiConfig)>> = const { RefCell::new(None) };
}

/// The server runs: the running-game hooks record the game.
static SERVING: AtomicBool = AtomicBool::new(false);
/// A game runs (the UI thread waits for it).
static GAME_RUNNING: AtomicBool = AtomicBool::new(false);
/// The running game (`FileData::GetRunningGame`).
static RUNNING_GAME: Mutex<Option<Arc<RunningGame>>> = Mutex::new(None);
/// The save state to launch the running game from once it ended.
static RESTART: Mutex<Option<Restart>> = Mutex::new(None);

/// Starts the web API if the settings ask for it (Batocera's
/// `HttpServerThread httpServer(&window)` in `main`). Called once the
/// systems are loaded, on the UI thread.
pub fn start() {
    if let Some(config) = ApiConfig::from_settings() {
        start_with(config, port());
    }
}

/// The port to listen on: [`PORT`], any free one in the unit tests.
fn port() -> u16 {
    if cfg!(test) { 0 } else { PORT }
}

/// Starts the server with `config` on `port` (0: any free port, for the
/// tests). Returns the address it listens on.
pub fn start_with(config: ApiConfig, port: u16) -> Option<std::net::SocketAddr> {
    stop();
    let handler = http_api::handler(window::ui_thread(), config.clone());
    match http_server::Server::start(config.bind_address(port), handler) {
        Ok(server) => {
            let addr = server.local_addr();
            SERVING.store(true, Ordering::Release);
            SERVER.with_borrow_mut(|s| *s = Some((server, config)));
            Some(addr)
        }
        Err(e) => {
            log::error!("HttpServer : cannot listen on port {port}: {e}");
            None
        }
    }
}

/// Stops the web API (at exit, or when the settings turn it off). Joins
/// the server thread.
pub fn stop() {
    let server = SERVER.with_borrow_mut(Option::take);
    if let Some((server, _)) = server {
        SERVING.store(false, Ordering::Release);
        server.stop();
        *lock_running() = None;
    }
}

/// Whether the server runs and is open to the network.
#[must_use]
pub fn is_public() -> bool {
    SERVER.with_borrow(|s| s.as_ref().is_some_and(|(_, c)| c.public))
}

/// Whether the server runs.
#[cfg(test)]
pub fn is_running() -> bool {
    SERVER.with_borrow(Option::is_some)
}

/// Applies changed settings: starts, stops or restarts the server (the
/// menu rows; Batocera asks for a reboot instead).
pub fn apply_settings() {
    let wanted = ApiConfig::from_settings();
    let current = SERVER.with_borrow(|s| s.as_ref().map(|(_, c)| c.clone()));
    if wanted == current {
        return;
    }
    match wanted {
        Some(config) => {
            start_with(config, port());
        }
        None => stop(),
    }
}

fn lock_running() -> std::sync::MutexGuard<'static, Option<Arc<RunningGame>>> {
    RUNNING_GAME.lock().unwrap_or_else(PoisonError::into_inner)
}

/// To call when a game starts (`FileData::launchGame`, before the UI
/// thread waits for it): `/runningGame` answers with it, and the requests
/// needing the UI thread are refused until [`on_game_end`]. One atomic
/// load while the API is off.
pub fn on_game_start(game: &FileDataRef) {
    if !SERVING.load(Ordering::Acquire) {
        return;
    }
    let json = http_api::game_json(game, false);
    *lock_running() = Some(Arc::new(RunningGame::new(game, json)));
    set_restart(None);
    GAME_RUNNING.store(true, Ordering::Release);
}

/// To call when the game has ended (`FileData::launchGame`).
pub fn on_game_end() {
    if !GAME_RUNNING.swap(false, Ordering::AcqRel) {
        return;
    }
    *lock_running() = None;
}

/// Whether a game runs.
pub fn game_running() -> bool {
    GAME_RUNNING.load(Ordering::Acquire)
}

/// The running game, if any.
#[must_use]
pub fn running_game() -> Option<Arc<RunningGame>> {
    lock_running().clone()
}

fn set_restart(restart: Option<Restart>) -> Option<Restart> {
    let mut slot = RESTART.lock().unwrap_or_else(PoisonError::into_inner);
    std::mem::replace(&mut *slot, restart)
}

/// `FileData::restartRunningGameAtState`: the running game will be
/// launched again from its state `slot` once it ended ([`restart_game`]);
/// the caller ends it.
///
/// # Errors
///
/// No game runs, it has no such state, or its core cannot load one.
pub fn restart_at_state(slot: i32) -> Result<(), LoadError> {
    let game = running_game().ok_or(LoadError::NoSuchState)?;
    set_restart(Some(game.restart_at(slot)?));
    Ok(())
}

/// To call once a game has ended and its states were listed again
/// (`FileData::launchGame`): launches it from the state a client asked for.
pub fn restart_game(game: &FileDataRef) {
    if let Some(restart) = set_restart(None) {
        restart.launch(game);
    }
}

#[cfg(test)]
mod tests;
