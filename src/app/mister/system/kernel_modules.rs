//! Kernel modules for a Sinden lightgun on a stock MiSTer kernel (not
//! part of ES nor Batocera).
//!
//! A Sinden lightgun is a USB video class camera (`16d0:1097` and
//! `16d0:1098`) its daemon reads through V4L2. The stock MiSTer kernel
//! has no media support (`# CONFIG_MEDIA_SUPPORT is not set`), so the
//! V4L2/UVC drivers (`mc`, `videodev`, `videobuf2-*`, `uvc`, `uvcvideo`)
//! are built as modules for each stock kernel, outside of it, by the
//! public repository `trois-six/misterstation-kernel-modules`, and
//! installed like every other MiSTer file: by Downloader (MiSTer's
//! `downloader`/`update_all`, or this frontend's updater) from that
//! repository's database, once the user has enabled it (OPTIONAL
//! DATABASES, or the offer made when a Sinden is first seen), or, since the
//! owner's decision of 2026-11-27 (no internet means no modules and no
//! driver, so no Sinden support), fetched alone by the Sinden's
//! provisioning when a Sinden is plugged and none are installed for the
//! running kernel ([`install_modules`], `sinden_provision`: the updater's
//! run over that one database, once per plug, on the background worker).
//! See `docs/porting/mister-kernel-modules.md`.
//!
//! The modules are loaded by that provisioning, only **once the driver's
//! program is there** (a Sinden without its driver loads no module and
//! shows no module message), through [`ensure_loaded`]:
//!
//! 1. The running kernel has no UVC driver (no `/sys/module/uvcvideo`,
//!    which a kernel with UVC built in also has).
//! 2. The modules of the running kernel are those of
//!    `/media/fat/linux_modules/<uname -r>/<id>/`, `<id>` being the first
//!    16 hex digits of the SHA-256 of `/proc/version` (without its final
//!    newline): one folder per kernel build, found by path alone.
//! 3. Nothing is loaded unless all of these hold: the three folders down
//!    to the kernel's are folders and not symbolic links, and each file
//!    read is a regular file (opened with `O_NOFOLLOW`), owned by root or
//!    by the user running us, and not writable by group or others where
//!    the file system's modes mean anything (every file of the exFAT card
//!    has the mount's mode: there the bits say nothing); its
//!    `manifest.json` names exactly the running kernel (`kernel_release`
//!    equals `uname -r`, `proc_version` equals `/proc/version`, `id` is
//!    its hash); every module's size and SHA-256 equal the manifest's;
//!    every module's `vermagic` (its `.modinfo`) equals the manifest's,
//!    which starts with the running release. The manifest can only name
//!    files of that folder (`[A-Za-z0-9_-]+.ko`).
//! 4. The modules are loaded in the manifest's order with `init_module`
//!    from the very bytes checked (no file read between the check and the
//!    load). A module already loaded (`EEXIST`) is left as it is and
//!    never unloaded by us.
//!
//! This module's own watcher (a USB uevent socket, [`start`]) keeps two
//! jobs: when the last Sinden is unplugged, the modules loaded here
//! ([`record_loaded`]) are unloaded in reverse order with `O_NONBLOCK`
//! (one still in use, `EWOULDBLOCK`/`EBUSY`, stops the unloading, the rest
//! stays loaded); and the first time a Sinden is seen, the kernel modules
//! database is offered once if `downloader.ini` does not list it yet
//! (`optional_databases::offer_for_sinden`; it only edits the file). The
//! Sinden cores database has its own offer, made when the gun manager first
//! finds the gun (`guis::mister::sinden_cores`), so no database is offered
//! twice. No toast comes from here: a failure is a log line and a disabled
//! Sinden (`core::sinden`).
//!
//! # Cost
//!
//! Started in MiSTer mode only ([`start`]): one `NETLINK_KOBJECT_UEVENT`
//! socket watched by the main loop's wait (no thread, no timer), whose
//! filter reads the uevents (a few per USB device plugged) and looks for
//! a Sinden's `PRODUCT=`; and once at start, a listing of
//! `/sys/bus/usb/devices` with two small reads per USB device (RAM
//! files). With no Sinden plugged nothing else runs: no file of the
//! modules read, no module loaded, no poll. With one: the first time, a
//! worker reads `downloader.ini` for the offer; the provisioning's job
//! (`sinden_provision`) reads and checks the modules (about 0.6 MB, held
//! until loaded) once the driver is there, and the modules take about
//! 0.6 MB of kernel memory while loaded.

use std::cell::RefCell;
use std::ffi::CString;
use std::fmt;
use std::io::{self, Read};
use std::os::fd::BorrowedFd;
use std::path::{Path, PathBuf};

use super::Roots;
use super::update::catalog::{self, CatalogDb};
use super::update::json::{self, Json};
use super::update::{Setup, config, ini_edit};
use crate::core::components::system_status::events;
use crate::core::settings;
use crate::core::wait_fds::{self, Seen, Watch};
use crate::core::window;

/// The Sinden lightgun's USB vendor and products (the camera).
pub const SINDEN_VENDOR: u16 = 0x16d0;
pub const SINDEN_PRODUCTS: [u16; 2] = [0x1097, 0x1098];

/// The folder (under `/media/fat`) the modules database installs into.
pub const MODULES_FOLDER: &str = "linux_modules";

/// The setting recording that the Sinden databases were offered.
pub const OFFERED_SETTING: &str = "MiSTerStationSindenDatabasesOffered";

/// The manifest's format this code reads.
pub const MANIFEST_FORMAT: i64 = 1;

/// Bounds of what a kernel's folder may hold (a manifest is under 2 KB,
/// the largest module, videodev, about 330 KB).
pub const MAX_MANIFEST: u64 = 64 * 1024;
pub const MAX_MODULE: u64 = 4 * 1024 * 1024;
pub const MAX_MODULES: usize = 32;

/// One module of a kernel's folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleEntry {
    /// `uvcvideo.ko`: a plain file name.
    pub file: String,
    pub size: u64,
    pub sha256: [u8; 32],
}

impl ModuleEntry {
    /// The kernel's name of the module (`videobuf2-common.ko` is
    /// `videobuf2_common`).
    #[must_use]
    pub fn name(&self) -> String {
        self.file
            .strip_suffix(".ko")
            .unwrap_or(&self.file)
            .replace('-', "_")
    }
}

/// A kernel's `manifest.json` (fields not listed here are ignored).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// The kernel's id ([`kernel_id`]).
    pub id: String,
    pub kernel_release: String,
    pub proc_version: String,
    pub vermagic: String,
    /// In load order.
    pub modules: Vec<ModuleEntry>,
}

/// The running kernel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningKernel {
    /// `uname -r`.
    pub release: String,
    /// `/proc/version` without its final newline.
    pub proc_version: String,
}

/// Why no module was loaded (each a message for the user).
#[derive(Debug)]
pub enum Error {
    /// No `linux_modules` folder: the modules database is not installed.
    NotInstalled,
    /// No modules for the running kernel: newer than the last build (they
    /// come with a later update), or not a stock kernel.
    NoModules { release: String },
    /// The manifest is not a valid one.
    BadManifest(String),
    /// The manifest is for another kernel.
    OtherKernel { manifest: String, running: String },
    /// A file or folder of the modules is not what it must be before it
    /// is even read (a link, not a regular file, another user's, writable
    /// by other users).
    Rejected { path: String, why: &'static str },
    /// A module's size or hash differs from the manifest's.
    BadModule { file: String },
    /// A module's vermagic is not the running kernel's.
    Vermagic { file: String, found: String },
    /// The kernel refused a module.
    Load { file: String, error: io::Error },
    /// The running kernel or a file could not be read.
    Io(io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotInstalled => write!(f, "no {MODULES_FOLDER} folder (database not installed)"),
            Error::NoModules { release } => {
                write!(f, "no modules installed for the running kernel {release}")
            }
            Error::BadManifest(e) => write!(f, "invalid manifest: {e}"),
            Error::OtherKernel { manifest, running } => write!(
                f,
                "the manifest is for \"{manifest}\", the running kernel is \"{running}\""
            ),
            Error::Rejected { path, why } => write!(f, "{path} is not used: {why}"),
            Error::BadModule { file } => write!(f, "{file} does not match the manifest"),
            Error::Vermagic { file, found } => {
                write!(f, "{file} has the vermagic \"{found}\", not the kernel's")
            }
            Error::Load { file, error } => write!(f, "loading {file} failed: {error}"),
            Error::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for Error {}

/// A kernel's id: the first 16 hex digits of the SHA-256 of its
/// `/proc/version` (no final newline), the name of its folder.
#[must_use]
pub fn kernel_id(proc_version: &str) -> String {
    let digest = ring::digest::digest(&ring::digest::SHA256, proc_version.as_bytes());
    hex(&digest.as_ref()[..8])
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes
        .iter()
        .fold(String::with_capacity(2 * bytes.len()), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

fn parse_sha256(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(text.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(out)
}

/// A module file name a manifest may use: `[A-Za-z0-9_-]+.ko`, so that it
/// stays inside the kernel's folder.
fn is_module_file_name(name: &str) -> bool {
    name.strip_suffix(".ko").is_some_and(|stem| {
        !stem.is_empty()
            && stem
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    })
}

/// A kernel release usable as a folder name (`6.18.38-MiSTer`).
fn is_release_name(release: &str) -> bool {
    !release.is_empty()
        && !release.starts_with('.')
        && release
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
}

/// Parses a `manifest.json`.
///
/// # Errors
///
/// The manifest is not a valid one ([`Error::BadManifest`]).
pub fn parse_manifest(bytes: &[u8]) -> Result<Manifest, Error> {
    let bad = |what: &str| Error::BadManifest(what.to_owned());
    let root = json::parse(bytes).map_err(|e| Error::BadManifest(e.to_string()))?;
    if root.get("format").and_then(Json::as_i64) != Some(MANIFEST_FORMAT) {
        return Err(bad("unknown format"));
    }
    let text = |key: &str| {
        root.str_of(key)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| bad(key))
    };
    let list = root
        .get("modules")
        .and_then(Json::as_arr)
        .ok_or_else(|| bad("modules"))?;
    if list.is_empty() || list.len() > MAX_MODULES {
        return Err(bad("modules"));
    }
    let mut modules: Vec<ModuleEntry> = Vec::with_capacity(list.len());
    for m in list {
        let file = m
            .str_of("file")
            .filter(|f| is_module_file_name(f))
            .ok_or_else(|| bad("module file"))?;
        let size = m
            .get("size")
            .and_then(Json::as_i64)
            .and_then(|s| u64::try_from(s).ok())
            .filter(|&s| s > 0 && s <= MAX_MODULE)
            .ok_or_else(|| bad("module size"))?;
        let sha256 = m
            .str_of("sha256")
            .and_then(parse_sha256)
            .ok_or_else(|| bad("module sha256"))?;
        let entry = ModuleEntry {
            file: file.to_owned(),
            size,
            sha256,
        };
        if modules.iter().any(|e| e.name() == entry.name()) {
            return Err(bad("module listed twice"));
        }
        modules.push(entry);
    }
    Ok(Manifest {
        id: text("id")?,
        kernel_release: text("kernel_release")?,
        proc_version: text("proc_version")?,
        vermagic: text("vermagic")?,
        modules,
    })
}

/// Whether a manifest is for the running kernel: the same release, the
/// same `/proc/version` (compiler, build number and time stamp
/// included), its id, and a vermagic for that release.
///
/// # Errors
///
/// [`Error::OtherKernel`] when it is for another kernel.
pub fn check_kernel(manifest: &Manifest, running: &RunningKernel) -> Result<(), Error> {
    if manifest.kernel_release != running.release
        || manifest.proc_version != running.proc_version
        || manifest.id != kernel_id(&running.proc_version)
        || !manifest
            .vermagic
            .strip_prefix(&running.release)
            .is_some_and(|rest| rest.starts_with(' '))
    {
        return Err(Error::OtherKernel {
            manifest: manifest.proc_version.clone(),
            running: running.proc_version.clone(),
        });
    }
    Ok(())
}

/// The `vermagic=` of a module image's `.modinfo` (its NUL-separated
/// `key=value` strings); `None` when there is none, or two different.
#[must_use]
pub fn modinfo_vermagic(image: &[u8]) -> Option<&str> {
    const KEY: &[u8] = b"vermagic=";
    let mut found: Option<&[u8]> = None;
    let mut from = 0;
    while let Some(at) = image[from..]
        .windows(KEY.len())
        .position(|w| w == KEY)
        .map(|p| from + p)
    {
        from = at + KEY.len();
        // a modinfo string starts after a NUL
        if at > 0 && image[at - 1] != 0 {
            continue;
        }
        let value = image[from..].split(|&b| b == 0).next().unwrap_or_default();
        if found.is_some_and(|f| f != value) {
            return None;
        }
        found = Some(value);
    }
    found.and_then(|v| std::str::from_utf8(v).ok())
}

/// Whether a module's bytes are the manifest's: size, SHA-256, then its
/// vermagic.
///
/// # Errors
///
/// [`Error::BadModule`] or [`Error::Vermagic`] when they differ.
pub fn verify_module(entry: &ModuleEntry, bytes: &[u8], vermagic: &str) -> Result<(), Error> {
    let digest = ring::digest::digest(&ring::digest::SHA256, bytes);
    if bytes.len() as u64 != entry.size || digest.as_ref() != entry.sha256 {
        return Err(Error::BadModule {
            file: entry.file.clone(),
        });
    }
    match modinfo_vermagic(bytes) {
        Some(v) if v == vermagic => Ok(()),
        found => Err(Error::Vermagic {
            file: entry.file.clone(),
            found: found.unwrap_or_default().to_owned(),
        }),
    }
}

/// What the loading needs from the system (a fake in the tests).
pub trait System: Send + Sync {
    /// `uname -r` and `/proc/version`.
    ///
    /// # Errors
    ///
    /// Why `/proc/version` cannot be read.
    fn running_kernel(&self) -> io::Result<RunningKernel>;
    /// Whether the kernel already drives UVC cameras (built in, or the
    /// modules loaded).
    fn has_uvc(&self) -> bool;
    /// Whether UVC is built into the kernel (no module to load, ever): a
    /// loaded module has an `initstate`, a built-in one has none.
    fn uvc_builtin(&self) -> bool {
        self.has_uvc()
    }
    /// `init_module` of a module image.
    ///
    /// # Errors
    ///
    /// The kernel's refusal (`EEXIST`: already loaded).
    fn load(&self, image: &[u8]) -> io::Result<()>;
    /// `delete_module(name, O_NONBLOCK)`.
    ///
    /// # Errors
    ///
    /// The kernel's refusal (`EWOULDBLOCK`, `EBUSY`: in use).
    fn unload(&self, name: &str) -> io::Result<()>;
}

/// The real system, under `roots` (`/proc`, `/sys`).
pub struct LinuxSystem {
    pub roots: Roots,
}

impl System for LinuxSystem {
    fn running_kernel(&self) -> io::Result<RunningKernel> {
        let uname = rustix::system::uname();
        let release = uname.release().to_string_lossy().into_owned();
        let version = std::fs::read_to_string(self.roots.proc_dir.join("version"))?;
        Ok(RunningKernel {
            release,
            proc_version: version.trim_end_matches('\n').to_owned(),
        })
    }

    fn has_uvc(&self) -> bool {
        self.roots.sys.join("module/uvcvideo").exists()
    }

    fn uvc_builtin(&self) -> bool {
        let module = self.roots.sys.join("module/uvcvideo");
        module.exists() && !module.join("initstate").exists()
    }

    fn load(&self, image: &[u8]) -> io::Result<()> {
        rustix::system::init_module(image, c"").map_err(io::Error::from)
    }

    fn unload(&self, name: &str) -> io::Result<()> {
        let name = CString::new(name).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
        rustix::system::delete_module(&name, libc::O_NONBLOCK).map_err(io::Error::from)
    }
}

/// The folder of a kernel's modules:
/// `<media_fat>/linux_modules/<release>/<id>`.
#[must_use]
pub fn modules_dir(media_fat: &Path, running: &RunningKernel) -> PathBuf {
    media_fat
        .join(MODULES_FOLDER)
        .join(&running.release)
        .join(kernel_id(&running.proc_version))
}

/// The owners a file of the modules may have: root, which is what
/// Downloader runs as and what `/media/fat` is mounted with, or the user
/// running us (a run as a user, and the tests).
fn owner_is_trusted(uid: u32) -> bool {
    uid == 0 || uid == rustix::process::geteuid().as_raw()
}

/// Whether the mode bits of one file say anything about who may write it
/// on the file system `media_fat` is on. `/media/fat` is an exFAT card:
/// every file there has the mount's mode, so a module is "writable by
/// everyone" exactly as the mount point itself is and the bits mean
/// nothing; where they do mean something (ext4 on a USB drive), the mount
/// point is not writable by other users.
fn modes_are_meaningful(media_fat: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(media_fat).is_ok_and(|m| m.mode() & 0o022 == 0)
}

/// Checks what a file or folder of the modules is before it is used: the
/// expected kind (never a symbolic link: `meta` is an `lstat`, or the
/// `fstat` of a descriptor opened with `O_NOFOLLOW`), an owner of
/// [`owner_is_trusted`], and, where the modes mean something, no write
/// bit for group or others.
///
/// # Errors
///
/// [`Error::Rejected`], naming the check that failed.
fn check_entry(
    path: &Path,
    meta: &std::fs::Metadata,
    dir: bool,
    strict_mode: bool,
) -> Result<(), Error> {
    use std::os::unix::fs::MetadataExt;
    let rejected = |why: &'static str| {
        Err(Error::Rejected {
            path: path.display().to_string(),
            why,
        })
    };
    if meta.is_symlink() {
        return rejected("a symbolic link");
    }
    if dir && !meta.is_dir() {
        return rejected("not a folder");
    }
    if !dir && !meta.is_file() {
        return rejected("not a regular file");
    }
    if !owner_is_trusted(meta.uid()) {
        return rejected("owned by another user");
    }
    if strict_mode && meta.mode() & 0o022 != 0 {
        return rejected("writable by other users");
    }
    Ok(())
}

/// Reads a file of the modules, at most `limit` bytes, checked by
/// [`check_entry`] first: opened with `O_NOFOLLOW` and checked through
/// that descriptor, so what is read is what was checked.
fn read_bounded(path: &Path, limit: u64, strict_mode: bool) -> Result<Vec<u8>, Error> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .map_err(|e| match e.raw_os_error() {
            // O_NOFOLLOW on a symbolic link
            Some(libc::ELOOP) => Error::Rejected {
                path: path.display().to_string(),
                why: "a symbolic link",
            },
            _ => Error::Io(e),
        })?;
    let meta = file.metadata().map_err(Error::Io)?;
    check_entry(path, &meta, false, strict_mode)?;
    let mut data = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut data)
        .map_err(Error::Io)?;
    if data.len() as u64 > limit {
        return Err(Error::BadManifest(format!(
            "{} is too large",
            path.display()
        )));
    }
    Ok(data)
}

/// The checked modules of the running kernel: its manifest and the
/// modules' bytes, in load order.
#[derive(Debug, Clone)]
pub struct Package {
    pub manifest: Manifest,
    pub modules: Vec<Vec<u8>>,
}

/// Reads and checks the installed modules of the running kernel.
///
/// # Errors
///
/// Why nothing can be loaded: not installed, no folder for this kernel, a check that fails, a file that cannot be read.
pub fn read_installed(media_fat: &Path, running: &RunningKernel) -> Result<Package, Error> {
    let no_modules = || {
        if media_fat.join(MODULES_FOLDER).is_dir() {
            Error::NoModules {
                release: running.release.clone(),
            }
        } else {
            Error::NotInstalled
        }
    };
    if !is_release_name(&running.release) {
        return Err(no_modules());
    }
    // The three folders down to the kernel's: real folders, no link out
    // of `linux_modules`, the right owner (the names cannot escape it:
    // MODULES_FOLDER and the id are ours, the release is checked above).
    let strict_mode = modes_are_meaningful(media_fat);
    let dir = modules_dir(media_fat, running);
    // the id, the release, `linux_modules`, outermost first
    let mut chain: Vec<&Path> = dir.ancestors().take(3).collect();
    chain.reverse();
    for folder in chain {
        match std::fs::symlink_metadata(folder) {
            Ok(meta) => check_entry(folder, &meta, true, strict_mode)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(no_modules()),
            Err(e) => return Err(Error::Io(e)),
        }
    }
    let manifest_bytes = match read_bounded(&dir.join("manifest.json"), MAX_MANIFEST, strict_mode) {
        Err(Error::Io(e)) if e.kind() == io::ErrorKind::NotFound => return Err(no_modules()),
        r => r?,
    };
    let manifest = parse_manifest(&manifest_bytes)?;
    check_kernel(&manifest, running)?;
    let mut modules = Vec::with_capacity(manifest.modules.len());
    for entry in &manifest.modules {
        let bytes = read_bounded(&dir.join(&entry.file), entry.size, strict_mode)?;
        verify_module(entry, &bytes, &manifest.vermagic)?;
        modules.push(bytes);
    }
    Ok(Package { manifest, modules })
}

/// What [`ensure_loaded`] did.
#[derive(Debug, PartialEq, Eq)]
pub enum Loaded {
    /// The kernel drives UVC cameras itself: nothing to do.
    Builtin,
    /// The modules are in; `ours` are those loaded here (the others were
    /// already loaded), in load order.
    Modules { ours: Vec<String> },
}

/// Loads the installed modules of the running kernel, unless it drives
/// UVC cameras itself.
///
/// # Errors
///
/// As [`read_installed`], or the module the kernel refused.
pub fn ensure_loaded(system: &dyn System, media_fat: &Path) -> Result<Loaded, Error> {
    if system.has_uvc() {
        return Ok(Loaded::Builtin);
    }
    let running = system.running_kernel().map_err(Error::Io)?;
    let package = read_installed(media_fat, &running)?;
    load_package(system, &package)
}

/// Loads a checked package's modules in order. On a failure, unloads
/// those loaded here.
///
/// # Errors
///
/// [`Error::Load`]: the module the kernel refused.
pub fn load_package(system: &dyn System, package: &Package) -> Result<Loaded, Error> {
    let mut ours = Vec::new();
    for (entry, image) in package.manifest.modules.iter().zip(&package.modules) {
        match system.load(image) {
            Ok(()) => ours.push(entry.name()),
            Err(e) if e.raw_os_error() == Some(libc::EEXIST) => {}
            Err(error) => {
                unload(system, &ours);
                return Err(Error::Load {
                    file: entry.file.clone(),
                    error,
                });
            }
        }
    }
    log::info!(
        "Sinden: kernel modules loaded for {} ({})",
        package.manifest.kernel_release,
        ours.join(", ")
    );
    Ok(Loaded::Modules { ours })
}

/// The Sinden databases to offer that `downloader.ini`
/// (`<media_fat>/downloader.ini`) does not list: the kernel modules,
/// unless the kernel drives UVC cameras itself (the Sinden cores are
/// offered by `guis::mister::sinden_cores`). A file that cannot be read
/// counts as listing none (adding then reports its error).
pub fn databases_to_offer(media_fat: &Path, builtin: bool) -> Vec<&'static CatalogDb> {
    if builtin {
        return Vec::new();
    }
    let base = media_fat.to_string_lossy();
    let ini = media_fat.join("downloader.ini");
    let config =
        config::read(&ini, &base).unwrap_or_else(|_| config::Config::defaults(&base, ini.clone()));
    [catalog::KERNEL_MODULES_SECTION]
        .into_iter()
        .filter(|&s| ini_edit::place(&config, s) == ini_edit::Place::Absent)
        .filter_map(catalog::find)
        .collect()
}

/// Replaces [`catalog`]'s URL of the modules database (tests, a copy on the
/// SD card).
pub const DB_ENV: &str = "MISTERSTATION_KERNEL_MODULES_DB";

/// Where the modules database is: [`DB_ENV`], else the catalog's.
#[must_use]
pub fn database_url() -> String {
    std::env::var(DB_ENV)
        .ok()
        .filter(|v| !v.is_empty())
        .or_else(|| catalog::find(catalog::KERNEL_MODULES_SECTION).map(|d| d.db_url.to_owned()))
        .unwrap_or_default()
}

/// Installs the modules database at `db_url` on its own (the updater's run
/// over that database alone: its checks and atomic installs), whether or
/// not `downloader.ini` lists it. Blocking: a worker thread. A clock that
/// is not set fails at once for an HTTPS source (no waiting: with no
/// network there is nothing to wait for).
///
/// # Errors
///
/// Why nothing was installed (no clock, no network, another update
/// running, a file that failed its checks).
pub fn install_modules(
    setup: &Setup,
    db_url: &str,
    fetcher: Option<&dyn super::update::fetch::Fetcher>,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<(), String> {
    if db_url.starts_with("https") && !super::update::clock::status(&setup.roots.sys).usable() {
        return Err("the clock is not set".to_owned());
    }
    let section = config::DbSection {
        id: catalog::KERNEL_MODULES_SECTION.to_owned(),
        db_url: db_url.to_owned(),
        description: None,
        filter: None,
        source: setup.ini.clone(),
    };
    let report =
        super::update::run_database(setup, section, fetcher, cancel).map_err(|e| e.to_string())?;
    if report.cancelled {
        return Err("cancelled".to_owned());
    }
    if !report.failed_dbs.is_empty() || !report.failed_files.is_empty() {
        return Err(report
            .warnings
            .first()
            .cloned()
            .unwrap_or_else(|| "the database could not be installed".to_owned()));
    }
    Ok(())
}

/// Unloads `modules` (in load order) in reverse order; stops at the first
/// one the kernel keeps (in use). Returns the names still loaded.
pub fn unload(system: &dyn System, modules: &[String]) -> Vec<String> {
    for (i, name) in modules.iter().enumerate().rev() {
        if let Err(e) = system.unload(name) {
            log::warn!("Sinden: kernel module {name} stays loaded: {e}");
            return modules[..=i].to_vec();
        }
    }
    Vec::new()
}

/// What a uevent says about a Sinden.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SindenEvent {
    Added,
    Removed,
}

/// Whether `id` (`PRODUCT=` value `vvvv/pppp/bcd`, hex without leading
/// zeros) is a Sinden's.
fn is_sinden_product(id: &[u8]) -> bool {
    let Ok(id) = std::str::from_utf8(id) else {
        return false;
    };
    let mut parts = id.split('/');
    let (Some(v), Some(p)) = (parts.next(), parts.next()) else {
        return false;
    };
    u16::from_str_radix(v, 16) == Ok(SINDEN_VENDOR)
        && u16::from_str_radix(p, 16).is_ok_and(|p| SINDEN_PRODUCTS.contains(&p))
}

/// A USB device uevent of a Sinden being added or removed.
#[must_use]
pub fn sinden_uevent(datagram: &[u8]) -> Option<SindenEvent> {
    let mut action = None;
    let mut usb = false;
    let mut device = false;
    let mut sinden = false;
    for field in datagram.split(|&b| b == 0) {
        match field {
            b"ACTION=add" => action = Some(SindenEvent::Added),
            b"ACTION=remove" => action = Some(SindenEvent::Removed),
            b"SUBSYSTEM=usb" => usb = true,
            b"DEVTYPE=usb_device" => device = true,
            _ => {
                if let Some(id) = field.strip_prefix(b"PRODUCT=") {
                    sinden = is_sinden_product(id);
                }
            }
        }
    }
    action.filter(|_| usb && device && sinden)
}

/// How many Sindens are plugged (`<sys>/bus/usb/devices/*/idVendor` and
/// `idProduct`).
#[must_use]
pub fn count_sindens(sys: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(sys.join("bus/usb/devices")) else {
        return 0;
    };
    let id = |dir: &Path, name: &str| {
        std::fs::read_to_string(dir.join(name))
            .ok()
            .and_then(|s| u16::from_str_radix(s.trim(), 16).ok())
    };
    entries
        .flatten()
        .filter(|e| {
            // interfaces (1-1:1.0) have no ids
            let dir = e.path();
            !e.file_name().as_encoded_bytes().contains(&b':')
                && id(&dir, "idVendor") == Some(SINDEN_VENDOR)
                && id(&dir, "idProduct").is_some_and(|p| SINDEN_PRODUCTS.contains(&p))
        })
        .count()
}

/// The watcher's state (UI thread).
#[derive(Default)]
struct State {
    roots: Option<Roots>,
    _watch: Option<Watch>,
    /// Whether a worker runs.
    worker: Worker,
    /// The modules loaded here, in load order.
    loaded: Vec<String>,
    /// The databases were offered (this run, or [`OFFERED_SETTING`]).
    offered: bool,
}

/// The worker of [`State`].
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Worker {
    #[default]
    Idle,
    Busy,
    /// Busy, and a change came meanwhile: look again after it.
    BusyRescan,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

/// Starts watching for Sindens (MiSTer mode only) and handles one
/// already plugged.
pub fn start() {
    if !crate::app::mister::framebuffer::is_mister() {
        return;
    }
    let watch = match events::uevent_socket() {
        Ok(fd) => Some(wait_fds::watch(fd, uevent_filter, on_uevent)),
        Err(e) => {
            log::warn!("Sinden: no USB device events ({e}): only a gun plugged at start is seen");
            None
        }
    };
    start_with(Roots::system(), watch);
}

fn start_with(roots: Roots, watch: Option<Watch>) {
    STATE.with_borrow_mut(|s| {
        *s = Some(State {
            roots: Some(roots),
            _watch: watch,
            ..State::default()
        });
    });
    look();
}

/// Stops watching (quitting); the modules stay loaded.
pub fn stop() {
    drop(STATE.with_borrow_mut(Option::take));
}

fn uevent_filter(fd: BorrowedFd<'_>) -> Seen {
    events::drain(fd, |d| sinden_uevent(d).is_some())
}

fn on_uevent(failed: bool) {
    if failed {
        log::error!("Sinden: the USB device events failed");
        return;
    }
    look();
}

/// What a worker does.
#[derive(Debug, PartialEq, Eq)]
enum Job {
    /// Look for the databases to offer.
    Offer,
    Unload(Vec<String>),
}

/// The job for `sindens` plugged guns (UI thread), if any.
fn next_job(s: &mut State, sindens: usize) -> Option<Job> {
    if s.worker != Worker::Idle {
        s.worker = Worker::BusyRescan;
        return None;
    }
    if sindens == 0 {
        if s.loaded.is_empty() {
            return None;
        }
        s.worker = Worker::Busy;
        return Some(Job::Unload(std::mem::take(&mut s.loaded)));
    }
    if !s.offered && settings::get_bool_or(OFFERED_SETTING, false) {
        s.offered = true;
    }
    if s.offered {
        return None;
    }
    s.worker = Worker::Busy;
    Some(Job::Offer)
}

/// Counts the Sindens and offers the databases or unloads the modules on a
/// worker thread (one at a time; a change meanwhile looks again after it).
/// The modules are loaded by the Sinden's provisioning, once the driver is
/// there ([`install_modules`], `sinden_provision`), never from here.
fn look() {
    let job = with_state(|s| {
        let roots = s.roots.clone()?;
        let sindens = count_sindens(&roots.sys);
        next_job(s, sindens).map(|job| (roots, job))
    })
    .flatten();
    let Some((roots, job)) = job else {
        return;
    };
    let ui = window::ui_thread();
    let spawned = std::thread::Builder::new()
        .name("kernel-modules".into())
        .stack_size(super::update::STACK_SIZE)
        .spawn(move || {
            let system = LinuxSystem {
                roots: roots.clone(),
            };
            let done = run(job, &system, &roots.media_fat);
            ui.post(move || finished(done));
        });
    if let Err(e) = spawned {
        log::error!("Sinden: cannot start the kernel module worker: {e}");
        with_state(|s| s.worker = Worker::Idle);
    }
}

/// What a job leaves: the modules still loaded after an unload, the
/// databases to offer.
#[derive(Debug, Default)]
struct Done {
    loaded: Vec<String>,
    offer: Option<Vec<&'static CatalogDb>>,
}

fn run(job: Job, system: &dyn System, media_fat: &Path) -> Done {
    match job {
        Job::Unload(modules) => Done {
            loaded: unload(system, &modules),
            ..Done::default()
        },
        Job::Offer => Done {
            offer: Some(databases_to_offer(media_fat, system.uvc_builtin())),
            ..Done::default()
        },
    }
}

fn finished(done: Done) {
    let again = with_state(|s| {
        let again = s.worker == Worker::BusyRescan;
        s.worker = Worker::Idle;
        s.loaded.extend(done.loaded);
        if done.offer.is_some() {
            s.offered = true;
        }
        again
    });
    if let Some(dbs) = done.offer {
        settings::set_bool(OFFERED_SETTING, true);
        settings::save_file();
        if !dbs.is_empty() {
            crate::app::guis::mister::optional_databases::offer_for_sinden(&dbs);
        }
    }
    if again == Some(true) {
        look();
    }
}

/// Records modules the Sinden's provisioning loaded, so that the last
/// Sinden's unplug unloads them (UI thread).
pub fn record_loaded(modules: Vec<String>) {
    with_state(|s| s.loaded.extend(modules));
}

#[cfg(test)]
mod tests;
