//! Characterization of the main menu of a Batocera installation (the
//! scripts through `api_system`'s fake: no command runs).

use super::super::super::gui_settings::test_util::*;
use super::super::tests::*;
use super::system::{audio_entry, storage_entry};
use super::*;
use crate::app::api_system::runner::{self as fake, take_commands};
use crate::core::installation;

/// A Batocera installation with `batocera.conf` in the test home and the
/// scripts' fake reset; `executables` are in `/usr/bin`.
fn batocera(env: &Env, executables: &[&str]) {
    installation::set_batocera_for_test(true);
    system_conf::reset_conf();
    std::fs::write(env.home.path().join("batocera.conf"), "").unwrap();
    fake::reset();
    fake::set_executables(executables);
    set_defaults();
}

fn cleanup() {
    fake::reset();
    system_conf::reset_conf();
    ext::take_log();
}

/// Position of `label` in `labels`.
fn pos(labels: &[String], label: &str) -> usize {
    labels
        .iter()
        .position(|l| l == label)
        .unwrap_or_else(|| panic!("no row {label} in {labels:?}"))
}

/// Whether `labels` holds `label`.
fn has(labels: &[String], label: &str) -> bool {
    labels.iter().any(|l| l == label)
}

/// Whether `labels` holds `wanted` in this order.
fn in_order(labels: &[String], wanted: &[&str]) -> bool {
    let positions: Vec<usize> = wanted.iter().map(|w| pos(labels, w)).collect();
    positions.windows(2).all(|w| w[0] < w[1])
}

#[test]
fn main_menu_has_batocera_entries_in_its_order() {
    let env = Env::new();
    batocera(&env, &["batocera-wifi"]);
    let menu = GuiMenu::new();
    let mut expected = Vec::new();
    if menu_stubs::retro_achievements().is_some() {
        expected.push("RETROACHIEVEMENTS");
    }
    expected.extend([
        "GAME SETTINGS",
        "CONTROLLER & BLUETOOTH SETTINGS",
        "USER INTERFACE SETTINGS",
        "GAME COLLECTION SETTINGS",
        "SOUND SETTINGS",
        "NETWORK SETTINGS",
        "SCRAPER",
        "UPDATES & DOWNLOADS",
        "SYSTEM SETTINGS",
        "QUIT",
    ]);
    assert_eq!(labels(menu.menu()), expected);
    // Batocera's prompts
    let mut menu = menu;
    assert_eq!(
        menu.get_help_prompts(),
        [
            ("up/down".to_owned(), "choose".to_owned()),
            ("b".to_owned(), "select".to_owned()),
            ("start".to_owned(), "close".to_owned()),
        ]
    );
    drop(menu);

    // no NETWORK SETTINGS without batocera-wifi
    fake::set_executables(&[]);
    let menu = GuiMenu::new();
    assert!(!has(&labels(menu.menu()), "NETWORK SETTINGS"));
    // no script ran to build the menu
    assert!(take_commands().is_empty());
    cleanup();
}

#[test]
fn restricted_main_menu() {
    let env = Env::new();
    batocera(&env, &[]);
    settings::set_string("UIMode", "Kid");
    let menu = GuiMenu::new();
    let labels = labels(menu.menu());
    assert!(in_order(
        &labels,
        &["INFORMATION", "UNLOCK USER INTERFACE MODE", "QUIT"]
    ));
    assert!(!has(&labels, "SOUND SETTINGS"));
    drop(menu);
    set_defaults();
    cleanup();
}

#[test]
fn elsewhere_the_menu_is_unchanged() {
    let _env = Env::new();
    set_defaults();
    let menu = GuiMenu::new();
    assert_eq!(labels(menu.menu()), main_entries_full());
}

#[test]
fn game_settings_rows() {
    let env = Env::new();
    batocera(&env, &["batocera-resolution"]);
    fake::set_output(
        "batocera-resolution listModes",
        &[
            "max-1920x1080:maximum 1920x1080",
            "1280x720.60:1280x720 60Hz",
        ],
        0,
    );
    open_games_settings();
    let labels = top_settings_labels();
    assert!(in_order(
        &labels,
        &[
            "UPDATE GAMELISTS",
            "RETROACHIEVEMENT SETTINGS",
            "AUTO SAVE/LOAD",
            "INCREMENTAL SAVESTATES",
            "SHOW SAVESTATE MANAGER",
            "GAME ASPECT RATIO",
            "VIDEO MODE",
            "SMOOTH GAMES (BILINEAR FILTERING)",
            "REWIND",
            "INTEGER SCALING (PIXEL PERFECT)",
            "LATENCY REDUCTION",
            "AI GAME TRANSLATION",
        ]
    ));
    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    // the modes come from another thread: AUTO until then
    let (names, _) = options::<String>(&menu, pos(&labels, "VIDEO MODE"));
    assert_eq!(names, ["AUTO"]);
    run_posted();
    let (names, selected) = options::<String>(&menu, pos(&labels, "VIDEO MODE"));
    assert_eq!(names, ["AUTO", "maximum 1920x1080", "1280x720 60Hz"]);
    assert_eq!(selected, ["auto"]);
    let (names, selected) = options::<String>(&menu, pos(&labels, "GAME ASPECT RATIO"));
    assert_eq!(names.len(), RATIOS.len());
    assert_eq!(names[0], "1/1");
    assert_eq!(selected, ["auto"]);

    // the switch and the lists saved to batocera.conf when it closes
    {
        let c = row_component(&menu, pos(&labels, "AUTO SAVE/LOAD"));
        let mut c = c.borrow_mut();
        let sw = c.as_any_mut().downcast_mut::<SwitchComponent>().unwrap();
        sw.set_state(true);
    }
    clear_stack();
    assert_eq!(system_conf::get("global.autosave"), "1");
    // `auto` removes the key when batocera.conf is written
    assert_eq!(system_conf::get("global.videomode"), "auto");
    cleanup();
}

#[test]
fn latency_reduction_keys() {
    let env = Env::new();
    batocera(&env, &[]);
    system_conf::set("global.runahead", "2");
    open_latency_reduction_configuration("global");
    let labels = top_settings_labels();
    assert!(in_order(
        &labels,
        &[
            "RUN-AHEAD FRAMES",
            "USE SECOND INSTANCE FOR RUN-AHEAD",
            "AUTO FRAME DELAY",
            "VARIABLE REFRESH RATE",
        ]
    ));
    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    let (_, selected) = options::<String>(&menu, pos(&labels, "RUN-AHEAD FRAMES"));
    assert_eq!(selected, ["2"]);
    clear_stack();
    assert_eq!(system_conf::get("global.runahead"), "2");
    assert_eq!(system_conf::get("global.secondinstance"), "");
    cleanup();
}

#[test]
fn ui_settings_rows_and_reloads() {
    let env = Env::new();
    batocera(&env, &[]);
    open_ui_settings();
    let labels = top_settings_labels();
    assert!(in_order(
        &labels,
        &[
            "SCREENSAVER SETTINGS",
            "LIST TRANSITION",
            "GAME LAUNCH TRANSITION",
            "GAME MEDIAS DURING FAST SCROLLING",
            "TEXT SCROLL SPEED",
            "ARTWORK ASPECT RATIO",
            "HOLD SHORTCUTS",
            "SHOW CLOCK",
            "ON-SCREEN HELP",
            "SHOW FAVORITES ON TOP",
            "SHOW HIDDEN FILES",
            "SHOW FOLDERS",
            "SHOW FOLDERS FIRST",
            "SHOW '..' PARENT FOLDER",
            "SHOW FILENAMES INSTEAD",
            "SHOW TAGS ICONS",
            "SHOW REGION FLAG",
            "SHOW SAVESTATE ICON",
            "SHOW MANUAL ICON",
            "SHOW MULTIPLE VERSIONS ICON",
            "SHOW RETROACHIEVEMENTS ICON",
            "SHOW GUN ICON",
            "SHOW WHEEL ICON",
            "SHOW TRACKBALL ICON",
            "SHOW SPINNER ICON",
        ]
    ));
    // the description row's label
    assert!(
        labels
            .iter()
            .any(|l| l.starts_with("IGNORE LEADING ARTICLES"))
    );

    // closing without a change reloads nothing
    clear_stack();
    assert_eq!(ext::take_log(), Vec::<String>::new());

    // SHOW FILENAMES INSTEAD: the collections and the views
    open_ui_settings();
    let labels = top_settings_labels();
    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    {
        let c = row_component(&menu, pos(&labels, "SHOW FILENAMES INSTEAD"));
        let mut c = c.borrow_mut();
        let sw = c.as_any_mut().downcast_mut::<SwitchComponent>().unwrap();
        let state = sw.get_state();
        sw.set_state(!state);
    }
    clear_stack();
    let log = ext::take_log();
    assert!(log.iter().any(|l| l == "update systems list"), "{log:?}");
    assert!(log.iter().any(|l| l.starts_with("reload all")), "{log:?}");
    settings::set_bool("ShowFilenames", false);
    cleanup();
}

#[test]
fn sound_settings_rows() {
    let env = Env::new();
    batocera(&env, &[]);
    open_sound_settings();
    let labels = top_settings_labels();
    assert!(in_order(
        &labels,
        &[
            "SYSTEM VOLUME",
            "MUSIC VOLUME",
            "SHOW OVERLAY WHEN VOLUME CHANGES",
            "FRONTEND MUSIC",
            "DISPLAY SONG TITLES",
            "SONG TITLE DISPLAY DURATION",
            "ONLY PLAY SYSTEM-SPECIFIC MUSIC FOLDER",
            "PLAY SYSTEM-SPECIFIC MUSIC",
            "LOWER MUSIC WHEN PLAYING VIDEO",
            "SELECTION OF FAVORITE SONGS",
            "ENABLE NAVIGATION SOUNDS",
            "ENABLE VIDEO PREVIEW AUDIO",
        ]
    ));
    take_without_saving();
    cleanup();
}

#[test]
fn network_settings_and_wifi() {
    let env = Env::new();
    batocera(&env, &["batocera-wifi"]);
    fake::set_ip_address("192.168.1.20");
    fake::set_code("ping -c 1 -W 2 -t 255 8.8.8.8", 1);
    fake::set_code("ping -c 1 -W 2 -t 255 1.1.1.1", 1);
    fake::set_code("ping -c 1 -W 2 -t 255 9.9.9.9", 1);

    // Wi-Fi off: no network rows
    open_network_settings(false);
    let labels = top_settings_labels();
    assert!(in_order(
        &labels,
        &[
            "IP ADDRESS",
            "INTERNET STATUS",
            "SHOW NETWORK INDICATOR",
            "HOSTNAME",
            "ENABLE WIFI",
        ]
    ));
    assert!(!has(&labels, "WIFI SSID"));
    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    let status = row_component(&menu, pos(&labels, "INTERNET STATUS"));
    let status_text = || {
        status
            .borrow()
            .as_any()
            .downcast_ref::<TextComponent>()
            .unwrap()
            .text()
            .to_owned()
    };
    // the pings answer in the background: the menu does not wait
    assert_eq!(status_text(), "...");
    run_posted();
    assert_eq!(status_text(), "NOT CONNECTED");
    assert_eq!(take_commands().len(), 3);

    // the switch turns Wi-Fi on at once and reopens the menu with its rows
    system_conf::set("wifi.ssid", "Home");
    system_conf::set("wifi.key", "secret");
    {
        let c = row_component(&menu, pos(&labels, "ENABLE WIFI"));
        let mut c = c.borrow_mut();
        let sw = c.as_any_mut().downcast_mut::<SwitchComponent>().unwrap();
        sw.set_state(true);
    }
    window::flush_deferred();
    assert!(system_conf::get_bool("wifi.enabled", false));
    let commands = take_commands();
    assert!(
        commands.contains(&"batocera-wifi enable 'Home' 'secret' ''".to_owned()),
        "{commands:?}"
    );
    let labels = top_settings_labels();
    assert!(in_order(
        &labels,
        &["ENABLE WIFI", "WIFI SSID", "WIFI KEY", "WIFI COUNTRY"]
    ));
    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    let (names, selected) = options::<String>(&menu, pos(&labels, "WIFI COUNTRY"));
    assert_eq!(names.len(), 250);
    assert_eq!(names[0], "N/A");
    assert_eq!(selected, [""]);

    // WIFI SSID opens the network picker, whose pick fills the row
    fake::set_output("batocera-wifi list", &["Home", "Cafe"], 0);
    // the menu reopened on ENABLE WIFI
    go_to_row(
        &env,
        pos(&labels, "WIFI SSID") - pos(&labels, "ENABLE WIFI"),
    );
    env.press(KEY_B);
    window::flush_deferred();
    assert!(top_is::<crate::app::guis::gui_wifi::GuiWifi>());
    assert_eq!(take_commands(), ["batocera-wifi list"]);
    env.press(KEY_B);
    window::flush_deferred();
    assert!(top_is::<GuiSettings>());
    assert_eq!(system_conf::get("wifi.ssid"), "Home");

    // closing unchanged runs nothing
    clear_stack();
    let commands: Vec<String> = take_commands()
        .into_iter()
        .filter(|c| c.starts_with("batocera-wifi"))
        .collect();
    assert!(commands.is_empty(), "{commands:?}");
    cleanup();
}

/// The networks in `batocera.conf`, in order.
fn saved_networks() -> Vec<(String, String)> {
    (1..5)
        .map(|i| {
            let slot = if i == 1 {
                "wifi".to_owned()
            } else {
                format!("wifi{i}")
            };
            (
                system_conf::get(&format!("{slot}.ssid")),
                system_conf::get(&format!("{slot}.key")),
            )
        })
        .take_while(|(ssid, _)| !ssid.is_empty())
        .collect()
}

fn press_button(name: &str) {
    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    let func = menu
        .borrow()
        .buttons()
        .iter()
        .find(|b| b.borrow().get_text() == name)
        .and_then(|b| b.borrow().get_pressed_func())
        .unwrap_or_else(|| panic!("no button {name}"));
    func();
    window::flush_deferred();
}

fn message() -> String {
    with_top(|b: &crate::core::guis::gui_msg_box::GuiMsgBox| b.msg().borrow().text().to_owned())
}

/// A `batocera-wifi` that keeps several networks, and three of them.
fn several_networks(env: &Env) {
    use crate::app::guis::gui_wifi::tests::SEVERAL_NETWORKS;

    batocera(env, &["batocera-wifi"]);
    fake::set_text("/usr/bin/batocera-wifi", SEVERAL_NETWORKS);
    fake::set_ip_address("192.168.1.20");
    fake::set_output("batocera-wifi connected", &["Cafe"], 0);
    system_conf::set_bool("wifi.enabled", true);
    for (key, value) in [
        ("wifi.ssid", "Home"),
        ("wifi.key", "k1"),
        ("wifi2.ssid", "Cafe"),
        ("wifi2.key", "k2"),
        ("wifi10.ssid", "Far"),
        ("wifi10.key", "k10"),
        ("wifi3.ssid", ""),
        ("wifix.ssid", "not a slot"),
    ] {
        system_conf::set(key, value);
    }
}

/// WI-FI NETWORKS in place of the single one: marked, used, forgotten,
/// added.
#[test]
fn several_wifi_networks() {
    use crate::app::guis::gui_wifi::tests::{pump_loading, run_posted};

    let env = Env::new();
    several_networks(&env);
    open_network_settings(true);
    let labels = top_settings_labels();
    assert!(!has(&labels, "WIFI SSID") && !has(&labels, "WIFI KEY"));
    assert!(in_order(
        &labels,
        &["ENABLE WIFI", "WI-FI NETWORKS", "WIFI COUNTRY"]
    ));
    env.press(KEY_DOWN);
    env.press(KEY_B);
    window::flush_deferred();
    // the list does not wait for the script
    assert_eq!(
        top_settings_labels(),
        ["Home", "Cafe", "Far", "ADD A WI-FI NETWORK"]
    );
    run_posted();
    let marked = ["Home", "Cafe (CONNECTED)", "Far", "ADD A WI-FI NETWORK"];
    assert_eq!(top_settings_labels(), marked);
    take_commands();

    // USE
    fake::set_code("batocera-wifi connect 'Home'", 1);
    env.press(KEY_B);
    window::flush_deferred();
    assert_eq!(top_settings_labels(), ["WIFI SSID", "WIFI KEY"]);
    press_button("USE");
    pump_loading::<super::wifi_networks::Answer>();
    assert_eq!(message(), "UNABLE TO CONNECT TO 'Home'");
    assert_eq!(
        take_commands(),
        ["batocera-wifi connected", "batocera-wifi connect 'Home'"]
    );
    env.press(KEY_B);
    window::flush_deferred();

    // FORGET: asked, then the others move up
    press_button("FORGET");
    assert_eq!(message(), "ARE YOU SURE YOU WANT TO FORGET 'Home' ?");
    env.press(KEY_B);
    window::flush_deferred();
    run_posted();
    assert_eq!(
        saved_networks(),
        [("Cafe", "k2"), ("Far", "k10")].map(|(s, k)| (s.to_owned(), k.to_owned()))
    );
    assert_eq!(system_conf::get("wifi10.ssid"), "");
    assert_eq!(
        top_settings_labels(),
        ["Cafe (CONNECTED)", "Far", "ADD A WI-FI NETWORK"]
    );

    // ADD, closed without a name: nothing is added
    env.press(KEY_DOWN);
    env.press(KEY_DOWN);
    env.press(KEY_B);
    window::flush_deferred();
    system_conf::set("wifi3.key", "orphan");
    press_button("BACK");
    assert_eq!(saved_networks().len(), 2);
    assert_eq!(system_conf::get("wifi3.key"), "");
    run_posted();
    take_commands();

    // ADD: connected at once, and the list shows it so (c690c327)
    env.press(KEY_B);
    window::flush_deferred();
    system_conf::set("wifi3.ssid", "New");
    system_conf::set("wifi3.key", "k3");
    press_button("BACK");
    fake::set_output("batocera-wifi connected", &["New"], 0);
    pump_loading::<super::wifi_networks::Answer>();
    let text = message();
    assert!(
        ["CONNECTED", "ALREADY CONNECTED"].contains(&text.as_str()),
        "{text}"
    );
    env.press(KEY_B);
    window::flush_deferred();
    run_posted();
    assert_eq!(
        top_settings_labels(),
        ["Cafe", "Far", "New (CONNECTED)", "ADD A WI-FI NETWORK"]
    );
    take_commands();

    // closing NETWORK SETTINGS hands the changed networks over
    clear_stack();
    let commands: Vec<String> = take_commands()
        .into_iter()
        .filter(|c| c.starts_with("batocera-wifi"))
        .collect();
    assert_eq!(commands, ["batocera-wifi configure"]);
    let conf = std::fs::read_to_string(env.home.path().join("batocera.conf")).unwrap();
    assert!(conf.contains("wifi3.ssid=New"), "{conf}");
    cleanup();
}

#[test]
fn system_settings_rows_and_scripts() {
    let env = Env::new();
    batocera(
        &env,
        &[
            "batocera-audio",
            "batocera-resolution",
            "batocera-overclock",
            "batocera-services",
        ],
    );
    fake::set_output(
        "/usr/bin/batocera-keyboard list-layouts",
        &["us English (US)", "fr French"],
        0,
    );
    fake::set_output(
        "/usr/bin/batocera-keyboard list-variants 'us'",
        &["intl English (US, intl.)"],
        0,
    );
    fake::set_output("batocera-config lsoutputs", &["HDMI-A-1", "HDMI-A-2"], 0);
    fake::set_output(
        "batocera-audio list",
        &[
            "auto\tauto",
            "alsa_output.hdmi\tBuilt-in Audio\tDigital Stereo",
        ],
        0,
    );
    fake::set_output("batocera-audio get", &["auto"], 0);
    fake::set_output(
        "batocera-overclock list",
        &["none NONE", "high HIGH (2000Mhz)"],
        0,
    );
    fake::set_output(
        "batocera-config storage list",
        &["INTERNAL", "ANY EXTERNAL"],
        0,
    );
    fake::set_output("batocera-config storage current", &["INTERNAL"], 0);

    open_system_settings();
    let labels = top_settings_labels();
    assert!(in_order(
        &labels,
        &[
            "INFORMATION",
            "LANGUAGE (REGION)",
            "SHOW CLOCK IN 12-HOUR FORMAT",
            "SCREEN READER (TEXT TO SPEECH)",
            "VIDEO OUTPUT",
            "AUDIO OUTPUT",
            "SCREEN ROTATION",
            "SPLASH SETTING",
            "OVERCLOCK",
            "STORAGE DEVICE",
            "EXTRA DRIVE FILESYSTEM TYPE",
            "SERVICES",
            "SECURITY",
            "FRONTEND DEVELOPER OPTIONS",
        ]
    ));
    assert!(labels.iter().any(|l| l.starts_with("KEYBOARD LAYOUT")));
    assert!(labels.iter().any(|l| l.starts_with("POWER SAVING MODE")));
    assert!(labels.iter().any(|l| l.starts_with("USER INTERFACE MODE")));
    // no time zone without batocera-timezone, no profile without profiles
    assert!(!has(&labels, "TIME ZONE"));
    assert!(!has(&labels, "AUDIO PROFILE"));

    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    let (names, selected) = options::<String>(&menu, pos(&labels, "AUDIO OUTPUT"));
    assert_eq!(names, ["auto", "Built-in AudioDigital Stereo"]);
    assert_eq!(selected, ["auto"]);
    let (names, selected) = options::<String>(&menu, pos(&labels, "OVERCLOCK"));
    assert_eq!(names, ["NONE", "HIGH (2000Mhz)"]);
    assert_eq!(selected, ["none"]);
    let (names, selected) = options::<String>(&menu, pos(&labels, "VIDEO OUTPUT"));
    assert_eq!(names, ["HDMI-A-1", "HDMI-A-2", "auto"]);
    assert_eq!(selected, ["auto"]);

    // closing unchanged runs no setter
    take_commands();
    clear_stack();
    let commands = take_commands();
    assert!(
        commands
            .iter()
            .all(|c| !c.contains(" set") && !c.starts_with("batocera-config storage ")),
        "{commands:?}"
    );
    assert_eq!(ext::take_log(), Vec::<String>::new());
    cleanup();
}

#[test]
fn system_settings_changes_go_to_the_scripts() {
    let env = Env::new();
    batocera(&env, &["batocera-audio", "batocera-overclock"]);
    fake::set_output("batocera-audio list", &["auto\tauto", "hdmi\tHDMI"], 0);
    fake::set_output("batocera-overclock list", &["none NONE", "high HIGH"], 0);

    open_system_settings();
    let labels = top_settings_labels();
    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    for (label, choice) in [("AUDIO OUTPUT", "hdmi"), ("OVERCLOCK", "high")] {
        let c = row_component(&menu, pos(&labels, label));
        let mut c = c.borrow_mut();
        let list = c
            .as_any_mut()
            .downcast_mut::<OptionListComponent<String>>()
            .unwrap();
        // select `choice`: the second entry
        assert_eq!(
            list.names().nth(1).map(str::to_owned),
            Some(choice.to_uppercase())
        );
        list.clear();
        list.add(choice, choice.to_owned(), true);
    }
    take_commands();
    clear_stack();
    let commands = take_commands();
    assert!(
        commands.contains(&"batocera-audio set 'hdmi'".to_owned()),
        "{commands:?}"
    );
    assert!(
        commands.contains(&"batocera-overclock set 'high'".to_owned()),
        "{commands:?}"
    );
    assert_eq!(system_conf::get("audio.device"), "hdmi");
    assert_eq!(settings::get_string("Overclock"), "high");
    // the overclock needs a reboot
    assert!(
        ext::take_log()
            .iter()
            .any(|l| l.starts_with("reboot required"))
    );
    settings::set_string("Overclock", "none");
    cleanup();
}

/// Upstream c3743ce9 and 93fd6a49: BATTERY CHARGING with the modes the
/// script offers, GRAPHICS CARD with more than one card; neither without.
#[test]
fn battery_charging_and_graphics_card_rows() {
    let env = Env::new();
    batocera(&env, &[]);
    fake::set_output("batocera-config lsoutputs", &["HDMI-A-1"], 0);
    open_system_settings();
    assert!(!has(&top_settings_labels(), "BATTERY CHARGING"));
    clear_stack();
    system::open_developer_settings();
    assert!(!has(&top_settings_labels(), "GRAPHICS CARD"));
    clear_stack();

    fake::set_output(
        "batocera-battery-charge list",
        &["fast", "longlife", "other"],
        0,
    );
    open_system_settings();
    let labels = top_settings_labels();
    assert!(in_order(&labels, &["BATTERY CHARGING", "VIDEO OUTPUT"]));
    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    let row = pos(&labels, "BATTERY CHARGING");
    let (names, selected) = options::<String>(&menu, row);
    assert_eq!(names, ["AUTO", "FAST", "LONG LIFE"]);
    assert_eq!(selected, ["auto"]);
    take_commands();
    {
        let c = row_component(&menu, row);
        let mut c = c.borrow_mut();
        let list = c
            .as_any_mut()
            .downcast_mut::<OptionListComponent<String>>()
            .unwrap();
        list.clear();
        list.add("LONG LIFE", "longlife".to_owned(), true);
    }
    clear_stack();
    assert!(take_commands().contains(&"batocera-battery-charge set 'longlife'".to_owned()));
    assert_eq!(system_conf::get("system.battery.chargemode"), "longlife");

    fake::set_output(
        "batocera-resolution listGpus",
        &["card0 Intel UHD 620", "card1 NVIDIA GeForce MX150"],
        0,
    );
    system_conf::set("display.gpu", "card1");
    system::open_developer_settings();
    let labels = top_settings_labels();
    assert!(in_order(
        &labels,
        &["OVERSCAN", "GRAPHICS CARD", "LOG LEVEL"]
    ));
    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    let (names, selected) = options::<String>(&menu, pos(&labels, "GRAPHICS CARD"));
    assert_eq!(names, ["AUTO", "Intel UHD 620", "NVIDIA GeForce MX150"]);
    assert_eq!(selected, ["card1"]);
    clear_stack();
    cleanup();
}

#[test]
fn developer_options_rows() {
    let env = Env::new();
    batocera(&env, &["batocera-support"]);
    system::open_developer_settings();
    let labels = top_settings_labels();
    let mut expected = vec![
        "VRAM LIMIT",
        "VSYNC",
        "OVERSCAN",
        "LOG LEVEL",
        "CREATE A SUPPORT FILE",
        "REDETECT ALL GAMES' LANG/REGION",
        "CLEAR CACHES",
        "MENU FONT SCALE",
        "THEME FONT SCALE",
        "FULL SCREEN MENUS",
        "FORCE SMALL SCREEN THEMING",
        "SAVE METADATA ON EXIT",
        "CAROUSEL TRANSITIONS",
        "QUICK SYSTEM SELECT",
        "QUICK JUMP LETTER",
        "ON-SCREEN KEYBOARD",
        "RETROARCH MENU DRIVER",
        "CONTROL EMULATIONSTATION WITH FIRST JOYSTICK ONLY",
        "GUN MOVE TOLERANCE",
        "THREADED LOADING",
        "ASYNC IMAGE LOADING",
    ];
    // only the software renderer reduces images (as in OTHER SETTINGS)
    if has_gpu_renderer() {
        assert!(!has(&labels, "OPTIMIZE IMAGES VRAM USE"));
    } else {
        expected.push("OPTIMIZE IMAGES VRAM USE");
    }
    expected.extend(["OPTIMIZE VIDEO VRAM USAGE", "USE FILESYSTEM CACHE"]);
    assert!(in_order(&labels, &expected));
    // ENABLE GAME FILTERING reloads the views when changed, as in ES's UI
    // SETTINGS
    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    row_component(&menu, pos(&labels, "ENABLE GAME FILTERING"))
        .borrow_mut()
        .as_any_mut()
        .downcast_mut::<SwitchComponent>()
        .unwrap()
        .set_state(false);
    take_view_reloads();
    with_top(|s: &GuiSettings| s.save());
    assert!(settings::get_bool("ForceDisableFilters"));
    assert_eq!(take_view_reloads(), 1);
    settings::set_bool("ForceDisableFilters", false);
    take_without_saving();
    cleanup();
}

/// Degauss's SWITCH X & Y BUTTONS, next to Batocera's confirm and cancel
/// switch: saved, and the views reloaded (their help prompts).
#[test]
fn developer_x_y_swap_reloads_the_views() {
    use crate::core::input_config::INVERT_XY_BUTTONS;
    let env = Env::new();
    batocera(&env, &[]);
    system::open_developer_settings();
    let labels = top_settings_labels();
    let row = pos(&labels, "SWITCH X & Y BUTTONS IN EMULATIONSTATION");
    assert_eq!(
        labels[row - 1],
        "SWITCH CONFIRM & CANCEL BUTTONS IN EMULATIONSTATION"
    );
    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    assert!(!switch_state(&menu, row));
    ext::take_log();
    row_component(&menu, row)
        .borrow_mut()
        .as_any_mut()
        .downcast_mut::<SwitchComponent>()
        .unwrap()
        .set_state(true);
    with_top(|s: &GuiSettings| s.save());
    assert!(settings::get_bool(INVERT_XY_BUTTONS));
    assert!(!settings::get_bool("InvertButtons"));
    assert_eq!(ext::take_log(), ["reload all false"]);
    settings::set_bool(INVERT_XY_BUTTONS, false);
    take_without_saving();
    cleanup();
}

#[test]
fn quit_rows_ask_first() {
    let env = Env::new();
    batocera(&env, &[]);
    open_quit_menu();
    assert_eq!(
        top_settings_labels(),
        ["RESTART SYSTEM", "SHUTDOWN SYSTEM", "FAST SHUTDOWN SYSTEM"]
    );
    // confirm (B on a Batocera installation): the question, then YES
    env.press(KEY_B);
    assert!(top_is::<GuiMsgBox>());
    env.press(KEY_B);
    assert_eq!(take_quit_requests(), [QuitMode::Reboot]);
    clear_stack();

    // SUSPEND SYSTEM with pm-is-supported (pm-suspend is in /usr/sbin,
    // missing here)
    fake::set_executables(&["pm-is-supported"]);
    open_quit_menu();
    assert!(!has(&top_settings_labels(), "SUSPEND SYSTEM"));
    clear_stack();
    cleanup();
}

#[test]
fn information_screen() {
    let env = Env::new();
    batocera(&env, &["batocera-version"]);
    fake::set_output("batocera-version", &["43.1 2026/05/30 04:34"], 0);
    fake::set_output(
        "batocera-info --full",
        &["Model: Raspberry Pi 4", "Network IP Address: 192.168.1.20"],
        0,
    );
    open_system_informations();
    let labels = top_settings_labels();
    assert!(in_order(
        &labels,
        &["VERSION", "USER DISK USAGE", "SYSTEM DISK USAGE", "MODEL"]
    ));
    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    let version = row_component(&menu, pos(&labels, "VERSION"));
    assert_eq!(
        version
            .borrow()
            .as_any()
            .downcast_ref::<TextComponent>()
            .unwrap()
            .text(),
        "43.1 2026/05/30 04:34"
    );
    clear_stack();
    cleanup();
}

#[test]
fn controllers_settings_on_batocera() {
    let env = Env::new();
    batocera(&env, &["batocera-bluetooth"]);
    gui_controllers_settings::open();
    let title = with_top(|s: &GuiSettings| s.menu().borrow().title().borrow().text().to_owned());
    assert_eq!(title, "CONTROLLER & BLUETOOTH SETTINGS");
    let labels = top_settings_labels();
    assert!(in_order(
        &labels,
        &[
            "CONTROLLER MAPPING",
            "ENABLE BLUETOOTH",
            "SHOW CONTROLLER NOTIFICATIONS",
            "RESTRICT JOYSTICKS HOTKEYS TO EXIT",
        ]
    ));
    // the switch runs batocera-bluetooth at once and reopens the menu
    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    {
        let c = row_component(&menu, pos(&labels, "ENABLE BLUETOOTH"));
        let mut c = c.borrow_mut();
        let sw = c.as_any_mut().downcast_mut::<SwitchComponent>().unwrap();
        sw.set_state(true);
    }
    window::flush_deferred();
    assert_eq!(
        take_commands(),
        ["batocera-bluetooth enable 2>&1 >/dev/null"]
    );
    assert!(system_conf::get_bool(
        "controllers.bluetooth.enabled",
        false
    ));
    clear_stack();
    assert!(take_commands().is_empty());
    cleanup();
}

#[test]
fn quick_access_has_the_plane_mode() {
    let env = Env::new();
    batocera(&env, &["batocera-planemode"]);
    fake::set_output("batocera-planemode status", &["off"], 0);
    open_quick_access_menu();
    let labels = top_settings_labels();
    assert!(in_order(
        &labels,
        &["LAUNCH SCREENSAVER", "ENABLE PLANE MODE", "RESTART SYSTEM"]
    ));
    clear_stack();
    cleanup();
}

#[test]
fn script_lines() {
    assert_eq!(
        audio_entry("hdmi\tBuilt-in Audio\tDigital Stereo", false),
        ("hdmi".to_owned(), "Built-in AudioDigital Stereo".to_owned())
    );
    assert_eq!(
        audio_entry("auto", false),
        ("auto".to_owned(), "auto".to_owned())
    );
    assert_eq!(
        audio_entry("p\tbluez_card.x\tHeadset Head Unit", true),
        ("p".to_owned(), "Headset Head Unit".to_owned())
    );
    assert_eq!(
        audio_entry("p\tAnalog\tStereo", true),
        ("p".to_owned(), "Analog Stereo".to_owned())
    );
    assert_eq!(
        storage_entry("DEV 1234-ABCD My Disk"),
        Some((
            "My Disk".to_owned(),
            "DEV 1234-ABCD My Disk".to_owned(),
            "DEV 1234-ABCD".to_owned()
        ))
    );
    assert_eq!(
        storage_entry("INTERNAL"),
        Some((
            "INTERNAL".to_owned(),
            "INTERNAL".to_owned(),
            "INTERNAL".to_owned()
        ))
    );
    assert_eq!(storage_entry("DEV 12"), None);
    assert_eq!(
        system_information_row("Model: Raspberry Pi 4"),
        Some(("Model".to_owned(), " Raspberry Pi 4".to_owned()))
    );
    assert_eq!(
        system_information_row("Time: 12:30"),
        Some(("Time".to_owned(), " 12:30".to_owned()))
    );
    assert_eq!(system_information_row("nothing"), None);
    assert_eq!(mega_bytes_to_string(512), "512.00 MB");
    assert_eq!(mega_bytes_to_string(1536), "1.50 GB");
    assert_eq!(mega_bytes_to_string(3 * 1024 * 1024 * 1024), "3072.00 TB");
}

#[test]
fn netplay_settings_with_a_netplay_system_and_7zr() {
    use crate::app::system_data::{self, SystemData, SystemEnvironmentData};

    let env = Env::new();
    batocera(&env, &["7zr"]);
    open_games_settings();
    assert!(!has(&top_settings_labels(), "NETPLAY SETTINGS"));
    clear_stack();

    let roms = env.home.path().join("roms");
    std::fs::create_dir_all(&roms).unwrap();
    let nes = SystemData::new(
        "nes",
        "NES",
        std::rc::Rc::new(SystemEnvironmentData {
            start_path: roms.to_str().unwrap().to_owned(),
            search_extensions: vec![".nes".to_owned()],
            launch_command: "emulatorlauncher %ROM% %NETPLAY%".to_owned(),
            ..SystemEnvironmentData::default()
        }),
        "nes",
        false,
    );
    system_data::with_system_vector(|v| v.push(nes));
    open_games_settings();
    let labels = top_settings_labels();
    assert!(in_order(
        &labels,
        &[
            "RETROACHIEVEMENT SETTINGS",
            "NETPLAY SETTINGS",
            "AUTO SAVE/LOAD"
        ]
    ));
    clear_stack();

    // without 7zr: none
    fake::set_executables(&[]);
    open_games_settings();
    assert!(!has(&top_settings_labels(), "NETPLAY SETTINGS"));
    clear_stack();
    system_data::with_system_vector(Vec::clear);
    cleanup();
}

#[test]
fn rotation_rows_save_only_a_changed_choice() {
    let env = Env::new();
    batocera(&env, &[]);
    for (stored, shown) in [("2", "2"), ("", "auto"), ("7", "auto")] {
        system_conf::set("display.rotate", stored);
        let changed = Rc::new(Cell::new(false));
        let mut s = GuiSettings::new("TEST");
        let c = changed.clone();
        add_rotation_row(
            &mut s,
            "SCREEN ROTATION",
            "display.rotate".to_owned(),
            move || c.set(true),
        );
        assert_eq!(all_labels(s.menu()), ["SCREEN ROTATION"]);
        assert_eq!(options::<String>(s.menu(), 0).1, [shown.to_owned()]);
        // closing unchanged writes nothing (a value that is not a choice
        // stays as it is)
        s.save();
        assert_eq!(system_conf::get("display.rotate"), stored);
        assert!(!changed.get());
        // a new choice is saved and reported
        row_component(s.menu(), 0)
            .borrow_mut()
            .as_any_mut()
            .downcast_mut::<OptionListComponent<String>>()
            .unwrap()
            .select_first_item();
        s.save();
        let moved = shown != "auto";
        assert_eq!(system_conf::get("display.rotate") == "auto", moved);
        assert_eq!(changed.get(), moved);
        std::mem::forget(s);
    }
    cleanup();
}

/// Runs what other threads posted to the UI thread.
fn run_posted() {
    while let Some(mut posted) = crate::core::window::take_posted() {
        crate::core::window::process_posted_functions(&mut posted);
    }
}

/// The stored mode shows until the modes come, then stays selected
/// when offered, else AUTO (Batocera); a choice made meanwhile is kept.
#[test]
fn video_modes_come_while_the_menu_is_open() {
    let env = Env::new();
    batocera(&env, &["batocera-resolution"]);
    fake::set_output(
        "batocera-resolution listModes",
        &[
            "max-1920x1080:maximum 1920x1080",
            "1280x720.60:1280x720 60Hz",
        ],
        0,
    );
    let names = |l: &Rc<RefCell<OptionListComponent<String>>>| -> Vec<String> {
        l.borrow().names().map(str::to_owned).collect()
    };

    system_conf::set("global.videomode", "1280x720.60");
    let list = create_video_resolution_mode_option_list("global", "videomode", "");
    assert_eq!(names(&list), ["AUTO", "1280x720.60"]);
    assert_eq!(list.borrow().get_selected(), "1280x720.60");
    run_posted();
    assert_eq!(names(&list), ["AUTO", "maximum 1920x1080", "1280x720 60Hz"]);
    assert_eq!(list.borrow().get_selected(), "1280x720.60");

    // a stored mode no longer offered: AUTO
    system_conf::set("global.videomode", "gone");
    let list = create_video_resolution_mode_option_list("global", "videomode", "");
    run_posted();
    assert_eq!(list.borrow().get_selected(), "auto");
    // the system lists keep it
    let kept = OptionListComponent::<String>::new("VIDEO MODE", false);
    fill_video_modes(&kept, "gone", "", true);
    run_posted();
    assert_eq!(
        names(&kept),
        ["AUTO", "maximum 1920x1080", "1280x720 60Hz", "gone"]
    );
    assert_eq!(kept.borrow().get_selected(), "gone");

    // AUTO chosen before the modes came
    system_conf::set("global.videomode", "1280x720.60");
    let list = create_video_resolution_mode_option_list("global", "videomode", "");
    list.borrow_mut().select_first_item();
    run_posted();
    assert_eq!(list.borrow().get_selected(), "auto");

    // a list closed before: nothing
    let list = create_video_resolution_mode_option_list("global", "videomode", "");
    drop(list);
    run_posted();

    // another screen's modes
    fake::set_output(
        "batocera-resolution --screen 'HDMI-2' listModes",
        &["640x480:640x480"],
        0,
    );
    let list = create_video_resolution_mode_option_list("es", "resolution2", "HDMI-2");
    run_posted();
    assert_eq!(names(&list), ["AUTO", "640x480"]);
    system_conf::set("global.videomode", "");
    cleanup();
}
