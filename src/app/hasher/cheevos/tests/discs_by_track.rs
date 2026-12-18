//! Discs read track by track (`TrackSet`, a physical disc): what they are
//! ([`identify_disc`]) and their hashes, the same as their images'.

use super::*;

/// A disc in memory: each track's number, first stored sector, pregap,
/// mode and raw sectors.
struct Memory(Vec<(u32, i64, u32, &'static str, Vec<u8>)>);

struct Bytes<'a>(&'a [u8]);

impl Source for Bytes<'_> {
    fn len(&self) -> u64 {
        self.0.len() as u64
    }
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> usize {
        let start = usize::try_from(offset).map_or(self.0.len(), |o| o.min(self.0.len()));
        let n = buf.len().min(self.0.len() - start);
        buf[..n].copy_from_slice(&self.0[start..start + n]);
        n
    }
}

impl TrackSet for Memory {
    fn open_track(&mut self, track: u32) -> Option<(Box<dyn Source + '_>, i64, u32, &'static str)> {
        let data = |t: &(u32, i64, u32, &str, Vec<u8>)| t.3 != "AUDIO";
        let i = match track {
            FIRST_DATA => self.0.iter().position(data),
            LAST => self.0.len().checked_sub(1),
            LARGEST => (0..self.0.len())
                .filter(|&i| data(&self.0[i]))
                .max_by_key(|&i| (self.0[i].4.len(), std::cmp::Reverse(i))),
            FIRST_OF_SECOND_SESSION => None,
            n => self.0.iter().position(|t| t.0 == n),
        }?;
        let (_, lba, pregap, mode, bytes) = &self.0[i];
        Some((Box::new(Bytes(bytes)), *lba, *pregap, mode))
    }
}

fn one_track(image: &[u8], mode: u8) -> Memory {
    let cue = if mode == 2 {
        "MODE2/2352"
    } else {
        "MODE1/2352"
    };
    Memory(vec![(1, 0, 0, cue, raw(image, mode, 0))])
}

#[test]
fn playstation_serial_title_and_hash() {
    let dir = tempfile::tempdir().unwrap();
    let (mut image, _) = psx_image();
    image[16 * 2048 + 8..16 * 2048 + 19].copy_from_slice(b"PLAYSTATION");
    image[16 * 2048 + 40..16 * 2048 + 50].copy_from_slice(b"SLUS_12345");
    let bin = raw(&image, 2, 0);
    write(dir.path(), "game.bin", &bin);
    let cue = write(
        dir.path(),
        "game.cue",
        b"FILE \"game.bin\" BINARY\n  TRACK 01 MODE2/2352\n    INDEX 01 00:00:00\n",
    );
    let id = identify_disc(&mut one_track(&image, 2)).unwrap();
    assert_eq!(id.console, PLAYSTATION);
    assert_eq!(id.serial.as_deref(), Some("SLUS-12345"));
    assert_eq!(id.label.as_deref(), Some("SLUS_12345"));
    assert_eq!(id.hash, hash(PLAYSTATION, &cue));
    assert!(id.hash.is_some());
}

#[test]
fn playstation_2_and_unknown_discs_are_not_identified() {
    let cnf = b"BOOT2 = cdrom0:\\SLUS_200.62;1\r\n";
    let image = iso(&[("SYSTEM.CNF", cnf), ("SLUS_200.62", b"\x7fELF")], &[]);
    assert_eq!(identify_disc(&mut one_track(&image, 2)), None);
    let image = iso(&[("README.TXT", b"hello")], &[]);
    assert_eq!(identify_disc(&mut one_track(&image, 1)), None);
    // audio only
    let mut audio = Memory(vec![(1, 0, 0, "AUDIO", vec![0u8; 2352 * 40])]);
    assert_eq!(identify_disc(&mut audio), None);
    assert_eq!(identify_disc(&mut Memory(vec![])), None);
}

#[test]
fn sega_headers_carry_serial_and_title() {
    let mut header = vec![b' '; 0x200];
    header[..16].copy_from_slice(b"SEGADISCSYSTEM  ");
    header[0x120..0x12A].copy_from_slice(b"SONIC CD J");
    header[0x150..0x15F].copy_from_slice(b"SONIC THE HEDGE");
    header[0x180..0x18E].copy_from_slice(b"GM MK-4407 -00");
    let image = iso(&[("A.BIN", b"x")], &header);
    let id = identify_disc(&mut one_track(&image, 1)).unwrap();
    assert_eq!(id.console, SEGA_CD);
    assert_eq!(id.serial.as_deref(), Some("GM MK-4407 -00"));
    assert_eq!(id.label.as_deref(), Some("SONIC THE HEDGE"));
    assert_eq!(id.hash, Some(md5_hex(&header[..512])));

    let mut header = vec![0u8; 0x200];
    header[..16].copy_from_slice(b"SEGA SEGASATURN ");
    header[0x20..0x2A].copy_from_slice(b"T-12705H  ");
    header[0x60..0x6C].copy_from_slice(b"NIGHTS INTO ");
    let image = iso(&[("A.BIN", b"x")], &header);
    let id = identify_disc(&mut one_track(&image, 1)).unwrap();
    assert_eq!(id.console, SATURN);
    assert_eq!(id.serial.as_deref(), Some("T-12705H"));
    assert_eq!(id.label.as_deref(), Some("NIGHTS INTO"));
}

#[test]
fn nec_discs() {
    // PC Engine CD: an audio track, then the data track
    let mut image = vec![0u8; 2048 * 6];
    let sector1 = &mut image[2048..4096];
    sector1[..4].copy_from_slice(&[0, 0, 2, 2]);
    sector1[32..55].copy_from_slice(b"PC Engine CD-ROM SYSTEM");
    sector1[106..128].copy_from_slice(b"TITLE OF THE GAME     ");
    image[4096..8192].copy_from_slice(&pattern(4096, 4));
    let mut disc = Memory(vec![
        (1, 0, 0, "AUDIO", vec![0u8; 2352 * 4]),
        (2, 4, 0, "MODE1/2352", raw(&image, 1, 4)),
    ]);
    let id = identify_disc(&mut disc).unwrap();
    assert_eq!(id.console, PC_ENGINE_CD);
    assert_eq!(id.label.as_deref(), Some("TITLE OF THE GAME"));
    let mut expected = b"TITLE OF THE GAME     ".to_vec();
    expected.extend_from_slice(&image[4096..8192]);
    assert_eq!(id.hash, Some(md5_hex(&expected)));

    // PC-FX
    let mut image = vec![0u8; 2048 * 6];
    image[..15].copy_from_slice(b"PC-FX:Hu_CD-ROM");
    let s1 = &mut image[2048..4096];
    s1[32..36].copy_from_slice(&[3, 0, 0, 0]);
    s1[36..40].copy_from_slice(&[2, 0, 0, 0]);
    let id = identify_disc(&mut one_track(&image, 1)).unwrap();
    assert_eq!(id.console, PCFX);
    assert!(id.hash.is_some());
}

#[test]
fn neo_geo_cd_three_do_and_cd_i() {
    let image = iso(
        &[
            ("IPL.TXT", b"PROG.PRG,0,0\r\n\x1a"),
            ("PROG.PRG", &pattern(300, 1)),
        ],
        &[],
    );
    let id = identify_disc(&mut one_track(&image, 1)).unwrap();
    assert_eq!(id.console, NEO_GEO_CD);
    assert_eq!(id.hash, Some(md5_hex(&pattern(300, 1))));

    // 3DO: a volume without `LaunchMe` (no hash), then a broken one
    // whose directory never ends
    let mut image = vec![0u8; 2048 * 4];
    image[..7].copy_from_slice(&[0x01, 0x5A, 0x5A, 0x5A, 0x5A, 0x5A, 0x01]);
    image[0x28..0x2E].copy_from_slice(b"CD-ROM");
    image[0x4D..0x50].copy_from_slice(&[0, 0x08, 0x00]);
    image[0x65..0x68].copy_from_slice(&[0, 0, 2]);
    image[2 * 2048 + 2..2 * 2048 + 4].copy_from_slice(&[0xFF, 0xFF]);
    let id = identify_disc(&mut one_track(&image, 1)).unwrap();
    assert_eq!((id.console, id.label.as_deref()), (THREEDO, Some("CD-ROM")));
    assert_eq!(id.hash, None);
    image[0x4D..0x50].fill(0);
    let id = identify_disc(&mut one_track(&image, 1)).unwrap();
    assert_eq!((id.console, id.hash), (THREEDO, None));

    let mut image = vec![0u8; 2048 * 18];
    image[16 * 2048 + 1..16 * 2048 + 6].copy_from_slice(b"CD-I ");
    image[16 * 2048 + 40..16 * 2048 + 46].copy_from_slice(b"HOTELM");
    let id = identify_disc(&mut one_track(&image, 2)).unwrap();
    assert_eq!((id.console, id.label.as_deref()), (CDI, Some("HOTELM")));
    assert_eq!((id.serial, id.hash), (None, None));
}
