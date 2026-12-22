//! What the web API tells about the running game beyond `/runningGame`
//! (upstream 292e9dcf, fbea5d9e, e90d184e, 95ece2a6): its save states,
//! loading one, and the account's RetroAchievements progress on it.
//!
//! Batocera reads its game list from the server's threads. Here the
//! library belongs to the UI thread, which waits for the game: what the
//! routes need is copied when the game starts ([`RunningGame::new`], only
//! while the API is served) and read by the server thread. At the launch,
//! no folder is listed and nothing is asked of the network: the folders
//! are listed at each request, the progress is asked of
//! retroachievements.org at most once a minute and only while a client
//! asks for it.
//!
//! * **Emulators**: Batocera's behavior: the game is ended, then launched
//!   again from the state.
//! * **MiSTer**: the states Main_MiSTer keeps for the game's core. Loading
//!   one ends the game (the menu core is loaded) and launches it again,
//!   the core's load-state shortcut typed once it runs, for the cores
//!   whose shortcut is known. The achievements are the account's progress
//!   on the site: a core earns some only with a Main_MiSTer that supports
//!   RetroAchievements.

use std::rc::Rc;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::json::Object;
use crate::app::file_data::FileDataRef;
use crate::app::retro_achievements::{self as ra, Account, Achievement, GameInfoAndUserProgress};
use crate::app::save_states::state::{SLOT_AUTO, SaveState};
use crate::app::save_states::{self, RunningStates};
use crate::core::locale::{self, tr};
use crate::core::utils::string_util;

/// The progress is asked of the site at most this often.
const REFRESH: Duration = Duration::from_mins(1);
/// How long a request waits for the site before it answers with what is
/// known (the answer then comes with a later request).
const SITE_WAIT: Duration = Duration::from_secs(3);
/// A state asked for is loaded when the game ends within this time: a game
/// that did not end when asked is not launched again hours later.
const RESTART_WITHIN: Duration = Duration::from_mins(1);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The running game, as the server thread sees it.
pub struct RunningGame {
    /// `/runningGame`'s answer.
    pub json: String,
    /// The game's save states; `None` when it has none to offer (its
    /// emulator keeps none, or hardcore achievements forbid loading one).
    states: Option<RunningStates>,
    /// Its achievements; `None` when they are not on for the game.
    achievements: Option<Arc<Achievements>>,
}

/// Why a state was not loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadError {
    NoSuchState,
    /// MiSTer: the core's load-state shortcut is not known.
    CoreCannotLoad,
}

/// The state to launch the game from when it ends.
#[derive(Debug, Clone, PartialEq)]
pub struct Restart {
    creation_date: crate::core::utils::time_util::TimeT,
    file_name: String,
    slot: i32,
    at: Instant,
}

impl RunningGame {
    /// Copies what the routes need (UI thread, before the game starts).
    #[must_use]
    pub fn new(game: &FileDataRef, json: String) -> Self {
        let achievements = Achievements::new(game);
        let hardcore = achievements
            .as_ref()
            .is_some_and(|a| a.hardcore && a.earned_here);
        Self {
            json,
            states: (!hardcore)
                .then(|| save_states::running_states(game))
                .flatten(),
            achievements: achievements.map(Arc::new),
        }
    }

    /// `getRunningGameSaveStates`: the newest first.
    #[must_use]
    pub fn states_json(&self) -> String {
        let mut out = String::from("[");
        for state in self.states.iter().flat_map(RunningStates::list) {
            if out.len() > 1 {
                out.push(',');
            }
            let title = if state.slot == SLOT_AUTO {
                tr("AUTO SAVE").to_owned()
            } else {
                format!("{} {}", tr("SLOT"), state.slot)
            };
            let mut o = Object::begin(&mut out);
            o.int("id", i64::from(state.slot));
            o.string("title", &title);
            o.string("subtitle", &state.creation_date_string());
            o.string("image", state.get_screen_shot());
            o.end();
        }
        out.push(']');
        out
    }

    /// `restartRunningGameAtState`: the state to launch again from; the
    /// caller ends the game.
    ///
    /// # Errors
    ///
    /// The game has no such state, or its core cannot load one.
    pub fn restart_at(&self, slot: i32) -> Result<Restart, LoadError> {
        let states = self.states.as_ref().ok_or(LoadError::NoSuchState)?;
        let state = states
            .list()
            .into_iter()
            .find(|s| s.slot == slot)
            .ok_or(LoadError::NoSuchState)?;
        if !states.can_load {
            return Err(LoadError::CoreCannotLoad);
        }
        Ok(Restart {
            creation_date: state.creation_date,
            file_name: state.file_name.clone(),
            slot,
            at: Instant::now(),
        })
    }

    /// `getRunningGameAchievements`: the earned ones first.
    #[must_use]
    pub fn achievements_json(&self) -> String {
        let mut out = String::from("[");
        if let Some(achievements) = &self.achievements {
            let info = achievements.progress();
            let earned = |a: &&Achievement| achievements.is_earned(a);
            let (first, rest): (Vec<_>, Vec<_>) = info.achievements.iter().partition(earned);
            for (list, earned) in [(first, true), (rest, false)] {
                for a in list {
                    if out.len() > 1 {
                        out.push(',');
                    }
                    let mut o = Object::begin(&mut out);
                    o.int("id", i64::from(string_util::to_integer(&a.id)));
                    o.string("title", a.title.trim());
                    o.string(
                        "subtitle",
                        &format!("{} {} - {}", a.points, tr("Points"), a.description),
                    );
                    o.string("image", &a.badge_url_for(earned));
                    o.end();
                }
            }
        }
        out.push(']');
        out
    }

    /// `getRunningGameAchievementsSummary`: empty without achievements.
    #[must_use]
    pub fn achievements_summary(&self) -> String {
        let Some(achievements) = &self.achievements else {
            return String::new();
        };
        let info = achievements.progress();
        let total = info.achievements.len();
        if total == 0 {
            return String::new();
        }
        let earned = info
            .achievements
            .iter()
            .filter(|a| achievements.is_earned(a))
            .count();
        let mut out = locale::fmt(
            tr("{}% ({} of {})"),
            &[&(earned * 100 / total), &earned, &total],
        );
        if achievements.hardcore {
            out.push_str(" - ");
            out.push_str(tr("HARDCORE MODE"));
        }
        out
    }
}

impl Restart {
    /// Launches `game`, which just ended, from the state asked for: the
    /// same date (an incremental layout renumbers its slots, which renames
    /// the files), else the same file (an auto save written again as the
    /// game ended), else the same slot (UI thread).
    pub fn launch(&self, game: &FileDataRef) {
        if self.at.elapsed() > RESTART_WITHIN {
            log::warn!("HttpServer : the game did not end when asked, its state is not loaded");
            return;
        }
        let Some(states) = save_states::running_states(game) else {
            return;
        };
        if let Some(state) = self.find(&states.list()) {
            save_states::launch_from(game, SaveState::clone(state));
        }
    }

    fn find<'a>(&self, states: &'a [Rc<SaveState>]) -> Option<&'a Rc<SaveState>> {
        let same_date = |s: &&Rc<SaveState>| s.creation_date == self.creation_date;
        let same_file = |s: &&Rc<SaveState>| s.file_name == self.file_name;
        let find = |test: &dyn Fn(&&Rc<SaveState>) -> bool| states.iter().find(|s| test(s));
        find(&|s| same_date(s) && same_file(s))
            .or_else(|| find(&same_date))
            .or_else(|| find(&same_file))
            .or_else(|| find(&|s| s.slot == self.slot))
    }
}

/// The account's progress on the running game.
struct Achievements {
    account: Account,
    game_id: i32,
    /// Only the hardcore unlocks count.
    hardcore: bool,
    /// The game earns them (not a MiSTer core whose Main_MiSTer cannot).
    earned_here: bool,
    progress: Mutex<Progress>,
}

#[derive(Default)]
struct Progress {
    /// When the site was last asked.
    asked: Option<Instant>,
    info: Arc<GameInfoAndUserProgress>,
}

impl Achievements {
    /// `isCheevosActive`: RetroAchievements on for the game, with a user
    /// name, on a system that has them.
    fn new(game: &FileDataRef) -> Option<Self> {
        let source = game.get_source_file_data();
        let on = |name: &str| source.get_current_game_setting(name) == "1";
        let account = Account::current();
        if account.user.is_empty() || !source.has_cheevos() || !on("retroachievements") {
            return None;
        }
        let game_id = source
            .metadata
            .borrow()
            .get_opt("cheevosId")
            .map_or(0, string_util::to_integer);
        Some(Self {
            account,
            game_id,
            hardcore: on("retroachievements.hardcore"),
            earned_here: !save_states::is_mister_game(&source)
                || ra::mister_unlock_support().is_some(),
            progress: Mutex::default(),
        })
    }

    /// A softcore unlock does not count in hardcore mode.
    fn is_earned(&self, a: &Achievement) -> bool {
        if self.hardcore {
            !a.date_earned_hardcore.is_empty()
        } else {
            a.is_earned()
        }
    }

    /// The progress known, asked again of the site when it is a minute old.
    /// Asked on a thread of its own, so that a slow site never holds the
    /// other requests for more than [`SITE_WAIT`]; a request that fails, or
    /// a machine without a network, keeps the last answer.
    fn progress(self: &Arc<Self>) -> Arc<GameInfoAndUserProgress> {
        let ask = {
            let mut progress = lock(&self.progress);
            let due = progress.asked.is_none_or(|at| at.elapsed() >= REFRESH);
            if due {
                progress.asked = Some(Instant::now());
            }
            due
        };
        if ask && !self.account.api_key.is_empty() && connected() {
            let (done, wait) = mpsc::sync_channel::<()>(1);
            let this = self.clone();
            let spawned = std::thread::Builder::new()
                .name("cheevos".to_owned())
                .spawn(move || {
                    let info = ra::get_game_info_and_user_progress(
                        &*ra::transport(),
                        &this.account,
                        this.game_id,
                    );
                    if info.id != 0 {
                        lock(&this.progress).info = Arc::new(info);
                    }
                    let _ = done.send(());
                });
            if spawned.is_ok() {
                let _ = wait.recv_timeout(SITE_WAIT);
            }
        }
        lock(&self.progress).info.clone()
    }
}

/// `setPolledContent`'s tag: changes with the content.
#[must_use]
pub fn etag(content: &str) -> String {
    format!("\"{:x}\"", md5::compute(content))
}

/// The slot in the body of `/runningGame/savestates/load`.
#[must_use]
pub fn slot_of(body: &str) -> Option<i32> {
    body.trim().parse().ok()
}

/// A JSON object with one message.
#[must_use]
pub fn message(text: &str) -> String {
    let mut out = String::new();
    let mut o = Object::begin(&mut out);
    o.string("msg", text);
    o.end();
    out
}

/// Whether the site can be asked (no file read, no request).
fn connected() -> bool {
    // the tests' transport needs no network
    cfg!(test) || crate::core::components::system_status::ip_address_connected()
}

#[cfg(test)]
mod tests;
