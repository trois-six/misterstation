//! Batocera's netplay launch (feature R3 of the Batocera inventory), on a
//! Batocera installation and in plain ES mode (not in RetroPie ES, never on
//! a MiSTer).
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
//! **Plain ES mode** (neither a Batocera installation nor a MiSTer: a
//! RetroPie or generic Linux desktop, the owner's decision of 2026-11-21):
//! the same settings, lobby and START A NETPLAY GAME, for the games whose
//! command starts RetroArch ([`launches_retroarch`]) or holds `%NETPLAY%`.
//! RetroArch gets the arguments Batocera's Windows build gives a
//! `retroarch.exe` command (`FileData::getlaunchCommand`'s `#if WIN32`
//! branch): `--host --port <port> --nick <name>` to host, `--connect <ip>
//! --port <port> --nick <name>` to join or watch ([`argument_pieces`]); a
//! RetroArch command without `%NETPLAY%` gets them at its end when nothing
//! follows RetroArch there ([`appends_to_retroarch`]). Another program
//! named by a command with `%NETPLAY%` gets Batocera's `emulatorlauncher`
//! arguments. Nothing changes while ENABLE NETPLAY (`global.netplay`) is
//! off: no game supports netplay, no system gets a CRC index for it, no
//! nickname is written, `%NETPLAY%` is empty.
//!
//! On a MiSTer nothing here runs: `%NETPLAY%` stays empty and no game
//! supports netplay.
//!
//! Batocera bugs fixed:
//! * the lobby's address, relay session and password went into the shell
//!   command as they came from the Internet: a value with other characters
//!   than letters, digits, `.`, `:`, `_` and `-` is quoted for the shell;
//! * watching a game kept the game's core, where joining switches to the
//!   host's: RetroArch refuses a spectator with another core, so watching
//!   switches too;
//! * RetroArch's arguments (Windows build): the nickname went unquoted, so
//!   the default `BATOCERA Player` gave RetroArch `Player` as the content to
//!   load: it is written as `%GAMENAME%` is (between double quotes when it
//!   has a space); an empty `global.netplay.port` gave `--port --nick`,
//!   RetroArch then reading `--nick` as the port: `--port` is left out
//!   (RetroArch's own port); joining through a relay server lost the
//!   relay's session (Batocera's own comment: "Should inject this into
//!   retroarch -> --mitm-session=ID"): `--mitm-session <id>` is added.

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

/// Plain ES mode: neither a Batocera installation nor a MiSTer.
#[must_use]
pub fn is_es_mode() -> bool {
    api_system::is_plain_es_mode()
}

/// Netplay exists here: a Batocera installation or plain ES mode (never on
/// a MiSTer).
#[must_use]
pub fn is_offered() -> bool {
    installation::is_batocera() || is_es_mode()
}

/// `global.netplay` on a Batocera installation or in plain ES mode.
pub fn is_enabled() -> bool {
    is_offered() && system_conf::get_bool("global.netplay", false)
}

/// `SystemData::isNetplayActivated()`: a system supports netplay (on a
/// Batocera installation); in plain ES mode, a game system's command
/// starts RetroArch or holds `%NETPLAY%` (whether netplay is on or not:
/// NETPLAY SETTINGS is where it is turned on).
pub fn is_activated() -> bool {
    if installation::is_batocera() {
        return system_data::system_vector()
            .iter()
            .any(|s| s.is_netplay_supported());
    }
    is_es_mode()
        && system_data::system_vector().iter().any(|s| {
            s.is_game_system()
                && command_takes_netplay(
                    &s.get_launch_command(&s.get_emulator(true), &s.get_core(true)),
                )
        })
}

/// Whether a word of a command names RetroArch: its file name, in lower
/// case, is `retroarch`, `retroarch.exe`, a RetroArch AppImage
/// (`retroarch*.appimage`) or the Flatpak's `org.libretro.retroarch`.
fn names_retroarch(word: &str) -> bool {
    let name = word.rsplit('/').next().unwrap_or(word).to_ascii_lowercase();
    name == "retroarch"
        || name == "retroarch.exe"
        || name == "org.libretro.retroarch"
        || (name.starts_with("retroarch") && name.ends_with(".appimage"))
}

/// The words of `template` as the shell splits them (quotes and
/// backslashes taken away: an inner shell's quoted script is one word), and
/// whether the template is a single command: no `;`, `&`, `|`, new line or
/// substitution outside single quotes (`>&` and `&>` redirections
/// allowed), its quotes closed.
fn read_words(template: &str) -> (Vec<String>, bool) {
    let bytes = template.as_bytes();
    let mut words = Vec::new();
    let mut word: Option<Vec<u8>> = None;
    let (mut single, mut double, mut simple) = (false, false, true);
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if !single && !double && b.is_ascii_whitespace() {
            words.extend(
                word.take()
                    .map(|w| String::from_utf8_lossy(&w).into_owned()),
            );
            simple &= b != b'\n';
            i += 1;
            continue;
        }
        let w = word.get_or_insert_with(Vec::new);
        match b {
            b'\'' if !double => single = !single,
            b'"' if !single => double = !double,
            b'\\' if !single => {
                i += 1;
                w.extend(bytes.get(i));
            }
            _ => {
                if !single {
                    simple &= match b {
                        b';' | b'|' => double,
                        b'`' => false,
                        b'$' => bytes.get(i + 1) != Some(&b'('),
                        b'&' => {
                            double
                                || (i > 0 && matches!(bytes[i - 1], b'>' | b'<'))
                                || bytes.get(i + 1) == Some(&b'>')
                        }
                        _ => true,
                    };
                }
                w.push(b);
            }
        }
        i += 1;
    }
    words.extend(word.map(|w| String::from_utf8_lossy(&w).into_owned()));
    (words, simple && !single && !double)
}

/// Plain ES mode: whether `template` starts RetroArch, the test of
/// Batocera's Windows build (`retroarch.exe` in the command) for every
/// platform: a word of the template names it ([`names_retroarch`]). Read
/// in the template, not in the expanded command (Batocera's), so that a
/// ROM's path never counts.
#[must_use]
pub fn launches_retroarch(template: &str) -> bool {
    read_words(template).0.iter().any(|w| names_retroarch(w))
}

/// Plain ES mode: whether RetroArch's arguments can go at the end of
/// `template`: it starts RetroArch ([`launches_retroarch`]: not the quoted
/// script of an inner shell, one word then) and is a single command
/// ([`read_words`]). Otherwise the template places `%NETPLAY%` itself.
#[must_use]
pub fn appends_to_retroarch(template: &str) -> bool {
    let (words, simple) = read_words(template);
    simple && words.iter().any(|w| names_retroarch(w))
}

/// Plain ES mode: a game launched by `template` can play over the network:
/// it holds `%NETPLAY%`, or RetroArch's arguments can go at its end.
#[must_use]
pub fn command_takes_netplay(template: &str) -> bool {
    template.contains("%NETPLAY%") || appends_to_retroarch(template)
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
/// without `es_features.cfg`, whose command has `%NETPLAY%`. In plain ES
/// mode, `global.netplay` on and a game whose command takes netplay
/// ([`command_takes_netplay`]).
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

    if !installation::is_batocera() {
        return command_takes_netplay(&system.get_launch_command(&emulator, &core));
    }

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
/// when AUTOMATICALLY CREATE LOBBY is on. Always off on a MiSTer.
pub fn resolve_launch_options(game: &FileData, options: LaunchGameOptions) -> LaunchGameOptions {
    let mut options = options;
    if !is_offered() {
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
/// command lacks it. In plain ES mode, only `%NETPLAY%`, at the end of a
/// RetroArch command that takes it there ([`appends_to_retroarch`]): the
/// emulator and core switched to are in the command's own placeholders.
pub(crate) fn complete_command(
    template: String,
    options: &LaunchGameOptions,
    forced: bool,
    game: &FileData,
) -> String {
    let mut command = template;
    if !installation::is_batocera() {
        if options.net_play_mode != NetPlayMode::Disabled
            && !command.contains("%NETPLAY%")
            && appends_to_retroarch(&command)
        {
            command.push_str(" %NETPLAY%");
        }
        return command;
    }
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

/// The command template of a launch of `source` with its netplay part
/// (`FileData::getlaunchCommand`'s): the pending options (none for the
/// startup game's stored command, nor in plain ES mode with netplay off),
/// `emulator` and `core` switched to the host's when joining, the
/// template completed ([`complete_command`]) and the nickname set. Also
/// whether `%NETPLAY%` takes RetroArch's arguments (plain ES mode, a
/// RetroArch command).
pub(crate) fn launch_template(
    system: &SystemData,
    source: &FileData,
    include_controllers: bool,
    emulator: &mut String,
    core: &mut String,
) -> (String, LaunchGameOptions, bool) {
    let batocera = installation::is_batocera();
    let options = if include_controllers && (batocera || is_enabled()) {
        pending_for(source.get_path())
    } else {
        LaunchGameOptions::default()
    };
    let forced = forced_core(system, &options, core);
    if let Some((e, c)) = &forced {
        emulator.clone_from(e);
        core.clone_from(c);
    }
    let mut template = system.get_launch_command(emulator, core);
    // plain ES mode (netplay on): RetroArch's arguments for a RetroArch
    // command (Batocera's Windows build); nothing done while netplay is off
    let es_netplay = !batocera && options.net_play_mode != NetPlayMode::Disabled;
    let retroarch = es_netplay && launches_retroarch(&template);
    if batocera || es_netplay {
        template = complete_command(template, &options, forced.is_some(), source);
        ensure_nickname();
    }
    (template, options, retroarch)
}

/// Batocera's application name (`ApiSystem::getApplicationName`, no
/// `about.info` on Batocera 43.1).
const APPLICATION_NAME: &str = "BATOCERA";

/// The application name of plain ES mode: the labels name MiSTerStation
/// where Batocera names itself.
const ES_MODE_APPLICATION_NAME: &str = "MISTERSTATION";

/// `global.netplay.nickname` set to `BATOCERA Player` when empty (every
/// launch command on a Batocera installation, as Batocera does; in plain
/// ES mode `MISTERSTATION Player`, and only for a netplay launch, so that
/// nothing is written while netplay is off).
pub(crate) fn ensure_nickname() {
    if system_conf::get("global.netplay.nickname").is_empty() {
        let name = if installation::is_batocera() {
            APPLICATION_NAME
        } else {
            ES_MODE_APPLICATION_NAME
        };
        system_conf::set("global.netplay.nickname", &format!("{name} Player"));
        system_conf::save();
    }
}

/// RetroArch's netplay arguments (Batocera's Windows build for a
/// `retroarch.exe` command), with the fixes of the module's documentation.
/// RetroArch has no argument to watch a game or give a password: watching
/// joins with `--connect` as Batocera's Windows build does (RetroArch's
/// own `netplay_start_as_spectator` setting decides), and a password
/// stays RetroArch's own setting.
fn retroarch_pieces(options: &LaunchGameOptions) -> Vec<Piece> {
    let nick = || {
        [
            Piece::literal(" --nick "),
            Piece::name(system_conf::get("global.netplay.nickname")),
        ]
    };
    match options.net_play_mode {
        NetPlayMode::Client | NetPlayMode::Spectator => {
            let mut pieces = vec![
                Piece::literal("--connect "),
                Piece::raw(options.ip.clone()),
                Piece::literal(format!(" --port {}", options.port)),
            ];
            pieces.extend(nick());
            // Batocera bug fixed: the relay's session was lost
            if !options.session.is_empty() {
                pieces.extend([
                    Piece::literal(" --mitm-session "),
                    Piece::raw(options.session.clone()),
                ]);
            }
            pieces
        }
        NetPlayMode::Server => {
            let mut pieces = vec![Piece::literal("--host")];
            let port = system_conf::get("global.netplay.port");
            // Batocera bug fixed: an empty port gave `--port --nick`
            if !port.is_empty() {
                pieces.extend([Piece::literal(" --port "), Piece::raw(port)]);
            }
            pieces.extend(nick());
            pieces
        }
        NetPlayMode::Disabled => Vec::new(),
    }
}

/// The value of `%NETPLAY%`: `emulatorlauncher`'s netplay arguments,
/// joined by spaces as Batocera writes them; RetroArch's
/// ([`retroarch_pieces`]) when `retroarch` (plain ES mode, a template
/// starting RetroArch).
///
/// Batocera bug fixed (SEC-7): the lobby's address, session and password
/// went into the command as is, so a host announcing `1.2.3.4;reboot` ran
/// `reboot`. The text stays Batocera's, with backslashes added where it
/// would not hold, or the launch is refused (`file_data::expand_command`).
pub(crate) fn argument_pieces(options: &LaunchGameOptions, retroarch: bool) -> Vec<Piece> {
    if retroarch {
        return retroarch_pieces(options);
    }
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
    super::PlaceholderValue::pieces(argument_pieces(options, false)).text()
}

#[cfg(test)]
mod tests;
