use std::io::Write;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use super::*;
use crate::app::system_data::{SystemData, SystemEnvironmentData};

const ABC_MD5: &str = "900150983cd24fb0d6963f7d28e17f72";
const ABC_CRC: &str = "352441C2";

pub(super) fn write(dir: &Path, name: &str, data: &[u8]) -> String {
    let path = dir.join(name);
    std::fs::write(&path, data).unwrap();
    path.to_str().unwrap().to_owned()
}

/// A zip archive of `entries` (name, content, deflated?), with the CRC of
/// the first entry replaced by `bad_crc` if given.
pub(super) fn zip_bytes(entries: &[(&str, &[u8], bool)], bad_crc: Option<u32>) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (i, (name, data, deflate)) in entries.iter().enumerate() {
        let crc = match (i, bad_crc) {
            (0, Some(bad)) => bad,
            _ => crc32fast::hash(data),
        };
        let stored: Vec<u8> = if *deflate {
            let mut e =
                flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
            e.write_all(data).unwrap();
            e.finish().unwrap()
        } else {
            data.to_vec()
        };
        let method: u16 = if *deflate { 8 } else { 0 };
        let offset = out.len() as u32;
        // local header
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(stored.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&stored);
        // central directory header
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&method.to_le_bytes());
        central.extend_from_slice(&[0; 4]);
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&(stored.len() as u32).to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(name.len() as u16).to_le_bytes());
        central.extend_from_slice(&[0; 12]);
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let cd_offset = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    // a comment, which the end record search skips
    out.extend_from_slice(&5u16.to_le_bytes());
    out.extend_from_slice(b"hello");
    out
}

#[test]
fn files() {
    let dir = tempfile::tempdir().unwrap();
    let abc = write(dir.path(), "abc.nes", b"abc");
    let empty = write(dir.path(), "empty.nes", b"");
    assert_eq!(get_file_md5(&abc), ABC_MD5);
    assert_eq!(get_file_crc32(&abc), ABC_CRC);
    assert_eq!(get_file_md5(&empty), "d41d8cd98f00b204e9800998ecf8427e");
    assert_eq!(get_file_crc32(&empty), "00000000");
    assert_eq!(get_file_md5("/nonexistent/x.nes"), "");
    assert_eq!(get_file_crc32("/nonexistent/x.nes"), "");
    // larger than the buffer
    let big: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
    let big_path = write(dir.path(), "big.bin", &big);
    assert_eq!(get_file_md5(&big_path), format!("{:x}", md5::compute(&big)));
    assert_eq!(get_file_crc32(&big_path), crc_hex(crc32fast::hash(&big)));
    // not an archive: the file itself
    assert_eq!(get_md5(&abc, true), ABC_MD5);
    assert_eq!(get_crc32(&abc, true), ABC_CRC);
}

#[test]
fn stream_limit() {
    let data = vec![7u8; 3 * BUFFER_SIZE + 5];
    let mut seen = 0;
    let total = stream(&data[..], (BUFFER_SIZE + 3) as u64, |c| seen += c.len()).unwrap();
    assert_eq!((total, seen), ((BUFFER_SIZE + 3) as u64, BUFFER_SIZE + 3));
    let total = stream(&data[..], u64::MAX, |_| {}).unwrap();
    assert_eq!(total, data.len() as u64);
}

#[test]
fn zip_archives() {
    let dir = tempfile::tempdir().unwrap();
    let rom: Vec<u8> = (0..100_000u32).map(|i| (i * 7 % 256) as u8).collect();
    let rom_md5 = format!("{:x}", md5::compute(&rom));
    let rom_crc = crc_hex(crc32fast::hash(&rom));

    // one ROM, a readme and a folder: the ROM's hashes
    let single = write(
        dir.path(),
        "single.ZIP",
        &zip_bytes(
            &[
                ("readme.txt", b"hello", false),
                ("dir/", b"", false),
                ("dir/game.nes", &rom, true),
            ],
            None,
        ),
    );
    assert_eq!(get_md5(&single, true), rom_md5);
    assert_eq!(get_crc32(&single, true), rom_crc);
    // not extracted: the archive's hashes
    let archive = std::fs::read(&single).unwrap();
    assert_eq!(
        get_md5(&single, false),
        format!("{:x}", md5::compute(&archive))
    );
    assert_eq!(
        get_crc32(&single, false),
        crc_hex(crc32fast::hash(&archive))
    );

    // stored entry
    let stored = write(
        dir.path(),
        "stored.zip",
        &zip_bytes(&[("abc.nes", b"abc", false)], None),
    );
    assert_eq!(get_md5(&stored, true), ABC_MD5);
    assert_eq!(get_crc32(&stored, true), ABC_CRC);

    // several ROMs, or only text: the archive
    for (name, entries) in [
        (
            "two.zip",
            vec![("a.nes", &b"a"[..], false), ("b.nes", b"b", false)],
        ),
        ("text.zip", vec![("a.txt", &b"a"[..], false)]),
        (
            "upper.zip",
            vec![("a.TXT", &b"a"[..], false), ("b.txt", b"b", false)],
        ),
    ] {
        let bytes = zip_bytes(&entries, None);
        let path = write(dir.path(), name, &bytes);
        let expected = if name == "upper.zip" {
            // `.TXT` is not `.txt` (case-sensitive): it is the ROM
            format!("{:x}", md5::compute(b"a"))
        } else {
            format!("{:x}", md5::compute(&bytes))
        };
        assert_eq!(get_md5(&path, true), expected, "{name}");
    }

    // a bad CRC: no MD5 (miniz's check), the header's CRC
    let bad = write(
        dir.path(),
        "bad.zip",
        &zip_bytes(&[("abc.nes", b"abc", true)], Some(0x1234_5678)),
    );
    assert_eq!(get_md5(&bad, true), "");
    assert_eq!(get_crc32(&bad, true), "12345678");

    // not a zip: the file
    let fake = write(dir.path(), "fake.zip", b"abc");
    assert_eq!(get_md5(&fake, true), ABC_MD5);
    assert_eq!(get_crc32(&fake, true), ABC_CRC);

    let mut zip = zip::Zip::open(&single).unwrap();
    let names: Vec<_> = zip.entries().unwrap().into_iter().map(|e| e.name).collect();
    assert_eq!(names, [&b"readme.txt"[..], b"dir/", b"dir/game.nes"]);
}

#[test]
fn zip64_extra_field() {
    let mut entry = zip::Entry {
        name: b"a".to_vec(),
        flags: 0,
        method: 0,
        crc: 0,
        compressed_size: 0xFFFF_FFFF,
        size: 0xFFFF_FFFF,
        local_offset: 12,
    };
    let mut extra = Vec::new();
    // an unrelated field first
    extra.extend_from_slice(&0x5455u16.to_le_bytes());
    extra.extend_from_slice(&1u16.to_le_bytes());
    extra.push(0);
    extra.extend_from_slice(&1u16.to_le_bytes());
    extra.extend_from_slice(&16u16.to_le_bytes());
    extra.extend_from_slice(&5_000_000_000u64.to_le_bytes());
    extra.extend_from_slice(&4_000_000_000u64.to_le_bytes());
    zip::read_zip64_extra(&mut entry, &extra);
    assert_eq!(entry.size, 5_000_000_000);
    assert_eq!(entry.compressed_size, 4_000_000_000);
    assert_eq!(entry.local_offset, 12);
}

#[test]
fn seven_zip() {
    let listing = "\n7-Zip (r) 23.01\n\nListing archive: /roms/game.7z\n\n--\nPath = /roms/game.7z\nType = 7z\n\n----------\nPath = game.nes\nSize = 3\nCRC = 352441C2\n";
    assert_eq!(
        seven_zip_listing_crc(listing, "game.7z"),
        Some("352441C2".to_owned())
    );
    assert_eq!(seven_zip_listing_crc("nothing here", "game.7z"), None);
    // the plain listing format: 8 characters, then a space at index 9
    assert_eq!(
        seven_zip_listing_crc("ABCD1234  x game.7z", "game.7z"),
        Some("ABCD1234".to_owned())
    );

    // not a 7z archive: 7zr fails (or is missing), the file is hashed
    let dir = tempfile::tempdir().unwrap();
    let fake = write(dir.path(), "fake.7z", b"abc");
    assert_eq!(get_md5(&fake, true), ABC_MD5);
    assert_eq!(get_crc32(&fake, true), ABC_CRC);
}

#[test]
fn seven_zip_archive_when_available() {
    // a real archive, when 7z is installed on the development machine
    let dir = tempfile::tempdir().unwrap();
    let rom = write(dir.path(), "game.nes", b"abc");
    let archive = dir.path().join("game.7z");
    let Ok(status) = Command::new("7z")
        .args(["a", "-bd", archive.to_str().unwrap(), &rom])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
    else {
        return;
    };
    if !status.success() || Command::new(SEVEN_ZIP_COMMAND).arg("i").output().is_err() {
        return;
    }
    let archive = archive.to_str().unwrap();
    assert_eq!(get_md5(archive, true), ABC_MD5);
    assert_eq!(get_crc32(archive, true), ABC_CRC);
}

#[test]
fn screen_scraper_query() {
    let dir = tempfile::tempdir().unwrap();
    let abc = write(dir.path(), "abc.nes", b"abc");
    let params = |path: &str, md5: &str, crc: &str| RomQueryParams {
        path: path.to_owned(),
        cached_md5: md5.to_owned(),
        cached_crc: crc.to_owned(),
        from_zip_contents: true,
        has_content_files: false,
    };
    let none = |_: &str| -> Option<String> { panic!("not a playlist") };

    // small ROM: hashed again even with a cached MD5
    let q = screen_scraper_rom_query(&params(&abc, "cached", "deadbeef"), none);
    assert_eq!(
        q.query,
        format!("&md5={}&crc=DEADBEEF&romtaille=3", ABC_MD5.to_uppercase())
    );
    assert_eq!(q.computed_md5.as_deref(), Some(ABC_MD5));

    // over 1 MiB with a cached MD5: the cached one
    let big = write(dir.path(), "big.iso", &vec![1u8; 1024 * 1024 + 1]);
    let q = screen_scraper_rom_query(&params(&big, "abcd", ""), none);
    assert_eq!(q.query, "&md5=ABCD&romtaille=1048577");
    assert_eq!(q.computed_md5, None);
    // over 1 MiB without one: hashed
    let q = screen_scraper_rom_query(&params(&big, "", ""), none);
    assert!(q.query.starts_with("&md5="));
    assert!(q.computed_md5.is_some());

    // missing or empty: size only
    let q = screen_scraper_rom_query(&params("/nonexistent/x.nes", "", "ab"), none);
    assert_eq!(q.query, "&romtaille=0");
    let empty = write(dir.path(), "empty.nes", b"");
    assert_eq!(
        screen_scraper_rom_query(&params(&empty, "", ""), none).query,
        "&romtaille=0"
    );

    // a playlist: its first disc
    let m3u = write(dir.path(), "game.M3U", b"disc1.chd\n");
    let disc = write(dir.path(), "disc1.chd", b"abc");
    let mut p = params(&m3u, "", "");
    p.has_content_files = true;
    let q = screen_scraper_rom_query(&p, |path| {
        assert_eq!(path, m3u);
        Some(disc.clone())
    });
    assert_eq!(
        q.query,
        format!("&md5={}&romtaille=3", ABC_MD5.to_uppercase())
    );
    // not a content-file playlist for the system: the playlist itself
    p.has_content_files = false;
    let q = screen_scraper_rom_query(&p, none);
    assert!(q.query.ends_with("&romtaille=10"));
}

#[test]
fn archives_of_arcade_systems_are_not_extracted() {
    let system = |platforms: Vec<PlatformId>| {
        SystemData::new(
            "test",
            "Test",
            Rc::new(SystemEnvironmentData {
                start_path: "/nonexistent".into(),
                search_extensions: vec![".zip".into()],
                launch_command: "true".into(),
                platform_ids: platforms,
                ..Default::default()
            }),
            "test",
            false,
        )
    };
    let _lock = crate::core::test_lock::lock();
    assert!(should_extract_hashes_from_archives(&system(vec![
        PlatformId::NintendoEntertainmentSystem
    ])));
    assert!(should_extract_hashes_from_archives(&system(vec![])));
    for platform in [
        PlatformId::Arcade,
        PlatformId::Neogeo,
        PlatformId::Daphne,
        PlatformId::SegaDreamcast,
    ] {
        assert!(!should_extract_hashes_from_archives(&system(vec![
            platform
        ])));
    }
}

/// Runs the UI thread's posted functions until the run ends.
fn wait_for_run_end() {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(mut posted) = window::take_posted() {
            window::process_posted_functions(&mut posted);
        }
        let ui_done = UI_RUNS.with(|r| r.borrow().is_empty());
        if !is_running() && ui_done {
            return;
        }
        assert!(Instant::now() < deadline, "the run did not end");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn background_run() {
    let _lock = crate::core::test_lock::lock();
    let dir = tempfile::tempdir().unwrap();
    crate::core::utils::file_system_util::set_home_path(dir.path().to_str().unwrap());
    let roms = dir.path().join("roms");
    std::fs::create_dir_all(&roms).unwrap();
    write(&roms, "abc.nes", b"abc");
    write(&roms, "hashed.nes", b"hashed");
    write(
        &roms,
        "zipped.zip",
        &zip_bytes(&[("abc.nes", b"abc", true)], None),
    );
    let system = SystemData::new(
        "nes",
        "Nintendo Entertainment System",
        Rc::new(SystemEnvironmentData {
            start_path: roms.to_str().unwrap().to_owned(),
            search_extensions: vec![".nes".into(), ".zip".into()],
            launch_command: "true".into(),
            ..Default::default()
        }),
        "nes",
        false,
    );
    let games: Vec<FileDataRef> = system.get_root_folder().get_children().clone();
    assert_eq!(games.len(), 3);
    let by_name = |name: &str| {
        games
            .iter()
            .find(|g| g.get_path().ends_with(name))
            .unwrap()
            .clone()
    };
    by_name("hashed.nes")
        .metadata
        .borrow_mut()
        .set("crc32", "CACHED");

    // no game needs hashing: nothing starts
    start(
        HasherRun {
            title: "SEARCHING NETPLAY GAMES".into(),
            games: vec![by_name("hashed.nes")],
            specs: vec![CRC32],
            force: false,
            completed_message: None,
            on_game_hashed: None,
        },
        true,
    );
    assert!(!is_running());

    let hashed = Rc::new(RefCell::new(Vec::new()));
    let seen = hashed.clone();
    // paused, so the run cannot end before the checks below
    pause();
    start(
        HasherRun {
            title: "SEARCHING NETPLAY GAMES".into(),
            games: games.clone(),
            specs: vec![CRC32, MD5],
            force: false,
            completed_message: Some("INDEXING COMPLETED".into()),
            on_game_hashed: Some(Box::new(move |g: &FileDataRef| {
                seen.borrow_mut()
                    .push(file_system_util::get_file_name(g.get_path()));
            })),
        },
        true,
    );
    assert!(is_running());
    // a second run while one is going: nothing (silent)
    start(
        HasherRun {
            title: String::new(),
            games: games.clone(),
            specs: vec![MD5],
            force: true,
            completed_message: None,
            on_game_hashed: None,
        },
        true,
    );
    resume();
    wait_for_run_end();

    let md = |name: &str, key: &str| by_name(name).metadata.borrow().get(key).to_owned();
    assert_eq!(md("abc.nes", "crc32"), ABC_CRC);
    assert_eq!(md("abc.nes", "md5"), ABC_MD5.to_uppercase());
    // the ROM inside the zip
    assert_eq!(md("zipped.zip", "crc32"), ABC_CRC);
    assert_eq!(md("zipped.zip", "md5"), ABC_MD5.to_uppercase());
    // a cached hash is kept, the missing one computed
    assert_eq!(md("hashed.nes", "crc32"), "CACHED");
    assert_eq!(
        md("hashed.nes", "md5"),
        format!("{:x}", md5::compute(b"hashed")).to_uppercase()
    );
    let mut seen = hashed.borrow().clone();
    seen.sort();
    assert_eq!(seen, ["abc.nes", "hashed.nes", "zipped.zip"]);

    // forced: hashed again
    start(
        HasherRun {
            title: String::new(),
            games: vec![by_name("hashed.nes")],
            specs: vec![CRC32],
            force: true,
            completed_message: None,
            on_game_hashed: None,
        },
        true,
    );
    wait_for_run_end();
    assert_eq!(
        md("hashed.nes", "crc32"),
        crc_hex(crc32fast::hash(b"hashed"))
    );
}

#[test]
fn stop_and_pause() {
    let _lock = crate::core::test_lock::lock();
    // nothing running: no effect
    stop();
    pause();
    resume();
    assert!(!is_running());
    assert!(check_close_if_running());
}
