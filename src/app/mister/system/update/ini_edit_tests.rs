//! Tests of `ini_edit.rs`, on the fixtures of
//! `tests/fixtures/mister-system/update/downloader_ini`.

use super::*;
use crate::app::mister::system::update::catalog::CATALOG;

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
    let drop_in = t.path().join("downloader_bios_db.ini");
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
    for d in CATALOG {
        if config::read(&ini, BASE)
            .unwrap()
            .database(&d.id())
            .is_some()
        {
            continue;
        }
        add_database(&ini, BASE, d.section, d.db_url).unwrap();
        let c = config::read(&ini, BASE).unwrap();
        assert_eq!(c.database(&d.id()).unwrap().db_url, d.db_url);
        assert_eq!(place(&c, d.section), Place::Main);
    }
    assert_eq!(ids(&ini).len(), CATALOG.len() + 1);
    for d in CATALOG {
        remove_database(&ini, BASE, d.section).unwrap();
    }
    assert_eq!(ids(&ini), ["distribution_mister"]);
}
