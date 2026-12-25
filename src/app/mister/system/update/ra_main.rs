//! odelot's RetroAchievements Main_MiSTer (`odelot/Main_MiSTer`, GPL-3.0)
//! and its modified cores, installed only when the user asks
//! (RETROACHIEVEMENT SETTINGS > `MAIN_MISTER` WITH RETROACHIEVEMENTS), the
//! way Update_All's RetroAchievements option lays them out (its database
//! `theypsilon/RetroAchievementsDB_MiSTer` ships the same files):
//!
//! * `MiSTer_RA`: the Main of release [`MAIN_TAG`] (the one Degauss 1.3.6
//!   bundles), beside the official `MiSTer`, which stays Main for the menu
//!   and every other core;
//! * `_RA_Cores/Cores/<Core>.rbf`: the 15 modified cores ([`CORES`]), and
//!   `_RA_Cores/<Core>.mgl`, the launchers Update_All's database installs
//!   (written when missing), for Main's own menu;
//! * `achievement.wav`, and `retroachievements.cfg` (the release's template,
//!   only when the file is missing: the account written there is never
//!   replaced);
//! * `MiSTer.ini`: `[RA_*] main=MiSTer_RA`, Update_All's selection: the
//!   cores launched as `RA_<core>` (MiSTerStation's RetroAchievements
//!   builds, `mister::core_variants`, and the launchers) start that Main.
//!
//! Every file is pinned (size and MD5), the release's and the cores' of
//! 2026-12-22, and checked before anything is replaced; each lands through a
//! temporary name and a rename. From the network (the GitHub releases,
//! [`fetch::NetFetcher`], only when asked), or from an offline update
//! folder on the SD card or a drive ([`FolderFetcher`]): its `mirror/` (the files by
//! URL, as `prepare_offline_update.py --retroachievements` fills it) or a
//! `retroachievements/` folder holding the files under their release names
//! (`Main_Mister-v1.19.0.zip`, `NES.rbf`...), copied by hand. A file
//! missing or different fails before anything is installed.
//!
//! Rollback: the `MiSTer_RA` an install replaces is kept as
//! `MiSTer_RA.previous`, except an earlier release this installer put
//! there itself ([`Pins::earlier`]: an upgrade must not lose the Main the
//! first install replaced, nor leave one where there was none); the state
//! file
//! (`misterstation/retroachievements-main.txt`) records, at the first
//! install, whether a `MiSTer_RA` was there and the `[RA_*]` `main=` value
//! found. ROLL BACK puts that Main back (or removes `MiSTer_RA` when there
//! was none: one identical to the release, Update_All's, stays) and the
//! `MiSTer.ini` line as it was. The cores stay (the database's own cores,
//! which a rollback of the Main does not need).
//!
//! Cost: nothing until the screen opens (its status: four `stat`s and a
//! small read). An install reads about 62 MB (a 1 MB zip in memory, the
//! cores streamed to the card) and writes them, plus `MiSTer.ini`.

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use super::fetch::{self, Fetcher};
use super::local::MirrorFetcher;
use crate::app::mister::system::atomic;
use crate::app::mister::system::ini::IniFile;
use crate::core::utils::zip;

/// The release installed.
pub const MAIN_TAG: &str = "v1.19.0";
/// Main's file name beside the official one.
pub const MAIN_FILE: &str = "MiSTer_RA";
/// The previous `MiSTer_RA`, kept for the rollback.
pub const PREVIOUS_FILE: &str = "MiSTer_RA.previous";
/// What the installer recorded (relative to Main's root).
pub const STATE_FILE: &str = "misterstation/retroachievements-main.txt";
/// The folder of hand-copied files in an offline update folder.
pub const LOCAL_FOLDER: &str = "retroachievements";
/// The `MiSTer.ini` section selecting the Main.
pub const INI_SECTION: &str = "RA_*";
/// The cores' folder.
pub const CORES_DIR: &str = "_RA_Cores/Cores";

/// A pinned file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pinned {
    pub url: &'static str,
    pub size: u64,
    pub md5: &'static str,
}

impl Pinned {
    /// The file's name (the last part of its URL), as copied by hand.
    #[must_use]
    pub fn file_name(&self) -> &'static str {
        self.url.rsplit('/').next().unwrap_or(self.url)
    }
}

/// The release's zip.
pub const MAIN_ZIP: Pinned = Pinned {
    url: "https://github.com/odelot/Main_MiSTer/releases/download/v1.19.0/Main_Mister-v1.19.0.zip",
    size: 974_289,
    md5: "d24a957e0bf2b14e22c15e2c2f99a2d1",
};

/// What an install takes: the release's zip, its folder (`MiSTer`,
/// `achievement.wav`, `retroachievements.cfg` in it), Main's size and MD5
/// in it, the cores, and the size and MD5 of the Mains of the earlier
/// releases this installer pinned.
#[derive(Debug, Clone, Copy)]
pub struct Pins<'a> {
    pub zip: Pinned,
    pub folder: &'a str,
    pub main_size: u64,
    pub main_md5: &'a str,
    pub cores: &'a [Core],
    pub earlier: &'a [(u64, &'a str)],
}

/// Release [`MAIN_TAG`] and its cores.
pub static PINS: Pins<'static> = Pins {
    zip: MAIN_ZIP,
    folder: "Main_Mister-v1.19.0",
    main_size: 1_523_036,
    main_md5: "504dada58adaa1371081f1c188115b6f",
    cores: &CORES,
    // v1.18.0
    earlier: &[(1_523_036, "0924db8de20266311e91e6b88eb0d5fb")],
};

/// A modified core: its name (`_RA_Cores/Cores/<name>.rbf`) and file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Core {
    pub name: &'static str,
    pub file: Pinned,
}

const fn core(name: &'static str, url: &'static str, size: u64, md5: &'static str) -> Core {
    Core {
        name,
        file: Pinned { url, size, md5 },
    }
}

/// The cores Main v1.19.0 needs (its release notes), their latest
/// releases (the files of Update_All's database).
pub static CORES: [Core; 15] = [
    core(
        "NES",
        "https://github.com/odelot/NES_MiSTer/releases/download/v1.6/NES.rbf",
        3_434_956,
        "1fda35b272d0ac202c7645100902c792",
    ),
    core(
        "SNES",
        "https://github.com/odelot/SNES_MiSTer/releases/download/v1.3.0/SNES.rbf",
        4_452_204,
        "ceb180061b08b359a139c4271c3a330c",
    ),
    core(
        "Gameboy",
        "https://github.com/odelot/Gameboy_MiSTer/releases/download/v1.2.0/Gameboy.rbf",
        3_823_652,
        "23a71a717472f46623cb2ffab2639f1f",
    ),
    core(
        "GBA",
        "https://github.com/odelot/GBA_MiSTer/releases/download/v1.1.0/GBA.rbf",
        4_335_224,
        "770bdce784930734918692f24f25f545",
    ),
    core(
        "N64",
        "https://github.com/odelot/N64_MiSTer/releases/download/v1.0.0/N64.rbf",
        3_899_588,
        "89b19fcba08a08e4ef40d3eaca14f566",
    ),
    core(
        "PSX",
        "https://github.com/odelot/PSX_MiSTer/releases/download/v1.1.0/PSX.rbf",
        4_462_212,
        "667f0061c7a6333594f91bbcafb0acea",
    ),
    core(
        "MegaDrive",
        "https://github.com/odelot/MegaDrive_MiSTer/releases/download/v1.2/MegaDrive.rbf",
        4_302_860,
        "ba44684e4c23b38a69e9b423f248e022",
    ),
    core(
        "MegaCD",
        "https://github.com/odelot/MegaCD_MiSTer/releases/download/v1.0/MegaCD.rbf",
        4_174_296,
        "48d087d91e884ef3d4f67fc0f77b62d4",
    ),
    core(
        "SMS",
        "https://github.com/odelot/SMS_MiSTer/releases/download/v1.0/SMS.rbf",
        4_101_024,
        "9640164f0295b36f20d06de7d2c7f7f7",
    ),
    core(
        "NeoGeo",
        "https://github.com/odelot/Neogeo_MiSTer/releases/download/poc-v2/NeoGeo.rbf",
        3_910_604,
        "9990633aa1f355f9e59ba2b21706bbff",
    ),
    core(
        "TurboGrafx16",
        "https://github.com/odelot/TurboGrafx16_MiSTer/releases/download/poc-v2/TurboGrafx16.rbf",
        4_240_560,
        "a4a4d20591d95a92c9a1745f18ab51e5",
    ),
    core(
        "S32X",
        "https://github.com/odelot/S32X_MiSTer/releases/download/v1.0/S32X.rbf",
        4_265_784,
        "a4d2a3209ad0aca748243d0fe4902056",
    ),
    core(
        "Saturn",
        "https://github.com/odelot/Saturn_MiSTer/releases/download/v1.0/Saturn.rbf",
        4_638_144,
        "7950b325cce6f9d17f7d391d928711d5",
    ),
    core(
        "Atari7800",
        "https://github.com/odelot/Atari7800_MiSTer/releases/download/poc-v2/Atari7800.rbf",
        3_591_972,
        "28e2df19bef5ec27ca8a1b54055ea320",
    ),
    core(
        "VirtualBoy",
        "https://github.com/odelot/VirtualBoy_MiSTer/releases/download/v1.0/VirtualBoy.rbf",
        4_404_192,
        "ec9971f9713ede869510c8b1ad81f9ca",
    ),
];

/// What is installed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    /// `MiSTer_RA` exists.
    pub main: bool,
    /// The release the installer put there (`None`: not this installer's,
    /// Update_All's database's, or none).
    pub version: Option<String>,
    /// A previous Main is kept for the rollback.
    pub previous: bool,
    /// The installer recorded an install (the rollback can undo it).
    pub can_roll_back: bool,
    /// `MiSTer.ini`'s `[RA_*]` names a Main.
    pub ini_main: Option<String>,
}

/// The state file's keys.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct State {
    version: String,
    /// The `[RA_*]` `main=` value before the first install (`""`: none).
    previous_ini_main: String,
    /// A `MiSTer_RA` was there before the first install.
    had_main: bool,
}

impl State {
    fn parse(text: &str) -> Self {
        let mut s = Self::default();
        for line in text.lines() {
            match line.split_once('=') {
                Some(("version", v)) => v.trim().clone_into(&mut s.version),
                Some(("previous_ini_main", v)) => v.trim().clone_into(&mut s.previous_ini_main),
                Some(("had_main", v)) => s.had_main = v.trim() == "1",
                _ => {}
            }
        }
        s
    }

    fn text(&self) -> String {
        format!(
            "# MiSTerStation's install of odelot's RetroAchievements Main_MiSTer\n\
             version={}\nprevious_ini_main={}\nhad_main={}\n",
            self.version,
            self.previous_ini_main,
            u8::from(self.had_main)
        )
    }
}

fn read_state(fat: &Path) -> Option<State> {
    std::fs::read_to_string(fat.join(STATE_FILE))
        .ok()
        .map(|t| State::parse(&t))
}

/// What is installed under `fat` (Main's root).
#[must_use]
pub fn status(fat: &Path) -> Status {
    let state = read_state(fat);
    let ini_main = IniFile::open(&fat.join("MiSTer.ini"))
        .ok()
        .filter(IniFile::exists)
        .and_then(|f| f.doc.get(INI_SECTION, "main"));
    Status {
        main: fat.join(MAIN_FILE).is_file(),
        version: state
            .as_ref()
            .map(|s| s.version.clone())
            .filter(|v| !v.is_empty()),
        previous: fat.join(PREVIOUS_FILE).is_file(),
        can_roll_back: state.is_some(),
        ini_main,
    }
}

/// The files of an offline update folder: its mirror by URL, else its
/// [`LOCAL_FOLDER`] by the URL's file name. Never opens a socket.
pub struct FolderFetcher {
    mirror: MirrorFetcher,
    plain: PathBuf,
}

impl FolderFetcher {
    #[must_use]
    pub fn new(folder: &Path) -> Self {
        Self {
            mirror: MirrorFetcher::new(folder),
            plain: folder.join(LOCAL_FOLDER),
        }
    }

    /// The local file of `url`, if there is one.
    #[must_use]
    pub fn file_of(&self, url: &str) -> Option<PathBuf> {
        if let Some(p) = self.mirror.file_of(url).filter(|p| p.is_file()) {
            return Some(p);
        }
        let name = url.rsplit('/').next()?;
        Some(self.plain.join(name)).filter(|p| p.is_file())
    }
}

impl Fetcher for FolderFetcher {
    fn open(&self, url: &str) -> io::Result<Box<dyn Read + '_>> {
        let path = self.file_of(url).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!(
                    "{}: not in the offline update folder",
                    url.rsplit('/').next().unwrap_or(url)
                ),
            )
        })?;
        Ok(Box::new(std::fs::File::open(path)?))
    }
}

/// Why nothing (or not everything) was installed.
#[derive(Debug)]
pub enum InstallError {
    /// A file could not be read, or is not the pinned one: nothing
    /// changed.
    Fetch(String),
    /// Writing failed; what was written before stays (each file whole).
    Write(String),
    Cancelled,
}

impl std::fmt::Display for InstallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Fetch(e) | Self::Write(e) => f.write_str(e),
            Self::Cancelled => f.write_str("cancelled"),
        }
    }
}

impl std::error::Error for InstallError {}

fn fetch_error(e: fetch::FetchError) -> InstallError {
    match e {
        fetch::FetchError::Cancelled => InstallError::Cancelled,
        e => InstallError::Fetch(e.to_string()),
    }
}

fn write_error(what: &Path, e: &io::Error) -> InstallError {
    InstallError::Write(format!("{}: {e}", what.display()))
}

/// The members of the release's zip, checked.
struct Release {
    main: Vec<u8>,
    wav: Vec<u8>,
    cfg: Vec<u8>,
}

fn read_release(
    fetcher: &dyn Fetcher,
    pins: &Pins<'_>,
    cancel: &AtomicBool,
) -> Result<Release, InstallError> {
    let zip_pin = pins.zip;
    let (zip_bytes, t) = fetch::fetch_to_memory_max(fetcher, zip_pin.url, cancel, zip_pin.size)
        .map_err(fetch_error)?;
    check(zip_pin.url, zip_pin.size, zip_pin.md5, &t)?;
    let bad = |e: io::Error| InstallError::Fetch(format!("{}: {e}", zip_pin.url));
    let mut archive =
        zip::Archive::open(io::Cursor::new(zip_bytes), zip::Options::PYTHON).map_err(bad)?;
    let mut member = |name: &str, max: u64| -> Result<Vec<u8>, InstallError> {
        let i = archive
            .entries
            .iter()
            .position(|e| e.name == name)
            .ok_or_else(|| InstallError::Fetch(format!("{}: no {name}", zip_pin.url)))?;
        archive.read_to_vec(i, max).map_err(bad)
    };
    let main = member(&format!("{}/MiSTer", pins.folder), pins.main_size)?;
    let md5 = format!("{:x}", md5::compute(&main));
    if main.len() as u64 != pins.main_size || md5 != pins.main_md5 {
        return Err(InstallError::Fetch(format!(
            "{}/MiSTer: not the expected file",
            pins.folder
        )));
    }
    Ok(Release {
        main,
        wav: member(&format!("{}/achievement.wav", pins.folder), 1 << 20)?,
        cfg: member(&format!("{}/retroachievements.cfg", pins.folder), 64 << 10)?,
    })
}

fn check(url: &str, size: u64, md5: &str, t: &fetch::Transferred) -> Result<(), InstallError> {
    if t.size != size || !t.md5.eq_ignore_ascii_case(md5) {
        return Err(InstallError::Fetch(format!(
            "{}: not the expected file (size {} != {size} or MD5 differs)",
            url.rsplit('/').next().unwrap_or(url),
            t.size
        )));
    }
    Ok(())
}

/// What an install did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    /// Cores written (the others already held the pinned file).
    pub cores: usize,
    /// A previous `MiSTer_RA` is kept.
    pub previous_kept: bool,
    /// `MiSTer.ini` changed.
    pub ini_changed: bool,
}

/// Whether `path` already holds the pinned file (size, then MD5).
fn holds(path: &Path, size: u64, md5: &str) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.len() == size)
        && fetch::md5_file(path).is_some_and(|h| h.eq_ignore_ascii_case(md5))
}

/// Installs everything under `fat` from `fetcher` (see the module
/// documentation). Every core and the release are read and checked into
/// temporary files first; only then are they renamed into place.
///
/// # Errors
///
/// See [`InstallError`].
pub fn install(
    fat: &Path,
    fetcher: &dyn Fetcher,
    pins: &Pins<'_>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(&str),
) -> Result<Installed, InstallError> {
    progress("Main_MiSTer");
    let release = read_release(fetcher, pins, cancel)?;
    let cores_dir = fat.join(CORES_DIR);
    std::fs::create_dir_all(&cores_dir).map_err(|e| write_error(&cores_dir, &e))?;
    // the cores, to temporary names
    let mut staged: Vec<(PathBuf, PathBuf)> = Vec::new();
    let cleanup = |staged: &[(PathBuf, PathBuf)]| {
        for (tmp, _) in staged {
            let _ = std::fs::remove_file(tmp);
        }
    };
    for c in pins.cores {
        let dest = cores_dir.join(format!("{}.rbf", c.name));
        if holds(&dest, c.file.size, c.file.md5) {
            continue;
        }
        progress(c.name);
        let tmp = cores_dir.join(format!("{}.rbf.new", c.name));
        if let Err(e) = fetch::download_to(
            fetcher,
            c.file.url,
            &tmp,
            Some(c.file.md5),
            Some(c.file.size),
            cancel,
            &mut |_| {},
        ) {
            cleanup(&staged);
            return Err(fetch_error(e));
        }
        staged.push((tmp, dest));
    }
    // Main beside the official one, its predecessor kept
    let main = fat.join(MAIN_FILE);
    let main_tmp = fat.join(format!("{MAIN_FILE}.new"));
    if let Err(e) = write_executable(&main_tmp, &release.main) {
        cleanup(&staged);
        return Err(write_error(&main_tmp, &e));
    }
    let cores = staged.len();
    for (tmp, dest) in &staged {
        std::fs::rename(tmp, dest).map_err(|e| write_error(dest, &e))?;
    }
    let had_main = main.is_file();
    let recorded = read_state(fat);
    let previous = fat.join(PREVIOUS_FILE);
    // an upgrade of this installer's own Main: what the rollback puts back
    // is already kept, or nothing was there
    let own_upgrade = recorded
        .as_ref()
        .is_some_and(|s| previous.is_file() || !s.had_main)
        && pins
            .earlier
            .iter()
            .any(|(size, md5)| holds(&main, *size, md5));
    let previous_kept = had_main && !own_upgrade && !holds(&main, pins.main_size, pins.main_md5);
    if previous_kept {
        std::fs::rename(&main, &previous).map_err(|e| write_error(&main, &e))?;
    }
    std::fs::rename(&main_tmp, &main).map_err(|e| write_error(&main, &e))?;
    // the sound, the template when there is no configuration, launchers
    for (name, data, replace) in [
        ("achievement.wav", &release.wav, true),
        ("retroachievements.cfg", &release.cfg, false),
    ] {
        let path = fat.join(name);
        let same = std::fs::read(&path).is_ok_and(|d| d == *data);
        if !same && (replace || !path.exists()) {
            atomic::write_atomic(&path, data, None).map_err(|e| write_error(&path, &e))?;
        }
    }
    write_launchers(fat, pins)?;
    // MiSTer.ini, the value found recorded for the rollback
    let ini_path = fat.join("MiSTer.ini");
    let mut ini = IniFile::open(&ini_path).map_err(|e| InstallError::Write(e.to_string()))?;
    let found = ini.doc.get(INI_SECTION, "main").unwrap_or_default();
    let state = match recorded {
        // a reinstall keeps the value of the first install
        Some(s) => State {
            version: MAIN_TAG.to_owned(),
            ..s
        },
        None => State {
            version: MAIN_TAG.to_owned(),
            previous_ini_main: found,
            had_main,
        },
    };
    ini.doc
        .set(INI_SECTION, "main", MAIN_FILE)
        .map_err(|e| InstallError::Write(e.to_string()))?;
    let ini_changed = ini.save().map_err(|e| InstallError::Write(e.to_string()))?;
    let state_path = fat.join(STATE_FILE);
    if let Some(dir) = state_path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| write_error(dir, &e))?;
    }
    atomic::write_atomic(&state_path, state.text().as_bytes(), None)
        .map_err(|e| write_error(&state_path, &e))?;
    log::info!(
        "RetroAchievements Main {MAIN_TAG} installed ({cores} cores written, previous Main {})",
        if previous_kept { "kept" } else { "none" }
    );
    Ok(Installed {
        cores,
        previous_kept,
        ini_changed,
    })
}

/// Writes the missing `_RA_Cores/<core>.mgl` launchers, which load each
/// core as `RA_<core>` (so that `MiSTer.ini`'s `[RA_*]` section applies).
fn write_launchers(fat: &Path, pins: &Pins<'_>) -> Result<(), InstallError> {
    for c in pins.cores {
        let mgl = fat.join("_RA_Cores").join(format!("{}.mgl", c.name));
        if !mgl.exists() {
            let text = format!(
                "<mistergamedescription>\n    <rbf>{CORES_DIR}/{0}</rbf>\n    \
                 <setname same_dir=\"1\">RA_{0}</setname>\n</mistergamedescription>\n",
                c.name
            );
            atomic::write_atomic(&mgl, text.as_bytes(), None).map_err(|e| write_error(&mgl, &e))?;
        }
    }
    Ok(())
}

/// Writes an executable file (mode 755) atomically.
fn write_executable(path: &Path, data: &[u8]) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    atomic::write_atomic(path, data, None)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
}

/// Puts the previous Main back (see the module documentation).
///
/// # Errors
///
/// Nothing recorded to roll back, or a file could not be changed.
pub fn rollback(fat: &Path) -> Result<(), String> {
    let state = read_state(fat).ok_or("no install of MiSTerStation's to roll back")?;
    let main = fat.join(MAIN_FILE);
    let previous = fat.join(PREVIOUS_FILE);
    let ini_path = fat.join("MiSTer.ini");
    let had_previous = previous.is_file();
    // MiSTer.ini first: its selection as the first install found it
    let before = state.previous_ini_main.as_str();
    if ini_path.exists() && !before.eq_ignore_ascii_case(MAIN_FILE) {
        let mut ini = IniFile::open(&ini_path).map_err(|e| e.to_string())?;
        if before.is_empty() {
            ini.doc
                .remove_value(INI_SECTION, "main", MAIN_FILE)
                .map_err(|e| e.to_string())?;
        } else {
            ini.doc
                .set(INI_SECTION, "main", before)
                .map_err(|e| e.to_string())?;
        }
        ini.save().map_err(|e| e.to_string())?;
    }
    if had_previous {
        std::fs::rename(&previous, &main).map_err(|e| format!("{}: {e}", main.display()))?;
    } else if !state.had_main {
        match std::fs::remove_file(&main) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{}: {e}", main.display())),
        }
    }
    log::info!(
        "RetroAchievements Main rolled back ({})",
        if had_previous {
            "previous Main put back"
        } else if state.had_main {
            "the Main found kept"
        } else {
            "removed"
        }
    );
    std::fs::remove_file(fat.join(STATE_FILE)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests;
