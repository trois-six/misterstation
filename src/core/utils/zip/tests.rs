//! Tests of the shared zip reader (ported from the hasher's, the content
//! installer's and the MiSTer updater's readers, plus the cases where
//! their behaviors were merged).

use std::io::Cursor;

use super::test_zip::{Member, build, entries};
use super::*;

fn open(bytes: Vec<u8>, options: Options) -> io::Result<Archive<Cursor<Vec<u8>>>> {
    Archive::open(Cursor::new(bytes), options)
}

fn write_archive(dir: &tempfile::TempDir, bytes: &[u8]) -> String {
    let path = dir.path().join("a.zip");
    std::fs::write(&path, bytes).unwrap();
    path.to_str().unwrap().to_owned()
}

/// `bytes` (from [`build`]) with ZIP64 end records: the classic end
/// record's values all saturated.
fn as_zip64(bytes: &[u8]) -> Vec<u8> {
    let comment_len = 40;
    let eocd = bytes.len() - EOCD_LEN - comment_len;
    let count = u64::from(u16_at(bytes, eocd + 10));
    let cd_size = u64::from(u32_at(bytes, eocd + 12));
    let cd_offset = u64::from(u32_at(bytes, eocd + 16));
    let mut out = bytes[..eocd].to_vec();
    let record_at = out.len() as u64;
    out.extend_from_slice(&ZIP64_EOCD_SIGNATURE.to_le_bytes());
    out.extend_from_slice(&44u64.to_le_bytes());
    out.extend_from_slice(&45u16.to_le_bytes());
    out.extend_from_slice(&45u16.to_le_bytes());
    out.extend_from_slice(&[0; 8]);
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&ZIP64_LOCATOR_SIGNATURE.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&record_at.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&EOCD_SIGNATURE.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&[0xFF; 4]);
    out.extend_from_slice(&[0xFF; 8]);
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

#[test]
fn reads_stored_and_deflated_members() {
    let big = vec![b'x'; 200_000];
    let z = entries(&[
        ("a.txt", b"hello", false),
        ("dir/b.bin", &big, true),
        ("dir/", b"", false),
    ]);
    let mut a = open(z, Options::PYTHON).unwrap();
    let names: Vec<&str> = a.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["a.txt", "dir/b.bin", "dir/"]);
    assert!(a.entries[2].is_dir());
    assert!(!a.entries[1].is_dir());
    let mut s = String::new();
    a.open_entry(0).unwrap().read_to_string(&mut s).unwrap();
    assert_eq!(s, "hello");
    let mut v = Vec::new();
    a.open_entry(1).unwrap().read_to_end(&mut v).unwrap();
    assert_eq!(v, big);
    assert_eq!(a.find("dir/b.bin"), Some(1));
    assert_eq!(a.find("nope"), None);
    assert!(a.open_entry(3).is_err());
}

#[test]
fn detects_corruption() {
    let mut z = entries(&[("a.txt", b"hello world", false)]);
    // flip a byte of the stored data
    let pos = z.windows(5).position(|w| w == b"hello").unwrap();
    z[pos] = b'j';
    let mut a = open(z, Options::PYTHON).unwrap();
    let mut v = Vec::new();
    assert!(a.open_entry(0).unwrap().read_to_end(&mut v).is_err());

    assert!(open(b"not a zip".to_vec(), Options::PYTHON).is_err());
    // shorter than a signature: an error, not a panic
    assert!(open(b"PK".to_vec(), Options::MINIZ).is_err());
    assert!(open(Vec::new(), Options::MINIZ).is_err());
}

#[test]
fn a_recorded_crc_must_match_even_for_empty_members() {
    let z = build(&[Member::stored("empty", b"").crc(0x1234_5678)]);
    let mut a = open(z, Options::MINIZ).unwrap();
    let mut v = Vec::new();
    assert!(a.open_entry(0).unwrap().read_to_end(&mut v).is_err());

    let z = build(&[Member::stored("empty", b"")]);
    let mut a = open(z, Options::MINIZ).unwrap();
    assert_eq!(a.read_to_vec(0, 0).unwrap(), b"");
}

#[test]
fn members_longer_or_shorter_than_their_size_are_errors() {
    // a stored member whose data goes on past its recorded size
    let z = entries(&[("a", b"abcdef", false)]);
    let mut a = open(z.clone(), Options::MINIZ).unwrap();
    a.entries[0].size = 3;
    a.entries[0].crc = crc32fast::hash(b"abc");
    assert!(a.read_to_vec(0, u64::MAX).is_err());

    // a deflated member yielding more than its size
    let mut a = open(entries(&[("a", b"abcdef", true)]), Options::MINIZ).unwrap();
    a.entries[0].size = 3;
    a.entries[0].crc = crc32fast::hash(b"abc");
    assert!(a.read_to_vec(0, u64::MAX).is_err());

    // shorter: the stored data ends before the size
    let mut a = open(z.clone(), Options::MINIZ).unwrap();
    a.entries[0].size = 10;
    assert!(a.read_to_vec(0, u64::MAX).is_err());

    // the unchecked reader yields what is there, whatever the size and CRC
    let mut entry = a.entries[0].clone();
    entry.size = 3;
    entry.crc = 0;
    let mut v = Vec::new();
    entry
        .raw_reader(Cursor::new(z))
        .unwrap()
        .read_to_end(&mut v)
        .unwrap();
    assert_eq!(v, b"abcdef");
}

#[test]
fn read_to_vec_refuses_members_over_the_limit() {
    let mut a = open(entries(&[("a", b"abcdef", true)]), Options::MINIZ).unwrap();
    assert!(a.read_to_vec(0, 5).is_err());
    assert_eq!(a.read_to_vec(0, 6).unwrap(), b"abcdef");
}

#[test]
fn zip64_archives() {
    let z = as_zip64(&entries(&[
        ("a", b"first", false),
        ("b/c", b"second", true),
    ]));
    let mut a = open(z, Options::INSTALLER).unwrap();
    assert_eq!(a.entries.len(), 2);
    assert_eq!(a.read_to_vec(1, u64::MAX).unwrap(), b"second");
    assert_eq!(a.read_to_vec(0, u64::MAX).unwrap(), b"first");
}

#[test]
fn total_sizes_past_u64_saturate() {
    let z = as_zip64(&entries(&[("a", b"first", false), ("b", b"second", false)]));
    let mut a = open(z, Options::INSTALLER).unwrap();
    assert_eq!(a.total_size(), 11);
    // ZIP64 sizes whose sum wraps to 1: a free space check would pass
    a.entries[0].size = u64::MAX;
    a.entries[1].size = 2;
    assert_eq!(a.total_size(), u64::MAX);
}

#[test]
fn zip64_extra_field() {
    let mut entry = Entry {
        name: "a".to_owned(),
        flags: 0,
        method: 0,
        crc: 0,
        compressed_size: 0xFFFF_FFFF,
        size: 0xFFFF_FFFF,
        local_offset: 12,
        symlink: false,
        name_is_utf8: true,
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
    read_zip64_extra(&mut entry, &extra);
    assert_eq!(entry.size, 5_000_000_000);
    assert_eq!(entry.compressed_size, 4_000_000_000);
    assert_eq!(entry.local_offset, 12);
}

#[test]
fn encrypted_members_are_listed_or_refused() {
    let mut z = entries(&[("secret", b"data", false)]);
    // general purpose flag bit 0, in the central directory
    let cd = z.len() - EOCD_LEN - 40 - (CENTRAL_LEN + "secret".len());
    z[cd + 8] |= 1;
    let mut a = open(z.clone(), Options::MINIZ).unwrap();
    assert!(a.entries[0].is_encrypted());
    assert!(a.open_entry(0).is_err());
    assert!(open(z.clone(), Options::INSTALLER).is_err());
    assert!(open(z, Options::PYTHON).is_err());
}

#[test]
fn names_are_utf8_or_cp437() {
    let mut z = entries(&[("caf\u{e9}", b"x", false)]);
    // drop the UTF-8 flag of the central directory entry
    let cd = z.len() - EOCD_LEN - 40 - (CENTRAL_LEN + "caf\u{e9}".len());
    z[cd + 9] &= !0x08;
    assert_eq!(
        open(z.clone(), Options::MINIZ).unwrap().entries[0].name,
        "caf\u{e9}"
    );
    // Python's zipfile: the two UTF-8 bytes as CP437
    assert_eq!(
        open(z, Options::PYTHON).unwrap().entries[0].name,
        "caf\u{251c}\u{2310}"
    );
    // the UTF-8 flag is honored
    let z = entries(&[("caf\u{e9}", b"x", false)]);
    assert_eq!(
        open(z, Options::PYTHON).unwrap().entries[0].name,
        "caf\u{e9}"
    );
}

#[test]
fn extracts_stored_and_deflated_members_below_the_destination() {
    let dir = tempfile::tempdir().unwrap();
    let big = vec![b'x'; 200_000];
    let zip = write_archive(
        &dir,
        &build(&[
            Member::stored("repo-master/", b""),
            Member::file("repo-master/theme.xml", b"<theme/>"),
            Member::stored("repo-master/art/big.bin", &big),
            Member::file("../../escape.txt", b"no"),
            Member::file("/abs/x.txt", b"abs"),
            Member::file("win\\..\\..\\back.txt", b"back"),
        ]),
    );
    let mut a = Archive::open(File::open(&zip).unwrap(), Options::INSTALLER).unwrap();
    assert_eq!(a.entries.len(), 6);
    assert_eq!(a.total_size(), 8 + 200_000 + 2 + 3 + 4);
    let dest = dir.path().join("out");
    let dest = dest.to_str().unwrap();
    let mut calls = Vec::new();
    let written = a.extract_all(dest, &mut |w, t| calls.push((w, t))).unwrap();
    assert_eq!(written, a.total_size());
    assert_eq!(calls.last(), Some(&(written, written)));
    assert_eq!(
        std::fs::read(format!("{dest}/repo-master/theme.xml")).unwrap(),
        b"<theme/>"
    );
    assert_eq!(
        std::fs::read(format!("{dest}/repo-master/art/big.bin")).unwrap(),
        big
    );
    // kept inside the destination
    assert_eq!(std::fs::read(format!("{dest}/escape.txt")).unwrap(), b"no");
    assert_eq!(std::fs::read(format!("{dest}/abs/x.txt")).unwrap(), b"abs");
    assert_eq!(
        std::fs::read(format!("{dest}/win/back.txt")).unwrap(),
        b"back"
    );
    assert!(!dir.path().join("escape.txt").exists());
    assert!(!dir.path().join("back.txt").exists());
}

#[test]
fn symbolic_links_are_skipped() {
    let dir = tempfile::tempdir().unwrap();
    let zip = write_archive(
        &dir,
        &build(&[
            Member::stored("t/link", b"/etc/passwd").mode(0o120_777),
            Member::file("t/file", b"ok").mode(0o100_644),
        ]),
    );
    let mut a = Archive::open(File::open(&zip).unwrap(), Options::INSTALLER).unwrap();
    assert!(a.entries[0].symlink);
    assert!(!a.entries[1].symlink);
    let dest = dir.path().join("out");
    a.extract_all(dest.to_str().unwrap(), &mut |_, _| {})
        .unwrap();
    assert!(!dest.join("t/link").exists());
    assert_eq!(std::fs::read(dest.join("t/file")).unwrap(), b"ok");
}

#[test]
fn a_corrupt_member_fails_the_extraction_and_leaves_no_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut bytes = build(&[Member::stored("f", b"hello")]);
    let at = 30 + 1; // the stored data, after the local header and name
    bytes[at] = b'X';
    let zip = write_archive(&dir, &bytes);
    let mut a = Archive::open(File::open(&zip).unwrap(), Options::INSTALLER).unwrap();
    let out = dir.path().join("out");
    assert!(
        a.extract_all(out.to_str().unwrap(), &mut |_, _| {})
            .is_err()
    );
    assert!(!out.join("f").exists());
}

#[test]
fn extract_to_streams_and_cancels() {
    let dir = tempfile::tempdir().unwrap();
    let data = vec![7u8; 100_000];
    let mut a = open(entries(&[("m", &data, true)]), Options::PYTHON).unwrap();
    let path = dir.path().join("sub/m");
    let mut buf = [0u8; 4096];
    a.extract_to(0, &path, &mut buf, Some(&AtomicBool::new(false)), true)
        .unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), data);

    let cancelled = dir.path().join("cancelled");
    let e = a
        .extract_to(0, &cancelled, &mut buf, Some(&AtomicBool::new(true)), true)
        .unwrap_err();
    assert_eq!(e.kind(), io::ErrorKind::Interrupted);
    assert!(!cancelled.exists());
    assert_eq!(dir_names(dir.path()), ["sub"]);
}

fn dir_names(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn extract_to_replaces_a_link_at_the_destination_without_following_it() {
    let dir = tempfile::tempdir().unwrap();
    let victim = dir.path().join("zImage_dtb");
    std::fs::write(&victim, b"kernel").unwrap();
    let dest = dir.path().join("game.nes");
    std::os::unix::fs::symlink(&victim, &dest).unwrap();
    let mut a = open(entries(&[("m", b"rom", true)]), Options::PYTHON).unwrap();
    let mut buf = [0u8; 16];
    a.extract_to(0, &dest, &mut buf, None, false).unwrap();
    assert_eq!(std::fs::read(&victim).unwrap(), b"kernel");
    assert!(!std::fs::symlink_metadata(&dest).unwrap().is_symlink());
    assert_eq!(std::fs::read(&dest).unwrap(), b"rom");
    // a dangling link too (`O_CREAT` alone would create its target)
    let dangling = dir.path().join("dangling");
    let missing = dir.path().join("created-through-the-link");
    std::os::unix::fs::symlink(&missing, &dangling).unwrap();
    a.extract_to(0, &dangling, &mut buf, None, false).unwrap();
    assert!(!missing.exists());
    assert_eq!(std::fs::read(&dangling).unwrap(), b"rom");
    assert_eq!(
        dir_names(dir.path()),
        ["dangling", "game.nes", "zImage_dtb"]
    );
}

#[test]
fn extract_to_keeps_the_replaced_file_until_the_member_is_complete() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("f");
    std::fs::write(&dest, b"old").unwrap();
    let mut a = open(entries(&[("m", b"new", true)]), Options::PYTHON).unwrap();
    let mut buf = [0u8; 16];
    // cancelled: the old content stays, no partial file is left
    let e = a
        .extract_to(0, &dest, &mut buf, Some(&AtomicBool::new(true)), false)
        .unwrap_err();
    assert_eq!(e.kind(), io::ErrorKind::Interrupted);
    assert_eq!(std::fs::read(&dest).unwrap(), b"old");
    // a bad CRC-32: the same
    let mut bytes = build(&[Member::stored("m", b"new")]);
    bytes[30 + 1] = b'X';
    let mut bad = open(bytes, Options::PYTHON).unwrap();
    assert!(bad.extract_to(0, &dest, &mut buf, None, false).is_err());
    assert_eq!(std::fs::read(&dest).unwrap(), b"old");
    assert_eq!(dir_names(dir.path()), ["f"]);
    // complete: replaced
    a.extract_to(0, &dest, &mut buf, None, false).unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), b"new");
    assert_eq!(dir_names(dir.path()), ["f"]);
}

#[test]
fn extract_to_passes_over_a_taken_temporary_name() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("f");
    let victim = dir.path().join("victim");
    std::fs::write(&victim, b"keep").unwrap();
    // links planted at the next temporary names
    let (tmp, file) = create_temp_next_to(&dest).unwrap();
    drop(file);
    std::fs::remove_file(&tmp).unwrap();
    let name = tmp.to_str().unwrap();
    let (stem, _) = name
        .strip_suffix(".part")
        .unwrap()
        .rsplit_once('.')
        .unwrap();
    let n: u32 = name.strip_suffix(".part").unwrap()[stem.len() + 1..]
        .parse()
        .unwrap();
    for k in n + 1..n + 6 {
        std::os::unix::fs::symlink(&victim, format!("{stem}.{k}.part")).unwrap();
    }
    let mut a = open(entries(&[("m", b"new", true)]), Options::PYTHON).unwrap();
    let mut buf = [0u8; 16];
    a.extract_to(0, &dest, &mut buf, None, false).unwrap();
    assert_eq!(std::fs::read(&victim).unwrap(), b"keep");
    assert_eq!(std::fs::read(&dest).unwrap(), b"new");
}

#[test]
fn member_paths_are_sanitized() {
    assert_eq!(sanitize_member_path("a/b/c").as_deref(), Some("a/b/c"));
    assert_eq!(sanitize_member_path("a/b.txt").as_deref(), Some("a/b.txt"));
    assert_eq!(sanitize_member_path("./a//b/").as_deref(), Some("a/b"));
    assert_eq!(sanitize_member_path("./x//y/").as_deref(), Some("x/y"));
    assert_eq!(sanitize_member_path("../../a").as_deref(), Some("a"));
    assert_eq!(sanitize_member_path("a\\..\\b").as_deref(), Some("a/b"));
    assert_eq!(
        sanitize_member_path("/etc/../passwd").as_deref(),
        Some("etc/passwd")
    );
    assert_eq!(sanitize_member_path("/"), None);
    assert_eq!(sanitize_member_path(".."), None);
    assert_eq!(sanitize_member_path("../.."), None);
}

#[test]
fn members_after_a_long_comment_are_found() {
    // the end record is searched backwards through the comment
    let mut z = entries(&[("a", b"x", false)]);
    let comment_len = 40;
    let eocd = z.len() - EOCD_LEN - comment_len;
    let long = vec![b'c'; 60_000];
    z.truncate(eocd + EOCD_LEN - 2);
    z.extend_from_slice(&(long.len() as u16).to_le_bytes());
    z.extend_from_slice(&long);
    let mut a = open(z, Options::MINIZ).unwrap();
    assert_eq!(a.read_to_vec(0, 1).unwrap(), b"x");
}

/// A reader counting the bytes read through it.
struct Counting {
    inner: Cursor<Vec<u8>>,
    read: std::rc::Rc<std::cell::Cell<usize>>,
}

impl io::Read for Counting {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.read.set(self.read.get() + n);
        Ok(n)
    }
}

impl io::Seek for Counting {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.inner.seek(pos)
    }
}

/// The bytes [`Archive::open`] reads of `zip`.
fn bytes_read_by_open(zip: Vec<u8>) -> usize {
    let read = std::rc::Rc::new(std::cell::Cell::new(0));
    let reader = Counting {
        inner: Cursor::new(zip),
        read: read.clone(),
    };
    let a = Archive::open(reader, Options::MINIZ).unwrap();
    assert_eq!(a.entries.len(), 1);
    read.get()
}

#[test]
fn an_archive_without_comment_reads_its_end_record_and_directory_only() {
    let big = vec![b'y'; 100_000];
    let mut z = entries(&[("a", &big, false)]);
    // without the builder's 40-byte comment
    let eocd = z.len() - EOCD_LEN - 40;
    z.truncate(eocd + EOCD_LEN);
    z[eocd + 20..eocd + 22].copy_from_slice(&0u16.to_le_bytes());
    let mut a = open(z.clone(), Options::MINIZ).unwrap();
    assert_eq!(a.read_to_vec(0, big.len() as u64).unwrap(), big);
    // 22 bytes of end record and the directory, not the last 64 KiB
    let read = bytes_read_by_open(z);
    assert!(read < 200, "{read} bytes read");

    // with a comment, the tail is searched as before
    let read = bytes_read_by_open(entries(&[("a", &big, false)]));
    assert!(read > 65_000, "{read} bytes read");
}
