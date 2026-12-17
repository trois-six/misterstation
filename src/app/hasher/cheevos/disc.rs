//! CD images for the RetroAchievements hash: tracks of cue sheets, GDI
//! files, CHD images and raw images (`.bin`, `.iso`), their sectors and
//! their ISO 9660 files, and the identification rules of the CD consoles
//! (rcheevos' `rc_cdreader` and `rc_hash_disc`, re-implemented from their
//! behavior).

use std::collections::HashSet;

use super::chd::{ChdImage, ChdTrackSource};
use super::{FileSource, MAX_BUFFER_SIZE, Source, file_name, finalize, read_full};
use crate::core::utils::c_num;

/// `RC_HASH_CDTRACK_FIRST_DATA`: the first data track (skip audio tracks).
pub(crate) const FIRST_DATA: u32 = u32::MAX;
/// `RC_HASH_CDTRACK_LAST`: the last data/audio track.
pub(crate) const LAST: u32 = u32::MAX - 1;
/// `RC_HASH_CDTRACK_LARGEST`: the largest data/audio track.
pub(crate) const LARGEST: u32 = u32::MAX - 2;
/// `RC_HASH_CDTRACK_FIRST_OF_SECOND_SESSION`.
pub(crate) const FIRST_OF_SECOND_SESSION: u32 = u32::MAX - 3;

/// The largest cue sheet or GDI file read.
const MAX_SHEET_SIZE: usize = 64 * 1024;

#[cfg(any(feature = "mister-system", test))]
mod identify;
#[cfg(any(feature = "mister-system", test))]
pub(crate) use identify::{DiscId, identify};

/// A disc read track by track (a physical disc in a drive,
/// `app::mister::system::disc`).
#[cfg(any(feature = "mister-system", test))]
pub(crate) trait TrackSet {
    /// The track `track` names (its number, or [`FIRST_DATA`], [`LAST`],
    /// [`LARGEST`], [`FIRST_OF_SECOND_SESSION`]): its raw sectors (2352
    /// bytes each) from the first one stored, the disc sector of that
    /// first one, the pregap sectors stored before its `INDEX 01`, and its
    /// cue sheet mode (`MODE1/2352`, `MODE2/2352`, `AUDIO`).
    fn open_track(&mut self, track: u32) -> Option<(Box<dyn Source + '_>, i64, u32, &'static str)>;
}

/// A disc image.
pub(super) enum Disc<'a> {
    /// A file: a cue sheet, a GDI file or a raw track.
    File(String),
    /// A raw track already open (the single ROM of an archive).
    Single(&'a mut dyn Source),
    /// A CHD image (`None` when it cannot be read), open for all the
    /// tracks a hash reads.
    Chd(Option<Box<ChdImage>>),
    /// A disc read track by track.
    #[cfg(any(feature = "mister-system", test))]
    Tracks(&'a mut dyn TrackSet),
}

impl<'a> Disc<'a> {
    pub(super) fn file(path: &str) -> Self {
        if super::extension(path) == "chd" {
            Self::Chd(ChdImage::open(path).map(Box::new))
        } else {
            Self::File(path.to_owned())
        }
    }

    pub(super) fn single(src: &'a mut dyn Source) -> Self {
        Self::Single(src)
    }

    /// The first sector of a track (tests).
    #[cfg(test)]
    pub(super) fn first_sector_of(&mut self, track: u32) -> Option<u32> {
        self.open_track(track).map(|t| t.first_track_sector())
    }

    /// `cdreader_open_track_iterator`.
    fn open_track(&mut self, track: u32) -> Option<Track<'_>> {
        // backwards compatibility - 0 used to mean largest
        let track = if track == 0 { LARGEST } else { track };
        match self {
            Self::File(path) => {
                let ext = super::extension(path);
                if ext == "cue" {
                    open_cue_track(path, track)
                } else if ext == "gdi" {
                    open_gdi_track(path, track)
                } else {
                    open_bin_track(TrackSource::Owned(FileSource::open(path)?), track)
                }
            }
            Self::Single(src) => open_bin_track(TrackSource::Borrowed(&mut **src), track),
            Self::Chd(image) => open_chd_track(image.as_mut()?, track),
            #[cfg(any(feature = "mister-system", test))]
            Self::Tracks(set) => {
                let (src, lba, pregap, mode) = set.open_track(track)?;
                open_track_at(TrackSource::Boxed(src), lba, pregap, mode)
            }
        }
    }
}

/// The data of a track.
enum TrackSource<'a> {
    Owned(FileSource),
    Borrowed(&'a mut dyn Source),
    Chd(ChdTrackSource<'a>),
    #[cfg(any(feature = "mister-system", test))]
    Boxed(Box<dyn Source + 'a>),
}

impl TrackSource<'_> {
    fn src(&mut self) -> &mut dyn Source {
        match self {
            Self::Owned(f) => f,
            Self::Borrowed(s) => &mut **s,
            Self::Chd(t) => t,
            #[cfg(any(feature = "mister-system", test))]
            Self::Boxed(s) => &mut **s,
        }
    }
}

/// `rc_hash_cdrom_track_t`: an open track.
struct Track<'a> {
    src: TrackSource<'a>,
    sector_size: u32,
    sector_header_size: u32,
    raw_data_size: u32,
    file_track_offset: i64,
    track_first_sector: i32,
    track_pregap_sectors: i32,
}

impl<'a> Track<'a> {
    fn new(src: TrackSource<'a>) -> Self {
        Self {
            src,
            sector_size: 0,
            sector_header_size: 0,
            raw_data_size: 2048,
            file_track_offset: 0,
            track_first_sector: 0,
            track_pregap_sectors: 0,
        }
    }

    /// `cdreader_first_track_sector`.
    fn first_track_sector(&self) -> u32 {
        (self.track_first_sector + self.track_pregap_sectors) as u32
    }

    /// `cdreader_read_sector`: up to `buf.len()` bytes of the data of
    /// `sector` and the next ones.
    fn read_sector(&mut self, sector: u32, buf: &mut [u8]) -> usize {
        if sector < self.track_first_sector as u32 {
            return 0;
        }
        let mut sector_start = i64::from(sector.wrapping_sub(self.track_first_sector as u32))
            * i64::from(self.sector_size)
            + i64::from(self.sector_header_size)
            + self.file_track_offset;
        let raw = self.raw_data_size as usize;
        let mut total = 0;
        let mut requested = buf.len();
        let mut at = 0;
        while requested > raw {
            let n = self.read_raw(sector_start, &mut buf[at..at + raw]);
            total += n;
            if n < raw {
                return total;
            }
            at += raw;
            sector_start += i64::from(self.sector_size);
            requested -= raw;
        }
        total + self.read_raw(sector_start, &mut buf[at..at + requested])
    }

    fn read_raw(&mut self, offset: i64, buf: &mut [u8]) -> usize {
        match u64::try_from(offset) {
            Ok(offset) => self.src.src().read_at(offset, buf),
            Err(_) => 0,
        }
    }

    /// `cdreader_determine_sector_size`: the sector and header sizes, from
    /// the sync pattern and the `CD001` marker of sector 16.
    fn determine_sector_size(&mut self) {
        const SYNC_PATTERN: [u8; 12] = [
            0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00,
        ];

        let mut header = [0u8; 32];
        let toc_sector = 16 + i64::from(self.track_pregap_sectors);

        self.sector_size = 0;
        self.sector_header_size = 0;
        self.raw_data_size = 2048;

        if self.read_raw(toc_sector * 2352 + self.file_track_offset, &mut header) < header.len() {
            return;
        }

        for size in [2352u32, 2336] {
            if size == 2336 {
                header = [0u8; 32];
                self.read_raw(toc_sector * 2336 + self.file_track_offset, &mut header);
            }
            if header[..12] == SYNC_PATTERN {
                self.sector_size = size;
                self.sector_header_size = if &header[25..30] == b"CD001" { 24 } else { 16 };
                self.track_first_sector = get_sector(&header) - toc_sector as i32;
                return;
            }
        }

        header = [0u8; 32];
        self.read_raw(toc_sector * 2048 + self.file_track_offset, &mut header);
        if &header[1..6] == b"CD001" {
            self.sector_size = 2048;
            self.sector_header_size = 0;
        }
    }

    /// `cdreader_open_bin` (the file is open): the sector size, or the
    /// cue sheet's `mode`.
    fn open_bin(&mut self, mode: &str) -> bool {
        // determine sector size
        self.determine_sector_size();

        // could not determine, which means we'll probably have more issues
        // later but use the CUE provided information anyway
        if self.sector_size == 0 {
            if mode.starts_with("MODE2/2352") {
                self.sector_size = 2352;
                self.sector_header_size = 24;
            } else if mode.starts_with("MODE1/2048") {
                self.sector_size = 2048;
                self.sector_header_size = 0;
            } else if mode.starts_with("MODE2/2336") {
                self.sector_size = 2336;
                self.sector_header_size = 8;
            } else if mode.starts_with("MODE1/2352") {
                self.sector_size = 2352;
                self.sector_header_size = 16;
            } else if mode.starts_with("AUDIO") {
                self.sector_size = 2352;
                self.sector_header_size = 0;
                // no header or footer data on audio tracks
                self.raw_data_size = 2352;
            }
        }
        self.sector_size != 0
    }
}

/// `cdreader_get_sector`: the MSF address of a raw sector's header as a
/// sector index (minus the 150 sectors of the two-second lead-in).
fn get_sector(header: &[u8]) -> i32 {
    let bcd = |b: u8| i32::from(b >> 4) * 10 + i32::from(b & 0x0F);
    let minutes = bcd(header[12]);
    let seconds = bcd(header[13]);
    let frames = bcd(header[14]);
    ((minutes * 60) + seconds) * 75 + frames - 150
}

/// `cdreader_open_bin_track`: a raw image is its only track.
fn open_bin_track(src: TrackSource<'_>, track: u32) -> Option<Track<'_>> {
    if track > 1 {
        log::debug!("Cannot locate secondary tracks without a cue sheet");
        return None;
    }
    let mut cdrom = Track::new(src);
    cdrom.determine_sector_size();
    if cdrom.sector_size == 0 {
        let size = cdrom.src.src().len();
        if size.is_multiple_of(2352) {
            // raw tracks use all 2352 bytes and have a 24 byte header
            cdrom.sector_size = 2352;
            cdrom.sector_header_size = 24;
        } else if size.is_multiple_of(2048) {
            // cooked tracks eliminate all header/footer data
            cdrom.sector_size = 2048;
            cdrom.sector_header_size = 0;
        } else if size.is_multiple_of(2336) {
            // MODE 2 format without 16-byte sync data
            cdrom.sector_size = 2336;
            cdrom.sector_header_size = 8;
        } else {
            log::debug!("Could not determine sector size");
            return None;
        }
    }
    Some(cdrom)
}

/// A track of a CHD image, read as a raw track (RetroArch's
/// `rc_hash_handle_chd_open_track`, with the cue sheet reader's rules).
fn open_chd_track(image: &mut ChdImage, track: u32) -> Option<Track<'_>> {
    let (src, lba, pregap, mode) = image.open_track(track)?;
    open_track_at(TrackSource::Chd(src), lba, pregap, mode)
}

/// A raw track stored from disc sector `lba`, `pregap` sectors before its
/// `INDEX 01`, read with the cue sheet reader's rules.
fn open_track_at<'t>(src: TrackSource<'t>, lba: i64, pregap: u32, mode: &str) -> Option<Track<'t>> {
    let mut cdrom = Track::new(src);
    cdrom.track_pregap_sectors = i32::try_from(pregap).ok()?;
    cdrom.track_first_sector = i32::try_from(lba).ok()?;
    if !cdrom.open_bin(mode) {
        log::debug!("Could not determine sector size for {mode} track");
        return None;
    }
    Some(cdrom)
}

/// `cdreader_get_bin_path`: a file of a sheet, in the sheet's folder.
fn bin_path(sheet: &str, bin_name: &str) -> String {
    let name = file_name(sheet);
    format!("{}{bin_name}", &sheet[..sheet.len() - name.len()])
}

/// `cdreader_get_bin_size`.
fn bin_size(sheet: &str, bin_name: &str) -> i64 {
    std::fs::metadata(bin_path(sheet, bin_name)).map_or(0, |m| m.len() as i64)
}

/// Reads a cue sheet or GDI file (the first [`MAX_SHEET_SIZE`] bytes).
fn read_sheet(path: &str) -> Option<String> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut buffer = vec![0u8; MAX_SHEET_SIZE];
    let n = read_full(&mut file, &mut buffer);
    buffer.truncate(n);
    Some(String::from_utf8_lossy(&buffer).into_owned())
}

/// `atoi`, widened for the 64-bit sector arithmetic.
fn atoi(s: &str) -> i64 {
    i64::from(c_num::atoi(s))
}

/// Whether `s` starts with `prefix`, ignoring ASCII case.
fn starts_with_ci(s: &str, prefix: &str) -> bool {
    s.len() >= prefix.len() && s.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}

/// A track of a cue sheet, as `cdreader_open_cue_track` tracks it.
#[derive(Clone, Default)]
struct CueTrack {
    id: u32,
    sector_size: i64,
    sector_count: i64,
    first_sector: i64,
    pregap_sectors: i64,
    is_data: bool,
    file_track_offset: i64,
    file_first_sector: i64,
    mode: String,
    filename: String,
}

/// `cdreader_open_cue_track`.
fn open_cue_track<'t>(path: &str, mut track: u32) -> Option<Track<'t>> {
    let sheet = read_sheet(path)?;

    let mut current = CueTrack::default();
    let mut previous = CueTrack::default();
    let mut largest = CueTrack::default();
    let mut session = 1;
    let mut done = false;

    for line in sheet.split('\n') {
        let line = line.trim_start_matches(' ');

        if starts_with_ci(line, "INDEX ") {
            let rest = &line[6..];
            let index = atoi(rest);
            let rest = rest.trim_start_matches(' ');
            let rest = rest
                .find([' ', '\n'])
                .map_or("", |space| rest[space..].trim_start_matches(' '));
            // convert mm:ss:ff to sector count
            let mut msf = rest.split(':').map(atoi);
            let (m, s, f) = (
                msf.next().unwrap_or(0),
                msf.next().unwrap_or(0),
                msf.next().unwrap_or(0),
            );
            let sector_offset = ((m * 60) + s) * 75 + f;

            if current.first_sector == -1 {
                current.first_sector = sector_offset;
                if current.filename == previous.filename {
                    previous.sector_count = current.first_sector - previous.first_sector;
                    current.file_track_offset += previous.sector_count * previous.sector_size;
                }

                // if looking for the largest data track, determine previous
                // track size
                if track == LARGEST
                    && previous.sector_count > largest.sector_count
                    && previous.is_data
                {
                    largest = previous.clone();
                }
            }

            if index == 1 {
                current.pregap_sectors = sector_offset - current.first_sector;
                if let Some(space) = current.mode.find(char::is_whitespace) {
                    current.mode.truncate(space);
                }
                log::debug!(
                    "Found {} track {} (first sector {}, sector size {}, {} pregap sectors)",
                    current.mode,
                    current.id,
                    current.first_sector,
                    current.sector_size,
                    current.pregap_sectors
                );

                if current.id == track {
                    done = true;
                } else if (track == FIRST_DATA && current.is_data)
                    || (track == FIRST_OF_SECOND_SESSION && session == 2)
                {
                    track = current.id;
                    done = true;
                }
            }
        } else if starts_with_ci(line, "TRACK ") {
            if current.sector_size != 0 {
                previous = current.clone();
            }

            let rest = &line[6..];
            current.id = u32::try_from(atoi(rest)).unwrap_or(0);
            current.pregap_sectors = -1;
            current.first_sector = -1;

            let rest = rest.trim_start_matches(' ');
            let mode = rest
                .find(' ')
                .map_or("", |space| rest[space..].trim_start_matches(' '));
            // memcpy of 16 bytes: the mode and what follows it
            current.mode = mode.chars().take(16).collect();
            current.is_data = current.mode.starts_with("MODE");
            current.sector_size = if current.is_data {
                atoi(current.mode.get(6..).unwrap_or(""))
            } else {
                // assume AUDIO
                2352
            };
        } else if starts_with_ci(line, "FILE ") {
            if current.sector_size != 0 {
                previous = current.clone();

                if previous.sector_count == 0 {
                    let size = bin_size(path, &previous.filename);
                    let file_sector_count = size / previous.sector_size;
                    previous.sector_count = file_sector_count - previous.first_sector;
                }

                // if looking for the largest data track, check to see if
                // this one is larger
                if track == LARGEST
                    && previous.is_data
                    && previous.sector_count > largest.sector_count
                {
                    largest = previous.clone();
                }
            }

            current = CueTrack {
                file_first_sector: previous.file_first_sector
                    + previous.first_sector
                    + previous.sector_count,
                ..CueTrack::default()
            };

            let rest = &line[5..];
            let name = if let Some(quoted) = rest.strip_prefix('"') {
                quoted.split(['"', '\n']).next().unwrap_or("")
            } else {
                rest.split([' ', '\n']).next().unwrap_or("")
            };
            let name = name.trim_end_matches('\r');
            if name.len() < 256 {
                current.filename = name.to_owned();
            }
        } else if starts_with_ci(line, "REM ") {
            let rest = line[4..].trim_start_matches(' ');
            if starts_with_ci(rest, "SESSION ") {
                session = atoi(&rest[8..]);
            }
        }

        if done {
            break;
        }
    }

    if track == LARGEST {
        if current.sector_size != 0 && current.is_data {
            let size = bin_size(path, &current.filename);
            let file_sector_count = size / current.sector_size;
            current.sector_count = file_sector_count - current.first_sector;

            if largest.sector_count > current.sector_count {
                current = largest;
            }
        } else {
            current = largest;
        }
        track = current.id;
    } else if track == LAST && !done {
        track = current.id;
    }

    if current.id != track {
        return None;
    }

    let file = FileSource::open(&bin_path(path, &current.filename));
    let Some(file) = file else {
        log::debug!("Could not open {}", bin_path(path, &current.filename));
        return None;
    };
    let mut cdrom = Track::new(TrackSource::Owned(file));
    cdrom.file_track_offset = current.file_track_offset;
    cdrom.track_pregap_sectors = current.pregap_sectors as i32;
    cdrom.track_first_sector = (current.file_first_sector + current.first_sector) as i32;
    if !cdrom.open_bin(&current.mode) {
        log::debug!("Could not determine sector size for {} track", current.mode);
        return None;
    }
    Some(cdrom)
}

/// `cdreader_open_gdi_track`: lines `[track] [lba] [type] [sector size]
/// [file] [offset]` after the track count.
fn open_gdi_track<'t>(path: &str, mut track: u32) -> Option<Track<'t>> {
    let sheet = read_sheet(path)?;
    let mut lines = sheet.split('\n');

    // the first line contains the number of tracks, so we can get the last
    // track index from it
    let first = lines.next()?;
    if track == LAST {
        track = u32::try_from(atoi(first)).unwrap_or(0);
    }

    let mut found = None;
    for line in lines {
        let line = line.trim_start();
        let current_track = u32::try_from(atoi(line)).unwrap_or(0);
        if track != 0 && current_track != track && track != FIRST_DATA {
            continue;
        }

        let mut rest = line;
        let mut field = || {
            let start = rest.trim_start();
            let end = start
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(start.len());
            let value = &start[..end];
            rest = start.get(end + 1..).unwrap_or("");
            value.to_owned()
        };
        let _ = field();
        let lba = atoi(&field());
        let track_type = atoi(&field());
        let sector_size = field();

        let rest = rest.trim_start();
        let file = if let Some(quoted) = rest.strip_prefix('"') {
            // a quoted string without closing quote is an error
            quoted.split_once('"')?.0
        } else {
            rest.split([' ', '\r']).next().unwrap_or("")
        };
        if file.len() >= 256 {
            return None;
        }

        if track == current_track || (track == FIRST_DATA && track_type == 4) {
            found = Some((lba, sector_size, file.to_owned()));
            break;
        }
    }

    let (lba, sector_size, file) = found?;
    let mode = format!("MODE1/{sector_size}");
    let file = FileSource::open(&bin_path(path, &file))?;
    let mut cdrom = Track::new(TrackSource::Owned(file));
    if !cdrom.open_bin(&mode) {
        return None;
    }
    cdrom.track_pregap_sectors = 0;
    cdrom.track_first_sector = lba as i32;
    Some(cdrom)
}

// ISO 9660 --------------------------------------------------------------------

/// `rc_cd_file_info_t`: a walk through a directory's records.
struct FileInfo {
    sector_buffer: [u8; 2048],
    /// The next record (`read_ptr`), `None` before the directory's first
    /// sector is read.
    read_ptr: Option<usize>,
    /// The current record's name, as an offset and a length in the buffer.
    filename: usize,
    filename_length: usize,
    logical_block_size: u32,
    sector_index: u32,
    remaining_size: u32,
}

impl FileInfo {
    /// `rc_cd_init_file_info`: the root directory, from the primary volume
    /// descriptor (16 sectors into the track).
    fn init(track: &mut Track<'_>) -> Option<Self> {
        let mut info = Self {
            sector_buffer: [0; 2048],
            read_ptr: None,
            filename: 0,
            filename_length: 0,
            logical_block_size: 0,
            sector_index: 0,
            remaining_size: 0,
        };
        let sector = track.first_track_sector() + 16;
        if track.read_sector(sector, &mut info.sector_buffer[..256]) == 0 {
            return None;
        }
        // First byte is Volume Descriptor Type, which must be 1. Next five
        // bytes are "CD001".
        if &info.sector_buffer[..6] != b"\x01CD001" {
            return None;
        }
        let b = &info.sector_buffer;
        info.logical_block_size = u32::from(b[128]) | u32::from(b[129]) << 8;
        // The directory_record starts at offset 156. The sector containing
        // the table of contents is 2 bytes into that.
        info.sector_index = u32::from(b[158]) | u32::from(b[159]) << 8 | u32::from(b[160]) << 16;
        // If the table of contents spans more than one sector, it's length
        // will exceed it's logical block size
        info.remaining_size = u32::from_le_bytes([b[166], b[167], b[168], b[169]]);
        Some(info)
    }

    /// The current record's name (bytes).
    fn name(&self) -> &[u8] {
        let end = (self.filename + self.filename_length).min(self.sector_buffer.len());
        &self.sector_buffer[self.filename.min(end)..end]
    }

    /// The record's byte at `at` (from the record's start), 0 past the
    /// buffer.
    fn entry(&self, at: usize) -> u8 {
        (self.filename + at)
            .checked_sub(33)
            .and_then(|i| self.sector_buffer.get(i))
            .copied()
            .unwrap_or(0)
    }

    /// `rc_cd_get_file_sector_and_size`.
    fn sector_and_size(&self) -> (u32, u32) {
        let sector = u32::from(self.entry(2))
            | u32::from(self.entry(3)) << 8
            | u32::from(self.entry(4)) << 16;
        let size = u32::from_le_bytes([
            self.entry(10),
            self.entry(11),
            self.entry(12),
            self.entry(13),
        ]);
        (sector, size)
    }

    /// `rc_cd_find_next_file`: moves to the next record of the directory.
    fn find_next_file(&mut self, track: &mut Track<'_>) -> bool {
        let mut ptr = match self.read_ptr {
            Some(ptr) => ptr,
            None => {
                // Fetch and process the directory record
                if track.read_sector(self.sector_index, &mut self.sector_buffer) == 0 {
                    return false;
                }
                0
            }
        };

        loop {
            if ptr >= self.sector_buffer.len() - 34 || self.sector_buffer[ptr] == 0 {
                // End of this path table block. If the path table spans
                // multiple sectors, keep scanning
                if self.remaining_size > self.logical_block_size {
                    self.remaining_size -= self.logical_block_size;
                    self.sector_index += 1;
                    if track.read_sector(self.sector_index, &mut self.sector_buffer) != 0 {
                        ptr = 0;
                        continue;
                    }
                }
                self.read_ptr = Some(ptr);
                return false;
            }

            // Filename is 33 bytes into the record and the format is
            // "FILENAME;version" or "DIRECTORY"
            self.filename = ptr + 33;
            self.filename_length = usize::from(self.sector_buffer[ptr + 32]);

            // The first byte of the record is the length of the record
            ptr += usize::from(self.sector_buffer[ptr]);
            self.read_ptr = Some(ptr);

            // If the record length extends beyond the end of the sector,
            // ignore it.
            if ptr > self.sector_buffer.len() {
                continue;
            }
            return true;
        }
    }
}

/// `rc_cd_find_file_sector`: the first sector and size of the file at
/// `path` (`\`-separated, case-insensitive, versions ignored); `None`
/// when not found.
fn find_file_sector(track: &mut Track<'_>, path: &str) -> Option<(u32, u32)> {
    let mut info = FileInfo::init(track)?;

    // We start at the root. We don't need to explicitly find it.
    let path = path.strip_prefix('\\').unwrap_or(path);
    let mut parts: Vec<&str> = path.split('\\').collect();
    let file = parts.pop().unwrap_or("");

    // If a path includes directory information, navigate to the directory.
    for dir in parts {
        let mut found = false;
        while info.find_next_file(track) {
            // Directories can't be versioned, so we don't have to check for
            // the ';'
            if info.name().eq_ignore_ascii_case(dir.as_bytes()) {
                info.sector_index = info.sector_and_size().0;
                // Indicate we're starting in a new sector
                info.read_ptr = None;
                found = true;
                break;
            }
        }
        if !found {
            return None;
        }
    }

    while info.find_next_file(track) {
        let name = info.name();
        let matches = if name.len() == file.len() {
            name.eq_ignore_ascii_case(file.as_bytes())
        } else {
            name.len() > file.len()
                && name[file.len()] == b';'
                && name[..file.len()].eq_ignore_ascii_case(file.as_bytes())
        };
        if matches {
            let (sector, size) = info.sector_and_size();
            log::debug!("Found {path} at sector {sector}");
            return Some((sector, size));
        }
    }
    None
}

/// `rc_hash_cd_file`: appends `size` bytes (at most 64 MiB) of the file
/// starting at `sector`; false when its first sector cannot be read.
fn hash_cd_file(md5: &mut md5::Context, track: &mut Track<'_>, mut sector: u32, size: u32) -> bool {
    let mut buffer = [0u8; 2048];
    let mut num_read = track.read_sector(sector, &mut buffer);
    if num_read < buffer.len() {
        return false;
    }

    let mut size = u64::from(size).min(MAX_BUFFER_SIZE) as usize;
    // we read a whole sector - only hash the part containing file data
    if size < num_read {
        num_read = size;
    }

    loop {
        md5.consume(&buffer[..num_read]);
        if size <= num_read {
            break;
        }
        size -= num_read;
        sector += 1;
        let want = size.min(buffer.len());
        num_read = track.read_sector(sector, &mut buffer[..want]);
        if num_read == 0 {
            break;
        }
    }
    true
}

/// The MD5 of `size` bytes of the sectors from `sector` (whole sectors but
/// the last, as rcheevos reads them).
fn hash_sectors(md5: &mut md5::Context, track: &mut Track<'_>, mut sector: u32, mut size: usize) {
    let mut buffer = [0u8; 2048];
    while size > buffer.len() {
        track.read_sector(sector, &mut buffer);
        md5.consume(buffer);
        sector += 1;
        size -= buffer.len();
    }
    // the buffer keeps the previous sector's bytes past a short read, as
    // rcheevos'
    track.read_sector(sector, &mut buffer[..size]);
    md5.consume(&buffer[..size]);
}

// Consoles --------------------------------------------------------------------

/// `rc_hash_sega_cd` (Sega CD and Saturn): the first 512 bytes of sector 0
/// (volume and ROM headers).
pub(super) fn sega_cd(disc: &mut Disc<'_>) -> Option<String> {
    let mut buffer = [0u8; 512];
    {
        let mut track = disc.open_track(1)?;
        track.read_sector(0, &mut buffer);
    }
    if &buffer[..16] != b"SEGADISCSYSTEM  " && &buffer[..16] != b"SEGA SEGASATURN " {
        log::debug!("Not a Sega CD");
        return None;
    }
    Some(format!("{:x}", md5::compute(buffer)))
}

/// `rc_hash_pce_track`: the title and boot program of a PC Engine CD, or
/// the `BOOT.BIN` of a GameExpress CD.
fn pce_track(track: &mut Track<'_>) -> Option<String> {
    let mut buffer = [0u8; 2048];
    if track.read_sector(track.first_track_sector() + 1, &mut buffer[..128]) < 128 {
        return None;
    }

    let mut md5 = md5::Context::new();
    // normal PC Engine CD will have a header block in sector 1
    if &buffer[32..55] == b"PC Engine CD-ROM SYSTEM" {
        // the title of the disc is the last 22 bytes of the header
        md5.consume(&buffer[106..128]);

        // the first three bytes specify the sector of the program data, and
        // the fourth byte is the number of sectors.
        let mut sector =
            u32::from(buffer[0]) << 16 | u32::from(buffer[1]) << 8 | u32::from(buffer[2]);
        let mut num_sectors = buffer[3];
        sector += track.first_track_sector();
        while num_sectors > 0 {
            track.read_sector(sector, &mut buffer);
            md5.consume(buffer);
            sector += 1;
            num_sectors -= 1;
        }
    } else if let Some((sector, size)) = find_file_sector(track, "BOOT.BIN")
        .filter(|&(sector, size)| sector != 0 && u64::from(size) < MAX_BUFFER_SIZE)
    {
        // GameExpress CDs use a standard Joliet filesystem - locate and
        // hash the BOOT.BIN
        hash_sectors(&mut md5, track, sector, size as usize);
    } else {
        log::debug!("Not a PC Engine CD");
        return None;
    }
    Some(finalize(md5))
}

/// `rc_hash_pce_cd`: the first data track.
pub(super) fn pce_cd(disc: &mut Disc<'_>) -> Option<String> {
    let mut track = disc.open_track(FIRST_DATA)?;
    pce_track(&mut track)
}

/// `rc_hash_pcfx_cd`: the boot header and program of the largest data
/// track (or of track 2).
pub(super) fn pcfx(disc: &mut Disc<'_>) -> Option<String> {
    const MARKER: &[u8] = b"PC-FX:Hu_CD-ROM";
    let mut buffer = [0u8; 2048];
    // PC-FX executable can be in any track. Assume it's in the largest data
    // track and check there first
    let in_largest = {
        let mut track = disc.open_track(LARGEST)?;
        let sector = track.first_track_sector();
        track.read_sector(sector, &mut buffer[..32]);
        &buffer[..15] == MARKER
    };
    let mut track = if in_largest {
        disc.open_track(LARGEST)?
    } else {
        // not found in the largest data track, check track 2
        let mut track = disc.open_track(2)?;
        let sector = track.first_track_sector();
        track.read_sector(sector, &mut buffer[..32]);
        track
    };
    let sector = track.first_track_sector();

    if &buffer[..15] == b"PC-FX:Hu_CD-ROM" {
        // the important stuff is the first 128 bytes of the second sector
        track.read_sector(sector + 1, &mut buffer[..128]);
        let mut md5 = md5::Context::new();
        md5.consume(&buffer[..128]);

        // the program sector is in bytes 33-36 (assume byte 36 is 0)
        let mut sector =
            u32::from(buffer[34]) << 16 | u32::from(buffer[33]) << 8 | u32::from(buffer[32]);
        // the number of sectors the program occupies is in bytes 37-40
        let mut num_sectors =
            u32::from(buffer[38]) << 16 | u32::from(buffer[37]) << 8 | u32::from(buffer[36]);
        sector += track.first_track_sector();
        while num_sectors > 0 {
            track.read_sector(sector, &mut buffer);
            md5.consume(buffer);
            sector += 1;
            num_sectors -= 1;
        }
        Some(finalize(md5))
    } else {
        track.read_sector(sector + 1, &mut buffer[..128]);
        // some PC-FX CDs still identify as PCE CDs
        if &buffer[32..55] == b"PC Engine CD-ROM SYSTEM" {
            return pce_track(&mut track);
        }
        log::debug!("Not a PC-FX CD");
        None
    }
}

/// `rc_hash_find_playstation_executable`: the boot file named by
/// `SYSTEM.CNF` (`boot_key = cdrom_prefix\NAME;1`): its name, sector and
/// size.
fn find_playstation_executable(
    track: &mut Track<'_>,
    boot_key: &str,
    cdrom_prefix: &str,
) -> Option<(String, u32, u32)> {
    let (sector, _) = find_file_sector(track, "SYSTEM.CNF")?;
    let mut buffer = [0u8; 2047];
    let n = track.read_sector(sector, &mut buffer);
    let text = &buffer[..n];
    let text = &text[..text.iter().position(|&b| b == 0).unwrap_or(text.len())];

    // the key starts a line
    for line in text.split(|&b| b == b'\n') {
        let Some(after) = line.strip_prefix(boot_key.as_bytes()) else {
            continue;
        };
        let Some(value) = after.trim_ascii_start().strip_prefix(b"=") else {
            continue;
        };
        let mut value = value.trim_ascii_start();
        value = value.strip_prefix(cdrom_prefix.as_bytes()).unwrap_or(value);
        while let Some(stripped) = value.strip_prefix(b"\\") {
            value = stripped;
        }
        let end = value
            .iter()
            .position(|&b| b.is_ascii_whitespace() || b == b';')
            .unwrap_or(value.len());
        let name = String::from_utf8_lossy(&value[..end.min(63)]).into_owned();
        log::debug!("Looking for boot executable: {name}");
        let (sector, size) = find_file_sector(track, &name)?;
        return Some((name, sector, size));
    }
    None
}

/// `rc_hash_psx`: the boot executable's name and content (its size from
/// its `PS-X EXE` header, plus the header).
pub(super) fn psx(disc: &mut Disc<'_>) -> Option<String> {
    let mut track = disc.open_track(1)?;
    let (name, sector, mut size) = find_playstation_executable(&mut track, "BOOT", "cdrom:")
        .or_else(|| {
            find_file_sector(&mut track, "PSX.EXE")
                .map(|(sector, size)| ("PSX.EXE".to_owned(), sector, size))
        })
        .filter(|&(_, sector, _)| sector != 0)?;

    let mut buffer = [0u8; 32];
    if track.read_sector(sector, &mut buffer) < buffer.len() {
        log::debug!("Could not read primary executable");
        return None;
    }
    if &buffer[..7] == b"PS-X EX" {
        // the header's executable size does not include the header
        size = le32(&buffer, 28).wrapping_add(2048);
    } else {
        log::debug!("{name} did not contain PS-X EXE marker");
    }

    // the boot file name is part of the hash (games sharing an engine
    // differ by their serial number)
    let mut md5 = md5::Context::new();
    md5.consume(name.as_bytes());
    let ok = hash_cd_file(&mut md5, &mut track, sector, size);
    ok.then(|| finalize(md5))
}

fn le32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// `rc_hash_ps2`: the boot executable (`BOOT2`) name and content.
pub(super) fn ps2(disc: &mut Disc<'_>) -> Option<String> {
    let mut track = disc.open_track(1)?;
    let (name, sector, size) = find_playstation_executable(&mut track, "BOOT2", "cdrom0:")
        .filter(|&(_, sector, _)| sector != 0)?;
    let mut buffer = [0u8; 4];
    if track.read_sector(sector, &mut buffer) < buffer.len() {
        log::debug!("Could not read primary executable");
        return None;
    }
    if &buffer != b"\x7fELF" {
        log::debug!("{name} did not contain ELF marker");
    }
    let mut md5 = md5::Context::new();
    md5.consume(name.as_bytes());
    let ok = hash_cd_file(&mut md5, &mut track, sector, size);
    ok.then(|| finalize(md5))
}

/// `rc_hash_psp` (ISO images; `.pbp` files are hashed whole):
/// `PSP_GAME\PARAM.SFO` and `PSP_GAME\SYSDIR\EBOOT.BIN`.
pub(super) fn psp(disc: &mut Disc<'_>) -> Option<String> {
    let mut track = disc.open_track(1)?;
    let mut md5 = md5::Context::new();
    for file in ["PSP_GAME\\PARAM.SFO", "PSP_GAME\\SYSDIR\\EBOOT.BIN"] {
        let (sector, size) = find_file_sector(&mut track, file).filter(|&(s, _)| s != 0)?;
        if !hash_cd_file(&mut md5, &mut track, sector, size) {
            return None;
        }
    }
    Some(finalize(md5))
}

/// `rc_hash_3do`: the Opera volume header (132 bytes) and the `LaunchMe`
/// file.
pub(super) fn three_do(disc: &mut Disc<'_>) -> Option<String> {
    const OPERAFS_IDENTIFIER: [u8; 7] = [0x01, 0x5A, 0x5A, 0x5A, 0x5A, 0x5A, 0x01];
    let mut track = disc.open_track(1)?;
    let mut buffer = [0u8; 2048];

    if track.read_sector(0, &mut buffer[..132]) < 132 || buffer[..7] != OPERAFS_IDENTIFIER {
        log::debug!("Not a 3DO CD");
        return None;
    }

    // include the volume header in the hash
    let mut md5 = md5::Context::new();
    md5.consume(&buffer[..132]);

    let be24 = |b: &[u8], at: usize| {
        usize::from(b[at]) << 16 | usize::from(b[at + 1]) << 8 | usize::from(b[at + 2])
    };
    // the block size is at offset 0x4C (assume 0x4C is always 0)
    let mut block_size = be24(&buffer, 0x4D);
    // the root directory block location is at offset 0x64
    let mut block_location = be24(&buffer, 0x65) * block_size;
    let mut sector = block_location / 2048;
    let mut size = 0usize;
    // rcheevos bug fixed: a directory whose sectors never end (a block
    // size of 0, a continuation pointing back) looped forever
    let mut directory_sectors = 0;

    loop {
        directory_sectors += 1;
        if directory_sectors > 256 {
            log::debug!("3DO directory too long");
            break;
        }
        track.read_sector(sector as u32, &mut buffer);
        // offset to start of entries is at offset 0x10
        let mut offset = usize::from(buffer[0x12]) << 8 | usize::from(buffer[0x13]);
        // offset to end of entries is at offset 0x0C
        let stop = be24(&buffer, 0x0D);

        while offset < stop && offset + 0x48 <= buffer.len() {
            if buffer[offset + 0x03] == 0x02 {
                // file
                let name = &buffer[offset + 0x20..(offset + 0x40).min(buffer.len())];
                let name = &name[..name.iter().position(|&b| b == 0).unwrap_or(name.len())];
                if name.eq_ignore_ascii_case(b"LaunchMe") {
                    // the block size is at offset 0x0C
                    block_size = be24(&buffer, offset + 0x0D);
                    // the block location is at offset 0x44
                    block_location = be24(&buffer, offset + 0x45) * block_size;
                    // the file size is at offset 0x10
                    size = be24(&buffer, offset + 0x11);
                    break;
                }
            }
            // the number of extra copies of the file is at offset 0x40
            offset += 0x48 + usize::from(buffer[offset + 0x43]) * 4;
        }

        if size != 0 {
            break;
        }

        // did not find the file, see if the directory listing is continued
        // in another sector
        let next = usize::from(buffer[0x02]) << 8 | usize::from(buffer[0x03]);
        // no more sectors to search
        if next == 0xFFFF {
            break;
        }
        sector = (block_location + next * block_size) / 2048;
    }

    if size == 0 {
        log::debug!("Could not find LaunchMe");
        return None;
    }

    hash_sectors(&mut md5, &mut track, (block_location / 2048) as u32, size);
    Some(finalize(md5))
}

/// `rc_hash_neogeo_cd`: the `.PRG` files listed by `IPL.TXT`.
pub(super) fn neogeo_cd(disc: &mut Disc<'_>) -> Option<String> {
    let mut track = disc.open_track(1)?;
    let Some((sector, _)) = find_file_sector(&mut track, "IPL.TXT") else {
        log::debug!("Not a NeoGeo CD game disc");
        return None;
    };
    let mut buffer = [0u8; 1024];
    if track.read_sector(sector, &mut buffer) == 0 {
        return None;
    }
    buffer[1023] = 0;
    let text = &buffer[..buffer.iter().position(|&b| b == 0).unwrap_or(1023)];

    let mut md5 = md5::Context::new();
    for line in text.split(|&b| b == b'\n') {
        if line.first().is_none_or(|&b| b == 0x1A) {
            break;
        }
        let Some(dot) = line.iter().position(|&b| b == b'.') else {
            continue;
        };
        if line.len() >= dot + 4 && line[dot..dot + 4].eq_ignore_ascii_case(b".PRG") {
            let name = String::from_utf8_lossy(&line[..dot + 4]).into_owned();
            let found = find_file_sector(&mut track, &name).filter(|&(s, _)| s != 0);
            match found {
                Some((sector, size)) if hash_cd_file(&mut md5, &mut track, sector, size) => {}
                _ => {
                    log::debug!("Could not read {name}");
                    return None;
                }
            }
        }
    }
    Some(finalize(md5))
}

/// `rc_hash_dreamcast`: `IP.BIN` (256 bytes) of track 3 (GD-ROM) or of
/// the first data track (MIL-CD), and the boot file it names.
pub(super) fn dreamcast(disc: &mut Disc<'_>) -> Option<String> {
    let mut buffer = [0u8; 256];
    let mut gd_rom = false;
    if let Some(mut track) = disc.open_track(3) {
        let sector = track.first_track_sector();
        track.read_sector(sector, &mut buffer);
        gd_rom = &buffer[..16] == b"SEGA SEGAKATANA ";
    }

    let mut track = if gd_rom {
        disc.open_track(3)?
    } else {
        // not a gd-rom dreamcast file. check for mil-cd by looking for the
        // marker in the first data track
        let mut track = disc.open_track(FIRST_DATA)?;
        let sector = track.first_track_sector();
        track.read_sector(sector, &mut buffer);
        if &buffer[..16] != b"SEGA SEGAKATANA " {
            log::debug!("Not a Dreamcast CD");
            return None;
        }
        track
    };

    // start the hash with the game meta information
    let mut md5 = md5::Context::new();
    md5.consume(buffer);

    // the boot filename is 96 bytes into the meta information
    let len = buffer[96..112]
        .iter()
        .position(u8::is_ascii_whitespace)
        .unwrap_or(16);
    if len == 0 {
        log::debug!("Boot executable not specified on IP.BIN");
        return None;
    }
    let exe = String::from_utf8_lossy(&buffer[96..96 + len]).into_owned();

    let Some((sector, size)) = find_file_sector(&mut track, &exe).filter(|&(s, _)| s != 0) else {
        log::debug!("Could not locate boot executable");
        return None;
    };

    let mut probe = [0u8; 1];
    let ok = if track.read_sector(sector, &mut probe) != 0 {
        // the boot executable is in the primary data track
        hash_cd_file(&mut md5, &mut track, sector, size)
    } else {
        drop(track);
        // the boot executable is normally in the last track
        let mut last = disc.open_track(LAST)?;
        hash_cd_file(&mut md5, &mut last, sector, size)
    };
    // rcheevos finalizes the hash even when the boot file is unreadable,
    // but reports the failure
    ok.then(|| finalize(md5))
}

/// `rc_hash_file_t` of `rc_cd_get_files`: a file of the disc (path,
/// sector, size).
struct ListedFile {
    path: Vec<u8>,
    sector: u32,
    size: u32,
}

/// The most files `rc_cd_get_files` lists (`rc_hash_filelist_t`).
const MAX_LISTED_FILES: usize = 64;
/// The size of `rc_hash_filelist_t`'s path buffer.
const LISTED_PATHS_BUFFER: usize = 2048;
/// The deepest directory [`get_files`] walks (ISO 9660 allows 8 levels).
const MAX_DIRECTORY_DEPTH: usize = 64;

/// `rc_cd_get_files`: the files of the disc that `filter(name)` keeps
/// (names without their `;version`, paths `\`-separated), at most 64.
fn get_files(track: &mut Track<'_>, filter: fn(&[u8]) -> bool) -> Vec<ListedFile> {
    let mut files = Vec::new();
    let Some(mut info) = FileInfo::init(track) else {
        return files;
    };
    let mut paths_used = 0;
    let mut walk = Walk {
        visited: HashSet::from([info.sector_index]),
        depth: 0,
    };
    get_files_recursive(
        &mut files,
        &mut paths_used,
        filter,
        track,
        &[],
        &mut info,
        &mut walk,
    );
    files
}

/// The directories [`get_files_recursive`] went through.
///
/// Batocera bug fixed: rcheevos' `rc_cd_get_files_recursive` follows every
/// directory record, so a disc whose directory lists itself (or a parent)
/// recursed until the stack overflowed: the frontend crashed while hashing
/// it. A directory is walked once, at most [`MAX_DIRECTORY_DEPTH`] deep.
struct Walk {
    /// The first sectors of the directories walked.
    visited: HashSet<u32>,
    depth: usize,
}

/// `rc_cd_get_files_recursive`: the files of the directory `info` walks,
/// then of its subdirectories (at most 64, names under 32 bytes).
fn get_files_recursive(
    files: &mut Vec<ListedFile>,
    paths_used: &mut usize,
    filter: fn(&[u8]) -> bool,
    track: &mut Track<'_>,
    path: &[u8],
    info: &mut FileInfo,
    walk: &mut Walk,
) {
    if files.len() == MAX_LISTED_FILES {
        return;
    }
    let mut directories: Vec<(Vec<u8>, u32, u32)> = Vec::new();
    while info.find_next_file(track) {
        let name = info.name();
        if info.entry(25) & 2 != 0 {
            // a directory
            if directories.len() < 64 && name.len() < 32 && name.first().is_some_and(|&c| c >= b' ')
            {
                let (sector, size) = info.sector_and_size();
                directories.push((name.to_vec(), sector, size));
            }
            continue;
        }
        // the name without its version
        let mut end = name.len();
        let mut ptr = name.len().saturating_sub(1);
        while ptr > 0 && name[ptr].is_ascii_digit() {
            ptr -= 1;
        }
        if name.get(ptr) == Some(&b';') {
            end = ptr;
        }
        let name = &name[..end];
        if filter(name) && *paths_used + path.len() + name.len() + 2 < LISTED_PATHS_BUFFER {
            let (sector, size) = info.sector_and_size();
            let mut full = path.to_vec();
            if !path.is_empty() {
                full.push(b'\\');
            }
            full.extend_from_slice(name);
            *paths_used += full.len() + 1;
            files.push(ListedFile {
                path: full,
                sector,
                size,
            });
            if files.len() == MAX_LISTED_FILES {
                break;
            }
        }
    }
    if files.len() == MAX_LISTED_FILES {
        return;
    }

    if walk.depth == MAX_DIRECTORY_DEPTH {
        return;
    }
    for (name, sector, size) in directories {
        if !walk.visited.insert(sector) {
            continue;
        }
        let mut sub = path.to_vec();
        if !sub.is_empty() {
            sub.push(b'\\');
        }
        sub.extend_from_slice(&name);
        sub.truncate(255);
        info.sector_index = sector;
        info.remaining_size = size;
        info.read_ptr = None;
        walk.depth += 1;
        get_files_recursive(files, paths_used, filter, track, &sub, info, walk);
        walk.depth -= 1;
    }
}

/// `rc_cd_generate_hash_from_file_list`: the files' contents, sorted by
/// path.
fn hash_file_list(track: &mut Track<'_>, mut files: Vec<ListedFile>) -> String {
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let mut md5 = md5::Context::new();
    for file in &files {
        // a file that cannot be read is skipped (rcheevos reports it)
        if !hash_cd_file(&mut md5, track, file.sector, file.size) {
            log::debug!("Could not read {}", String::from_utf8_lossy(&file.path));
        }
    }
    finalize(md5)
}

/// `rc_hash_fmtowns_cd_file_filter`: `AUTOEXEC.BAT` and the `.EXP`
/// (32-bit) and `.EXE` (16-bit) executables.
fn fmtowns_file_filter(name: &[u8]) -> bool {
    let len = name.len();
    if len > 5 && name[len - 4] == b'.' {
        if name.eq_ignore_ascii_case(b"AUTOEXEC.BAT") {
            return true;
        }
        let ext = &name[len - 3..];
        if ext.eq_ignore_ascii_case(b"exp") || ext.eq_ignore_ascii_case(b"exe") {
            return true;
        }
    }
    false
}

/// `rc_hash_fmtowns` (CD images): the executables of track 1 sorted by
/// path, or the first MiB of a disc booting from its `IPL4` boot sector.
pub(super) fn fmtowns(disc: &mut Disc<'_>) -> Option<String> {
    // FM Towns uses a generic DOS boot sequence (executing the
    // autoexec.bat, etc). As best as I can tell, all games use RUN386.EXE
    // to launch a .EXP file. As such, the hashing algorithm for FM Towns
    // CDs is to find all .EXP files, sort them alphabetically, then build
    // a hash from their contents.
    let mut track = disc.open_track(1)?;
    let files = get_files(&mut track, fmtowns_file_filter);
    if files.is_empty() {
        // If no EXP files were found, assume the disc is using a boot
        // sector. Look for it.
        let mut buffer = [0u8; 16];
        if track.read_sector(0, &mut buffer) == buffer.len() && &buffer[..4] == b"IPL4" {
            // The first four sectors are the boot code, but only 8KB. Read
            // 1MB to get a reasonable hash.
            let mut md5 = md5::Context::new();
            hash_cd_file(&mut md5, &mut track, 0, 1024 * 1024);
            return Some(finalize(md5));
        }
        log::debug!("No EXP files found");
        return None;
    }
    Some(hash_file_list(&mut track, files))
}

/// A big-endian `u32` whose 16-bit halves are byteswapped (Jaguar CD).
fn swapped_be32(b: &[u8], at: usize) -> u32 {
    u32::from(b[at]) << 16
        | u32::from(b[at + 1]) << 24
        | u32::from(b[at + 2])
        | u32::from(b[at + 3]) << 8
}

/// `rc_hash_jaguar_cd`: the boot executable named by the Atari header of
/// the first track of the second session (or, for the homebrew loader,
/// the executable of track 2).
pub(super) fn jaguar_cd(disc: &mut Disc<'_>) -> Option<String> {
    /// The hash of the homebrew loader's boot executable.
    const HOMEBREW_LOADER: &str = "254487b59ab21bc005338e85cbf9fd2f";
    let mut buffer = [0u8; 2352];
    let mut byteswapped = false;
    let mut size = 0u32;
    let mut offset = 0usize;

    // Jaguar CD header is in the first sector of the first data track OF
    // THE SECOND SESSION. The first track must be an audio track, but may
    // be a warning message or actual game audio
    let mut track = disc.open_track(FIRST_OF_SECOND_SESSION)?;

    // The header is an unspecified distance into the first sector, but
    // usually two bytes in. It consists of 64 bytes of "TAIR" or "ATRI"
    // repeating, depending on whether or not the data is byteswapped. Then
    // another 32 byte that reads "ATARI APPROVED DATA HEADER ATRI "
    // (possibly byteswapped). Then a big-endian 32-bit value for the
    // address where the boot code should be loaded, and a second
    // big-endian 32-bit value for the size of the boot code.
    let mut sector = track.first_track_sector();
    track.read_sector(sector, &mut buffer);
    for i in 64..buffer.len() - 32 - 4 * 3 {
        if &buffer[i..i + 32] == b"TARA IPARPVODED TA AEHDAREA RT I" {
            byteswapped = true;
            offset = i + 32 + 4;
            size = swapped_be32(&buffer, offset);
            break;
        } else if &buffer[i..i + 32] == b"ATARI APPROVED DATA HEADER ATRI " {
            byteswapped = false;
            offset = i + 32 + 4;
            size = u32::from_be_bytes([
                buffer[offset],
                buffer[offset + 1],
                buffer[offset + 2],
                buffer[offset + 3],
            ]);
            break;
        }
    }
    if size == 0 {
        // did not see ATARI APPROVED DATA HEADER
        log::debug!("Not a Jaguar CD");
        return None;
    }

    let mut second_pass = false;
    loop {
        let mut md5 = md5::Context::new();
        offset += 4;
        log::debug!(
            "Hashing boot executable ({size} bytes starting at {offset} bytes into sector {sector})"
        );
        let mut size_left = u64::from(size).min(MAX_BUFFER_SIZE) as usize;
        loop {
            if byteswapped {
                super::byteswap16(&mut buffer);
            }
            let remaining = buffer.len() - offset;
            if remaining >= size_left {
                md5.consume(&buffer[offset..offset + size_left]);
                size_left = 0;
                break;
            }
            md5.consume(&buffer[offset..]);
            size_left -= remaining;
            offset = 0;
            sector += 1;
            if track.read_sector(sector, &mut buffer) != buffer.len() {
                break;
            }
        }
        drop(track);
        if size_left > 0 {
            log::debug!("Not enough data");
            return None;
        }
        let hash = finalize(md5);

        // homebrew games all seem to have the same boot executable and
        // store the actual game code in track 2. if we generated something
        // other than the homebrew hash, return it. assume all homebrews
        // are byteswapped. if we've already been through the loop a second
        // time, just return the hash
        if hash != HOMEBREW_LOADER || !byteswapped || second_pass {
            return Some(hash);
        }
        second_pass = true;
        log::debug!("Potential homebrew at sector {sector}, checking for KART data in track 2");

        track = disc.open_track(2)?;
        // track 2 of the homebrew code has the 64 bytes or ATRI followed by
        // 32 bytes of "ATARI APPROVED DATA HEADER ATRI!", then 64 bytes of
        // KART repeating.
        sector = track.first_track_sector();
        track.read_sector(sector, &mut buffer);
        if &buffer[0x5E..0x66] != b"RT!IRTKA" {
            log::debug!("Homebrew executable not found in track 2");
            return None;
        }
        // found KART data
        offset = 0xA6;
        size = swapped_be32(&buffer, offset);
    }
}

/// `rc_hash_ps3_disc` (ISO and CHD images): `PS3_GAME\PARAM.SFO` and
/// `PS3_GAME\USRDIR\EBOOT.BIN`.
pub(super) fn ps3(disc: &mut Disc<'_>) -> Option<String> {
    let mut track = disc.open_track(1)?;
    let mut md5 = md5::Context::new();
    // PS3_GAME/PARAM.SFO contains key/value pairs identifying the game for
    // the system (i.e. serial number, name, version).
    // PS3_GAME/USRDIR/EBOOT.BIN is the encrypted primary executable.
    for file in ["PS3_GAME\\PARAM.SFO", "PS3_GAME\\USRDIR\\EBOOT.BIN"] {
        let Some((sector, size)) = find_file_sector(&mut track, file).filter(|&(s, _)| s != 0)
        else {
            log::debug!("Not a PS3 game disc ({file} not found)");
            return None;
        };
        if !hash_cd_file(&mut md5, &mut track, sector, size) {
            return None;
        }
    }
    Some(finalize(md5))
}
