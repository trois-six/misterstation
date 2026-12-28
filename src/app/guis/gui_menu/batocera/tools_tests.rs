//! Characterization of the system tools of a Batocera installation: the
//! BIOS check, the rendering rows, the downloads, the software update, the
//! DMD / multi-screen / LED settings, the disks and the video driver
//! information (the scripts through `api_system`'s fake, shared with the
//! background calls: no command runs).

use super::super::super::gui_loading::GuiLoading;
use super::super::super::gui_settings::test_util::*;
use super::super::tests::*;
use super::*;
use crate::app::api_system::{BiosSystem, PacmanPackage, runner as fake};
use crate::app::content_installer::ContentType;
use crate::core::components::i_list::IListComponent;
use crate::core::components::multi_line_menu_entry::MultiLineMenuEntry;
use crate::core::installation;
use crate::core::utils::file_system_util as fs;
use crate::test_support::pump_until;

/// A Batocera installation in a home of its own (`<env>/system`, its
/// `batocera.conf` empty), `emulationstation.ini` moving the folders
/// (`key=value` lines) under the test folder; `executables` are in
/// `/usr/bin`, the scripts' fake is shared with the background calls.
fn batocera_in(env: &Env, ini: &[(&str, &str)], executables: &[&str]) -> String {
    let base = base_of(env);
    let home = format!("{base}/system");
    let user_es = format!("{home}/configs/emulationstation");
    std::fs::create_dir_all(&user_es).unwrap();
    let lines: String = ini
        .iter()
        .map(|(k, v)| format!("{k}={base}/{v}\n"))
        .collect();
    std::fs::write(format!("{user_es}/emulationstation.ini"), lines).unwrap();
    std::fs::write(format!("{home}/batocera.conf"), "").unwrap();
    fs::set_home_path(&home);
    installation::set_batocera_for_test(true);
    system_conf::reset_conf();
    fake::reset();
    fake::set_executables(executables);
    fake::share();
    set_defaults();
    base
}

/// The test folder.
fn base_of(env: &Env) -> String {
    fs::get_canonical_path(env.home.path().to_str().unwrap())
}

fn cleanup() {
    clear_stack();
    fake::reset();
    system_conf::reset_conf();
    ext::take_log();
}

fn has(labels: &[String], label: &str) -> bool {
    labels.iter().any(|l| l == label)
}

fn pos(labels: &[String], label: &str) -> usize {
    labels
        .iter()
        .position(|l| l == label)
        .unwrap_or_else(|| panic!("no row {label} in {labels:?}"))
}

/// Closes the top menu as BACK does (its rows saved).
fn close_top() {
    let id = top().borrow().id();
    gui_settings::delete_gui(id);
    window::flush_deferred();
}

/// Updates the window until the busy popup of a `T` call is gone.
fn finish_loading<T: Send + 'static>() {
    pump_until(|| !top_is::<GuiLoading<T>>());
}

// ---------------------------------------------------------------------------
// BIOS
// ---------------------------------------------------------------------------

#[test]
fn game_settings_have_the_bios_group_with_batocera_systems() {
    let env = Env::new();
    batocera_in(&env, &[], &["batocera-systems"]);
    open_games_settings();
    let labels = top_settings_labels();
    let check = pos(&labels, "CHECK BIOS FILES BEFORE RUNNING A GAME");
    assert!(pos(&labels, "RETROACHIEVEMENT SETTINGS") < pos(&labels, "MISSING BIOS CHECK"));
    assert!(pos(&labels, "MISSING BIOS CHECK") < check);
    assert!(check < pos(&labels, "AUTO SAVE/LOAD"));
    // on by default; saved to the setting when the menu closes
    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    assert!(switch_state(&menu, check));
    row_component(&menu, check)
        .borrow_mut()
        .as_any_mut()
        .downcast_mut::<SwitchComponent>()
        .unwrap()
        .set_state(false);
    close_top();
    assert!(!settings::get_bool("CheckBiosesAtLaunch"));
    settings::set_bool("CheckBiosesAtLaunch", true);
    clear_stack();

    // no group without the script
    fake::set_executables(&[]);
    open_games_settings();
    assert!(!has(&top_settings_labels(), "MISSING BIOS CHECK"));
    // opening the menu ran no script
    assert!(fake::take_commands().is_empty());
    cleanup();
}

/// The texts of a BIOS row: its icon and its file and status.
fn bios_row(menu: &Rc<RefCell<MenuComponent>>, i: usize) -> Option<(String, String, String)> {
    let m = menu.borrow();
    let list = m.list().borrow();
    let row = &list.ilist().entries[i].data;
    if row.elements.len() < 3 {
        return None;
    }
    let icon = row.elements[0]
        .component
        .borrow()
        .as_any()
        .downcast_ref::<TextComponent>()?
        .text()
        .to_owned();
    let entry = row.elements[2].component.clone();
    let entry = entry.borrow();
    let entry = entry.as_any().downcast_ref::<MultiLineMenuEntry>()?;
    Some((
        icon,
        entry.get_text().to_owned(),
        entry.get_description().to_owned(),
    ))
}

/// Whether row `i` of `menu` is a group header.
fn is_group(menu: &Rc<RefCell<MenuComponent>>, i: usize) -> bool {
    menu.borrow().list().borrow().ilist().entries[i].data.group
}

#[test]
fn a_mister_lists_the_files_its_cores_miss() {
    use crate::app::mister::{framebuffer, game_drives};
    let _env = Env::new();
    let dir = tempfile::tempdir().unwrap();
    let lynx = dir.path().join("media/fat/games/AtariLynx");
    std::fs::create_dir_all(&lynx).unwrap();
    std::fs::write(lynx.join("boot.rom"), "x").unwrap();
    game_drives::set_test_layout(Some(game_drives::Layout::under(dir.path())));

    let layout = game_drives::Layout::current();
    let all = bios::mister_missing(&layout, &bios::mister_queries());
    let file = |system: &str| {
        let s = all.iter().find(|s| s.name == system)?;
        Some(s.bios[0].path.clone())
    };
    assert_eq!(file("atarilynx"), None);
    let psx = file("psx").unwrap();
    assert!(psx.ends_with("/games/PSX/boot.rom / boot0.rom"), "{psx}");
    // only its disks need one: not said without a disk
    assert_eq!(file("nes"), None);
    game_drives::set_test_layout(None);

    // GAME SETTINGS has the check, on a MiSTer only
    for mister in [true, false] {
        framebuffer::set_test_is_mister(Some(mister));
        crate::app::guis::menu_stubs::game_settings().unwrap()();
        framebuffer::set_test_is_mister(None);
        let labels = top_settings_labels();
        assert_eq!(has(&labels, "MISSING BIOS CHECK"), mister);
        clear_stack();
    }
    cleanup();
}

#[test]
fn missing_bios_check_lists_the_files_by_system() {
    let env = Env::new();
    batocera_in(&env, &[], &["batocera-systems"]);
    fake::set_output(
        "batocera-systems",
        &[
            "> adam",
            "MISSING 4fe4f6800076ea3d897d4285653447bd bios/adam.zip",
            "> amiga1200",
            "INVALID - bios/kick.A1200",
        ],
        0,
    );
    bios::show();
    finish_loading::<Vec<BiosSystem>>();
    assert!(top_is::<bios::GuiBios>());
    let menu = with_top(|g: &bios::GuiBios| g.menu().clone());
    // no system of these is installed: the first tab is empty
    assert!(all_labels(&menu).is_empty());
    assert_eq!(menu.borrow().get_tab_index(), 0);
    // the second tab: every system, a group each
    env.press(KEY_RIGHT);
    window::flush_deferred();
    assert!(is_group(&menu, 0) && is_group(&menu, 2));
    assert_eq!(
        bios_row(&menu, 1),
        Some((
            "\u{F127}".to_owned(),
            "bios/adam.zip".to_owned(),
            "MISSING - MD5: 4fe4f6800076ea3d897d4285653447bd".to_owned()
        ))
    );
    // an invalid file has its icon; no MD5 for "-"
    assert_eq!(
        bios_row(&menu, 3),
        Some((
            "\u{F071}".to_owned(),
            "bios/kick.A1200".to_owned(),
            "INVALID".to_owned()
        ))
    );
    // Batocera's prompts: BACK, START refreshes
    assert_eq!(
        top().borrow_mut().get_help_prompts(),
        [
            ("a".to_owned(), "BACK".to_owned()),
            ("start".to_owned(), "REFRESH".to_owned()),
        ]
    );
    fake::take_commands();
    fake::set_output("batocera-systems", &[], 0);
    env.press(KEY_START);
    finish_loading::<Vec<BiosSystem>>();
    assert_eq!(fake::take_commands(), ["batocera-systems"]);
    assert_eq!(
        all_labels(&menu),
        [crate::core::locale::tr("NO MISSING BIOS")]
    );
    clear_stack();

    // nothing missing: a message instead of the screen
    bios::show();
    finish_loading::<Vec<BiosSystem>>();
    assert!(top_is::<GuiMsgBox>());
    cleanup();
}

// ---------------------------------------------------------------------------
// Shader sets, video filters, decorations
// ---------------------------------------------------------------------------

/// Shader sets `user` and `system` (with their `rendering-defaults.yml`),
/// decoration sets and video filters under `base`.
fn rendering_folders(base: &str) {
    for set in ["shaders/user/retro", "shaders/system/scanlines"] {
        std::fs::create_dir_all(format!("{base}/{set}")).unwrap();
        std::fs::write(format!("{base}/{set}/rendering-defaults.yml"), "").unwrap();
    }
    for set in [
        "deco/user/mine",
        "deco/system/default",
        "deco/system/arcade_1980s",
    ] {
        std::fs::create_dir_all(format!("{base}/{set}")).unwrap();
    }
    std::fs::write(format!("{base}/deco/system/default/default.png"), "").unwrap();
    std::fs::create_dir_all(format!("{base}/filters")).unwrap();
    std::fs::write(format!("{base}/filters/blargg.filt"), "").unwrap();
}

const RENDERING_INI: &[(&str, &str)] = &[
    ("shaders", "shaders/user"),
    ("system.shaders", "shaders/system"),
    ("decorations", "deco/user"),
    ("system.decorations", "deco/system"),
    ("videofilters", "filters"),
];

#[test]
fn game_settings_have_the_rendering_rows_without_the_catalog() {
    let env = Env::new();
    rendering_folders(&base_of(&env));
    batocera_in(&env, RENDERING_INI, &[]);
    system_conf::set("global.shaderset", "retro");
    open_games_settings();
    let labels = top_settings_labels();
    let shader = pos(&labels, "SHADER SET");
    assert!(pos(&labels, "INTEGER SCALING (PIXEL PERFECT)") < shader);
    assert!(shader < pos(&labels, "VIDEO FILTER"));
    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    let (names, selected) = options::<String>(&menu, shader);
    assert_eq!(names, ["AUTO", "NONE", "RETRO", "SCANLINES"]);
    assert_eq!(selected, ["retro"]);
    let (names, _) = options::<String>(&menu, pos(&labels, "VIDEO FILTER"));
    assert_eq!(names, ["AUTO", "NONE", "BLARGG"]);
    // DECORATIONS needs a system on screen (none here)
    assert!(!has(&labels, "DECORATIONS"));
    cleanup();
}

#[test]
fn decorations_submenu_and_its_set_list() {
    let env = Env::new();
    rendering_folders(&base_of(&env));
    batocera_in(&env, RENDERING_INI, &[]);
    let sets = Rc::new(crate::app::api_system::get_decorations_sets(Some("snes")));
    assert_eq!(
        sets.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
        ["arcade_1980s", "default", "mine"]
    );
    assert!(sets[1].image_url.ends_with("default/default.png"));

    // upstream d82d8b98: the spacer is as tall as a preview only next to one
    let template = super::super::super::gui_system_options::decoration_row_template(sets.clone());
    let spacer_height = |data: &str| {
        let mut row = crate::core::components::component_list::ComponentListRow::default();
        template(&data.to_owned(), &mut row);
        row.elements[0].component.borrow().get_size().y
    };
    assert!(spacer_height("default") > 0.0);
    assert_eq!(spacer_height("none"), 0.0);

    system_conf::set("global.bezel", "none");
    system_conf::set("global.bezel.tattoo", "custom");
    rendering::open_decorations(sets);
    let labels = top_settings_labels();
    assert_eq!(
        labels,
        [
            "DECORATION SET",
            "STRETCH BEZELS (4K & ULTRAWIDE)",
            "SHOW TATTOO OVER BEZEL",
            "TATTOO CORNER",
            "CUSTOM .PNG IMAGE PATH",
            "RESIZE TATTOO",
        ]
    );
    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    let (names, selected) = options::<String>(&menu, 0);
    assert_eq!(names, ["AUTO", "NONE", "arcade_1980s", "default", "mine"]);
    assert_eq!(selected, ["NONE"]);
    let (_, selected) = options::<String>(&menu, 2);
    assert_eq!(selected, ["custom"]);

    // AUTO is saved as empty, unchanged rows are not saved
    env.press(KEY_LEFT);
    close_top();
    assert_eq!(system_conf::get("global.bezel"), "");
    assert_eq!(system_conf::get("global.bezel_stretch"), "");
    cleanup();
}

#[test]
fn catalog_options_list_the_installed_sets() {
    use crate::app::custom_features::Feature;
    let env = Env::new();
    rendering_folders(&base_of(&env));
    batocera_in(&env, RENDERING_INI, &[]);
    let mut s = GuiSettings::new("test");
    let feature = |name: &str, value: &str, preset: &str| Feature {
        name: name.to_owned(),
        value: value.to_owned(),
        preset: preset.to_owned(),
        ..Feature::default()
    };
    system_conf::set("global.shaderset", "scanlines");
    for f in [
        feature("SHADER SET", "shaderset", "shaderset"),
        feature("VIDEO FILTER", "videofilters", "videofilters"),
        feature("DECORATION SET", "bezel", "bezel"),
    ] {
        super::super::super::gui_system_options::add_feature_item(&mut s, &f, "global");
    }
    let menu = s.menu().clone();
    let (names, selected) = options::<String>(&menu, 0);
    assert_eq!(names, ["AUTO", "NONE", "RETRO", "SCANLINES"]);
    assert_eq!(selected, ["scanlines"]);
    let (names, _) = options::<String>(&menu, 1);
    assert_eq!(names, ["AUTO", "NONE", "BLARGG"]);
    // decorations need the system on screen: AUTO only here
    let (names, _) = options::<String>(&menu, 2);
    assert_eq!(names, ["AUTO"]);
    drop(s);

    // elsewhere: the catalog's choices
    installation::set_batocera_for_test(false);
    let mut s = GuiSettings::new("test");
    super::super::super::gui_system_options::add_feature_item(
        &mut s,
        &feature("SHADER SET", "shaderset", "shaderset"),
        "global",
    );
    let (names, _) = options::<String>(s.menu(), 0);
    assert_eq!(names, ["AUTO"]);
    drop(s);
    cleanup();
}

/// The text of the message box on top.
fn msg_text() -> String {
    with_top(|m: &GuiMsgBox| m.msg().borrow().text().to_owned())
}

/// The toasts shown since the last call (the window updated for them).
fn take_toasts() -> Vec<String> {
    for _ in 0..8 {
        window::update(16);
    }
    window::take_test_toasts()
}

/// Updates the window until a toast shows, then the toasts shown.
fn wait_toasts() -> Vec<String> {
    let mut toasts = Vec::new();
    assert!(
        crate::test_support::wait_until(crate::test_support::WAIT, || {
            window::update(16);
            window::flush_deferred();
            toasts = window::take_test_toasts();
            !toasts.is_empty()
        }),
        "no toast"
    );
    toasts
}

// ---------------------------------------------------------------------------
// UPDATES & DOWNLOADS
// ---------------------------------------------------------------------------

#[test]
fn updates_and_downloads_have_batocera_s_entries() {
    let env = Env::new();
    batocera_in(
        &env,
        &[],
        &[
            "batocera-store",
            "batocera-es-thebezelproject",
            "batocera-upgrade",
        ],
    );
    update::reset_for_test();
    open_updates_settings();
    let labels = top_settings_labels();
    assert_eq!(
        labels,
        [
            "CONTENT DOWNLOADER",
            "THEMES",
            "THE BEZEL PROJECT",
            "CHECK FOR UPDATES",
            "UPDATE TYPE",
            "START UPDATE",
        ]
    );
    clear_stack();

    // without the scripts: THEMES only
    fake::set_executables(&[]);
    open_updates_settings();
    assert_eq!(top_settings_labels(), ["THEMES"]);
    cleanup();
}

#[test]
fn software_update_asks_then_runs_batocera_upgrade() {
    let env = Env::new();
    batocera_in(&env, &[], &["batocera-upgrade", "batocera-version"]);
    update::reset_for_test();
    fake::set_ip_address("192.168.1.2");
    fake::set_output("batocera-version", &["43.1 2026/05/30"], 0);
    fake::set_output("batocera-version --extra", &["none"], 0);

    // nothing to update
    fake::set_output("batocera-config canupdate", &[], 1);
    update::open();
    pump_until(top_is::<GuiMsgBox>);
    assert_eq!(msg_text(), "NO UPDATE AVAILABLE");
    clear_stack();

    // an update: the versions named, NO does nothing
    fake::set_output("batocera-config canupdate", &["43.2"], 0);
    update::open();
    pump_until(top_is::<GuiMsgBox>);
    assert_eq!(
        msg_text(),
        "YOU ARE CURRENTLY USING VERSION 43.1 2026/05/30\nDO YOU WANT TO UPDATE TO VERSION 43.2?"
    );
    clear_stack();

    // without a version line: REALLY UPDATE? (Batocera hung)
    fake::set_output("batocera-config canupdate", &["a", "b"], 0);
    update::open();
    pump_until(top_is::<GuiMsgBox>);
    assert_eq!(msg_text(), "REALLY UPDATE?");

    // YES: the updater runs, its lines read as they come
    fake::set_output(
        "batocera-upgrade",
        &[
            "Starting the upgrade...",
            "12 of 600 MB downloaded ... >>> 2%",
        ],
        0,
    );
    fake::take_commands();
    env.press(KEY_B);
    pump_until(|| update::state() == update::UpdateState::UpdateReady);
    assert!(fake::take_commands().contains(&"batocera-upgrade".to_owned()));

    // APPLY UPDATE restarts
    clear_stack();
    open_updates_settings();
    assert!(top_settings_labels().contains(&"APPLY UPDATE".to_owned()));
    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    let labels = top_settings_labels();
    go_to_row(&env, pos(&labels, "APPLY UPDATE"));
    env.press(KEY_B);
    assert_eq!(take_quit_requests(), [QuitMode::Restart]);
    drop(menu);
    update::reset_for_test();
    cleanup();
}

/// START LOCAL MEDIA UPDATE: shown when `batocera-upgrade
/// --check-media-upgrade` finds a `boot.tar.xz`; Batocera's question, then
/// `--media-upgrade --media` on the updater's card, without the network.
#[test]
fn local_media_update_asks_then_runs_the_media_upgrade() {
    let env = Env::new();
    batocera_in(&env, &[], &["batocera-upgrade"]);
    update::reset_for_test();

    // no media: no entry (the check ran when the menu was built)
    fake::set_output("batocera-upgrade --check-media-upgrade", &[], 1);
    fake::take_commands();
    open_updates_settings();
    assert!(!top_settings_labels().contains(&"START LOCAL MEDIA UPDATE".to_owned()));
    assert!(fake::take_commands().contains(&"batocera-upgrade --check-media-upgrade".to_owned()));
    clear_stack();

    // a boot.tar.xz on a drive: the entry follows START UPDATE
    fake::set_output("batocera-upgrade --check-media-upgrade", &[], 0);
    open_updates_settings();
    let labels = top_settings_labels();
    assert_eq!(
        labels[labels.len() - 2..],
        ["START UPDATE", "START LOCAL MEDIA UPDATE"]
    );
    go_to_row(&env, pos(&labels, "START LOCAL MEDIA UPDATE"));
    env.press(KEY_B);
    pump_until(top_is::<GuiMsgBox>);
    assert_eq!(msg_text(), "REALLY UPDATE FROM LOCAL MEDIA?");

    // YES: the media upgrade, no ping
    fake::set_output(
        "batocera-upgrade --media-upgrade --media",
        &["Starting the upgrade...", "Extracting ... >>> 40%"],
        0,
    );
    fake::take_commands();
    env.press(KEY_B);
    pump_until(|| update::state() == update::UpdateState::UpdateReady);
    assert_eq!(
        fake::take_commands(),
        ["batocera-upgrade --media-upgrade --media"]
    );

    // Batocera bug fixed: not a second updater while one runs
    clear_stack();
    update::set_running_for_test();
    update::open_local();
    pump_until(top_is::<GuiMsgBox>);
    assert_eq!(msg_text(), "UPDATER IS ALREADY RUNNING");
    update::reset_for_test();
    cleanup();
}

#[test]
fn a_failed_update_is_a_toast() {
    let env = Env::new();
    batocera_in(&env, &[], &["batocera-upgrade"]);
    update::reset_for_test();
    fake::set_output("batocera-config canupdate", &["43.2"], 0);
    fake::set_output("batocera-upgrade", &["Not enough space"], 1);
    update::open();
    pump_until(top_is::<GuiMsgBox>);
    take_toasts();
    env.press(KEY_B);
    assert_eq!(wait_toasts(), ["AN ERROR OCCURRED: Not enough space"]);
    pump_until(|| update::state() == update::UpdateState::NoUpdate);
    cleanup();
}

#[test]
fn content_downloader_lists_and_queues_packages() {
    let env = Env::new();
    let base = base_of(&env);
    let user_es = format!("{base}/system/configs/emulationstation");
    std::fs::create_dir_all(&user_es).unwrap();
    std::fs::write(
        format!("{user_es}/es_systems.cfg"),
        "<systemList><system><name>snes</name><fullname>Super Nintendo</fullname>\
         <path>/x</path><extension>.sfc</extension><command>x</command></system></systemList>",
    )
    .unwrap();
    batocera_in(&env, &[], &["batocera-store"]);
    fake::set_output("uname -m", &["aarch64"], 0);
    fake::set_output(
        "batocera-store list",
        &[
            "<packages>",
            "<package><name>sn-pack</name><repository>batocera</repository>\
             <description>SNES pack</description><group>sys-snes</group>\
             <status>installed</status><arch>any</arch><packager>me</packager>\
             <available_version>1.0</available_version></package>",
            "<package><name>tool</name><repository>batocera</repository>\
             <description>A tool</description><arch>aarch64</arch></package>",
            "<package><name>x86</name><repository>other</repository>\
             <description>x86 only</description><arch>x86_64</arch></package>",
            "<package><name>gone</name><repository>batocera</repository>\
             <description>Unknown system</description><group>sys-none</group></package>",
            "</packages>",
        ],
        0,
    );
    store::open();
    finish_loading::<(Vec<PacmanPackage>, Option<String>)>();
    assert!(top_is::<store::GuiBatoceraStore>());
    let menu = with_top(|g: &store::GuiBatoceraStore| g.menu().clone());
    // one tab (the x86 package's repository is left out), the packages
    // sorted by group: MISC, then SUPER NINTENDO
    assert_eq!(menu.borrow().tabs().map(|t| t.borrow().size()), Some(1));
    let values: Vec<String> = (0..2)
        .map(|i| row_component(&menu, i).borrow().get_value())
        .collect();
    assert_eq!(values, ["A tool", "SNES pack"]);

    // Y: SEARCH
    let prompts = top().borrow_mut().get_help_prompts();
    assert!(prompts.contains(&("y".to_owned(), "SEARCH".to_owned())));

    // the installed package: UPDATE and REMOVE; REMOVE queues the script
    let _hold = crate::app::content_installer::hold_queue();
    go_to_row(&env, 1);
    env.press(KEY_B);
    assert_eq!(
        top_settings_labels(),
        ["\u{F019} UPDATE", "\u{F014} REMOVE"]
    );
    env.press(KEY_DOWN);
    env.press(KEY_B);
    window::flush_deferred();
    assert!(top_is::<store::GuiBatoceraStore>());
    assert!(crate::app::content_installer::is_in_queue(
        ContentType::StoreUninstall,
        "sn-pack"
    ));
    drop(_hold);
    crate::app::content_installer::wait_idle();
    assert!(fake::take_commands().contains(&"batocera-store remove 'sn-pack'".to_owned()));
    cleanup();
}

#[test]
fn bezel_project_lists_installed_systems_and_sets_the_decoration() {
    let _env = Env::new();
    // the rule applied by the installer's listener
    batocera_in(&_env, &[], &[]);
    system_conf::set("global.bezel", "default");
    bezel::on_bezels_installed(ContentType::BezelInstall, "snes", true);
    assert_eq!(system_conf::get("snes.bezel"), "thebezelproject");
    // a set chosen for the system is kept
    system_conf::set("nes.bezel", "arcade_1980s");
    bezel::on_bezels_installed(ContentType::BezelInstall, "nes", true);
    assert_eq!(system_conf::get("nes.bezel"), "arcade_1980s");
    // global AUTO: the system stays on AUTO
    system_conf::set("global.bezel", "");
    bezel::on_bezels_installed(ContentType::BezelInstall, "gba", true);
    assert_eq!(system_conf::get("gba.bezel"), "");
    // removed: a system using them goes back to AUTO
    bezel::on_bezels_installed(ContentType::BezelUninstall, "snes", true);
    assert_eq!(system_conf::get("snes.bezel"), "");
    // a failure changes nothing
    system_conf::set("global.bezel", "default");
    bezel::on_bezels_installed(ContentType::BezelInstall, "md", false);
    assert_eq!(system_conf::get("md.bezel"), "");
    cleanup();
}

// ---------------------------------------------------------------------------
// DMD, MULTISCREENS, LED
// ---------------------------------------------------------------------------

#[test]
fn system_settings_have_dmd_multiscreens_and_the_disk_tools() {
    let env = Env::new();
    batocera_in(
        &env,
        &[],
        &["batocera-sync", "batocera-install", "batocera-format"],
    );
    open_system_settings();
    let labels = top_settings_labels();
    let dmd = pos(&labels, "DMD");
    assert!(pos(&labels, "SPLASH SETTING") < dmd);
    assert!(dmd < pos(&labels, "MULTISCREENS"));
    let backup = pos(&labels, "BACKUP USER DATA");
    assert!(backup < pos(&labels, "INSTALL ON A NEW DISK"));
    assert!(pos(&labels, "INSTALL ON A NEW DISK") < pos(&labels, "EJECT AN EXTRA DISK"));
    assert!(pos(&labels, "EJECT AN EXTRA DISK") < pos(&labels, "EXTRA DRIVE FILESYSTEM TYPE"));
    // no LED on this machine
    assert!(!has(&labels, "LED BRIGHTNESS"));
    clear_stack();

    system::open_developer_settings();
    let labels = top_settings_labels();
    assert!(pos(&labels, "FORMAT A DISK") < pos(&labels, "CLEAN GAMELISTS & REMOVE UNUSED MEDIA"));
    clear_stack();

    fake::set_executables(&[]);
    open_system_settings();
    let labels = top_settings_labels();
    assert!(!has(&labels, "BACKUP USER DATA"));
    assert!(!has(&labels, "INSTALL ON A NEW DISK"));
    assert!(has(&labels, "EJECT AN EXTRA DISK"));
    cleanup();
}

#[test]
fn dmd_settings_switch_the_server() {
    let env = Env::new();
    batocera_in(&env, &[], &["batocera-services"]);
    fake::set_output(
        "batocera-services list",
        &["dmd_real;*", "dmd_simulator;-"],
        0,
    );
    hardware::open_dmd_settings();
    assert_eq!(top_settings_labels(), ["SERVER", "FORMAT", "BRIGHTNESS"]);
    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    let (_, selected) = options::<String>(&menu, 0);
    assert_eq!(selected, ["dmd_real"]);
    // the simulator: the real server disabled and stopped, the simulator
    // enabled and started
    env.press(KEY_RIGHT);
    fake::take_commands();
    take_toasts();
    close_top();
    assert_eq!(
        fake::take_commands(),
        [
            "batocera-services disable 'dmd_real'",
            "batocera-services stop 'dmd_real'",
            "batocera-services enable 'dmd_simulator'",
            "batocera-services start 'dmd_simulator'",
        ]
    );
    assert_eq!(take_toasts(), ["\u{F011}  DMDSERVER restarted"]);
    cleanup();
}

#[test]
fn multiscreens_settings_offer_the_other_outputs() {
    let env = Env::new();
    batocera_in(&env, &[], &["batocera-backglass"]);
    system_conf::set("global.videooutput", "HDMI-1");
    fake::set_output("batocera-config lsoutputs", &["HDMI-1", "HDMI-2"], 0);
    fake::set_output("batocera-backglass list-themes", &["b", "A"], 0);
    hardware::open_multiscreens_settings();
    let labels = top_settings_labels();
    assert_eq!(
        labels,
        [
            "THEME",
            "VIDEO OUTPUT",
            "SCREEN ROTATION",
            "VIDEO OUTPUT",
            "SCREEN ROTATION",
        ]
    );
    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    assert_eq!(options::<String>(&menu, 0).0, ["AUTO", "A", "b"]);
    // the first screen's output is left out; AUTO kept, NONE offered
    assert_eq!(options::<String>(&menu, 1).0, ["HDMI-2", "auto", "NONE"]);
    assert_eq!(options::<String>(&menu, 3).0, ["HDMI-2", "auto"]);
    // a change needs a restart: quits with --exit-on-reboot-required only
    env.press(KEY_DOWN);
    env.press(KEY_RIGHT);
    settings::set_bool("ExitOnRebootRequired", true);
    take_toasts();
    close_top();
    assert_eq!(system_conf::get("global.videooutput2"), "none");
    assert_eq!(take_quit_requests(), [QuitMode::Quit]);
    assert!(take_toasts().is_empty());
    settings::set_bool("ExitOnRebootRequired", false);
    cleanup();
}

#[test]
fn led_rows_follow_the_led() {
    let env = Env::new();
    batocera_in(&env, &[], &[]);
    let dir = tempfile::tempdir().unwrap();
    let led = dir.path().join("multicolor:chassis");
    std::fs::create_dir_all(&led).unwrap();
    std::fs::write(led.join("multi_intensity"), "1 2 3").unwrap();
    std::fs::write(led.join("brightness"), "255").unwrap();
    std::fs::write(led.join("max_brightness"), "255").unwrap();
    crate::app::api_system::reset_leds_for_test(dir.path().to_str().unwrap());
    system_conf::set("led.colour", "10 20 30");

    let mut s = GuiSettings::new("test");
    led::add_led_rows(&mut s, false);
    assert_eq!(
        all_labels(s.menu()),
        [
            "ENABLE LED",
            "LED MODE",
            "COLOR PRESET",
            "RED",
            "GREEN",
            "BLUE",
            "LED BRIGHTNESS"
        ]
    );
    let menu = s.menu().clone();
    let (modes, mode) = options::<String>(&menu, 1);
    assert_eq!(modes, ["STATIC", "RAINBOW", "CHROMA", "PULSE", "BATTERY"]);
    assert_eq!(mode, ["static"]);
    // a colour that is no preset
    assert_eq!(options::<String>(&menu, 2).1, ["custom"]);
    drop(s);
    crate::app::api_system::reset_leds_for_test("/nonexistent/leds");
    cleanup();
}

/// The battery mode: its bar and editor instead of the colour, the menu
/// opened again when the mode changes or the editor closes.
#[test]
fn led_battery_levels_are_edited() {
    let env = Env::new();
    batocera_in(&env, &[], &[]);
    let dir = tempfile::tempdir().unwrap();
    let led = dir.path().join("multicolor:chassis");
    std::fs::create_dir_all(&led).unwrap();
    std::fs::write(led.join("multi_intensity"), "1 2 3").unwrap();
    crate::app::api_system::reset_leds_for_test(dir.path().to_str().unwrap());
    system_conf::set("led.mode", "battery");
    fake::set_output(
        "batocera-led-handheld battery_profile",
        &["0=BLINK_FF0000", "30=123456", "charging=PULSE", "full=X"],
        0,
    );

    system::open_system_settings_at(true);
    let labels = top_settings_labels();
    let at = labels.iter().position(|l| l == "LED MODE").unwrap();
    assert_eq!(
        labels[at..at + 3],
        ["LED MODE", "BATTERY LEVELS", "EDIT BATTERY LEVELS"]
    );
    assert!(!labels.iter().any(|l| l == "RED"));

    // the cursor is on LED MODE: down twice, OK (Batocera's B) opens
    // the editor
    env.press(KEY_DOWN);
    env.press(KEY_DOWN);
    env.press(KEY_B);
    let labels = [
        "NUMBER OF LEVELS",
        "COLOR",
        "EFFECT",
        "FROM BATTERY LEVEL",
        "COLOR",
        "EFFECT",
        "WHILE CHARGING",
        "WHEN FULL",
        "RESET TO DEFAULT",
    ];
    assert_eq!(top_settings_labels(), labels);
    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    assert_eq!(options::<usize>(&menu, 0).1, [2]);

    // a third level: saved, the menu rebuilt
    env.press(KEY_RIGHT);
    window::flush_deferred();
    assert_eq!(
        system_conf::get("led.battery.levels"),
        "0:BLINK_FF0000,30:123456,40:00FF00"
    );
    assert_eq!(system_conf::get("led.battery.full"), "X");
    assert_eq!(top_settings_labels(), labels);

    // closed: back in SYSTEM SETTINGS, opened again
    env.press(KEY_A);
    window::flush_deferred();
    assert!(top_settings_labels().iter().any(|l| l == "LED MODE"));

    // another mode: the colour rows come back
    env.press(KEY_RIGHT);
    window::flush_deferred();
    assert_eq!(system_conf::get("led.mode"), "static");
    assert!(top_settings_labels().iter().any(|l| l == "COLOR PRESET"));

    clear_stack();
    crate::app::api_system::reset_leds_for_test("/nonexistent/leds");
    cleanup();
}

// ---------------------------------------------------------------------------
// Disks
// ---------------------------------------------------------------------------

#[test]
fn backup_runs_on_the_chosen_device() {
    let env = Env::new();
    batocera_in(&env, &[], &["batocera-sync"]);
    fake::set_output(
        "batocera-sync list",
        &["INTERNAL", "DEV 1234-ABCD USB KEY - 29.8G"],
        0,
    );
    disks::open_backup_start();
    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    assert_eq!(top_settings_labels(), ["TARGET DEVICE"]);
    let (names, selected) = options::<String>(&menu, 0);
    assert_eq!(names, ["INTERNAL", "USB KEY - 29.8G"]);
    assert_eq!(selected, ["INTERNAL"]);
    assert_eq!(
        menu.borrow()
            .buttons()
            .iter()
            .map(|b| b.borrow().get_text().to_owned())
            .collect::<Vec<_>>(),
        ["START", "BACK"]
    );
    env.press(KEY_RIGHT);
    fake::set_output("batocera-sync sync '1234-ABCD'", &["Syncing"], 0);
    // START (the first button)
    menu.borrow_mut().set_cursor_to_buttons();
    env.press(KEY_B);
    finish_loading::<i32>();
    assert_eq!(msg_text(), "FINISHED");
    assert!(fake::take_commands().contains(&"batocera-sync sync '1234-ABCD'".to_owned()));
    clear_stack();

    // no device
    fake::set_output("batocera-sync list", &[], 0);
    disks::open_backup_start();
    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    assert_eq!(options::<String>(&menu, 0).0, ["NO DEVICE FOUND"]);
    cleanup();
}

#[test]
fn install_needs_its_parameters_and_the_confirmation() {
    let env = Env::new();
    batocera_in(&env, &[], &["batocera-install"]);
    // no architectures: the network is needed
    disks::open_install_start();
    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    assert!(top_settings_labels().is_empty());
    assert_eq!(
        menu.borrow()
            .buttons()
            .iter()
            .map(|b| b.borrow().get_text().to_owned())
            .collect::<Vec<_>>(),
        ["NETWORK REQUIRED"]
    );
    clear_stack();

    fake::set_output("batocera-install listDisks", &["sda Samsung (500G)"], 0);
    fake::set_output("batocera-install listArchs", &["bcm2711", "x86_64"], 0);
    fake::set_output("cat /boot/boot/batocera.board", &["bcm2711"], 0);
    disks::open_install_start();
    assert_eq!(
        top_settings_labels(),
        ["TARGET DEVICE", "TARGET ARCHITECTURE", "ARE YOU SURE?"]
    );
    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    assert_eq!(options::<String>(&menu, 0).0, ["SELECT", "Samsung (500G)"]);
    assert_eq!(options::<String>(&menu, 1).1, ["bcm2711"]);
    // the device chosen, not confirmed: INVALID PARAMETERS
    env.press(KEY_RIGHT);
    menu.borrow_mut().set_cursor_to_buttons();
    env.press(KEY_B);
    assert_eq!(msg_text(), "INVALID PARAMETERS");
    window::remove_gui(top().borrow().id());
    window::flush_deferred();
    // confirmed: the installation runs
    row_component(&menu, 2)
        .borrow_mut()
        .as_any_mut()
        .downcast_mut::<SwitchComponent>()
        .unwrap()
        .set_state(true);
    fake::take_commands();
    env.press(KEY_B);
    finish_loading::<i32>();
    assert!(fake::take_commands().contains(&"batocera-install install 'sda' 'bcm2711'".to_owned()));
    assert_eq!(
        msg_text(),
        "AN ERROR OCCURRED: check the system/logs directory"
    );
    cleanup();
}

#[test]
fn eject_asks_then_reloads_the_games() {
    let env = Env::new();
    batocera_in(&env, &[], &[]);
    fake::set_output(
        "batocera-storage-manager list_ejectable",
        &["usb1:/media/usb1"],
        0,
    );
    disks::open_unmount_drive_settings();
    assert_eq!(top_settings_labels(), ["MERGED DRIVE", "EJECT"]);
    env.press(KEY_DOWN);
    env.press(KEY_B);
    assert_eq!(
        msg_text(),
        "ARE YOU SURE YOU WANT TO EJECT THIS DRIVE?\n\nThis will unmount the drive and remove it from the boot configuration."
    );
    fake::take_commands();
    env.press(KEY_B);
    pump_until(top_is::<GuiMsgBox>);
    assert!(msg_text().starts_with("DEVICE EJECTED SAFELY."));
    assert_eq!(
        fake::take_commands(),
        ["batocera-storage-manager eject '/media/usb1'"]
    );
    ext::take_log();
    env.press(KEY_B);
    assert!(ext::take_log().contains(&"reload games false with triggers".to_owned()));
    cleanup();
}

#[test]
fn format_asks_then_formats_in_the_background() {
    let env = Env::new();
    batocera_in(&env, &[], &["batocera-format"]);
    fake::set_output(
        "batocera-format listDisks",
        &["INTERNAL INTERNAL", "sda Samsung (500G)"],
        0,
    );
    fake::set_output(
        "batocera-format listFstypes",
        &["ext4", "btrfs", "exfat"],
        0,
    );
    disks::open_format_drive_settings();
    assert_eq!(
        top_settings_labels(),
        ["DEVICE TO FORMAT", "FILE SYSTEM", "FORMAT NOW"]
    );
    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    assert_eq!(
        options::<String>(&menu, 0).0,
        ["INTERNAL", "Samsung (500G)"]
    );
    env.press(KEY_RIGHT);
    env.press(KEY_DOWN);
    env.press(KEY_DOWN);
    env.press(KEY_B);
    assert_eq!(msg_text(), "ARE YOU SURE YOU WANT TO FORMAT THIS DRIVE?");
    fake::set_output("batocera-format format 'sda' 'ext4'", &["Formatting"], 69);
    take_toasts();
    env.press(KEY_B);
    assert_eq!(
        wait_toasts(),
        ["A REBOOT IS REQUIRED TO COMPLETE THE OPERATION"]
    );
    pump_until(|| !disks::is_formatting());
    assert!(fake::take_commands().contains(&"batocera-format format 'sda' 'ext4'".to_owned()));
    cleanup();
}

#[test]
fn store_rows_and_groups() {
    let _env = Env::new();
    let package = PacmanPackage {
        name: "pack".into(),
        available_version: "2.0".into(),
        packager: "me".into(),
        repository: "other".into(),
        installed_size: 2048,
        ..PacmanPackage::default()
    };
    assert_eq!(
        store::details_text(&package, false, false),
        "\u{f0C5}  pack  \u{f085}  2.0  \u{f007}  me  \u{f114}  other  \u{f0A0}  2.00 MB"
    );
    assert_eq!(
        store::details_text(&package, false, true),
        "CURRENTLY IN DOWNLOAD QUEUE"
    );
    assert_eq!(store::kilo_bytes_to_string(512), "512.00 KB");
    let mut names = std::collections::BTreeMap::new();
    names.insert("snes".to_owned(), "Super Nintendo".to_owned());
    let packages = [("b", "sys-snes"), ("a", ""), ("c", "sys-x"), ("d", "tools")]
        .map(|(d, g)| PacmanPackage {
            name: d.into(),
            description: d.into(),
            group: g.into(),
            ..PacmanPackage::default()
        })
        .to_vec();
    let arranged = store::arrange_packages(packages, &names);
    assert_eq!(
        arranged
            .iter()
            .map(|p| (p.description.as_str(), p.group.as_str()))
            .collect::<Vec<_>>(),
        [("a", "MISC"), ("b", "SUPER NINTENDO"), ("d", "TOOLS")]
    );
}
