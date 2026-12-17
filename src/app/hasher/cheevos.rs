//! The RetroAchievements hash of a ROM (Batocera's
//! `RetroAchievements::getCheevosHash`, which calls rcheevos'
//! `rc_hash_generate_from_file`), re-implemented from the identification
//! rules RetroAchievements documents for each console (the behavior of
//! rcheevos' `rhash`).
//!
//! The hash is an MD5, lower-case hex, of what identifies a game on its
//! console:
//!
//! * most cartridges: the whole ROM (at most its first 64 MiB);
//! * NES / FDS, SNES, PC Engine, Lynx, Atari 7800, Super Cassette Vision:
//!   the ROM without its copier header;
//! * Nintendo 64: the ROM in big-endian (`.z64`) byte order;
//! * Nintendo DS: the header, the ARM9 and ARM7 code and the icon;
//! * arcade: the ROM set's file name (with FBNeo's console folder), or
//!   the ROM data of a `.neo` cartridge;
//! * Arduboy `.hex`: the text with normalized line endings; `.arduboy`
//!   packages and MS-DOS `.dosz` packages: their zip file index
//!   (`zip_index`);
//! * CD consoles (cue/bin, gdi, CHD (`chd`), iso, `.cso` (`cso`), raw
//!   bin): Sega CD and Saturn (the volume and ROM headers), PlayStation
//!   and PlayStation 2 (the boot executable named in `SYSTEM.CNF`), PSP
//!   and PlayStation 3 (`PARAM.SFO` and `EBOOT.BIN`), PC Engine CD and
//!   PC-FX (the boot program), 3DO (`LaunchMe`), Neo Geo CD (the `.PRG`
//!   files of `IPL.TXT`), Dreamcast (`IP.BIN` and the boot file), Atari
//!   Jaguar CD (the boot executable of the second session), FM Towns (its
//!   executables); `.m3u` playlists use their first disc;
//! * GameCube, Wii and 3DS programs: their headers and executable code
//!   (`nintendo`).
//!
//! As Batocera: the consoles of `CONSOLES_WITH_MD5` and systems without a
//! RetroAchievements console use the plain MD5 of the ROM
//! ([`super::get_md5`]); for the other consoles a zip or 7z archive
//! holding a single ROM (`.txt` files aside) is hashed as that ROM, for
//! systems whose archives are not the ROM themselves; a ROM that cannot be
//! hashed gets [`NO_HASH`], so that it is not hashed again.
//!
//! # Cost
//!
//! Called on the hasher's worker thread only. Reads are streamed through
//! one 64 KiB buffer (rcheevos reads a header-stripped ROM whole into
//! memory: up to 64 MiB here on a 500 MB board); a disc hash reads a few
//! sectors and the boot file. A zip entry or a 7z archive is decompressed
//! on the fly (`7zr x -so` for 7z); reading backwards in it restarts the
//! decompression, which only the disc rules do. A CHD image decodes one
//! hunk at a time (its map stays in memory while it is hashed).
//!
//! # Not supported (no hash)
//!
//! Atari Jaguar CD as CHD images (no sessions in their metadata),
//! encrypted 3DS programs (the console's keys), GameCube and Wii
//! compressed containers (RVZ, WIA, GCZ, WBFS), CHD images with a parent,
//! CISO v2 and `.chd`, `.cso` and `.arduboy` files inside archives. These
//! get [`NO_HASH`] (logged).

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::process::{Child, Command, Stdio};

use crate::app::file_data::FileData;
use crate::app::platform_id::PlatformId;
use crate::app::system_data::SystemData;

mod chd;
mod cso;
mod disc;
mod nintendo;
mod zip_index;

#[cfg(any(feature = "mister-system", test))]
pub(crate) use disc::{
    DiscId, FIRST_DATA, FIRST_OF_SECOND_SESSION, LARGEST, LAST, TrackSet, identify as identify_disc,
};

/// rcheevos' `RC_CONSOLE_*` ids (RetroAchievements' console ids).
#[allow(missing_docs)]
pub mod console {
    pub const UNKNOWN: u16 = 0;
    pub const MEGA_DRIVE: u16 = 1;
    pub const NINTENDO_64: u16 = 2;
    pub const SUPER_NINTENDO: u16 = 3;
    pub const GAMEBOY: u16 = 4;
    pub const GAMEBOY_ADVANCE: u16 = 5;
    pub const GAMEBOY_COLOR: u16 = 6;
    pub const NINTENDO: u16 = 7;
    pub const PC_ENGINE: u16 = 8;
    pub const SEGA_CD: u16 = 9;
    pub const SEGA_32X: u16 = 10;
    pub const MASTER_SYSTEM: u16 = 11;
    pub const PLAYSTATION: u16 = 12;
    pub const ATARI_LYNX: u16 = 13;
    pub const NEOGEO_POCKET: u16 = 14;
    pub const GAME_GEAR: u16 = 15;
    pub const GAMECUBE: u16 = 16;
    pub const ATARI_JAGUAR: u16 = 17;
    pub const NINTENDO_DS: u16 = 18;
    pub const WII: u16 = 19;
    pub const WII_U: u16 = 20;
    pub const PLAYSTATION_2: u16 = 21;
    pub const XBOX: u16 = 22;
    pub const MAGNAVOX_ODYSSEY2: u16 = 23;
    pub const POKEMON_MINI: u16 = 24;
    pub const ATARI_2600: u16 = 25;
    pub const MS_DOS: u16 = 26;
    pub const ARCADE: u16 = 27;
    pub const VIRTUAL_BOY: u16 = 28;
    pub const MSX: u16 = 29;
    pub const COMMODORE_64: u16 = 30;
    pub const ZX81: u16 = 31;
    pub const ORIC: u16 = 32;
    pub const SG1000: u16 = 33;
    pub const VIC20: u16 = 34;
    pub const AMIGA: u16 = 35;
    pub const ATARI_ST: u16 = 36;
    pub const AMSTRAD_PC: u16 = 37;
    pub const APPLE_II: u16 = 38;
    pub const SATURN: u16 = 39;
    pub const DREAMCAST: u16 = 40;
    pub const PSP: u16 = 41;
    pub const CDI: u16 = 42;
    pub const THREEDO: u16 = 43;
    pub const COLECOVISION: u16 = 44;
    pub const INTELLIVISION: u16 = 45;
    pub const VECTREX: u16 = 46;
    pub const PC8800: u16 = 47;
    pub const PC9800: u16 = 48;
    pub const PCFX: u16 = 49;
    pub const ATARI_5200: u16 = 50;
    pub const ATARI_7800: u16 = 51;
    pub const X68K: u16 = 52;
    pub const WONDERSWAN: u16 = 53;
    pub const SUPER_CASSETTEVISION: u16 = 55;
    pub const NEO_GEO_CD: u16 = 56;
    pub const FAIRCHILD_CHANNEL_F: u16 = 57;
    pub const FM_TOWNS: u16 = 58;
    pub const ZX_SPECTRUM: u16 = 59;
    pub const GAME_AND_WATCH: u16 = 60;
    pub const NOKIA_NGAGE: u16 = 61;
    pub const NINTENDO_3DS: u16 = 62;
    pub const SUPERVISION: u16 = 63;
    pub const SHARPX1: u16 = 64;
    pub const TIC80: u16 = 65;
    pub const THOMSONTO8: u16 = 66;
    pub const MEGADUCK: u16 = 69;
    pub const ARDUBOY: u16 = 71;
    pub const WASM4: u16 = 72;
    pub const ARCADIA_2001: u16 = 73;
    pub const INTERTON_VC_4000: u16 = 74;
    pub const ELEKTOR_TV_GAMES_COMPUTER: u16 = 75;
    pub const PC_ENGINE_CD: u16 = 76;
    pub const ATARI_JAGUAR_CD: u16 = 77;
    pub const NINTENDO_DSI: u16 = 78;
    pub const TI83: u16 = 79;
    pub const UZEBOX: u16 = 80;
    pub const FAMICOM_DISK_SYSTEM: u16 = 81;
    pub const PLAYSTATION_3: u16 = 82;
}

use console::*;

/// rcheevos' `MAX_BUFFER_SIZE`: the most of a ROM hashed (64 MiB).
pub const MAX_BUFFER_SIZE: u64 = 64 * 1024 * 1024;

/// The hash of a ROM that could not be hashed (Batocera's), so that it is
/// not hashed again by the next "new games" indexing.
pub const NO_HASH: &str = "00000000000000000000000000000000";

/// The read buffer.
const CHUNK: usize = 64 * 1024;

/// Batocera's `consolesWithmd5hashes`: consoles hashed as the plain MD5
/// of the ROM (Batocera's `getMD5`, whole file, zip contents included).
const CONSOLES_WITH_MD5: &[u16] = &[
    APPLE_II,
    ATARI_2600,
    ATARI_JAGUAR,
    COLECOVISION,
    GAMEBOY,
    GAMEBOY_ADVANCE,
    GAMEBOY_COLOR,
    GAME_GEAR,
    INTELLIVISION,
    MAGNAVOX_ODYSSEY2,
    MASTER_SYSTEM,
    MEGA_DRIVE,
    MSX,
    NEOGEO_POCKET,
    ORIC,
    PC8800,
    POKEMON_MINI,
    SEGA_32X,
    SG1000,
    VECTREX,
    VIRTUAL_BOY,
    WONDERSWAN,
    SUPERVISION,
];

// Sources ---------------------------------------------------------------------

/// Random access to a ROM's bytes: a file, or a decompressed archive
/// entry.
pub(crate) trait Source {
    /// The size in bytes.
    fn len(&self) -> u64;
    /// Reads at `offset` into `buf`; the bytes read (fewer at the end of
    /// the data or on an error).
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> usize;
}

/// A file.
pub(crate) struct FileSource {
    file: File,
    len: u64,
}

impl FileSource {
    /// Opens `path`; `None` when it cannot be read.
    pub(crate) fn open(path: &str) -> Option<Self> {
        let file = File::open(path).ok()?;
        let len = file.metadata().ok()?.len();
        Some(Self { file, len })
    }
}

/// Fills `buf` from `reader` (until its end); the bytes read.
fn read_full(reader: &mut dyn Read, buf: &mut [u8]) -> usize {
    let mut total = 0;
    while total < buf.len() {
        match reader.read(&mut buf[total..]) {
            Ok(0) => break,
            Ok(n) => total += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    total
}

impl Source for FileSource {
    fn len(&self) -> u64 {
        self.len
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> usize {
        if self.file.seek(SeekFrom::Start(offset)).is_err() {
            return 0;
        }
        read_full(&mut self.file, buf)
    }
}

/// A process whose output is read; killed when dropped.
struct ChildOutput(Child);

impl Read for ChildOutput {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.0.stdout.as_mut() {
            Some(out) => out.read(buf),
            None => Ok(0),
        }
    }
}

impl Drop for ChildOutput {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// How a [`StreamSource`] (re)starts its stream.
type Opener = Box<dyn FnMut() -> io::Result<Box<dyn Read + Send>> + Send>;

/// A stream of known size read at offsets: forward reads continue the
/// stream, a read before the current position restarts it.
pub(crate) struct StreamSource {
    open: Opener,
    len: u64,
    reader: Option<Box<dyn Read + Send>>,
    pos: u64,
}

impl StreamSource {
    fn new(len: u64, open: Opener) -> Self {
        Self {
            open,
            len,
            reader: None,
            pos: 0,
        }
    }

    /// The single ROM of a zip archive (`.txt` files and folders aside).
    fn zip(path: &str) -> Option<Self> {
        let (mut zip, rom) = super::single_rom(path)?;
        let entry = zip.entries.swap_remove(rom);
        let path = path.to_owned();
        let len = entry.size;
        Some(Self::new(
            len,
            Box::new(move || {
                // reopens the archive, so the reader owns its file
                let file = io::BufReader::new(File::open(&path)?);
                Ok(Box::new(entry.raw_reader(file)?) as Box<dyn Read + Send>)
            }),
        ))
    }

    /// The single file of a 7z archive, through `7zr` (`None` when `7zr`
    /// cannot list it or it holds several files).
    fn seven_zip(path: &str) -> Option<Self> {
        let output = Command::new(super::SEVEN_ZIP_COMMAND)
            .args(["l", "-slt", path])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let len = seven_zip_single_file_size(&String::from_utf8_lossy(&output.stdout))?;
        let path = path.to_owned();
        Some(Self::new(
            len,
            Box::new(move || {
                let mut child = Command::new(super::SEVEN_ZIP_COMMAND)
                    .args(["x", "-so", &path])
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null())
                    .spawn()?;
                if child.stdout.is_none() {
                    let _ = child.kill();
                    return Err(io::Error::other("no output"));
                }
                Ok(Box::new(ChildOutput(child)))
            }),
        ))
    }
}

/// The size of the only file of a `7zr l -slt` listing (folders and
/// `.txt` files aside); `None` when there is not exactly one.
pub(crate) fn seven_zip_single_file_size(listing: &str) -> Option<u64> {
    let mut files = Vec::new();
    // the archive's own block comes first, before the `----------` line
    let entries = listing.split_once("\n----------")?.1;
    for block in entries.split("\n\n") {
        let mut path = None;
        let mut size = None;
        let mut folder = false;
        for line in block.lines() {
            if let Some(p) = line.strip_prefix("Path = ") {
                path = Some(p.trim().to_owned());
            } else if let Some(s) = line.strip_prefix("Size = ") {
                size = s.trim().parse::<u64>().ok();
            } else if let Some(a) = line.strip_prefix("Attributes = ") {
                folder = a.trim_start().starts_with('D');
            } else if let Some(f) = line.strip_prefix("Folder = ") {
                folder |= f.trim() == "+";
            }
        }
        if let (Some(path), Some(size)) = (path, size)
            && !folder
            && !path.ends_with(".txt")
        {
            files.push(size);
        }
    }
    match files.as_slice() {
        [size] => Some(*size),
        _ => None,
    }
}

impl Source for StreamSource {
    fn len(&self) -> u64 {
        self.len
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> usize {
        if self.reader.is_none() || offset < self.pos {
            match (self.open)() {
                Ok(reader) => self.reader = Some(reader),
                Err(_) => return 0,
            }
            self.pos = 0;
        }
        let Some(reader) = self.reader.as_mut() else {
            return 0;
        };
        if offset > self.pos {
            let skip = offset - self.pos;
            let skipped = io::copy(&mut reader.take(skip), &mut io::sink()).unwrap_or(0);
            self.pos += skipped;
            if skipped < skip {
                return 0;
            }
        }
        let n = read_full(reader, buf);
        self.pos += n as u64;
        n
    }
}

// Hashing helpers -------------------------------------------------------------

/// `rc_hash_finalize`: lower-case hex.
fn finalize(md5: md5::Context) -> String {
    format!("{:x}", md5.finalize())
}

/// The MD5 of `src`'s bytes `[start, end)`, each chunk passed through
/// `transform` first (chunks are multiples of 4 bytes but the last).
fn md5_range(
    src: &mut dyn Source,
    start: u64,
    end: u64,
    mut transform: impl FnMut(&mut [u8]),
) -> String {
    let mut md5 = md5::Context::new();
    let mut buffer = vec![0u8; CHUNK];
    let mut pos = start;
    while pos < end {
        let want = usize::try_from((end - pos).min(CHUNK as u64)).unwrap_or(CHUNK);
        let n = src.read_at(pos, &mut buffer[..want]);
        // rcheevos hashes the buffer it asked for, read or not
        let chunk = &mut buffer[..want];
        if n < want {
            chunk[n..].fill(0);
        }
        transform(chunk);
        md5.consume(&chunk[..]);
        pos += want as u64;
        if n < want {
            // the end of the data: rcheevos' buffer holds zeroes after it
            let rest = end - pos;
            hash_zeroes(&mut md5, rest);
            break;
        }
    }
    finalize(md5)
}

/// Appends `count` zero bytes to `md5`.
fn hash_zeroes(md5: &mut md5::Context, mut count: u64) {
    let zeroes = [0u8; 4096];
    while count > 0 {
        let n = count.min(zeroes.len() as u64) as usize;
        md5.consume(&zeroes[..n]);
        count -= n as u64;
    }
}

/// `rc_hash_byteswap16`: swaps the bytes of each 16-bit word.
fn byteswap16(chunk: &mut [u8]) {
    for word in chunk.as_chunks_mut::<2>().0 {
        word.swap(0, 1);
    }
}

/// `rc_hash_byteswap32`: reverses each 32-bit word.
fn byteswap32(chunk: &mut [u8]) {
    for word in chunk.as_chunks_mut::<4>().0 {
        word.reverse();
    }
}

/// The lower-case extension without its dot (`rc_path_get_extension`).
fn extension(path: &str) -> String {
    let name = file_name(path);
    match name.rfind('.') {
        Some(dot) => name[dot + 1..].to_ascii_lowercase(),
        None => String::new(),
    }
}

/// `rc_path_get_filename`: after the last `/` or `\`.
fn file_name(path: &str) -> &str {
    match path.rfind(['/', '\\']) {
        Some(slash) => &path[slash + 1..],
        None => path,
    }
}

// Entry points ----------------------------------------------------------------

/// Batocera's `RetroAchievements::getCheevosHash(system, fileName)`: the
/// hash of `file_name` for `console` (0: no RetroAchievements console),
/// lower-case hex; [`NO_HASH`] when the rules cannot hash it, empty when a
/// plain-MD5 ROM cannot be read. Blocking: call it off the UI thread.
pub fn get_cheevos_hash(console: u16, file_name: &str, from_zip_contents: bool) -> String {
    let ext = extension(file_name);

    if console == ARCADE {
        return get_cheevos_hash_from_file(console, file_name);
    }

    // Batocera bug fixed: a playlist of a plain-MD5 console was hashed as
    // its text; RetroAchievements hashes its first disc
    if (console == UNKNOWN || CONSOLES_WITH_MD5.contains(&console)) && ext != "m3u" {
        return super::get_md5(file_name, from_zip_contents);
    }

    if ext != "zip" && ext != "7z" {
        return get_cheevos_hash_from_file(console, file_name);
    }

    // Batocera bug fixed: a DOSBox Pure zip holding a single file was
    // hashed as that file, which has no MS-DOS hash; RetroAchievements
    // hashes the zip's file index, whatever it holds
    if from_zip_contents && console != MS_DOS {
        let source = if ext == "zip" {
            StreamSource::zip(file_name)
        } else {
            StreamSource::seven_zip(file_name)
        };
        if let Some(mut source) = source {
            // the single ROM of the archive (Batocera extracts it to a
            // temporary folder first)
            let hash = hash_content(console, file_name, &mut source);
            return hash.unwrap_or_else(|| failed(file_name));
        }
    }

    get_cheevos_hash_from_file(console, file_name)
}

/// `getCheevosHashFromFile`: rcheevos' hash of a file, [`NO_HASH`] when it
/// cannot be computed.
fn get_cheevos_hash_from_file(console: u16, file_name: &str) -> String {
    log::debug!("getCheevosHashFromFile : {file_name}");
    generate_from_file(console, file_name).unwrap_or_else(|| failed(file_name))
}

fn failed(file_name: &str) -> String {
    log::warn!("cheevos -> Unable to extract hash from file :{file_name}");
    NO_HASH.to_owned()
}

/// `rc_hash_generate_from_file` (`rc_hash_from_file`): the hash of the file
/// at `path` for `console`, `None` when the console's rules cannot hash
/// it.
pub fn generate_from_file(console: u16, path: &str) -> Option<String> {
    let ext = extension(path);
    match console {
        MEGA_DRIVE | AMSTRAD_PC | APPLE_II | COMMODORE_64 | MSX | PC8800 if ext == "m3u" => {
            from_playlist(console, path)
        }
        THREEDO | DREAMCAST | FM_TOWNS | PCFX | PLAYSTATION | PLAYSTATION_2 | PLAYSTATION_3
        | SEGA_CD | SATURN
            if ext == "m3u" =>
        {
            from_playlist(console, path)
        }
        ARCADE => {
            if ext == "neo" {
                hash_content(console, path, &mut FileSource::open(path)?)
            } else {
                Some(arcade(path))
            }
        }
        ARDUBOY if ext == "arduboy" => zip_index::arduboy(path),
        PC_ENGINE_CD => {
            if ext == "cue" || ext == "chd" {
                disc::pce_cd(&mut disc::Disc::file(path))
            } else if ext == "m3u" {
                from_playlist(console, path)
            } else {
                // only cue sheets and CHD images are PC Engine CDs
                None
            }
        }
        PSP if ext == "pbp" => hash_content(console, path, &mut FileSource::open(path)?),
        // compressed ISO images, read as the ISO
        THREEDO | DREAMCAST | PCFX | PLAYSTATION | PLAYSTATION_2 | SEGA_CD | SATURN | PSP
        | NEO_GEO_CD
            if ext == "cso" =>
        {
            let mut cso = cso::CsoSource::open(path)?;
            disc_hash(console, &mut disc::Disc::single(&mut cso))
        }
        THREEDO | DREAMCAST | PCFX | PLAYSTATION | PLAYSTATION_2 | SEGA_CD | SATURN | PSP
        | NEO_GEO_CD | ATARI_JAGUAR_CD => disc_hash(console, &mut disc::Disc::file(path)),
        FM_TOWNS => fmtowns(path),
        GAMECUBE => nintendo::gamecube(path),
        WII => nintendo::wii(path),
        NINTENDO_3DS => nintendo::nintendo_3ds(path),
        MS_DOS => zip_index::ms_dos(path),
        PLAYSTATION_3 => {
            if ext == "iso" || ext == "chd" {
                disc::ps3(&mut disc::Disc::file(path))
            } else {
                ps3_file(path)
            }
        }
        _ => hash_content(console, path, &mut FileSource::open(path)?),
    }
}

/// The hash of a disc for the CD consoles.
fn disc_hash(console: u16, disc: &mut disc::Disc) -> Option<String> {
    match console {
        THREEDO => disc::three_do(disc),
        DREAMCAST => disc::dreamcast(disc),
        PCFX => disc::pcfx(disc),
        PLAYSTATION => disc::psx(disc),
        PLAYSTATION_2 => disc::ps2(disc),
        PSP => disc::psp(disc),
        SEGA_CD | SATURN => disc::sega_cd(disc),
        NEO_GEO_CD => disc::neogeo_cd(disc),
        PC_ENGINE_CD => disc::pce_cd(disc),
        ATARI_JAGUAR_CD => disc::jaguar_cd(disc),
        _ => None,
    }
}

/// `rc_hash_fmtowns`: floppy images (`.hdm`, `.d88`, `.bin` under 2 MB)
/// are hashed whole, CD images by their executables.
fn fmtowns(path: &str) -> Option<String> {
    let ext = extension(path);
    let mut src = FileSource::open(path)?;
    // hdm and d88 are floppy images. just hash the whole file. A bin less
    // than 2MB (normally 1.2MB) is a floppy image. Assume anything larger
    // is a CD, though those should be loaded indirectly through a cue.
    if ext == "hdm" || ext == "d88" || (ext == "bin" && src.len() < 2 * 1024 * 1024) {
        let size = src.len().min(MAX_BUFFER_SIZE);
        return Some(md5_range(&mut src, 0, size, |_| {}));
    }
    drop(src);
    disc::fmtowns(&mut disc::Disc::file(path))
}

/// `rc_hash_ps3_file`: an extracted game's `PARAM.SFO` and executable
/// (`EBOOT.BIN`, the path), whole.
///
/// MiSTerStation addition: a game folder (Batocera's `.ps3` folders) is
/// hashed through its `PS3_GAME/USRDIR/EBOOT.BIN` (disc layout) or
/// `USRDIR/EBOOT.BIN` (installed package), which rcheevos expects as the
/// path.
fn ps3_file(path: &str) -> Option<String> {
    let path = if std::path::Path::new(path).is_dir() {
        let dir = path.trim_end_matches('/');
        ["PS3_GAME/USRDIR/EBOOT.BIN", "USRDIR/EBOOT.BIN"]
            .iter()
            .map(|eboot| format!("{dir}/{eboot}"))
            .find(|eboot| std::path::Path::new(eboot).is_file())?
    } else {
        path.to_owned()
    };

    // Determine PARAM.SFO location based on directory layout:
    //   Retail extracted: .../PS3_GAME/USRDIR/EBOOT.BIN -> .../PS3_GAME/PARAM.SFO
    //   PKG installed:    .../TITLE_ID/USRDIR/EBOOT.BIN -> .../TITLE_ID/PARAM.SFO
    //   ELF flat:         .../EBOOT.BIN                 -> .../PARAM.SFO
    let dir_len = if let Some(at) = path
        .find("PS3_GAME/USRDIR/")
        .or_else(|| path.find("PS3_GAME\\USRDIR\\"))
    {
        // strlen("PS3_GAME/")
        at + 9
    } else if let Some(at) = path.find("USRDIR/").or_else(|| path.find("USRDIR\\")) {
        at
    } else {
        path.len() - file_name(&path).len()
    };
    let sfo = format!("{}PARAM.SFO", &path[..dir_len]);

    let mut md5 = md5::Context::new();
    let mut buffer = vec![0u8; CHUNK];
    for (file, what) in [
        (&sfo, "Not a PS3 game folder"),
        (&path, "Could not open primary executable"),
    ] {
        let Ok(mut file) = File::open(file) else {
            log::debug!("{what}");
            return None;
        };
        loop {
            let n = read_full(&mut file, &mut buffer);
            md5.consume(&buffer[..n]);
            if n < buffer.len() {
                break;
            }
        }
    }
    Some(finalize(md5))
}

/// The hash of a ROM's content (a file, or the single ROM of an archive):
/// `name` is the file's path (for its extension).
fn hash_content(console: u16, name: &str, src: &mut dyn Source) -> Option<String> {
    let len = src.len();
    let capped = len.min(MAX_BUFFER_SIZE);
    let ext = extension(name);
    match console {
        // the buffered consoles: a copier header is ignored
        ATARI_7800 | ATARI_LYNX | FAMICOM_DISK_SYSTEM | NINTENDO | PC_ENGINE
        | SUPER_CASSETTEVISION | SUPER_NINTENDO => {
            let mut head = [0u8; 16];
            src.read_at(0, &mut head);
            let skip = header_size(console, &head, capped);
            Some(md5_range(src, skip, capped, |_| {}))
        }
        NINTENDO_64 => n64(src),
        NINTENDO_DS | NINTENDO_DSI => nintendo_ds(src),
        ARCADE => neogeo_cart(src),
        ARDUBOY => {
            if ext == "arduboy" {
                // a zip package inside an archive
                log::warn!("cheevos -> .arduboy packages in archives are not supported ({name})");
                None
            } else {
                Some(text(src, capped))
            }
        }
        PSP if ext == "pbp" => Some(md5_range(src, 0, capped, |_| {})),
        THREEDO | DREAMCAST | PCFX | PLAYSTATION | PLAYSTATION_2 | SEGA_CD | SATURN | PSP
        | NEO_GEO_CD => {
            if ext == "cso" || ext == "chd" {
                log::warn!("cheevos -> compressed images in archives are not supported ({name})");
                return None;
            }
            disc_hash(console, &mut disc::Disc::single(src))
        }
        // rcheevos hashes an FM Towns buffer whole
        FM_TOWNS => Some(md5_range(src, 0, capped, |_| {})),
        // they are read from their own files only
        PC_ENGINE_CD | ATARI_JAGUAR_CD | GAMECUBE | WII | PLAYSTATION_3 | MS_DOS | NINTENDO_3DS => {
            None
        }
        // generic whole-file hash
        _ => Some(md5_range(src, 0, capped, |_| {})),
    }
}

/// The copier header to skip for the buffered consoles: `head` is the
/// start of the ROM, `size` its size (at most [`MAX_BUFFER_SIZE`]).
fn header_size(console: u16, head: &[u8; 16], size: u64) -> u64 {
    match console {
        // if the file contains a header, ignore it
        ATARI_7800 if size > 128 && &head[1..10] == b"ATARI7800" => 128,
        ATARI_LYNX if size > 64 && &head[..5] == b"LYNX\0" => 64,
        NINTENDO | FAMICOM_DISK_SYSTEM
            if size > 16 && (&head[..4] == b"NES\x1a" || &head[..4] == b"FDS\x1a") =>
        {
            16
        }
        // the PCE header has no marks: the core takes anything 512 bytes
        // more than a multiple of 8 KB (rcheevos tests the 512 bit)
        PC_ENGINE if size & 512 != 0 => 512,
        SUPER_CASSETTEVISION if size > 32 && &head[..6] == b"EmuSCV" => 32,
        SUPER_NINTENDO if size % 0x2000 == 512 => 512,
        _ => 0,
    }
}

/// `rc_hash_n64`: the ROM converted to the big-endian `.z64` order.
fn n64(src: &mut dyn Source) -> Option<String> {
    let mut first = [0u8; 1];
    src.read_at(0, &mut first);
    let size = src.len().min(MAX_BUFFER_SIZE);
    match first[0] {
        // z64 format (big endian [native]), ndd format (don't byteswap)
        0x80 | 0xE8 | 0x22 => Some(md5_range(src, 0, size, |_| {})),
        // v64 format (byteswapped)
        0x37 => Some(md5_range(src, 0, size, byteswap16)),
        // n64 format (little endian)
        0x40 => Some(md5_range(src, 0, size, byteswap32)),
        _ => {
            log::debug!("Not a Nintendo 64 ROM");
            None
        }
    }
}

/// A little-endian `u32` at `at`.
fn le32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// `rc_hash_nintendo_ds`: the header (352 bytes), the ARM9 and ARM7 code
/// and the icon and labels (2560 bytes, zero-padded).
fn nintendo_ds(src: &mut dyn Source) -> Option<String> {
    let mut header = [0u8; 512];
    if src.read_at(0, &mut header) != 512 {
        return None;
    }
    let mut offset = 0u64;
    if header[..4] == [0x2E, 0x00, 0x00, 0xEA] && header[0xB0..0xB4] == [0x44, 0x46, 0x96, 0] {
        // SuperCard header detected, ignore it
        offset = 512;
        src.read_at(offset, &mut header);
    }

    let arm9_addr = le32(&header, 0x20);
    let arm9_size = le32(&header, 0x2C);
    let arm7_addr = le32(&header, 0x30);
    let arm7_size = le32(&header, 0x3C);
    let icon_addr = le32(&header, 0x68);

    if u64::from(arm9_size) + u64::from(arm7_size) > 16 * 1024 * 1024 {
        // sanity check - code blocks are typically less than 1MB each -
        // assume not a DS ROM
        log::debug!("arm9 code size ({arm9_size}) + arm7 code size ({arm7_size}) exceeds 16MB");
        return None;
    }

    let mut md5 = md5::Context::new();
    md5.consume(&header[..0x160]);
    let mut buffer = vec![0u8; CHUNK];
    for (addr, size) in [(arm9_addr, arm9_size), (arm7_addr, arm7_size)] {
        let mut pos = u64::from(addr) + offset;
        let mut left = u64::from(size);
        while left > 0 {
            let want = left.min(CHUNK as u64) as usize;
            let n = src.read_at(pos, &mut buffer[..want]);
            // rcheevos hashes its whole buffer, read or not
            buffer[n..want].fill(0);
            md5.consume(&buffer[..want]);
            pos += want as u64;
            left -= want as u64;
        }
    }
    let mut icon = [0u8; 0xA00];
    // some homebrew games don't provide a full icon block: zero-padded
    src.read_at(u64::from(icon_addr) + offset, &mut icon);
    md5.consume(icon);
    Some(finalize(md5))
}

/// `rc_hash_neogeo_cart`: the ROM data of a `.neo` file, after its
/// 4096-byte header.
fn neogeo_cart(src: &mut dyn Source) -> Option<String> {
    const HEADER_SIZE: u64 = 4096;
    let mut magic = [0u8; 4];
    if src.read_at(0, &mut magic) != 4 || &magic != b"NEO\x01" || src.len() <= HEADER_SIZE {
        log::debug!("Not a valid .neo file");
        return None;
    }
    let size = (src.len() - HEADER_SIZE).min(MAX_BUFFER_SIZE);
    Some(md5_range(src, HEADER_SIZE, HEADER_SIZE + size, |_| {}))
}

/// `rc_hash_text` (Arduboy `.hex`): each line followed by `\n`, whatever
/// its line ending (`\r\n`, `\r` or `\n`); one is hashed after the last
/// line too, even without one in the file. The text (a few KB) is read
/// whole, as rcheevos does.
fn text(src: &mut dyn Source, size: u64) -> String {
    let mut buffer = vec![0u8; usize::try_from(size).unwrap_or(0)];
    let n = src.read_at(0, &mut buffer);
    buffer[n..].fill(0);

    let mut md5 = md5::Context::new();
    let stop = buffer.len();
    let mut scan = 0;
    loop {
        let line = scan;
        // find end of line
        while scan < stop && buffer[scan] != b'\r' && buffer[scan] != b'\n' {
            scan += 1;
        }
        md5.consume(&buffer[line..scan]);
        // include a normalized line ending
        md5.consume(b"\n");
        // skip newline
        if scan < stop && buffer[scan] == b'\r' {
            scan += 1;
        }
        if scan < stop && buffer[scan] == b'\n' {
            scan += 1;
        }
        if scan >= stop {
            break;
        }
    }
    finalize(md5)
}

/// The FBNeo folders whose name is part of an arcade hash (`rc_hash_arcade`).
const FBNEO_FOLDERS: &[&str] = &[
    "nes",
    "fds",
    "sms",
    "msx",
    "ngp",
    "pce",
    "chf",
    "sgx",
    "tg16",
    "msx1",
    "neocd",
    "coleco",
    "sg1000",
    "genesis",
    "gamegear",
    "megadriv",
    "pcengine",
    "channelf",
    "spectrum",
    "megadrive",
    "supergrafx",
    "zxspectrum",
    "mastersystem",
    "colecovision",
];

/// `rc_hash_arcade`: the MD5 of the ROM set's name without extension,
/// prefixed with its folder for FBNeo's console folders (`nes_smb`); a
/// folder without extension is hashed whole.
fn arcade(path: &str) -> String {
    let name = file_name(path);
    let Some(dot) = name.rfind('.') else {
        return format!("{:x}", md5::compute(name.as_bytes()));
    };
    let stem = &name[..dot];

    let dir = &path[..path.len() - name.len()];
    if dir.len() > 1 {
        let dir = &dir[..dir.len() - 1];
        let folder = file_name(dir);
        if folder.len() < 16 {
            let folder = folder.to_ascii_lowercase();
            if FBNEO_FOLDERS.contains(&folder.as_str()) && folder.len() + stem.len() + 1 < 128 {
                return format!("{:x}", md5::compute(format!("{folder}_{stem}")));
            }
        }
    }

    format!("{:x}", md5::compute(stem.as_bytes()))
}

/// `rc_hash_get_first_item_from_playlist`: the first line of a playlist
/// that is not empty or a `#` comment (of its first 1023 bytes), relative
/// to the playlist's folder unless absolute.
pub(crate) fn first_item_from_playlist(path: &str) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let mut buffer = vec![0u8; 1023];
    let n = read_full(&mut file, &mut buffer);
    buffer.truncate(n);
    // C string
    if let Some(nul) = buffer.iter().position(|&b| b == 0) {
        buffer.truncate(nul);
    }
    let text = String::from_utf8_lossy(&buffer);

    let mut rest: &str = &text;
    let item = loop {
        // ignore empty and commented lines
        while rest.starts_with(['#', '\r', '\n']) {
            rest = match rest.find('\n') {
                Some(nl) => &rest[nl + 1..],
                None => "",
            };
        }
        let (line, next) = match rest.find('\n') {
            Some(nl) => (&rest[..nl], Some(&rest[nl + 1..])),
            None => (rest, None),
        };
        let line = line.trim_end();
        if !line.is_empty() {
            break line;
        }
        rest = next?;
    };

    if is_absolute(item) {
        Some(item.to_owned())
    } else {
        let name = file_name(path);
        Some(format!("{}{item}", &path[..path.len() - name.len()]))
    }
}

/// `rc_hash_path_is_absolute`.
fn is_absolute(path: &str) -> bool {
    let b = path.as_bytes();
    if b.is_empty() {
        return false;
    }
    // "/path/to/file" or "\path\to\file"
    if b[0] == b'/' || b[0] == b'\\' {
        return true;
    }
    // "C:\path\to\file"
    if b.len() > 2 && b[1] == b':' && b[2] == b'\\' {
        return true;
    }
    // "scheme:/path/to/file"
    path.contains(":/")
}

/// `rc_hash_generate_from_playlist`: the hash of the playlist's first
/// disc.
fn from_playlist(console: u16, path: &str) -> Option<String> {
    let disc = first_item_from_playlist(path)?;
    generate_from_file(console, &disc)
}

/// Batocera's `cheevosConsoleID`: the RetroAchievements console of each
/// platform (MiSTerStation adds the platforms Batocera has under other
/// names, and the consoles RetroAchievements added since).
const CONSOLE_OF_PLATFORM: &[(PlatformId, u16)] = &[
    (PlatformId::Arcade, ARCADE),
    (PlatformId::Neogeo, ARCADE),
    (PlatformId::SegaMegaDrive, MEGA_DRIVE),
    (PlatformId::SegaGenesis, MEGA_DRIVE),
    (PlatformId::Nintendo64, NINTENDO_64),
    (PlatformId::SuperNintendo, SUPER_NINTENDO),
    (PlatformId::GameBoy, GAMEBOY),
    (PlatformId::GameBoyAdvance, GAMEBOY_ADVANCE),
    (PlatformId::GameBoyColor, GAMEBOY_COLOR),
    (PlatformId::NintendoEntertainmentSystem, NINTENDO),
    (PlatformId::FamicomDiskSystem, FAMICOM_DISK_SYSTEM),
    (PlatformId::Turbografx16, PC_ENGINE),
    (PlatformId::Supergrafx, PC_ENGINE),
    (PlatformId::SegaCd, SEGA_CD),
    (PlatformId::Sega32x, SEGA_32X),
    (PlatformId::SegaMasterSystem, MASTER_SYSTEM),
    (PlatformId::Playstation, PLAYSTATION),
    (PlatformId::AtariLynx, ATARI_LYNX),
    (PlatformId::NeogeoPocket, NEOGEO_POCKET),
    (PlatformId::NeogeoPocketColor, NEOGEO_POCKET),
    (PlatformId::SegaGameGear, GAME_GEAR),
    (PlatformId::NintendoGamecube, GAMECUBE),
    (PlatformId::AtariJaguar, ATARI_JAGUAR),
    (PlatformId::NintendoDs, NINTENDO_DS),
    (PlatformId::NintendoWii, WII),
    (PlatformId::NintendoWiiU, WII_U),
    (PlatformId::Playstation2, PLAYSTATION_2),
    (PlatformId::Playstation3, PLAYSTATION_3),
    (PlatformId::Xbox, XBOX),
    (PlatformId::VideopacOdyssey2, MAGNAVOX_ODYSSEY2),
    (PlatformId::NintendoPokemonMini, POKEMON_MINI),
    (PlatformId::Atari2600, ATARI_2600),
    (PlatformId::Pc, MS_DOS),
    (PlatformId::NintendoVirtualBoy, VIRTUAL_BOY),
    (PlatformId::Msx, MSX),
    (PlatformId::Msx2, MSX),
    (PlatformId::Msx2Plus, MSX),
    (PlatformId::MsxTurboR, MSX),
    (PlatformId::Commodore64, COMMODORE_64),
    (PlatformId::Zx81Sinclar, ZX81),
    (PlatformId::Oricatmos, ORIC),
    (PlatformId::SegaSg1000, SG1000),
    (PlatformId::Amiga, AMIGA),
    (PlatformId::AtariSt, ATARI_ST),
    (PlatformId::AmstradCpc, AMSTRAD_PC),
    (PlatformId::AppleIi, APPLE_II),
    (PlatformId::SegaSaturn, SATURN),
    (PlatformId::SegaDreamcast, DREAMCAST),
    (PlatformId::PlaystationPortable, PSP),
    (PlatformId::Threedo, THREEDO),
    (PlatformId::Colecovision, COLECOVISION),
    (PlatformId::Intellivision, INTELLIVISION),
    (PlatformId::Vectrex, VECTREX),
    (PlatformId::NecPc8801, PC8800),
    (PlatformId::NecPc9801, PC9800),
    (PlatformId::NecPcfx, PCFX),
    (PlatformId::Atari5200, ATARI_5200),
    (PlatformId::Atari7800, ATARI_7800),
    (PlatformId::SharpX6800, X68K),
    (PlatformId::Wonderswan, WONDERSWAN),
    (PlatformId::WonderswanColor, WONDERSWAN),
    (PlatformId::NeogeoCd, NEO_GEO_CD),
    (PlatformId::FairchildChannelf, FAIRCHILD_CHANNEL_F),
    (PlatformId::Fmtowns, FM_TOWNS),
    (PlatformId::ZxSpectrum, ZX_SPECTRUM),
    (PlatformId::NintendoGameAndWatch, GAME_AND_WATCH),
    (PlatformId::NokiaNgage, NOKIA_NGAGE),
    (PlatformId::Nintendo3ds, NINTENDO_3DS),
    (PlatformId::WataraSupervision, SUPERVISION),
    (PlatformId::SharpX1, SHARPX1),
    (PlatformId::Tic80, TIC80),
    (PlatformId::ThomsonMoto, THOMSONTO8),
    (PlatformId::CreatonicMegaDuck, MEGADUCK),
    (PlatformId::Arduboy, ARDUBOY),
    (PlatformId::Wasm4, WASM4),
    (PlatformId::EmersonArcadia2001, ARCADIA_2001),
    (PlatformId::Vc4000, INTERTON_VC_4000),
    (PlatformId::Vic20, VIC20),
    (PlatformId::SuperCassetteVision, SUPER_CASSETTEVISION),
    (PlatformId::PhilipsCdi, CDI),
    (PlatformId::SuperNintendoMsu1, SUPER_NINTENDO),
    (PlatformId::AtariJaguarCd, ATARI_JAGUAR_CD),
    (PlatformId::TurbografxCd, PC_ENGINE_CD),
    (PlatformId::Uzebox, UZEBOX),
];

/// The RetroAchievements console of a system: the first of its platforms
/// that has one; 0 when none.
pub fn system_console(system: &SystemData) -> u16 {
    system
        .get_platform_ids()
        .iter()
        .find_map(|id| {
            CONSOLE_OF_PLATFORM
                .iter()
                .find(|(platform, _)| platform == id)
                .map(|&(_, console)| console)
        })
        .unwrap_or(UNKNOWN)
}

/// [`super::HashSpec::param`] of the RetroAchievements hash: the console
/// of the game's system (`ThreadedHasher::start` skips the games without
/// one).
///
/// Batocera skips `.pbp` and `.cso` files ("currently unsupported
/// formats" of its rcheevos); RetroAchievements hashes PSP `.pbp` files
/// whole, and `.cso` images are read as the ISO they compress, so none is
/// skipped.
pub fn game_console(game: &FileData) -> Option<u32> {
    Some(u32::from(system_console(&game.get_system())))
}

#[cfg(test)]
mod tests;
