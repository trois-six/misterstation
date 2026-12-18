//! The RetroAchievements hash rules, on generated ROMs and disc images.
//! The expected hashes of the disc images were checked against rcheevos'
//! own `rc_hash_generate_from_file` (see the porting notes).

use std::path::Path;

use super::*;
use crate::app::hasher::tests::{write, zip_bytes};

fn md5_hex(data: &[u8]) -> String {
    format!("{:x}", md5::compute(data))
}

/// `len` bytes of a recognizable pattern.
fn pattern(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed))
        .collect()
}

fn hash(console: u16, path: &str) -> Option<String> {
    generate_from_file(console, path)
}

#[test]
fn whole_file_consoles() {
    let dir = tempfile::tempdir().unwrap();
    let rom = pattern(70_000, 1);
    let path = write(dir.path(), "game.gb", &rom);
    assert_eq!(hash(GAMEBOY, &path), Some(md5_hex(&rom)));
    assert_eq!(hash(ATARI_2600, &path), Some(md5_hex(&rom)));
    // an unknown file is not readable
    assert_eq!(
        hash(GAMEBOY, &format!("{}/none.gb", dir.path().display())),
        None
    );
}

/// A source of `len` bytes of `pattern`, without a file.
struct Big(u64);

impl Source for Big {
    fn len(&self) -> u64 {
        self.0
    }
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> usize {
        let n = buf.len().min(self.0.saturating_sub(offset) as usize);
        for (i, b) in buf[..n].iter_mut().enumerate() {
            *b = ((offset + i as u64) % 251) as u8;
        }
        n
    }
}

#[test]
fn only_the_first_64_mib_are_hashed() {
    let mut big = Big(MAX_BUFFER_SIZE + 4096);
    let mut capped = Big(MAX_BUFFER_SIZE);
    let a = hash_content(GAMEBOY, "big.gb", &mut big).unwrap();
    let b = hash_content(GAMEBOY, "big.gb", &mut capped).unwrap();
    assert_eq!(a, b);
}

#[test]
fn copier_headers_are_ignored() {
    let dir = tempfile::tempdir().unwrap();
    let body = pattern(32 * 1024, 7);

    // NES: iNES header
    let mut nes = b"NES\x1a".to_vec();
    nes.resize(16, 0);
    nes.extend_from_slice(&body);
    let path = write(dir.path(), "game.nes", &nes);
    assert_eq!(hash(NINTENDO, &path), Some(md5_hex(&body)));
    // FDS header, for the NES and FDS consoles
    let mut fds = b"FDS\x1a".to_vec();
    fds.resize(16, 0);
    fds.extend_from_slice(&body);
    let path = write(dir.path(), "game.fds", &fds);
    assert_eq!(hash(FAMICOM_DISK_SYSTEM, &path), Some(md5_hex(&body)));
    // no header
    let path = write(dir.path(), "plain.nes", &body);
    assert_eq!(hash(NINTENDO, &path), Some(md5_hex(&body)));

    // SNES: 512 bytes more than a multiple of 8 KB
    let mut snes = vec![0xAA; 512];
    snes.extend_from_slice(&body);
    let path = write(dir.path(), "game.smc", &snes);
    assert_eq!(hash(SUPER_NINTENDO, &path), Some(md5_hex(&body)));

    // PC Engine: the 512 bit of the size
    let path = write(dir.path(), "game.pce", &snes);
    assert_eq!(hash(PC_ENGINE, &path), Some(md5_hex(&body)));

    // Lynx: "LYNX\0" and 64 bytes
    let mut lynx = b"LYNX\0".to_vec();
    lynx.resize(64, 1);
    lynx.extend_from_slice(&body);
    let path = write(dir.path(), "game.lnx", &lynx);
    assert_eq!(hash(ATARI_LYNX, &path), Some(md5_hex(&body)));

    // Atari 7800: "ATARI7800" at 1, 128 bytes
    let mut a78 = b"\x01ATARI7800".to_vec();
    a78.resize(128, 2);
    a78.extend_from_slice(&body);
    let path = write(dir.path(), "game.a78", &a78);
    assert_eq!(hash(ATARI_7800, &path), Some(md5_hex(&body)));

    // Super Cassette Vision: "EmuSCV" and 32 bytes
    let mut scv = b"EmuSCV".to_vec();
    scv.resize(32, 3);
    scv.extend_from_slice(&body);
    let path = write(dir.path(), "game.cart", &scv);
    assert_eq!(hash(SUPER_CASSETTEVISION, &path), Some(md5_hex(&body)));
}

#[test]
fn nintendo_64_byte_orders() {
    let dir = tempfile::tempdir().unwrap();
    let mut z64 = vec![0x80, 0x37, 0x12, 0x40];
    z64.extend_from_slice(&pattern(4100, 9));
    let v64: Vec<u8> = z64
        .chunks(4)
        .flat_map(|w| {
            if w.len() == 4 {
                vec![w[1], w[0], w[3], w[2]]
            } else {
                w.to_vec()
            }
        })
        .collect();
    let n64: Vec<u8> = z64
        .chunks(4)
        .flat_map(|w| {
            if w.len() == 4 {
                vec![w[3], w[2], w[1], w[0]]
            } else {
                w.to_vec()
            }
        })
        .collect();
    let expected = md5_hex(&z64);
    for (name, data) in [("a.z64", &z64), ("a.v64", &v64), ("a.n64", &n64)] {
        let path = write(dir.path(), name, data);
        assert_eq!(hash(NINTENDO_64, &path), Some(expected.clone()), "{name}");
    }
    let path = write(dir.path(), "bad.z64", b"\x00\x01\x02\x03");
    assert_eq!(hash(NINTENDO_64, &path), None);
}

#[test]
fn nintendo_ds_code_blocks() {
    let dir = tempfile::tempdir().unwrap();
    let mut rom = vec![0u8; 0x4000];
    let arm9 = pattern(0x300, 1);
    let arm7 = pattern(0x200, 2);
    rom[0x20..0x24].copy_from_slice(&0x1000u32.to_le_bytes());
    rom[0x2C..0x30].copy_from_slice(&0x300u32.to_le_bytes());
    rom[0x30..0x34].copy_from_slice(&0x2000u32.to_le_bytes());
    rom[0x3C..0x40].copy_from_slice(&0x200u32.to_le_bytes());
    // the icon at the end: only 0x100 bytes of it in the file
    rom[0x68..0x6C].copy_from_slice(&0x3F00u32.to_le_bytes());
    rom[0x1000..0x1300].copy_from_slice(&arm9);
    rom[0x2000..0x2200].copy_from_slice(&arm7);
    rom[0x3F00..].fill(0x55);
    let path = write(dir.path(), "game.nds", &rom);

    let mut expected = rom[..0x160].to_vec();
    expected.extend_from_slice(&arm9);
    expected.extend_from_slice(&arm7);
    expected.extend_from_slice(&[0x55; 0x100]);
    expected.resize(expected.len() + 0xA00 - 0x100, 0);
    assert_eq!(hash(NINTENDO_DS, &path), Some(md5_hex(&expected)));
}

#[test]
fn arcade_hashes_the_set_name() {
    assert_eq!(arcade("/roms/arcade/sf2.zip"), md5_hex(b"sf2"));
    assert_eq!(arcade("/roms/fbneo/nes/smb.zip"), md5_hex(b"nes_smb"));
    assert_eq!(
        arcade("/roms/MegaDrive/sonic.7z"),
        md5_hex(b"megadrive_sonic")
    );
    // a folder: its whole name
    assert_eq!(arcade("/roms/mame/pacman"), md5_hex(b"pacman"));
    // through get_cheevos_hash: arcade archives are never opened
    assert_eq!(
        get_cheevos_hash(ARCADE, "/nowhere/arcade/dkong.zip", false),
        md5_hex(b"dkong")
    );
}

#[test]
fn neo_cartridges_hash_their_rom_data() {
    let dir = tempfile::tempdir().unwrap();
    let mut neo = b"NEO\x01".to_vec();
    neo.resize(4096, 0x20);
    let data = pattern(10_000, 4);
    neo.extend_from_slice(&data);
    let path = write(dir.path(), "game.neo", &neo);
    assert_eq!(hash(ARCADE, &path), Some(md5_hex(&data)));
    let path = write(dir.path(), "bad.neo", b"NEO\x02");
    assert_eq!(hash(ARCADE, &path), None);
}

#[test]
fn arduboy_text_line_endings_are_normalized() {
    let dir = tempfile::tempdir().unwrap();
    let a = write(dir.path(), "a.hex", b":10000000\r\n:00000001FF\r\n");
    let b = write(dir.path(), "b.hex", b":10000000\n:00000001FF");
    let expected = md5_hex(b":10000000\n:00000001FF\n");
    assert_eq!(hash(ARDUBOY, &a), Some(expected.clone()));
    assert_eq!(hash(ARDUBOY, &b), Some(expected));
    let c = write(dir.path(), "c.hex", b"a\r\rb");
    assert_eq!(hash(ARDUBOY, &c), Some(md5_hex(b"a\n\nb\n")));
}

#[test]
fn playlists_hash_their_first_disc() {
    let dir = tempfile::tempdir().unwrap();
    let disc = pattern(5000, 5);
    write(dir.path(), "disk1.dsk", &disc);
    let m3u = write(
        dir.path(),
        "game.m3u",
        b"# comment\r\n\r\n   \ndisk1.dsk  \r\ndisk2.dsk\n",
    );
    assert_eq!(
        first_item_from_playlist(&m3u),
        Some(format!("{}/disk1.dsk", dir.path().display()))
    );
    assert_eq!(hash(APPLE_II, &m3u), Some(md5_hex(&disc)));
    // Batocera bug fixed: a plain-MD5 console's playlist is its first disc
    assert_eq!(get_cheevos_hash(APPLE_II, &m3u, true), md5_hex(&disc));
    let abs = write(
        dir.path(),
        "abs.m3u",
        format!("/x/{}\n", "y.dsk").as_bytes(),
    );
    assert_eq!(first_item_from_playlist(&abs).as_deref(), Some("/x/y.dsk"));
    let empty = write(dir.path(), "empty.m3u", b"#only\n\n");
    assert_eq!(first_item_from_playlist(&empty), None);
}

#[test]
fn archives_hold_the_rom() {
    let dir = tempfile::tempdir().unwrap();
    let body = pattern(40_000, 6);
    let mut nes = b"NES\x1a".to_vec();
    nes.resize(16, 0);
    nes.extend_from_slice(&body);

    let zip = zip_bytes(
        &[("readme.txt", b"hi", false), ("game.nes", &nes, true)],
        None,
    );
    let path = write(dir.path(), "game.zip", &zip);
    assert_eq!(get_cheevos_hash(NINTENDO, &path, true), md5_hex(&body));
    // the archive itself when its contents are not hashed: not a NES ROM
    // header, so the whole archive
    assert_eq!(get_cheevos_hash(NINTENDO, &path, false), md5_hex(&zip));

    // several ROMs: the archive itself
    let zip2 = zip_bytes(&[("a.nes", &nes, false), ("b.nes", &nes, false)], None);
    let path = write(dir.path(), "two.zip", &zip2);
    assert_eq!(get_cheevos_hash(NINTENDO, &path, true), md5_hex(&zip2));

    // a plain-MD5 console: Batocera's getMD5 of the zip's ROM
    let gb = pattern(3000, 8);
    let zip3 = zip_bytes(&[("game.gb", &gb, true)], None);
    let path = write(dir.path(), "gb.zip", &zip3);
    assert_eq!(get_cheevos_hash(GAMEBOY, &path, true), md5_hex(&gb));

    // reading backwards in an entry restarts it
    let mut src = StreamSource::zip(&write(dir.path(), "n.zip", &zip)).unwrap();
    let mut a = [0u8; 8];
    let mut b = [0u8; 8];
    assert_eq!(src.read_at(100, &mut a), 8);
    assert_eq!(src.read_at(4, &mut b), 8);
    assert_eq!(&a, &nes[100..108]);
    assert_eq!(&b, &nes[4..12]);
    assert_eq!(src.read_at(nes.len() as u64 - 4, &mut a), 4);
}

#[test]
fn seven_zip_listing() {
    let listing = "\n7-Zip (r) 23.01\n\nListing archive: a.7z\n\n--\nPath = a.7z\nType = 7z\n\n----------\nPath = game.sfc\nSize = 524800\nAttributes = A\n\nPath = readme.txt\nSize = 12\nAttributes = A\n\nPath = dir\nSize = 0\nAttributes = D\n";
    assert_eq!(seven_zip_single_file_size(listing), Some(524_800));
    let two = format!("{listing}\nPath = other.sfc\nSize = 5\nAttributes = A\n");
    assert_eq!(seven_zip_single_file_size(&two), None);
    assert_eq!(seven_zip_single_file_size("garbage"), None);
}

#[test]
fn unrecognized_images_have_no_hash() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "game.iso", &[0u8; 4096]);
    for console in [
        GAMECUBE,
        WII,
        FM_TOWNS,
        ATARI_JAGUAR_CD,
        PLAYSTATION_3,
        NINTENDO_3DS,
        MS_DOS,
    ] {
        assert_eq!(hash(console, &path), None, "{console}");
        assert_eq!(get_cheevos_hash(console, &path, true), NO_HASH);
    }
    for name in ["game.chd", "game.cso"] {
        let image = write(dir.path(), name, &[0u8; 4096]);
        assert_eq!(hash(PLAYSTATION, &image), None, "{name}");
        assert_eq!(hash(PSP, &image), None, "{name}");
    }
    let arduboy = write(dir.path(), "game.arduboy", &[0u8; 4096]);
    assert_eq!(hash(ARDUBOY, &arduboy), None);
}

mod chd_images;
mod discs_by_track;
mod more_consoles;

#[test]
fn consoles_of_platforms() {
    use crate::app::system_data::{SystemData, SystemEnvironmentData};
    let system = |ids: &[PlatformId]| {
        let env = std::rc::Rc::new(SystemEnvironmentData {
            platform_ids: ids.to_vec(),
            ..SystemEnvironmentData::default()
        });
        SystemData::new("s", "S", env, "s", false)
    };
    let _lock = crate::core::test_lock::lock();
    assert_eq!(
        system_console(&system(&[PlatformId::SegaGenesis])),
        MEGA_DRIVE
    );
    assert_eq!(
        system_console(&system(&[PlatformId::TurbografxCd])),
        PC_ENGINE_CD
    );
    assert_eq!(system_console(&system(&[PlatformId::Neogeo])), ARCADE);
    assert_eq!(
        system_console(&system(&[PlatformId::Openbor, PlatformId::Playstation])),
        PLAYSTATION
    );
    assert_eq!(system_console(&system(&[PlatformId::Openbor])), UNKNOWN);
}

// Disc images -----------------------------------------------------------------

/// An ISO 9660 image (2048-byte sectors): `files` are `\`-separated paths
/// with their content; `sector0` is the first sector's start.
fn iso(files: &[(&str, &[u8])], sector0: &[u8]) -> Vec<u8> {
    #[derive(Default)]
    struct Dir {
        files: Vec<(String, Vec<u8>)>,
        dirs: Vec<(String, Dir)>,
    }
    let mut root = Dir::default();
    for (path, data) in files {
        let mut parts: Vec<&str> = path.split('\\').collect();
        let name = parts.pop().unwrap();
        let mut dir = &mut root;
        for part in parts {
            let i = match dir.dirs.iter().position(|(n, _)| n == part) {
                Some(i) => i,
                None => {
                    dir.dirs.push((part.to_owned(), Dir::default()));
                    dir.dirs.len() - 1
                }
            };
            dir = &mut dir.dirs[i].1;
        }
        dir.files.push((format!("{name};1"), data.to_vec()));
    }

    // sectors: 0-15 system area, 16 PVD, 17 terminator, then the
    // directories (one sector each) and the files
    let mut image = vec![0u8; 18 * 2048];
    image[..sector0.len()].copy_from_slice(sector0);

    fn record(name: &[u8], sector: u32, size: u32, dir: bool) -> Vec<u8> {
        let mut len = 33 + name.len();
        if len % 2 == 1 {
            len += 1;
        }
        let mut r = vec![0u8; len];
        r[0] = len as u8;
        r[2..6].copy_from_slice(&sector.to_le_bytes());
        r[10..14].copy_from_slice(&size.to_le_bytes());
        r[25] = if dir { 2 } else { 0 };
        r[32] = name.len() as u8;
        r[33..33 + name.len()].copy_from_slice(name);
        r
    }

    // lay out: each directory gets a sector, then its files, recursively
    fn place(dir: &Dir, image: &mut Vec<u8>) -> u32 {
        let dir_sector = (image.len() / 2048) as u32;
        image.resize(image.len() + 2048, 0);
        let mut records = vec![
            record(&[0], dir_sector, 2048, true),
            record(&[1], dir_sector, 2048, true),
        ];
        for (name, data) in &dir.files {
            let sector = (image.len() / 2048) as u32;
            image.extend_from_slice(data);
            let pad = (2048 - image.len() % 2048) % 2048;
            image.resize(image.len() + pad, 0);
            records.push(record(name.as_bytes(), sector, data.len() as u32, false));
        }
        for (name, sub) in &dir.dirs {
            let sector = place(sub, image);
            records.push(record(name.as_bytes(), sector, 2048, true));
        }
        let mut at = dir_sector as usize * 2048;
        for r in records {
            image[at..at + r.len()].copy_from_slice(&r);
            at += r.len();
        }
        dir_sector
    }
    let root_sector = place(&root, &mut image);

    let pvd = &mut image[16 * 2048..17 * 2048];
    pvd[0] = 1;
    pvd[1..6].copy_from_slice(b"CD001");
    pvd[128..130].copy_from_slice(&2048u16.to_le_bytes());
    pvd[156] = 34;
    pvd[158..162].copy_from_slice(&root_sector.to_le_bytes());
    pvd[166..170].copy_from_slice(&2048u32.to_le_bytes());
    image[17 * 2048] = 255;
    image
}

/// `image` as raw 2352-byte sectors (`mode` 1 or 2) starting at sector
/// `lba`.
fn raw(image: &[u8], mode: u8, lba: u32) -> Vec<u8> {
    let bcd = |v: u32| ((v / 10) << 4 | (v % 10)) as u8;
    let mut out = Vec::with_capacity(image.len() / 2048 * 2352);
    for (i, sector) in image.chunks(2048).enumerate() {
        let msf = lba + i as u32 + 150;
        let mut s = vec![0u8; 2352];
        s[..12].copy_from_slice(&[0, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 0]);
        s[12] = bcd(msf / 75 / 60);
        s[13] = bcd(msf / 75 % 60);
        s[14] = bcd(msf % 75);
        s[15] = mode;
        let header = if mode == 2 { 24 } else { 16 };
        s[header..header + sector.len()].copy_from_slice(sector);
        out.extend_from_slice(&s);
    }
    out
}

fn psx_image() -> (Vec<u8>, Vec<u8>) {
    let mut exe = b"PS-X EXE".to_vec();
    exe.resize(2048 + 3000, 0x11);
    exe[28..32].copy_from_slice(&3000u32.to_le_bytes());
    // the file is larger than the executable
    exe.resize(8000, 0x22);
    let cnf = b"BOOT = cdrom:\\SLUS_123.45;1\r\nTCB = 4\r\n";
    let image = iso(&[("SYSTEM.CNF", cnf), ("SLUS_123.45", &exe)], &[]);
    let mut expected = b"SLUS_123.45".to_vec();
    expected.extend_from_slice(&exe[..2048 + 3000]);
    (image, expected)
}

/// The offset in `image` of the record called `name` in the directory at
/// `sector` (see [`iso`]).
fn find_record(image: &[u8], sector: u32, name: &[u8]) -> usize {
    let mut at = sector as usize * 2048;
    while image[at] != 0 {
        let len = usize::from(image[at + 32]);
        if &image[at + 33..at + 33 + len] == name {
            return at;
        }
        at += usize::from(image[at]);
    }
    panic!("no record {}", String::from_utf8_lossy(name));
}

fn record_sector(image: &[u8], record: usize) -> u32 {
    u32::from_le_bytes(image[record + 2..record + 6].try_into().unwrap())
}

#[test]
fn fm_towns_directory_loops_and_depth() {
    let dir = tempfile::tempdir().unwrap();
    let exp = pattern(3000, 7);
    let files: &[(&str, &[u8])] = &[("A\\GAME.EXP", exp.as_slice()), ("A\\B\\X.TXT", &b"x"[..])];
    let image = iso(files, &[]);
    let path = write(dir.path(), "plain.iso", &image);
    let expected = hash(FM_TOWNS, &path);
    assert!(expected.is_some());

    // Batocera bug fixed: A's "B" record points back to A (A\B\B\B...),
    // which overflowed the stack
    let root = u32::from_le_bytes(image[16 * 2048 + 158..16 * 2048 + 162].try_into().unwrap());
    let a = record_sector(&image, find_record(&image, root, b"A"));
    let b = find_record(&image, a, b"B");
    let mut looped = image.clone();
    looped[b + 2..b + 6].copy_from_slice(&a.to_le_bytes());
    let path = write(dir.path(), "loop.iso", &looped);
    assert_eq!(hash(FM_TOWNS, &path), expected);
    // pointing to the root
    looped[b + 2..b + 6].copy_from_slice(&root.to_le_bytes());
    let path = write(dir.path(), "root.iso", &looped);
    assert_eq!(hash(FM_TOWNS, &path), expected);

    // 64 levels are walked, not more
    let deep = |levels: usize| {
        let path = format!("{}GAME.EXP", "D\\".repeat(levels));
        let files: &[(&str, &[u8])] = &[(path.as_str(), exp.as_slice())];
        let file = write(dir.path(), "deep.iso", &iso(files, &[]));
        hash(FM_TOWNS, &file)
    };
    assert_eq!(deep(64), Some(md5_hex(&exp)));
    assert_eq!(deep(65), None);
}

#[test]
fn playstation_from_iso_bin_and_cue() {
    let dir = tempfile::tempdir().unwrap();
    let (image, expected) = psx_image();
    let expected = md5_hex(&expected);

    let path = write(dir.path(), "game.iso", &image);
    assert_eq!(hash(PLAYSTATION, &path), Some(expected.clone()));

    let bin = raw(&image, 2, 0);
    let path = write(dir.path(), "game.bin", &bin);
    assert_eq!(hash(PLAYSTATION, &path), Some(expected.clone()));

    // a cue sheet with an audio track after the data track
    write(dir.path(), "track 2.bin", &vec![0u8; 2352 * 10]);
    let cue = write(
        dir.path(),
        "game.cue",
        b"FILE \"game.bin\" BINARY\r\n  TRACK 01 MODE2/2352\r\n    INDEX 01 00:00:00\r\nFILE \"track 2.bin\" BINARY\r\n  TRACK 02 AUDIO\r\n    INDEX 00 00:00:00\r\n    INDEX 01 00:02:00\r\n",
    );
    assert_eq!(hash(PLAYSTATION, &cue), Some(expected.clone()));

    // from a zip holding the bin
    let zip = zip_bytes(&[("game.bin", &bin, true)], None);
    let path = write(dir.path(), "game.zip", &zip);
    assert_eq!(get_cheevos_hash(PLAYSTATION, &path, true), expected);

    // PS2: BOOT2 and an ELF
    let mut elf = b"\x7fELF".to_vec();
    elf.resize(5000, 3);
    let image = iso(
        &[
            (
                "SYSTEM.CNF",
                b"BOOT2 = cdrom0:\\SLES_500.00;1\nVER = 1.00\n",
            ),
            ("SLES_500.00", &elf),
        ],
        &[],
    );
    let path = write(dir.path(), "ps2.iso", &image);
    let mut expected = b"SLES_500.00".to_vec();
    expected.extend_from_slice(&elf);
    assert_eq!(hash(PLAYSTATION_2, &path), Some(md5_hex(&expected)));
}

#[test]
fn psp_param_sfo_and_eboot() {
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
    let path = write(dir.path(), "game.iso", &image);
    let mut expected = sfo.clone();
    expected.extend_from_slice(&eboot);
    assert_eq!(hash(PSP, &path), Some(md5_hex(&expected)));
    // a PBP is hashed whole
    let pbp = write(dir.path(), "game.pbp", &sfo);
    assert_eq!(hash(PSP, &pbp), Some(md5_hex(&sfo)));
}

#[test]
fn sega_cd_and_saturn_headers() {
    let dir = tempfile::tempdir().unwrap();
    let mut header = b"SEGADISCSYSTEM  ".to_vec();
    header.extend_from_slice(&pattern(600, 3));
    let image = iso(&[("A.BIN", b"x")], &header);
    let path = write(dir.path(), "game.iso", &image);
    assert_eq!(hash(SEGA_CD, &path), Some(md5_hex(&header[..512])));
    let bin = raw(&image, 1, 0);
    let path = write(dir.path(), "game.bin", &bin);
    assert_eq!(hash(SATURN, &path), Some(md5_hex(&header[..512])));

    let path = write(
        dir.path(),
        "other.iso",
        &iso(&[("A.BIN", b"x")], b"NOT SEGA"),
    );
    assert_eq!(hash(SEGA_CD, &path), None);
}

#[test]
fn pc_engine_cd_boot_program() {
    let dir = tempfile::tempdir().unwrap();
    // the data track: sector 1 holds the boot header
    let mut image = vec![0u8; 2048 * 6];
    let sector1 = &mut image[2048..4096];
    sector1[..4].copy_from_slice(&[0, 0, 2, 2]);
    sector1[32..55].copy_from_slice(b"PC Engine CD-ROM SYSTEM");
    sector1[106..128].copy_from_slice(b"TITLE OF THE GAME     ");
    image[4096..8192].copy_from_slice(&pattern(4096, 4));
    let bin = raw(&image, 1, 4);
    write(dir.path(), "data.bin", &bin);
    write(dir.path(), "audio.bin", &vec![0u8; 2352 * 4]);
    let cue = write(
        dir.path(),
        "game.cue",
        b"FILE \"audio.bin\" BINARY\n  TRACK 01 AUDIO\n    INDEX 01 00:00:00\nFILE \"data.bin\" BINARY\n  TRACK 02 MODE1/2352\n    INDEX 01 00:00:00\n",
    );
    let mut expected = b"TITLE OF THE GAME     ".to_vec();
    expected.extend_from_slice(&image[4096..8192]);
    assert_eq!(hash(PC_ENGINE_CD, &cue), Some(md5_hex(&expected)));
    // only cue sheets
    let iso = write(dir.path(), "data.iso", &image);
    assert_eq!(hash(PC_ENGINE_CD, &iso), None);
}

#[test]
fn neo_geo_cd_prg_files() {
    let dir = tempfile::tempdir().unwrap();
    let prg1 = pattern(3000, 1);
    let prg2 = pattern(100, 2);
    let image = iso(
        &[
            (
                "IPL.TXT",
                b"PROG.PRG,0,00000000\r\nFIX.FIX,0,00000000\r\nP2.PRG,0,0\r\n\x1a",
            ),
            ("PROG.PRG", &prg1),
            ("P2.PRG", &prg2),
        ],
        &[],
    );
    let path = write(dir.path(), "game.iso", &image);
    let mut expected = prg1.clone();
    expected.extend_from_slice(&prg2);
    assert_eq!(hash(NEO_GEO_CD, &path), Some(md5_hex(&expected)));
}

#[test]
fn three_do_launch_me() {
    let dir = tempfile::tempdir().unwrap();
    let mut image = vec![0u8; 2048 * 8];
    image[..7].copy_from_slice(&[0x01, 0x5A, 0x5A, 0x5A, 0x5A, 0x5A, 0x01]);
    image[0x4D..0x50].copy_from_slice(&[0, 0x08, 0x00]); // block size 2048
    image[0x65..0x68].copy_from_slice(&[0, 0, 2]); // root at block 2
    let dir_sector = &mut image[2 * 2048..3 * 2048];
    dir_sector[2..4].copy_from_slice(&[0xFF, 0xFF]);
    dir_sector[0x0D..0x10].copy_from_slice(&[0, 0, 0x14 + 0x48]);
    dir_sector[0x12..0x14].copy_from_slice(&[0, 0x14]);
    let entry = &mut dir_sector[0x14..0x14 + 0x48];
    entry[0x03] = 2;
    entry[0x0D..0x10].copy_from_slice(&[0, 0x08, 0x00]);
    entry[0x11..0x14].copy_from_slice(&[0, 0x0B, 0xB8]); // 3000 bytes
    entry[0x20..0x28].copy_from_slice(b"LaunchMe");
    entry[0x45..0x48].copy_from_slice(&[0, 0, 4]);
    let launch = pattern(3000, 9);
    image[4 * 2048..4 * 2048 + 3000].copy_from_slice(&launch);
    let path = write(dir.path(), "game.iso", &image);
    let mut expected = image[..132].to_vec();
    expected.extend_from_slice(&launch);
    assert_eq!(hash(THREEDO, &path), Some(md5_hex(&expected)));
}

#[test]
fn dreamcast_gdi() {
    let dir = tempfile::tempdir().unwrap();
    let mut ip = b"SEGA SEGAKATANA ".to_vec();
    ip.resize(96, b' ');
    ip.extend_from_slice(b"1ST_READ.BIN    ");
    ip.resize(256, b' ');
    let boot = pattern(5000, 7);
    // track 3 starts at LBA 45000: its ISO directory uses absolute sectors
    let image = iso(&[("1ST_READ.BIN", &boot)], &ip);
    let image = relocate(&image, 45000);
    write(dir.path(), "track01.bin", &vec![0u8; 2352 * 300]);
    write(dir.path(), "track03.bin", &raw(&image, 1, 45000));
    let gdi = write(
        dir.path(),
        "game.gdi",
        b"3\r\n1 0 4 2352 track01.bin 0\r\n2 450 0 2352 track02.raw 0\r\n3 45000 4 2352 track03.bin 0\r\n",
    );
    let mut expected = ip.clone();
    expected.extend_from_slice(&boot);
    assert_eq!(hash(DREAMCAST, &gdi), Some(md5_hex(&expected)));
}

/// Moves the sector numbers of an [`iso`] image's records by `lba` (as on
/// a track that does not start at sector 0).
fn relocate(image: &[u8], lba: u32) -> Vec<u8> {
    let mut image = image.to_vec();
    let root = u32::from_le_bytes(image[16 * 2048 + 158..16 * 2048 + 162].try_into().unwrap());
    image[16 * 2048 + 158..16 * 2048 + 162].copy_from_slice(&(root + lba).to_le_bytes());
    let at = root as usize * 2048;
    let mut i = at;
    while image[i] != 0 {
        let len = image[i] as usize;
        let s = u32::from_le_bytes(image[i + 2..i + 6].try_into().unwrap());
        image[i + 2..i + 6].copy_from_slice(&(s + lba).to_le_bytes());
        i += len;
    }
    image
}

#[test]
fn pc_fx_boot_header() {
    let dir = tempfile::tempdir().unwrap();
    let mut image = vec![0u8; 2048 * 6];
    image[..15].copy_from_slice(b"PC-FX:Hu_CD-ROM");
    let s1 = &mut image[2048..4096];
    s1[..32].copy_from_slice(b"GAME TITLE                      ");
    s1[32..36].copy_from_slice(&[3, 0, 0, 0]); // program at sector 3
    s1[36..40].copy_from_slice(&[2, 0, 0, 0]); // 2 sectors
    image[3 * 2048..5 * 2048].copy_from_slice(&pattern(4096, 5));
    write(dir.path(), "data.bin", &raw(&image, 1, 0));
    let cue = write(
        dir.path(),
        "game.cue",
        b"FILE \"data.bin\" BINARY\n  TRACK 01 MODE1/2352\n    INDEX 01 00:00:00\n",
    );
    let mut expected = image[2048..2048 + 128].to_vec();
    expected.extend_from_slice(&image[3 * 2048..5 * 2048]);
    assert_eq!(hash(PCFX, &cue), Some(md5_hex(&expected)));
}

#[test]
fn cue_sheet_tracks() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().display().to_string();
    // one file, two tracks: the second starts after the first's sectors
    write(dir.path(), "all.bin", &vec![0u8; 2352 * 400]);
    let cue = write(
        dir.path(),
        "all.cue",
        b"FILE \"all.bin\" BINARY\n  TRACK 01 MODE1/2352\n    INDEX 01 00:00:00\n  TRACK 02 AUDIO\n    INDEX 00 00:03:00\n    INDEX 01 00:05:00\n",
    );
    let mut d = disc::Disc::file(&cue);
    assert!(d.first_sector_of(2).is_some());
    assert_eq!(d.first_sector_of(2), Some(225 + 150));
    assert_eq!(d.first_sector_of(disc::FIRST_DATA), Some(0));
    assert_eq!(d.first_sector_of(disc::LAST), Some(375));
    assert_eq!(d.first_sector_of(3), None);
    assert!(Path::new(&format!("{base}/all.bin")).exists());
}
