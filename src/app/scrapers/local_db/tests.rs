use std::path::Path;

use super::*;
use crate::core::http_req::file_url_path;
use crate::core::utils::zip::test_zip::{Member, build};

fn write(dir: &Path, name: &str, data: &[u8]) -> String {
    let path = dir.join(name);
    std::fs::write(&path, data).unwrap();
    path.to_str().unwrap().to_owned()
}

#[test]
fn plain_roms_are_hashed_whole() {
    let dir = tempfile::tempdir().unwrap();
    let rom = write(dir.path(), "Game (USA).gb", b"abc");
    let id = rom_identity(&rom, true).unwrap();
    assert_eq!((id.size, id.crc, id.headerless), (3, 0x3524_41C2, None));
    assert_eq!(id.candidates().collect::<Vec<_>>(), [(0x3524_41C2, 3)]);
    // empty, missing, descriptors and discs: not hashed
    let empty = write(dir.path(), "empty.gb", b"");
    assert_eq!(rom_identity(&empty, true), None);
    assert_eq!(rom_identity("/nonexistent/x.gb", true), None);
    for name in ["a.mra", "a.mgl", "a.m3u", "a.chd", "a.iso"] {
        let path = write(dir.path(), name, b"abc");
        assert_eq!(rom_identity(&path, true), None, "{name}");
    }
}

#[test]
fn copier_headers_give_a_headerless_crc_too() {
    let dir = tempfile::tempdir().unwrap();
    let body: Vec<u8> = (0..100_000u32).map(|i| (i % 253) as u8).collect();

    let mut nes = b"NES\x1a".to_vec();
    nes.resize(16, 0);
    nes.extend(&body);
    let path = write(dir.path(), "Game (USA).nes", &nes);
    let id = rom_identity(&path, true).unwrap();
    assert_eq!(id.crc, crc32fast::hash(&nes));
    assert_eq!(id.size, nes.len() as u64);
    assert_eq!(
        id.headerless,
        Some((crc32fast::hash(&body), body.len() as u64))
    );
    assert_eq!(id.candidates().count(), 2);

    // a SNES copier's 512 bytes
    let mut smc = vec![0u8; 512];
    smc.extend(&body[..1024 * 64]);
    let path = write(dir.path(), "Game (USA).smc", &smc);
    let id = rom_identity(&path, true).unwrap();
    assert_eq!(
        id.headerless,
        Some((crc32fast::hash(&body[..1024 * 64]), 65536))
    );
    // the same size without the copier's extension: none
    let path = write(dir.path(), "Game (USA).bin", &smc);
    assert_eq!(rom_identity(&path, true).unwrap().headerless, None);

    // Lynx and Atari 7800 headers
    let mut lnx = b"LYNX".to_vec();
    lnx.resize(64, 0);
    lnx.extend(&body[..1000]);
    let path = write(dir.path(), "a.lnx", &lnx);
    assert_eq!(
        rom_identity(&path, true).unwrap().headerless,
        Some((crc32fast::hash(&body[..1000]), 1000))
    );
    let mut a78 = vec![1u8];
    a78.extend(b"ATARI7800");
    a78.resize(128, 0);
    a78.extend(&body[..1000]);
    let path = write(dir.path(), "a.a78", &a78);
    assert_eq!(
        rom_identity(&path, true).unwrap().headerless,
        Some((crc32fast::hash(&body[..1000]), 1000))
    );
    // a file no longer than its header has none
    let path = write(dir.path(), "short.nes", b"NES\x1a");
    assert_eq!(rom_identity(&path, true).unwrap().headerless, None);
}

#[test]
fn a_zip_of_one_rom_is_that_rom() {
    let dir = tempfile::tempdir().unwrap();
    let zip = build(&[
        Member::file("Game (USA).gb", b"abcdef"),
        Member::stored("readme.txt", b"hi"),
    ]);
    let path = write(dir.path(), "Game (USA).zip", &zip);
    let id = rom_identity(&path, true).unwrap();
    assert_eq!((id.crc, id.size), (crc32fast::hash(b"abcdef"), 6));
    // an arcade set (not from the contents), several files, 7z: not hashed
    assert_eq!(rom_identity(&path, false), None);
    let two = build(&[Member::file("a.gb", b"a"), Member::file("b.gb", b"b")]);
    let path = write(dir.path(), "two.zip", &two);
    assert_eq!(rom_identity(&path, true), None);
    let path = write(dir.path(), "a.7z", b"7z");
    assert_eq!(rom_identity(&path, true), None);
}

#[test]
fn names() {
    assert_eq!(exact_name("Q*Bert's Qubes (USA)"), "qbertsqubesusa");
    assert_eq!(bare_title("F-18 Hornet (NTSC) [!] (1988)"), "F-18 Hornet");
    assert_eq!(
        bare_title("Shock Troopers (set 1) (shocktro)"),
        "Shock Troopers"
    );
    assert_eq!(bare_title("((unbalanced"), "");
    assert_eq!(bare_title("A  B ) C"), "A B C");
}

#[test]
fn file_urls_name_the_whole_path() {
    let path = "/media/fat/docs/NES/Artwork/50% Off #1? (USA).jpg";
    let url = file_url(path);
    assert_eq!(
        url,
        "file:///media/fat/docs/NES/Artwork/50%25 Off %231%3F (USA).jpg"
    );
    assert!(is_file_url(&url));
    assert!(!is_file_url("https://x/a.jpg"));
    assert_eq!(file_url_path(&url).as_deref(), Some(path));
    // the media downloads take the extension from the URL's path
    assert_eq!(super::super::scraper::url_extension(&url), ".jpg");
}

#[test]
fn release_dates() {
    let year = release_date(1991, 0, 0).unwrap();
    assert!(year.starts_with("19910101T"), "{year}");
    let day = release_date(1996, 3, 21).unwrap();
    assert!(day.starts_with("19960321T"), "{day}");
    assert!(release_date(1996, 13, 40).unwrap().starts_with("19960101T"));
    assert_eq!(release_date(0, 1, 1), None);
}

#[test]
fn the_cache_keeps_one_database_and_its_failures() {
    let cache: DbCache<String> = DbCache::new();
    let mut loads = 0;
    let a = cache.get_or_load("a", || {
        loads += 1;
        Ok("A".to_owned())
    });
    assert_eq!(a.unwrap().as_str(), "A");
    let again = cache.get_or_load("a", || {
        loads += 1;
        Ok("A2".to_owned())
    });
    assert_eq!(again.unwrap().as_str(), "A");
    assert_eq!(loads, 1);
    // another key replaces it; a failure is kept for its key
    let b = cache.get_or_load("b", || Err("offline".to_owned()));
    assert_eq!(b.unwrap_err(), "offline");
    let b = cache.get_or_load("b", || Ok("B".to_owned()));
    assert_eq!(b.unwrap_err(), "offline");
    assert!(cache.is_loaded());
    cache.clear();
    assert!(!cache.is_loaded());
    let b = cache.get_or_load("b", || Ok("B".to_owned()));
    assert_eq!(b.unwrap().as_str(), "B");
}

#[test]
fn a_search_gives_its_results_or_its_error() {
    use crate::app::scrapers::scraper::test_util::finish;

    let _lock = crate::core::test_lock::lock();
    let mut handle = ScraperSearchHandle::new();
    queue_search(&handle, "test-search", || {
        let mut result = EngineResult::new("Local");
        result.result.mdl.set("name", "Found");
        Ok(vec![result])
    });
    assert_eq!(finish(&mut handle), AsyncHandleStatus::Done);
    let results = handle.get_results();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].mdl.get("name"), "Found");
    assert_eq!(results[0].scraper, "Local");
    drop(results);

    let mut handle = ScraperSearchHandle::new();
    queue_search(&handle, "test-search", || Err("NOT INSTALLED".to_owned()));
    assert_eq!(finish(&mut handle), AsyncHandleStatus::Error);
    assert_eq!(handle.get_status_string(), "NOT INSTALLED");

    // a worker waits on it
    let mut handle = ScraperSearchHandle::new();
    queue_search(&handle, "test-search", || {
        std::thread::sleep(Duration::from_millis(30));
        Ok(Vec::new())
    });
    assert_eq!(handle.wait(), AsyncHandleStatus::Done);
}
