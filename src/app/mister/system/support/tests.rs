use std::io::Cursor;

use super::super::services::tests::Fixture;
use super::*;
use crate::core::utils::zip::{Archive, Options};

#[test]
fn settings_values_are_hidden_by_their_name() {
    let mut secrets = Vec::new();
    let text = "<?xml version=\"1.0\"?>\n\
        <string name=\"ScreenScraperPass\" value=\"hunter22\" />\n\
        <string name=\"ThemeSet\" value=\"carbon\" />\n\
        <bool name=\"UseServerThing\" value=\"true\" />\n\
        <string name=\"global.retroachievements.token\" value=\"\" />\n";
    let out = hide_values(text, &mut secrets);
    assert_eq!(out, text.replace("hunter22", REDACTED));
    assert_eq!(secrets, ["hunter22"]);

    let out = hide_values(
        "a=1\r\nwifi_password = \"abc def\"\r\nplain\r\n",
        &mut secrets,
    );
    assert_eq!(
        out,
        format!("a=1\r\nwifi_password = {REDACTED}\r\nplain\r\n")
    );
    assert_eq!(secrets[1], "abc def");
}

#[test]
fn credentials_files_give_their_secrets_only() {
    let mut secrets = Vec::new();
    values_of(
        r#"{"server":"http://nas","token":"t0k3n","token_expires_at":"","scopes":"roms.read"}"#,
        &mut secrets,
    );
    assert_eq!(secrets, ["http://nas", "t0k3n", ""]);
    secrets.clear();
    values_of(
        "ctrl_interface=/run/wpa\nnetwork={\n\tssid=\"My Home\"\n\tpsk=\"key key key\"\n\tkey_mgmt=WPA-PSK\n}\n",
        &mut secrets,
    );
    assert_eq!(secrets, ["My Home", "key key key"]);
}

#[test]
fn known_secrets_logins_and_macs_are_scrubbed_everywhere() {
    let s = Scrubber::new(vec![
        "abcd".into(),
        "abcdef".into(),
        "no".into(),
        "1234".into(),
    ]);
    assert_eq!(
        s.scrub("abcdef abcd no 1234 é 02:03:04:05:06:0A."),
        format!("{REDACTED} {REDACTED} no 1234 é xx:xx:xx:xx:xx:xx.")
    );
    assert_eq!(
        s.scrub("url = https://me:pw@host/x?token=zz&a=1 end http"),
        format!("url = https://{REDACTED}@host/x?token={REDACTED}&a=1 end http")
    );
    assert_eq!(s.scrub("12:34:56 time"), "12:34:56 time");
}

#[test]
fn the_archive_holds_the_report_and_no_secret() {
    let f = Fixture::new();
    let card = &f.roots.media_fat;
    let es = f.dir.path().join("es");
    let write = |path: PathBuf, text: &str| {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        es.join("es_settings.cfg"),
        "<string name=\"ScreenScraperPass\" value=\"hunter22\" />\n",
    );
    write(es.join("es_log.txt"), "tried hunter22 on MyWifi, t0k3n\n");
    write(es.join("romm/credentials.json"), r#"{"token":"t0k3n"}"#);
    write(es.join("music-sources/plex.cfg"), "token=plextoken\n");
    write(card.join("MiSTer.ini"), "[MiSTer]\nvideo_mode=8\n");
    write(card.join("MiSTer_example.ini"), "x");
    write(card.join("_Console/NES_20260101.rbf"), "x");
    write(
        card.join("Scripts/cifs_mount.ini"),
        "PASSWORD=\"sharepw\"\n",
    );
    write(card.join(wpa::CONFIG), "ssid=\"MyWifi\"\n");
    f.exec.stdout.lock().unwrap().push((
        "dmesg".into(),
        b"plextoken sharepw 02:03:04:05:06:07 boot".to_vec(),
    ));

    let path = create(&f.host(), &es).unwrap();
    assert_eq!(path, card.join(FILE_NAME));
    let mut a = Archive::open(Cursor::new(std::fs::read(&path).unwrap()), Options::PYTHON).unwrap();
    let mut text = |name: &str| {
        let i = a.find(name).unwrap_or_else(|| panic!("no {name}"));
        String::from_utf8(a.read_to_vec(i, 1 << 20).unwrap()).unwrap()
    };
    assert!(text("settings/es_settings.cfg").contains(REDACTED));
    assert_eq!(
        text("logs/es_log.txt"),
        format!("tried {REDACTED} on {REDACTED}, {REDACTED}\n")
    );
    assert_eq!(
        text("logs/kernel.txt"),
        format!("{REDACTED} {REDACTED} xx:xx:xx:xx:xx:xx boot")
    );
    assert!(text("settings/MiSTer.ini").contains("video_mode=8"));
    let report = text("report.txt");
    assert!(report.contains("Linux 260912"), "{report}");
    assert!(report.contains("_Console/NES_20260101.rbf"), "{report}");
    assert!(a.find("settings/MiSTer_example.ini").is_none());
}

#[test]
fn only_the_end_of_a_long_log_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("log");
    let mut data = vec![b'a'; MAX_FILE as usize];
    data.extend_from_slice(b"end");
    std::fs::write(&path, data).unwrap();
    let tail = read_tail(&path).unwrap();
    assert_eq!(tail.len() as u64, MAX_FILE);
    assert!(tail.ends_with("aend"));
    assert_eq!(read_tail(dir.path()), None);
}
