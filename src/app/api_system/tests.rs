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
