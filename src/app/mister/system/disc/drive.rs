//! The optical drives (`/dev/srN`) and what reads a disc's raw sectors:
//! a drive, or a raw image file (tests, and the FUSE server's board check
//! without a drive).
//!
//! A drive is opened `O_NONBLOCK`: the kernel then neither locks its door
//! nor fails the open without a disc (`cdrom_open` with
//! `CDO_USE_FFLAGS`), so its eject button works while a disc is served,
//! as a console's lid opens.

use std::fs::File;
use std::io;
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::layout::{Layout, SECTOR_BYTES, TrackMode};
use crate::app::hasher::cheevos::{Source, TrackSet};
use crate::core::sys::cdrom::{self, DriveStatus, RAW_SECTOR};

/// A raw sector.
pub type Sector = [u8; RAW_SECTOR];

/// The sync pattern starting a data sector.
const SYNC: [u8; 12] = [
    0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00,
];

/// What reads a disc's raw sectors.
pub trait SectorReader: Send {
    /// Disc sector `lba`'s 2352 bytes.
    ///
    /// # Errors
    ///
    /// The read failed (a bad sector, no disc, the drive gone).
    fn read_sector(&mut self, lba: u32, out: &mut Sector) -> io::Result<()>;

    /// Whether the disc is still the one `layout` describes (after a read
    /// error: the disc may have been swapped).
    fn same_disc(&mut self, _layout: &Layout) -> bool {
        true
    }

    /// The read speed, in multiples of the audio speed (0: the fastest).
    fn set_speed(&mut self, _speed: u16) {}
}

/// The optical drives the kernel has (`/sys/block/sr*`), as `/dev` paths.
pub fn devices(sys_block: &Path, dev: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(sys_block) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            name.strip_prefix("sr")
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
                .then(|| dev.join(name))
        })
        .collect();
    found.sort();
    found
}

/// An optical drive.
pub struct Drive {
    file: File,
    path: PathBuf,
}

impl Drive {
    /// Opens `path` without waiting for a disc.
    ///
    /// # Errors
    ///
    /// The device cannot be opened.
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(path)?;
        Ok(Self {
            file,
            path: path.to_path_buf(),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The drive's state, waiting up to `patience` while it reads a disc
    /// just inserted (`CDS_DRIVE_NOT_READY`).
    ///
    /// # Errors
    ///
    /// The drive does not answer.
    pub fn status(&self, patience: Duration) -> io::Result<DriveStatus> {
        let until = Instant::now() + patience;
        loop {
            let status = cdrom::drive_status(&self.file)?;
            if status != DriveStatus::NotReady || Instant::now() >= until {
                return Ok(status);
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    /// Whether the disc holds audio tracks only (`CDS_AUDIO`).
    pub fn is_audio_disc(&self) -> bool {
        cdrom::disc_status(&self.file).is_ok_and(|s| s == cdrom::DISC_AUDIO)
    }

    /// The disc's layout: its table of contents, each data track's mode
    /// read from its first sector's header (an audio first track holding
    /// a CD-i program in sector 16 is a mode 2 track).
    ///
    /// # Errors
    ///
    /// The table of contents cannot be read.
    pub fn layout(&mut self) -> io::Result<Layout> {
        let toc = cdrom::read_toc(&self.file)?;
        layout_of(self, &toc)
    }
}

impl SectorReader for Drive {
    fn read_sector(&mut self, lba: u32, out: &mut Sector) -> io::Result<()> {
        cdrom::read_raw(&self.file, lba, out)
    }

    fn same_disc(&mut self, layout: &Layout) -> bool {
        self.layout().is_ok_and(|l| l == *layout)
    }

    fn set_speed(&mut self, speed: u16) {
        if let Err(e) = cdrom::select_speed(&self.file, speed) {
            log::debug!("{}: speed {speed}x not set: {e}", self.path.display());
        }
    }
}

/// The layout of a table of contents (its last entry the lead-out), the
/// tracks' modes read through `reader`.
///
/// # Errors
///
/// The table is not one ([`Layout::new`]).
pub fn layout_of(reader: &mut dyn SectorReader, toc: &[cdrom::TocEntry]) -> io::Result<Layout> {
    let bad = || io::Error::new(io::ErrorKind::InvalidData, "bad table of contents");
    let (leadout, tracks) = toc.split_last().ok_or_else(bad)?;
    let mut sector: Sector = [0; RAW_SECTOR];
    let mut entries = Vec::with_capacity(tracks.len());
    for (i, t) in tracks.iter().enumerate() {
        let mode = if t.data {
            data_mode(reader, t.lba, &mut sector).unwrap_or(TrackMode::Mode1)
        } else if i == 0 && data_mode(reader, t.lba + 16, &mut sector) == Some(TrackMode::Mode2) {
            // CD-i: its program track is not flagged as data
            TrackMode::Mode2
        } else {
            TrackMode::Audio
        };
        entries.push((t.track, t.lba, mode));
    }
    Layout::new(&entries, leadout.lba).ok_or_else(bad)
}

/// The mode of the data sector `lba`, `None` when it is not one.
fn data_mode(reader: &mut dyn SectorReader, lba: u32, sector: &mut Sector) -> Option<TrackMode> {
    reader.read_sector(lba, sector).ok()?;
    if sector[..12] != SYNC {
        return None;
    }
    match sector[15] {
        1 => Some(TrackMode::Mode1),
        2 => Some(TrackMode::Mode2),
        _ => None,
    }
}

/// A raw image (2352-byte sectors from sector 0): a disc's single data
/// track, read as a disc.
pub struct ImageReader {
    file: File,
    sectors: u32,
}

impl ImageReader {
    /// Opens a raw image.
    ///
    /// # Errors
    ///
    /// It cannot be opened, or is not a whole number of raw sectors.
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        let len = file.metadata()?.len();
        if len == 0 || !len.is_multiple_of(SECTOR_BYTES) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{} is not a raw disc image", path.display()),
            ));
        }
        let sectors = u32::try_from(len / SECTOR_BYTES)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "image too large"))?;
        Ok(Self { file, sectors })
    }

    /// Its table of contents: one data track, then the lead-out.
    pub fn toc(&self) -> Vec<cdrom::TocEntry> {
        vec![
            cdrom::TocEntry {
                track: 1,
                lba: 0,
                data: true,
            },
            cdrom::TocEntry {
                track: cdrom::LEADOUT,
                lba: self.sectors,
                data: false,
            },
        ]
    }
}

impl SectorReader for ImageReader {
    fn read_sector(&mut self, lba: u32, out: &mut Sector) -> io::Result<()> {
        if lba >= self.sectors {
            return Err(io::Error::from_raw_os_error(libc::EIO));
        }
        self.file.read_exact_at(out, u64::from(lba) * SECTOR_BYTES)
    }
}

/// A disc read track by track for the identification rules
/// ([`TrackSet`]).
pub struct Tracks<'a> {
    pub reader: &'a mut dyn SectorReader,
    pub layout: &'a Layout,
}

impl TrackSet for Tracks<'_> {
    fn open_track(&mut self, track: u32) -> Option<(Box<dyn Source + '_>, i64, u32, &'static str)> {
        let t = &self.layout.tracks[self.layout.select(track)?];
        let src = TrackFile {
            reader: &mut *self.reader,
            first: t.file_start,
            sectors: t.sectors(),
            cached: None,
            sector: Box::new([0; RAW_SECTOR]),
        };
        Some((
            Box::new(src),
            i64::from(t.file_start),
            t.pregap(),
            t.mode.cue(),
        ))
    }
}

/// A track's file, read from the disc (the last sector read kept: the
/// rules read a sector in pieces).
struct TrackFile<'a> {
    reader: &'a mut dyn SectorReader,
    first: u32,
    sectors: u32,
    cached: Option<u32>,
    sector: Box<Sector>,
}

impl Source for TrackFile<'_> {
    fn len(&self) -> u64 {
        u64::from(self.sectors) * SECTOR_BYTES
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> usize {
        let mut done = 0;
        while done < buf.len() {
            let pos = offset + done as u64;
            let Ok(index) = u32::try_from(pos / SECTOR_BYTES) else {
                break;
            };
            if index >= self.sectors {
                break;
            }
            if self.cached != Some(index) {
                self.cached = None;
                if self
                    .reader
                    .read_sector(self.first + index, &mut self.sector)
                    .is_err()
                {
                    break;
                }
                self.cached = Some(index);
            }
            let at = (pos % SECTOR_BYTES) as usize;
            let n = (RAW_SECTOR - at).min(buf.len() - done);
            buf[done..done + n].copy_from_slice(&self.sector[at..at + n]);
            done += n;
        }
        done
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A disc in memory: its raw sectors.
    pub(crate) struct MemoryDisc {
        pub sectors: Vec<Sector>,
        pub reads: usize,
        /// Sectors that fail to read.
        pub bad: Vec<u32>,
    }

    impl SectorReader for MemoryDisc {
        fn read_sector(&mut self, lba: u32, out: &mut Sector) -> io::Result<()> {
            self.reads += 1;
            match self.sectors.get(lba as usize) {
                Some(s) if !self.bad.contains(&lba) => {
                    *out = *s;
                    Ok(())
                }
                _ => Err(io::Error::from_raw_os_error(libc::EIO)),
            }
        }
    }

    /// A mode 1 or 2 data sector at `lba` holding `data` (zeros after it).
    pub(crate) fn data_sector(lba: u32, mode: u8, data: &[u8]) -> Sector {
        let mut s = [0u8; RAW_SECTOR];
        s[..12].copy_from_slice(&SYNC);
        let msf = cdrom::lba_to_msf(lba);
        let bcd = |v: u8| (v / 10) << 4 | (v % 10);
        s[12] = bcd(msf[0]);
        s[13] = bcd(msf[1]);
        s[14] = bcd(msf[2]);
        s[15] = mode;
        // mode 2 form 1: an 8-byte subheader before the data
        let at = if mode == 2 { 24 } else { 16 };
        s[at..at + data.len()].copy_from_slice(data);
        s
    }

    #[test]
    fn optical_drives_are_listed_from_sysfs() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["sr1", "sda", "sr0", "srx", "sr"] {
            std::fs::create_dir(dir.path().join(name)).unwrap();
        }
        assert_eq!(
            devices(dir.path(), Path::new("/dev")),
            [PathBuf::from("/dev/sr0"), PathBuf::from("/dev/sr1")]
        );
        assert!(devices(&dir.path().join("missing"), Path::new("/dev")).is_empty());
    }

    #[test]
    fn modes_come_from_the_sector_headers() {
        let mut sectors = vec![[0u8; RAW_SECTOR]; 400];
        sectors[0] = data_sector(0, 2, b"");
        let mut disc = MemoryDisc {
            sectors,
            reads: 0,
            bad: vec![],
        };
        let toc = [
            cdrom::TocEntry {
                track: 1,
                lba: 0,
                data: true,
            },
            cdrom::TocEntry {
                track: 2,
                lba: 200,
                data: false,
            },
            cdrom::TocEntry {
                track: 3,
                lba: 300,
                data: true,
            },
            cdrom::TocEntry {
                track: cdrom::LEADOUT,
                lba: 400,
                data: false,
            },
        ];
        let l = layout_of(&mut disc, &toc).unwrap();
        let modes: Vec<TrackMode> = l.tracks.iter().map(|t| t.mode).collect();
        // a data track without a readable header: mode 1
        assert_eq!(
            modes,
            [TrackMode::Mode2, TrackMode::Audio, TrackMode::Mode1]
        );
        // a CD-i program flagged as audio
        disc.sectors[16] = data_sector(16, 2, b"");
        disc.sectors[300] = data_sector(300, 1, b"");
        let toc = [
            cdrom::TocEntry {
                track: 1,
                lba: 0,
                data: false,
            },
            cdrom::TocEntry {
                track: 2,
                lba: 300,
                data: true,
            },
            cdrom::TocEntry {
                track: cdrom::LEADOUT,
                lba: 400,
                data: false,
            },
        ];
        let l = layout_of(&mut disc, &toc).unwrap();
        let modes: Vec<TrackMode> = l.tracks.iter().map(|t| t.mode).collect();
        assert_eq!(modes, [TrackMode::Mode2, TrackMode::Mode1]);
        assert!(layout_of(&mut disc, &[]).is_err());
    }

    #[test]
    fn raw_images_read_as_a_one_track_disc() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("game.bin");
        let mut bytes = vec![0u8; 3 * RAW_SECTOR];
        bytes[RAW_SECTOR..2 * RAW_SECTOR].copy_from_slice(&data_sector(1, 2, b"hello"));
        std::fs::write(&path, &bytes).unwrap();
        let mut image = ImageReader::open(&path).unwrap();
        let toc = image.toc();
        let l = layout_of(&mut image, &toc).unwrap();
        assert_eq!(l.leadout, 3);
        let mut s = [0u8; RAW_SECTOR];
        image.read_sector(1, &mut s).unwrap();
        assert_eq!(&s[24..29], b"hello");
        assert!(image.read_sector(3, &mut s).is_err());
        assert!(image.same_disc(&l));
        image.set_speed(4);

        std::fs::write(&path, [0u8; 100]).unwrap();
        assert!(ImageReader::open(&path).is_err());
        assert!(ImageReader::open(&dir.path().join("none")).is_err());
    }

    #[test]
    fn a_drive_that_is_not_one() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let mut drive = Drive::open(file.path()).unwrap();
        assert_eq!(drive.path(), file.path());
        assert!(drive.status(Duration::ZERO).is_err());
        assert!(!drive.is_audio_disc());
        assert!(drive.layout().is_err());
        let mut s = [0u8; RAW_SECTOR];
        assert!(drive.read_sector(0, &mut s).is_err());
        let l = Layout::new(&[(1, 0, TrackMode::Mode1)], 10).unwrap();
        assert!(!drive.same_disc(&l));
        drive.set_speed(4);
    }

    #[test]
    fn track_files_read_across_sectors_and_stop_at_errors() {
        let sectors: Vec<Sector> = (0..4u8).map(|n| [n; RAW_SECTOR]).collect();
        let mut disc = MemoryDisc {
            sectors,
            reads: 0,
            bad: vec![3],
        };
        let layout = Layout::new(&[(1, 0, TrackMode::Mode1), (2, 2, TrackMode::Mode1)], 4).unwrap();
        let mut set = Tracks {
            reader: &mut disc,
            layout: &layout,
        };
        let (mut src, lba, pregap, mode) = set.open_track(2).unwrap();
        assert_eq!((lba, pregap, mode), (2, 0, "MODE1/2352"));
        assert_eq!(src.len(), 2 * SECTOR_BYTES);
        let mut buf = vec![0u8; RAW_SECTOR + 10];
        // sector 3 fails: what was read before it
        assert_eq!(src.read_at(SECTOR_BYTES - 10, &mut buf), 10);
        assert!(buf[..10].iter().all(|&b| b == 2));
        assert_eq!(src.read_at(0, &mut buf[..5]), 5);
        assert_eq!(src.read_at(3 * SECTOR_BYTES, &mut buf), 0);
        drop(src);
        assert!(set.open_track(7).is_none());
        // a failed sector is read again next time
        assert_eq!(disc.reads, 3);
    }
}
