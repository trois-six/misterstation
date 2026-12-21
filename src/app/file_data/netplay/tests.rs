//! Netplay launches of a Batocera installation and of plain ES mode.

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
fn the_log_masks_the_password() {
    // upstream 842be0bf, with the quoted or escaped word masked whole
    assert_eq!(mask_password("emu -rom a.nes"), "emu -rom a.nes");
    assert_eq!(
        mask_password("emu -netplaypass pass -netplaysession x"),
        "emu -netplaypass *** -netplaysession x"
    );
    assert_eq!(
        mask_password("emu -netplaypass \"p a s\\\"s\" -x"),
        "emu -netplaypass *** -x"
    );
    assert_eq!(
        mask_password("emu -netplaypass 'a b' -netplaypass c\\ d"),
        "emu -netplaypass *** -netplaypass ***"
    );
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
    // a host name
    o.ip = "host-2.lan".to_owned();
    o.session = "YWJjZGVmZ2hpams=".to_owned();
    o.netplay_client_password = "p a s s".to_owned();
    let e = crate::app::file_data::expand_command("emulatorlauncher %NETPLAY%", |_| {
        Some(crate::app::file_data::PlaceholderValue::pieces(
            argument_pieces(&o, false),
        ))
    });
    assert_eq!(
        e.command,
        "emulatorlauncher -netplaymode spectator -netplayport 55435 -netplayip \
         host-2.lan -netplaysession YWJjZGVmZ2hpams= -netplaypass \"p a s s\""
    );
    // SEC-13: a room announcing anything else adds no argument at all
    o.ip = "1.2.3.4;reboot".to_owned();
    assert_eq!(argument(&o), "");
}

#[test]
fn netplay_needs_a_batocera_installation_and_a_netplay_core() {
    let env = setup();
    let (nes, snes) = systems(&env, "emulatorlauncher %CORE% %ROM%");

    batocera(false);
    system_conf::set("global.netplay", "1");
    // plain ES mode: on, but `emulatorlauncher` is not RetroArch
    assert!(!is_netplay_supported(&game(&nes)));
    assert!(is_enabled());
    assert!(!is_activated());
    // a MiSTer: never
    crate::app::mister::framebuffer::set_test_is_mister(Some(true));
    assert!(!is_enabled());
    crate::app::mister::framebuffer::set_test_is_mister(None);
    system_conf::set("global.netplay", "");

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
        ip: "1.2.3.4".to_owned(),
        port: 55435,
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
    // nor for a room announcing what no emulator can be given (SEC-13)
    assert_eq!(
        resolve_launch_options(
            &game(&nes),
            LaunchGameOptions {
                ip: "1.2.3.4 --appendconfig /tmp/x".to_owned(),
                ..client.clone()
            }
        )
        .net_play_mode,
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

/// A `nes` system whose `retroarch` emulator runs `command` (cores
/// `fceumm`, default, and `nestopia`); one game.
fn es_system(env: &Env, command: &str) -> SystemDataRef {
    env.write("nes/Mario.nes", "");
    let nes = format!(
        "<emulators><emulator name=\"retroarch\" command=\"{command}\"><cores>\
         <core default=\"true\">fceumm</core><core>nestopia</core></cores></emulator>\
         </emulators>"
    );
    load_systems(env, &[("nes", &nes)])[0].clone()
}

#[test]
fn retroarch_commands() {
    for (template, launches, appends) in [
        ("retroarch -L /cores/fceumm.so %ROM%", true, true),
        (
            "/usr/bin/retroarch -L %CORE% %ROM% >/dev/null 2>&1",
            true,
            true,
        ),
        ("\"/opt/My Apps/RetroArch\" %ROM%", true, true),
        ("RetroArch.exe -L x %ROM%", true, true),
        ("~/Apps/RetroArch-Linux-x86_64.AppImage %ROM%", true, true),
        ("flatpak run org.libretro.RetroArch %ROM%", true, true),
        // RetroArch is not the last program: %NETPLAY% is needed
        ("retroarch %ROM%; echo done", true, false),
        ("retroarch %ROM% && echo done", true, false),
        ("retroarch %ROM% | tee log", true, false),
        ("retroarch %ROM% &", true, false),
        ("retroarch $(cat args) %ROM%", true, false),
        // a comment: the shell would not read an appended argument
        ("retroarch %ROM% # nowhere", true, false),
        ("retroarch %ROM%#1.nes", true, true),
        // the script of an inner shell is one word
        ("sh -c \"retroarch -L x %ROM%\"", false, false),
        ("retroarch \"%ROM%", true, false),
        // not RetroArch: its configuration, its folder, another program
        (
            "mednafen --config ~/.config/retroarch/retroarch.cfg %ROM%",
            false,
            false,
        ),
        (
            "/opt/retropie/supplementary/runcommand/runcommand.sh 0 _SYS_ nes %ROM%",
            false,
            false,
        ),
        ("emulatorlauncher %ROM%", false, false),
    ] {
        assert_eq!(launches_retroarch(template), launches, "{template}");
        assert_eq!(appends_to_retroarch(template), appends, "{template}");
        assert_eq!(command_takes_netplay(template), appends, "{template}");
    }
    assert!(command_takes_netplay("runcommand.sh 0 nes %ROM% %NETPLAY%"));
}

#[test]
fn retroarch_arguments_of_each_mode() {
    let _lock = crate::core::test_lock::lock();
    system_conf::set("global.netplay.nickname", "Joe Bloggs");
    system_conf::set("global.netplay.port", "55435");
    let text = |o: &LaunchGameOptions| {
        crate::app::file_data::PlaceholderValue::pieces(argument_pieces(o, true)).text()
    };
    let mut o = LaunchGameOptions::default();
    assert_eq!(text(&o), "");
    o.net_play_mode = NetPlayMode::Server;
    // Batocera's Windows text, the nickname quoted (Batocera bug fixed)
    assert_eq!(text(&o), "--host --port 55435 --nick \"Joe Bloggs\"");
    // Batocera bug fixed: no `--port` without a port
    system_conf::set("global.netplay.port", "");
    assert_eq!(text(&o), "--host --nick \"Joe Bloggs\"");
    o = LaunchGameOptions {
        net_play_mode: NetPlayMode::Client,
        ip: "1.2.3.4".to_owned(),
        port: 55436,
        ..LaunchGameOptions::default()
    };
    assert_eq!(
        text(&o),
        "--connect 1.2.3.4 --port 55436 --nick \"Joe Bloggs\""
    );
    // watching: RetroArch has no argument for it (Batocera's Windows
    // text); a relay's session added (Batocera bug fixed); no password
    // argument in RetroArch
    o.net_play_mode = NetPlayMode::Spectator;
    o.session = "abc_12".to_owned();
    o.netplay_client_password = "pass".to_owned();
    assert_eq!(
        text(&o),
        "--connect 1.2.3.4 --port 55436 --nick \"Joe Bloggs\" --mitm-session abc_12"
    );
    system_conf::set("global.netplay.nickname", "");
}

/// SEC-13: the lobby is fetched over plain HTTP, so its rooms choose the
/// address, port and relay session a launch would hand the emulator.
#[test]
fn hostile_rooms_are_refused() {
    for host in [
        "1.2.3.4",
        "::1",
        "fe80::1%eth0",
        "host",
        "host-2.lan",
        "RetroArch.example.com.",
    ] {
        // a trailing dot ends with an empty label, as a host name cannot
        assert_eq!(
            is_valid_host(host),
            host != "RetroArch.example.com." && host != "fe80::1%eth0",
            "{host}"
        );
    }
    for host in [
        "",
        " ",
        "1.2.3.4 --appendconfig /tmp/x",
        "1.2.3.4;reboot",
        "$(reboot)",
        "`reboot`",
        "1.2.3.4\n--verbose",
        "-L/tmp/x",
        "a..b",
        "a_b",
        "host/../x",
    ] {
        assert!(!is_valid_host(host), "{host}");
    }
    assert!(is_valid_host(&"a".repeat(MAX_LABEL_LEN)));
    assert!(!is_valid_host(&"a".repeat(MAX_LABEL_LEN + 1)));
    assert!(!is_valid_host(&vec!["ab"; 100].join(".")));

    // the relay session: RetroArch's base64 of a 12-byte identifier
    for session in ["YWJjZGVmZ2hpams=", "abc_12", "a-b"] {
        assert!(is_valid_session(session), "{session}");
    }
    for session in ["", " ", "a b", "a;b", "a$b", "a\"b", &"a".repeat(32)] {
        assert!(!is_valid_session(session), "{session}");
    }

    assert!(is_valid_port(1) && is_valid_port(65535));
    for port in [0, -1, 65536, i32::MAX, i32::MIN] {
        assert!(!is_valid_port(port), "{port}");
    }

    // a joining launch takes them; hosting and a local game take nothing
    // from the network
    let hostile = LaunchGameOptions {
        net_play_mode: NetPlayMode::Client,
        ip: "1.2.3.4 --appendconfig /tmp/x".to_owned(),
        port: 55435,
        ..LaunchGameOptions::default()
    };
    assert!(!are_options_usable(&hostile));
    assert!(are_options_usable(&LaunchGameOptions {
        net_play_mode: NetPlayMode::Server,
        ..hostile.clone()
    }));
    assert!(are_options_usable(&LaunchGameOptions {
        net_play_mode: NetPlayMode::Disabled,
        ..hostile.clone()
    }));
    let usable = |ip: &str, port, session: &str| {
        are_options_usable(&LaunchGameOptions {
            ip: ip.to_owned(),
            port,
            session: session.to_owned(),
            ..hostile.clone()
        })
    };
    assert!(usable("1.2.3.4", 55435, ""));
    assert!(usable("1.2.3.4", 55435, "YWJjZGVmZ2hpams="));
    assert!(!usable("1.2.3.4", 0, ""));
    assert!(!usable("1.2.3.4", 70000, ""));
    assert!(!usable("1.2.3.4", 55435, "x --appendconfig /tmp/x"));
    // watching is checked as joining is
    assert!(!are_options_usable(&LaunchGameOptions {
        net_play_mode: NetPlayMode::Spectator,
        ..hostile
    }));
}

/// SEC-13: a hostile room reaching a launch adds no argument, and the
/// hosting port of the settings is a port or nothing.
#[test]
fn hostile_values_add_no_argument() {
    let _lock = crate::core::test_lock::lock();
    system_conf::set("global.netplay.nickname", "Joe");
    let client = |ip: &str, port, session: &str| LaunchGameOptions {
        net_play_mode: NetPlayMode::Client,
        ip: ip.to_owned(),
        port,
        session: session.to_owned(),
        ..LaunchGameOptions::default()
    };
    let text = |o: &LaunchGameOptions, retroarch| {
        crate::app::file_data::PlaceholderValue::pieces(argument_pieces(o, retroarch)).text()
    };
    for retroarch in [false, true] {
        assert_eq!(text(&client("1.2.3.4 --flag", 55435, ""), retroarch), "");
        assert_eq!(text(&client("1.2.3.4", 0, ""), retroarch), "");
        assert_eq!(text(&client("1.2.3.4", 55435, "a b"), retroarch), "");
        assert!(!text(&client("1.2.3.4", 55435, ""), retroarch).is_empty());
    }
    // the hosting port: `--port` left out when the setting holds no port
    let host = LaunchGameOptions {
        net_play_mode: NetPlayMode::Server,
        ..LaunchGameOptions::default()
    };
    system_conf::set("global.netplay.port", "55435 --appendconfig /tmp/x");
    assert_eq!(text(&host, true), "--host --nick Joe");
    system_conf::set("global.netplay.port", "0");
    assert_eq!(text(&host, true), "--host --nick Joe");
    system_conf::set("global.netplay.port", "55435");
    assert_eq!(text(&host, true), "--host --port 55435 --nick Joe");
    system_conf::set("global.netplay.port", "");
    system_conf::set("global.netplay.nickname", "");
}

#[test]
fn plain_es_mode_launches() {
    let env = setup();
    let nes = es_system(&env, "retroarch -L /cores/%CORE%_libretro.so %ROM%");
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path().to_str().unwrap();
    let mario = game(&nes);
    let rom = crate::core::utils::file_system_util::get_escaped_path(mario.get_path());
    runner::reset();
    runner::set_ip_address("192.168.1.2");
    batocera(false);
    system_conf::set("global.netplay.nickname", "");
    system_conf::set("global.netplay.port", "55435");
    settings::set_bool("NetPlayAutomaticallyCreateLobby", false);
    let host = LaunchGameOptions {
        net_play_mode: NetPlayMode::Server,
        ..LaunchGameOptions::default()
    };

    // netplay off: nothing changes (no game supports it, the command as
    // is, no nickname written, no CRC index for the system)
    assert!(is_activated());
    assert!(!is_available());
    assert!(!is_netplay_supported(&mario));
    assert!(!nes.is_netplay_supported());
    assert_eq!(
        resolve_launch_options(&mario, host.clone()),
        LaunchGameOptions::default()
    );
    set_pending(&mario, host.clone());
    assert_eq!(
        mario.launch_command_in(true, tmp).command,
        format!("retroarch -L /cores/fceumm_libretro.so {rom}")
    );
    assert_eq!(system_conf::get("global.netplay.nickname"), "");

    // netplay on
    system_conf::set("global.netplay", "1");
    assert!(is_available());
    assert!(is_netplay_supported(&mario));
    assert!(nes.is_netplay_supported());
    assert_eq!(
        resolve_launch_options(&mario, host.clone()).net_play_mode,
        NetPlayMode::Server
    );
    // a plain launch: the command as is, no nickname written
    clear_pending();
    assert_eq!(
        mario.launch_command_in(true, tmp).command,
        format!("retroarch -L /cores/fceumm_libretro.so {rom}")
    );
    assert_eq!(system_conf::get("global.netplay.nickname"), "");
    // hosting: RetroArch's arguments at the end, the default nickname
    set_pending(&mario, host);
    assert_eq!(
        mario.launch_command_in(true, tmp).command,
        format!(
            "retroarch -L /cores/fceumm_libretro.so {rom} --host --port 55435 \
             --nick \"MISTERSTATION Player\""
        )
    );
    assert_eq!(
        system_conf::get("global.netplay.nickname"),
        "MISTERSTATION Player"
    );
    // joining with the host's core: the command's own %CORE% switches, no
    // `-emulator` / `-core` added
    let join = |ip: &str| LaunchGameOptions {
        net_play_mode: NetPlayMode::Client,
        ip: ip.to_owned(),
        port: 55435,
        core: "nestopia".to_owned(),
        ..LaunchGameOptions::default()
    };
    set_pending(&mario, join("10.0.0.5"));
    assert_eq!(
        mario.launch_command_in(true, tmp).command,
        format!(
            "retroarch -L /cores/nestopia_libretro.so {rom} --connect 10.0.0.5 \
             --port 55435 --nick \"MISTERSTATION Player\""
        )
    );
    // SEC-13: a hostile room is refused, the game launches without netplay
    // (and without `%NETPLAY%` added to its command)
    let hostile = join("10.0.0.5 --appendconfig /tmp/x");
    assert_eq!(
        resolve_launch_options(&mario, hostile.clone()),
        LaunchGameOptions::default()
    );
    set_pending(&mario, hostile);
    assert_eq!(
        mario.launch_command_in(true, tmp).command,
        format!("retroarch -L /cores/fceumm_libretro.so {rom}"),
        "the game's own core, no netplay argument"
    );
    // the startup game's command has no netplay
    assert_eq!(
        mario.launch_command_in(false, tmp).command,
        format!("retroarch -L /cores/fceumm_libretro.so {rom}")
    );

    // a MiSTer: nothing
    crate::app::mister::framebuffer::set_test_is_mister(Some(true));
    assert!(!is_netplay_supported(&mario));
    assert_eq!(
        mario.launch_command_in(true, tmp).command,
        format!("retroarch -L /cores/fceumm_libretro.so {rom}")
    );
    crate::app::mister::framebuffer::set_test_is_mister(None);

    clear_pending();
    system_conf::set("global.netplay", "");
    system_conf::set("global.netplay.nickname", "");
    system_conf::set("global.netplay.port", "");
    runner::reset();
    unload_systems();
}

#[test]
fn plain_es_mode_netplay_placeholder() {
    let env = setup();
    // a command RetroArch's arguments cannot be appended to: %NETPLAY%
    // places them; another program gets Batocera's arguments
    let nes = es_system(&env, "retroarch %NETPLAY% %ROM% > /tmp/log; sync");
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path().to_str().unwrap();
    let mario = game(&nes);
    let rom = crate::core::utils::file_system_util::get_escaped_path(mario.get_path());
    batocera(false);
    system_conf::set("global.netplay", "1");
    system_conf::set("global.netplay.nickname", "Joe");
    system_conf::set("global.netplay.port", "55435");
    assert!(is_netplay_supported(&mario));
    let host = LaunchGameOptions {
        net_play_mode: NetPlayMode::Server,
        ..LaunchGameOptions::default()
    };
    set_pending(&mario, host.clone());
    assert_eq!(
        mario.launch_command_in(true, tmp).command,
        format!("retroarch --host --port 55435 --nick Joe {rom} > /tmp/log; sync")
    );
    // nothing while netplay is off
    system_conf::set("global.netplay", "0");
    assert_eq!(
        mario.launch_command_in(true, tmp).command,
        format!("retroarch  {rom} > /tmp/log; sync")
    );
    unload_systems();

    let nes = es_system(&env, "my-emulator %ROM% %NETPLAY%");
    let mario = game(&nes);
    let rom = crate::core::utils::file_system_util::get_escaped_path(mario.get_path());
    system_conf::set("global.netplay", "1");
    set_pending(&mario, host);
    assert_eq!(
        mario.launch_command_in(true, tmp).command,
        format!("my-emulator {rom} -netplaymode host")
    );
    // a command with neither: no netplay
    unload_systems();
    let nes = es_system(&env, "retroarch %ROM%; sync");
    assert!(!is_netplay_supported(&game(&nes)));
    assert!(!is_activated());

    clear_pending();
    system_conf::set("global.netplay", "");
    system_conf::set("global.netplay.nickname", "");
    system_conf::set("global.netplay.port", "");
    unload_systems();
}
