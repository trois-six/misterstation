//! CHD images: a disc hashes the same as a CHD image as it does as cue
//! sheets, GDI files, bin and ISO files (whose hashes were checked against
//! rcheevos), whatever the codecs. The images are written by the `chd`
//! crate's encoder, as `chdman createcd` / `createdvd` would.

use std::ffi::CString;
use std::fs::File;
use std::io::Write;
use std::path::Path;

use ::chd::header::CodecType;
use ::chd::map::{CompressionTypeV5, MapEntry};
use ::chd::metadata::KnownMetadata;
use ::chd::write::{ChdWriteOptions, ChdWriter};

use super::super::chd::ChdImage;
use super::*;

/// A track of a CHD image to write.
struct Track<'a> {
    /// `TYPE:` (`MODE1_RAW`, `MODE2_RAW`, `MODE1`, `AUDIO`).
    kind: &'a str,
    /// The track's sectors as a bin file holds them (2048 bytes for
    /// `MODE1`, 2352 otherwise; audio little-endian).
    sectors: &'a [u8],
    /// The pregap frames stored at the start of `sectors`.
    pregap: u32,
}

/// The codec sets of the tests: uncompressed, each CD codec alone, and
/// chdman's default for CDs (LZMA, Deflate, FLAC).
const CODECS: &[&[CodecType]] = &[
    &[],
    &[CodecType::ZLibCdV5],
    &[CodecType::LzmaCdV5],
    &[CodecType::ZstdCdV5],
    &[CodecType::FlacCdV5],
    &[
        CodecType::LzmaCdV5,
        CodecType::ZLibCdV5,
        CodecType::FlacCdV5,
    ],
];

fn with_codecs(options: ChdWriteOptions, codecs: &[CodecType]) -> ChdWriteOptions {
    match *codecs {
        [] => options.compression(&[] as &[CodecType; 0]),
        [a] => options.compression(&[a]),
        [a, b] => options.compression(&[a, b]),
        [a, b, c] => options.compression(&[a, b, c]),
        [a, b, c, d] => options.compression(&[a, b, c, d]),
        _ => unreachable!(),
    }
}

fn codec_name(codecs: &[CodecType]) -> String {
    format!("{codecs:?}")
}

/// Writes a CD (or GD-ROM) CHD image of `tracks`.
fn write_cd_chd(
    dir: &Path,
    name: &str,
    tracks: &[Track<'_>],
    codecs: &[CodecType],
    gd_rom: bool,
) -> String {
    let path = dir.join(name);
    let options = with_codecs(ChdWriteOptions::cd(), codecs);
    let mut chd = ChdWriter::new(File::create(&path).unwrap(), options).unwrap();
    for (i, track) in tracks.iter().enumerate() {
        let size = if track.kind == "MODE1" { 2048 } else { 2352 };
        let frames = track.sectors.len() / size;
        let text = if gd_rom {
            format!(
                "TRACK:{} TYPE:{} SUBTYPE:NONE FRAMES:{frames} PAD:{} PREGAP:{} PGTYPE:{} PGSUB:NONE POSTGAP:0",
                i + 1,
                track.kind,
                frames.next_multiple_of(4) - frames,
                track.pregap,
                track.kind,
            )
        } else {
            format!(
                "TRACK:{} TYPE:{} SUBTYPE:NONE FRAMES:{frames} PREGAP:{} PGTYPE:{} PGSUB:NONE POSTGAP:0",
                i + 1,
                track.kind,
                track.pregap,
                track.kind,
            )
        };
        let tag = if gd_rom {
            KnownMetadata::GdRomTrack
        } else {
            KnownMetadata::CdRomTrack2
        };
        let text = CString::new(text).unwrap();
        chd.add_metadata(tag, text.as_c_str(), true).unwrap();
    }
    for track in tracks {
        let size = if track.kind == "MODE1" { 2048 } else { 2352 };
        let frames = track.sectors.len() / size;
        for sector in track.sectors.chunks(size) {
            let mut frame = [0u8; 2448];
            frame[..size].copy_from_slice(sector);
            if track.kind == "AUDIO" {
                // CHD audio samples are big-endian
                for pair in frame[..2352].as_chunks_mut::<2>().0 {
                    pair.swap(0, 1);
                }
            }
            chd.write_all(&frame).unwrap();
        }
        // tracks are padded to a multiple of 4 frames
        for _ in frames..frames.next_multiple_of(4) {
            chd.write_all(&[0u8; 2448]).unwrap();
        }
    }
    chd.finish().unwrap();
    path.to_str().unwrap().to_owned()
}

/// Writes a DVD CHD image of `iso`.
fn write_dvd_chd(dir: &Path, name: &str, iso: &[u8], codecs: &[CodecType]) -> String {
    let path = dir.join(name);
    let options = with_codecs(ChdWriteOptions::dvd(), codecs);
    let mut chd = ChdWriter::new(File::create(&path).unwrap(), options).unwrap();
    chd.add_metadata(u32::from_be_bytes(*b"DVD "), c"", true)
        .unwrap();
    chd.write_all(iso).unwrap();
    chd.finish().unwrap();
    path.to_str().unwrap().to_owned()
}

/// The compression types of the hunks of the CHD image at `path`.
fn hunk_types(path: &str) -> Vec<u8> {
    let chd = ::chd::Chd::open(File::open(path).unwrap(), None).unwrap();
    (0..chd.header().hunk_count() as usize)
        .map(|i| match chd.map().get_entry(i) {
            Some(MapEntry::V5Compressed(e)) => e.hunk_type().unwrap() as u8,
            Some(MapEntry::V5Uncompressed(_)) => CompressionTypeV5::CompressionNone as u8,
            _ => panic!("not a V5 image"),
        })
        .collect()
}

/// Checks that some hunk of `path` is compressed with its first codec
/// (when it has one).
fn assert_codec_used(path: &str, codecs: &[CodecType]) {
    if codecs.is_empty() {
        return;
    }
    let types = hunk_types(path);
    assert!(
        types.contains(&(CompressionTypeV5::CompressionType0 as u8)),
        "{} not used: {types:?}",
        codec_name(codecs)
    );
}

/// The ECC tables of CD sectors (GF(2^8), polynomial 0x11D).
fn ecc_tables() -> ([u8; 256], [u8; 256]) {
    let mut forward = [0u8; 256];
    let mut backward = [0u8; 256];
    for i in 0..256usize {
        let j = (i << 1) ^ if i & 0x80 != 0 { 0x11D } else { 0 };
        forward[i] = j as u8;
        backward[i ^ j] = i as u8;
    }
    (forward, backward)
}

/// Writes the P and Q parity of a mode 1 raw sector (ECMA-130), so that
/// the CD codecs strip its sync pattern and ECC.
fn generate_ecc(sector: &mut [u8]) {
    let (forward, backward) = ecc_tables();
    let mut block = |major_count: usize,
                     minor_count: usize,
                     major_mult: usize,
                     minor_inc: usize,
                     dest: usize| {
        let size = major_count * minor_count;
        let mut parity = vec![0u8; major_count * 2];
        for major in 0..major_count {
            let mut index = (major >> 1) * major_mult + (major & 1);
            let (mut a, mut b) = (0u8, 0u8);
            for _ in 0..minor_count {
                let byte = sector[12 + index];
                index += minor_inc;
                if index >= size {
                    index -= size;
                }
                a ^= byte;
                b ^= byte;
                a = forward[a as usize];
            }
            a = backward[(forward[a as usize] ^ b) as usize];
            parity[major] = a;
            parity[major + major_count] = a ^ b;
        }
        sector[dest..dest + parity.len()].copy_from_slice(&parity);
    };
    // P, then Q (which covers P)
    block(86, 24, 2, 86, 0x81C);
    block(52, 43, 86, 88, 0x8C8);
}

/// `image` as raw mode 1 sectors from `lba`, with their ECC.
fn raw_with_ecc(image: &[u8], lba: u32) -> Vec<u8> {
    let mut sectors = raw(image, 1, lba);
    for sector in sectors.chunks_mut(2352) {
        generate_ecc(sector);
    }
    sectors
}

#[test]
fn playstation_chd_hashes_as_its_bin() {
    let dir = tempfile::tempdir().unwrap();
    let (image, _) = psx_image();
    let bin = raw(&image, 2, 0);
    let bin_path = write(dir.path(), "game.bin", &bin);
    let expected = hash(PLAYSTATION, &bin_path).unwrap();
    // a second, audio, track after the data track
    let audio = pattern(2352 * 3, 9);
    for codecs in CODECS {
        let chd = write_cd_chd(
            dir.path(),
            "game.chd",
            &[
                Track {
                    kind: "MODE2_RAW",
                    sectors: &bin,
                    pregap: 0,
                },
                Track {
                    kind: "AUDIO",
                    sectors: &audio,
                    pregap: 0,
                },
            ],
            codecs,
            false,
        );
        assert_eq!(
            hash(PLAYSTATION, &chd),
            Some(expected.clone()),
            "{}",
            codec_name(codecs)
        );
        assert_eq!(get_cheevos_hash(PLAYSTATION, &chd, true), expected);
        // a playlist of CHD images
        let m3u = write(dir.path(), "game.m3u", b"game.chd\n");
        assert_eq!(hash(PLAYSTATION, &m3u), Some(expected.clone()));
    }
}

#[test]
fn sega_cd_chd_with_regenerated_sync_and_ecc() {
    let dir = tempfile::tempdir().unwrap();
    let mut header = b"SEGADISCSYSTEM  ".to_vec();
    header.extend_from_slice(&pattern(600, 3));
    let image = iso(&[("A.BIN", &pattern(9000, 4))], &header);
    let bin = raw_with_ecc(&image, 0);
    let bin_path = write(dir.path(), "game.bin", &bin);
    let expected = hash(SEGA_CD, &bin_path).unwrap();
    assert_eq!(expected, md5_hex(&header[..512]));
    for codecs in CODECS {
        let chd = write_cd_chd(
            dir.path(),
            "game.chd",
            &[Track {
                kind: "MODE1_RAW",
                sectors: &bin,
                pregap: 0,
            }],
            codecs,
            false,
        );
        assert_eq!(
            hash(SEGA_CD, &chd),
            Some(expected.clone()),
            "{}",
            codec_name(codecs)
        );
        assert_eq!(hash(SATURN, &chd), Some(expected.clone()));
        if codecs.first() == Some(&CodecType::ZLibCdV5) {
            // the codec stripped the sync patterns and ECC of the hunk
            // (its first byte flags the frames to regenerate)
            let mut chd = ::chd::Chd::open(File::open(&chd).unwrap(), None).unwrap();
            let mut compressed = Vec::new();
            chd.hunk(0).unwrap().read_raw_in(&mut compressed).unwrap();
            assert_eq!(compressed[0], 0xFF);
        }
    }
}

#[test]
fn cooked_tracks_and_dvd_images() {
    let dir = tempfile::tempdir().unwrap();
    // a 2048-byte (MODE1) track: the 3DO's Opera file system, the PS2's
    // ISO 9660
    let mut elf = b"\x7fELF".to_vec();
    elf.resize(70_000, 3);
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
    let iso_path = write(dir.path(), "ps2.iso", &image);
    let expected = hash(PLAYSTATION_2, &iso_path).unwrap();
    for codecs in CODECS {
        let chd = write_cd_chd(
            dir.path(),
            "ps2.chd",
            &[Track {
                kind: "MODE1",
                sectors: &image,
                pregap: 0,
            }],
            codecs,
            false,
        );
        assert_eq!(
            hash(PLAYSTATION_2, &chd),
            Some(expected.clone()),
            "{}",
            codec_name(codecs)
        );
    }

    // DVD images (chdman createdvd): the plain codecs
    let dvd_codecs: &[&[CodecType]] = &[
        &[],
        &[CodecType::LzmaV5],
        &[CodecType::ZLibV5],
        &[CodecType::ZstdV5],
        &[CodecType::HuffV5],
        &[
            CodecType::LzmaV5,
            CodecType::ZLibV5,
            CodecType::HuffV5,
            CodecType::FlacV5,
        ],
    ];
    for codecs in dvd_codecs {
        let chd = write_dvd_chd(dir.path(), "dvd.chd", &image, codecs);
        assert_codec_used(&chd, codecs);
        assert_eq!(
            hash(PLAYSTATION_2, &chd),
            Some(expected.clone()),
            "{}",
            codec_name(codecs)
        );
    }

    // PSP UMD images
    let sfo = pattern(700, 1);
    let eboot = pattern(9000, 2);
    let umd = iso(
        &[
            ("PSP_GAME\\PARAM.SFO", &sfo),
            ("PSP_GAME\\SYSDIR\\EBOOT.BIN", &eboot),
        ],
        &[],
    );
    let chd = write_dvd_chd(dir.path(), "umd.chd", &umd, &[CodecType::LzmaV5]);
    let iso_path = write(dir.path(), "umd.iso", &umd);
    assert_eq!(hash(PSP, &chd), hash(PSP, &iso_path));
    assert!(hash(PSP, &chd).is_some());
}

#[test]
fn pc_engine_cd_chd_after_an_audio_track() {
    let dir = tempfile::tempdir().unwrap();
    let mut image = vec![0u8; 2048 * 6];
    let sector1 = &mut image[2048..4096];
    sector1[..4].copy_from_slice(&[0, 0, 2, 2]);
    sector1[32..55].copy_from_slice(b"PC Engine CD-ROM SYSTEM");
    sector1[106..128].copy_from_slice(b"TITLE OF THE GAME     ");
    image[4096..8192].copy_from_slice(&pattern(4096, 4));
    // the audio track is 6 frames: the data track's CHD frames are padded
    let audio = pattern(2352 * 6, 1);
    let data = raw(&image, 1, 6);
    write(dir.path(), "audio.bin", &audio);
    write(dir.path(), "data.bin", &data);
    let cue = write(
        dir.path(),
        "game.cue",
        b"FILE \"audio.bin\" BINARY\n  TRACK 01 AUDIO\n    INDEX 01 00:00:00\nFILE \"data.bin\" BINARY\n  TRACK 02 MODE1/2352\n    INDEX 01 00:00:00\n",
    );
    let expected = hash(PC_ENGINE_CD, &cue).unwrap();
    for codecs in CODECS {
        let chd = write_cd_chd(
            dir.path(),
            "game.chd",
            &[
                Track {
                    kind: "AUDIO",
                    sectors: &audio,
                    pregap: 0,
                },
                Track {
                    kind: "MODE1_RAW",
                    sectors: &data,
                    pregap: 0,
                },
            ],
            codecs,
            false,
        );
        assert_eq!(
            hash(PC_ENGINE_CD, &chd),
            Some(expected.clone()),
            "{}",
            codec_name(codecs)
        );

        // the audio track reads back as the bin's (little-endian) samples
        let mut image = ChdImage::open(&chd).unwrap();
        let (mut track, lba, pregap, mode) = image.open_track(1).unwrap();
        assert_eq!((lba, pregap, mode), (0, 0, "AUDIO"));
        let mut read = vec![0u8; audio.len() + 100];
        assert_eq!(track.read_at(0, &mut read), audio.len());
        assert_eq!(&read[..audio.len()], &audio[..]);
        // and from an odd offset across frames
        let mut part = vec![0u8; 3001];
        assert_eq!(track.read_at(2001, &mut part), 3001);
        assert_eq!(&part[..], &audio[2001..5002]);
        let (_, lba, _, mode) = image.open_track(2).unwrap();
        assert_eq!((lba, mode), (6, "MODE1/2352"));
    }
}

/// A smooth stereo signal (FLAC compresses it).
fn audio_samples(frames: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(frames * 2352);
    for i in 0..frames * 588 {
        let v = ((i as f32 * 0.05).sin() * 8000.0) as i16;
        out.extend_from_slice(&v.to_le_bytes());
        out.extend_from_slice(&(v / 2).to_le_bytes());
    }
    out
}

#[test]
fn flac_audio_tracks_read_back() {
    let dir = tempfile::tempdir().unwrap();
    let audio = audio_samples(16);
    let codecs = [CodecType::FlacCdV5];
    let chd = write_cd_chd(
        dir.path(),
        "music.chd",
        &[Track {
            kind: "AUDIO",
            sectors: &audio,
            pregap: 0,
        }],
        &codecs,
        false,
    );
    assert_codec_used(&chd, &codecs);
    let mut image = ChdImage::open(&chd).unwrap();
    let (mut track, ..) = image.open_track(1).unwrap();
    let mut read = vec![0u8; audio.len()];
    assert_eq!(track.read_at(0, &mut read), audio.len());
    assert_eq!(read, audio);
}

#[test]
fn compressed_data_tracks_use_their_codec() {
    let dir = tempfile::tempdir().unwrap();
    // compressible data: an ISO of mostly zeroes and patterns
    let image = iso(&[("A.BIN", &vec![7u8; 40_000])], b"SEGADISCSYSTEM  ");
    let bin = raw_with_ecc(&image, 0);
    for codecs in &CODECS[1..4] {
        let chd = write_cd_chd(
            dir.path(),
            "game.chd",
            &[Track {
                kind: "MODE1_RAW",
                sectors: &bin,
                pregap: 0,
            }],
            codecs,
            false,
        );
        assert_codec_used(&chd, codecs);
        let mut image = ChdImage::open(&chd).unwrap();
        let (mut track, ..) = image.open_track(1).unwrap();
        let mut read = vec![0u8; bin.len()];
        assert_eq!(track.read_at(0, &mut read), bin.len());
        // sync patterns, headers and ECC restored: the bin's bytes
        assert!(read == bin, "{}", codec_name(codecs));
    }
}

#[test]
fn dreamcast_gd_rom_chd() {
    let dir = tempfile::tempdir().unwrap();
    let mut ip = b"SEGA SEGAKATANA ".to_vec();
    ip.resize(96, b' ');
    ip.extend_from_slice(b"1ST_READ.BIN    ");
    ip.resize(256, b' ');
    let boot = pattern(5000, 7);
    let image = relocate(&iso(&[("1ST_READ.BIN", &boot)], &ip), 45000);
    let track1 = raw(&iso(&[("README.TXT", b"x")], &[]), 1, 0);
    let track3 = raw(&image, 1, 45000);
    write(dir.path(), "track01.bin", &track1);
    write(dir.path(), "track03.bin", &track3);
    let gdi = write(
        dir.path(),
        "game.gdi",
        format!(
            "3\r\n1 0 4 2352 track01.bin 0\r\n2 {} 0 2352 track02.raw 0\r\n3 45000 4 2352 track03.bin 0\r\n",
            track1.len() / 2352 + 150
        )
        .as_bytes(),
    );
    let expected = hash(DREAMCAST, &gdi).unwrap();
    let mut expected_stream = ip.clone();
    expected_stream.extend_from_slice(&boot);
    assert_eq!(expected, md5_hex(&expected_stream));
    let audio = pattern(2352 * 300, 5);
    for codecs in CODECS {
        let chd = write_cd_chd(
            dir.path(),
            "game.chd",
            &[
                Track {
                    kind: "MODE1_RAW",
                    sectors: &track1,
                    pregap: 0,
                },
                Track {
                    kind: "AUDIO",
                    sectors: &audio,
                    pregap: 150,
                },
                Track {
                    kind: "MODE1_RAW",
                    sectors: &track3,
                    pregap: 0,
                },
            ],
            codecs,
            true,
        );
        assert_eq!(
            hash(DREAMCAST, &chd),
            Some(expected.clone()),
            "{}",
            codec_name(codecs)
        );
    }
}

#[test]
fn pc_fx_neo_geo_cd_and_3do_chd() {
    let dir = tempfile::tempdir().unwrap();
    let mut pcfx = vec![0u8; 2048 * 6];
    pcfx[..15].copy_from_slice(b"PC-FX:Hu_CD-ROM");
    let s1 = &mut pcfx[2048..4096];
    s1[..32].copy_from_slice(b"GAME TITLE                      ");
    s1[32..36].copy_from_slice(&[3, 0, 0, 0]);
    s1[36..40].copy_from_slice(&[2, 0, 0, 0]);
    pcfx[3 * 2048..5 * 2048].copy_from_slice(&pattern(4096, 5));

    let neogeo = iso(
        &[
            ("IPL.TXT", b"PROG.PRG,0,00000000\r\n\x1a"),
            ("PROG.PRG", &pattern(3000, 1)),
        ],
        &[],
    );

    let mut opera = vec![0u8; 2048 * 8];
    opera[..7].copy_from_slice(&[0x01, 0x5A, 0x5A, 0x5A, 0x5A, 0x5A, 0x01]);
    opera[0x4D..0x50].copy_from_slice(&[0, 0x08, 0x00]);
    opera[0x65..0x68].copy_from_slice(&[0, 0, 2]);
    let dir_sector = &mut opera[2 * 2048..3 * 2048];
    dir_sector[2..4].copy_from_slice(&[0xFF, 0xFF]);
    dir_sector[0x0D..0x10].copy_from_slice(&[0, 0, 0x14 + 0x48]);
    dir_sector[0x12..0x14].copy_from_slice(&[0, 0x14]);
    let entry = &mut dir_sector[0x14..0x14 + 0x48];
    entry[0x03] = 2;
    entry[0x0D..0x10].copy_from_slice(&[0, 0x08, 0x00]);
    entry[0x11..0x14].copy_from_slice(&[0, 0x0B, 0xB8]);
    entry[0x20..0x28].copy_from_slice(b"LaunchMe");
    entry[0x45..0x48].copy_from_slice(&[0, 0, 4]);
    opera[4 * 2048..4 * 2048 + 3000].copy_from_slice(&pattern(3000, 9));

    for (console, image) in [(PCFX, &pcfx), (NEO_GEO_CD, &neogeo), (THREEDO, &opera)] {
        let bin = raw(image, 1, 0);
        write(dir.path(), "data.bin", &bin);
        let cue = write(
            dir.path(),
            "game.cue",
            b"FILE \"data.bin\" BINARY\n  TRACK 01 MODE1/2352\n    INDEX 01 00:00:00\n",
        );
        let expected = hash(console, &cue);
        assert!(expected.is_some(), "{console}");
        let chd = write_cd_chd(
            dir.path(),
            "game.chd",
            &[Track {
                kind: "MODE1_RAW",
                sectors: &bin,
                pregap: 0,
            }],
            &[
                CodecType::LzmaCdV5,
                CodecType::ZLibCdV5,
                CodecType::FlacCdV5,
            ],
            false,
        );
        assert_eq!(hash(console, &chd), expected, "{console}");
    }
}

#[test]
fn chd_tracks_and_sessions() {
    let dir = tempfile::tempdir().unwrap();
    let data = raw(&iso(&[("A.BIN", b"x")], &[]), 1, 5);
    let audio = pattern(2352 * 5, 2);
    let chd = write_cd_chd(
        dir.path(),
        "game.chd",
        &[
            Track {
                kind: "AUDIO",
                sectors: &audio,
                pregap: 0,
            },
            Track {
                kind: "MODE1_RAW",
                sectors: &data,
                pregap: 0,
            },
            Track {
                kind: "AUDIO",
                sectors: &audio,
                pregap: 2,
            },
        ],
        &[],
        false,
    );
    let mut d = disc::Disc::file(&chd);
    assert_eq!(d.first_sector_of(disc::FIRST_DATA), Some(5));
    assert_eq!(d.first_sector_of(disc::LARGEST), Some(5));
    // the stored pregap precedes the track's first sector
    let after_data = 5 + data.len() as u32 / 2352;
    assert_eq!(d.first_sector_of(disc::LAST), Some(after_data + 2));
    assert_eq!(d.first_sector_of(3), Some(after_data + 2));
    assert_eq!(d.first_sector_of(4), None);
    // CHD images do not describe sessions (no Jaguar CD hash)
    assert_eq!(d.first_sector_of(disc::FIRST_OF_SECOND_SESSION), None);
    assert_eq!(hash(ATARI_JAGUAR_CD, &chd), None);
}
