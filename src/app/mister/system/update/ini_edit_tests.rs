//! Tests of `ini_edit.rs`, on the fixtures of
//! `tests/fixtures/mister-system/update/downloader_ini`.

use super::*;
use crate::app::mister::system::update::catalog::{Catalog, OWN};

const BASE: &str = "/media/fat";

fn fixture(name: &str) -> Vec<u8> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/mister-system/update/downloader_ini");
    std::fs::read(dir.join(name)).unwrap()
}

fn crlf(text: &[u8]) -> Vec<u8> {
    String::from_utf8(text.to_vec())
        .unwrap()
        .replace('\n', "\r\n")
        .into_bytes()
}

/// A card with `downloader.ini` holding `text` (none when `None`).
fn card(text: Option<&[u8]>) -> (tempfile::TempDir, PathBuf) {
    let t = tempfile::tempdir().unwrap();
    let ini = t.path().join("downloader.ini");
    if let Some(text) = text {
        std::fs::write(&ini, text).unwrap();
    }
    (t, ini)
}

fn dbs(ini: &Path) -> Vec<(String, String)> {
    db_set(&config::read(ini, BASE).unwrap())
}

fn ids(ini: &Path) -> Vec<String> {
    dbs(ini).into_iter().map(|(i, _)| i).collect()
}

const ARCADE_OFFSET: &str =
    "https://raw.githubusercontent.com/Toryalai1/Arcade_Offset/db/arcadeoffsetdb.json.zip";

#[test]
fn adds_at_the_end_keeping_the_rest() {
    let (_t, ini) = card(Some(&fixture("downloader.ini")));
    add_database(&ini, BASE, "arcade_offset_folder", ARCADE_OFFSET).unwrap();
    assert_eq!(std::fs::read(&ini).unwrap(), fixture("added.ini"));
    assert_eq!(
        ids(&ini),
        [
            "arcade_offset_folder",
            "distribution_mister",
            "jtcores",
            "llapi_folder"
        ]
    );
    // the [MiSTer] options and the other sections are untouched
    let c = config::read(&ini, BASE).unwrap();
    assert_eq!(c.filter, "arcade");
    assert_eq!(
        c.database("jtcores").unwrap().filter.as_deref(),
        Some("arcade\n[continued] !jtbeta")
    );
}

#[test]
fn adds_with_crlf_and_without_a_final_newline() {
    let text = crlf(&fixture("downloader.ini"));
    let (_t, ini) = card(Some(&text));
    add_database(&ini, BASE, "arcade_offset_folder", ARCADE_OFFSET).unwrap();
    assert_eq!(std::fs::read(&ini).unwrap(), crlf(&fixture("added.ini")));

    // no final newline: one is added before the blank line
    let mut text = fixture("downloader.ini");
    text.pop();
    let (_t, ini) = card(Some(&text));
    add_database(&ini, BASE, "arcade_offset_folder", ARCADE_OFFSET).unwrap();
    assert_eq!(std::fs::read(&ini).unwrap(), fixture("added.ini"));

    // a file ending with a blank line gets no second one
    let (_t, ini) = card(Some(
        b"[MiSTer]\nverbose = true\n\n[jtcores]\ndb_url = https://x/jt.json\n\n",
    ));
    add_database(&ini, BASE, "llapi_folder", "https://x/l.json").unwrap();
    assert_eq!(
        std::fs::read_to_string(&ini).unwrap(),
        "[MiSTer]\nverbose = true\n\n[jtcores]\ndb_url = https://x/jt.json\n\n\
         [llapi_folder]\ndb_url = https://x/l.json\n"
    );
}

#[test]
fn keeps_downloaders_implicit_distribution() {
    // missing file: created with Distribution first
    let (_t, ini) = card(None);
    add_database(&ini, BASE, "jtcores", "https://x/jt.json").unwrap();
    assert_eq!(
        std::fs::read_to_string(&ini).unwrap(),
        format!(
            "[distribution_mister]\ndb_url = {}\n\n[jtcores]\ndb_url = https://x/jt.json\n",
            config::DISTRIBUTION_MISTER_DB_URL
        )
    );
    // only [MiSTer]: Distribution written after it
    let (_t, ini) = card(Some(b"[MiSTer]\r\nverbose = true\r\n"));
    add_database(&ini, BASE, "jtcores", "https://x/jt.json").unwrap();
    assert_eq!(
        std::fs::read_to_string(&ini).unwrap(),
        format!(
            "[MiSTer]\r\nverbose = true\r\n\r\n[distribution_mister]\r\ndb_url = {}\r\n\r\n\
             [jtcores]\r\ndb_url = https://x/jt.json\r\n",
            config::DISTRIBUTION_MISTER_DB_URL
        )
    );
    assert_eq!(ids(&ini), ["distribution_mister", "jtcores"]);
    // [DEFAULT]'s db_url is the one Downloader used: kept
    let (_t, ini) = card(Some(b"[DEFAULT]\ndb_url = https://mirror/db.json.zip\n"));
    add_database(&ini, BASE, "jtcores", "https://x/jt.json").unwrap();
    assert_eq!(
        dbs(&ini),
        [
            (
                "distribution_mister".to_owned(),
                "https://mirror/db.json.zip".to_owned()
            ),
            ("jtcores".to_owned(), "https://x/jt.json".to_owned()),
        ]
    );
}

#[test]
fn removes_a_section_in_the_middle_or_at_the_end() {
    let (_t, ini) = card(Some(&fixture("downloader.ini")));
    // any case, like configparser's ids
    let r = remove_database(&ini, BASE, "JTCORES").unwrap();
    assert_eq!(r, Removed::default());
    assert_eq!(std::fs::read(&ini).unwrap(), fixture("removed_middle.ini"));
    assert_eq!(ids(&ini), ["distribution_mister", "llapi_folder"]);

    let (_t, ini) = card(Some(&fixture("downloader.ini")));
    remove_database(&ini, BASE, "llapi_folder").unwrap();
    assert_eq!(std::fs::read(&ini).unwrap(), fixture("removed_last.ini"));
    assert_eq!(ids(&ini), ["distribution_mister", "jtcores"]);

    let (_t, ini) = card(Some(&crlf(&fixture("downloader.ini"))));
    remove_database(&ini, BASE, "jtcores").unwrap();
    assert_eq!(
        std::fs::read(&ini).unwrap(),
        crlf(&fixture("removed_middle.ini"))
    );

    // without a final newline
    let mut text = fixture("downloader.ini");
    text.pop();
    let (_t, ini) = card(Some(&text));
    remove_database(&ini, BASE, "jtcores").unwrap();
    let mut expected = fixture("removed_middle.ini");
    expected.pop();
    assert_eq!(std::fs::read(&ini).unwrap(), expected);
}

#[test]
fn add_then_remove_gives_the_file_back() {
    let (_t, ini) = card(Some(&fixture("downloader.ini")));
    add_database(&ini, BASE, "arcade_offset_folder", ARCADE_OFFSET).unwrap();
    remove_database(&ini, BASE, "arcade_offset_folder").unwrap();
    // the blank separator stays, as with Downloader's removal
    let mut expected = fixture("downloader.ini");
    expected.push(b'\n');
    assert_eq!(std::fs::read(&ini).unwrap(), expected);
}

#[test]
fn removing_the_last_database_brings_distribution_back() {
    let (_t, ini) = card(Some(
        b"[MiSTer]\nverbose = true\n\n[jtcores]\ndb_url = https://x/jt.json\n",
    ));
    let r = remove_database(&ini, BASE, "jtcores").unwrap();
    assert!(r.distribution_back);
    assert_eq!(
        std::fs::read_to_string(&ini).unwrap(),
        "[MiSTer]\nverbose = true\n\n"
    );
    assert_eq!(ids(&ini), ["distribution_mister"]);
    // Update_All's files left without a section are deleted
    assert!(!ini.with_file_name("downloader_bios_db.ini").exists());
}

fn ua_fixture(name: &str) -> String {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/mister-system/update/update_all_files");
    std::fs::read_to_string(dir.join(name)).unwrap()
}

/// `downloader.ini` and Update_All's artwork file as Update_All writes
/// them (`ini_repository.py`: one blank line between sections).
fn ua_card() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let (t, ini) = card(Some(ua_fixture("downloader.ini").as_bytes()));
    let artwork = t.path().join("downloader_chipster6502_artworkdb.ini");
    std::fs::write(
        &artwork,
        ua_fixture("downloader_chipster6502_artworkdb.ini"),
    )
    .unwrap();
    (t, ini, artwork)
}

const GENESIS_MIX: &str =
    "https://raw.githubusercontent.com/chipster6502/artworkdb-sega/db/genesis_mixrbv2.json.zip";

#[test]
fn update_all_s_artwork_databases_are_edited_in_its_file() {
    let (_t, ini, artwork) = ua_card();
    let main = ua_fixture("downloader.ini");
    // enabled in Update_All: listed, removable here
    let c = config::read(&ini, BASE).unwrap();
    assert_eq!(
        place(&c, "chipster6502/artworkdb-snes"),
        Place::UpdateAll(artwork.clone())
    );
    assert_eq!(place(&c, "chipster6502/artworkdb-genesis"), Place::Absent);

    // added where Update_All writes it, as it writes it
    add_database(&ini, BASE, "chipster6502/artworkdb-genesis", GENESIS_MIX).unwrap();
    assert_eq!(
        std::fs::read_to_string(&artwork).unwrap(),
        ua_fixture("artworkdb_added.ini")
    );
    assert_eq!(std::fs::read_to_string(&ini).unwrap(), main);
    match add_database(&ini, BASE, "chipster6502/artworkdb-genesis", GENESIS_MIX) {
        Err(EditError::AlreadyListed(p)) => assert_eq!(p, artwork),
        r => panic!("{r:?}"),
    }
    // and removed: the file as Update_All would save it then
    let r = remove_database(&ini, BASE, "chipster6502/artworkdb-genesis").unwrap();
    assert_eq!(r, Removed::default());
    assert_eq!(
        std::fs::read_to_string(&artwork).unwrap(),
        ua_fixture("downloader_chipster6502_artworkdb.ini")
    );
    remove_database(&ini, BASE, "chipster6502/artworkdb-gba-screenshots").unwrap();
    assert_eq!(
        std::fs::read_to_string(&artwork).unwrap(),
        ua_fixture("artworkdb_removed_middle.ini")
    );
    remove_database(&ini, BASE, "Chipster6502/ArtworkDB-NES-Titles").unwrap();
    assert_eq!(
        std::fs::read_to_string(&artwork).unwrap(),
        ua_fixture("artworkdb_removed_last.ini")
    );
    // the last one: the file goes, as Update_All deletes it
    remove_database(&ini, BASE, "chipster6502/artworkdb-snes").unwrap();
    assert!(!artwork.exists());
    assert_eq!(std::fs::read_to_string(&ini).unwrap(), main);
    assert_eq!(
        ids(&ini),
        ["distribution_mister", "jtcores", "update_all_mister"]
    );

    // no file yet: created with the section alone
    add_database(&ini, BASE, "chipster6502/artworkdb-genesis", GENESIS_MIX).unwrap();
    assert_eq!(
        std::fs::read_to_string(&artwork).unwrap(),
        format!("[chipster6502/artworkdb-genesis]\ndb_url = {GENESIS_MIX}\n")
    );
}

#[test]
fn an_artwork_section_of_downloader_ini_goes_with_update_all_s() {
    // an earlier MiSTerStation wrote the packs to downloader.ini: that
    // section wins (Downloader reads it first); removing the database
    // removes both, so that Update_All does not keep it
    let (_t, ini, artwork) = ua_card();
    let snes = "[chipster6502/artworkdb-snes]\ndb_url = https://raw.githubusercontent.com/chipster6502/artworkdb-nintendo-consoles/db/snes_box2d.json.zip\n";
    let main = ua_fixture("downloader.ini");
    std::fs::write(&ini, format!("{main}\n{snes}")).unwrap();
    let c = config::read(&ini, BASE).unwrap();
    assert_eq!(place(&c, "chipster6502/artworkdb-snes"), Place::Main);
    let r = remove_database(&ini, BASE, "chipster6502/artworkdb-snes").unwrap();
    assert!(!r.still_in_drop_in && !r.distribution_back);
    assert_eq!(std::fs::read_to_string(&ini).unwrap(), format!("{main}\n"));
    let c = config::read(&ini, BASE).unwrap();
    assert_eq!(place(&c, "chipster6502/artworkdb-snes"), Place::Absent);
    assert_eq!(
        place(&c, "chipster6502/artworkdb-nes-titles"),
        Place::UpdateAll(artwork)
    );

    // a pack another tool's file lists stays that tool's
    let (t, ini, _artwork) = ua_card();
    let other = t.path().join("downloader").join("mine.ini");
    std::fs::create_dir_all(other.parent().unwrap()).unwrap();
    std::fs::write(
        &other,
        format!("[chipster6502/artworkdb-genesis]\ndb_url = {GENESIS_MIX}\n"),
    )
    .unwrap();
    let c = config::read(&ini, BASE).unwrap();
    assert_eq!(
        place(&c, "chipster6502/artworkdb-genesis"),
        Place::DropIn(other.clone())
    );
    match remove_database(&ini, BASE, "chipster6502/artworkdb-genesis") {
        Err(EditError::InDropIn(p)) => assert_eq!(p, other),
        r => panic!("{r:?}"),
    }
}

#[test]
fn update_all_s_files_follow_downloaders_rules() {
    // a CRLF file keeps its line endings; trailing blank lines go
    let (t, ini) = card(Some(b"[distribution_mister]\ndb_url = https://x/d.json\n"));
    let bios = t.path().join("downloader_bios_db.ini");
    std::fs::write(&bios, "[bios_db]\r\ndb_url = https://x/b.json\r\n\r\n\r\n").unwrap();
    add_database(&ini, BASE, "arcade_roms_db", "https://x/a.json").unwrap();
    assert_eq!(
        std::fs::read_to_string(t.path().join("downloader_arcade_roms_db.ini")).unwrap(),
        "[arcade_roms_db]\ndb_url = https://x/a.json\n"
    );
    // a second section in the BIOS file (by hand), then the BIOS removed
    std::fs::write(
        &bios,
        "[bios_db]\r\ndb_url = https://x/b.json\r\n\r\n[mine]\r\ndb_url = https://x/m.json\r\n\r\n\r\n",
    )
    .unwrap();
    remove_database(&ini, BASE, "bios_db").unwrap();
    assert_eq!(
        std::fs::read_to_string(&bios).unwrap(),
        "[mine]\r\ndb_url = https://x/m.json\r\n"
    );
    // a file Downloader refuses is not changed
    std::fs::write(&bios, "[mine]\ndb_url = a\ndb_url = b\n").unwrap();
    assert!(matches!(
        remove_database(&ini, BASE, "arcade_roms_db"),
        Err(EditError::Config(_))
    ));
    assert!(t.path().join("downloader_arcade_roms_db.ini").exists());
    assert_eq!(tidy(b"\n \r\n".to_vec()), None);
}

#[test]
fn repeated_sections_all_go() {
    let text = b"[a]\ndb_url = https://x/a.json\n[a]\ndb_url = https://x/b.json\n\
                 [c]\ndb_url = https://x/c.json\n";
    let (_t, ini) = card(Some(text));
    remove_database(&ini, BASE, "a").unwrap();
    assert_eq!(
        std::fs::read_to_string(&ini).unwrap(),
        "[c]\ndb_url = https://x/c.json\n"
    );
}

#[test]
fn drop_in_databases_are_listed_but_not_removed_here() {
    let (t, ini) = card(Some(b"[MiSTer]\nverbose = true\n"));
    // another tool's file (Update_All's own are edited, see below)
    let drop_in = t.path().join("downloader_tools.ini");
    std::fs::write(&drop_in, "[bios_db]\ndb_url = https://x/bios.json\n").unwrap();
    let c = config::read(&ini, BASE).unwrap();
    assert_eq!(place(&c, "BIOS_DB"), Place::DropIn(drop_in.clone()));
    assert_eq!(place(&c, "jtcores"), Place::Absent);
    match remove_database(&ini, BASE, "bios_db") {
        Err(EditError::InDropIn(p)) => assert_eq!(p, drop_in),
        r => panic!("{r:?}"),
    }
    match add_database(&ini, BASE, "BIOS_DB", "https://x/bios.json") {
        Err(EditError::AlreadyListed(p)) => assert_eq!(p, drop_in),
        r => panic!("{r:?}"),
    }
    assert!(matches!(
        remove_database(&ini, BASE, "jtcores"),
        Err(EditError::NotListed(_))
    ));
    assert_eq!(
        std::fs::read_to_string(&ini).unwrap(),
        "[MiSTer]\nverbose = true\n"
    );
    std::fs::remove_file(&ini).unwrap();
    assert!(matches!(
        remove_database(&ini, BASE, "jtcores"),
        Err(EditError::NotListed(_))
    ));
    assert!(!ini.exists());

    // listed in both: removed from downloader.ini, the drop-in takes over
    std::fs::write(&ini, "[bios_db]\ndb_url = https://x/main.json\n").unwrap();
    let r = remove_database(&ini, BASE, "bios_db").unwrap();
    assert!(r.still_in_drop_in && r.distribution_back);
    let c = config::read(&ini, BASE).unwrap();
    assert_eq!(place(&c, "bios_db"), Place::DropIn(drop_in));
}

#[test]
fn refuses_reserved_sections_and_files_downloader_refuses() {
    let (_t, ini) = card(Some(&fixture("downloader.ini")));
    for id in ["MiSTer", "distribution_mister", "DEFAULT"] {
        assert!(matches!(
            remove_database(&ini, BASE, id),
            Err(EditError::Reserved(_))
        ));
        assert!(matches!(
            add_database(&ini, BASE, id, "https://x/y.json"),
            Err(EditError::Reserved(_))
        ));
    }
    assert!(matches!(
        add_database(&ini, BASE, "jtCores", "https://x/y.json"),
        Err(EditError::AlreadyListed(_))
    ));
    assert_eq!(std::fs::read(&ini).unwrap(), fixture("downloader.ini"));

    for bad in [
        &b"[jtcores]\ndb_url = https://x/a.json\ndb_url = https://x/b.json\n"[..],
        b"[jtcores]\nnot a key value\n",
        b"[MiSTer]\nverbose = 1\n[MiSTer]\nverbose = 0\n",
        b"[jtcores]\ndb_url = https://x\n[JTCORES]\ndb_url = https://y\n",
        b"[jtcores]\ndb_url = https://x\n[MiSTer]\nverbose = maybe\n",
    ] {
        let (_t, ini) = card(Some(bad));
        assert!(matches!(
            add_database(&ini, BASE, "llapi_folder", "https://x/l.json"),
            Err(EditError::Config(_))
        ));
        assert!(matches!(
            remove_database(&ini, BASE, "jtcores"),
            Err(EditError::Config(_))
        ));
        assert_eq!(std::fs::read(&ini).unwrap(), bad);
    }

    // a drop-in Downloader refuses: nothing is written either
    let (t, ini) = card(Some(&fixture("downloader.ini")));
    std::fs::write(t.path().join("downloader_x.ini"), "[MiSTer]\nverbose = 1\n").unwrap();
    assert!(matches!(
        remove_database(&ini, BASE, "jtcores"),
        Err(EditError::Config(_))
    ));
    assert_eq!(std::fs::read(&ini).unwrap(), fixture("downloader.ini"));
}

#[test]
fn keeps_bytes_that_are_not_utf8() {
    let text = b"; caf\xe9\n[jtcores]\ndb_url = https://x/jt.json\n\n[b]\n; \xff\n\
                 db_url = https://x/b.json\n";
    let (_t, ini) = card(Some(text));
    remove_database(&ini, BASE, "b").unwrap();
    assert_eq!(
        std::fs::read(&ini).unwrap(),
        b"; caf\xe9\n[jtcores]\ndb_url = https://x/jt.json\n\n"
    );
}

#[test]
fn every_catalog_database_parses_back() {
    let (_t, ini) = card(Some(&fixture("downloader.ini")));
    let builtin = Catalog::builtin();
    let all: Vec<_> = builtin.dbs.iter().chain(OWN).collect();
    for d in &all {
        if config::read(&ini, BASE)
            .unwrap()
            .database(&d.id())
            .is_some()
        {
            continue;
        }
        add_database(&ini, BASE, &d.section, &d.db_url).unwrap();
        let c = config::read(&ini, BASE).unwrap();
        assert_eq!(c.database(&d.id()).unwrap().db_url, d.db_url);
        // the BIOS and arcade ROMs databases go where Update_All keeps them
        let expected = match catalog::update_all_file(&d.section) {
            Some(name) => Place::UpdateAll(ini.with_file_name(name)),
            None => Place::Main,
        };
        assert_eq!(place(&c, &d.section), expected);
    }
    assert_eq!(ids(&ini).len(), all.len() + 1);
    for d in &all {
        remove_database(&ini, BASE, &d.section).unwrap();
    }
    assert_eq!(ids(&ini), ["distribution_mister"]);
}

#[test]
fn custom_databases_are_checked_like_downloader() {
    let ok = |id: &str, url: &str| custom_database(id, url).unwrap();
    assert_eq!(
        ok(" My/DB ", " https://example.org/db.json.zip "),
        (
            "My/DB".to_owned(),
            "https://example.org/db.json.zip".to_owned()
        )
    );
    // a LAN server is the user's choice (Downloader's db_url)
    assert_eq!(
        ok("a", "http://192.168.1.2/a.JSON").1,
        "http://192.168.1.2/a.JSON"
    );
    // a local file: Downloader reads a path, not a file:// URL
    assert_eq!(ok("a", "file:///media/usb0/a.json").1, "/media/usb0/a.json");
    assert_eq!(ok("a", "/media/fat/a.zip").1, "/media/fat/a.zip");
    for (id, url) in [
        ("", "https://x/a.json"),
        ("a b", "https://x/a.json"),
        ("[a]", "https://x/a.json"),
        ("a;b", "https://x/a.json"),
        ("MiSTer", "https://x/a.json"),
        ("distribution_MiSTer", "https://x/a.json"),
        ("DEFAULT", "https://x/a.json"),
        ("a", ""),
        ("a", "https://x/a.txt"),
        ("a", "https://x/a.json?raw=1"),
        ("a", "https:///a.json"),
        ("a", "ftp://x/a.json"),
        ("a", "https://x/a b.json"),
        ("a", "relative/a.json"),
        ("a", "file://relative/a.json"),
        ("a", "/media/fat/a\n.json"),
    ] {
        assert!(custom_database(id, url).is_err(), "{id:?} {url:?}");
    }
}

#[test]
fn a_custom_database_is_added_and_removed() {
    let (_t, ini) = card(Some(&fixture("downloader.ini")));
    let (id, url) = custom_database("my/db", "file:///media/usb0/x/db.json").unwrap();
    add_database(&ini, BASE, &id, &url).unwrap();
    let text = String::from_utf8(std::fs::read(&ini).unwrap()).unwrap();
    assert!(
        text.ends_with("\n[my/db]\ndb_url = /media/usb0/x/db.json\n"),
        "{text}"
    );
    assert_eq!(
        config::read(&ini, BASE)
            .unwrap()
            .database("my/db")
            .unwrap()
            .db_url,
        "/media/usb0/x/db.json"
    );
    // listed: refused a second time, in any case
    assert!(matches!(
        add_database(&ini, BASE, "MY/DB", &url),
        Err(EditError::AlreadyListed(_))
    ));
    remove_database(&ini, BASE, "My/Db").unwrap();
    let mut expected = fixture("downloader.ini");
    expected.push(b'\n');
    assert_eq!(std::fs::read(&ini).unwrap(), expected);
}
