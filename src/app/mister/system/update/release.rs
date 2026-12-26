//! A MiSTerStation release (`scripts/package-release.sh mister`'s tarball)
//! installed from an offline update folder ([`super::local`]): what
//! `resources/mister/install.sh` does over SSH, from the menu.
//!
//! 1. `<tarball>.sha256` (sha256sum's line, written next to the tarball by
//!    the release script) is required; the tarball's SHA-256 is computed
//!    while it is unpacked and must match it.
//! 2. The tarball (gzip, ustar or GNU tar: regular files and folders only;
//!    links, devices, absolute paths and `..` are refused, as is a member
//!    outside its one top-level folder) is unpacked to a staging folder
//!    next to MiSTerStation (`/media/fat/misterstation/.offline-update.tmp`,
//!    on the same file system as every destination, so each file is put in
//!    place by a `rename`), at most [`MAX_UNPACKED`] bytes.
//! 3. Every file must be listed in the release's `SHA256SUMS` with its
//!    SHA-256, and `misterstation` must be an ARM (32-bit) ELF program:
//!    the Raspberry Pi's release, or a host build, is refused.
//! 4. Only then is anything installed: `resources/`, `tools/`, the licences
//!    (`LICENSE`, `LICENSES/`, the third-party notices) in `licenses/`
//!    next to MiSTerStation, the menu core
//!    `misterstation-menu.rbf` (when the release has one), the launcher
//!    `mister/misterstation.sh` as `/media/fat/Scripts/misterstation.sh`,
//!    `mister/es_systems.cfg` as `.emulationstation/es_systems.cfg` or, when
//!    the user edited the one there, `es_systems.cfg.new` beside it
//!    (`install.sh` keeps the user's file the same way), and
//!    `misterstation` last. `mister/es_systems.cfg` and `mister/setup.sh`
//!    also go to `mister/` next to MiSTerStation, for the launcher. The
//!    file counts as edited unless its SHA-256
//!    is the one recorded in [`ES_SYSTEMS_SUM`] when a release installed
//!    it; a release's `es_systems.cfg` put in place is recorded there and
//!    a stale `es_systems.cfg.new` removed. A `sync()`
//!    comes before the renames and after them.
//! 5. A systems catalogue installed from UPDATES > SYSTEMS CATALOGUE
//!    (`~/.emulationstation/mister-catalogue/es_systems.cfg`, which the
//!    systems load instead of `es_systems.cfg` while it is newer) is
//!    replaced by the release's `mister/es_systems.cfg` when the release's
//!    `catalogue-revision` is newer than its revision (or it has none: a
//!    damaged file), the installed one kept as the previous one
//!    (`systems_catalogue::install`); an installed catalogue as new or
//!    newer stays. Without an installed catalogue nothing more is done.
//!    Otherwise the release's catalogue would be left in
//!    `es_systems.cfg.new` (the user's `es_systems.cfg` is kept) while the
//!    older installed one went on being loaded. `install.sh` does the
//!    same.
//!
//! The running program keeps its file (a `rename` replaces the name, not
//! the open inode): the new version runs from the next start. Any failure
//! before step 4 removes the staging folder and changes nothing installed.
//! Not cancellable once step 4 has started (renames only).

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::app::mister::system::Roots;

/// The most a release may unpack to (a release is about 40 MB).
pub const MAX_UNPACKED: u64 = 512 * 1024 * 1024;

/// The staging folder, under MiSTerStation's folder.
pub const STAGING: &str = ".offline-update.tmp";

/// `e_machine` of a 32-bit ARM ELF program (`EM_ARM`).
const EM_ARM: u16 = 40;

/// Where a release is installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseSetup {
    /// `/media/fat/misterstation`.
    pub dir: PathBuf,
    /// `/media/fat/Scripts`.
    pub scripts: PathBuf,
}

impl ReleaseSetup {
    /// `roots`' places (the real ones: [`Roots::system`]).
    #[must_use]
    pub fn for_roots(roots: &Roots) -> Self {
        Self {
            dir: roots.media_fat.join("misterstation"),
            scripts: roots.media_fat.join("Scripts"),
        }
    }
}

/// What was installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    /// The release's name (the tarball's, without `.tar.gz`).
    pub name: String,
    /// The files put in place.
    pub files: usize,
    /// The user's `es_systems.cfg` was kept: the release's is beside it
    /// as `es_systems.cfg.new`.
    pub es_systems_new: bool,
    /// The revision of the release's systems catalogue when it replaced
    /// the installed one (step 5 of the module documentation).
    pub catalogue: Option<u32>,
}

/// Installs the release `tarball` (see the module documentation).
///
/// # Errors
///
/// Why nothing was installed (no or a wrong checksum, a corrupt or
/// unexpected tarball, a file missing from `SHA256SUMS`, not a DE10-Nano
/// program, a write that failed), or, once files were being put in place,
/// the rename that failed.
pub fn install(
    tarball: &Path,
    setup: &ReleaseSetup,
    cancel: &AtomicBool,
) -> Result<Installed, String> {
    let file_name = tarball
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let name = file_name
        .strip_suffix(super::local::RELEASE_SUFFIX)
        .unwrap_or(&file_name)
        .to_owned();
    let expected = read_checksum(tarball)?;
    let staging = setup.dir.join(STAGING);
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(|e| format!("{}: {e}", staging.display()))?;
    let result = (|| {
        let hashes = unpack(tarball, &staging, &expected, cancel)?;
        verify(&staging, &hashes)?;
        let catalogue = newer_catalogue(&staging, setup, &hashes);
        let mut installed = put_in_place(&staging, setup, &hashes, name.clone())?;
        installed.catalogue = catalogue.and_then(|(revision, data)| {
            let user_es = user_es(setup);
            match super::systems_catalogue::install(&user_es, &data) {
                Ok(()) => {
                    log::info!(
                        "MiSTer: the release's systems catalogue (revision {revision}) replaces the installed one"
                    );
                    Some(revision)
                }
                Err(e) => {
                    log::warn!("MiSTer: the release's systems catalogue was not installed: {e}");
                    None
                }
            }
        });
        Ok(installed)
    })();
    let _ = std::fs::remove_dir_all(&staging);
    match &result {
        Ok(i) => log::info!(
            "MiSTer: MiSTerStation {} installed ({} files)",
            i.name,
            i.files
        ),
        Err(e) => log::warn!("MiSTer: MiSTerStation {name} not installed: {e}"),
    }
    result
}

/// The SHA-256 of `<tarball>.sha256`.
fn read_checksum(tarball: &Path) -> Result<String, String> {
    let mut path = tarball.as_os_str().to_owned();
    path.push(".sha256");
    let path = PathBuf::from(path);
    let text = std::fs::read_to_string(&path).map_err(|e| {
        format!(
            "{}: {e} (the release cannot be checked without it)",
            path.display()
        )
    })?;
    let hex = text
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("{}: not a SHA-256", path.display()));
    }
    Ok(hex)
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::with_capacity(64), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// A reader computing the SHA-256 of what goes through it.
struct Hashing<R> {
    inner: R,
    ctx: ring::digest::Context,
}

impl<R: Read> Read for Hashing<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.ctx.update(&buf[..n]);
        Ok(n)
    }
}

/// A tar member.
#[derive(Debug, PartialEq, Eq)]
enum Kind {
    File,
    Dir,
}

/// Unpacks `tarball` under `staging`: each file's path in the release
/// (without its top-level folder) and SHA-256. The tarball's own SHA-256
/// must be `expected`.
fn unpack(
    tarball: &Path,
    staging: &Path,
    expected: &str,
    cancel: &AtomicBool,
) -> Result<HashMap<String, String>, String> {
    let file = std::fs::File::open(tarball).map_err(|e| format!("{}: {e}", tarball.display()))?;
    let hashing = Hashing {
        inner: io::BufReader::with_capacity(super::fetch::CHUNK, file),
        ctx: ring::digest::Context::new(&ring::digest::SHA256),
    };
    let mut gz = flate2::read::GzDecoder::new(hashing);
    let corrupt = |e: &dyn std::fmt::Display| format!("the release is corrupt: {e}");
    let hashes = read_tar(&mut gz, staging, cancel).map_err(|e| match e {
        TarError::Cancelled => "cancelled".to_owned(),
        TarError::Io(e) if e.kind() == io::ErrorKind::InvalidData => corrupt(&e),
        TarError::Io(e) if e.kind() == io::ErrorKind::UnexpectedEof => corrupt(&e),
        TarError::Io(e) => e.to_string(),
        TarError::Bad(s) => corrupt(&s),
    })?;
    // the rest (tar padding, the gzip trailer, which checks the CRC-32),
    // then whatever follows, so that the whole file is hashed
    io::copy(&mut gz, &mut io::sink()).map_err(|e| corrupt(&e))?;
    let mut hashing = gz.into_inner();
    io::copy(&mut hashing, &mut io::sink()).map_err(|e| e.to_string())?;
    let got = hex(hashing.ctx.finish().as_ref());
    if got != expected {
        return Err(format!(
            "the release is corrupt: its SHA-256 is {got}, its .sha256 file says {expected}"
        ));
    }
    Ok(hashes)
}

#[derive(Debug)]
enum TarError {
    Io(io::Error),
    Bad(String),
    Cancelled,
}

impl From<io::Error> for TarError {
    fn from(e: io::Error) -> Self {
        TarError::Io(e)
    }
}

/// A NUL-terminated header field.
fn field(b: &[u8]) -> &[u8] {
    b.iter().position(|&c| c == 0).map_or(b, |n| &b[..n])
}

/// An octal header number.
fn octal(b: &[u8]) -> Result<u64, TarError> {
    if b.first().is_some_and(|c| c & 0x80 != 0) {
        return Err(TarError::Bad("a member is too large".into()));
    }
    let text = std::str::from_utf8(field(b)).map_err(|_| TarError::Bad("bad number".into()))?;
    let text = text.trim_matches(|c: char| c == ' ' || c == '\0');
    if text.is_empty() {
        return Ok(0);
    }
    u64::from_str_radix(text, 8).map_err(|_| TarError::Bad(format!("bad number {text:?}")))
}

/// The `path` record of a pax header.
fn pax_path(data: &[u8]) -> Option<String> {
    let mut rest = data;
    let mut path = None;
    while !rest.is_empty() {
        let space = rest.iter().position(|&c| c == b' ')?;
        let len: usize = std::str::from_utf8(&rest[..space]).ok()?.parse().ok()?;
        if len <= space + 1 || len > rest.len() {
            return None;
        }
        let record = &rest[space + 1..len];
        let record = record.strip_suffix(b"\n").unwrap_or(record);
        if let Some(value) = record.strip_prefix(b"path=") {
            path = Some(String::from_utf8(value.to_vec()).ok()?);
        }
        rest = &rest[len..];
    }
    path
}

/// A member's path without the release's top-level folder (`top`, set by
/// the first member); `None` for the folder itself.
fn release_path(name: &str, top: &mut Option<String>) -> Result<Option<String>, TarError> {
    let parts: Vec<&str> = name
        .split('/')
        .filter(|p| !p.is_empty() && *p != ".")
        .collect();
    if name.starts_with('/')
        || parts.is_empty()
        || parts.iter().any(|p| *p == ".." || p.contains('\\'))
    {
        return Err(TarError::Bad(format!("unexpected member {name:?}")));
    }
    match top {
        Some(t) if t != parts[0] => {
            return Err(TarError::Bad(format!(
                "{name:?} is outside the release's folder"
            )));
        }
        Some(_) => {}
        None => *top = Some(parts[0].to_owned()),
    }
    Ok((parts.len() > 1).then(|| parts[1..].join("/")))
}

/// A tar header: its member's name (a GNU long name or a pax `path` read
/// first), kind byte, size and permission bits.
struct Header {
    name: String,
    kind: u8,
    size: u64,
    mode: u64,
}

/// `size` as a buffer length (headers are bounded, files streamed).
fn len(size: u64) -> Result<usize, TarError> {
    usize::try_from(size).map_err(|_| TarError::Bad("a member is too large".into()))
}

/// The padding after a member of `size` bytes.
fn padding(size: u64) -> usize {
    // below 512
    usize::from(u16::try_from((512 - size % 512) % 512).unwrap_or(0))
}

/// Reads the next member's header, with the long name records before it.
fn read_header(r: &mut dyn Read) -> Result<Option<Header>, TarError> {
    let mut header = [0u8; 512];
    let mut long_name: Option<String> = None;
    loop {
        r.read_exact(&mut header)?;
        if header.iter().all(|&b| b == 0) {
            return Ok(None);
        }
        let sum: u64 = header
            .iter()
            .enumerate()
            .map(|(i, &b)| {
                if (148..156).contains(&i) {
                    32
                } else {
                    u64::from(b)
                }
            })
            .sum();
        if octal(&header[148..156])? != sum {
            return Err(TarError::Bad("bad header checksum".into()));
        }
        let size = octal(&header[124..136])?;
        let kind = header[156];
        if !matches!(kind, b'L' | b'x' | b'g') {
            let name = long_name.unwrap_or_else(|| {
                let base = String::from_utf8_lossy(field(&header[0..100])).into_owned();
                let prefix = String::from_utf8_lossy(field(&header[345..500])).into_owned();
                if header[257..262] == *b"ustar" && !prefix.is_empty() {
                    format!("{prefix}/{base}")
                } else {
                    base
                }
            });
            return Ok(Some(Header {
                name,
                kind,
                size,
                mode: octal(&header[100..108])?,
            }));
        }
        if size > 64 * 1024 {
            return Err(TarError::Bad("a header is too large".into()));
        }
        let mut data = vec![0u8; len(size)? + padding(size)];
        r.read_exact(&mut data)?;
        data.truncate(len(size)?);
        if kind == b'L' {
            long_name = Some(
                String::from_utf8(field(&data).to_vec())
                    .map_err(|_| TarError::Bad("a name is not UTF-8".into()))?,
            );
        } else if kind == b'x'
            && let Some(p) = pax_path(&data)
        {
            long_name = Some(p);
        }
    }
}

/// Writes a member of `size` bytes to `dest` (a new file); its SHA-256.
fn write_member(
    r: &mut dyn Read,
    dest: &Path,
    rel: &str,
    header: &Header,
    buf: &mut [u8],
    cancel: &AtomicBool,
) -> Result<String, TarError> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mode = if header.mode & 0o111 != 0 {
        0o755
    } else {
        0o644
    };
    let mut out = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(dest)
        .map_err(|e| {
            if e.kind() == io::ErrorKind::AlreadyExists {
                TarError::Bad(format!("{rel} is in the release twice"))
            } else {
                TarError::Io(e)
            }
        })?;
    let mut ctx = ring::digest::Context::new(&ring::digest::SHA256);
    let mut left = header.size;
    while left > 0 {
        if cancel.load(Ordering::Relaxed) {
            return Err(TarError::Cancelled);
        }
        let n = buf.len().min(usize::try_from(left).unwrap_or(usize::MAX));
        r.read_exact(&mut buf[..n])?;
        ctx.update(&buf[..n]);
        out.write_all(&buf[..n])?;
        left -= n as u64;
    }
    let mut pad = [0u8; 512];
    r.read_exact(&mut pad[..padding(header.size)])?;
    Ok(hex(ctx.finish().as_ref()))
}

/// Reads a tar stream into `staging`; see [`unpack`].
fn read_tar(
    r: &mut dyn Read,
    staging: &Path,
    cancel: &AtomicBool,
) -> Result<HashMap<String, String>, TarError> {
    let mut hashes = HashMap::new();
    let mut top: Option<String> = None;
    let mut total = 0u64;
    let mut buf = vec![0u8; super::fetch::CHUNK];
    while let Some(header) = read_header(r)? {
        let name = &header.name;
        let kind = match header.kind {
            b'0' | 0 | b'7' => Kind::File,
            b'5' => Kind::Dir,
            _ => {
                return Err(TarError::Bad(format!(
                    "{name:?} is not a file or a folder (links are refused)"
                )));
            }
        };
        let Some(rel) = release_path(name, &mut top)? else {
            if kind == Kind::File {
                return Err(TarError::Bad(format!("unexpected member {name:?}")));
            }
            continue;
        };
        let dest = staging.join(&rel);
        if kind == Kind::Dir {
            std::fs::create_dir_all(&dest)?;
            continue;
        }
        total = total.saturating_add(header.size);
        if total > MAX_UNPACKED {
            return Err(TarError::Bad(format!("more than {MAX_UNPACKED} bytes")));
        }
        let hash = write_member(r, &dest, &rel, &header, &mut buf, cancel)?;
        hashes.insert(rel, hash);
    }
    Ok(hashes)
}

/// Every unpacked file is in `SHA256SUMS` with its SHA-256, and
/// `misterstation` is a DE10-Nano program.
fn verify(staging: &Path, hashes: &HashMap<String, String>) -> Result<(), String> {
    let sums = std::fs::read_to_string(staging.join("SHA256SUMS"))
        .map_err(|_| "the release has no SHA256SUMS".to_owned())?;
    let mut listed: HashMap<&str, &str> = HashMap::new();
    for line in sums.lines().filter(|l| !l.trim().is_empty()) {
        let Some((hash, path)) = line.split_once(char::is_whitespace) else {
            return Err(format!("SHA256SUMS: bad line {line:?}"));
        };
        let path = path.trim_start().trim_start_matches('*');
        listed.insert(path, hash);
    }
    for (path, hash) in hashes {
        if path == "SHA256SUMS" {
            continue;
        }
        match listed.get(path.as_str()) {
            Some(h) if h.eq_ignore_ascii_case(hash) => {}
            Some(_) => return Err(format!("{path} does not match SHA256SUMS")),
            None => return Err(format!("{path} is not in SHA256SUMS")),
        }
    }
    if let Some(path) = listed.keys().find(|p| !hashes.contains_key(**p)) {
        return Err(format!("{path} is missing from the release"));
    }
    let mut elf = [0u8; 20];
    let ok = std::fs::File::open(staging.join("misterstation"))
        .and_then(|mut f| f.read_exact(&mut elf))
        .is_ok()
        && elf[..4] == *b"\x7fELF"
        && u16::from_le_bytes([elf[18], elf[19]]) == EM_ARM;
    if !ok {
        return Err("the release's misterstation is not a MiSTer (ARM) program".to_owned());
    }
    Ok(())
}

/// `~/.emulationstation` of the installed MiSTerStation.
fn user_es(setup: &ReleaseSetup) -> PathBuf {
    setup.dir.join(".emulationstation")
}

/// Step 5 of the module documentation: the release's catalogue (its
/// revision and content) when a catalogue is installed and the release's
/// is newer. Reads the start of the installed one (none when there is no
/// installed catalogue) and of the release's, then the release's whole.
fn newer_catalogue(
    staging: &Path,
    setup: &ReleaseSetup,
    hashes: &HashMap<String, String>,
) -> Option<(u32, Vec<u8>)> {
    use crate::app::mister::catalogue;
    const REL: &str = "mister/es_systems.cfg";
    if !hashes.contains_key(REL) {
        return None;
    }
    let installed = catalogue::installed_path(&user_es(setup));
    if std::fs::metadata(&installed).is_err() {
        return None;
    }
    let shipped = staging.join(REL);
    let revision = catalogue::read_header(&shipped).ok().flatten()?.revision;
    let current = catalogue::read_header(&installed)
        .ok()
        .flatten()
        .map_or(0, |h| h.revision);
    if revision <= current {
        log::info!(
            "MiSTer: the installed systems catalogue (revision {current}) is kept: the release's is revision {revision}"
        );
        return None;
    }
    let mut data = Vec::new();
    std::fs::File::open(&shipped)
        .and_then(|f| f.take(catalogue::MAX_SIZE + 1).read_to_end(&mut data))
        .ok()?;
    (data.len() as u64 <= catalogue::MAX_SIZE).then_some((revision, data))
}

/// Where a file of the release goes; `None`: not installed (`install.sh`,
/// `SHA256SUMS`).
fn destination(rel: &str, setup: &ReleaseSetup, es_systems_new: &mut bool) -> Option<PathBuf> {
    match rel {
        "misterstation" | "misterstation-menu.rbf" => Some(setup.dir.join(rel)),
        "mister/misterstation.sh" => Some(setup.scripts.join("misterstation.sh")),
        "mister/es_systems.cfg" => {
            let cfg = setup.dir.join(".emulationstation/es_systems.cfg");
            if cfg.exists() && !es_systems_unmodified(&cfg) {
                *es_systems_new = true;
                Some(cfg.with_file_name("es_systems.cfg.new"))
            } else {
                Some(cfg)
            }
        }
        _ if rel == "mister/setup.sh"
            || rel.starts_with("resources/")
            || rel.starts_with("tools/") =>
        {
            Some(setup.dir.join(rel))
        }
        // the licences, as install.sh puts them
        "LICENSE" | "THIRD-PARTY-NOTICES.txt" | "THIRD-PARTY-NOTICES-rust-std.html" => {
            Some(setup.dir.join("licenses").join(rel))
        }
        _ if rel.starts_with("LICENSES/") => Some(setup.dir.join("licenses").join(rel)),
        _ => None,
    }
}

/// Beside `es_systems.cfg`: the SHA-256 of the `es_systems.cfg` a release
/// installed (`sha256sum`'s line), written by `install.sh` too.
pub const ES_SYSTEMS_SUM: &str = "es_systems.cfg.installed.sha256";

/// `cfg` is still the `es_systems.cfg` a release installed: its SHA-256 is
/// the one recorded in [`ES_SYSTEMS_SUM`] beside it. Without a record (an
/// install from before it, or a file the user made) it counts as edited.
fn es_systems_unmodified(cfg: &Path) -> bool {
    let Ok(record) = std::fs::read_to_string(cfg.with_file_name(ES_SYSTEMS_SUM)) else {
        return false;
    };
    let Some(recorded) = record.split_whitespace().next() else {
        return false;
    };
    let Ok(data) = std::fs::read(cfg) else {
        return false;
    };
    let digest = ring::digest::digest(&ring::digest::SHA256, &data);
    recorded.eq_ignore_ascii_case(&hex(digest.as_ref()))
}

/// Step 4 of the module documentation.
fn put_in_place(
    staging: &Path,
    setup: &ReleaseSetup,
    hashes: &HashMap<String, String>,
    name: String,
) -> Result<Installed, String> {
    let mut es_systems_new = false;
    let mut moves: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut files: Vec<&String> = hashes.keys().collect();
    // the program last: a failure before leaves the previous one running
    files.sort_by_key(|p| (p.as_str() == "misterstation", p.as_str()));
    for rel in files {
        if let Some(dest) = destination(rel, setup, &mut es_systems_new) {
            moves.push((staging.join(rel), dest));
        }
    }
    // the copy misterstation.sh compares with before a start: an older one,
    // from Downloader, would be put back over the release's
    let systems = staging.join("mister/es_systems.cfg");
    if systems.is_file() {
        let copy = staging.join("mister/es_systems.cfg.copy");
        std::fs::copy(&systems, &copy).map_err(|e| format!("{}: {e}", copy.display()))?;
        moves.insert(0, (copy, setup.dir.join("mister/es_systems.cfg")));
    }
    rustix::fs::sync();
    for (from, to) in &moves {
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::rename(from, to).map_err(|e| format!("{}: {e}", to.display()))?;
    }
    if let (false, Some(hash)) = (es_systems_new, hashes.get("mister/es_systems.cfg")) {
        // the release's es_systems.cfg is in place: recorded, so that the
        // next release replaces it unless the user edits it
        let es = user_es(setup);
        let _ = std::fs::remove_file(es.join("es_systems.cfg.new"));
        std::fs::write(es.join(ES_SYSTEMS_SUM), format!("{hash}  es_systems.cfg\n"))
            .map_err(|e| format!("{}: {e}", es.join(ES_SYSTEMS_SUM).display()))?;
    }
    rustix::fs::sync();
    Ok(Installed {
        name,
        files: moves.len(),
        es_systems_new,
        catalogue: None,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::fmt::Write as _;

    /// A tar header for `name` (`kind`: `b'0'`, `b'5'`, `b'2'`...).
    fn header(name: &str, size: usize, kind: u8, mode: u32) -> [u8; 512] {
        let mut h = [0u8; 512];
        h[..name.len()].copy_from_slice(name.as_bytes());
        h[100..107].copy_from_slice(format!("{mode:07o}").as_bytes());
        h[124..135].copy_from_slice(format!("{size:011o}").as_bytes());
        h[156] = kind;
        h[257..263].copy_from_slice(b"ustar\0");
        h[263..265].copy_from_slice(b"00");
        h[148..156].copy_from_slice(b"        ");
        let sum: u32 = h.iter().map(|&b| u32::from(b)).sum();
        h[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
        h
    }

    /// A tar stream of `members` (`(name, data, kind)`), a GNU long name
    /// for names past 100 bytes.
    pub(crate) fn tar(members: &[(&str, &[u8], u8)]) -> Vec<u8> {
        let mut out = Vec::new();
        let pad = |out: &mut Vec<u8>| out.resize(out.len().div_ceil(512) * 512, 0);
        for (name, data, kind) in members {
            if name.len() > 99 {
                let mut long = name.as_bytes().to_vec();
                long.push(0);
                out.extend_from_slice(&header("././@LongLink", long.len(), b'L', 0o644));
                out.extend_from_slice(&long);
                pad(&mut out);
                out.extend_from_slice(&header("x", data.len(), *kind, 0o755));
            } else {
                out.extend_from_slice(&header(name, data.len(), *kind, 0o755));
            }
            out.extend_from_slice(data);
            pad(&mut out);
        }
        out.extend_from_slice(&[0u8; 1024]);
        out
    }

    pub(crate) fn gzip(data: &[u8]) -> Vec<u8> {
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        e.write_all(data).unwrap();
        e.finish().unwrap()
    }

    pub(crate) fn sha(data: &[u8]) -> String {
        hex(ring::digest::digest(&ring::digest::SHA256, data).as_ref())
    }

    /// An ARM ELF program's first bytes.
    pub(crate) const ARM_PROGRAM: &[u8] = b"\x7fELF\x01\x01\x01\0\0\0\0\0\0\0\0\0\x02\0\x28\0rest";

    /// A release named `name` (a folder `name/` in the tarball) with its
    /// files, `SHA256SUMS` listing them; the tarball and `.sha256` written
    /// in `dir`.
    pub(crate) fn write_release(dir: &Path, name: &str, files: &[(&str, &[u8])]) -> PathBuf {
        let mut sums = String::new();
        let mut members: Vec<(String, Vec<u8>, u8)> = vec![(format!("{name}/"), Vec::new(), b'5')];
        for (path, data) in files {
            let _ = writeln!(sums, "{}  {path}", sha(data));
            members.push((format!("{name}/{path}"), data.to_vec(), b'0'));
        }
        members.push((format!("{name}/SHA256SUMS"), sums.into_bytes(), b'0'));
        let refs: Vec<(&str, &[u8], u8)> = members
            .iter()
            .map(|(n, d, k)| (n.as_str(), d.as_slice(), *k))
            .collect();
        let gz = gzip(&tar(&refs));
        let path = dir.join(format!("{name}.tar.gz"));
        std::fs::write(&path, &gz).unwrap();
        std::fs::write(
            dir.join(format!("{name}.tar.gz.sha256")),
            format!("{}  {name}.tar.gz\n", sha(&gz)),
        )
        .unwrap();
        path
    }

    pub(crate) const LONG: &str = "resources/a-folder-with-a-rather-long-name/and-another-one-below-it/and-a-file-with-a-long-name-too.png";

    pub(crate) fn release_files() -> Vec<(&'static str, &'static [u8])> {
        vec![
            ("misterstation", ARM_PROGRAM),
            ("resources/splash.svg", b"<svg/>"),
            (LONG, b"png"),
            ("mister/es_systems.cfg", b"<systemList/>"),
            ("mister/misterstation.sh", b"#!/bin/bash\n"),
            ("install.sh", b"#!/bin/bash\n"),
            ("tools/convert_videos.py", b"print()\n"),
            ("misterstation-menu.rbf", b"rbf"),
            ("LICENSE", b"MIT"),
            ("LICENSES/FreeType.txt", b"FTL"),
            ("THIRD-PARTY-NOTICES.txt", b"notices"),
        ]
    }

    fn setup(base: &Path) -> ReleaseSetup {
        ReleaseSetup {
            dir: base.join("fat/misterstation"),
            scripts: base.join("fat/Scripts"),
        }
    }

    fn no() -> AtomicBool {
        AtomicBool::new(false)
    }

    #[test]
    fn a_release_is_installed_as_install_sh_does() {
        let t = tempfile::tempdir().unwrap();
        let s = setup(t.path());
        std::fs::create_dir_all(s.dir.join(".emulationstation")).unwrap();
        std::fs::write(s.dir.join("misterstation"), b"old").unwrap();
        let tarball = write_release(t.path(), "misterstation-v9-mister", &release_files());

        let installed = install(&tarball, &s, &no()).unwrap();
        assert_eq!(installed.name, "misterstation-v9-mister");
        assert!(!installed.es_systems_new);
        assert_eq!(installed.files, 11);
        assert_eq!(
            std::fs::read(s.dir.join("misterstation")).unwrap(),
            ARM_PROGRAM
        );
        assert_eq!(std::fs::read(s.dir.join(LONG)).unwrap(), b"png");
        assert_eq!(
            std::fs::read(s.dir.join(".emulationstation/es_systems.cfg")).unwrap(),
            b"<systemList/>"
        );
        // the launcher's copy
        assert_eq!(
            std::fs::read(s.dir.join("mister/es_systems.cfg")).unwrap(),
            b"<systemList/>"
        );
        assert!(s.scripts.join("misterstation.sh").is_file());
        assert!(s.dir.join("tools/convert_videos.py").is_file());
        assert!(s.dir.join("misterstation-menu.rbf").is_file());
        assert_eq!(
            std::fs::read(s.dir.join("licenses/LICENSE")).unwrap(),
            b"MIT"
        );
        assert!(s.dir.join("licenses/LICENSES/FreeType.txt").is_file());
        assert!(s.dir.join("licenses/THIRD-PARTY-NOTICES.txt").is_file());
        // not installed, no staging left
        assert!(!s.dir.join("install.sh").exists());
        assert!(!s.dir.join("SHA256SUMS").exists());
        assert!(!s.dir.join(STAGING).exists());

        // again, with the user's es_systems.cfg: kept, the new one beside
        std::fs::write(s.dir.join(".emulationstation/es_systems.cfg"), b"mine").unwrap();
        let installed = install(&tarball, &s, &no()).unwrap();
        assert!(installed.es_systems_new);
        assert_eq!(
            std::fs::read(s.dir.join(".emulationstation/es_systems.cfg")).unwrap(),
            b"mine"
        );
        assert!(s.dir.join(".emulationstation/es_systems.cfg.new").is_file());
    }

    #[test]
    fn an_unedited_es_systems_cfg_is_replaced() {
        let t = tempfile::tempdir().unwrap();
        let s = setup(t.path());
        let es = s.dir.join(".emulationstation");
        std::fs::create_dir_all(&es).unwrap();
        let mut files = release_files();
        let old = write_release(t.path(), "misterstation-v1-mister", &files);
        files[3] = (
            "mister/es_systems.cfg",
            b"<systemList><system/></systemList>",
        );
        let new = write_release(t.path(), "misterstation-v2-mister", &files);

        // the first install records what it put in place
        assert!(!install(&old, &s, &no()).unwrap().es_systems_new);
        assert_eq!(
            std::fs::read_to_string(es.join(ES_SYSTEMS_SUM)).unwrap(),
            format!("{}  es_systems.cfg\n", sha(b"<systemList/>"))
        );
        // not edited since: the next release's replaces it
        std::fs::write(es.join("es_systems.cfg.new"), b"stale").unwrap();
        assert!(!install(&new, &s, &no()).unwrap().es_systems_new);
        assert_eq!(
            std::fs::read(es.join("es_systems.cfg")).unwrap(),
            b"<systemList><system/></systemList>"
        );
        assert!(!es.join("es_systems.cfg.new").exists());
        // edited: kept, and the record is left as it was
        std::fs::write(es.join("es_systems.cfg"), b"mine").unwrap();
        let record = std::fs::read(es.join(ES_SYSTEMS_SUM)).unwrap();
        assert!(install(&old, &s, &no()).unwrap().es_systems_new);
        assert_eq!(std::fs::read(es.join("es_systems.cfg")).unwrap(), b"mine");
        assert_eq!(std::fs::read(es.join(ES_SYSTEMS_SUM)).unwrap(), record);
        // no record (an install from before it): counts as edited
        std::fs::remove_file(es.join(ES_SYSTEMS_SUM)).unwrap();
        std::fs::write(es.join("es_systems.cfg"), b"<systemList/>").unwrap();
        assert!(install(&new, &s, &no()).unwrap().es_systems_new);
    }

    /// A catalogue file of `revision`.
    fn catalogue_of(revision: u32) -> String {
        format!(
            "<?xml version=\"1.0\"?>\n<!-- <systemList> -->\n<systemList catalogue-format=\"1\" catalogue-revision=\"{revision}\" min-misterstation=\"0.1.0\">\n</systemList>\n"
        )
    }

    #[test]
    fn a_newer_release_catalogue_replaces_the_installed_one() {
        let t = tempfile::tempdir().unwrap();
        let s = setup(t.path());
        let es = s.dir.join(".emulationstation");
        std::fs::create_dir_all(&es).unwrap();
        std::fs::write(es.join("es_systems.cfg"), catalogue_of(1)).unwrap();
        let installed = crate::app::mister::catalogue::installed_path(&es);
        let previous = crate::app::mister::catalogue::previous_path(&es);
        let release = |revision: u32| {
            let shipped = catalogue_of(revision);
            let mut files = release_files();
            files.retain(|(p, _)| *p != "mister/es_systems.cfg");
            let dir = t.path().join(format!("r{revision}"));
            std::fs::create_dir_all(&dir).unwrap();
            let mut with: Vec<(&str, &[u8])> = files;
            with.push(("mister/es_systems.cfg", shipped.as_bytes()));
            write_release(&dir, "misterstation-v9-mister", &with)
        };

        // no installed catalogue: es_systems.cfg.new only
        let done = install(&release(5), &s, &no()).unwrap();
        assert_eq!(done.catalogue, None);
        assert!(!installed.exists());
        assert_eq!(
            std::fs::read_to_string(es.join("es_systems.cfg.new")).unwrap(),
            catalogue_of(5)
        );

        // revision 3 installed, the release ships 5: 5, 3 kept as the previous one
        std::fs::create_dir_all(installed.parent().unwrap()).unwrap();
        std::fs::write(&installed, catalogue_of(3)).unwrap();
        let done = install(&release(5), &s, &no()).unwrap();
        assert_eq!(done.catalogue, Some(5));
        assert_eq!(
            std::fs::read_to_string(&installed).unwrap(),
            catalogue_of(5)
        );
        assert_eq!(std::fs::read_to_string(&previous).unwrap(), catalogue_of(3));

        // the release ships an older or the same revision: kept
        for older in [2, 5] {
            let done = install(&release(older), &s, &no()).unwrap();
            assert_eq!(done.catalogue, None);
            assert_eq!(
                std::fs::read_to_string(&installed).unwrap(),
                catalogue_of(5)
            );
            assert_eq!(std::fs::read_to_string(&previous).unwrap(), catalogue_of(3));
        }

        // a damaged installed catalogue is replaced
        std::fs::write(&installed, "<broken").unwrap();
        let done = install(&release(4), &s, &no()).unwrap();
        assert_eq!(done.catalogue, Some(4));
        assert_eq!(std::fs::read_to_string(&previous).unwrap(), "<broken");

        // a release whose es_systems.cfg is not a catalogue changes nothing
        std::fs::create_dir_all(t.path().join("plain")).unwrap();
        let done = install(
            &write_release(
                &t.path().join("plain"),
                "misterstation-v9-mister",
                &release_files(),
            ),
            &s,
            &no(),
        )
        .unwrap();
        assert_eq!(done.catalogue, None);
        assert_eq!(
            std::fs::read_to_string(&installed).unwrap(),
            catalogue_of(4)
        );
    }

    /// Each refusal leaves the installed program and no staging folder.
    fn refused(tarball: &Path, s: &ReleaseSetup, want: &str) {
        let e = install(tarball, s, &no()).unwrap_err();
        assert!(e.contains(want), "{e}");
        assert_eq!(std::fs::read(s.dir.join("misterstation")).unwrap(), b"old");
        assert!(!s.dir.join("resources").exists());
        assert!(!s.dir.join(STAGING).exists());
    }

    #[test]
    fn a_corrupt_or_unexpected_release_changes_nothing() {
        let t = tempfile::tempdir().unwrap();
        let s = setup(t.path());
        std::fs::create_dir_all(&s.dir).unwrap();
        std::fs::write(s.dir.join("misterstation"), b"old").unwrap();
        let src = t.path().join("src");
        std::fs::create_dir_all(&src).unwrap();

        // no .sha256
        let tarball = write_release(&src, "misterstation-a", &release_files());
        std::fs::remove_file(src.join("misterstation-a.tar.gz.sha256")).unwrap();
        refused(&tarball, &s, "cannot be checked");

        // a byte changed: the gzip CRC or the SHA-256 says so
        let tarball = write_release(&src, "misterstation-b", &release_files());
        let mut bytes = std::fs::read(&tarball).unwrap();
        let n = bytes.len() / 2;
        bytes[n] ^= 0x55;
        std::fs::write(&tarball, &bytes).unwrap();
        refused(&tarball, &s, "corrupt");

        // truncated
        let tarball = write_release(&src, "misterstation-c", &release_files());
        let bytes = std::fs::read(&tarball).unwrap();
        std::fs::write(&tarball, &bytes[..bytes.len() / 2]).unwrap();
        let gz = std::fs::read(&tarball).unwrap();
        std::fs::write(
            src.join("misterstation-c.tar.gz.sha256"),
            format!("{}  x\n", sha(&gz)),
        )
        .unwrap();
        refused(&tarball, &s, "corrupt");

        // the Raspberry Pi's program (AArch64)
        let mut files = release_files();
        files[0] = (
            "misterstation",
            b"\x7fELF\x02\x01\x01\0\0\0\0\0\0\0\0\0\x02\0\xb7\0",
        );
        let tarball = write_release(&src, "misterstation-d", &files);
        refused(&tarball, &s, "not a MiSTer (ARM) program");

        // a file SHA256SUMS does not list
        let bad = tar(&[
            ("misterstation-f/", b"", b'5'),
            ("misterstation-f/misterstation", ARM_PROGRAM, b'0'),
            ("misterstation-f/extra", b"x", b'0'),
            (
                "misterstation-f/SHA256SUMS",
                format!("{}  misterstation\n", sha(ARM_PROGRAM)).as_bytes(),
                b'0',
            ),
        ]);
        let gz = gzip(&bad);
        let tarball = src.join("misterstation-f.tar.gz");
        std::fs::write(&tarball, &gz).unwrap();
        std::fs::write(src.join("misterstation-f.tar.gz.sha256"), sha(&gz)).unwrap();
        refused(&tarball, &s, "extra is not in SHA256SUMS");

        // a link, a path out of the release, two top-level folders
        for (members, want) in [
            (
                vec![("r/", &b""[..], b'5'), ("r/misterstation", &b""[..], b'2')],
                "links are refused",
            ),
            (
                vec![("r/../../etc/x", &b"x"[..], b'0')],
                "unexpected member",
            ),
            (
                vec![("r/a", &b"x"[..], b'0'), ("s/b", &b"x"[..], b'0')],
                "outside the release's folder",
            ),
            (vec![("/etc/x", &b"x"[..], b'0')], "unexpected member"),
        ] {
            let gz = gzip(&tar(&members));
            let tarball = src.join("misterstation-g.tar.gz");
            std::fs::write(&tarball, &gz).unwrap();
            std::fs::write(src.join("misterstation-g.tar.gz.sha256"), sha(&gz)).unwrap();
            refused(&tarball, &s, want);
        }
    }

    #[test]
    fn a_cancelled_install_changes_nothing() {
        let t = tempfile::tempdir().unwrap();
        let s = setup(t.path());
        std::fs::create_dir_all(&s.dir).unwrap();
        std::fs::write(s.dir.join("misterstation"), b"old").unwrap();
        let tarball = write_release(t.path(), "misterstation-v9", &release_files());
        let e = install(&tarball, &s, &AtomicBool::new(true)).unwrap_err();
        assert_eq!(e, "cancelled");
        assert_eq!(std::fs::read(s.dir.join("misterstation")).unwrap(), b"old");
        assert!(!s.dir.join(STAGING).exists());
    }

    #[test]
    fn pax_paths_are_read() {
        let rec = |k: &str, v: &str| {
            let body = format!(" {k}={v}\n");
            let mut n = body.len() + 1;
            if (n.to_string() + &body).len() != n {
                n += 1;
            }
            format!("{n}{body}")
        };
        let data = format!("{}{}", rec("mtime", "1"), rec("path", "r/long/name"));
        assert_eq!(pax_path(data.as_bytes()).as_deref(), Some("r/long/name"));
        assert_eq!(pax_path(b"5 x\n"), None);
    }
}
