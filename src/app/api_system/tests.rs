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

#[test]
fn suspend_asks_pm_is_supported() {
    reset();
    assert!(!is_scripting_supported(ScriptId::Suspend));
    assert!(take_commands().is_empty());
    super::runner::fake::set_executables(&["pm-is-supported"]);
    // pm-suspend is in /usr/sbin
    assert!(!is_scripting_supported(ScriptId::Suspend));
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
    let _lock = test_lock::lock();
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
