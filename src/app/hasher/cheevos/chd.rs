//! CHD images (MAME's "Compressed Hunks of Data") for the RetroAchievements
//! hash: their tracks read as the raw tracks of a cue sheet, so a disc
//! hashes the same as a CHD or as a cue/bin.
//!
//! rcheevos leaves CHD images to its client's CD reader (RetroArch's
//! `rc_hash_handle_chd_*` on libretro-common's `chdstream`); this is that
//! reader, on the `chd` crate (chd-rs, BSD-3-Clause, pure Rust: CD codecs
//! `cdlz` (LZMA), `cdzl` (Deflate), `cdfl` (FLAC) and `cdzs` (Zstandard),
//! and the plain codecs of DVD images).
//!
//! * The tracks come from the CD-ROM track metadata (`CHT2`, `CHTR`), the
//!   GD-ROM one (`CHGD`), or a DVD image's (`DVD `, one 2048-byte track).
//!   In the CHD, each track's frames (its stored pregap included) follow
//!   the previous track's, padded to a multiple of 4 frames; a frame is a
//!   unit of the hunks (2352 bytes of sector and 96 of subcode for a CD).
//! * A track is read as a raw track file of its sector size (2352, 2336
//!   or 2048 bytes), so the cue/bin rules apply unchanged (sector size,
//!   header and first sector from the sync pattern and the sector
//!   header). The decoder restores the sync pattern and ECC that CD
//!   codecs strip (`want_raw_data_sector`); subcode is not decoded.
//!   Audio samples, big-endian in a CHD, are swapped back to the bin's
//!   little-endian order.
//! * Disc sectors: a virtual pregap (not stored, `PGTYPE:V...`) and a
//!   postgap take sectors on the disc but not in the CHD; a GD-ROM's
//!   high-density area (track 3) starts at sector 45000.
//!
//! # Cost
//!
//! Nothing unless a `.chd` file is hashed (on the hasher's worker
//! thread). Opening reads the header and the hunk map, decoded whole by
//! the crate (12 bytes per hunk: about 450 KB for a 700 MB CD, freed with
//! the image), and the track metadata (a few hundred bytes). One hunk is
//! decoded at a time (8 frames, 19 584 bytes for a CD) into one buffer;
//! a disc hash reads a few sectors and the boot file, so a few hunks.

use std::fs::File;
use std::io::Seek;

use super::Source;
use super::disc::{FIRST_DATA, FIRST_OF_SECOND_SESSION, LARGEST, LAST};

/// A CHD metadata tag (`CHT2`...), as the crate reads them.
const fn tag(name: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*name)
}

/// `CDROM_TRACK_METADATA2_TAG`: `TRACK:%d TYPE:%s SUBTYPE:%s FRAMES:%d
/// PREGAP:%d PGTYPE:%s PGSUB:%s POSTGAP:%d`.
const CD_TRACK_2: u32 = tag(b"CHT2");
/// `CDROM_TRACK_METADATA_TAG`: `TRACK:%d TYPE:%s SUBTYPE:%s FRAMES:%d`.
const CD_TRACK: u32 = tag(b"CHTR");
/// `GDROM_TRACK_METADATA_TAG`: as `CHT2`, with `PAD:%d`.
const GD_TRACK: u32 = tag(b"CHGD");
/// `DVD_METADATA_TAG`: a DVD image (2048-byte sectors).
const DVD: u32 = tag(b"DVD ");
/// The legacy binary CD and GD-ROM tables of version 3 images.
const LEGACY_CD: u32 = tag(b"CHCD");
const LEGACY_GD: u32 = tag(b"CHGT");

/// The largest hunk accepted: MAME creates none of 16 MiB or more
/// (`chd_file::create`).
const MAX_HUNK_BYTES: u32 = 16 << 20;
/// The most hunks accepted: a hunk map of 100 MB, 4 times a dual-layer
/// DVD's in 4 KiB hunks.
const MAX_HUNKS: u32 = 1 << 23;

/// Whether the sizes `header` gives are ones a disc image has.
///
/// The crate allocates what the header says when it opens the image,
/// before the checks below could run: buffers of the hunk size for each
/// codec, and the hunk map (12 bytes per hunk, whose count wraps on 32-bit
/// targets). libchdr fails these allocations with an error; here a crafted
/// header aborted the frontend while hashing. Such images are refused
/// before the crate opens them.
fn layout_supported(header: &chd::header::Header) -> bool {
    let hunk_bytes = header.hunk_size();
    // the crate's count is truncated to 32 bits
    hunk_bytes != 0
        && hunk_bytes < MAX_HUNK_BYTES
        && header.logical_bytes().div_ceil(u64::from(hunk_bytes)) <= u64::from(MAX_HUNKS)
}

/// The first sector of a GD-ROM's high-density area (track 3).
const GD_ROM_HIGH_DENSITY_AREA: i64 = 45000;

/// The type of a track (`TYPE:`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TrackType {
    Mode1,
    Mode1Raw,
    Mode2,
    Mode2Form1,
    Mode2Form2,
    Mode2FormMix,
    Mode2Raw,
    Audio,
}

impl TrackType {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "MODE1" => Self::Mode1,
            "MODE1_RAW" => Self::Mode1Raw,
            "MODE2" => Self::Mode2,
            "MODE2_FORM1" => Self::Mode2Form1,
            "MODE2_FORM2" => Self::Mode2Form2,
            "MODE2_FORM_MIX" => Self::Mode2FormMix,
            "MODE2_RAW" => Self::Mode2Raw,
            "AUDIO" => Self::Audio,
            _ => return None,
        })
    }

    /// The bytes of a sector stored in each frame.
    fn sector_size(self) -> u32 {
        match self {
            Self::Mode1 | Self::Mode2Form1 => 2048,
            Self::Mode2 | Self::Mode2FormMix => 2336,
            Self::Mode2Form2 => 2324,
            Self::Mode1Raw | Self::Mode2Raw | Self::Audio => 2352,
        }
    }

    /// The track's mode as a cue sheet writes it (the fallback of
    /// `cdreader_open_bin` when the sector size cannot be detected).
    fn cue_mode(self) -> &'static str {
        match self {
            Self::Mode1 | Self::Mode2Form1 => "MODE1/2048",
            Self::Mode2 | Self::Mode2FormMix => "MODE2/2336",
            // no cue sheet equivalent: only detected sectors are read
            Self::Mode2Form2 => "MODE2/2324",
            Self::Mode1Raw => "MODE1/2352",
            Self::Mode2Raw => "MODE2/2352",
            Self::Audio => "AUDIO",
        }
    }
}

/// A track of a CHD image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ChdTrack {
    number: u32,
    kind: TrackType,
    /// The frames stored in the CHD (the stored pregap included).
    frames: u32,
    /// The pregap frames stored before the track's first sector.
    pregap: u32,
    /// The track's first frame in the CHD.
    chd_frame: u64,
    /// The disc sector of the first stored frame.
    lba: i64,
}

/// The fields of a track's metadata text (`KEY:VALUE` pairs).
#[derive(Default)]
struct TrackFields<'a> {
    track: u32,
    kind: &'a str,
    frames: u32,
    pregap: u32,
    pgtype: &'a str,
    postgap: u32,
}

impl<'a> TrackFields<'a> {
    fn parse(text: &'a str) -> Self {
        let number = |v: &str| v.parse::<u32>().unwrap_or(0);
        let mut fields = Self::default();
        for pair in text.split(' ') {
            let Some((key, value)) = pair.split_once(':') else {
                continue;
            };
            match key {
                "TRACK" => fields.track = number(value),
                "TYPE" => fields.kind = value,
                "FRAMES" => fields.frames = number(value),
                "PREGAP" => fields.pregap = number(value),
                "PGTYPE" => fields.pgtype = value,
                "POSTGAP" => fields.postgap = number(value),
                _ => {}
            }
        }
        fields
    }
}

/// The table of contents: the tracks of the metadata entries `(tag,
/// text)`, in order; `None` when there are none or one is malformed.
/// `units` is the image's size in units (frames), for DVD images.
fn table_of_contents(entries: &[(u32, String)], units: u64) -> Option<Vec<ChdTrack>> {
    let mut tracks = Vec::new();
    let mut chd_frame = 0u64;
    let mut lba = 0i64;
    for (tag, text) in entries {
        if *tag == DVD {
            // the whole image is one data track of 2048-byte sectors
            return Some(vec![ChdTrack {
                number: 1,
                kind: TrackType::Mode1,
                frames: u32::try_from(units).ok()?,
                pregap: 0,
                chd_frame: 0,
                lba: 0,
            }]);
        }
        let fields = TrackFields::parse(text);
        let Some(kind) = TrackType::parse(fields.kind) else {
            log::debug!("CHD: unknown track type {}", fields.kind);
            return None;
        };
        if *tag == GD_TRACK && fields.track == 3 {
            lba = lba.max(GD_ROM_HIGH_DENSITY_AREA);
        }
        // a virtual pregap is on the disc, not in the image
        let stored_pregap = if fields.pgtype.starts_with('V') {
            lba += i64::from(fields.pregap);
            0
        } else {
            fields.pregap
        };
        tracks.push(ChdTrack {
            number: fields.track,
            kind,
            frames: fields.frames,
            pregap: stored_pregap.min(fields.frames),
            chd_frame,
            lba,
        });
        lba += i64::from(fields.frames) + i64::from(fields.postgap);
        // chdman pads each track to a multiple of 4 frames
        chd_frame += u64::from(fields.frames.next_multiple_of(4));
    }
    (!tracks.is_empty()).then_some(tracks)
}

/// An open CHD image.
pub(super) struct ChdImage {
    chd: chd::Chd<File>,
    tracks: Vec<ChdTrack>,
    unit_bytes: u32,
    units_per_hunk: u32,
    /// The decoded hunk, `hunk_num` (one at a time).
    hunk: Vec<u8>,
    hunk_num: Option<u32>,
    /// The compressed bytes of the hunk being decoded.
    compressed: Vec<u8>,
}

impl ChdImage {
    /// Opens the image at `path` and reads its table of contents; `None`
    /// (logged) when it is not a readable CD or DVD image.
    pub(super) fn open(path: &str) -> Option<Self> {
        let mut file = File::open(path).ok()?;
        // a header the crate cannot read is reported by `Chd::open`
        if let Ok(header) = chd::header::Header::try_read_header(&mut file)
            && !layout_supported(&header)
        {
            log::warn!("cheevos -> unsupported CHD layout ({path})");
            return None;
        }
        file.rewind().ok()?;
        let mut chd = match chd::Chd::open(file, None) {
            Ok(chd) => chd,
            Err(e) => {
                log::warn!("cheevos -> cannot read the CHD image {path}: {e}");
                return None;
            }
        };
        let header = chd.header();
        if header.has_parent() {
            log::warn!("cheevos -> CHD images with a parent are not supported ({path})");
            return None;
        }
        let hunk_bytes = header.hunk_size();
        let unit_bytes = header.unit_bytes();
        if unit_bytes == 0 || hunk_bytes == 0 || hunk_bytes % unit_bytes != 0 {
            log::warn!("cheevos -> unsupported CHD layout ({path})");
            return None;
        }
        let units = header.logical_bytes() / u64::from(unit_bytes);

        let refs: Vec<_> = chd.metadata_refs().map_while(Result::ok).collect();
        let mut entries = Vec::new();
        for r in refs {
            let tag = chd::metadata::MetadataTag::metatag(&r);
            if tag == LEGACY_CD || tag == LEGACY_GD {
                log::warn!("cheevos -> legacy CHD track tables are not supported ({path})");
                return None;
            }
            if ![CD_TRACK_2, CD_TRACK, GD_TRACK, DVD].contains(&tag) {
                continue;
            }
            let meta = r.read(chd.inner()).ok()?;
            let text = &meta.value[..meta
                .value
                .iter()
                .position(|&b| b == 0)
                .unwrap_or(meta.value.len())];
            entries.push((tag, String::from_utf8_lossy(text).into_owned()));
        }
        let Some(tracks) = table_of_contents(&entries, units) else {
            log::warn!("cheevos -> not a CD or DVD CHD image ({path})");
            return None;
        };
        // each sector fits in its frame (a whole number of 16-bit samples)
        if unit_bytes % 2 != 0 || tracks.iter().any(|t| t.kind.sector_size() > unit_bytes) {
            log::warn!("cheevos -> unsupported CHD layout ({path})");
            return None;
        }

        Some(Self {
            chd,
            tracks,
            unit_bytes,
            units_per_hunk: hunk_bytes / unit_bytes,
            hunk: vec![0; hunk_bytes as usize],
            hunk_num: None,
            compressed: Vec::new(),
        })
    }

    /// The index of `track` (a number or one of the `cdreader` specials).
    fn find_track(&self, track: u32) -> Option<usize> {
        match track {
            FIRST_DATA => self.tracks.iter().position(|t| t.kind != TrackType::Audio),
            LAST => self.tracks.len().checked_sub(1),
            LARGEST => {
                // the first of the largest data tracks
                let mut largest: Option<usize> = None;
                for (i, t) in self.tracks.iter().enumerate() {
                    if t.kind != TrackType::Audio
                        && largest.is_none_or(|l| t.frames > self.tracks[l].frames)
                    {
                        largest = Some(i);
                    }
                }
                largest
            }
            FIRST_OF_SECOND_SESSION => {
                // the track metadata has no sessions
                log::debug!("CHD images do not describe sessions");
                None
            }
            n => self.tracks.iter().position(|t| t.number == n),
        }
    }

    /// Opens `track`: its source, its disc sector (of its first stored
    /// frame), its stored pregap and its cue sheet mode.
    pub(super) fn open_track(
        &mut self,
        track: u32,
    ) -> Option<(ChdTrackSource<'_>, i64, u32, &'static str)> {
        let index = self.find_track(track)?;
        let t = &self.tracks[index];
        let (lba, pregap, mode) = (t.lba, t.pregap, t.kind.cue_mode());
        Some((ChdTrackSource { image: self, index }, lba, pregap, mode))
    }

    /// Decodes hunk `num` into [`Self::hunk`].
    fn load(&mut self, num: u32) -> bool {
        if self.hunk_num == Some(num) {
            return true;
        }
        self.hunk_num = None;
        let result = self
            .chd
            .hunk(num)
            .and_then(|mut hunk| hunk.read_hunk_in(&mut self.compressed, &mut self.hunk));
        match result {
            Ok(_) => {
                self.hunk_num = Some(num);
                true
            }
            Err(e) => {
                log::debug!("CHD: cannot read hunk {num}: {e}");
                false
            }
        }
    }
}

/// A track of an open CHD image, read as a raw track file.
pub(super) struct ChdTrackSource<'a> {
    image: &'a mut ChdImage,
    index: usize,
}

impl Source for ChdTrackSource<'_> {
    fn len(&self) -> u64 {
        let t = &self.image.tracks[self.index];
        u64::from(t.frames) * u64::from(t.kind.sector_size())
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> usize {
        let t = self.image.tracks[self.index].clone();
        let sector_size = u64::from(t.kind.sector_size());
        let len = u64::from(t.frames) * sector_size;
        if offset >= len {
            return 0;
        }
        let want = usize::try_from((len - offset).min(buf.len() as u64)).unwrap_or(buf.len());
        let unit_bytes = self.image.unit_bytes as usize;
        let units_per_hunk = u64::from(self.image.units_per_hunk);
        let mut done = 0;
        while done < want {
            let pos = offset + done as u64;
            let in_sector = (pos % sector_size) as usize;
            let n = (sector_size as usize - in_sector).min(want - done);
            let frame = t.chd_frame + pos / sector_size;
            let Ok(hunk) = u32::try_from(frame / units_per_hunk) else {
                break;
            };
            if !self.image.load(hunk) {
                break;
            }
            let at = (frame % units_per_hunk) as usize * unit_bytes + in_sector;
            let out = &mut buf[done..done + n];
            if t.kind == TrackType::Audio {
                // CHD audio samples are big-endian
                for (i, b) in out.iter_mut().enumerate() {
                    *b = self.image.hunk[(at + i) ^ 1];
                }
            } else {
                out.copy_from_slice(&self.image.hunk[at..at + n]);
            }
            done += n;
        }
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(
        number: u32,
        kind: TrackType,
        frames: u32,
        pregap: u32,
        chd_frame: u64,
        lba: i64,
    ) -> ChdTrack {
        ChdTrack {
            number,
            kind,
            frames,
            pregap,
            chd_frame,
            lba,
        }
    }

    #[test]
    fn tracks_follow_each_other_padded_to_four_frames() {
        let entries = [
            (
                CD_TRACK_2,
                "TRACK:1 TYPE:MODE2_RAW SUBTYPE:NONE FRAMES:1001 PREGAP:0 PGTYPE:MODE1 PGSUB:NONE POSTGAP:0".to_owned(),
            ),
            (
                CD_TRACK_2,
                "TRACK:2 TYPE:AUDIO SUBTYPE:NONE FRAMES:500 PREGAP:150 PGTYPE:VAUDIO PGSUB:NONE POSTGAP:0".to_owned(),
            ),
            (
                CD_TRACK_2,
                "TRACK:3 TYPE:AUDIO SUBTYPE:NONE FRAMES:300 PREGAP:150 PGTYPE:AUDIO PGSUB:NONE POSTGAP:2".to_owned(),
            ),
            (
                CD_TRACK_2,
                "TRACK:4 TYPE:MODE1 SUBTYPE:NONE FRAMES:10 PREGAP:0 PGTYPE:MODE1 PGSUB:NONE POSTGAP:0".to_owned(),
            ),
        ];
        let toc = table_of_contents(&entries, 0).unwrap();
        assert_eq!(
            toc,
            vec![
                track(1, TrackType::Mode2Raw, 1001, 0, 0, 0),
                // a virtual pregap: on the disc only
                track(2, TrackType::Audio, 500, 0, 1004, 1001 + 150),
                // a stored pregap is part of the track's frames
                track(3, TrackType::Audio, 300, 150, 1504, 1651),
                // the postgap takes disc sectors
                track(4, TrackType::Mode1, 10, 0, 1804, 1651 + 300 + 2),
            ]
        );
    }

    /// A version 5 header of `logical` bytes in hunks of `hunk` bytes.
    fn header(logical: u64, hunk: u32) -> chd::header::Header {
        let mut b = vec![0u8; 124];
        b[..8].copy_from_slice(b"MComprHD");
        b[8..12].copy_from_slice(&124u32.to_be_bytes());
        b[12..16].copy_from_slice(&5u32.to_be_bytes());
        b[16..20].copy_from_slice(b"cdlz");
        b[32..40].copy_from_slice(&logical.to_be_bytes());
        b[56..60].copy_from_slice(&hunk.to_be_bytes());
        b[60..64].copy_from_slice(&2448u32.to_be_bytes());
        chd::header::Header::try_read_header(&mut std::io::Cursor::new(b)).unwrap()
    }

    #[test]
    fn crafted_hunk_sizes_and_counts_are_refused() {
        // a 700 MB CD
        assert!(layout_supported(&header(700 << 20, 19584)));
        // hunks of 16 MiB or more: buffers the crate allocates at once
        assert!(layout_supported(&header(1 << 30, 2448 * 6800)));
        assert!(!layout_supported(&header(1 << 30, 2448 * 6900)));
        assert!(!layout_supported(&header(1 << 30, 2448 * 1_754_000)));
        // a map of billions of hunks
        assert!(layout_supported(&header(u64::from(MAX_HUNKS) * 2448, 2448)));
        assert!(!layout_supported(&header(u64::MAX / 2, 2448)));
        assert!(!layout_supported(&header(
            (u64::from(MAX_HUNKS) + 1) * 2448,
            2448
        )));
    }

    #[test]
    fn legacy_track_text_and_gd_rom() {
        let toc = table_of_contents(
            &[(
                CD_TRACK,
                "TRACK:1 TYPE:MODE1 SUBTYPE:NONE FRAMES:20".to_owned(),
            )],
            0,
        )
        .unwrap();
        assert_eq!(toc, vec![track(1, TrackType::Mode1, 20, 0, 0, 0)]);

        let gd = |n: u32, kind: &str, frames: u32| {
            (
                GD_TRACK,
                format!(
                    "TRACK:{n} TYPE:{kind} SUBTYPE:NONE FRAMES:{frames} PAD:0 PREGAP:0 PGTYPE:MODE1 PGSUB:NONE POSTGAP:0"
                ),
            )
        };
        let toc = table_of_contents(
            &[
                gd(1, "MODE1_RAW", 300),
                gd(2, "AUDIO", 450),
                gd(3, "MODE1_RAW", 1000),
            ],
            0,
        )
        .unwrap();
        assert_eq!(toc[1].lba, 300);
        assert_eq!(toc[2].lba, 45000);
        assert_eq!(toc[2].chd_frame, 300 + 452);

        let dvd = table_of_contents(&[(DVD, String::new())], 1234).unwrap();
        assert_eq!(dvd, vec![track(1, TrackType::Mode1, 1234, 0, 0, 0)]);

        assert_eq!(table_of_contents(&[], 0), None);
        assert_eq!(
            table_of_contents(&[(CD_TRACK, "TRACK:1 TYPE:CDI FRAMES:1".to_owned())], 0),
            None
        );
    }
}
