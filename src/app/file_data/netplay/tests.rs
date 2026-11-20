//! Netplay launches of a Batocera installation.

use super::*;
use crate::app::api_system::runner;
use crate::app::file_data::FileDataRef;
use crate::app::system_data::SystemDataRef;
use crate::app::views::view_controller::test_util::{Env, load_systems, setup, unload_systems};

/// A `nes` system whose `libretro` emulator has the netplay cores
/// `fceumm` (default) and `nestopia`, and a `snes` system without
/// netplay; one game each.
fn systems(env: &Env, command: &str) -> (SystemDataRef, SystemDataRef) {
    env.write("nes/Mario.nes", "");
    env.write("snes/Zelda.nes", "");
    let nes = format!(
        "<emulators><emulator name=\"libretro\" command=\"{command}\"><cores>\
         <core default=\"true\" netplay=\"true\">fceumm</core>\
         <core netplay=\"true\">nestopia</core></cores></emulator>\
         <emulator name=\"mesen\"><cores><core>mesen</core></cores></emulator></emulators>"
    );
    let v = load_systems(env, &[("nes", &nes), ("snes", "")]);
    (v[0].clone(), v[1].clone())
}

fn game(system: &SystemDataRef) -> FileDataRef {
    system.get_root_folder().get_children()[0].clone()
}

fn batocera(on: bool) {
    crate::core::installation::set_batocera_for_test(on);
    system_conf::set("global.netplay", if on { "1" } else { "" });
}

#[test]
fn arguments_of_each_mode() {
    let mut o = LaunchGameOptions::default();
    assert_eq!(argument(&o), "");
    o.net_play_mode = NetPlayMode::Server;
    assert_eq!(argument(&o), "-netplaymode host");
    o = LaunchGameOptions {
        net_play_mode: NetPlayMode::Client,
        ip: "1.2.3.4".to_owned(),
        port: 55435,
        ..LaunchGameOptions::default()
    };
    assert_eq!(
        argument(&o),
        "-netplaymode client -netplayport 55435 -netplayip 1.2.3.4"
    );
    o.net_play_mode = NetPlayMode::Spectator;
    o.session = "abc_12".to_owned();
    o.netplay_client_password = "pass".to_owned();
    assert_eq!(
        argument(&o),
        "-netplaymode spectator -netplayport 55435 -netplayip 1.2.3.4 \
         -netplaysession abc_12 -netplaypass pass"
    );
    // Batocera's text (a launch adds backslashes where it would run
    // anything: `expand_command`)
    o.ip = "1.2.3.4;reboot".to_owned();
    o.session = "x'y".to_owned();
    o.netplay_client_password = String::new();
    assert_eq!(
        argument(&o),
        "-netplaymode spectator -netplayport 55435 -netplayip 1.2.3.4;reboot \
         -netplaysession x'y"
    );
    let e = crate::app::file_data::expand_command("emulatorlauncher %NETPLAY%", |_| {
        Some(crate::app::file_data::PlaceholderValue::pieces(
            argument_pieces(&o),
        ))
    });
    assert_eq!(
        e.command,
        "emulatorlauncher -netplaymode spectator -netplayport 55435 -netplayip \
         1.2.3.4\\;reboot -netplaysession x\\'y"
    );
}

#[test]
fn netplay_needs_a_batocera_installation_and_a_netplay_core() {
    let env = setup();
    let (nes, snes) = systems(&env, "emulatorlauncher %CORE% %ROM%");

    batocera(false);
    system_conf::set("global.netplay", "1");
    assert!(!is_netplay_supported(&game(&nes)));
    assert!(!is_enabled());
    assert!(!is_activated());

    batocera(true);
    assert!(is_available());
    assert!(is_netplay_supported(&game(&nes)));
    assert!(!is_netplay_supported(&game(&snes)));
    // the game's core
    system_conf::set("nes.emulator", "mesen");
    assert!(!is_netplay_supported(&game(&nes)));
    system_conf::set("nes.emulator", "");
    // global.netplay off
    system_conf::set("global.netplay", "0");
    assert!(!is_netplay_supported(&game(&nes)));
    assert!(!is_available());
    // still activated: a system supports it
    assert!(is_activated());

    batocera(false);
    unload_systems();
}

#[test]
fn launch_rules() {
    let env = setup();
    let (nes, snes) = systems(&env, "emulatorlauncher %ROM%");
    runner::reset();
    runner::set_ip_address("192.168.1.2");

    // off a Batocera installation: never
    batocera(false);
    let client = LaunchGameOptions {
        net_play_mode: NetPlayMode::Client,
        ..LaunchGameOptions::default()
    };
    assert_eq!(
        resolve_launch_options(&game(&nes), client.clone()),
        LaunchGameOptions::default()
    );

    batocera(true);
    settings::set_bool("NetPlayAutomaticallyCreateLobby", false);
    assert_eq!(
        resolve_launch_options(&game(&nes), client.clone()).net_play_mode,
        NetPlayMode::Client
    );
    assert_eq!(
        resolve_launch_options(&game(&nes), LaunchGameOptions::default()).net_play_mode,
        NetPlayMode::Disabled
    );
    // AUTOMATICALLY CREATE LOBBY: every launch hosts
    settings::set_bool("NetPlayAutomaticallyCreateLobby", true);
    assert_eq!(
        resolve_launch_options(&game(&nes), LaunchGameOptions::default()).net_play_mode,
        NetPlayMode::Server
    );
    // not for a game without netplay
    assert_eq!(
        resolve_launch_options(&game(&snes), client.clone()).net_play_mode,
        NetPlayMode::Disabled
    );
    // nor without an address
    runner::set_ip_address(NOT_CONNECTED);
    assert_eq!(
        resolve_launch_options(&game(&nes), client).net_play_mode,
        NetPlayMode::Disabled
    );
    settings::set_bool("NetPlayAutomaticallyCreateLobby", false);

    batocera(false);
    runner::reset();
    unload_systems();
}

#[test]
fn launch_commands() {
    let env = setup();
    let (nes, _) = systems(&env, "emulatorlauncher -system nes -rom %ROM%");
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path().to_str().unwrap();
    let mario = game(&nes);
    let rom = crate::core::utils::file_system_util::get_escaped_path(mario.get_path());

    batocera(true);
    system_conf::set("global.netplay.nickname", "");

    // no netplay: the command as is
    let lc = mario.launch_command_in(true, tmp);
    assert_eq!(
        lc.command,
        format!("emulatorlauncher -system nes -rom {rom}")
    );
    // the nickname gets Batocera's default
    assert_eq!(
        system_conf::get("global.netplay.nickname"),
        "BATOCERA Player"
    );

    // hosting: %NETPLAY% added (the core declares netplay)
    set_pending(
        &mario,
        LaunchGameOptions {
            net_play_mode: NetPlayMode::Server,
            ..LaunchGameOptions::default()
        },
    );
    assert_eq!(
        mario.launch_command_in(true, tmp).command,
        format!("emulatorlauncher -system nes -rom {rom} -netplaymode host")
    );

    // joining with the host's core: the emulator and core switch
    set_pending(
        &mario,
        LaunchGameOptions {
            net_play_mode: NetPlayMode::Client,
            ip: "10.0.0.5".to_owned(),
            port: 55435,
            core: "nestopia".to_owned(),
            ..LaunchGameOptions::default()
        },
    );
    assert_eq!(
        mario.launch_command_in(true, tmp).command,
        format!(
            "emulatorlauncher -system nes -rom {rom} -emulator libretro -core nestopia \
             -netplaymode client -netplayport 55435 -netplayip 10.0.0.5"
        )
    );
    // the startup game's command has no netplay
    assert_eq!(
        mario.launch_command_in(false, tmp).command,
        format!("emulatorlauncher -system nes -rom {rom}")
    );
    // options of another game are not used
    clear_pending();
    assert_eq!(
        mario.launch_command_in(true, tmp).command,
        format!("emulatorlauncher -system nes -rom {rom}")
    );

    // off a Batocera installation: nothing
    batocera(false);
    set_pending(
        &mario,
        LaunchGameOptions {
            net_play_mode: NetPlayMode::Server,
            ..LaunchGameOptions::default()
        },
    );
    assert_eq!(
        mario.launch_command_in(true, tmp).command,
        format!("emulatorlauncher -system nes -rom {rom}")
    );
    clear_pending();
    unload_systems();
}

#[test]
fn forced_core_needs_an_emulator_with_it() {
    let env = setup();
    let (nes, _) = systems(&env, "emulatorlauncher %ROM%");
    let mut o = LaunchGameOptions {
        net_play_mode: NetPlayMode::Client,
        core: "mesen".to_owned(),
        ..LaunchGameOptions::default()
    };
    assert_eq!(
        forced_core(&nes, &o, "fceumm"),
        Some(("mesen".to_owned(), "mesen".to_owned()))
    );
    // the same core, an unknown one, hosting: no switch
    assert_eq!(forced_core(&nes, &o, "mesen"), None);
    o.core = "snes9x".to_owned();
    assert_eq!(forced_core(&nes, &o, "fceumm"), None);
    o.core = "nestopia".to_owned();
    o.net_play_mode = NetPlayMode::Server;
    assert_eq!(forced_core(&nes, &o, "fceumm"), None);
    // Batocera bug fixed: watching switches too
    o.net_play_mode = NetPlayMode::Spectator;
    assert_eq!(
        forced_core(&nes, &o, "fceumm"),
        Some(("libretro".to_owned(), "nestopia".to_owned()))
    );
    unload_systems();
}
