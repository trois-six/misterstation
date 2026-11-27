//! The netplay lobby of a Batocera installation and of plain ES mode
//! (Batocera 43.1's `GuiNetPlay`, feature R2 of the Batocera inventory),
//! re-implemented from its behavior. Not part of RetroPie ES, never shown
//! on a MiSTer (`netplay::is_offered`).
//!
//! CONNECT TO NETPLAY lists the RetroArch games open to join: the rooms
//! of the libretro lobby (`global.netplay.lobby`, else
//! `http://lobby.libretro.com/list/`) and the hosts of the local network
//! answering RetroArch's discovery broadcast (`RANQ` on the netplay port,
//! `RANS` answers, for 20 seconds). Each room is matched to a game of a
//! system supporting netplay: by the netplay CRC32 of its content (the
//! `crc32` metadata, see the hasher), else by its name (with a core of the
//! room's on the system), a game found by name getting its CRC32 computed.
//! A row shows the game (name, system, image), the host (name, country,
//! frontend), the core and RetroArch versions, whether the ROM is the same
//! one, whether the core is missing here, and a lock for a password.
//! Choosing a room offers JOIN GAME or WATCH GAME, launching the game with
//! the room's address (its relay's for a relay room) and core.
//!
//! Groups: LAN GAMES, then ONLINE GAMES (only the rooms whose core is here,
//! unless SHOW UNAVAILABLE GAMES), AVAILABLE GAMES and UNAVAILABLE GAMES
//! with SHOW UNAVAILABLE GAMES; SHOW RELAY SERVER GAMES ONLY keeps the
//! relay rooms. The rooms with the same ROM come first, then those whose
//! core is here.
//!
//! Built on ES's menu in Batocera's window (`WINDOW_WIDTH` by 90 % of the
//! screen, the whole screen with full-screen menus), REFRESH and CLOSE
//! buttons, the busy animation while the lobby loads.
//!
//! Work off the UI thread: the lobby download (its thread wakes the main
//! loop when done), the CRC32 of games found by name (the shared
//! background worker), the LAN discovery (a thread blocked on its socket
//! and on the screen's end, 20 seconds at most, ended at once when the
//! screen closes or the list is refreshed). The list is parsed and the
//! rooms matched on the UI thread, with an index of the games' CRC32 built
//! once per list. Nothing runs or stays allocated once the screen is
//! closed.
//!
//! Batocera bugs fixed:
//! * LAN hosts answering once the online list was shown never appeared
//!   (`changed` was never set); the list is rebuilt with them;
//! * a LAN room's `host_method` was left uninitialized (a random value
//!   could make JOIN use the empty relay fields): 0;
//! * the rooms were sorted with a comparator that is not a strict weak
//!   ordering (undefined behavior of `std::sort`): a stable sort on the
//!   same keys (same ROM first, then core here among the others);
//! * the address, port and relay session of a room went into the launch
//!   command as arguments, straight from a list fetched over plain HTTP
//!   (SEC-13): a room announcing a value an emulator cannot be given
//!   ([`is_room_joinable`]) is logged and left out of the list.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use crate::app::file_data::netplay::{self, LaunchGameOptions, NetPlayMode};
use crate::app::file_data::{FileDataRef, FileType};
use crate::app::gamelist;
#[cfg(not(test))]
use crate::app::guis::gui_loading::run_in_background;
use crate::app::guis::gui_settings::{GuiSettings, delete_gui};
use crate::app::hasher;
use crate::app::scrapers::rapid_json::{Document, Value};
use crate::app::system_data::{self, SystemDataRef};
use crate::app::views::view_controller;
use crate::core::components::busy_component::BusyComponent;
use crate::core::components::component_list::ComponentListRow;
use crate::core::components::image_component::ImageComponent;
use crate::core::components::menu_component::MenuComponent;
use crate::core::components::menu_theme::{menu_text, menu_theme, screen_full_screen_menus};
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component::{self, ComponentId, ComponentRef, GuiComponent, GuiComponentBase};
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::help_prompt::HelpPrompt;
#[cfg(not(test))]
use crate::core::http_req::HttpReqOptions;
use crate::core::http_req::{HttpReq, Status};
use crate::core::input_config::{self, Input, InputConfig};
use crate::core::locale::tr;
use crate::core::math::{Transform, Vec2, Vec3};
use crate::core::renderer;
use crate::core::resources::font::{Alignment, FONT_PATH_REGULAR, Font, font_size_medium};
use crate::core::utils::{file_system_util, string_util};
use crate::core::{settings, system_conf, window};

/// The lobby when `global.netplay.lobby` is empty.
pub const DEFAULT_LOBBY: &str = "http://lobby.libretro.com/list/";

/// How long LAN hosts may answer the discovery (Batocera's 20 seconds).
#[cfg(not(test))]
const LAN_DISCOVERY_MS: u64 = 20_000;

/// RetroArch's discovery query (`RANQ`).
pub const DISCOVERY_QUERY_MAGIC: u32 = 0x5241_4E51;
/// RetroArch's discovery answer (`RANS`).
pub const DISCOVERY_RESPONSE_MAGIC: u32 = 0x5241_4E53;

/// RetroArch's `NETPLAY_NICK_LEN`.
const NETPLAY_NICK_LEN: usize = 32;
/// `NETPLAY_HOST_STR_LEN`.
const NETPLAY_HOST_STR_LEN: usize = 32;
/// `NETPLAY_HOST_LONGSTR_LEN`.
const NETPLAY_HOST_LONGSTR_LEN: usize = 256;
/// The size of RetroArch's `ad_packet`.
pub const AD_PACKET_SIZE: usize =
    16 + NETPLAY_NICK_LEN + NETPLAY_HOST_STR_LEN * 4 + NETPLAY_HOST_LONGSTR_LEN * 2;

/// Batocera's `coreList` (Linux build): the lobby's core names and the
/// names of Batocera's cores.
const CORE_LIST: &[(&str, &str)] = &[
    ("Beetle NeoPop", "mednafen_ngp"),
    ("Beetle PCE Fast", "pce"),
    ("Beetle SuperGrafx", "mednafen_supergrafx"),
    ("Beetle VB", "vb"),
    ("Beetle WonderSwan", "mednafen_wswan"),
    ("DOSBox-SVN", "dosbox"),
    ("EightyOne", "81"),
    ("FB Alpha 2012 Neo Geo", "fbalpha2012_neogeo"),
    ("FB Alpha 2012", "fbalpha2012"),
    ("FB Alpha", "fbalpha"),
    ("FinalBurn Neo", "fbneo"),
    ("Game & Watch", "gw"),
    ("Genesis Plus GX", "genesisplusgx"),
    ("MAME 2000", "imame4all"),
    ("MAME 2003 (0.78)", "mame2003"),
    ("MAME 2003-Plus", "mame078plus"),
    ("MAME 2010", "mame0139"),
    ("MAME 2014", "mame2014"),
    ("PCSX-ReARMed", "pcsx_rearmed"),
    ("Snes9x 2002", "pocketsnes"),
    ("Snes9x 2010", "snes9x_next"),
    ("TGB Dual", "tgbdual"),
    ("VICE x64", "vice"),
];

/// The core of the lobby's `core_name`: Batocera's name from
/// [`CORE_LIST`], else the name lower-cased with `_` for spaces.
pub fn core_of(core_name: &str) -> String {
    match CORE_LIST.iter().find(|(name, _)| *name == core_name) {
        Some((_, core)) => (*core).to_owned(),
        None => string_util::to_lower(&core_name.replace(' ', "_")),
    }
}

// ---------------------------------------------------------------------------
// Rooms
// ---------------------------------------------------------------------------

/// A room of the lobby or of the LAN (`LobbyAppEntry` without its game).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Room {
    pub username: String,
    pub game_crc: String,
    pub mitm_ip: String,
    pub subsystem_name: String,
    pub frontend: String,
    pub created: String,
    pub core_version: String,
    pub ip: String,
    pub updated: String,
    pub country: String,
    pub host_method: i32,
    pub has_password: bool,
    pub game_name: String,
    pub has_spectate_password: bool,
    pub core_name: String,
    pub mitm_port: i32,
    pub mitm_session: String,
    pub fixed: bool,
    pub retroarch_version: String,
    pub port: i32,
}

/// `LobbyAppEntry`: a room and the game it was matched to.
#[derive(Clone)]
pub struct LobbyAppEntry {
    pub room: Room,
    pub file_data: Option<FileDataRef>,
    pub is_crc_valid: bool,
    pub core_exists: bool,
}

fn json_string(fields: &Value, name: &str) -> Option<String> {
    let v = fields.find_member(name)?;
    v.is_string().then(|| v.get_string().into_owned())
}

fn json_int(fields: &Value, name: &str) -> Option<i32> {
    let v = fields.find_member(name)?;
    v.is_int().then(|| v.get_int())
}

fn json_bool(fields: &Value, name: &str) -> Option<bool> {
    match fields.find_member(name)? {
        Value::True => Some(true),
        Value::False => Some(false),
        _ => None,
    }
}

/// The rooms of the lobby's JSON (an array of `{"fields": {...}}`),
/// `None` when it does not parse. SHOW RELAY SERVER GAMES ONLY
/// (`only_relay`) keeps the rooms with `host_method` 3.
pub fn parse_lobby(json: &str, only_relay: bool) -> Option<Vec<Room>> {
    let doc = Document::parse(json.as_bytes());
    if doc.has_parse_error() {
        log::error!("GuiNetPlay - Error parsing JSON. \n\t");
        return None;
    }
    let root = doc.root();
    let mut rooms = Vec::with_capacity(root.size());
    for i in 0..root.size() {
        let item = root.at(i);
        let Some(fields) = item.find_member("fields") else {
            continue;
        };
        let room = Room {
            host_method: json_int(fields, "host_method").unwrap_or(0),
            core_name: json_string(fields, "core_name").unwrap_or_default(),
            username: json_string(fields, "username").unwrap_or_default(),
            game_crc: json_string(fields, "game_crc").unwrap_or_default(),
            mitm_ip: json_string(fields, "mitm_ip").unwrap_or_default(),
            subsystem_name: json_string(fields, "subsystem_name").unwrap_or_default(),
            frontend: json_string(fields, "frontend").unwrap_or_default(),
            created: json_string(fields, "created").unwrap_or_default(),
            ip: json_string(fields, "ip").unwrap_or_default(),
            updated: json_string(fields, "updated").unwrap_or_default(),
            country: json_string(fields, "country").unwrap_or_default(),
            has_password: json_bool(fields, "has_password").unwrap_or(false),
            game_name: json_string(fields, "game_name").unwrap_or_default(),
            has_spectate_password: json_bool(fields, "has_spectate_password").unwrap_or(false),
            mitm_port: json_int(fields, "mitm_port").unwrap_or(0),
            mitm_session: json_string(fields, "mitm_session").unwrap_or_default(),
            fixed: json_bool(fields, "fixed").unwrap_or(false),
            retroarch_version: json_string(fields, "retroarch_version").unwrap_or_default(),
            port: json_int(fields, "port").unwrap_or(0),
            core_version: String::new(),
        };
        if only_relay && room.host_method != 3 {
            continue;
        }
        // SEC-13: the list comes over plain HTTP; a room announcing an
        // address, a port or a relay session an emulator cannot be given
        // is refused here, so that it is never shown nor joined
        if !is_room_joinable(&room) {
            continue;
        }
        rooms.push(room);
    }
    Some(rooms)
}

/// A C string of a fixed-size field (up to its first NUL).
fn c_string(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&c| c == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

/// A LAN host's answer (RetroArch's `ad_packet`, from `ip`), `None` when
/// it is not one.
pub fn parse_ad_packet(packet: &[u8], ip: &str) -> Option<Room> {
    if packet.len() != AD_PACKET_SIZE {
        return None;
    }
    let be =
        |i: usize| u32::from_be_bytes([packet[i], packet[i + 1], packet[i + 2], packet[i + 3]]);
    if be(0) != DISCOVERY_RESPONSE_MAGIC {
        return None;
    }
    let mut at = 16;
    let mut field = |len: usize| {
        let s = c_string(&packet[at..at + len]);
        at += len;
        s
    };
    let nick = field(NETPLAY_NICK_LEN);
    let frontend = field(NETPLAY_HOST_STR_LEN);
    let core = field(NETPLAY_HOST_STR_LEN);
    let core_version = field(NETPLAY_HOST_STR_LEN);
    let retroarch_version = field(NETPLAY_HOST_STR_LEN);
    let content = field(NETPLAY_HOST_LONGSTR_LEN);
    let subsystem_name = field(NETPLAY_HOST_LONGSTR_LEN);
    let has_password = be(12) != 0;
    // SEC-13: the port is read from the answer of a host on the network
    let port = i32::try_from(be(8)).unwrap_or(0);
    if !netplay::is_valid_port(port) {
        log::error!("GuiNetPlay - a LAN host announced {port} as its port");
        return None;
    }
    Some(Room {
        core_name: core,
        game_crc: format!("{:08X}", be(4)),
        username: nick,
        subsystem_name,
        frontend,
        ip: ip.to_owned(),
        country: "lan".to_owned(),
        has_password,
        has_spectate_password: has_password,
        game_name: content,
        retroarch_version,
        core_version,
        port,
        // Batocera bug fixed: left uninitialized
        host_method: 0,
        ..Room::default()
    })
}

// ---------------------------------------------------------------------------
// Matching rooms to games
// ---------------------------------------------------------------------------

/// `normalizeName`: lower case, `_` as spaces, without `.`, `'` and
/// parentheses.
pub fn normalize_name(name: &str) -> String {
    let ret = string_util::to_lower(name)
        .replace('_', " ")
        .replace(['.', '\''], "");
    string_util::remove_parenthesis(&ret)
}

/// A system supporting netplay, its games, and their normalized names
/// (computed on the first search by name).
struct IndexedSystem {
    system: SystemDataRef,
    games: Vec<FileDataRef>,
    /// The normalized name, file stem, and name without spaces.
    names: OnceCell<Vec<(String, String, String)>>,
}

/// The games of the systems supporting netplay (`getFileData`'s search),
/// built once per list.
pub struct GameIndex {
    systems: Vec<IndexedSystem>,
    by_crc: HashMap<String, FileDataRef>,
}

impl GameIndex {
    pub fn new() -> Self {
        let mut systems = Vec::new();
        let mut by_crc = HashMap::new();
        for sys in system_data::system_vector() {
            if !sys.is_netplay_supported() {
                continue;
            }
            let games = sys
                .get_root_folder()
                .get_files_recursive(FileType::Game as u32, false);
            for game in &games {
                let crc = game.metadata.borrow().get("crc32").to_owned();
                if !crc.is_empty() {
                    by_crc.entry(crc).or_insert_with(|| game.clone());
                }
            }
            systems.push(IndexedSystem {
                system: sys,
                games,
                names: OnceCell::new(),
            });
        }
        Self { systems, by_crc }
    }

    /// `getFileData(gameInfo, crc, coreName)`: the game whose CRC32 is
    /// `game_info`, or (`crc` false) whose normalized name or file stem is
    /// `game_info`'s, on a system with the room's core.
    pub fn find(&self, game_info: &str, crc: bool, core_name: &str) -> Option<FileDataRef> {
        if crc {
            return self.by_crc.get(game_info).cloned();
        }

        let low_core = string_util::to_lower(&core_of(core_name));
        let normalized_name = normalize_name(game_info);
        let normalized_no_space = normalized_name.replace(' ', "");

        for sys in &self.systems {
            let core_exists = sys.system.get_emulators().iter().any(|emul| {
                emul.cores
                    .iter()
                    .any(|core| string_util::to_lower(&core.name) == low_core)
            });
            if !core_exists {
                continue;
            }
            let names = sys.names.get_or_init(|| {
                sys.games
                    .iter()
                    .map(|file| {
                        let name = normalize_name(&file.get_name());
                        let stem = normalize_name(&file_system_util::get_stem(file.get_path()));
                        let no_space = name.replace(' ', "");
                        (name, stem, no_space)
                    })
                    .collect()
            });
            if let Some(i) = names.iter().position(|(name, stem, no_space)| {
                *name == normalized_name
                    || *stem == normalized_name
                    || *no_space == normalized_no_space
            }) {
                return Some(sys.games[i].clone());
            }
        }
        None
    }
}

impl Default for GameIndex {
    fn default() -> Self {
        Self::new()
    }
}

/// `coreExists(file, core_name)`: the game's system has the room's core.
pub fn core_exists(file: Option<&FileDataRef>, core_name: &str) -> bool {
    let Some(file) = file else {
        return false;
    };
    if core_name.is_empty() {
        return false;
    }
    let core = core_of(core_name);
    file.get_source_file_data()
        .get_system()
        .get_emulators()
        .iter()
        .any(|emul| emul.cores.iter().any(|c| c.name == core))
}

/// The game of each room (by CRC32, else by name), and the games found
/// by name that have no CRC32 yet (`checkCrc32`).
pub fn match_rooms(
    index: &GameIndex,
    rooms: &[Room],
) -> (Vec<Option<FileDataRef>>, Vec<FileDataRef>) {
    let mut files = Vec::with_capacity(rooms.len());
    let mut to_hash: Vec<FileDataRef> = Vec::new();
    for room in rooms {
        let mut file = None;
        if !room.game_crc.is_empty() && room.game_crc != "00000000" {
            file = index.find(
                &string_util::to_upper(&room.game_crc),
                true,
                &room.core_name,
            );
        }
        if file.is_none() && !room.game_name.is_empty() {
            file = index.find(&room.game_name, false, &room.core_name);
            if let Some(f) = &file {
                let source = f.get_source_file_data();
                if source.metadata.borrow().get("crc32").is_empty()
                    && !to_hash.iter().any(|h| Rc::ptr_eq(h, &source))
                {
                    to_hash.push(source);
                }
            }
        }
        files.push(file);
    }
    (files, to_hash)
}

/// The entries of matched rooms, their ROM and core checked.
pub fn make_entries(rooms: Vec<Room>, files: Vec<Option<FileDataRef>>) -> Vec<LobbyAppEntry> {
    rooms
        .into_iter()
        .zip(files)
        .map(|(room, file)| {
            let is_crc_valid = file
                .as_ref()
                .is_some_and(|f| f.metadata.borrow().get("crc32") == room.game_crc);
            let core_exists = core_exists(file.as_ref(), &room.core_name);
            LobbyAppEntry {
                room,
                file_data: file,
                is_crc_valid,
                core_exists,
            }
        })
        .collect()
}

/// The lobby's order: the same ROM first, then (among the others) the
/// rooms whose core is here (see the module docs).
pub fn sort_entries(entries: &mut [LobbyAppEntry]) {
    entries.sort_by_key(|e| (!e.is_crc_valid, e.is_crc_valid || !e.core_exists));
}

/// Computes the CRC32 of `games` off the UI thread, stores them
/// (`checkCrc32`), then runs `done` on the UI thread.
fn check_crc32(games: Vec<FileDataRef>, done: impl FnOnce() + 'static) {
    if games.is_empty() {
        done();
        return;
    }
    let jobs: Vec<(String, bool)> = games
        .iter()
        .map(|g| {
            (
                g.get_path().to_owned(),
                hasher::should_extract_hashes_from_archives(&g.get_system()),
            )
        })
        .collect();
    let store = move |crcs: Vec<String>| {
        for (game, crc) in games.iter().zip(crcs) {
            if !crc.is_empty() {
                game.metadata.borrow_mut().set("crc32", crc);
                gamelist::save_to_gamelist_recovery(game);
            }
        }
        done();
    };
    #[cfg(test)]
    {
        let crcs = jobs
            .iter()
            .map(|(path, from_zip)| (hasher::CRC32.compute)(path, *from_zip, 0))
            .collect();
        store(crcs);
    }
    #[cfg(not(test))]
    {
        let key = register_callback(Box::new(store));
        let ui = window::ui_thread();
        run_in_background(move || {
            let crcs: Vec<String> = jobs
                .iter()
                .map(|(path, from_zip)| (hasher::CRC32.compute)(path, *from_zip, 0))
                .collect();
            ui.post(move || run_callback(key, crcs));
        });
    }
}

type CrcCallback = Box<dyn FnOnce(Vec<String>)>;

thread_local! {
    /// The CRC32 computations waiting for their result, by number.
    static CRC_CALLBACKS: RefCell<HashMap<u64, CrcCallback>> = RefCell::new(HashMap::new());
    static NEXT_KEY: Cell<u64> = const { Cell::new(1) };
    /// The open lobby (one at a time).
    static OPEN: RefCell<Option<Weak<State>>> = const { RefCell::new(None) };
}

fn next_key() -> u64 {
    NEXT_KEY.with(|n| {
        let k = n.get();
        n.set(k + 1);
        k
    })
}

#[cfg_attr(test, allow(dead_code))]
fn register_callback(cb: CrcCallback) -> u64 {
    let key = next_key();
    CRC_CALLBACKS.with(|c| c.borrow_mut().insert(key, cb));
    key
}

#[cfg_attr(test, allow(dead_code))]
fn run_callback(key: u64, crcs: Vec<String>) {
    if let Some(cb) = CRC_CALLBACKS.with(|c| c.borrow_mut().remove(&key)) {
        cb(crcs);
    }
}

/// The open lobby, if any.
fn open_state() -> Option<Rc<State>> {
    OPEN.with(|o| o.borrow().as_ref().and_then(Weak::upgrade))
}

// ---------------------------------------------------------------------------
// LAN discovery
// ---------------------------------------------------------------------------

/// The LAN discovery under way: dropping it ends its thread at once.
struct LanDiscovery {
    #[cfg(not(test))]
    _cancel: std::os::unix::net::UnixStream,
}

/// `lanLobbyRequest`: broadcasts RetroArch's discovery query on the
/// netplay port and listens to the answers for 20 seconds, on a thread
/// blocked on the socket and on the end of the returned handle.
fn start_lan_discovery(generation: u64) -> Option<LanDiscovery> {
    let port = string_util::to_integer(&system_conf::get("global.netplay.port"));
    #[cfg(test)]
    {
        let _ = (port, generation);
        Some(LanDiscovery {})
    }
    #[cfg(not(test))]
    {
        let (cancel, watched) = std::os::unix::net::UnixStream::pair().ok()?;
        let ui = window::ui_thread();
        let spawned = std::thread::Builder::new()
            .name("netplay-lan".to_owned())
            .spawn(move || lan_discovery(port, &watched, &ui, generation));
        if let Err(e) = spawned {
            log::error!("GuiNetPlay: cannot start the LAN discovery: {e}");
            return None;
        }
        Some(LanDiscovery { _cancel: cancel })
    }
}

/// The discovery thread (see [`start_lan_discovery`]).
#[cfg(not(test))]
fn lan_discovery(
    port: i32,
    watched: &std::os::unix::net::UnixStream,
    ui: &window::UiThread,
    generation: u64,
) {
    use crate::core::sys;
    use std::net::{Ipv4Addr, UdpSocket};
    use std::time::{Duration, Instant};

    let Ok(socket) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)) else {
        return;
    };
    let _ = socket.set_broadcast(true);
    if socket.set_nonblocking(true).is_err() {
        return;
    }
    let port = u16::try_from(port).unwrap_or(0);
    let _ = socket.send_to(
        &DISCOVERY_QUERY_MAGIC.to_be_bytes(),
        (Ipv4Addr::BROADCAST, port),
    );

    let deadline = Instant::now() + Duration::from_millis(LAN_DISCOVERY_MS);
    let mut buf = [0u8; AD_PACKET_SIZE + 1];
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return;
        }
        let mut fds = [sys::poll_entry(&socket), sys::poll_entry(watched)];
        let timeout = i32::try_from(remaining.as_millis())
            .unwrap_or(i32::MAX)
            .max(1);
        if let Err(e) = sys::poll(&mut fds, timeout) {
            if e.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return;
        }
        // the screen closed or the list was refreshed
        if fds[1].revents != 0 {
            return;
        }
        if fds[0].revents & libc::POLLIN == 0 {
            continue;
        }
        while let Ok((received, from)) = socket.recv_from(&mut buf) {
            if let Some(room) = parse_ad_packet(&buf[..received], &from.ip().to_string()) {
                ui.post(move || {
                    if let Some(state) = open_state() {
                        state.on_lan_room(generation, room);
                    }
                });
            }
        }
    }
}

// ---------------------------------------------------------------------------
// The lobby request
// ---------------------------------------------------------------------------

/// The lobby's download (a fake answer in tests).
enum LobbyRequest {
    #[cfg_attr(test, allow(dead_code))]
    Http(HttpReq),
    #[cfg(test)]
    Fake(Result<String, String>),
}

#[cfg(test)]
thread_local! {
    /// The lobby's answer in tests: its body or an error.
    pub(crate) static TEST_LOBBY: RefCell<Result<String, String>> = RefCell::new(Ok("[]".to_owned()));
    /// The URLs asked in tests.
    pub(crate) static TEST_URLS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

impl LobbyRequest {
    fn start(url: &str) -> Self {
        #[cfg(test)]
        {
            TEST_URLS.with(|u| u.borrow_mut().push(url.to_owned()));
            Self::Fake(TEST_LOBBY.with(|l| l.borrow().clone()))
        }
        #[cfg(not(test))]
        {
            Self::Http(HttpReq::with_options(
                url,
                HttpReqOptions {
                    wake_ui_when_done: true,
                    ..HttpReqOptions::default()
                },
            ))
        }
    }

    /// The body once the download ended (`None` while it runs).
    fn result(&mut self) -> Option<Result<String, String>> {
        match self {
            Self::Http(req) => match req.status() {
                Status::InProgress => None,
                Status::Success => Some(Ok(req.get_content_string().into_owned())),
                _ => Some(Err(req.get_error_msg())),
            },
            #[cfg(test)]
            Self::Fake(result) => Some(result.clone()),
        }
    }
}

// ---------------------------------------------------------------------------
// GuiNetPlay
// ---------------------------------------------------------------------------

/// What the callbacks reach (`this`).
struct State {
    id: ComponentId,
    menu: Weak<std::cell::RefCell<MenuComponent>>,
    /// `mLobbyRequest`.
    request: RefCell<Option<LobbyRequest>>,
    /// The rooms are being matched (`mPopulateThread`).
    populating: Cell<bool>,
    /// The list's number (answers of an older one are dropped).
    generation: Cell<u64>,
    lan: RefCell<Option<LanDiscovery>>,
    /// `mLanEntries`.
    lan_entries: RefCell<Vec<LobbyAppEntry>>,
    /// `mLobbyEntries`.
    lobby_entries: RefCell<Vec<LobbyAppEntry>>,
    /// The online list was shown (LAN answers then rebuild it).
    populated: Cell<bool>,
}

impl State {
    /// `startRequest`: the list cleared, the LAN asked, the lobby
    /// downloaded.
    fn start_request(&self) {
        if self.request.borrow().is_some() || self.populating.get() {
            return;
        }
        if let Some(menu) = self.menu.upgrade() {
            let mut m = menu.borrow_mut();
            m.clear();
            m.update_size();
        }
        self.lobby_entries.borrow_mut().clear();
        self.lan_entries.borrow_mut().clear();
        self.populated.set(false);
        self.generation.set(self.generation.get() + 1);

        // the older discovery ends here
        *self.lan.borrow_mut() = None;
        *self.lan.borrow_mut() = start_lan_discovery(self.generation.get());

        let mut net_play_lobby = system_conf::get("global.netplay.lobby");
        if net_play_lobby.is_empty() {
            net_play_lobby = DEFAULT_LOBBY.to_owned();
        }
        *self.request.borrow_mut() = Some(LobbyRequest::start(&net_play_lobby));
    }

    /// Whether the busy animation shows (`mLobbyRequest` set).
    fn is_busy(&self) -> bool {
        self.request.borrow().is_some() || self.populating.get()
    }

    /// `update`'s request part: the download's end.
    fn poll_request(self: &Rc<Self>) {
        let result = match self.request.borrow_mut().as_mut() {
            Some(req) => req.result(),
            None => return,
        };
        let Some(result) = result else {
            return;
        };
        *self.request.borrow_mut() = None;
        match result {
            Err(e) => {
                window::push_gui(gui_component::make(GuiMsgBox::new(&format!(
                    "{} : {e}",
                    tr("FAILED")
                ))));
            }
            Ok(json) => self.populate_from_json(&json),
        }
    }

    /// `populateFromJson`: the rooms matched to the games, the CRC32 of
    /// games found by name computed, then the list shown.
    fn populate_from_json(self: &Rc<Self>, json: &str) {
        let rooms = parse_lobby(json, settings::get_bool("NetPlayShowOnlyRelayServerGames"))
            .unwrap_or_default();
        let index = GameIndex::new();
        let (files, to_hash) = match_rooms(&index, &rooms);
        drop(index);
        self.populating.set(true);
        let generation = self.generation.get();
        let weak = Rc::downgrade(self);
        check_crc32(to_hash, move || {
            let Some(this) = weak.upgrade() else {
                return;
            };
            if this.generation.get() != generation {
                return;
            }
            let mut entries = make_entries(rooms, files);
            sort_entries(&mut entries);
            *this.lobby_entries.borrow_mut() = entries;
            this.populating.set(false);
            this.populate_list();
        });
    }

    /// `populateFromLan` for one answer: a new host (address, port, name
    /// and CRC32) is matched and added; once the online list is shown, it
    /// is rebuilt.
    fn on_lan_room(self: &Rc<Self>, generation: u64, room: Room) {
        if generation != self.generation.get() {
            return;
        }
        let known = self.lan_entries.borrow().iter().any(|e| {
            e.room.country == "lan"
                && e.room.ip == room.ip
                && e.room.port == room.port
                && e.room.username == room.username
                && e.room.game_crc == room.game_crc
        });
        if known {
            return;
        }
        let index = GameIndex::new();
        let rooms = vec![room];
        let (files, to_hash) = match_rooms(&index, &rooms);
        drop(index);
        let weak = Rc::downgrade(self);
        check_crc32(to_hash, move || {
            let Some(this) = weak.upgrade() else {
                return;
            };
            if this.generation.get() != generation {
                return;
            }
            this.lan_entries
                .borrow_mut()
                .extend(make_entries(rooms, files));
            if this.populated.get() {
                this.populate_list();
            }
        });
    }

    /// `populateList`: the groups and rows (see the module docs).
    fn populate_list(self: &Rc<Self>) {
        let Some(menu) = self.menu.upgrade() else {
            return;
        };
        let Ok(mut menu) = menu.try_borrow_mut() else {
            // called while the menu handles an event: right after it
            let weak = Rc::downgrade(self);
            window::defer(move || {
                if let Some(this) = weak.upgrade() {
                    this.populate_list();
                }
            });
            return;
        };
        menu.clear();
        self.populated.set(true);

        let net_play_show_missing_games = settings::get_bool("NetPlayShowMissingGames");
        let width = menu.get_size().x;

        let add_entry = |menu: &mut MenuComponent, entry: &LobbyAppEntry| {
            let mut row = ComponentListRow::new();
            row.add_element(
                gui_component::make(LobbyListEntry::new(entry, width)),
                true,
                true,
            );
            if entry.file_data.is_some() {
                let weak = Rc::downgrade(self);
                let entry = entry.clone();
                row.make_accept_input_handler(move || {
                    if let Some(this) = weak.upgrade() {
                        this.launch_game(&entry);
                    }
                });
            }
            menu.add_row_ex(&row, false, false, "");
        };

        let lan = self.lan_entries.borrow();
        if !lan.is_empty() {
            menu.add_group(tr("LAN GAMES"), true, false);
            for game in lan.iter().filter(|g| g.file_data.is_some()) {
                add_entry(&mut menu, game);
            }
        }

        let lobby = self.lobby_entries.borrow();
        let mut group_available = false;
        for game in lobby.iter() {
            if game.file_data.is_none() {
                continue;
            }
            if !net_play_show_missing_games && !game.core_exists {
                continue;
            }
            if !group_available {
                if net_play_show_missing_games {
                    menu.add_group(tr("AVAILABLE GAMES"), true, false);
                } else {
                    menu.add_group(tr("ONLINE GAMES"), true, false);
                }
                group_available = true;
            }
            add_entry(&mut menu, game);
        }

        if net_play_show_missing_games {
            let mut group_unavailable = false;
            for game in lobby.iter().filter(|g| g.file_data.is_none()) {
                if !group_unavailable {
                    menu.add_group(tr("UNAVAILABLE GAMES"), true, false);
                    group_unavailable = true;
                }
                add_entry(&mut menu, game);
            }
        }

        let empty = menu.size() == 0;
        if empty {
            let mut row = ComponentListRow::new();
            row.add_element(
                menu_text(tr("NO GAMES FOUND"), Alignment::start()),
                true,
                true,
            );
            menu.add_row_ex(&row, false, false, "");
        }
        menu.update_size();
        if empty {
            menu.set_cursor_to_buttons();
        } else {
            menu.list().borrow_mut().set_cursor_to_row(0, true);
        }
    }

    /// `launchGame(entry)`: JOIN GAME or WATCH GAME, with the room's
    /// address (its relay's for a relay room) and core.
    fn launch_game(self: &Rc<Self>, entry: &LobbyAppEntry) {
        let Some(file) = entry.file_data.clone() else {
            return;
        };
        // SEC-13: the lists leave such a room out; the last barrier
        if !is_room_joinable(&entry.room) {
            return;
        }
        let options = client_options(&entry.room);

        let mut msg_box = GuiSettings::new(tr("CONNECT TO NETPLAY"));
        msg_box.set_subtitle(&entry.room.game_name);
        let box_id = msg_box.id();
        let lobby_id = self.id;

        let launch = move |mode: NetPlayMode| -> Rc<dyn Fn()> {
            let file = file.clone();
            let mut options = options.clone();
            options.net_play_mode = mode;
            Rc::new(move || {
                let (file, options) = (file.clone(), options.clone());
                // the popup is handling this input
                window::defer(move || {
                    delete_gui(box_id);
                    window::remove_gui(lobby_id);
                    let center = Vec3::new(
                        renderer::get_screen_width() as f32 / 2.0,
                        renderer::get_screen_height() as f32 / 2.0,
                        0.0,
                    );
                    view_controller::get().launch_with(&file, options, center);
                });
            })
        };

        msg_box.add_entry(
            &format!("\u{F144} {}", tr("JOIN GAME")),
            false,
            Some(launch(NetPlayMode::Client)),
            false,
            false,
        );
        msg_box.add_entry(
            &format!("\u{F06E} {}", tr("WATCH GAME")),
            false,
            Some(launch(NetPlayMode::Spectator)),
            false,
            false,
        );
        window::push_gui(gui_component::make(msg_box));
    }
}

/// Whether `room` can be joined: the address, port and relay session it
/// announces are ones an emulator can be given
/// ([`netplay::are_options_usable`], SEC-13). A room that cannot is
/// logged once and left out of the list.
#[must_use]
pub fn is_room_joinable(room: &Room) -> bool {
    netplay::are_options_usable(&client_options(room))
}

/// The launch options of joining `room`: its relay's address, port and
/// session for a relay room (`host_method` 3), else its own; its core.
pub fn client_options(room: &Room) -> LaunchGameOptions {
    let (ip, port, session) = if room.host_method == 3 {
        (
            room.mitm_ip.clone(),
            room.mitm_port,
            room.mitm_session.clone(),
        )
    } else {
        (room.ip.clone(), room.port, String::new())
    };
    LaunchGameOptions {
        net_play_mode: NetPlayMode::Client,
        ip,
        port,
        session,
        core: core_of(&room.core_name),
        netplay_client_password: String::new(),
    }
}

/// `GuiNetPlay`.
pub struct GuiNetPlay {
    base: GuiComponentBase,
    menu: Rc<RefCell<MenuComponent>>,
    busy_anim: Rc<RefCell<BusyComponent>>,
    state: Rc<State>,
}

/// Opens the lobby (`new GuiNetPlay(window)`).
pub fn open() {
    window::push_gui(gui_component::make(GuiNetPlay::new()));
}

/// The lobby's size: the screen with full-screen menus, else
/// `WINDOW_WIDTH` (`min(1.125 x the screen height, 90 % of its width)`)
/// by 90 % of the screen height.
fn window_size() -> Vec2 {
    let (sw, sh) = (
        renderer::get_screen_width() as f32,
        renderer::get_screen_height() as f32,
    );
    if screen_full_screen_menus() {
        Vec2::new(sw, sh)
    } else {
        Vec2::new((sh * 1.125).min(sw * 0.90), sh * 0.90)
    }
}

impl GuiNetPlay {
    pub fn new() -> Self {
        let mut base = GuiComponentBase::new();
        let menu = gui_component::make(MenuComponent::new(tr("CONNECT TO NETPLAY")));
        let state = Rc::new(State {
            id: base.id(),
            menu: Rc::downgrade(&menu),
            request: RefCell::new(None),
            populating: Cell::new(false),
            generation: Cell::new(0),
            lan: RefCell::new(None),
            lan_entries: RefCell::new(Vec::new()),
            lobby_entries: RefCell::new(Vec::new()),
            populated: Cell::new(false),
        });
        {
            let mut m = menu.borrow_mut();
            m.set_subtitle(tr("Select a game lobby to join"));
            let refresh = Rc::downgrade(&state);
            m.add_button(tr("REFRESH"), tr("REFRESH"), move || {
                if let Some(state) = refresh.upgrade() {
                    state.start_request();
                }
            });
            let id = base.id();
            m.add_button(tr("CLOSE"), tr("CLOSE"), move || window::remove_gui(id));
            m.set_fixed_size(Some(window_size()));
            let size = m.get_size();
            m.set_position(
                (renderer::get_screen_width() as f32 - size.x) / 2.0,
                (renderer::get_screen_height() as f32 - size.y) / 2.0,
                0.0,
            );
        }
        base.add_child(menu.clone());

        let busy_anim = gui_component::make(BusyComponent::new());
        set_busy_text(&busy_anim, tr("PLEASE WAIT"));
        busy_anim.borrow_mut().set_size(
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );

        let mut gui = Self {
            base,
            menu,
            busy_anim,
            state,
        };
        gui.set_size(
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        OPEN.with(|o| *o.borrow_mut() = Some(Rc::downgrade(&gui.state)));
        gui.state.start_request();
        gui
    }

    /// `mMenu`.
    #[cfg(test)]
    pub fn menu(&self) -> &Rc<RefCell<MenuComponent>> {
        &self.menu
    }

    /// Whether the lobby is loading (the busy animation shows).
    #[cfg(test)]
    pub fn is_busy(&self) -> bool {
        self.state.is_busy()
    }

    /// The lobby entries (`mLobbyEntries`).
    #[cfg(test)]
    pub fn lobby_entries(&self) -> Vec<LobbyAppEntry> {
        self.state.lobby_entries.borrow().clone()
    }
}

impl Default for GuiNetPlay {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for GuiNetPlay {
    fn drop(&mut self) {
        // the LAN discovery ends with its handle; the lobby download is
        // abandoned with its request
        *self.state.lan.borrow_mut() = None;
        *self.state.request.borrow_mut() = None;
        OPEN.with(|o| {
            let mut o = o.borrow_mut();
            if o.as_ref()
                .is_some_and(|w| std::ptr::eq(w.as_ptr(), Rc::as_ptr(&self.state)))
            {
                *o = None;
            }
        });
    }
}

/// The busy animation's label (its only text).
fn set_busy_text(busy: &Rc<RefCell<BusyComponent>>, text: &str) {
    fn walk(c: &ComponentRef, text: &str) -> bool {
        let mut b = c.borrow_mut();
        if let Some(t) = b.as_any_mut().downcast_mut::<TextComponent>() {
            t.set_text(text);
            return true;
        }
        (0..b.base().get_child_count()).any(|i| walk(&b.base().get_child(i).clone(), text))
    }
    let b = busy.borrow();
    for i in 0..b.base().get_child_count() {
        if walk(&b.base().get_child(i).clone(), text) {
            return;
        }
    }
}

impl GuiComponent for GuiNetPlay {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    /// Batocera's `hitTest` (I8): always hit, as a full-screen GUI, so
    /// that a click outside the lobby reaches it.
    fn hit_test(
        &mut self,
        x: i32,
        y: i32,
        parent_trans: &crate::core::math::Transform,
        hits: &mut crate::core::mouse::HitTest,
    ) -> bool {
        hits.push_self();
        crate::core::mouse::default_hit_test(self, x, y, parent_trans, hits);
        true
    }

    /// Batocera's `onMouseClick` (I8): a press outside the lobby closes
    /// it.
    fn on_mouse_click(&mut self, button: i32, pressed: bool, _x: i32, _y: i32) -> Option<bool> {
        let over = self.menu.borrow().base().mouse_over;
        crate::core::mouse::menu_background_click(button, pressed, over, || {
            window::remove_gui(self.id());
        })
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if config.is_mapped_to(input_config::button_back(), input) && input.value != 0 {
            // `delete this`
            window::remove_gui(self.id());
            return true;
        }
        self.base.input_children(config, input)
    }

    fn update(&mut self, delta_time: i32) {
        self.base.update_self(delta_time);
        self.base.update_children(delta_time);
        if self.state.is_busy() {
            self.busy_anim.borrow_mut().update(delta_time);
        }
        self.state.poll_request();
    }

    fn render(&mut self, parent_trans: &Transform) {
        if !self.is_visible() {
            return;
        }
        let trans = *parent_trans * self.get_transform();
        self.base.render_children(&trans);
        if self.state.is_busy() {
            self.busy_anim.borrow_mut().render(parent_trans);
        }
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        let mut prompts = self.menu.borrow_mut().get_help_prompts();
        prompts.push((input_config::button_back().to_owned(), "back".to_owned()));
        prompts.push((input_config::button_ok().to_owned(), "launch".to_owned()));
        prompts
    }
}

// ---------------------------------------------------------------------------
// NetPlayLobbyListEntry
// ---------------------------------------------------------------------------

/// The opacity of the host and core lines (Batocera's 192).
const DETAILS_OPACITY: u8 = 192;

/// A room's row (`NetPlayLobbyListEntry`): the game's image, its name and
/// system, the host line, the core line, and a lock (or an eye for a
/// player password only) on the right.
pub struct LobbyListEntry {
    base: GuiComponentBase,
    image: ImageComponent,
    text: TextComponent,
    substring: TextComponent,
    details: TextComponent,
    lock_info: Option<TextComponent>,
    /// `imageColWidth`.
    image_col: f32,
    /// The 1.5 % gap after the image.
    gap: f32,
    /// The lock column (5.5 % of the menu, 0.2 % without a lock).
    lock_col: f32,
    /// The opacities of the texts (dimmed for a game not found here).
    opacities: [u8; 4],
}

/// The text of a row: the game's name and system, else the room's game.
pub fn entry_title(entry: &LobbyAppEntry) -> String {
    match &entry.file_data {
        None => entry.room.game_name.clone(),
        Some(file) => format!(
            "{} [{}]",
            file.metadata.borrow().get("name"),
            file.get_system_name()
        ),
    }
}

/// The host line: user, country, frontend.
pub fn entry_user_info(entry: &LobbyAppEntry) -> String {
    format!(
        "\u{f007}  {}  \u{f0AC}  {}  \u{f108}  {}",
        entry.room.username, entry.room.country, entry.room.frontend
    )
}

/// The core line: core and RetroArch version, ROM state, missing core.
pub fn entry_sub_info(entry: &LobbyAppEntry) -> String {
    let mut sub_info = format!(
        "\u{f11B}  {} ({})",
        entry.room.core_name, entry.room.retroarch_version
    );
    if entry.file_data.is_some() {
        if !entry.is_crc_valid {
            if entry.room.game_crc == "00000000" {
                sub_info += &format!("   \u{f059}  {}", tr("UNKNOWN ROM VERSION"));
            } else {
                sub_info += &format!("   \u{f05E}  {}", tr("DIFFERENT ROM"));
            }
        } else {
            sub_info += &format!("  \u{f058}  {}", tr("SAME ROM"));
        }
        if !entry.core_exists {
            sub_info += &format!("   \u{f071}  {}", tr("UNAVAILABLE CORE"));
        }
    }
    sub_info
}

impl LobbyListEntry {
    pub fn new(entry: &LobbyAppEntry, menu_width: f32) -> Self {
        let theme = menu_theme();

        let mut text = TextComponent::with_text(
            &entry_title(entry),
            theme.text_font(),
            theme.text_color,
            Alignment::start(),
        );
        text.set_line_spacing(1.5);
        text.set_vertical_alignment(Alignment::Top);

        let substring = TextComponent::with_text(
            &entry_user_info(entry),
            theme.text_small_font(),
            theme.text_color,
            Alignment::start(),
        );
        let details = TextComponent::with_text(
            &entry_sub_info(entry),
            theme.text_small_font(),
            theme.text_color,
            Alignment::start(),
        );

        let lock_info = (entry.room.has_password || entry.room.has_spectate_password).then(|| {
            let icon = if entry.room.has_spectate_password {
                "\u{f023}"
            } else {
                "\u{f06E}"
            };
            let mut lock = TextComponent::with_text(
                icon,
                Font::get(font_size_medium() as i32, FONT_PATH_REGULAR),
                theme.text_color,
                Alignment::start(),
            );
            lock.set_line_spacing(1.0);
            lock
        });

        let row_height = text.get_size().y * 1.1 + substring.get_size().y + details.get_size().y;
        let image_col = row_height * 1.15;

        let mut image = ImageComponent::new();
        image.set_origin(0.5, 0.5);
        image.set_max_size(image_col - 8.0, row_height - 8.0);

        let found = entry.file_data.is_some();
        let opacities = if found {
            [255, 255, DETAILS_OPACITY, DETAILS_OPACITY]
        } else {
            image.set_color_shift(0x8080_8080);
            image.set_opacity(120);
            [120, 150, 120, 120]
        };

        let image_path = entry
            .file_data
            .as_ref()
            .map(|f| f.get_image_path())
            .filter(|p| !p.is_empty() && file_system_util::exists(p));
        match image_path {
            Some(path) => {
                image.set_round_corners(0.08);
                image.set_image(&path, false);
            }
            None => image.set_image(":/cartridge.svg", false),
        }

        let mut e = Self {
            base: GuiComponentBase::new(),
            image,
            text,
            substring,
            details,
            lock_info,
            image_col,
            gap: 0.015 * menu_width,
            lock_col: 0.0,
            opacities,
        };
        e.lock_col = if e.lock_info.is_some() { 0.055 } else { 0.002 } * menu_width;
        e.apply_opacities();
        e.set_size(0.0, row_height);
        e
    }

    fn apply_opacities(&mut self) {
        self.text.set_opacity(self.opacities[1]);
        self.substring.set_opacity(self.opacities[2]);
        self.details.set_opacity(self.opacities[3]);
        if let Some(lock) = &mut self.lock_info {
            lock.set_opacity(DETAILS_OPACITY);
        }
    }

    fn layout(&mut self) {
        let size = self.base.size();
        let th = self.text.get_size().y;
        let sh = self.substring.get_size().y;
        let dh = self.details.get_size().y;
        let x = self.image_col + self.gap;
        let w = (size.x - x - self.lock_col).max(0.0);

        self.image
            .set_position(self.image_col / 2.0, size.y / 2.0, 0.0);
        self.text.set_position(x, 0.0, 0.0);
        self.text.set_size(w, th);
        self.substring.set_position(x, th, 0.0);
        self.substring.set_size(w, sh);
        self.details.set_position(x, th + sh, 0.0);
        self.details.set_size(w, dh);
        if let Some(lock) = &mut self.lock_info {
            lock.set_position(size.x - self.lock_col, 0.0, 0.0);
            lock.set_size(self.lock_col, size.y);
        }
    }
}

impl GuiComponent for LobbyListEntry {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn on_size_changed(&mut self) {
        self.layout();
    }

    /// `setColor`: the texts take the row's color (selected or not).
    fn set_menu_color(&mut self, color: u32) {
        if self.text.get_color() & 0xFFFF_FF00 == color & 0xFFFF_FF00 {
            return;
        }
        self.text.set_color(color);
        self.substring.set_color(color);
        self.details.set_color(color);
        if let Some(lock) = &mut self.lock_info {
            lock.set_color(color);
        }
        self.apply_opacities();
    }

    fn render(&mut self, parent_trans: &Transform) {
        if !self.is_visible() {
            return;
        }
        let trans = *parent_trans * self.get_transform();
        self.image.render(&trans);
        self.text.render(&trans);
        self.substring.render(&trans);
        self.details.render(&trans);
        if let Some(lock) = &mut self.lock_info {
            lock.render(&trans);
        }
    }

    fn get_value(&self) -> String {
        self.text.text().to_owned()
    }
}

#[cfg(test)]
mod tests;
