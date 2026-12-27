//! Characterization of Batocera's `ApiSystem` scripts (with the commands'
//! fake: no process is started).

use super::runner::{reset, set_code, set_executables, set_output, take_commands};
use super::*;
use crate::core::test_lock;

#[test]
fn scripting_support_looks_for_the_programs() {
    reset();
    assert!(!is_scripting_supported(ScriptId::Wifi));
    // the features without a program are always there
    assert!(is_scripting_supported(ScriptId::ThemesDownloader));
    assert!(is_scripting_supported(ScriptId::Retroachievements));
    assert!(is_scripting_supported(ScriptId::GameSettings));

    set_executables(&["batocera-wifi", "pdftoppm"]);
    assert!(is_scripting_supported(ScriptId::Wifi));
    // both programs needed
    assert!(!is_scripting_supported(ScriptId::PdfExtraction));
    set_executables(&["pdftoppm", "pdfinfo", "batocera-planemode"]);
    assert!(is_scripting_supported(ScriptId::PdfExtraction));
    assert!(is_scripting_supported(ScriptId::ReadPlaneMode));
    assert!(is_scripting_supported(ScriptId::WritePlaneMode));
    assert!(take_commands().is_empty());
}

/// Plain ES mode: systemd's or elogind's suspend, found where the kernel
/// can sleep and logind allows it.
#[test]
fn plain_es_mode_suspend() {
    let _lock = test_lock::lock();
    reset();
    // nothing found
    assert_eq!(find_es_suspend_command("mem"), None);
    super::runner::fake::add_files(&["/run/systemd/system", "/bin/systemctl"]);
    assert_eq!(find_es_suspend_command(""), None);
    assert_eq!(find_es_suspend_command("disk"), None);
    assert_eq!(
        find_es_suspend_command("freeze disk"),
        Some("systemctl suspend")
    );
    assert!(take_commands().is_empty(), "no busctl: not asked");
    // systemctl without a running systemd: elogind's loginctl
    reset();
    super::runner::fake::add_files(&["/usr/bin/systemctl", "/usr/bin/loginctl"]);
    assert_eq!(find_es_suspend_command("mem"), Some("loginctl suspend"));
    // logind asked when busctl is there
    super::runner::fake::add_files(&["/usr/bin/busctl"]);
    set_output(LOGIND_CAN_SUSPEND, &["s \"no\""], 0);
    assert_eq!(find_es_suspend_command("mem"), None);
    set_output(LOGIND_CAN_SUSPEND, &["s \"yes\""], 1);
    assert_eq!(find_es_suspend_command("mem"), None);
    set_output(LOGIND_CAN_SUSPEND, &["s \"yes\""], 0);
    assert_eq!(find_es_suspend_command("mem"), Some("loginctl suspend"));
    assert_eq!(take_commands(), [LOGIND_CAN_SUSPEND; 3]);

    // the suspend runs it
    set_power_state_for_test("mem");
    assert!(is_scripting_supported(ScriptId::Suspend));
    take_commands();
    suspend();
    assert_eq!(
        take_commands().last().map(String::as_str),
        Some("loginctl suspend")
    );
    // a Batocera installation: Batocera's test and script only
    crate::core::installation::set_batocera_for_test(true);
    assert!(!is_scripting_supported(ScriptId::Suspend));
    suspend();
    assert_eq!(
        take_commands().last().map(String::as_str),
        Some("/usr/bin/batocera-shutdown gui")
    );
    crate::core::installation::set_batocera_for_test(false);
    set_power_state_for_test("");
    reset();
}

#[test]
fn suspend_asks_pm_is_supported() {
    let _lock = test_lock::lock();
    reset();
    assert!(!is_scripting_supported(ScriptId::Suspend));
    assert!(take_commands().is_empty());
    super::runner::fake::set_executables(&["pm-is-supported"]);
    // pm-suspend is in /usr/sbin
    assert!(!is_scripting_supported(ScriptId::Suspend));
}

/// Batocera's NFC: the script installed and its reader ready; a write
/// waits for the script's answer, the path quoted for the shell.
#[test]
fn nfc_needs_the_script_and_a_ready_reader() {
    reset();
    assert!(!nfc_is_available());
    set_executables(&["batocera-nfc"]);
    assert!(!nfc_is_available());
    super::runner::fake::add_files(&[NFC_RUNNING]);
    assert!(nfc_is_available());
    set_executables(&[]);
    super::runner::fake::add_files(&[NFC_RUNNING]);
    assert!(!nfc_is_available());

    assert!(nfc_write("/userdata/roms/nes/it's.nes"));
    set_code("batocera-nfc --write '/userdata/roms/nes/x.nes'", 1);
    assert!(!nfc_write("/userdata/roms/nes/x.nes"));
    assert_eq!(
        take_commands(),
        [
            "batocera-nfc --write '/userdata/roms/nes/it'\\''s.nes'",
            "batocera-nfc --write '/userdata/roms/nes/x.nes'",
        ]
    );
}

#[test]
fn values_are_quoted_for_the_shell() {
    reset();
    assert_eq!(shell_quote("a b"), "'a b'");
    assert_eq!(shell_quote("it's"), "'it'\\''s'");
    assert!(enable_wifi("My \"Box\"", "k$y`x`", "FR"));
    assert!(disable_wifi());
    assert!(set_timezone("Europe/Paris"));
    assert!(!set_timezone(""));
    assert_eq!(
        take_commands(),
        [
            "batocera-wifi enable 'My \"Box\"' 'k$y`x`' 'FR'",
            "batocera-wifi disable",
            "batocera-timezone set 'Europe/Paris'",
        ]
    );
}

/// Batocera bug fixed: the Wi-Fi key is not logged.
/// 43.1's `batocera-wifi` keeps one network; the later one, several.
#[test]
fn saved_wifi_networks() {
    reset();
    assert!(!wifi_saves_networks());
    let one = "case \"${ACTION}\" in\n    \"list\")\n    \"enable\")\n    \"disable\")\n";
    super::runner::set_text("/usr/bin/batocera-wifi", one);
    assert!(!wifi_saves_networks());
    let several = format!("{one}    \"connected\")\n    \"configure\")\n    \"connect\")\n");
    super::runner::set_text("/usr/bin/batocera-wifi", &several);
    assert!(wifi_saves_networks());

    assert!(configure_wifi());
    assert!(connect_wifi("My 'Box'; $(reboot)"));
    assert_eq!(get_connected_wifi_ssid(), "");
    set_output("batocera-wifi connected", &["Home net"], 0);
    assert_eq!(get_connected_wifi_ssid(), "Home net");
    assert_eq!(
        take_commands(),
        [
            "batocera-wifi configure",
            "batocera-wifi connect 'My '\\''Box'\\''; $(reboot)'",
            "batocera-wifi connected",
            "batocera-wifi connected",
        ]
    );
}

#[test]
fn the_wifi_key_is_not_logged() {
    let (command, logged) = enable_wifi_command("home", "s3cret key", "FR");
    assert_eq!(command, "batocera-wifi enable 'home' 's3cret key' 'FR'");
    assert_eq!(logged, "batocera-wifi enable 'home' <redacted> 'FR'");
    assert!(!logged.contains("s3cret"));
}

#[test]
fn scripts_report_failures() {
    reset();
    set_code("batocera-wifi disable", 1);
    assert!(!disable_wifi());
    // ping: the three servers in turn
    set_code("ping -c 1 -W 2 -t 255 8.8.8.8", 1);
    set_code("ping -c 1 -W 2 -t 255 1.1.1.1", 1);
    set_code("ping -c 1 -W 2 -t 255 9.9.9.9", 0);
    take_commands();
    assert!(ping());
    assert_eq!(take_commands().len(), 3);
    set_code("ping -c 1 -W 2 -t 255 9.9.9.9", 2);
    assert!(!ping());
}

#[test]
fn enumerations_and_first_lines() {
    reset();
    set_output(
        "batocera-audio list",
        &["auto\tAuto", "alsa_output.hdmi\tHDMI output"],
        0,
    );
    set_output("batocera-audio get", &["alsa_output.hdmi", "ignored"], 0);
    assert_eq!(
        get_available_audio_output_devices(),
        ["auto\tAuto", "alsa_output.hdmi\tHDMI output"]
    );
    assert_eq!(get_current_audio_output_device(), "alsa_output.hdmi");
    // no output: empty
    assert_eq!(get_current_audio_output_profile(), "");
    assert!(get_available_audio_output_profiles().is_empty());
    // the storage defaults to INTERNAL
    assert_eq!(get_current_storage(), "INTERNAL");
    set_output("batocera-config storage current", &["DEV 1234"], 0);
    assert_eq!(get_current_storage(), "DEV 1234");
}

#[test]
fn version_from_the_script() {
    let _lock = test_lock::lock();
    reset();
    set_executables(&["batocera-version"]);
    set_output("batocera-version", &["43.1 2026/05/30 04:34"], 0);
    assert_eq!(get_version(false), "43.1 2026/05/30 04:34");
    assert_eq!(get_version(true), "none");
    set_output("batocera-version --extra", &["x86_64"], 0);
    assert_eq!(get_version(true), "x86_64");
}

#[test]
fn services_and_their_switch() {
    reset();
    set_output(
        "batocera-services list",
        &["syncthing;*", "tailscale;-", "bad line", "a;b;c"],
        0,
    );
    assert_eq!(
        get_services(),
        [
            Service {
                name: "syncthing".into(),
                enabled: true
            },
            Service {
                name: "tailscale".into(),
                enabled: false
            },
        ]
    );
    take_commands();
    assert!(enable_service("my service", true));
    assert_eq!(
        take_commands(),
        [
            "batocera-services enable 'my service'",
            "batocera-services start 'my service'"
        ]
    );
    // not started when the first step failed
    set_code("batocera-services disable 'x'", 1);
    assert!(!enable_service("x", false));
    assert_eq!(take_commands(), ["batocera-services disable 'x'"]);
}

#[test]
fn keyboard_layouts_are_code_and_name() {
    reset();
    set_output(
        "/usr/bin/batocera-keyboard list-layouts",
        &["us English (US)", "fr   French\r", "", "nospace"],
        0,
    );
    assert_eq!(
        get_script_output("/usr/bin/batocera-keyboard list-layouts"),
        [
            ("us".to_owned(), "English (US)".to_owned()),
            ("fr".to_owned(), "French".to_owned()),
        ]
    );
    take_commands();
    assert!(set_keyboard("fr", "none"));
    assert_eq!(
        take_commands(),
        ["/usr/bin/batocera-keyboard set 'fr' 'none'"]
    );
}

#[test]
fn current_timezone_falls_back_to_detect() {
    reset();
    set_output("batocera-timezone detect", &["Europe/Paris"], 0);
    assert_eq!(get_current_timezone(), "Europe/Paris");
    set_output("batocera-timezone get", &[" America/New_York \n"], 0);
    assert_eq!(get_current_timezone(), "America/New_York");
}

#[test]
fn timezones_of_the_continent_folders() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for (continent, zone) in [
        ("Europe", "Paris"),
        ("Europe", "Berlin"),
        ("America", "New_York"),
        ("posix", "Europe"),
    ] {
        std::fs::create_dir_all(root.join(continent)).unwrap();
        std::fs::write(root.join(continent).join(zone), "").unwrap();
    }
    // a folder in a continent is not a zone
    std::fs::create_dir_all(root.join("America").join("Argentina")).unwrap();
    assert_eq!(
        get_timezones_in(root.to_str().unwrap()),
        ["America/New_York", "Europe/Berlin", "Europe/Paris"]
    );
    assert!(get_timezones_in("/nonexistent/zoneinfo").is_empty());
}

#[test]
fn brightness_in_percent() {
    let dir = tempfile::tempdir().unwrap();
    let dev = dir.path().join("panel");
    std::fs::create_dir_all(&dev).unwrap();
    std::fs::write(dev.join("brightness"), "128\n").unwrap();
    std::fs::write(dev.join("max_brightness"), "255\n").unwrap();
    // max 0: skipped
    let off = dir.path().join("off");
    std::fs::create_dir_all(&off).unwrap();
    std::fs::write(off.join("brightness"), "1").unwrap();
    std::fs::write(off.join("max_brightness"), "0").unwrap();
    let devices = get_brightness_in(dir.path().to_str().unwrap());
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].value, 50);
    let mut d = devices[0].clone();
    d.value = 100;
    set_brightness(&d);
    assert_eq!(
        std::fs::read_to_string(dev.join("brightness")).unwrap(),
        "255"
    );
    d.value = 0;
    set_brightness(&d);
    assert_eq!(
        std::fs::read_to_string(dev.join("brightness")).unwrap(),
        "2"
    );
}

#[test]
fn ip_address_and_host_name() {
    let _lock = test_lock::lock();
    reset();
    super::runner::fake::set_ip_address(NOT_CONNECTED);
    assert_eq!(get_ip_address(), "NOT CONNECTED");
    super::runner::fake::set_ip_address("192.168.1.20");
    assert_eq!(get_ip_address(), "192.168.1.20");
    crate::core::system_conf::set("system.hostname", "");
    assert_eq!(get_hosts_name(), "127.0.0.1");
    crate::core::system_conf::set("system.hostname", "CABINET");
    assert_eq!(get_hosts_name(), "CABINET");
}

#[test]
fn file_manager_runs_its_launcher() {
    reset();
    assert!(launch_file_manager());
    assert_eq!(take_commands(), ["filemanagerlauncher"]);
    set_code("filemanagerlauncher", 1);
    assert!(!launch_file_manager());
}

#[test]
fn bios_informations_are_parsed_by_system() {
    reset();
    set_output(
        "batocera-systems",
        &[
            "> adam",
            "MISSING 4fe4f6800076ea3d897d4285653447bd bios/adam.zip",
            "INVALID 0423e9e9bf5036aa1e9d656b6a1f842c bios/a file.zip",
            "> amiga1200",
            "MISSING - bios/kick.A1200",
            "not-a-file",
        ],
        0,
    );
    let bios = get_bios_informations("");
    assert_eq!(take_commands(), ["batocera-systems"]);
    assert_eq!(bios.len(), 2);
    assert_eq!(bios[0].name, "adam");
    assert_eq!(
        bios[0].bios[1],
        BiosFile {
            status: "INVALID".into(),
            md5: "0423e9e9bf5036aa1e9d656b6a1f842c".into(),
            path: "bios/a file.zip".into(),
        }
    );
    // a line of fewer than three words is not a file
    assert_eq!(bios[1].bios.len(), 1);

    // the launch check filters on the system; "No missing bios" is none
    set_output("batocera-systems --filter 'psx'", &["No missing bios"], 0);
    assert!(!has_missing_bios("psx"));
    set_output(
        "batocera-systems --filter 'adam'",
        &["> adam", "MISSING x bios/adam.zip"],
        0,
    );
    assert!(has_missing_bios("adam"));
    set_output(
        "batocera-systems --filter 'adam'",
        &["> adam", "INVALID x bios/adam.zip"],
        0,
    );
    assert!(!has_missing_bios("adam"));
}

#[test]
fn shader_sets_are_the_folders_with_rendering_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let user = dir.path().join("user/configs");
    let system = dir.path().join("system/configs");
    for folder in [
        system.join("scanlines"),
        system.join("retro"),
        system.join("empty"),
        user.join("mine"),
        user.join("retro"),
    ] {
        std::fs::create_dir_all(&folder).unwrap();
        if !folder.ends_with("empty") {
            std::fs::write(folder.join("rendering-defaults.yml"), "").unwrap();
        }
    }
    // the configs folder's own file is not a set
    std::fs::write(system.join("rendering-defaults.yml"), "").unwrap();
    let list = get_shader_list_in(&[user.to_str().unwrap(), system.to_str().unwrap()]);
    assert_eq!(list, ["mine", "retro", "scanlines"]);
}

#[test]
fn video_filters_are_the_filt_files() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a");
    let b = dir.path().join("b");
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    for f in [
        a.join("2xsai.filt"),
        a.join("readme.txt"),
        b.join("2xsai.filt"),
        b.join("blargg.filt"),
    ] {
        std::fs::write(f, "").unwrap();
    }
    let list = get_video_filter_list_in(&[a.to_str().unwrap(), b.to_str().unwrap(), ""]);
    // listed once though in both folders (Batocera bug fixed)
    assert_eq!(list, ["2xsai", "blargg"]);
}

#[test]
fn store_packages_are_read_from_the_xml_list() {
    let xml = "<packages>\
        <package><name>pkg1</name><repository>batocera</repository>\
        <available_version>1.0</available_version><description>Package one</description>\
        <group>sys-snes</group><license>MIT</license><license>GPL</license>\
        <packager>me</packager><status>installed</status><arch>any</arch>\
        <download_size>2048</download_size><installed_size>4096</installed_size>\
        <preview_url>http://x/p.png</preview_url></package>\
        <package><description>no name</description></package>\
        </packages>";
    let packages = parse_store_packages(xml);
    assert_eq!(packages.len(), 1);
    let p = &packages[0];
    assert_eq!(p.name, "pkg1");
    assert_eq!(p.licenses, ["MIT", "GPL"]);
    assert_eq!((p.download_size, p.installed_size), (2048, 4096));
    assert!(p.is_installed());
    assert!(parse_store_packages("").is_empty());
    assert!(parse_store_packages("<other/>").is_empty());

    reset();
    let lines = std::cell::RefCell::new(Vec::new());
    set_output("batocera-store install 'pkg 1'", &["a >>>10", "b"], 0);
    let (last, code) =
        install_batocera_store_package("pkg 1", &|l| lines.borrow_mut().push(l.to_owned()));
    assert_eq!((last.as_str(), code), ("b", 0));
    assert_eq!(*lines.borrow(), ["a >>>10", "b"]);
    uninstall_batocera_store_package("pkg", &|_| {});
    refresh_batocera_store_package_list();
    update_batocera_store_package_list();
    assert_eq!(
        take_commands(),
        [
            "batocera-store install 'pkg 1'",
            "batocera-store remove 'pkg'",
            "batocera-store refresh",
            "batocera-store clean-all",
            "batocera-store update",
        ]
    );
}

#[test]
fn bezels_are_read_from_their_list() {
    let lines: Vec<String> = [
        "[I] snes http://bezels/snes /userdata/decorations/thebezelproject/games/snes",
        "[A]\tnes\t-\t/folder",
        "[A] ? http://x",
        "[X] gba http://x",
        "[A]",
        "[A] sms -",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    let bezels = parse_bezels_list(&lines);
    assert_eq!(bezels.len(), 3);
    assert!(bezels[0].is_installed);
    assert_eq!(bezels[0].url, "http://bezels/snes");
    assert_eq!(bezels[1].url, "/folder");
    assert!(!bezels[1].is_installed);
    // a "-" URL without a folder (Batocera read past the words)
    assert_eq!(bezels[2].url, "");

    reset();
    install_batocera_bezel("snes", &|_| {});
    uninstall_batocera_bezel("snes", &|_| {});
    assert_eq!(
        take_commands(),
        [
            "batocera-es-thebezelproject install 'snes'",
            "batocera-es-thebezelproject remove 'snes'",
        ]
    );
}

#[test]
fn update_and_disk_scripts() {
    // The scripts' logs go to the log folder: a temporary home, never the
    // user's `~/.emulationstation`.
    let _home = crate::test_support::TempHome::new();
    reset();
    set_output("batocera-config canupdate", &["43.2"], 0);
    assert_eq!(can_update(), (true, vec!["43.2".to_owned()]));
    set_output("batocera-config canupdate", &[], 1);
    assert!(!can_update().0);

    set_output("batocera-upgrade", &["Downloading >>> 10%", "Done"], 0);
    let seen = std::cell::RefCell::new(Vec::new());
    assert_eq!(
        update_system(&|l| seen.borrow_mut().push(l.to_owned())),
        ("Done".to_owned(), 0)
    );
    assert_eq!(seen.borrow().len(), 2);
    take_commands();

    backup_system("x", &|_| {});
    assert_eq!(take_commands(), ["batocera-sync sync 'x'"]);
    install_system("/dev/sda", "bcm2711", &|_| {});
    assert_eq!(
        take_commands(),
        ["batocera-install install '/dev/sda' 'bcm2711'"]
    );
    assert!(eject_drive("/media/USB DISK"));
    assert_eq!(
        take_commands(),
        ["batocera-storage-manager eject '/media/USB DISK'"]
    );
    // the storage requests (`mergeDrive`, `prepareDrive`,
    // `ignoreDevicePermanently`)
    assert!(merge_drive("/media/My Games"));
    set_code("batocera-storage-manager format 'sdb' 'btrfs'", 1);
    assert!(!prepare_drive("sdb", "btrfs"));
    assert!(ignore_device_permanently("SanDisk_Ultra_4C53$(x)"));
    assert_eq!(
        take_commands(),
        [
            "batocera-storage-manager merge '/media/My Games'",
            "batocera-storage-manager format 'sdb' 'btrfs'",
            "batocera-storage-manager ignore 'SanDisk_Ultra_4C53$(x)'",
        ]
    );
    set_output("batocera-format format 'sda' 'exfat'", &["Formatting"], 69);
    assert_eq!(format_disk("sda", "exfat", &|_| {}), 69);
    get_available_backup_devices();
    get_available_install_devices();
    get_available_install_architectures();
    get_ejectable_drives();
    get_format_disk_list();
    assert_eq!(
        take_commands()[1..],
        [
            "batocera-sync list",
            "batocera-install listDisks",
            "batocera-install listArchs",
            "batocera-storage-manager list_ejectable",
            "batocera-format listDisks",
        ]
    );
}

// ---- bluetooth -----------------------------------------------------------------

#[test]
fn bluetooth_device_commands_quote_the_address() {
    reset();
    assert!(pair_bluetooth_device("00:11:22:33:44:55"));
    assert!(connect_bluetooth_device("00:11:22:33:44:55"));
    assert!(disconnect_bluetooth_device("00:11:22:33:44:55"));
    assert!(remove_bluetooth_device("00:11:22:33:44:55"));
    assert!(forget_bluetooth_controllers());
    assert_eq!(
        take_commands(),
        [
            "batocera-bluetooth trust '00:11:22:33:44:55'",
            "batocera-bluetooth connect '00:11:22:33:44:55'",
            "batocera-bluetooth disconnect '00:11:22:33:44:55'",
            "batocera-bluetooth remove '00:11:22:33:44:55'",
            "batocera-config forgetBT",
        ]
    );
    set_code("batocera-bluetooth remove 'x'", 1);
    assert!(!remove_bluetooth_device("x"));
}

#[test]
fn automatic_pairing_streams_its_status() {
    reset();
    set_output(
        "batocera-bluetooth trust input",
        &["Searching", "Paired 00:11:22:33:44:55"],
        0,
    );
    let seen = std::cell::RefCell::new(Vec::new());
    assert!(scan_new_bluetooth(&|l: &str| seen
        .borrow_mut()
        .push(l.to_owned())));
    assert_eq!(*seen.borrow(), ["Searching", "Paired 00:11:22:33:44:55"]);
    set_output("batocera-bluetooth trust input", &[], 1);
    assert!(!scan_new_bluetooth(&|_: &str| {}));
}

#[test]
fn paired_devices_and_their_attributes() {
    reset();
    let line =
        r#"<device id="00:11:22:33:44:55" name="8BitDo Pro 2" type="joystick" connected="yes" />"#;
    set_output("batocera-bluetooth list", &[line], 0);
    assert_eq!(get_paired_bluetooth_device_list(), [line]);
    assert_eq!(extract_attribute(line, "id"), "00:11:22:33:44:55");
    assert_eq!(extract_attribute(line, "name"), "8BitDo Pro 2");
    assert_eq!(extract_attribute(line, "type"), "joystick");
    assert_eq!(extract_attribute(line, "connected"), "yes");
    assert_eq!(extract_attribute(line, "status"), "");
    assert_eq!(extract_attribute(r#"<device id="x"#, "id"), "");
}

#[test]
fn live_devices_stream_then_stop_once() {
    reset();
    set_output(
        "exec batocera-bluetooth live_devices",
        &[r#"<device id="AA:BB:CC:DD:EE:FF" name="Pad" type="joystick" status="added" />"#],
        0,
    );
    let lines = Arc::new(Mutex::new(Vec::new()));
    let l = lines.clone();
    let live = start_bluetooth_live_devices(move |line| l.lock().unwrap().push(line.to_owned()));
    assert_eq!(lines.lock().unwrap().len(), 1);
    assert_eq!(take_commands(), ["exec batocera-bluetooth live_devices"]);
    live.stop();
    live.stop();
    drop(live);
    assert_eq!(take_commands(), ["batocera-bluetooth stop_live_devices"]);
}

/// The listing's thread cannot start: an empty list, no stop script.
#[test]
fn a_live_listing_that_cannot_start_lists_nothing() {
    reset();
    super::runner::set_spawn_failure(true);
    let lines = Arc::new(Mutex::new(Vec::new()));
    let l = lines.clone();
    let live = start_bluetooth_live_devices(move |line| l.lock().unwrap().push(line.to_owned()));
    drop(live);
    assert!(lines.lock().unwrap().is_empty());
    assert!(take_commands().is_empty());
}

#[test]
fn a_live_listing_still_running_is_interrupted() {
    reset();
    // the listing's thread has started the script (the fake's process
    // group) and is blocked on its output
    let live = LiveDevices {
        state: Arc::new(Mutex::new(LiveState {
            pid: super::runner::fake::FAKE_PID,
            stopped: false,
        })),
    };
    drop(live);
    assert_eq!(
        take_commands(),
        [
            format!("kill -INT -{}", super::runner::fake::FAKE_PID),
            "batocera-bluetooth stop_live_devices".to_owned(),
        ]
    );
}

// ---- hotkeys and keyboard-to-pads --------------------------------------------

/// `batocera-joysticks-hotkeys`'s output on a Batocera 43.1 installation
/// (no user file).
const JOYSTICKS_HOTKEYS: &[&str] = &[
    "<hotkeys>",
    r#"  <hotkey button="start" action="exit" default="exit" />"#,
    r#"  <hotkey button="select" action="" default="" />"#,
    r#"  <hotkey button="a" action="controlcenter" default="controlcenter" />"#,
    r#"  <hotkey button="pageup" action="screenshot" default="screenshot" />"#,
    r#"  <hotkey button="r3" action="bezels" default="bezels" />"#,
    "</hotkeys>",
];

#[test]
fn joysticks_hotkeys_are_read_and_written() {
    reset();
    set_output("batocera-joysticks-hotkeys", JOYSTICKS_HOTKEYS, 0);
    let hotkeys = get_joysticks_hotkeys();
    assert_eq!(hotkeys.len(), 5);
    assert_eq!(
        hotkeys[0],
        Hotkey {
            button: "start".to_owned(),
            action: "exit".to_owned(),
            default_action: "exit".to_owned(),
        }
    );
    assert_eq!(hotkeys[1].action, "");
    assert_eq!(hotkeys[1].default_action, "");

    set_output(
        "batocera-joysticks-hotkeys --values",
        &["bezels", "exit", "menu"],
        0,
    );
    assert_eq!(get_joysticks_hotkeys_values(), ["bezels", "exit", "menu"]);

    take_commands();
    set_joysticks_hotkeys(&[
        Hotkey {
            button: "start".to_owned(),
            action: "default".to_owned(),
            ..Hotkey::default()
        },
        Hotkey {
            button: "select".to_owned(),
            action: "menu".to_owned(),
            ..Hotkey::default()
        },
    ]);
    assert_eq!(
        take_commands(),
        ["batocera-joysticks-hotkeys  --start 'default' --select 'menu'"]
    );
    // Batocera bug fixed: a button with shell syntax is left out
    set_joysticks_hotkeys(&[
        Hotkey {
            button: "x;reboot".to_owned(),
            action: "menu".to_owned(),
            ..Hotkey::default()
        },
        Hotkey {
            button: "page_up-2".to_owned(),
            action: "exit".to_owned(),
            ..Hotkey::default()
        },
    ]);
    assert_eq!(
        take_commands(),
        ["batocera-joysticks-hotkeys  --page_up-2 'exit'"]
    );

    // no output, or not XML: nothing
    set_output("batocera-joysticks-hotkeys", &[], 0);
    assert!(get_joysticks_hotkeys().is_empty());
    set_output("batocera-joysticks-hotkeys", &["hotkey + start : exit"], 0);
    assert!(get_joysticks_hotkeys().is_empty());
}

/// `batocera-hotkeys --values`'s output (first lines) on Batocera 43.1.
const HOTKEYS_VALUES: &[&str] = &[
    "<mapping>",
    r#"<key code="KEY_FRONT" evcode="key:front" name="bezels" />"#,
    r#"<key code="KEY_EXIT" evcode="key:exit" name="exit" />"#,
    "</mapping>",
];

#[test]
fn global_hotkeys_are_read_and_written() {
    reset();
    set_output("batocera-hotkeys --values", HOTKEYS_VALUES, 0);
    assert_eq!(get_global_hotkeys_values(), ["bezels", "exit"]);
    assert_eq!(
        get_keyboardtopad_key_values(),
        [
            KeyboardtopadKey {
                name: "bezels".to_owned(),
                value: "key:front".to_owned(),
            },
            KeyboardtopadKey {
                name: "exit".to_owned(),
                value: "key:exit".to_owned(),
            },
        ]
    );

    set_output(
        "batocera-hotkeys",
        &[
            "<hotkeys>",
            r#"  <device fancy_name="Steam Deck" config="Steam_Deck-28de-1205.mapping">"#,
            r#"    <hotkey key="BTN_MODE" action="menu" />"#,
            r#"    <hotkey key="KEY_VOLUMEUP" action="" />"#,
            "  </device>",
            "</hotkeys>",
        ],
        0,
    );
    let hotkeys = get_global_hotkeys();
    assert_eq!(hotkeys.len(), 2);
    assert_eq!(
        hotkeys[0],
        GlobalHotkey {
            device_fancy_name: "Steam Deck".to_owned(),
            device_config: "Steam_Deck-28de-1205.mapping".to_owned(),
            key: "BTN_MODE".to_owned(),
            action: "menu".to_owned(),
        }
    );
    assert_eq!(hotkeys[1].action, "");
    // Batocera 43.1's output: no device with hotkeys
    set_output("batocera-hotkeys", &["<hotkeys>", "</hotkeys>"], 0);
    assert!(get_global_hotkeys().is_empty());

    set_output(
        "batocera-hotkeys --detect",
        &[
            "<keys>",
            r#"<key event="/dev/input/event3" key="KEY_F12" config="Kb-01-02.mapping" count="2" />"#,
            "</keys>",
        ],
        0,
    );
    let detected = detect_global_hotkeys();
    assert_eq!(detected.len(), 1);
    assert_eq!(detected[0].key, "KEY_F12");
    assert_eq!(detected[0].device_config, "Kb-01-02.mapping");

    take_commands();
    set_global_hotkey("Kb-01-02.mapping", "KEY_F12", "exit");
    remove_global_hotkey("Kb-01-02.mapping", "KEY_F12");
    assert_eq!(
        take_commands(),
        [
            "batocera-hotkeys --set --config 'Kb-01-02.mapping' --key 'KEY_F12' --action 'exit'",
            "batocera-hotkeys --remove --config 'Kb-01-02.mapping' --key 'KEY_F12'",
        ]
    );
}

#[test]
fn leds_follow_the_sysfs_devices() {
    let _lock = test_lock::lock();
    reset();
    crate::core::system_conf::reset_conf();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_str().unwrap();

    // none
    reset_leds_for_test(root);
    assert_eq!(get_led(), None);
    assert_eq!(get_led_brightness(), None);

    // a unified LED: its colour file, then led.colour
    let led = dir.path().join("multicolor:status");
    std::fs::create_dir_all(&led).unwrap();
    std::fs::write(led.join("multi_intensity"), "10 20 30\n").unwrap();
    std::fs::write(led.join("brightness"), "128").unwrap();
    std::fs::write(led.join("max_brightness"), "255").unwrap();
    reset_leds_for_test(root);
    assert_eq!(get_led(), Some((10, 20, 30)));
    assert_eq!(
        take_commands(),
        ["batocera-led-handheld block_color_changes"]
    );
    // known: the colour of batocera.conf, no script
    assert_eq!(get_led(), Some((255, 0, 165)));
    assert!(take_commands().is_empty());
    set_led_colours(300, -5, 7);
    assert_eq!(
        std::fs::read_to_string(led.join("multi_intensity")).unwrap(),
        "255 0 7"
    );
    assert_eq!(get_led_brightness(), Some(50));
    crate::core::system_conf::set("led.colour", "255 255 255");
    set_led_brightness(100);
    assert_eq!(
        std::fs::read_to_string(led.join("brightness")).unwrap(),
        "255\n"
    );
    set_led_enabled(false);
    assert_eq!(crate::core::system_conf::get("led.enabled"), "0");
    assert!(!is_led_enabled());
    assert_eq!(
        std::fs::read_to_string(led.join("multi_intensity")).unwrap(),
        "0 0 0"
    );

    // a malformed colour reads as 0 (Batocera threw)
    std::fs::write(led.join("multi_intensity"), "x").unwrap();
    reset_leds_for_test(root);
    assert_eq!(get_led(), Some((0, 0, 0)));

    reset_leds_for_test("/nonexistent/leds");
    crate::core::system_conf::reset_conf();
}

#[test]
fn led_modes_run_the_daemon() {
    use crate::core::system_conf;
    let _lock = test_lock::lock();
    reset();
    system_conf::reset_conf();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_str().unwrap();
    let led = dir.path().join("multicolor:status");
    std::fs::create_dir_all(&led).unwrap();
    let colour = || std::fs::read_to_string(led.join("multi_intensity")).unwrap();
    std::fs::write(led.join("multi_intensity"), "10 20 30").unwrap();
    reset_leds_for_test(root);

    // the battery mode: the daemon keeps drawing the level
    system_conf::set("led.mode", "battery");
    assert!(get_led().is_some());
    assert!(!is_led_monochrome());
    assert!(take_commands().is_empty());
    set_led_colours(1, 2, 3);
    assert_eq!(colour(), "10 20 30");

    set_led_mode("rainbow");
    assert_eq!(system_conf::get("led.mode"), "rainbow");
    assert_eq!(
        take_commands(),
        [
            "batocera-led-handheld unblock_color_changes",
            "batocera-led-handheld rainbow &"
        ]
    );
    // off whatever the mode, then the effect again
    set_led_enabled(false);
    assert_eq!(colour(), "0 0 0");
    set_led_enabled(true);
    assert_eq!(colour(), "0 0 0");
    assert_eq!(take_commands().len(), 2);

    system_conf::set("led.colour", "4 5 6");
    set_led_mode("static");
    assert_eq!(colour(), "4 5 6");
    assert_eq!(
        take_commands(),
        ["batocera-led-handheld unblock_color_changes"]
    );

    reset_leds_for_test("/nonexistent/leds");
    system_conf::reset_conf();
}

#[test]
fn led_devices_of_the_handhelds() {
    use crate::core::system_conf;
    let _lock = test_lock::lock();
    reset();
    system_conf::reset_conf();
    let device = |name: &str, files: &[(&str, &str)]| {
        let dir = tempfile::tempdir().unwrap();
        let led = dir.path().join(name);
        std::fs::create_dir_all(&led).unwrap();
        for (file, text) in files {
            std::fs::write(led.join(file), text).unwrap();
        }
        reset_leds_for_test(dir.path().to_str().unwrap());
        (dir, led)
    };
    let read = |path: std::path::PathBuf| std::fs::read_to_string(path).unwrap();

    // channels in another order (Retroid Pocket 5)
    let files = [
        ("multi_index", "blue green red\n"),
        ("multi_intensity", "30 20 10\n"),
        ("brightness", "0"),
        ("max_brightness", "200"),
    ];
    let (_dir, led) = device("rgb:l1", &files);
    assert_eq!(get_led(), Some((10, 20, 30)));
    set_led_colours(1, 2, 3);
    assert_eq!(read(led.join("multi_intensity")), "3 2 1");
    set_led_brightness(50);
    assert_eq!(read(led.join("brightness")), "100\n");

    // driven by the script
    let (_dir, _) = device("rgb:kbd_backlight", &[]);
    take_commands();
    assert_eq!(get_led(), Some((255, 0, 165)));
    assert_eq!(get_led_brightness(), Some(100));
    // the board's default, until the user sets one
    set_output("batocera-settings-get-master led.brightness", &["60 "], 0);
    assert_eq!(get_led_brightness(), Some(60));
    take_commands();
    set_led_brightness(40);
    assert_eq!(system_conf::get("led.brightness"), "40");
    assert_eq!(get_led_brightness(), Some(40));
    assert_eq!(
        take_commands(),
        ["batocera-led-handheld set_color_force_dec 255 0 165"]
    );

    // on or off (Ayn Odin)
    let (_dir, led) = device("left_joystick", &[("trigger", "x"), ("brightness", "0")]);
    assert_eq!(get_led(), Some((255, 255, 255)));
    assert!(is_led_monochrome());
    assert_eq!(read(led.join("trigger")), "none\n");
    set_led_colours(0, 9, 0);
    assert_eq!(read(led.join("brightness")), "1\n");

    // raw channels: the brightness is in the colour
    let (_dir, led) = device("l:b1", &[("brightness", "0")]);
    assert!(get_led().is_some());
    set_led_colours(0, 0, 200);
    assert_eq!(read(led.join("brightness")), "80");

    reset_leds_for_test("/nonexistent/leds");
    system_conf::reset_conf();
}

#[test]
fn background_threads_use_the_shared_fake() {
    let _lock = test_lock::lock();
    reset();
    set_output("batocera-systems", &["> a", "MISSING x y"], 0);
    // a thread that set nothing sees no output
    let other = || {
        std::thread::spawn(|| get_bios_informations(""))
            .join()
            .unwrap()
    };
    assert!(other().is_empty());
    super::runner::fake::share();
    assert_eq!(other().len(), 1);
    assert_eq!(take_commands().len(), 1);
    reset();
    assert!(other().is_empty());
}

#[test]
fn keyboardtopads_are_read() {
    reset();
    set_output(
        "keyboardToPads --search",
        &[
            "<keyboardtopads>",
            r#"  <device name="JammASD" config="JammASD.v04d8.pf1d0.yml" device="/dev/input/event4" />"#,
            "</keyboardtopads>",
        ],
        0,
    );
    assert_eq!(
        get_keyboardtopads(),
        [Keyboardtopad {
            name: "JammASD".to_owned(),
            config: "JammASD.v04d8.pf1d0.yml".to_owned(),
            device_path: "/dev/input/event4".to_owned(),
        }]
    );
    set_output(
        "keyboardToPads --config 'JammASD.v04d8.pf1d0.yml' --get-config",
        &[
            r#"<keyboardtopad name="JammASD" config="JammASD.v04d8.pf1d0.yml">"#,
            r#"  <device name="P1" type="joystick">"#,
            r#"    <key name="key:a" value="btn:south" />"#,
            "  </device>",
            r#"  <device name="HK" type="hotkeys">"#,
            "  </device>",
            "</keyboardtopad>",
        ],
        0,
    );
    let devices = get_keyboardtopad_devices("JammASD.v04d8.pf1d0.yml");
    assert_eq!(devices.len(), 2);
    assert_eq!(devices[0].name, "P1");
    assert_eq!(devices[0].type_, "joystick");
    assert_eq!(
        devices[0].keys,
        [KeyboardtopadKey {
            name: "key:a".to_owned(),
            value: "btn:south".to_owned(),
        }]
    );
    assert_eq!(devices[1].type_, "hotkeys");
    assert!(devices[1].keys.is_empty());

    // Batocera 43.1's output: no encoder
    set_output(
        "keyboardToPads --search",
        &["<keyboardtopads>", "</keyboardtopads>"],
        0,
    );
    assert!(get_keyboardtopads().is_empty());
}

#[test]
fn keyboardtopads_are_saved_device_by_device() {
    reset();
    let key = |name: &str, value: &str| KeyboardtopadKey {
        name: name.to_owned(),
        value: value.to_owned(),
    };
    let dev = |name: &str, type_: &str, keys: Vec<KeyboardtopadKey>| KeyboardtopadDevice {
        name: name.to_owned(),
        type_: type_.to_owned(),
        keys,
    };
    let ktp = Keyboardtopad {
        name: "JammASD".to_owned(),
        config: "J.yml".to_owned(),
        device_path: "/dev/input/event4".to_owned(),
    };
    save_keyboardtopads(
        &ktp,
        &[
            dev(
                "P1",
                "joystick",
                vec![key("key:a", "btn:south"), key("key:b", "btn:east")],
            ),
            // a pad without a name ends the pads
            dev("", "joystick", vec![key("key:c", "btn:south")]),
            dev("P3", "joystick", vec![key("key:d", "btn:south")]),
            dev("", "joystick", vec![]),
            dev("", "hotkeys", vec![key("key:f12", "key:exit")]),
        ],
    );
    assert_eq!(
        take_commands(),
        [
            "keyboardToPads --set --config 'J.yml' --device-number 0 --device-name 'P1' \
             --device-type 'joystick' --set-values 'btn:south=key:a,btn:east=key:b'",
            "keyboardToPads --set --config 'J.yml' --device-type 'joystick' --device-keep 1",
            "keyboardToPads --set --config 'J.yml' --device-number 0 --device-name '' \
             --device-type 'hotkeys' --set-values 'key:exit=key:f12'",
        ]
    );
}

#[test]
fn an_ev_key_is_detected_on_the_device() {
    reset();
    let command =
        "batocera-hotkeys --detect --count 1 --nowait --evformat --device '/dev/input/event4'";
    set_output(
        command,
        &[
            "<keys>",
            r#"<key event="/dev/input/event4" key="key:a" config="J-01-02.mapping" count="1" />"#,
            "</keys>",
        ],
        0,
    );
    assert_eq!(detect_ev_key("/dev/input/event4"), "key:a");
    set_output(command, &["<keys>", "</keys>"], 0);
    assert_eq!(detect_ev_key("/dev/input/event4"), "");
}

#[test]
fn control_center_is_waited_for() {
    reset();
    launch_controlcenter();
    assert_eq!(take_commands(), ["batocera-controlcenter"]);
}

#[test]
fn a_background_job_carries_the_fake() {
    reset();
    set_output("batocera-wifi scanlist", &["home"], 0);
    let job = super::runner::carry(|| get_wifi_networks(true));
    let found = std::thread::spawn(job).join().unwrap();
    assert_eq!(found, ["home"]);
    assert_eq!(take_commands(), ["batocera-wifi scanlist"]);
}
