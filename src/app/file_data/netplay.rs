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
//! * the lobby's address, relay session and port went into the launch
//!   command as they came from the Internet (plain HTTP), so a room
//!   announcing `1.2.3.4 --appendconfig /tmp/x` added arguments to the
//!   emulator: a room whose address is not an address or a host name,
//!   whose port is not a port or whose relay session is not one is
//!   refused ([`are_options_usable`], and the lobby does not list it);
//!   what still reaches the command goes in as one word, quoted for the
//!   shell where it would not hold (SEC-13, SEC-7);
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

/// The longest address a room may announce (a host name's limit, RFC 1035).
const MAX_HOST_LEN: usize = 253;

/// The longest label of a host name (RFC 1035).
const MAX_LABEL_LEN: usize = 63;

/// The longest relay session a room may announce: RetroArch's
/// `mitm_session` is the base64 of a 12-byte identifier (16 characters),
/// kept in a 32-byte field.
const MAX_SESSION_LEN: usize = 31;

/// Whether `host` is an address a launch can hand an emulator: an IPv4 or
/// IPv6 address, or a host name (labels of letters, digits and `-`
/// separated by `.`, RFC 1123), within the length limits.
#[must_use]
pub fn is_valid_host(host: &str) -> bool {
    if host.is_empty() || host.len() > MAX_HOST_LEN {
        return false;
    }
    if host.parse::<std::net::IpAddr>().is_ok() {
        return true;
    }
    host.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= MAX_LABEL_LEN
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

/// Whether `session` is a relay session a launch can hand an emulator:
/// RetroArch's `mitm_session` shape (base64 characters), within
/// [`MAX_SESSION_LEN`].
#[must_use]
pub fn is_valid_session(session: &str) -> bool {
    !session.is_empty()
        && session.len() <= MAX_SESSION_LEN
        && session
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=' | b'-' | b'_'))
}

/// Whether `port` is a port a launch can hand an emulator (a non-zero
/// `u16`, as RetroArch reads it).
#[must_use]
pub fn is_valid_port(port: i32) -> bool {
    u16::try_from(port).is_ok_and(|p| p != 0)
}

/// Whether the options of a launch can be handed to the emulator: the
/// address, port and relay session of a room joined or watched are read
/// from the lobby (plain HTTP) or from a host answering on the LAN, so
/// any of them may hold anything; a room announcing a value an emulator
/// cannot be given is refused (SEC-13), as the lobby already refuses it
/// ([`crate::app::guis::gui_net_play::parse_lobby`]). Hosting and a game
/// without netplay take nothing from the network.
///
/// Batocera bug fixed (SEC-13): the lobby's values went into the launch
/// command as its arguments, so a room announcing the address
/// `1.2.3.4 --appendconfig /tmp/x` added arguments to RetroArch.
#[must_use]
pub fn are_options_usable(options: &LaunchGameOptions) -> bool {
    if !matches!(
        options.net_play_mode,
        NetPlayMode::Client | NetPlayMode::Spectator
    ) {
        return true;
    }
    if !is_valid_host(&options.ip) {
        log::error!("Netplay - refused: {:?} is not an address", options.ip);
        return false;
    }
    if !is_valid_port(options.port) {
        log::error!("Netplay - refused: {} is not a port", options.port);
        return false;
    }
    if !options.session.is_empty() && !is_valid_session(&options.session) {
        log::error!(
            "Netplay - refused: {:?} is not a relay session",
            options.session
        );
        return false;
    }
    true
}

/// The port a hosting launch announces (`global.netplay.port`), `None`
/// when the setting holds no port: `--port` is then left out (RetroArch's
/// own port).
fn host_port() -> Option<u16> {
    let port = system_conf::get("global.netplay.port");
    if port.is_empty() {
        return None;
    }
    match port.trim().parse::<u16>() {
        Ok(port) if port != 0 => Some(port),
        _ => {
            log::error!("Netplay - global.netplay.port: {port:?} is not a port");
            None
        }
    }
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
        // a `#` starting a word opens a comment: what follows it, an
        // appended `%NETPLAY%` included, is not read by the shell
        let word_start = word.is_none();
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
                        b'#' => double || !word_start,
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

/// Whether `template` can name RetroArch at all: every form
/// [`names_retroarch`] takes holds `retroarch`. Read without allocating,
/// so that a command that is not RetroArch's costs no word splitting:
/// the question is asked for each system every time a menu opens and
/// every time a theme reads `isNetplaySupported`.
fn may_name_retroarch(template: &str) -> bool {
    const NEEDLE: &[u8] = b"retroarch";
    template
        .as_bytes()
        .windows(NEEDLE.len())
        .any(|w| w.eq_ignore_ascii_case(NEEDLE))
}

/// Plain ES mode: whether `template` starts RetroArch, the test of
/// Batocera's Windows build (`retroarch.exe` in the command) for every
/// platform: a word of the template names it ([`names_retroarch`]). Read
/// in the template, not in the expanded command (Batocera's), so that a
/// ROM's path never counts.
#[must_use]
pub fn launches_retroarch(template: &str) -> bool {
    may_name_retroarch(template) && read_words(template).0.iter().any(|w| names_retroarch(w))
}

/// Plain ES mode: whether RetroArch's arguments can go at the end of
/// `template`: it starts RetroArch ([`launches_retroarch`]: not the quoted
/// script of an inner shell, one word then) and is a single command
/// ([`read_words`]). Otherwise the template places `%NETPLAY%` itself.
#[must_use]
pub fn appends_to_retroarch(template: &str) -> bool {
    if !may_name_retroarch(template) {
        return false;
    }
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
///
/// Netplay is also off for a room whose announced address, port or relay
/// session an emulator cannot be given ([`are_options_usable`], SEC-13):
/// the last barrier before a command, the lobby having refused such a
/// room already; the game then starts as a local game, as it does
/// without an address.
pub fn resolve_launch_options(game: &FileData, options: LaunchGameOptions) -> LaunchGameOptions {
    let mut options = options;
    if !is_offered() {
        return LaunchGameOptions::default();
    }
    if !system_conf::get_bool("global.netplay", false)
        || api_system::get_ip_address() == NOT_CONNECTED
        || !is_netplay_supported(game)
        // SEC-13: a room announcing a value an emulator cannot be given
        || !are_options_usable(&options)
    {
        // the address, port, session and core of a launch without netplay
        // are never read again: dropped, so that none of them can reach a
        // command
        options = LaunchGameOptions::default();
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
    let mut options = if include_controllers && (batocera || is_enabled()) {
        pending_for(source.get_path())
    } else {
        LaunchGameOptions::default()
    };
    // SEC-13: a room announcing a value an emulator cannot be given adds
    // nothing to the command, not even `%NETPLAY%`
    if !are_options_usable(&options) {
        options = LaunchGameOptions::default();
    }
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
                // SEC-13: checked ([`are_options_usable`]) and one word
                Piece::name(options.ip.clone()),
                Piece::literal(format!(" --port {}", options.port)),
            ];
            pieces.extend(nick());
            // Batocera bug fixed: the relay's session was lost
            if !options.session.is_empty() {
                pieces.extend([
                    Piece::literal(" --mitm-session "),
                    Piece::name(options.session.clone()),
                ]);
            }
            pieces
        }
        NetPlayMode::Server => {
            let mut pieces = vec![Piece::literal("--host")];
            // Batocera bug fixed: an empty port gave `--port --nick`
            // (SEC-13: a setting holding anything else than a port too)
            if let Some(port) = host_port() {
                pieces.push(Piece::literal(format!(" --port {port}")));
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
/// Batocera bug fixed (SEC-7, SEC-13): the lobby's address, session and
/// password went into the command as is, so a host announcing
/// `1.2.3.4;reboot` ran `reboot` and one announcing `1.2.3.4 --flag`
/// added arguments. A room announcing a value an emulator cannot be given
/// is refused ([`are_options_usable`]); what reaches the command keeps
/// Batocera's text, as one word, with backslashes added where it would
/// not hold, or the launch is refused (`file_data::expand_command`).
pub(crate) fn argument_pieces(options: &LaunchGameOptions, retroarch: bool) -> Vec<Piece> {
    // SEC-13: a room announcing a value an emulator cannot be given adds
    // no argument at all (the launch already refused it)
    if !are_options_usable(options) {
        return Vec::new();
    }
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
                // SEC-13: checked ([`are_options_usable`]) and one word
                Piece::name(options.ip.clone()),
            ];
            // mitm_session: Should inject this into retroarch ->
            // --mitm-session=ID
            if !options.session.is_empty() {
                pieces.extend([
                    Piece::literal(" -netplaysession "),
                    Piece::name(options.session.clone()),
                ]);
            }
            if !options.netplay_client_password.is_empty() {
                pieces.extend([
                    Piece::literal(" -netplaypass "),
                    // the user's own password, as `%GAMENAME%` is written
                    Piece::name(options.netplay_client_password.clone()),
                ]);
            }
            pieces
        }
        NetPlayMode::Server => vec![Piece::literal("-netplaymode host")],
        NetPlayMode::Disabled => Vec::new(),
    }
}

/// The launch command as the log shows it: the shell word after each
/// `-netplaypass ` written `***` (upstream 842be0bf; the password reaches
/// the command escaped or quoted, so the whole word is masked, not
/// Batocera's plain text of it).
pub(crate) fn mask_password(command: &str) -> std::borrow::Cow<'_, str> {
    const FLAG: &str = "-netplaypass ";
    if !command.contains(FLAG) {
        return std::borrow::Cow::Borrowed(command);
    }
    let mut out = String::with_capacity(command.len());
    let mut rest = command;
    while let Some(at) = rest.find(FLAG) {
        let (head, tail) = rest.split_at(at + FLAG.len());
        out.push_str(head);
        let end = shell_word_end(tail);
        if end > 0 {
            out.push_str("***");
        }
        rest = &tail[end..];
    }
    out.push_str(rest);
    std::borrow::Cow::Owned(out)
}

/// The byte length of the shell word `text` starts with (quotes and
/// backslashes as `sh` reads them).
fn shell_word_end(text: &str) -> usize {
    let (mut single, mut double, mut escaped) = (false, false, false);
    for (i, c) in text.char_indices() {
        if escaped {
            escaped = false;
        } else if single {
            single = c != '\'';
        } else if c == '\\' {
            escaped = true;
        } else if c == '"' {
            double = !double;
        } else if !double && c == '\'' {
            single = true;
        } else if !double && c.is_whitespace() {
            return i;
        }
    }
    text.len()
}

/// Batocera's text of [`argument_pieces`].
#[cfg(test)]
pub(crate) fn argument(options: &LaunchGameOptions) -> String {
    super::PlaceholderValue::pieces(argument_pieces(options, false)).text()
}

#[cfg(test)]
mod tests;
