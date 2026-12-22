//! The synchronization's thread and what the screens see of it
//! (Batocera's `RommSync` as the menus use it).
//!
//! A synchronization runs when the user asks for one, when a server is
//! paired, when a setting needs it, and once at the start when a server
//! is paired. The one at the start is silent: a server that is away is a
//! line in the log and in SYNC STATUS, and nothing asks again until the
//! user does (Batocera retries five times, ten seconds apart).
//!
//! The thread has the lowest priority and ends with its work. It waits
//! while a game runs. The lists are not reloaded by it: a message says the
//! library changed, and the games come with APPLY LIBRARY CHANGES or the
//! next start, as on Batocera.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use super::client::{Client, Error};
use super::config::Config;
use super::sync::{Progress, Summary, Sync};
use super::{cache, sync};
use crate::app::system_data::SystemData;
use crate::core::components::async_notification_component::AsyncNotificationHandle;
use crate::core::locale::{self, tr};
use crate::core::window::{self, UiThread};

/// The icon of the card and of the messages.
const ICON: &str = "\u{F0C2} ";

#[derive(Default)]
struct State {
    running: bool,
    /// Asked for while one runs: another follows (`true`: a full one).
    again: Option<bool>,
    /// By the user.
    paused: bool,
    /// While a game runs.
    in_game: bool,
    /// The end of the last one, empty when it succeeded.
    status: String,
}

static STATE: Mutex<State> = Mutex::new(State {
    running: false,
    again: None,
    paused: false,
    in_game: false,
    status: String::new(),
});
/// Signaled when the thread may go on, and when it ends.
static CHANGED: Condvar = Condvar::new();
static CANCEL: AtomicBool = AtomicBool::new(false);

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn is_running() -> bool {
    state().running
}

pub fn is_paused() -> bool {
    state().paused
}

/// Pauses the synchronization, or lets it go on.
pub fn set_paused(paused: bool) {
    let mut s = state();
    s.paused = paused && s.running;
    drop(s);
    CHANGED.notify_all();
}

/// Cancels the synchronization; what it had received is dropped.
pub fn cancel() {
    let mut s = state();
    if s.running {
        CANCEL.store(true, Ordering::Relaxed);
        s.again = None;
        s.paused = false;
    }
    drop(s);
    CHANGED.notify_all();
}

/// Cancels the synchronization and waits for its end (the server changes):
/// at most the time of a request, for a worker thread.
pub fn stop() {
    cancel();
    let mut s = state();
    while s.running {
        s = CHANGED.wait(s).unwrap_or_else(PoisonError::into_inner);
    }
}

/// A game starts (`true`) or ended: the thread leaves it the CPU and the
/// network.
pub fn set_in_game(in_game: bool) {
    state().in_game = in_game;
    CHANGED.notify_all();
}

/// Waits while paused or in a game.
fn wait() {
    let mut s = state();
    while (s.paused || s.in_game) && !CANCEL.load(Ordering::Relaxed) {
        s = CHANGED.wait(s).unwrap_or_else(PoisonError::into_inner);
    }
}

/// SYNC STATUS.
pub fn status(url: &str) -> String {
    {
        let s = state();
        if s.running {
            return if s.paused {
                tr("PAUSED").to_owned()
            } else {
                tr("SYNCHRONIZING...").to_owned()
            };
        }
        if !s.status.is_empty() {
            return s.status.clone();
        }
    }
    let last = sync::read_state(url);
    if last.mapping.is_empty() {
        return tr("NEVER").to_owned();
    }
    let games = locale::fmt(tr("{} GAMES"), &[&last.games]);
    if last.last_sync.is_empty() {
        // synchronized with a clock that was not set
        games
    } else {
        format!("{} - {games}", last.last_sync)
    }
}

/// Starts a synchronization on the UI thread's behalf; `false` when one
/// runs (another follows it then) or when no server is paired.
pub fn request(full: bool) -> bool {
    start(full, false)
}

/// The one at the start: nothing when no server is paired or SYNCHRONIZE
/// AT START is off (one setting read when the integration is off).
pub fn start_up() {
    if super::config::is_enabled() && super::config::syncs_at_start() {
        start(false, true);
    }
}

fn start(full: bool, silent: bool) -> bool {
    if !Config::load().is_usable() {
        return false;
    }
    let mut s = state();
    if s.running {
        s.again = Some(full || s.again == Some(true));
        return false;
    }
    s.running = true;
    s.paused = false;
    s.status.clear();
    CANCEL.store(false, Ordering::Relaxed);
    let ui = window::ui_thread();
    let spawned = std::thread::Builder::new()
        .name("romm-sync".to_owned())
        .spawn(move || {
            let _end = End;
            let _ = rustix::process::setpriority_process(None, 19);
            let (mut full, mut silent) = (full, silent);
            loop {
                run(full, silent, &ui);
                let mut s = state();
                let Some(again) = s.again.take() else {
                    // (under the lock: the next request starts a thread)
                    s.running = false;
                    break;
                };
                (full, silent) = (again, false);
            }
        });
    if let Err(e) = spawned {
        log::error!("RomM: cannot start the synchronization: {e}");
        s.running = false;
        return false;
    }
    true
}

/// Whatever happens to the thread, it is no longer running.
struct End;

impl Drop for End {
    fn drop(&mut self) {
        let mut s = state();
        s.running = false;
        s.paused = false;
        drop(s);
        CHANGED.notify_all();
    }
}

/// The progress card, shown with the first progress: a server that is away
/// shows nothing.
struct Card<'a> {
    ui: &'a UiThread,
    handle: Mutex<Option<AsyncNotificationHandle>>,
}

impl Card<'_> {
    fn show(&self, text: &str, done: usize, total: usize) {
        let mut handle = self.handle.lock().unwrap_or_else(PoisonError::into_inner);
        let card = handle.get_or_insert_with(|| {
            let card = self.ui.create_async_notification(true);
            card.update_title(&format!("{ICON}{}", tr("ROMM LIBRARY")));
            card
        });
        let percent = (done.min(total) * 100)
            .checked_div(total)
            .map_or(-1, |p| i32::try_from(p).unwrap_or(100));
        card.update_percent(percent);
        card.update_text(text, "");
    }
}

impl Drop for Card<'_> {
    fn drop(&mut self) {
        let handle = self
            .handle
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(card) = handle.take() {
            card.close();
        }
    }
}

fn run(full: bool, silent: bool, ui: &UiThread) {
    let config = Config::load();
    if !config.is_usable() {
        return;
    }
    let systems = SystemData::known_systems();
    let card = Card {
        ui,
        handle: Mutex::new(None),
    };
    let client = Client::of(&config);
    let result = Sync {
        config: &config,
        systems: &systems,
        mister: crate::app::mister::framebuffer::is_mister(),
        cancel: &CANCEL,
        progress: &|p| {
            let Progress::Games(done, total) = p;
            // (an update of a few games is not worth a card)
            if total > 0 || done > 100 {
                card.show(&locale::fmt(tr("{} GAMES"), &[&done]), done, total);
            }
        },
        wait: &wait,
        client: Client::of(&config),
    }
    .run(full);
    let message = |text: &str| ui.display_notification_message(&format!("{ICON}{text}"), -1);
    let reached = result.is_ok();
    let status = match result {
        Ok(summary) => {
            let (added, removed) = (summary.added, summary.removed);
            if added + removed + summary.updated > 0 {
                message(&format!(
                    "{} (+{added} / -{removed})",
                    tr("ROMM LIBRARY UPDATED")
                ));
            } else if summary.collections_changed {
                message(tr("ROMM COLLECTIONS UPDATED"));
            }
            let media = cache::update(
                &config,
                &systems,
                &client,
                &CANCEL,
                &wait,
                &|done, total| {
                    card.show(tr("DOWNLOADING MEDIA"), done, total);
                },
            );
            match media {
                Ok(n) => {
                    if n > 0 {
                        message(&format!("{} ({n})", tr("ROMM MEDIA DOWNLOADED")));
                    }
                    incomplete(&summary)
                }
                Err(e) => ended(&e),
            }
        }
        Err(e) => {
            log::warn!("RomM: synchronization: {}", e.message());
            let status = ended(&e);
            if !silent && e != Error::Cancelled {
                message(&status);
            }
            status
        }
    };
    state().status = status;
    if reached {
        // what was played while the server was away
        ui.post(super::saves::send_waiting);
    }
    super::play_sessions::flush(&config, &CANCEL);
}

fn ended(e: &Error) -> String {
    if *e == Error::Cancelled {
        tr("SYNCHRONIZATION CANCELLED").to_owned()
    } else {
        format!("{}: {}", tr("SYNCHRONIZATION FAILED"), e.message())
    }
}

fn incomplete(summary: &Summary) -> String {
    if summary.failed.is_empty() {
        return String::new();
    }
    format!(
        "{}: {}",
        tr("SYNCHRONIZATION INCOMPLETE"),
        summary.failed.join(", ")
    )
}
