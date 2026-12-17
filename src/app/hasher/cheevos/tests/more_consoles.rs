//! Atari Jaguar CD, FM Towns, GameCube, Wii, Nintendo 3DS, PlayStation 3,
//! MS-DOS (`.dosz`), Arduboy (`.arduboy`) and compressed ISO (`.cso`)
//! images. The expected hashes are built from the bytes each rule hashes;
//! the fixtures' hashes were also checked against rcheevos'
//! `rc_hash_generate_from_file` (`print_fixture_hashes`, see the porting
//! notes).

use std::path::Path;

use super::*;

fn be32(v: u32) -> [u8; 4] {
    v.to_be_bytes()
}

/// Puts `data` at `at` in `image` (grown as needed).
fn put(image: &mut Vec<u8>, at: usize, data: &[u8]) {
    if image.len() < at + data.len() {
        image.resize(at + data.len(), 0);
    }
    image[at..at + data.len()].copy_from_slice(data);
}

// Atari Jaguar CD ---------------------------------------------------------------

/// A Jaguar CD (cue sheet, two sessions) whose boot track holds a boot
/// executable of `code`; `swapped` stores its 16-bit words byteswapped.
fn jaguar_cd(dir: &Path, code: &[u8], swapped: bool) -> String {
    let mut track = vec![0u8; 2352 * 4];
    let mut at = 2;
    for _ in 0..16 {
        put(&mut track, at, b"ATRI");
        at += 4;
    }
    put(&mut track, at, b"ATARI APPROVED DATA HEADER ATRI ");
    at += 32;
    put(&mut track, at, &be32(0x0000_4000)); // load address
    put(&mut track, at + 4, &be32(code.len() as u32));
    put(&mut track, at + 8, code);
    if swapped {
        for pair in track.as_chunks_mut::<2>().0 {
            pair.swap(0, 1);
        }
    }
    write(dir, "warning.bin", &pattern(2352 * 3, 1));
    write(dir, "boot.bin", &track);
    write(
        dir,
        "jaguar.cue",
        b"REM SESSION 01\r\nFILE \"warning.bin\" BINARY\r\n  TRACK 01 AUDIO\r\n    INDEX 01 00:00:00\r\nREM SESSION 02\r\nFILE \"boot.bin\" BINARY\r\n  TRACK 02 AUDIO\r\n    INDEX 01 00:00:00\r\n",
    )
}

#[test]
fn jaguar_cd_boot_executable() {
    let dir = tempfile::tempdir().unwrap();
    let code = pattern(5000, 3);
    for swapped in [false, true] {
        let cue = jaguar_cd(dir.path(), &code, swapped);
        assert_eq!(
            hash(ATARI_JAGUAR_CD, &cue),
            Some(md5_hex(&code)),
            "{swapped}"
        );
    }
    // a raw bin has no second session
    let bin = write(dir.path(), "boot2.bin", &[0u8; 2352 * 4]);
    assert_eq!(hash(ATARI_JAGUAR_CD, &bin), None);
}

// FM Towns ------------------------------------------------------------------------

fn fm_towns_image() -> (Vec<u8>, Vec<u8>) {
    let autoexec = b"RUN386 MAIN.EXP\r\n".to_vec();
    let main = pattern(5000, 1);
    let run = pattern(3000, 2);
    let image = iso(
        &[
            ("RUN386.EXE", &run),
            ("AUTOEXEC.BAT", &autoexec),
            ("DATA.DAT", &pattern(100, 3)),
            ("GAME\\MAIN.EXP", &main),
            ("GAME\\README.TXT", b"x"),
        ],
        &[],
    );
    // sorted by path: AUTOEXEC.BAT, GAME\MAIN.EXP, RUN386.EXE
    let mut expected = autoexec;
    expected.extend_from_slice(&main);
    expected.extend_from_slice(&run);
    (image, expected)
}

#[test]
fn fm_towns_executables_and_floppies() {
    let dir = tempfile::tempdir().unwrap();
    let (image, expected) = fm_towns_image();
    let path = write(dir.path(), "towns.iso", &image);
    assert_eq!(hash(FM_TOWNS, &path), Some(md5_hex(&expected)));
    let bin = write(dir.path(), "towns.bin", &raw(&image, 1, 0));
    // a bin under 2 MB is a floppy image: hashed whole
    assert_eq!(hash(FM_TOWNS, &bin), Some(md5_hex(&raw(&image, 1, 0))));
    let cue = write(
        dir.path(),
        "towns.cue",
        b"FILE \"towns.bin\" BINARY\n  TRACK 01 MODE1/2352\n    INDEX 01 00:00:00\n",
    );
    assert_eq!(hash(FM_TOWNS, &cue), Some(md5_hex(&expected)));

    // no executable: a disc booting from its IPL4 sector
    let mut boot = iso(&[("DATA.DAT", b"x")], b"IPL4");
    boot.extend_from_slice(&pattern(3000, 4));
    let path = write(dir.path(), "boot.iso", &boot);
    // the first MiB, as far as the image goes
    assert_eq!(hash(FM_TOWNS, &path), Some(md5_hex(&boot)));

    let floppy = pattern(1_261_568, 6);
    let path = write(dir.path(), "disk.hdm", &floppy);
    assert_eq!(hash(FM_TOWNS, &path), Some(md5_hex(&floppy)));
}

// GameCube and Wii ------------------------------------------------------------

/// A boot partition (disc header, apploader and `main.dol`) at
/// `part_offset` of `image`, offsets stored shifted right by `shift`;
/// appends what the hash covers to `expected`.
fn boot_partition(image: &mut Vec<u8>, part_offset: usize, shift: u32, expected: &mut Vec<u8>) {
    let body = 0x1234u32;
    let trailer = 0x100u32;
    let header_size = 0x2440 + 0x20 + body as usize + trailer as usize;
    let mut header = pattern(header_size, 11);
    header[0x2440 + 0x14..0x2440 + 0x18].copy_from_slice(&be32(body));
    header[0x2440 + 0x18..0x2440 + 0x1C].copy_from_slice(&be32(trailer));
    let dol_offset = 0x8000usize;
    header[0x420..0x424].copy_from_slice(&be32((dol_offset >> shift) as u32));
    put(image, part_offset, &header);
    expected.extend_from_slice(&header);

    // two code segments and one data segment
    let mut dol = vec![0u8; 0xD8];
    let segments = [
        (0, 0x9000usize, 300usize),
        (1, 0xA000, 1000),
        (7, 0xB000, 2000),
    ];
    for (ix, offset, size) in segments {
        dol[ix * 4..ix * 4 + 4].copy_from_slice(&be32((offset >> shift) as u32));
        dol[0x90 + ix * 4..0x94 + ix * 4].copy_from_slice(&be32((size >> shift) as u32));
    }
    put(image, part_offset + dol_offset, &dol);
    for (ix, offset, size) in segments {
        let data = pattern(size, ix as u8 + 20);
        put(image, part_offset + offset, &data);
        expected.extend_from_slice(&data);
    }
}

fn gamecube_image() -> (Vec<u8>, Vec<u8>) {
    let mut image = vec![0u8; 0x10000];
    let mut expected = Vec::new();
    boot_partition(&mut image, 0, 0, &mut expected);
    image[0x1C..0x20].copy_from_slice(&[0xC2, 0x33, 0x9F, 0x3D]);
    // the magic word is part of the hashed header
    expected[0x1C..0x20].copy_from_slice(&[0xC2, 0x33, 0x9F, 0x3D]);
    (image, expected)
}

#[test]
fn gamecube_boot_partition() {
    let dir = tempfile::tempdir().unwrap();
    let (image, expected) = gamecube_image();
    let path = write(dir.path(), "game.iso", &image);
    assert_eq!(hash(GAMECUBE, &path), Some(md5_hex(&expected)));
    // compressed containers are not read
    let rvz = write(dir.path(), "game.rvz", b"RVZ\x01");
    assert_eq!(hash(GAMECUBE, &rvz), None);
}

/// A Wii disc: one game partition and one update partition (not hashed).
fn wii_image(encrypted: bool) -> (Vec<u8>, Vec<u8>) {
    let mut image = vec![0u8; 0x80];
    image[..0x80].copy_from_slice(&pattern(0x80, 7));
    image[0x18..0x1C].copy_from_slice(&[0x5D, 0x1C, 0x9E, 0xA3]);
    image[0x61] = u8::from(!encrypted);
    let mut expected = image[..0x80].to_vec();
    put(&mut image, 0x4E000, b"\0\0\0\x02");
    expected.extend_from_slice(b"\0\0\0\x02");
    // the partition table: 2 partitions listed at 0x40020
    put(&mut image, 0x40000, &be32(2));
    put(&mut image, 0x40004, &be32(0x40020 >> 2));
    put(&mut image, 0x40020, &be32(0x50000 >> 2));
    put(&mut image, 0x40024, &be32(0));
    put(&mut image, 0x40028, &be32(0x58000 >> 2));
    put(&mut image, 0x4002C, &be32(1));
    // the game partition: title metadata, and its data (at an offset used
    // as an offset in the disc, as rcheevos does)
    let tmd = pattern(0x208, 8);
    put(&mut image, 0x50000 + 0x2A4, &be32(tmd.len() as u32));
    put(&mut image, 0x50000 + 0x2A8, &be32(0x400 >> 2));
    put(&mut image, 0x50000 + 0x400, &tmd);
    expected.extend_from_slice(&tmd);
    put(&mut image, 0x50000 + 0x2B8, &be32(0x60000 >> 2));
    put(&mut image, 0x50000 + 0x2BC, &be32(0x10000 >> 2));
    // the update partition
    put(&mut image, 0x58000 + 0x2A4, &be32(0x10));
    put(&mut image, 0x58000 + 0x2A8, &be32(0x400 >> 2));
    if encrypted {
        let data = pattern(0x10000, 9);
        put(&mut image, 0x60000, &data);
        for cluster in 0..2 {
            let at = cluster * 0x8000 + 0x400;
            expected.extend_from_slice(&data[at..at + 0x7C00]);
        }
    } else {
        boot_partition(&mut image, 0x60000, 2, &mut expected);
    }
    (image, expected)
}

/// A WiiWare package with two contents.
fn wad_image() -> (Vec<u8>, Vec<u8>) {
    let mut image = vec![0u8; 0x40];
    image[4..8].copy_from_slice(b"Is\0\0");
    image[8..12].copy_from_slice(&be32(0xA00)); // certificates
    image[0x10..0x14].copy_from_slice(&be32(0x2A4)); // ticket
    image[0x14..0x18].copy_from_slice(&be32(0x208 + 0x24)); // TMD
    let tmd_start = 0x40 + 0xA00 + 0x2C0;
    let tmd_size = (0x208usize + 0x24).next_multiple_of(0x40);
    let mut tmd = pattern(tmd_size, 3);
    tmd[0x1DE..0x1E0].copy_from_slice(&2u16.to_be_bytes());
    let sizes = [1000usize, 77];
    for (ix, size) in sizes.iter().enumerate() {
        let at = 0x1E4 + 8 + ix * 0x24;
        tmd[at..at + 4].copy_from_slice(&[0; 4]);
        tmd[at + 4..at + 8].copy_from_slice(&be32(*size as u32));
    }
    put(&mut image, tmd_start, &tmd);
    let mut expected = tmd.clone();
    let mut addr = tmd_start + tmd_size;
    for (ix, size) in sizes.iter().enumerate() {
        let hashed = size.next_multiple_of(16);
        let content = pattern(hashed, ix as u8 + 40);
        put(&mut image, addr, &content);
        expected.extend_from_slice(&content);
        addr = (addr + hashed).next_multiple_of(0x40);
    }
    (image, expected)
}

#[test]
fn wii_discs_and_wiiware() {
    let dir = tempfile::tempdir().unwrap();
    for encrypted in [true, false] {
        let (image, expected) = wii_image(encrypted);
        let path = write(dir.path(), "wii.iso", &image);
        assert_eq!(hash(WII, &path), Some(md5_hex(&expected)), "{encrypted}");
    }
    let (image, expected) = wad_image();
    let path = write(dir.path(), "game.wad", &image);
    assert_eq!(hash(WII, &path), Some(md5_hex(&expected)));
}

// Nintendo 3DS -----------------------------------------------------------------

/// An NCCH partition (not encrypted unless `encrypted`): its header and
/// the hashed bytes (header with crypto flags cleared, ExeFS).
fn ncch(encrypted: bool) -> (Vec<u8>, Vec<u8>) {
    let mut header = pattern(0x200, 5);
    header[0x100..0x104].copy_from_slice(b"NCCH");
    header[0x1A0..0x1A4].copy_from_slice(&1u32.to_le_bytes()); // ExeFS at 0x200
    header[0x1A4..0x1A8].copy_from_slice(&2u32.to_le_bytes()); // 0x400 bytes
    header[0x188 + 7] = if encrypted { 0x00 } else { 0x04 | 0x20 };
    let exefs = pattern(0x400, 6);
    let mut image = header.clone();
    image.extend_from_slice(&exefs);
    image.extend_from_slice(&pattern(0x300, 7));
    let mut hashed = header;
    hashed[0x114..0x118].fill(0);
    hashed[0x188 + 3] = 0;
    hashed[0x188 + 7] &= !(0x20 | 0x04 | 0x01);
    hashed.extend_from_slice(&exefs);
    (image, hashed)
}

fn cia_image(encrypted: bool) -> (Vec<u8>, Vec<u8>) {
    let (ncch, hashed) = ncch(encrypted);
    let mut image = vec![0u8; 0x2020];
    image[..4].copy_from_slice(&0x2020u32.to_le_bytes());
    let (cert_size, tik_size, tmd_size) = (0xA00usize, 0x350usize, 0xC00usize);
    image[8..12].copy_from_slice(&(cert_size as u32).to_le_bytes());
    image[0x0C..0x10].copy_from_slice(&(tik_size as u32).to_le_bytes());
    image[0x10..0x14].copy_from_slice(&(tmd_size as u32).to_le_bytes());
    let cert_offset = 0x2040;
    let tik_offset = (cert_offset + cert_size).next_multiple_of(64);
    let tmd_offset = (tik_offset + tik_size).next_multiple_of(64);
    let content_offset = (tmd_offset + tmd_size).next_multiple_of(64);
    let mut tmd = vec![0u8; tmd_size];
    tmd[..4].copy_from_slice(&be32(0x0001_0004)); // RSA-2048 SHA-256
    let sig = 0x100 + 0x3C;
    tmd[4 + sig + 0x9E..4 + sig + 0xA0].copy_from_slice(&2u16.to_be_bytes());
    // content 1 first (a manual), then the main content (index 0)
    let chunk = 4 + sig + 0x9C4;
    tmd[chunk + 4..chunk + 6].copy_from_slice(&1u16.to_be_bytes());
    tmd[chunk + 0xC..chunk + 0x10].copy_from_slice(&be32(0x400));
    let main = chunk + 0x30;
    tmd[main + 4..main + 6].copy_from_slice(&0u16.to_be_bytes());
    tmd[main + 7] = u8::from(encrypted);
    put(&mut image, tmd_offset, &tmd);
    put(&mut image, content_offset, &pattern(0x400, 1));
    put(&mut image, content_offset + 0x400, &ncch);
    (image, hashed)
}

#[test]
fn nintendo_3ds_programs() {
    let dir = tempfile::tempdir().unwrap();
    let (image, hashed) = ncch(false);
    let path = write(dir.path(), "game.cxi", &image);
    assert_eq!(hash(NINTENDO_3DS, &path), Some(md5_hex(&hashed)));

    // NCSD: its header, then the first partition's
    let mut ncsd = pattern(0x200, 9);
    ncsd[0x100..0x104].copy_from_slice(b"NCSD");
    ncsd[0x120..0x124].copy_from_slice(&4u32.to_le_bytes());
    let mut expected = ncsd.clone();
    expected.extend_from_slice(&hashed);
    put(&mut ncsd, 0x800, &image);
    let path = write(dir.path(), "game.3ds", &ncsd);
    assert_eq!(hash(NINTENDO_3DS, &path), Some(md5_hex(&expected)));

    let (cia, hashed_cia) = cia_image(false);
    let path = write(dir.path(), "game.cia", &cia);
    assert_eq!(hash(NINTENDO_3DS, &path), Some(md5_hex(&hashed_cia)));

    // 3DSX homebrew: the code segment
    let mut dsx = vec![0u8; 0x2C];
    dsx[..4].copy_from_slice(b"3DSX");
    dsx[4..6].copy_from_slice(&0x2Cu16.to_le_bytes());
    dsx[6..8].copy_from_slice(&8u16.to_le_bytes());
    dsx[0x10..0x14].copy_from_slice(&1000u32.to_le_bytes());
    dsx.extend_from_slice(&[0; 24]);
    let code = pattern(1000, 2);
    dsx.extend_from_slice(&code);
    dsx.extend_from_slice(&pattern(500, 3));
    let path = write(dir.path(), "game.3dsx", &dsx);
    assert_eq!(hash(NINTENDO_3DS, &path), Some(md5_hex(&code)));

    // ELF: the whole file
    let mut elf = b"\x7fELF".to_vec();
    elf.extend_from_slice(&pattern(1000, 4));
    let path = write(dir.path(), "game.elf", &elf);
    assert_eq!(hash(NINTENDO_3DS, &path), Some(md5_hex(&elf)));

    // encrypted programs need the console's keys
    let (image, _) = ncch(true);
    let path = write(dir.path(), "enc.cxi", &image);
    assert_eq!(hash(NINTENDO_3DS, &path), None);
    let (cia, _) = cia_image(true);
    let path = write(dir.path(), "enc.cia", &cia);
    assert_eq!(hash(NINTENDO_3DS, &path), None);
}

// PlayStation 3 -------------------------------------------------------------------

#[test]
fn playstation_3_discs_and_folders() {
    let dir = tempfile::tempdir().unwrap();
    let sfo = pattern(900, 1);
    let eboot = pattern(70_000, 2);
    let mut expected = sfo.clone();
    expected.extend_from_slice(&eboot);
    let expected = md5_hex(&expected);

    let image = iso(
        &[
            ("PS3_GAME\\PARAM.SFO", &sfo),
            ("PS3_GAME\\USRDIR\\EBOOT.BIN", &eboot),
        ],
        &[],
    );
    let path = write(dir.path(), "game.iso", &image);
    assert_eq!(hash(PLAYSTATION_3, &path), Some(expected.clone()));

    // an extracted disc: the path is its EBOOT.BIN, or its folder
    let game = dir.path().join("Game.ps3");
    std::fs::create_dir_all(game.join("PS3_GAME/USRDIR")).unwrap();
    std::fs::write(game.join("PS3_GAME/PARAM.SFO"), &sfo).unwrap();
    std::fs::write(game.join("PS3_GAME/USRDIR/EBOOT.BIN"), &eboot).unwrap();
    let folder = game.to_str().unwrap().to_owned();
    assert_eq!(hash(PLAYSTATION_3, &folder), Some(expected.clone()));
    let eboot_path = format!("{folder}/PS3_GAME/USRDIR/EBOOT.BIN");
    assert_eq!(hash(PLAYSTATION_3, &eboot_path), Some(expected.clone()));
    assert_eq!(get_cheevos_hash(PLAYSTATION_3, &folder, true), expected);

    // an installed package: TITLE_ID/USRDIR/EBOOT.BIN and TITLE_ID/PARAM.SFO
    let pkg = dir.path().join("NPUB12345");
    std::fs::create_dir_all(pkg.join("USRDIR")).unwrap();
    std::fs::write(pkg.join("PARAM.SFO"), &sfo).unwrap();
    std::fs::write(pkg.join("USRDIR/EBOOT.BIN"), &eboot).unwrap();
    assert_eq!(hash(PLAYSTATION_3, pkg.to_str().unwrap()), Some(expected));
}

// MS-DOS and Arduboy packages ---------------------------------------------------

/// The index record rcheevos hashes for a zip entry.
fn record(name: &str, data: &[u8]) -> Vec<u8> {
    let mut r: Vec<u8> = name
        .bytes()
        .map(|c| {
            if c == b'\\' {
                b'/'
            } else {
                c.to_ascii_lowercase()
            }
        })
        .collect();
    r.push(0);
    r.extend_from_slice(&crc32fast::hash(data).to_le_bytes());
    r.extend_from_slice(&(data.len() as u64).to_le_bytes());
    r
}

#[test]
fn dosz_packages_and_their_parents() {
    let dir = tempfile::tempdir().unwrap();
    let main = pattern(3000, 1);
    let readme = b"hello".to_vec();
    let zip = zip_bytes(
        &[
            ("GAME/MAIN.EXE", &main, true),
            ("GAME/", b"", false),
            ("Readme.TXT", &readme, false),
        ],
        None,
    );
    let path = write(dir.path(), "game.dosz", &zip);
    // sorted: "game/main.exe" < "readme.txt"
    let mut expected = record("GAME/MAIN.EXE", &main);
    expected.extend_from_slice(&record("Readme.TXT", &readme));
    assert_eq!(hash(MS_DOS, &path), Some(md5_hex(&expected)));
    // a zip package (DOSBox Pure) is hashed the same way
    let path = write(dir.path(), "game.zip", &zip);
    assert_eq!(get_cheevos_hash(MS_DOS, &path, false), md5_hex(&expected));
    // even when it holds a single file (not extracted, as other consoles'
    // archives)
    let single = zip_bytes(&[("GAME.EXE", &main, true)], None);
    let path = write(dir.path(), "single.zip", &single);
    assert_eq!(
        get_cheevos_hash(MS_DOS, &path, true),
        md5_hex(&record("GAME.EXE", &main))
    );

    // a child package: its parent's index first, then its own, then its
    // .dosc companion's
    let patch = pattern(100, 2);
    let child = zip_bytes(
        &[
            ("game.dosz.parent", b"", false),
            ("PATCH.EXE", &patch, false),
        ],
        None,
    );
    let save = pattern(50, 3);
    write(
        dir.path(),
        "child.dosc",
        &zip_bytes(&[("SAVE.DAT", &save, false)], None),
    );
    let path = write(dir.path(), "child.dosz", &child);
    let mut stream = expected.clone();
    stream.extend_from_slice(&record("PATCH.EXE", &patch));
    stream.extend_from_slice(&record("SAVE.DAT", &save));
    assert_eq!(hash(MS_DOS, &path), Some(md5_hex(&stream)));

    // a missing parent, or a package that is its own parent: no hash
    let orphan = zip_bytes(&[("none.dosz.parent", b"", false)], None);
    let path = write(dir.path(), "orphan.dosz", &orphan);
    assert_eq!(hash(MS_DOS, &path), None);
    let selfish = zip_bytes(&[("self.dosz.parent", b"", false)], None);
    let path = write(dir.path(), "self.dosz", &selfish);
    assert_eq!(hash(MS_DOS, &path), None);
}

#[test]
fn arduboy_packages_hash_their_programs() {
    let dir = tempfile::tempdir().unwrap();
    let hex = b":100000000C9435000C945D000C945D000C945D0024\n".to_vec();
    let flash = pattern(4096, 5);
    let zip = zip_bytes(
        &[
            ("info.json", b"{\"title\":\"x\"}", true),
            ("game.hex", &hex, true),
            ("game-fx.BIN", &flash, false),
            ("screenshot.png", &pattern(300, 6), false),
        ],
        None,
    );
    let path = write(dir.path(), "game.arduboy", &zip);
    let mut expected = record("game-fx.BIN", &flash);
    expected.extend_from_slice(&record("game.hex", &hex));
    assert_eq!(hash(ARDUBOY, &path), Some(md5_hex(&expected)));
}

// Compressed ISO images ---------------------------------------------------------

/// `iso` as a CISO image (2048-byte blocks): the first block stored, the
/// others deflated.
fn cso_image(iso: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let blocks = iso.len().div_ceil(2048);
    let mut out = b"CISO".to_vec();
    out.extend_from_slice(&0x18u32.to_le_bytes());
    out.extend_from_slice(&(iso.len() as u64).to_le_bytes());
    out.extend_from_slice(&2048u32.to_le_bytes());
    out.extend_from_slice(&[1, 0, 0, 0]);
    let index_at = out.len();
    out.resize(index_at + (blocks + 1) * 4, 0);
    for (i, block) in iso.chunks(2048).enumerate() {
        let offset = out.len() as u32;
        if i == 0 {
            out[index_at + i * 4..index_at + i * 4 + 4]
                .copy_from_slice(&(offset | 0x8000_0000).to_le_bytes());
            out.extend_from_slice(block);
        } else {
            out[index_at + i * 4..index_at + i * 4 + 4].copy_from_slice(&offset.to_le_bytes());
            let mut e =
                flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
            e.write_all(block).unwrap();
            out.extend_from_slice(&e.finish().unwrap());
        }
    }
    let end = out.len() as u32;
    out[index_at + blocks * 4..index_at + blocks * 4 + 4].copy_from_slice(&end.to_le_bytes());
    out
}

#[test]
fn cso_images_hash_as_their_iso() {
    let dir = tempfile::tempdir().unwrap();
    let sfo = pattern(700, 1);
    let eboot = pattern(9000, 2);
    let image = iso(
        &[
            ("PSP_GAME\\PARAM.SFO", &sfo),
            ("PSP_GAME\\SYSDIR\\EBOOT.BIN", &eboot),
        ],
        &[],
    );
    let iso_path = write(dir.path(), "game.iso", &image);
    let cso_path = write(dir.path(), "game.cso", &cso_image(&image));
    let expected = hash(PSP, &iso_path);
    assert!(expected.is_some());
    assert_eq!(hash(PSP, &cso_path), expected);

    let (ps1, _) = psx_image();
    let iso_path = write(dir.path(), "ps1.iso", &ps1);
    let cso_path = write(dir.path(), "ps1.cso", &cso_image(&ps1));
    assert_eq!(hash(PLAYSTATION, &cso_path), hash(PLAYSTATION, &iso_path));
}

// rcheevos cross-check --------------------------------------------------------

/// Writes the fixtures of these tests to `$CHEEVOS_FIXTURES` and prints
/// `console<TAB>path<TAB>hash` for each, to compare with rcheevos'
/// `rc_hash_generate_from_file` (see the porting notes).
#[test]
#[ignore = "writes fixtures for a comparison with rcheevos"]
fn print_fixture_hashes() {
    let Some(dir) = std::env::var_os("CHEEVOS_FIXTURES") else {
        return;
    };
    let dir = Path::new(&dir);
    std::fs::create_dir_all(dir).unwrap();
    let mut files: Vec<(u16, String)> = Vec::new();

    files.push((ATARI_JAGUAR_CD, jaguar_cd(dir, &pattern(5000, 3), true)));
    let (towns, _) = fm_towns_image();
    files.push((FM_TOWNS, write(dir, "towns.iso", &towns)));
    let (gc, _) = gamecube_image();
    files.push((GAMECUBE, write(dir, "gc.iso", &gc)));
    let (wii, _) = wii_image(true);
    files.push((WII, write(dir, "wii-enc.iso", &wii)));
    let (wii, _) = wii_image(false);
    files.push((WII, write(dir, "wii-dec.iso", &wii)));
    let (wad, _) = wad_image();
    files.push((WII, write(dir, "game.wad", &wad)));
    let (cxi, _) = ncch(false);
    files.push((NINTENDO_3DS, write(dir, "game.cxi", &cxi)));
    let (cia, _) = cia_image(false);
    files.push((NINTENDO_3DS, write(dir, "game.cia", &cia)));
    let ps3 = iso(
        &[
            ("PS3_GAME\\PARAM.SFO", &pattern(900, 1)),
            ("PS3_GAME\\USRDIR\\EBOOT.BIN", &pattern(70_000, 2)),
        ],
        &[],
    );
    files.push((PLAYSTATION_3, write(dir, "ps3.iso", &ps3)));
    let zip = zip_bytes(
        &[
            ("GAME/MAIN.EXE", &pattern(3000, 1), true),
            ("GAME/", b"", false),
            ("Readme.TXT", b"hello", false),
        ],
        None,
    );
    files.push((MS_DOS, write(dir, "game.dosz", &zip)));
    let arduboy = zip_bytes(
        &[
            ("info.json", b"{}", true),
            ("game.hex", b":00000001FF\n", true),
            ("game-fx.BIN", &pattern(4096, 5), false),
        ],
        None,
    );
    files.push((ARDUBOY, write(dir, "game.arduboy", &arduboy)));

    // the other variants of the rules
    let unswapped = dir.join("unswapped");
    std::fs::create_dir_all(&unswapped).unwrap();
    files.push((
        ATARI_JAGUAR_CD,
        jaguar_cd(&unswapped, &pattern(3000, 5), false),
    ));
    write(dir, "towns.bin", &raw(&towns, 1, 0));
    let cue = b"FILE \"towns.bin\" BINARY\n  TRACK 01 MODE1/2352\n    INDEX 01 00:00:00\n";
    files.push((FM_TOWNS, write(dir, "towns.cue", cue)));
    let mut boot = iso(&[("DATA.DAT", b"x")], b"IPL4");
    boot.extend_from_slice(&pattern(3000, 4));
    files.push((FM_TOWNS, write(dir, "boot.iso", &boot)));
    let mut ncsd = pattern(0x200, 9);
    ncsd[0x100..0x104].copy_from_slice(b"NCSD");
    ncsd[0x120..0x124].copy_from_slice(&4u32.to_le_bytes());
    put(&mut ncsd, 0x800, &cxi);
    files.push((NINTENDO_3DS, write(dir, "game.3ds", &ncsd)));
    let mut dsx = vec![0u8; 0x2C];
    dsx[..4].copy_from_slice(b"3DSX");
    dsx[4..6].copy_from_slice(&0x2Cu16.to_le_bytes());
    dsx[6..8].copy_from_slice(&8u16.to_le_bytes());
    dsx[0x10..0x14].copy_from_slice(&1000u32.to_le_bytes());
    dsx.extend_from_slice(&pattern(1524, 2));
    files.push((NINTENDO_3DS, write(dir, "game.3dsx", &dsx)));
    let usrdir = dir.join("Game.ps3/PS3_GAME/USRDIR");
    std::fs::create_dir_all(&usrdir).unwrap();
    std::fs::write(dir.join("Game.ps3/PS3_GAME/PARAM.SFO"), pattern(900, 1)).unwrap();
    files.push((
        PLAYSTATION_3,
        write(&usrdir, "EBOOT.BIN", &pattern(70_000, 2)),
    ));
    let child = zip_bytes(
        &[
            ("game.dosz.parent", b"", false),
            ("PATCH.EXE", &pattern(100, 2), false),
        ],
        None,
    );
    write(
        dir,
        "child.dosc",
        &zip_bytes(&[("SAVE.DAT", b"save", false)], None),
    );
    files.push((MS_DOS, write(dir, "child.dosz", &child)));

    for (console, path) in files {
        let hash = generate_from_file(console, &path).unwrap_or_default();
        println!("{console}\t{path}\t{hash}");
    }
}

/// rcheevos bug fixed: a 3DO directory whose sectors never end (block
/// size 0: the continuation is the same sector) stops instead of looping
/// forever.
#[test]
fn three_do_endless_directory() {
    let dir = tempfile::tempdir().unwrap();
    let mut image = vec![0u8; 2048 * 4];
    image[..7].copy_from_slice(&[0x01, 0x5A, 0x5A, 0x5A, 0x5A, 0x5A, 0x01]);
    let path = write(dir.path(), "game.iso", &image);
    assert_eq!(hash(THREEDO, &path), None);
}
