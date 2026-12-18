//! The databases here are synthesized (`libretro_rdb::build`); no file of
//! libretro-database is copied.

use std::path::Path;

use super::*;
use crate::app::scrapers::libretro_rdb::build::{V, rdb};
use crate::app::scrapers::scraper::test_util::{Home, finish, home};
use crate::app::scrapers::scraper::{ScraperQuery, ScraperSearchResult};
use crate::app::scrapers::scraper_engine::test_server::{Reply, Server};
use crate::core::async_handle::{AsyncHandle, AsyncHandleStatus};

const SNES: &str = "Nintendo - Super Nintendo Entertainment System";
const DB_PATH: &str = "/libretro/libretro-database/master/rdb/Nintendo%20-%20Super%20Nintendo%20Entertainment%20System.rdb";

/// A SNES database: two dumps of one game (different CRCs), a game known
/// by its CRC, its metadata in a hash-only record.
fn database(rom: &[u8]) -> Vec<u8> {
    let crc = crc32fast::hash(rom).to_be_bytes();
    rdb(&[
        &[
            ("name", V::S("Super Mario World (USA)")),
            ("description", V::S("Super Mario World (USA)")),
            ("publisher", V::S("Nintendo")),
            ("developer", V::S("Nintendo EAD")),
            ("releaseyear", V::U(1991)),
            ("releasemonth", V::U(8)),
            ("users", V::U(2)),
            ("crc", V::B(&[0xb1, 0x9e, 0xd4, 0x89])),
        ],
        &[
            ("genre", V::S("Platform")),
            ("crc", V::B(&[0xb1, 0x9e, 0xd4, 0x89])),
        ],
        &[
            ("name", V::S("Star Fox (USA)")),
            ("crc", V::B(&[1, 2, 3, 4])),
        ],
        &[
            ("name", V::S("Star Fox (USA) (Rev 2)")),
            ("crc", V::B(&crc)),
            ("size", V::U(rom.len() as u64)),
        ],
        &[
            ("name", V::S("Q*Bert's Qubes (USA)")),
            ("crc", V::B(&[5, 6, 7, 8])),
        ],
    ])
}

struct Env {
    _home: Home,
    dir: tempfile::TempDir,
}

fn env() -> Env {
    let home = home();
    settings::set_string(MIRROR_SETTING, "");
    settings::set_string("ScrapperImageSrc", "ss");
    settings::set_string("ScrapperThumbSrc", "box-2D");
    settings::set_bool("ScrapeTitleShot", true);
    release_cache();
    Env {
        _home: home,
        dir: tempfile::tempdir().unwrap(),
    }
}

fn query(dir: &Path, file: &str, data: &[u8]) -> ScraperQuery {
    let path = dir.join(file);
    std::fs::write(&path, data).unwrap();
    ScraperQuery {
        platform_ids: vec![PlatformId::SuperNintendo],
        media_root: dir.to_str().unwrap().to_owned(),
        path: path.to_str().unwrap().to_owned(),
        unattended: true,
        ..ScraperQuery::default()
    }
}

fn run(query: &ScraperQuery) -> Result<Vec<ScraperSearchResult>, String> {
    let mut handle = SCRAPER.search(query);
    match finish(handle.as_mut()) {
        AsyncHandleStatus::Done => Ok(handle.get_results().clone()),
        _ => Err(handle.get_status_string()),
    }
}

fn names(results: &[ScraperSearchResult]) -> Vec<String> {
    results
        .iter()
        .map(|r| r.mdl.get("name").to_owned())
        .collect()
}

#[test]
fn the_database_is_downloaded_once_then_read_from_the_card() {
    let e = env();
    let server = Server::start(vec![(DB_PATH, vec![Reply::ok(&database(b"rom"))])]);
    let q = query(e.dir.path(), "Super Mario World (USA).sfc", b"x");
    let r = run(&q).unwrap();
    assert_eq!(names(&r), ["Super Mario World"]);
    let m = &r[0].mdl;
    // the description repeating the name is left out
    assert_eq!(m.get("desc"), "");
    assert_eq!(m.get("publisher"), "Nintendo");
    assert_eq!(m.get("developer"), "Nintendo EAD");
    assert!(m.get("releasedate").starts_with("19910801"));
    assert_eq!(m.get("players"), "2");
    // from the hash-only record of its CRC
    assert_eq!(m.get("genre"), "Platform");
    assert_eq!(r[0].scraper, NAME);
    let base = format!("{}/{}", server.base, HttpReq::url_encode(SNES));
    assert_eq!(
        r[0].image_url,
        format!("{base}/Named_Snaps/Super%20Mario%20World%20%28USA%29.png")
    );
    assert_eq!(
        r[0].media_url("thumbnail").unwrap().0,
        format!("{base}/Named_Boxarts/Super%20Mario%20World%20%28USA%29.png")
    );
    assert!(
        r[0].media_url("titleshot")
            .unwrap()
            .0
            .contains("/Named_Titles/")
    );
    assert!(Path::new(&format!("{}/{SNES}.rdb", cache_dir())).exists());

    // the next system's search reads the saved copy
    release_cache();
    let r = run(&query(e.dir.path(), "Q-Bert's Qubes (USA).sfc", b"x")).unwrap();
    assert_eq!(names(&r), ["Q*Bert's Qubes"]);
    assert!(
        r[0].image_url
            .ends_with("/Named_Snaps/Q_Bert%27s%20Qubes%20%28USA%29.png")
    );
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn names_then_crcs() {
    let e = env();
    let _server = Server::start(vec![(
        DB_PATH,
        vec![Reply::ok(&database(b"star fox rev 2"))],
    )]);
    // a short name is never taken unattended
    let r = run(&query(e.dir.path(), "Star Fox.sfc", b"zzz")).unwrap();
    assert!(r.is_empty());
    // a renamed file: its CRC and size
    let r = run(&query(e.dir.path(), "my rom.sfc", b"star fox rev 2")).unwrap();
    assert_eq!(names(&r), ["Star Fox"]);
    assert!(
        r[0].image_url
            .contains("Star%20Fox%20%28USA%29%20%28Rev%202%29")
    );
    // a size that does not match is not that dump
    let r = run(&query(e.dir.path(), "my rom.sfc", b"other")).unwrap();
    assert!(r.is_empty());

    // a manual search lists the near names, a typed name finds them
    let mut q = query(e.dir.path(), "Star Fox.sfc", b"zzz");
    q.unattended = false;
    let r = run(&q).unwrap();
    assert_eq!(names(&r), ["Star Fox", "Star Fox"]);
    q.name_override = "mario".to_owned();
    assert_eq!(names(&run(&q).unwrap()), ["Super Mario World"]);
    q.name_override = "Star Fox (USA)".to_owned();
    assert_eq!(names(&run(&q).unwrap()), ["Star Fox"]);
}

#[test]
fn offline_the_search_fails_at_once_with_the_reason() {
    let e = env();
    // nothing listens there
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    settings::set_string(MIRROR_SETTING, &format!("http://127.0.0.1:{port}"));
    let q = query(e.dir.path(), "Super Mario World (USA).sfc", b"x");
    let error = run(&q).unwrap_err();
    assert!(
        error.starts_with(&format!(
            "THE LIBRETRO DATABASE {} COULD NOT BE DOWNLOADED",
            SNES.to_uppercase()
        )),
        "{error}"
    );
    // kept for the run: the next game fails without another attempt
    assert_eq!(run(&q).unwrap_err(), error);
    // nothing saved
    assert!(!Path::new(&format!("{}/{SNES}.rdb", cache_dir())).exists());

    // an answer that is not a database is not kept either
    release_cache();
    settings::set_string(MIRROR_SETTING, "");
    let _server = Server::start(vec![(DB_PATH, vec![Reply::ok(b"<html>maintenance")])]);
    let error = run(&q).unwrap_err();
    assert!(error.contains("not a libretro database"), "{error}");
    assert!(!Path::new(&format!("{}/{SNES}.rdb.new", cache_dir())).exists());
}

#[test]
fn a_local_mirror_needs_no_network() {
    let e = env();
    let mirror = e.dir.path().join("mirror");
    std::fs::create_dir_all(mirror.join("rdb")).unwrap();
    std::fs::write(mirror.join(format!("rdb/{SNES}.rdb")), database(b"x")).unwrap();
    // libretro-thumbnails' repositories: `_` for the spaces
    std::fs::create_dir_all(mirror.join(SNES.replace(' ', "_")).join("Named_Snaps")).unwrap();
    settings::set_string(MIRROR_SETTING, &format!("file://{}/", mirror.display()));
    let q = query(e.dir.path(), "Super Mario World (USA).sfc", b"x");
    let r = run(&q).unwrap();
    assert_eq!(names(&r), ["Super Mario World"]);
    assert_eq!(
        r[0].image_url,
        file_url(&format!(
            "{}/{}/Named_Snaps/Super Mario World (USA).png",
            mirror.display(),
            SNES.replace(' ', "_")
        ))
    );
    // a database the mirror does not have
    release_cache();
    let mut q = q.clone();
    q.platform_ids = vec![PlatformId::GameBoy];
    let error = run(&q).unwrap_err();
    assert!(error.contains("IS NOT IN THE MIRROR"), "{error}");
    // nothing to update from a folder
    assert_eq!(update_databases(&|_, _| {}), Ok(0));
}

#[test]
fn update_the_databases_downloads_the_saved_ones_again() {
    let e = env();
    let server = Server::start(vec![(DB_PATH, vec![Reply::ok(&database(b"x"))])]);
    run(&query(e.dir.path(), "Super Mario World (USA).sfc", b"x")).unwrap();
    let seen = std::cell::RefCell::new(Vec::new());
    assert_eq!(
        update_databases(&|done, total| seen.borrow_mut().push((done, total))),
        Ok(1)
    );
    assert_eq!(*seen.borrow(), [(0, 1)]);
    assert_eq!(server.requests().len(), 2);
    drop(server);

    // offline: the error, the saved copy kept
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    settings::set_string(MIRROR_SETTING, &format!("http://127.0.0.1:{port}/"));
    assert!(update_databases(&|_, _| {}).is_err());
    assert!(Path::new(&format!("{}/{SNES}.rdb", cache_dir())).exists());
}

#[test]
fn platforms_and_names() {
    assert_eq!(platform_database(PlatformId::Arcade), None);
    assert_eq!(platform_database(PlatformId::Neogeo), None);
    assert_eq!(
        platform_database(PlatformId::SegaMegaDrive),
        Some("Sega - Mega Drive - Genesis")
    );
    assert!(knows_platform(PlatformId::GameBoy));
    assert_eq!(
        thumbnail_name("A&B: C/D*?<>|\"`\\"),
        format!("A_B_ C_D{}", "_".repeat(8))
    );
    assert_eq!(thumbnail_kind("sstitle"), Some("Named_Titles"));
    assert_eq!(thumbnail_kind("mixrbv2"), Some("Named_Boxarts"));
    assert_eq!(thumbnail_kind("fanart"), None);

    let _lock = crate::core::test_lock::lock();
    settings::set_string(MIRROR_SETTING, "https://mirror.example/lr");
    assert_eq!(
        source(),
        Source::Remote {
            databases: "https://mirror.example/lr/rdb/".to_owned(),
            thumbnails: "https://mirror.example/lr/".to_owned(),
            cache: cache_dir(),
        }
    );
    settings::set_string(MIRROR_SETTING, "/media/usb0/libretro/");
    assert_eq!(source(), Source::Folder("/media/usb0/libretro".to_owned()));
    settings::set_string(MIRROR_SETTING, "");
}
