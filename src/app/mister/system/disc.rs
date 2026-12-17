//! Physical discs on MiSTer (not part of ES; a Degauss feature done with
//! stock Main_MiSTer, `docs/research/mister-scripts-discs-crt.md`,
//! "2. Physical discs"): a game disc in a USB optical drive identified
//! offline, then played by its system's core from a virtual cue sheet and
//! raw tracks that a small FUSE server reads from the drive, or copied to
//! the system's games folder.
//!
//! * [`drive`]: the drives (`/dev/srN`), their state, table of contents
//!   and raw sectors (`core::sys::cdrom`, no new `unsafe`).
//! * [`layout`]: the table of contents as Redump-style files (a cue sheet
//!   and a `.bin` per track).
//! * [`probe`]: what the disc is, with the RetroAchievements rules'
//!   console detection (`hasher::cheevos::identify_disc`): the console,
//!   its serial, its title, its hash.
//! * [`serve`]: the disc mounted read-only at [`MOUNT_POINT`] (tmpfs)
//!   through [`fuse`], `<stem>/<stem>.cue` and its tracks, read through
//!   [`cache`] (a prefetch thread, the drive capped at 4x); the folder is
//!   the disc's own, named after its serial, so that the cores keying
//!   their saves on the folder or the cue (PSX memory cards on the folder,
//!   the others on the cue) keep one per disc.
//! * [`rip`]: COPY TO LIBRARY.
//!
//! The UI (the option, the uevents, the prompt, the launch) is
//! `guis::mister::physical_discs`.
//!
//! # Cost
//!
//! Off: nothing (the block uevents MiSTer mode already watches for game
//! drives are tested against one atomic flag). On, no drive or no disc:
//! nothing until the kernel reports a disc (`DISK_MEDIA_CHANGE` on `srN`;
//! the kernel's own media polling, 2 s, runs whether anyone listens or
//! not). A disc inserted: one short-lived thread opens the drive and
//! reads its table of contents and a few hundred sectors (the boot file
//! of a PlayStation disc for its hash), then ends. While a disc game
//! runs: two threads (the FUSE server, the prefetch), the 4.6 MiB cache,
//! one `READ CD` per sector at 4x at most (about 300 sectors a second),
//! one `poll` wake-up and one copy per request of the core. Afterwards
//! nothing is left: the threads end, the file system is unmounted, the
//! cache freed.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use crate::app::hasher::cheevos::console::{
    CDI, NEO_GEO_CD, PC_ENGINE_CD, PCFX, PLAYSTATION, SATURN, SEGA_CD, THREEDO,
};
use crate::app::hasher::cheevos::{DiscId, identify_disc};
use crate::core::sys::EventFd;
use crate::core::sys::cdrom::{DriveStatus, RAW_SECTOR};

pub mod cache;
pub mod drive;
pub mod fuse;
pub mod layout;
pub mod rip;

use cache::SectorCache;
use drive::{Drive, SectorReader, Tracks};
use layout::{Layout, SECTOR_BYTES, file_stem};

/// Where a served disc is mounted.
pub const MOUNT_POINT: &str = "/tmp/misterstation/disc";

/// The PHYSICAL DISCS setting (`es_settings.cfg`): `off`, `ask`, `auto`.
pub const SETTING: &str = "MiSTerPhysicalDiscs";

/// How long a drive reading a disc just inserted is waited for.
const SPIN_UP: Duration = Duration::from_secs(20);

/// PHYSICAL DISCS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Discs are not looked at (the default).
    Off,
    /// A game disc asks: LAUNCH, COPY TO LIBRARY.
    Ask,
    /// A game disc is launched at once.
    Auto,
}

impl Mode {
    /// The setting's value (anything unknown is off).
    #[must_use]
    pub fn from_setting(value: &str) -> Self {
        match value {
            "ask" => Self::Ask,
            "auto" => Self::Auto,
            _ => Self::Off,
        }
    }

    #[must_use]
    pub fn as_setting(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Ask => "ask",
            Self::Auto => "auto",
        }
    }
}

/// A console MiSTer has a CD core for.
struct Console {
    id: u16,
    name: &'static str,
    /// The `es_systems.cfg` systems playing it, in order of preference.
    systems: &'static [&'static str],
}

const CONSOLES: &[Console] = &[
    Console {
        id: PLAYSTATION,
        name: "PlayStation",
        systems: &["psx"],
    },
    Console {
        id: SATURN,
        name: "Saturn",
        systems: &["saturn"],
    },
    Console {
        id: SEGA_CD,
        name: "Mega CD",
        systems: &["segacd", "megacd"],
    },
    Console {
        id: PC_ENGINE_CD,
        name: "PC Engine CD",
        systems: &["pcenginecd", "tg-cd"],
    },
    Console {
        id: PCFX,
        name: "PC-FX",
        systems: &["pcfx"],
    },
    Console {
        id: NEO_GEO_CD,
        name: "Neo Geo CD",
        systems: &["neogeocd"],
    },
    Console {
        id: THREEDO,
        name: "3DO",
        systems: &["3do"],
    },
    Console {
        id: CDI,
        name: "CD-i",
        systems: &["cdimono1", "cdi"],
    },
];

fn console(id: u16) -> Option<&'static Console> {
    CONSOLES.iter().find(|c| c.id == id)
}

/// A game disc in a drive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Disc {
    pub device: PathBuf,
    pub layout: Layout,
    pub id: DiscId,
}

impl Disc {
    /// The console's name (`PlayStation`).
    #[must_use]
    pub fn console_name(&self) -> &'static str {
        console(self.id.console).map_or("CD", |c| c.name)
    }

    /// The `es_systems.cfg` systems that play it.
    #[must_use]
    pub fn systems(&self) -> &'static [&'static str] {
        console(self.id.console).map_or(&[], |c| c.systems)
    }

    /// A short id of the disc's content: its hash's start, else its
    /// table of contents'.
    fn short_id(&self) -> String {
        match &self.id.hash {
            Some(hash) => hash.chars().take(8).collect(),
            None => format!("{:08x}", self.layout.fingerprint() % (1 << 32)),
        }
    }

    /// The name of its files, the same for the disc at every insertion
    /// (Main keys the game's saves on it): its serial, else its label and
    /// a short id, else the console and a short id.
    #[must_use]
    pub fn stem(&self) -> String {
        match (&self.id.serial, &self.id.label) {
            (Some(serial), _) => file_stem(serial),
            (None, Some(label)) => file_stem(&format!("{label} {}", self.short_id())),
            (None, None) => file_stem(&format!("{} {}", self.console_name(), self.short_id())),
        }
    }

    /// Its name when no game list knows it: `<Console> disc <serial>`
    /// (or its label, or its short id).
    #[must_use]
    pub fn default_title(&self) -> String {
        let what = self
            .id
            .serial
            .clone()
            .or_else(|| self.id.label.clone())
            .unwrap_or_else(|| self.short_id());
        format!("{} disc {what}", self.console_name())
    }
}

/// What a drive holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Probe {
    /// No disc (or not readable).
    NoDisc,
    /// A disc no core here plays (audio, data, another console's): its
    /// table of contents' fingerprint.
    Unknown(u64),
    /// A game disc.
    Disc(Box<Disc>),
}

impl Probe {
    /// The disc's fingerprint (`None` without a disc).
    #[must_use]
    pub fn fingerprint(&self) -> Option<u64> {
        match self {
            Self::NoDisc => None,
            Self::Unknown(f) => Some(*f),
            Self::Disc(d) => Some(d.layout.fingerprint()),
        }
    }
}

/// The optical drives of the system.
#[must_use]
pub fn devices() -> Vec<PathBuf> {
    drive::devices(Path::new("/sys/block"), Path::new("/dev"))
}

/// What the drive `device` holds (waiting while it reads a disc just
/// inserted; on a worker thread).
///
/// # Errors
///
/// The drive cannot be opened.
pub fn probe(device: &Path) -> io::Result<Probe> {
    let mut drive = Drive::open(device)?;
    match drive.status(SPIN_UP)? {
        DriveStatus::DiscOk | DriveStatus::NoInfo => {}
        _ => return Ok(Probe::NoDisc),
    }
    let Ok(layout) = drive.layout() else {
        return Ok(Probe::NoDisc);
    };
    // an audio CD (not `CDROM_DISC_STATUS`: the kernel counts a CD-i
    // program track flagged as audio as audio)
    if !layout.tracks.iter().any(|t| t.mode.is_data()) {
        return Ok(Probe::Unknown(layout.fingerprint()));
    }
    Ok(identify(device, &mut drive, layout))
}

/// What the disc `reader` reads is.
pub fn identify(device: &Path, reader: &mut dyn SectorReader, layout: Layout) -> Probe {
    let id = identify_disc(&mut Tracks {
        reader,
        layout: &layout,
    });
    match id {
        Some(id) if console(id.console).is_some() => Probe::Disc(Box::new(Disc {
            device: device.to_path_buf(),
            layout,
            id,
        })),
        _ => Probe::Unknown(layout.fingerprint()),
    }
}

/// The served files' bytes.
struct DiscFiles {
    cache: Arc<SectorCache>,
    cue_ino: u64,
    cue: Vec<u8>,
    /// Each track file's inode and first sector.
    files: Vec<(u64, u32)>,
}

impl fuse::Contents for DiscFiles {
    fn read(&self, ino: u64, offset: u64, out: &mut [u8]) -> Result<usize, i32> {
        if ino == self.cue_ino {
            let start = usize::try_from(offset).map_err(|_| libc::EINVAL)?;
            let part = self.cue.get(start..).unwrap_or_default();
            let n = part.len().min(out.len());
            out[..n].copy_from_slice(&part[..n]);
            return Ok(n);
        }
        let &(_, first) = self.files.iter().find(|f| f.0 == ino).ok_or(libc::ENOENT)?;
        let mut sector = [0u8; RAW_SECTOR];
        let mut done = 0;
        let mut lba = first;
        while done < out.len() {
            let pos = offset + done as u64;
            lba = first + u32::try_from(pos / SECTOR_BYTES).map_err(|_| libc::EINVAL)?;
            self.cache
                .read(lba, &mut sector)
                .map_err(|e| e.raw_os_error().unwrap_or(libc::EIO))?;
            let at = (pos % SECTOR_BYTES) as usize;
            let n = (RAW_SECTOR - at).min(out.len() - done);
            out[done..done + n].copy_from_slice(&sector[at..at + n]);
            done += n;
        }
        self.cache.ahead_of(lba + 1);
        Ok(done)
    }
}

/// A disc served at a mount point, until dropped.
pub struct Served {
    mount: PathBuf,
    cue: PathBuf,
    stop: Arc<EventFd>,
    cache: Arc<SectorCache>,
    threads: Vec<JoinHandle<()>>,
}

impl Served {
    /// The cue sheet to launch.
    #[must_use]
    pub fn cue_path(&self) -> &Path {
        &self.cue
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        if let Err(e) = fuse::unmount(&self.mount) {
            log::error!(
                "Physical disc: cannot unmount {}: {e}",
                self.mount.display()
            );
        }
        self.stop.signal();
        self.cache.stop();
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
        let _ = fs::remove_dir(&self.mount);
        log::info!("Physical disc: no longer served");
    }
}

/// Serves `disc` at `mount_point` (see the module docs), after checking
/// it is still in its drive.
///
/// # Errors
///
/// The drive cannot be read, holds another disc now, or the file system
/// cannot be mounted (its message).
pub fn serve(disc: &Disc, mount_point: &Path) -> Result<Served, String> {
    let mut drive = Drive::open(&disc.device).map_err(|e| e.to_string())?;
    if !drive.same_disc(&disc.layout) {
        return Err("the disc is no longer in the drive".to_owned());
    }
    serve_reader(
        Box::new(drive),
        disc.layout.clone(),
        &disc.stem(),
        mount_point,
    )
    .map_err(|e| e.to_string())
}

/// Serves the disc `reader` reads, laid out as `layout`, as
/// `<mount_point>/<stem>/<stem>.cue` and its tracks.
///
/// # Errors
///
/// The mount point cannot be made, or the file system mounted.
pub fn serve_reader(
    reader: Box<dyn SectorReader>,
    layout: Layout,
    stem: &str,
    mount_point: &Path,
) -> io::Result<Served> {
    // a mount left by a crash
    let _ = fuse::unmount(mount_point);
    fs::create_dir_all(mount_point)?;

    let mut tree = fuse::Tree::default();
    let folder = tree.add(fuse::ROOT, stem, None);
    let cue = layout.cue_sheet(stem).into_bytes();
    let cue_name = format!("{stem}.cue");
    let cue_ino = tree.add(folder, &cue_name, Some(cue.len() as u64));
    let files = layout
        .tracks
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let ino = tree.add(folder, &layout.file_name(stem, i), Some(t.bytes()));
            (ino, t.file_start)
        })
        .collect();

    let device = fuse::mount(mount_point).inspect_err(|_| {
        let _ = fs::remove_dir(mount_point);
    })?;
    let cache = Arc::new(SectorCache::new(reader, layout));
    let stop = Arc::new(EventFd::new()?);
    let protocol = fuse::Server::new(
        tree,
        DiscFiles {
            cache: cache.clone(),
            cue_ino,
            cue,
            files,
        },
    );
    let mut served = Served {
        mount: mount_point.to_path_buf(),
        cue: mount_point.join(stem).join(cue_name),
        stop: stop.clone(),
        cache: cache.clone(),
        threads: Vec::new(),
    };
    served.threads.push(
        std::thread::Builder::new()
            .name("disc-fuse".into())
            .stack_size(128 << 10)
            .spawn(move || fuse::run(&device, &stop, &protocol))?,
    );
    served.threads.push(
        std::thread::Builder::new()
            .name("disc-prefetch".into())
            .stack_size(64 << 10)
            .spawn(move || cache.prefetch())?,
    );
    log::info!("Physical disc: serving {}", served.cue.display());
    Ok(served)
}

#[cfg(test)]
mod tests;
