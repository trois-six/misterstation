//! The Linux image update's archive reader (`update::linux::SevenZip`, the
//! `sevenz-rust2` reader that unpacks `linux_release_*.7z` before the image
//! and the bootloader are written to the SD card) on a committed stand-in
//! release: `tests/fixtures/mister/linux_release.7z`, packed like the real
//! ones (BCJ2 + LZMA2 / LZMA) by `linux_release_gen.py`. Runs in every
//! build with the `mister-linux-update` feature (the DE10-Nano's: under
//! qemu-arm by `scripts/test-arm.sh`, on the host by `just verify`); the
//! test with a real release stays opt-in (`MISTER_LINUX_RELEASE`).
#![cfg(feature = "mister-linux-update")]

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use misterstation::app::mister::system::update::linux::{Extractor, SevenZip};

const PREFIX: &str = "files/linux/";

/// `linux_release_gen.py`'s members under `files/linux/`: (path below the
/// prefix, seed, length).
const LINUX_MEMBERS: [(&str, u32, usize); 4] = [
    ("linux.img", 1, 6144),
    ("zImage_dtb", 2, 2048),
    ("uboot.img", 3, 1024),
    ("gamecontrollerdb/gamecontrollerdb.txt", 4, 512),
];

/// `linux_release_gen.py`'s `content`.
fn content(seed: u32, length: usize) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9E37_79B9);
    if x == 0 {
        x = 1;
    }
    (0..length)
        .map(|i| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            if i % 16 == 0 { 0xE8 } else { x as u8 }
        })
        .collect()
}

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mister/linux_release.7z")
}

#[test]
fn unpacked_size_counts_the_prefix_only() {
    let total: usize = LINUX_MEMBERS.iter().map(|m| m.2).sum();
    assert_eq!(
        SevenZip.unpacked_size(&fixture(), PREFIX).unwrap(),
        total as u64
    );
    // files/MiSTer (1 KiB) is outside files/linux/
    assert_eq!(
        SevenZip.unpacked_size(&fixture(), "files/").unwrap(),
        total as u64 + 1024
    );
}

#[test]
fn extracts_the_linux_files_byte_for_byte() {
    let dest = tempfile::tempdir().unwrap();
    SevenZip
        .extract(&fixture(), PREFIX, dest.path(), &AtomicBool::new(false))
        .unwrap();
    for (name, seed, length) in LINUX_MEMBERS {
        let data = std::fs::read(dest.path().join(name)).unwrap();
        assert!(data == content(seed, length), "{name}");
    }
    // directory members are created, the rest of the release is not written
    assert!(dest.path().join("empty").is_dir());
    let mut top: Vec<_> = std::fs::read_dir(dest.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    top.sort();
    assert_eq!(
        top,
        [
            "empty",
            "gamecontrollerdb",
            "linux.img",
            "uboot.img",
            "zImage_dtb"
        ]
    );
}

#[test]
fn cancelling_stops_the_extraction() {
    let dest = tempfile::tempdir().unwrap();
    let err = SevenZip
        .extract(&fixture(), PREFIX, dest.path(), &AtomicBool::new(true))
        .unwrap_err();
    assert!(err.to_string().contains("cancelled"), "{err}");
}

#[test]
fn a_corrupted_archive_is_refused() {
    let mut bytes = std::fs::read(fixture()).unwrap();
    // a byte in the packed streams (the header is at the end): either the
    // decoder or the members' CRC-32 must catch it
    bytes[200] ^= 0x55;
    let dir = tempfile::tempdir().unwrap();
    let bad = dir.path().join("bad.7z");
    std::fs::write(&bad, &bytes).unwrap();
    let dest = dir.path().join("out");
    assert!(
        SevenZip
            .extract(&bad, PREFIX, &dest, &AtomicBool::new(false))
            .is_err()
    );
}

#[test]
fn a_missing_archive_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    assert!(
        SevenZip
            .unpacked_size(&dir.path().join("none.7z"), PREFIX)
            .is_err()
    );
}
