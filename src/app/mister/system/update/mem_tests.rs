//! The memory a check for updates takes (feature `perf-stats`: the
//! counting allocator's per-thread peak).
//!
//! The automatic check for updates runs [`run_check`] once a day on its
//! own; on a MiSTer with Distribution installed it parses Downloader's
//! store, the largest document the board reads (2026-12: 4.9 MB of JSON,
//! 20 k files with their archive summaries'). Parsed into full trees with
//! a copy of every name in their hash indexes, plus the inflated text,
//! the check peaked at 46.6 MB of heap on x86-64 (VmHWM +45 to 50 MB on
//! the DE10-Nano, measured 2026-12-03); 6.4 MB since the store is
//! loaded with its files' hashes alone, compactly, without its text
//! (`docs/porting/mister-system-update.md`, "Memory").

use std::fmt::Write as _;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use super::check::DbState;
use super::fetch::tests::MemFetcher;
use super::importer::NoProgress;
use super::{Setup, run_check};
use crate::app::mister::system::Roots;
use crate::core::perf_stats;
use crate::core::utils::zip::test_zip::entries;

const DB_URL: &str = "http://fixture.mister.test/db.json.zip";

/// A card with Downloader's store as an installed Distribution leaves
/// it: `files` files of the database (the first `changed` with another
/// hash than the database's) and `summary_files` files of its archive
/// summaries, zipped like Downloader's `downloader.json.zip`.
fn card(t: &Path, files: usize, changed: usize, summary_files: usize) -> Setup {
    let roots = Roots::under(t);
    let cfg = roots.media_fat.join("Scripts/.config/downloader");
    std::fs::create_dir_all(&cfg).unwrap();
    std::fs::create_dir_all(roots.root.join("tmp")).unwrap();
    std::fs::write(
        roots.media_fat.join("downloader.ini"),
        format!("[distribution_mister]\ndb_url = {DB_URL}\n"),
    )
    .unwrap();
    let mut s = String::from(r#"{"dbs": {"distribution_mister": {"zips": {"#);
    for z in 0..20 {
        if z > 0 {
            s.push_str(", ");
        }
        let _ = write!(
            s,
            r#""cheats_folder_{z}": {{"base_files_url": "https://example.org/{z:040x}/", "description": "Unpacking cheats {z}", "extract": "all", "format": "zip", "path": "pext", "raw_files_size": 1000000, "summary_file": {{"hash": "{z:032x}", "size": 80000, "url": "https://example.org/{z}_summary.json.zip"}}, "target_folder": "Cheats/{z}/"}}"#
        );
    }
    s.push_str(r#"}, "folders": {"#);
    for f in 0..400 {
        if f > 0 {
            s.push_str(", ");
        }
        let _ = write!(s, r#""games/Folder{f}": {{"tags": [1, {f}]}}"#);
    }
    s.push_str(r#"}, "files": {"#);
    for i in 0..files {
        if i > 0 {
            s.push_str(", ");
        }
        let hash = if i < changed { i + 1 } else { i };
        let _ = write!(
            s,
            r#""_Console/Core_{i}_20261201.rbf": {{"hash": "{hash:032x}", "size": {}, "tags": [3, {}, 7]}}"#,
            i * 1000,
            i % 50
        );
    }
    for i in 0..summary_files {
        let _ = write!(
            s,
            r#", "Cheats/System{}/Some Game Title ({i}) (USA, Europe) [{i:08X}].zip": {{"arc_at": "System{}/Some Game Title ({i}) (USA, Europe) [{i:08X}].zip", "arc_id": "cheats_folder_{}", "hash": "{i:032x}", "size": {}, "tags": [29, 290, {}]}}"#,
            i % 20,
            i % 20,
            i % 20,
            500 + i % 1000,
            290 + i % 20
        );
    }
    s.push_str(
        r#"}, "base_path": "/media/fat"}}, "db_fingerprints": {"distribution_mister": {"hash": "old", "size": 1, "timestamp": 1, "filter": ""}}, "migration_version": 13, "internal": true}"#,
    );
    std::fs::write(
        cfg.join("downloader.json.zip"),
        entries(&[("downloader.json", s.as_bytes(), true)]),
    )
    .unwrap();
    let mut setup = Setup::for_roots(roots);
    setup.skip_free_space_checks = true;
    setup
}

/// Distribution's `db.json.zip`: `files` files, 400 folders.
fn database(files: usize) -> Vec<u8> {
    let mut s = String::from(
        r#"{"db_id": "distribution_mister", "timestamp": 1796314114, "v": 1, "base_files_url": "https://example.org/", "linux": {"hash": "0123456789abcdef0123456789abcdef", "size": 130000000, "url": "https://example.org/release_20261203.7z", "version": "261203"}, "folders": {"#,
    );
    for f in 0..400 {
        if f > 0 {
            s.push_str(", ");
        }
        let _ = write!(s, r#""games/Folder{f}": {{"tags": [1, {f}]}}"#);
    }
    s.push_str(r#"}, "files": {"#);
    for i in 0..files {
        if i > 0 {
            s.push_str(", ");
        }
        let _ = write!(
            s,
            r#""_Console/Core_{i}_20261201.rbf": {{"hash": "{i:032x}", "size": {}, "tags": [3, {}, 7]}}"#,
            i * 1000,
            i % 50
        );
    }
    s.push_str("}}");
    entries(&[("db.json", s.as_bytes(), true)])
}

/// The check of a store as large as a real one (2026-12: 1,916 database
/// files, 18,716 from archive summaries; here 2,000 and 20,000) stays
/// within its measured peak plus a margin, so the memory cannot grow
/// back unnoticed.
#[test]
fn check_peak_heap_is_bounded() {
    let t = tempfile::tempdir().unwrap();
    let setup = card(t.path(), 2_000, 25, 20_000);
    let fetcher = MemFetcher::default();
    fetcher.add(DB_URL, &database(2_000));
    let cancel = AtomicBool::new(false);
    perf_stats::thread_heap_reset();
    let report = run_check(&setup, Some(&fetcher), &NoProgress, &cancel).unwrap();
    let (peak, _) = perf_stats::thread_heap_peak();
    assert_eq!(
        report.dbs,
        [(
            "distribution_mister".to_owned(),
            DbState::UpdateAvailable { changed_files: 25 }
        )]
    );
    assert_eq!(
        report.linux,
        Some(("unknown".to_owned(), "261203".to_owned()))
    );
    eprintln!("check peak heap: {} KiB", peak / 1024);
    let bound: isize = if cfg!(target_pointer_width = "64") {
        PEAK_BOUND_64
    } else {
        PEAK_BOUND_32
    };
    assert!(
        peak <= bound,
        "the check took {} KiB of heap at its peak (bound {} KiB)",
        peak / 1024,
        bound / 1024
    );
}

/// [`check_peak_heap_is_bounded`]'s bound on 64-bit targets.
const PEAK_BOUND_64: isize = 8 << 20;
/// The same on 32-bit targets (armv7).
const PEAK_BOUND_32: isize = 6 << 20;

/// Measurement on real data (not a check): `UPDMEM_DATA` holds `db.json.zip`
/// (Distribution's) and `downloader.json.zip` (an installed store), e.g.
/// `UPDMEM_DATA=... cargo test --lib --features perf-stats
/// measure_real_check -- --ignored --nocapture`.
#[test]
#[ignore = "measurement on real data (UPDMEM_DATA)"]
fn measure_real_check() {
    let data = std::env::var("UPDMEM_DATA").expect("UPDMEM_DATA");
    let data = Path::new(&data);
    let t = tempfile::tempdir().unwrap();
    let roots = Roots::under(t.path());
    let cfg = roots.media_fat.join("Scripts/.config/downloader");
    std::fs::create_dir_all(&cfg).unwrap();
    std::fs::create_dir_all(roots.root.join("tmp")).unwrap();
    std::fs::copy(
        data.join("downloader.json.zip"),
        cfg.join("downloader.json.zip"),
    )
    .unwrap();
    std::fs::write(
        roots.media_fat.join("downloader.ini"),
        format!("[distribution_mister]\ndb_url = {DB_URL}\n"),
    )
    .unwrap();
    let fetcher = MemFetcher::default();
    fetcher.add(DB_URL, &std::fs::read(data.join("db.json.zip")).unwrap());
    let mut setup = Setup::for_roots(roots);
    setup.skip_free_space_checks = true;
    let cancel = AtomicBool::new(false);
    perf_stats::thread_heap_reset();
    let report = run_check(&setup, Some(&fetcher), &NoProgress, &cancel).unwrap();
    let (peak, live) = perf_stats::thread_heap_peak();
    eprintln!("report {report:?}");
    eprintln!("check: peak {} KiB, live {} KiB", peak / 1024, live / 1024);
    // what an update's whole store takes
    let paths = super::store::StorePaths {
        system: setup.roots.media_fat.clone(),
        stem: "downloader".into(),
    };
    perf_stats::thread_heap_reset();
    let store = super::store::LocalStore::load(&paths, "/media/fat", &[], &[]).unwrap();
    let (peak, live) = perf_stats::thread_heap_peak();
    drop(store);
    eprintln!(
        "whole store: peak {} KiB, kept {} KiB",
        peak / 1024,
        live / 1024
    );
    perf_stats::thread_heap_reset();
    let store = super::store::LocalStore::load_hashes(&paths, "/media/fat", &[], &[]).unwrap();
    let (peak, live) = perf_stats::thread_heap_peak();
    drop(store);
    eprintln!(
        "hashes store: peak {} KiB, kept {} KiB",
        peak / 1024,
        live / 1024
    );
}
