//! Batocera's netplay launch (feature R3 of the Batocera inventory), on a
//! Batocera installation only (not in RetroPie ES).
//!
//! Re-implemented from the behavior of Batocera 43.1's `LaunchGameOptions`
//! (`FileData.h`), `FileData::isNetplaySupported`, the netplay part of
//! `FileData::getlaunchCommand`, `SystemData::isNetplayActivated` and the
//! netplay rules of `ViewController::launch`:
//!
//! * a game is launched in one of four modes: no netplay, hosting
//!   (`SERVER`, `-netplaymode host`), joining (`CLIENT`) or watching
//!   (`SPECTATOR`) a game at an address, port and relay session, given to
//!   Batocera's `emulatorlauncher` through `%NETPLAY%` (added to the
//!   command when the core declares netplay but the command lacks it);
//! * joining with another core than the game's switches to the emulator
//!   that has it (`-emulator` / `-core` added when the command lacks
//!   them);
//! * every launch with `global.netplay` on, an address and a game whose
//!   core supports netplay hosts a lobby when AUTOMATICALLY CREATE LOBBY
//!   (`NetPlayAutomaticallyCreateLobby`) is on; netplay is off for the
//!   others.
//!
//! The options of the launch under way are held in [`set_pending`] while
//! the command is built (the view controller's launch sets them right
//! before `FileData::launch_game`), as the save states do.
//!
//! Off a Batocera installation nothing here runs: `%NETPLAY%` stays empty
//! and no game supports netplay.
//!
//! Batocera bugs fixed:
//! * the lobby's address, relay session and password went into the shell
//!   command as they came from the Internet: a value with other characters
//!   than letters, digits, `.`, `:`, `_` and `-` is quoted for the shell;
//! * watching a game kept the game's core, where joining switches to the
//!   host's: RetroArch refuses a spectator with another core, so watching
//!   switches too.

use std::cell::RefCell;

use super::{FileData, FileType, Piece};
use crate::app::api_system::{self, NOT_CONNECTED};
use crate::app::custom_features;
use crate::app::system_data::{self, SystemData};
use crate::core::{installation, settings, system_conf};

/// Batocera's `NetPlayMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NetPlayMode {
    #[default]
    Disabled,
    Client,
    Server,
    Spectator,
}

/// The netplay part of Batocera's `LaunchGameOptions`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchGameOptions {
    pub net_play_mode: NetPlayMode,
    pub ip: String,
    pub port: i32,
    /// The relay server's session (`mitm_session`).
    pub session: String,
    /// The host's core (joining).
    pub core: String,
    pub netplay_client_password: String,
}

/// `global.netplay` on a Batocera installation.
pub fn is_enabled() -> bool {
    installation::is_batocera() && system_conf::get_bool("global.netplay", false)
}

/// `SystemData::isNetplayActivated()`: a system supports netplay
/// (Batocera installation only).
pub fn is_activated() -> bool {
    installation::is_batocera()
        && system_data::system_vector()
            .iter()
            .any(|s| s.is_netplay_supported())
}

/// The system view's and the menus' test (Batocera's `netPlay`):
/// `isNetplayActivated() && global.netplay`.
pub fn is_available() -> bool {
    is_enabled() && is_activated()
}

/// Whether the core `core` of `emulator` declares netplay: its
/// `es_features.cfg` features, else its `netplay="true"` attribute (as
/// [`SystemData::is_netplay_supported`]).
fn core_supports_netplay(system: &SystemData, emulator: &str, core: &str) -> bool {
    let Some(emul) = system.get_emulators().iter().find(|e| e.name == emulator) else {
        return false;
    };
    let Some(c) = emul.cores.iter().find(|c| c.name == core) else {
        return false;
    };
    match custom_features::get() {
        Some(catalog) => catalog
            .flags_for(system.get_name(), emulator, core)
            .1
            .contains(custom_features::Flags::NETPLAY),
        None => c.netplay,
    }
}

/// `FileData::isNetplaySupported()`: `global.netplay` on (Batocera
/// installation), a game whose emulator and core declare netplay, or,
/// without `es_features.cfg`, whose command has `%NETPLAY%`.
pub fn is_netplay_supported(game: &FileData) -> bool {
    if !is_enabled() {
        return false;
    }
    let file = game.source();
    if file.get_type() != FileType::Game {
        return false;
    }
    let system = file.get_system();
    let emulator = game.get_emulator(true);
    let core = game.get_core(true);

    if custom_features::get().is_none()
        && system
            .get_launch_command(&emulator, &core)
            .contains("%NETPLAY%")
    {
        return true;
    }
    core_supports_netplay(&system, &emulator, &core)
}

/// `ViewController::launch`'s netplay rules: no netplay without
/// `global.netplay`, an address or a game supporting it; a lobby hosted
/// when AUTOMATICALLY CREATE LOBBY is on. Always off elsewhere than on a
/// Batocera installation.
pub fn resolve_launch_options(game: &FileData, options: LaunchGameOptions) -> LaunchGameOptions {
    let mut options = options;
    if !installation::is_batocera() {
        return LaunchGameOptions::default();
    }
    if !system_conf::get_bool("global.netplay", false)
        || api_system::get_ip_address() == NOT_CONNECTED
        || !is_netplay_supported(game)
    {
        options.net_play_mode = NetPlayMode::Disabled;
    } else if options.net_play_mode == NetPlayMode::Disabled
        && settings::get_bool("NetPlayAutomaticallyCreateLobby")
    {
        options.net_play_mode = NetPlayMode::Server;
    }
    options
}

thread_local! {
    /// The options of the launch under way: the game's path and them.
    static PENDING: RefCell<Option<(String, LaunchGameOptions)>> = const { RefCell::new(None) };
}

/// The options of the launch of `game` about to run (cleared by
/// [`clear_pending`] once it returned).
pub fn set_pending(game: &FileData, options: LaunchGameOptions) {
    PENDING.with(|p| *p.borrow_mut() = Some((game.get_path().to_owned(), options)));
}

/// Forgets the launch options.
pub fn clear_pending() {
    PENDING.with(|p| p.borrow_mut().take());
}

/// The options of the launch of the game at `path` (no netplay when none
/// were set for it).
pub(crate) fn pending_for(path: &str) -> LaunchGameOptions {
    PENDING.with(|p| {
        p.borrow()
            .as_ref()
            .filter(|(p, _)| p == path)
            .map(|(_, o)| o.clone())
            .unwrap_or_default()
    })
}

/// The emulator and core a joining (or watching) launch switches to: the
/// host's core, when it is not the game's and an emulator of the system
/// has it.
pub(crate) fn forced_core(
    system: &SystemData,
    options: &LaunchGameOptions,
    core: &str,
) -> Option<(String, String)> {
    // Batocera bug fixed: only CLIENT switched (see the module docs)
    if !matches!(
        options.net_play_mode,
        NetPlayMode::Client | NetPlayMode::Spectator
    ) || options.core.is_empty()
        || core == options.core
    {
        return None;
    }
    system.get_emulators().iter().find_map(|em| {
        em.cores
            .iter()
            .any(|cr| cr.name == options.core)
            .then(|| (em.name.clone(), options.core.clone()))
    })
}

/// The command template completed for netplay: `-emulator %EMULATOR%` and
/// `-core %CORE%` when the core is forced and the command lacks them,
/// `%NETPLAY%` when netplay is on and the core supports it but the
/// command lacks it.
pub(crate) fn complete_command(
    template: String,
    options: &LaunchGameOptions,
    forced: bool,
    game: &FileData,
) -> String {
    let mut command = template;
    if forced {
        if !command.contains("%EMULATOR%") && !command.contains("-emulator") {
            command.push_str(" -emulator %EMULATOR%");
        }
        if !command.contains("%CORE%") && !command.contains("-core") {
            command.push_str(" -core %CORE%");
        }
    }
    if options.net_play_mode != NetPlayMode::Disabled
        && (forced || is_netplay_supported(game))
        && !command.contains("%NETPLAY%")
    {
        // Add command line parameter if the netplay option is defined at
        // <core netplay="true"> level
        command.push_str(" %NETPLAY%");
    }
    command
}

/// Batocera's application name (`ApiSystem::getApplicationName`, no
/// `about.info` on Batocera 43.1).
const APPLICATION_NAME: &str = "BATOCERA";

/// `global.netplay.nickname` set to `BATOCERA Player` when empty (every
/// launch command on a Batocera installation, as Batocera does).
pub(crate) fn ensure_nickname() {
    if system_conf::get("global.netplay.nickname").is_empty() {
        system_conf::set(
            "global.netplay.nickname",
            &format!("{APPLICATION_NAME} Player"),
        );
        system_conf::save();
    }
}

/// The value of `%NETPLAY%`: `emulatorlauncher`'s netplay arguments,
/// joined by spaces as Batocera writes them.
///
/// Batocera bug fixed (SEC-7): the lobby's address, session and password
/// went into the command as is, so a host announcing `1.2.3.4;reboot` ran
/// `reboot`. The text stays Batocera's, with backslashes added where it
/// would not hold, or the launch is refused (`file_data::expand_command`).
pub(crate) fn argument_pieces(options: &LaunchGameOptions) -> Vec<Piece> {
    match options.net_play_mode {
        NetPlayMode::Client | NetPlayMode::Spectator => {
            let mode = if options.net_play_mode == NetPlayMode::Spectator {
                "spectator"
            } else {
                "client"
            };
            let mut pieces = vec![
                Piece::literal(format!(
                    "-netplaymode {mode} -netplayport {} -netplayip ",
                    options.port
                )),
                Piece::raw(options.ip.clone()),
            ];
            // mitm_session: Should inject this into retroarch ->
            // --mitm-session=ID
            if !options.session.is_empty() {
                pieces.extend([
                    Piece::literal(" -netplaysession "),
                    Piece::raw(options.session.clone()),
                ]);
            }
            if !options.netplay_client_password.is_empty() {
                pieces.extend([
                    Piece::literal(" -netplaypass "),
                    Piece::raw(options.netplay_client_password.clone()),
                ]);
            }
            pieces
        }
        NetPlayMode::Server => vec![Piece::literal("-netplaymode host")],
        NetPlayMode::Disabled => Vec::new(),
    }
}

/// Batocera's text of [`argument_pieces`].
#[cfg(test)]
pub(crate) fn argument(options: &LaunchGameOptions) -> String {
    super::PlaceholderValue::pieces(argument_pieces(options)).text()
}

#[cfg(test)]
mod tests;
