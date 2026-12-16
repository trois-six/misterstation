//! Unit tests of the library index's pieces; the index against the scan
//! on whole libraries is tested with the loader
//! (`system_data::tests::index`).

use super::*;
use crate::app::meta_data::{FolderMetadata, GameMetadata};

#[test]
fn file_names_survive_fat() {
    assert_eq!(file_name("nes"), "nes.idx");
    assert_eq!(file_name("snes_msu-1"), "snes_msu-1.idx");
    // case and anything FAT refuses or a path would read
    assert_eq!(file_name("NES"), "%4E%45%53.idx");
    assert_eq!(file_name("a/b.c"), "a%2Fb%2Ec.idx");
    assert_eq!(file_name("é"), "%C3%A9.idx");
    assert_ne!(file_name("NES"), file_name("nes"));
}

#[test]
fn the_header_is_checked_first() {
    let payload = b"some payload".to_vec();
    let mut file = MAGIC.to_vec();
    file.extend_from_slice(&u32::try_from(payload.len()).unwrap().to_le_bytes());
    file.extend_from_slice(&crc32fast::hash(&payload).to_le_bytes());
    file.extend_from_slice(&payload);
    assert_eq!(super::payload(&file), Some(&payload[..]));

    // truncated anywhere, a byte changed anywhere, a longer file
    for len in 0..file.len() {
        assert_eq!(super::payload(&file[..len]), None, "truncated at {len}");
    }
    for at in 0..file.len() {
        let mut damaged = file.clone();
        damaged[at] ^= 0x10;
        assert_eq!(super::payload(&damaged), None, "byte {at} changed");
    }
    let mut longer = file.clone();
    longer.push(0);
    assert_eq!(super::payload(&longer), None);
}

/// Every part of a `MetaDataList` survives the index: values of their
/// own and defaults kept as values, Batocera's sparse keys, scrape dates,
/// keys nobody declares, the changed flag.
#[test]
fn metadata_round_trip() {
    let mut game = MetaDataList::new(GameMetadata);
    game.set("name", "Name é");
    game.set("desc", "A\nlong text");
    game.set("rating", "0.8");
    game.set("genre", "");
    game.set("favorite", "true");
    game.set("crc32", "ABCD1234");
    game.set_scrape_date("ScreenScraper", 1_000_000);
    game.set("custom-key", "x");
    let mut folder = MetaDataList::new(FolderMetadata);
    folder.set("name", "F");
    folder.set("playcount", "3");
    folder.reset_changed_flag();
    let empty = {
        let mut e = MetaDataList::new(GameMetadata);
        e.reset_changed_flag();
        e
    };
    for list in [game, folder, empty] {
        let mut w = Writer::default();
        list.encode(&mut w);
        let mut r = Reader::new(&w.buf);
        let back = MetaDataList::decode(&mut r).unwrap();
        assert!(r.is_empty());
        assert_eq!(back, list);
        assert_eq!(back.was_changed(), list.was_changed());
        // never a panic on a damaged list
        for len in 0..w.buf.len() {
            let _ = MetaDataList::decode(&mut Reader::new(&w.buf[..len]));
        }
        for at in 0..w.buf.len() {
            for bit in 0..8 {
                let mut damaged = w.buf.clone();
                damaged[at] ^= 1 << bit;
                if let Some(list) = MetaDataList::decode(&mut Reader::new(&damaged)) {
                    // whatever it holds can be read
                    for decl in list.get_mdd() {
                        let _ = list.get(decl.key);
                    }
                    let _ = list.sparse_values().count();
                }
            }
        }
    }
}

#[test]
fn the_stamp_follows_the_home_and_the_level() {
    let home = crate::test_support::TempHome::new();
    let a = program_stamp();
    assert!(a.contains(home.path_str()));
    crate::core::log::set_reporting_level(LogLevel::Debug);
    let b = program_stamp();
    crate::core::log::set_reporting_level(LogLevel::Info);
    assert_ne!(a, b);
    assert_eq!(program_stamp(), a);
    assert!(path_of("nes").starts_with(&folder()));
}

#[test]
fn nothing_runs_while_off_or_paused() {
    let _home = crate::test_support::TempHome::new();
    // off in test builds unless asked
    assert!(!enabled());
    touched("nes");
    assert!(queued().is_empty());
    let _on = TestEnable::new();
    assert!(enabled());
    // a system no loading listed is not queued
    touched("nes");
    assert!(queued().is_empty());
    settings::set_bool("LibraryIndex", false);
    assert!(!enabled());
    settings::set_bool("LibraryIndex", true);
    pause();
    run_queued_now();
    resume();
}
