//! The netplay lobby: parsing, matching, the list.

use super::*;
use crate::app::system_data::SystemDataRef;
use crate::app::views::view_controller::test_util::{Env, load_systems, setup, unload_systems};
use crate::core::components::i_list::IListComponent;

const LOBBY: &str = r#"[
  {"fields": {"username": "ann", "country": "fr", "game_name": "Super Mario Bros (USA)",
    "game_crc": "ABCD1234", "core_name": "FCEUmm", "ip": "1.1.1.1", "port": 55435,
    "host_method": 0, "has_password": false, "has_spectate_password": false,
    "frontend": "linux x64", "retroarch_version": "1.19", "mitm_ip": "", "mitm_port": 0}},
  {"fields": {"username": "bob", "country": "de", "game_name": "Contra",
    "game_crc": "00000000", "core_name": "Nestopia", "ip": "2.2.2.2", "port": 55436,
    "host_method": 3, "mitm_ip": "9.9.9.9", "mitm_port": 55000, "mitm_session": "s1",
    "has_password": true, "has_spectate_password": false, "fixed": true}},
  {"fields": {"username": "cyd", "game_name": "Unknown Game", "game_crc": "11111111",
    "core_name": "Snes9x", "ip": "3.3.3.3", "port": 55437}},
  {"nofields": 1}
]"#;

fn batocera(on: bool) {
    crate::core::installation::set_batocera_for_test(on);
    system_conf::set("global.netplay", if on { "1" } else { "" });
}

/// A `nes` system with netplay cores `fceumm` and `nestopia`; Mario has
/// the CRC32 of the first room.
fn systems(env: &Env) -> SystemDataRef {
    env.write("nes/Super Mario Bros (USA).nes", "");
    env.write("nes/Contra.nes", "contra");
    let nes = "<emulators><emulator name=\"libretro\"><cores>\
               <core default=\"true\" netplay=\"true\">fceumm</core>\
               <core netplay=\"true\">nestopia</core></cores></emulator></emulators>";
    let v = load_systems(env, &[("nes", nes)]);
    let nes = v[0].clone();
    let root = nes.get_root_folder().clone();
    let mario = root
        .get_children()
        .iter()
        .find(|g| g.get_name().starts_with("Super"))
        .unwrap()
        .clone();
    mario.metadata.borrow_mut().set("crc32", "ABCD1234");
    nes
}

#[test]
fn lobby_json() {
    let rooms = parse_lobby(LOBBY, false).unwrap();
    assert_eq!(rooms.len(), 3);
    assert_eq!(rooms[0].username, "ann");
    assert_eq!(rooms[0].port, 55435);
    assert_eq!(rooms[0].core_name, "FCEUmm");
    assert_eq!(rooms[1].host_method, 3);
    assert_eq!(rooms[1].mitm_session, "s1");
    assert!(rooms[1].has_password);
    assert!(rooms[1].fixed);
    assert_eq!(rooms[2].country, "");
    // SHOW RELAY SERVER GAMES ONLY
    let relay = parse_lobby(LOBBY, true).unwrap();
    assert_eq!(relay.len(), 1);
    assert_eq!(relay[0].username, "bob");
    assert!(parse_lobby("[{", false).is_none());
    assert_eq!(parse_lobby("{}", false).unwrap().len(), 0);
}

/// Rooms a lobby host (or a man in the middle: plain HTTP) can announce
/// to add arguments to the launch command (SEC-13).
const HOSTILE_LOBBY: &str = r#"[
  {"fields": {"username": "eve", "game_name": "G", "core_name": "FCEUmm",
    "ip": "1.2.3.4 --appendconfig /tmp/x", "port": 55435, "host_method": 0}},
  {"fields": {"username": "eve", "game_name": "G", "core_name": "FCEUmm",
    "ip": "1.2.3.4;reboot", "port": 55435, "host_method": 0}},
  {"fields": {"username": "eve", "game_name": "G", "core_name": "FCEUmm",
    "ip": "4.4.4.4", "port": 0, "host_method": 0}},
  {"fields": {"username": "eve", "game_name": "G", "core_name": "FCEUmm",
    "ip": "4.4.4.4", "port": 99999, "host_method": 0}},
  {"fields": {"username": "eve", "game_name": "G", "core_name": "FCEUmm",
    "ip": "4.4.4.4", "port": 55435, "host_method": 3, "mitm_ip": "5.5.5.5",
    "mitm_port": 55000, "mitm_session": "s1 --appendconfig /tmp/x"}},
  {"fields": {"username": "eve", "game_name": "G", "core_name": "FCEUmm",
    "ip": "4.4.4.4", "port": 55435, "host_method": 3, "mitm_ip": "-L/tmp/x",
    "mitm_port": 55000, "mitm_session": "s1"}},
  {"fields": {"username": "ann", "game_name": "G", "core_name": "FCEUmm",
    "ip": "4.4.4.4", "port": 55435, "host_method": 3, "mitm_ip": "relay.lan",
    "mitm_port": 55000, "mitm_session": "YWJjZGVmZ2hpams="}}
]"#;

/// SEC-13: a room whose address, port or relay session an emulator cannot
/// be given is left out of the list, so it is never shown nor joined; a
/// room whose relay fields are sound is kept.
#[test]
fn hostile_rooms_are_left_out() {
    let rooms = parse_lobby(HOSTILE_LOBBY, false).unwrap();
    assert_eq!(rooms.len(), 1);
    assert_eq!(rooms[0].username, "ann");
    assert!(is_room_joinable(&rooms[0]));
    // the fields the room does not use are not read: a relay room's own
    // address is not the one a launch takes
    let mut room = rooms[0].clone();
    room.ip = "1.2.3.4 --flag".to_owned();
    assert!(is_room_joinable(&room));
    room.host_method = 0;
    assert!(!is_room_joinable(&room));
    // SHOW RELAY SERVER GAMES ONLY leaves them out too
    assert_eq!(parse_lobby(HOSTILE_LOBBY, true).unwrap().len(), 1);
    // a LAN host announcing no port
    assert!(parse_ad_packet(&packet(DISCOVERY_RESPONSE_MAGIC, 1, 0, 0), "10.0.0.2").is_none());
    assert!(parse_ad_packet(&packet(DISCOVERY_RESPONSE_MAGIC, 1, 99999, 0), "10.0.0.2").is_none());
    assert!(parse_ad_packet(&packet(DISCOVERY_RESPONSE_MAGIC, 1, 55435, 0), "10.0.0.2").is_some());
}

fn packet(magic: u32, crc: u32, port: u32, password: u32) -> Vec<u8> {
    let mut p = Vec::new();
    for v in [magic, crc, port, password] {
        p.extend_from_slice(&v.to_be_bytes());
    }
    let mut field = |s: &str, len: usize| {
        let mut b = s.as_bytes().to_vec();
        b.resize(len, 0);
        p.extend_from_slice(&b);
    };
    field("dan", 32);
    field("RetroArch", 32);
    field("FCEUmm", 32);
    field("1.0", 32);
    field("1.19", 32);
    field("Contra", 256);
    field("", 256);
    p
}

#[test]
fn lan_answers() {
    let p = packet(DISCOVERY_RESPONSE_MAGIC, 0xABCD_1234, 55435, 1);
    assert_eq!(p.len(), AD_PACKET_SIZE);
    let room = parse_ad_packet(&p, "192.168.1.9").unwrap();
    assert_eq!(room.username, "dan");
    assert_eq!(room.game_crc, "ABCD1234");
    assert_eq!(room.port, 55435);
    assert_eq!(room.core_name, "FCEUmm");
    assert_eq!(room.game_name, "Contra");
    assert_eq!(room.country, "lan");
    assert_eq!(room.ip, "192.168.1.9");
    assert!(room.has_password && room.has_spectate_password);
    assert_eq!(room.host_method, 0);
    assert!(parse_ad_packet(&p[1..], "x").is_none());
    assert!(parse_ad_packet(&packet(DISCOVERY_QUERY_MAGIC, 0, 0, 0), "x").is_none());
}

#[test]
fn names_and_cores() {
    assert_eq!(
        normalize_name("Super_Mario Bros. (USA)"),
        "super mario bros"
    );
    assert_eq!(normalize_name("Ms. Pac-Man's"), "ms pac-mans");
    assert_eq!(core_of("FB Alpha"), "fbalpha");
    assert_eq!(core_of("Genesis Plus GX"), "genesisplusgx");
    assert_eq!(core_of("Mupen64Plus Next"), "mupen64plus_next");
}

#[test]
fn rooms_matched_to_games() {
    let env = setup();
    let nes = systems(&env);
    batocera(true);

    let rooms = parse_lobby(LOBBY, false).unwrap();
    let index = GameIndex::new();
    let (files, to_hash) = match_rooms(&index, &rooms);
    // by CRC32, by name (with a core of the system), none
    assert_eq!(
        files[0].as_ref().unwrap().get_name(),
        "Super Mario Bros (USA)"
    );
    assert_eq!(files[1].as_ref().unwrap().get_name(), "Contra");
    assert!(files[2].is_none());
    // the game found by name gets its CRC32
    assert_eq!(to_hash.len(), 1);
    assert_eq!(to_hash[0].get_name(), "Contra");

    let mut entries = make_entries(rooms, files);
    assert!(entries[0].is_crc_valid && entries[0].core_exists);
    assert!(!entries[1].is_crc_valid && entries[1].core_exists);
    assert!(!entries[2].core_exists);
    // a room whose core is not on the system is not matched by name
    assert!(index.find("Contra", false, "Snes9x").is_none());
    entries.reverse();
    sort_entries(&mut entries);
    let users: Vec<&str> = entries.iter().map(|e| e.room.username.as_str()).collect();
    assert_eq!(users, ["ann", "bob", "cyd"]);

    // a relay room joins through the relay, with Batocera's core name
    let o = client_options(&entries[1].room);
    assert_eq!(o.ip, "9.9.9.9");
    assert_eq!(o.port, 55000);
    assert_eq!(o.session, "s1");
    assert_eq!(o.core, "nestopia");
    let o = client_options(&entries[0].room);
    assert_eq!(
        (o.ip.as_str(), o.port, o.core.as_str()),
        ("1.1.1.1", 55435, "fceumm")
    );

    assert_eq!(
        entry_title(&entries[0]),
        format!("Super Mario Bros (USA) [{}]", nes.get_name())
    );
    assert_eq!(entry_title(&entries[2]), "Unknown Game");
    assert!(entry_sub_info(&entries[0]).ends_with("SAME ROM"));
    assert!(entry_sub_info(&entries[1]).contains("UNKNOWN ROM VERSION"));
    assert_eq!(entry_sub_info(&entries[2]), "\u{f11B}  Snes9x ()");
    assert_eq!(
        entry_user_info(&entries[0]),
        "\u{f007}  ann  \u{f0AC}  fr  \u{f108}  linux x64"
    );

    batocera(false);
    unload_systems();
}

/// The labels of the lobby's rows (groups included).
fn labels(gui: &GuiNetPlay) -> Vec<String> {
    let menu = gui.menu().borrow();
    let list = menu.list().borrow();
    list.ilist()
        .entries
        .iter()
        .map(|e| e.data.elements[0].component.borrow().get_value())
        .collect()
}

#[test]
fn lobby_screen() {
    let env = setup();
    let _nes = systems(&env);
    batocera(true);
    system_conf::set("global.netplay.lobby", "");

    TEST_LOBBY.with(|l| *l.borrow_mut() = Ok(LOBBY.to_owned()));
    TEST_URLS.with(|u| u.borrow_mut().clear());
    settings::set_bool("NetPlayShowMissingGames", false);
    let gui = GuiNetPlay::new();
    assert_eq!(TEST_URLS.with(|u| u.borrow().clone()), [DEFAULT_LOBBY]);
    assert!(gui.is_busy());
    gui.state.poll_request();
    assert!(!gui.is_busy());
    let l = labels(&gui);
    assert_eq!(l.len(), 3, "{l:?}");
    assert!(l[1].starts_with("Super Mario Bros (USA) ["));
    assert!(l[2].starts_with("Contra ["));
    // the CRC32 of the game found by name was computed
    assert_eq!(
        gui.lobby_entries()[1]
            .file_data
            .as_ref()
            .unwrap()
            .metadata
            .borrow()
            .get("crc32")
            .len(),
        8
    );

    // SHOW UNAVAILABLE GAMES
    settings::set_bool("NetPlayShowMissingGames", true);
    gui.state.start_request();
    gui.state.poll_request();
    let l = labels(&gui);
    assert_eq!(l.len(), 5, "{l:?}");
    assert_eq!(l[4], "Unknown Game");
    settings::set_bool("NetPlayShowMissingGames", false);

    // LAN answers are listed once the list is shown
    let room = parse_ad_packet(
        &packet(DISCOVERY_RESPONSE_MAGIC, 0xABCD_1234, 55435, 0),
        "10.0.0.2",
    )
    .unwrap();
    let generation = gui.state.generation.get();
    gui.state.on_lan_room(generation, room.clone());
    // the same host again is ignored, an older list's answer too
    gui.state.on_lan_room(generation, room.clone());
    gui.state.on_lan_room(generation - 1, room);
    crate::core::window::flush_deferred();
    let l = labels(&gui);
    assert_eq!(l.len(), 5, "{l:?}");
    assert_eq!(l[0], "LAN GAMES");
    assert!(l[1].starts_with("Super Mario Bros (USA) ["));
    drop(gui);
    assert!(open_state().is_none());

    // nothing found
    TEST_LOBBY.with(|l| *l.borrow_mut() = Ok("[]".to_owned()));
    let gui = GuiNetPlay::new();
    gui.state.poll_request();
    assert_eq!(labels(&gui).len(), 1);
    drop(gui);

    // a failed download says so
    system_conf::set("global.netplay.lobby", "http://example.invalid/list");
    TEST_LOBBY.with(|l| *l.borrow_mut() = Err("Couldn't resolve host name".to_owned()));
    TEST_URLS.with(|u| u.borrow_mut().clear());
    let gui = GuiNetPlay::new();
    gui.state.poll_request();
    assert_eq!(
        TEST_URLS.with(|u| u.borrow().clone()),
        ["http://example.invalid/list"]
    );
    assert!(crate::core::window::peek_gui_id().is_some());
    drop(gui);
    crate::app::guis::test_util::clear_stack();
    system_conf::set("global.netplay.lobby", "");

    batocera(false);
    unload_systems();
}

#[test]
fn help_prompts() {
    let _env = setup();
    batocera(true);
    TEST_LOBBY.with(|l| *l.borrow_mut() = Ok("[]".to_owned()));
    let mut gui = GuiNetPlay::new();
    let prompts = gui.get_help_prompts();
    let last: Vec<&str> = prompts.iter().rev().take(2).map(|p| p.1.as_str()).collect();
    assert_eq!(last, ["launch", "back"]);
    batocera(false);
}

/// Batocera's mouse (I8): a click outside the lobby's menu closes it, one
/// on the menu (its title) does not.
#[test]
fn a_click_outside_the_lobby_closes_it() {
    use crate::core::gui_component::ComponentRef;
    use crate::core::mouse::test_util as mouse;
    let env = setup();
    let _nes = systems(&env);
    batocera(true);
    TEST_LOBBY.with(|l| *l.borrow_mut() = Ok("[]".to_owned()));
    mouse::init();
    let gui = gui_component::make(GuiNetPlay::new());
    gui.borrow().state.poll_request();
    window::push_gui(gui.clone());
    for _ in 0..20 {
        window::update(50);
    }
    let id = gui.borrow().id();
    let gui_ref: ComponentRef = gui.clone();
    let menu: ComponentRef = gui.borrow().menu().clone();
    let (x, y) = mouse::point_in(&gui_ref, &menu, 0.5, 0.02);
    mouse::move_to(x, y);
    mouse::click(x, y);
    window::flush_deferred();
    assert_eq!(window::peek_gui_id(), Some(id));
    mouse::move_to(1, 1);
    mouse::click(1, 1);
    window::flush_deferred();
    assert!(window::peek_gui_id() != Some(id));
    mouse::deinit();
    crate::app::guis::test_util::clear_stack();
    batocera(false);
    unload_systems();
}
