//! The zip reader of MiSTerStation, and its small [`writer`] (not part of ES): the central
//! directory, and the streamed content of one member (stored or deflated),
//! checked against its CRC-32 and size. Shared by the ROM hasher
//! (Batocera's `Utils::Zip::ZipFile` on miniz), the image viewer's CBZ
//! archives, the content installer (`ApiSystem::unzipFile`) and the MiSTer
//! updater (Downloader's `zipfile` archives).
//!
//! Lean: members are inflated with `flate2` (pure Rust backend, already
//! linked by `png`) while being read, so an archive of any size costs the
//! caller's copy buffer and the inflater's 32 KiB window; only the central
//! directory is kept in memory (at most [`MAX_CENTRAL_DIRECTORY`]). ZIP64
//! archives and members are read; encrypted members never are.
//!
//! Safety, for the archives downloaded from the network: member paths are
//! kept below the extraction folder ([`sanitize_member_path`]), symbolic
//! links are skipped by [`Archive::extract_all`], a link found at a
//! member's destination is replaced, never followed
//! ([`Archive::extract_to`]), a member never yields
//! more than its recorded size (so [`Archive::total_size`] bounds what an
//! extraction writes), and a member whose data is shorter or longer than
//! its size, or whose CRC-32 differs, is an error.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

#[cfg(any(feature = "mister-system", test))]
pub mod writer;

/// `End of central directory record` signature.
const EOCD_SIGNATURE: u32 = 0x0605_4b50;
/// `Zip64 end of central directory locator` signature.
const ZIP64_LOCATOR_SIGNATURE: u32 = 0x0706_4b50;
/// `Zip64 end of central directory record` signature.
const ZIP64_EOCD_SIGNATURE: u32 = 0x0606_4b50;
/// `Central directory file header` signature.
const CENTRAL_SIGNATURE: u32 = 0x0201_4b50;
/// `Local file header` signature.
const LOCAL_SIGNATURE: u32 = 0x0403_4b50;
/// Size of the end-of-central-directory record without its comment.
const EOCD_LEN: usize = 22;
/// Size of a central directory header without its name, extra field and
/// comment.
const CENTRAL_LEN: usize = 46;
/// The largest central directory read (a ROM archive's is a few KB, a
/// theme's or a Downloader archive's well under 1 MiB).
pub const MAX_CENTRAL_DIRECTORY: u64 = 32 * 1024 * 1024;
/// The largest capacity reserved ahead by [`Archive::read_to_vec`] (the
/// vector still grows to the member's size).
const MAX_RESERVE: u64 = 64 * 1024 * 1024;

/// How an archive is listed: what each caller's original reader does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// Names without the UTF-8 flag (bit 11) are CP437, as Python's
    /// `zipfile` decodes them; otherwise every name is read as UTF-8
    /// (invalid sequences replaced), the bytes miniz hands Batocera.
    pub cp437_names: bool,
    /// An encrypted member makes the whole archive an error; otherwise it
    /// is listed and only reading it fails.
    pub refuse_encrypted: bool,
}

impl Options {
    /// Batocera's `Utils::Zip` on miniz (ROM hasher, CBZ viewer).
    pub const MINIZ: Self = Self {
        cp437_names: false,
        refuse_encrypted: false,
    };
    /// Batocera's `ApiSystem::unzipFile` (content installer).
    pub const INSTALLER: Self = Self {
        cp437_names: false,
        refuse_encrypted: true,
    };
    /// Python's `zipfile` (Downloader's databases and archives).
    pub const PYTHON: Self = Self {
        cp437_names: true,
        refuse_encrypted: true,
    };
}

/// `Read + Seek`, as a trait object: the central directory and local
/// header parsing is compiled once for every reader type.
trait ReadSeek: Read + Seek {}

impl<T: Read + Seek> ReadSeek for T {}

fn bad(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("zip: {msg}"))
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn u64_at(b: &[u8], at: usize) -> u64 {
    let mut v = [0u8; 8];
    v.copy_from_slice(&b[at..at + 8]);
    u64::from_le_bytes(v)
}

/// One member of the central directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The name, decoded as [`Options::cp437_names`] says (`/`
    /// separators, folders end with `/`).
    pub name: String,
    pub flags: u16,
    pub method: u16,
    pub crc: u32,
    pub compressed_size: u64,
    pub size: u64,
    pub local_offset: u64,
    /// Made on Unix with the `S_IFLNK` type in its external attributes.
    pub symlink: bool,
    /// The stored name's bytes are valid UTF-8 (whatever the flags say):
    /// [`Entry::name`] is then exactly those bytes, the name Main_MiSTer's
    /// miniz compares a requested path with.
    pub name_is_utf8: bool,
}

impl Entry {
    /// A folder (`endsWith(name, "/")`).
    pub fn is_dir(&self) -> bool {
        self.name.ends_with('/')
    }

    /// Encrypted (general purpose flag bit 0).
    pub fn is_encrypted(&self) -> bool {
        self.flags & 1 != 0
    }

    /// The member's content read from `reader` (the archive), inflated,
    /// without CRC or size check (the RetroAchievements hash reads only
    /// parts of some members). The reader is owned, so the result can
    /// outlive the [`Archive`].
    pub fn raw_reader<R: Read + Seek>(&self, mut reader: R) -> io::Result<RawEntryReader<R>> {
        seek_to_data(&mut reader, self)?;
        let raw = reader.take(self.compressed_size);
        // the method is stored (0) or deflated (8): checked by seek_to_data
        Ok(if self.method == 0 {
            RawEntryReader::Stored(raw)
        } else {
            RawEntryReader::Deflated(Box::new(flate2::read::DeflateDecoder::new(raw)))
        })
    }
}

/// Positions `reader` at the data of `entry` (after its local header).
fn seek_to_data(reader: &mut dyn ReadSeek, entry: &Entry) -> io::Result<()> {
    if entry.is_encrypted() {
        return Err(bad("encrypted members are not supported"));
    }
    if entry.method != 0 && entry.method != 8 {
        return Err(bad(&format!(
            "compression method {} is not supported",
            entry.method
        )));
    }
    reader.seek(SeekFrom::Start(entry.local_offset))?;
    let mut local = [0u8; 30];
    reader.read_exact(&mut local)?;
    if u32_at(&local, 0) != LOCAL_SIGNATURE {
        return Err(bad("bad local header"));
    }
    let skip = i64::from(u16_at(&local, 26)) + i64::from(u16_at(&local, 28));
    reader.seek(SeekFrom::Current(skip))?;
    Ok(())
}

/// CP437 to Unicode, for names without the UTF-8 flag.
fn cp437(b: u8) -> char {
    const HIGH: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■\u{a0}";
    if b < 0x80 {
        char::from(b)
    } else {
        HIGH.chars().nth(usize::from(b - 0x80)).unwrap_or('?')
    }
}

/// Applies the ZIP64 extra field (id 1) of a central directory entry: the
/// 64-bit values of the fields stored as `0xFFFFFFFF`, in order.
fn read_zip64_extra(entry: &mut Entry, mut extra: &[u8]) {
    while extra.len() >= 4 {
        let id = u16_at(extra, 0);
        let len = usize::from(u16_at(extra, 2));
        let Some(data) = extra.get(4..4 + len) else {
            return;
        };
        if id == 1 {
            let mut at = 0;
            for field in [
                &mut entry.size,
                &mut entry.compressed_size,
                &mut entry.local_offset,
            ] {
                if *field == 0xFFFF_FFFF {
                    let Some(value) = data.get(at..at + 8) else {
                        return;
                    };
                    *field = u64_at(value, 0);
                    at += 8;
                }
            }
            return;
        }
        extra = &extra[4 + len..];
    }
}

/// The largest central directory and member count [`read_directory`]
/// accepts, checked before anything is allocated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Bytes of central directory.
    pub central_directory: u64,
    /// Members.
    pub entries: u64,
}

impl Limits {
    /// What [`Archive::open`] accepts.
    pub const DEFAULT: Self = Self {
        central_directory: MAX_CENTRAL_DIRECTORY,
        entries: u64::MAX,
    };
}

/// The entries of the central directory of `reader`, in order.
fn read_directory(
    reader: &mut dyn ReadSeek,
    options: Options,
    limits: Limits,
) -> io::Result<Vec<Entry>> {
    let len = reader.seek(SeekFrom::End(0))?;
    // the end record (22 bytes) is followed by a comment of at most 65535
    // bytes. Nearly every zip has no comment: the last 22 bytes are read
    // first, and are the record the search below finds last when they
    // start with its signature; the whole tail (up to 64 KiB, the whole
    // file for most cartridge zips) only otherwise.
    let mut record = [0u8; EOCD_LEN];
    let at_end = len >= EOCD_LEN as u64 && {
        reader.seek(SeekFrom::Start(len - EOCD_LEN as u64))?;
        reader.read_exact(&mut record)?;
        u32_at(&record, 0) == EOCD_SIGNATURE
    };
    let mut whole_tail = Vec::new();
    let tail: &[u8] = if at_end {
        &record
    } else {
        let tail_len = len.min((EOCD_LEN + 0xFFFF) as u64);
        whole_tail.resize(usize::try_from(tail_len).map_err(|_| bad("too large"))?, 0);
        reader.seek(SeekFrom::Start(len - tail_len))?;
        reader.read_exact(&mut whole_tail)?;
        &whole_tail
    };
    let tail_start = len - tail.len() as u64;
    let eocd = (0..(tail.len() + 1).saturating_sub(EOCD_LEN))
        .rev()
        .find(|&i| u32_at(tail, i) == EOCD_SIGNATURE)
        .ok_or_else(|| bad("no end of central directory"))?;
    let eocd_pos = tail_start + eocd as u64;

    let mut count = u64::from(u16_at(tail, eocd + 10));
    let mut cd_size = u64::from(u32_at(tail, eocd + 12));
    let mut cd_offset = u64::from(u32_at(tail, eocd + 16));
    drop(whole_tail);

    if count == 0xFFFF || cd_size == 0xFFFF_FFFF || cd_offset == 0xFFFF_FFFF {
        // ZIP64: the locator precedes the end record (without it, the
        // values are real: 65535 members)
        let locator_pos = eocd_pos
            .checked_sub(20)
            .ok_or_else(|| bad("no zip64 locator"))?;
        let mut locator = [0u8; 20];
        reader.seek(SeekFrom::Start(locator_pos))?;
        reader.read_exact(&mut locator)?;
        if u32_at(&locator, 0) == ZIP64_LOCATOR_SIGNATURE {
            let mut record = [0u8; 56];
            reader.seek(SeekFrom::Start(u64_at(&locator, 8)))?;
            reader.read_exact(&mut record)?;
            if u32_at(&record, 0) != ZIP64_EOCD_SIGNATURE {
                return Err(bad("bad zip64 end of central directory"));
            }
            count = u64_at(&record, 32);
            cd_size = u64_at(&record, 40);
            cd_offset = u64_at(&record, 48);
        }
    }

    if cd_size > limits.central_directory || cd_offset.saturating_add(cd_size) > len {
        return Err(bad("central directory out of bounds"));
    }
    if count > limits.entries {
        return Err(bad("too many members"));
    }
    // cd_size is at most MAX_CENTRAL_DIRECTORY
    let mut cd = vec![0u8; cd_size as usize];
    reader.seek(SeekFrom::Start(cd_offset))?;
    reader.read_exact(&mut cd)?;

    let mut entries = Vec::with_capacity(count.min(cd_size / CENTRAL_LEN as u64) as usize);
    let mut at = 0usize;
    while (entries.len() as u64) < count {
        let (entry, end) = read_entry(&cd, at, options)?;
        entries.push(entry);
        at = end;
    }
    Ok(entries)
}

/// The central directory entry at `at` of `cd`, and where the next one
/// starts.
fn read_entry(cd: &[u8], at: usize, options: Options) -> io::Result<(Entry, usize)> {
    if at + CENTRAL_LEN > cd.len() || u32_at(cd, at) != CENTRAL_SIGNATURE {
        return Err(bad("bad central directory entry"));
    }
    let made_by_unix = cd[at + 5] == 3;
    let flags = u16_at(cd, at + 8);
    let name_len = usize::from(u16_at(cd, at + 28));
    let extra_len = usize::from(u16_at(cd, at + 30));
    let comment_len = usize::from(u16_at(cd, at + 32));
    let external = u32_at(cd, at + 38);
    let name_at = at + CENTRAL_LEN;
    let end = name_at + name_len + extra_len + comment_len;
    if end > cd.len() {
        return Err(bad("bad central directory entry"));
    }
    if flags & 1 != 0 && options.refuse_encrypted {
        return Err(bad("encrypted members are not supported"));
    }
    let raw_name = &cd[name_at..name_at + name_len];
    let name = if options.cp437_names && flags & 0x800 == 0 {
        raw_name.iter().map(|&b| cp437(b)).collect()
    } else {
        String::from_utf8_lossy(raw_name).into_owned()
    };
    let mut entry = Entry {
        name,
        flags,
        method: u16_at(cd, at + 10),
        crc: u32_at(cd, at + 16),
        compressed_size: u64::from(u32_at(cd, at + 20)),
        size: u64::from(u32_at(cd, at + 24)),
        local_offset: u64::from(u32_at(cd, at + 42)),
        symlink: made_by_unix && (external >> 16) & 0o170_000 == 0o120_000,
        name_is_utf8: std::str::from_utf8(raw_name).is_ok(),
    };
    read_zip64_extra(
        &mut entry,
        &cd[name_at + name_len..name_at + name_len + extra_len],
    );
    Ok((entry, end))
}

/// An open archive: its members, in central directory order.
pub struct Archive<R> {
    reader: R,
    pub entries: Vec<Entry>,
}

impl<R: Read + Seek> Archive<R> {
    /// Reads the central directory of `reader`.
    pub fn open(reader: R, options: Options) -> io::Result<Self> {
        Self::open_with_limits(reader, options, Limits::DEFAULT)
    }

    /// [`Archive::open`], refusing a central directory over `limits`.
    ///
    /// # Errors
    ///
    /// The reader fails, the archive is not a zip or its central directory
    /// is damaged, over `limits`, or holds an encrypted member while
    /// `options` refuse them.
    pub fn open_with_limits(mut reader: R, options: Options, limits: Limits) -> io::Result<Self> {
        let entries = read_directory(&mut reader, options, limits)?;
        Ok(Self { reader, entries })
    }

    /// The size of the extracted members; `u64::MAX` when it doesn't fit
    /// (ZIP64 sizes): never smaller than what extracting would write.
    pub fn total_size(&self) -> u64 {
        self.entries
            .iter()
            .fold(0u64, |total, e| total.saturating_add(e.size))
    }

    /// The index of the member called `name`.
    #[cfg(test)]
    pub fn find(&self, name: &str) -> Option<usize> {
        self.entries.iter().position(|e| e.name == name)
    }

    /// A reader of member `index`'s content, inflated, its size and
    /// CRC-32 checked when its end is reached.
    pub fn open_entry(&mut self, index: usize) -> io::Result<EntryReader<&mut R>> {
        let entry = self
            .entries
            .get(index)
            .ok_or_else(|| bad("no such member"))?;
        Ok(EntryReader {
            remaining: entry.size,
            expected_crc: entry.crc,
            inner: entry.raw_reader(&mut self.reader)?,
            hasher: crc32fast::Hasher::new(),
            checked: false,
        })
    }

    /// The content of member `index`; a member larger than `max` bytes is
    /// an error (nothing is read).
    pub fn read_to_vec(&mut self, index: usize, max: u64) -> io::Result<Vec<u8>> {
        let size = self.size_at_most(index, max)?;
        let mut out = Vec::with_capacity(size.min(MAX_RESERVE) as usize);
        self.open_entry(index)?.read_to_end(&mut out)?;
        Ok(out)
    }

    /// [`Self::open_entry`] of a member at most `max` bytes long (an error
    /// otherwise, before anything is read): its content read as a stream
    /// instead of [`Self::read_to_vec`]'s copy.
    ///
    /// # Errors
    ///
    /// No such member, one past `max`, or its data not found.
    pub fn open_entry_max(&mut self, index: usize, max: u64) -> io::Result<EntryReader<&mut R>> {
        self.size_at_most(index, max)?;
        self.open_entry(index)
    }

    /// Member `index`'s size, an error past `max`.
    fn size_at_most(&self, index: usize, max: u64) -> io::Result<u64> {
        let size = self
            .entries
            .get(index)
            .ok_or_else(|| bad("no such member"))?
            .size;
        if size > max {
            return Err(bad("member is too large"));
        }
        Ok(size)
    }

    /// Extracts member `index` to the file `path` (its parent folders
    /// created) through `buf`. `cancel` is checked before each chunk;
    /// `sync` flushes the content to the disk before it replaces `path`.
    ///
    /// The member is written to a new file next to `path` (`O_CREAT |
    /// O_EXCL`, which never opens an existing file nor follows a link)
    /// and renamed over `path` once complete and checked: what was at
    /// `path` (a regular file, or a link planted there, which is replaced,
    /// never followed) is replaced atomically, and left untouched on any
    /// error, including a cancel (`Interrupted`), whose partial file is
    /// removed.
    pub fn extract_to(
        &mut self,
        index: usize,
        path: &Path,
        buf: &mut [u8],
        cancel: Option<&AtomicBool>,
        sync: bool,
    ) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut reader = self.open_entry(index)?;
        let (tmp, mut out) = create_temp_next_to(path)?;
        let written = (|| {
            loop {
                if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                    return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
                }
                let n = match reader.read(buf) {
                    Ok(n) => n,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(e),
                };
                if n == 0 {
                    break;
                }
                out.write_all(&buf[..n])?;
            }
            if sync {
                out.sync_all()?;
            }
            std::fs::rename(&tmp, path)
        })();
        if written.is_err() {
            drop(out);
            let _ = std::fs::remove_file(&tmp);
        }
        written
    }

    /// Extracts every member below `dest` (created when missing), calling
    /// `progress(bytes written, total)` after each file (Batocera's
    /// `unzipFile`). Member paths are sanitized ([`sanitize_member_path`];
    /// members left without one are skipped) and symbolic links skipped.
    /// Returns the bytes written, at most [`Archive::total_size`].
    pub fn extract_all(
        &mut self,
        dest: &str,
        progress: &mut dyn FnMut(u64, u64),
    ) -> io::Result<u64> {
        const BUFFER_SIZE: usize = 64 * 1024;
        let total = self.total_size();
        let mut written = 0u64;
        let mut buf = vec![0u8; BUFFER_SIZE];
        std::fs::create_dir_all(dest)?;
        for index in 0..self.entries.len() {
            let entry = &self.entries[index];
            let Some(relative) = sanitize_member_path(&entry.name) else {
                continue;
            };
            if entry.symlink {
                log::warn!("ContentInstaller: symbolic link {} skipped", entry.name);
                continue;
            }
            let path = format!("{dest}/{relative}");
            if entry.is_dir() {
                std::fs::create_dir_all(&path)?;
                continue;
            }
            let size = entry.size;
            self.extract_to(index, Path::new(&path), &mut buf, None, false)?;
            written += size;
            progress(written, total);
        }
        Ok(written)
    }
}

/// A new file next to `path` for [`Archive::extract_to`]:
/// `<path>.<pid>.<n>.part`, created with `O_CREAT | O_EXCL` (never
/// through a link); a name already taken (a file left by a crash, a link)
/// is passed over for the next one.
fn create_temp_next_to(path: &Path) -> io::Result<(PathBuf, File)> {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let mut attempts = 0;
    loop {
        let mut name = path.as_os_str().to_owned();
        name.push(format!(
            ".{}.{}.part",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let tmp = PathBuf::from(name);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
        {
            Ok(file) => return Ok((tmp, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && attempts < 16 => {
                attempts += 1;
            }
            Err(e) => return Err(e),
        }
    }
}

/// A member's path below the extraction folder, `None` when nothing is
/// left: `/` and `\` both separate components, and `..`, `.`, empty and
/// therefore absolute components are dropped (Python's
/// `ZipFile._extract_member`, plus Windows separators).
pub fn sanitize_member_path(name: &str) -> Option<String> {
    let mut out = String::with_capacity(name.len());
    for part in name
        .split(['/', '\\'])
        .filter(|p| !p.is_empty() && *p != "." && *p != "..")
    {
        if !out.is_empty() {
            out.push('/');
        }
        out.push_str(part);
    }
    (!out.is_empty()).then_some(out)
}

/// See [`Entry::raw_reader`].
pub enum RawEntryReader<R> {
    Stored(io::Take<R>),
    Deflated(Box<flate2::read::DeflateDecoder<io::Take<R>>>),
}

impl<R: Read> Read for RawEntryReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Stored(r) => r.read(buf),
            Self::Deflated(r) => r.read(buf),
        }
    }
}

/// See [`Archive::open_entry`]: never yields more than the member's size;
/// at its end, an error if the data goes on or its CRC-32 differs; an
/// error if the data ends early.
pub struct EntryReader<R> {
    inner: RawEntryReader<R>,
    hasher: crc32fast::Hasher,
    remaining: u64,
    expected_crc: u32,
    /// The end was checked.
    checked: bool,
}

impl<R: Read> EntryReader<R> {
    /// Checks the end of the member: no more data, the right CRC-32.
    fn check_end(&mut self) -> io::Result<()> {
        let mut more = [0u8; 1];
        if self.inner.read(&mut more)? != 0 {
            return Err(bad("member is longer than its size"));
        }
        if self.hasher.clone().finalize() != self.expected_crc {
            return Err(bad("CRC-32 mismatch"));
        }
        self.checked = true;
        Ok(())
    }
}

impl<R: Read> Read for EntryReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.remaining == 0 {
            if !self.checked {
                self.check_end()?;
            }
            return Ok(0);
        }
        let max = buf
            .len()
            .min(usize::try_from(self.remaining).unwrap_or(usize::MAX));
        if max == 0 {
            return Ok(0);
        }
        let n = self.inner.read(&mut buf[..max])?;
        if n == 0 {
            return Err(bad("member is truncated"));
        }
        self.hasher.update(&buf[..n]);
        self.remaining -= n as u64;
        if self.remaining == 0 {
            self.check_end()?;
        }
        Ok(n)
    }
}

/// Builds zip archives for the tests.
#[cfg(test)]
pub(crate) mod test_zip {
    use std::io::Write;

    use super::{CENTRAL_SIGNATURE, EOCD_SIGNATURE, LOCAL_SIGNATURE};

    /// A member: name, data, deflated or stored, Unix mode (0: made on
    /// MS-DOS), CRC-32 (`None`: the data's).
    #[derive(Clone, Copy)]
    pub struct Member<'a> {
        name: &'a str,
        data: &'a [u8],
        deflate: bool,
        mode: u32,
        crc: Option<u32>,
    }

    impl<'a> Member<'a> {
        /// A deflated member.
        pub fn file(name: &'a str, data: &'a [u8]) -> Self {
            Self {
                name,
                data,
                deflate: true,
                mode: 0,
                crc: None,
            }
        }

        /// A stored member.
        pub fn stored(name: &'a str, data: &'a [u8]) -> Self {
            Self {
                deflate: false,
                ..Self::file(name, data)
            }
        }

        /// Made on Unix with `mode` (`0o120_777`: a symbolic link).
        pub fn mode(self, mode: u32) -> Self {
            Self { mode, ..self }
        }

        /// A wrong CRC-32 recorded.
        pub fn crc(self, crc: u32) -> Self {
            Self {
                crc: Some(crc),
                ..self
            }
        }
    }

    /// The bytes of a zip of `(name, data, deflated)` members.
    pub fn entries(list: &[(&str, &[u8], bool)]) -> Vec<u8> {
        let members: Vec<Member<'_>> = list
            .iter()
            .map(|&(name, data, deflate)| {
                if deflate {
                    Member::file(name, data)
                } else {
                    Member::stored(name, data)
                }
            })
            .collect();
        build(&members)
    }

    /// The bytes of a zip holding `members`, with a comment like GitHub's.
    pub fn build(members: &[Member<'_>]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for m in members {
            let crc = m.crc.unwrap_or_else(|| crc32fast::hash(m.data));
            let body = if m.deflate {
                let mut e =
                    flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
                e.write_all(m.data).unwrap();
                e.finish().unwrap()
            } else {
                m.data.to_vec()
            };
            let method: u16 = if m.deflate { 8 } else { 0 };
            let offset = out.len() as u32;
            out.extend_from_slice(&LOCAL_SIGNATURE.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0x800u16.to_le_bytes());
            out.extend_from_slice(&method.to_le_bytes());
            out.extend_from_slice(&[0; 4]);
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&(body.len() as u32).to_le_bytes());
            out.extend_from_slice(&(m.data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(m.name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(m.name.as_bytes());
            out.extend_from_slice(&body);

            central.extend_from_slice(&CENTRAL_SIGNATURE.to_le_bytes());
            let made_by: u16 = if m.mode != 0 { 0x0314 } else { 0x0014 };
            central.extend_from_slice(&made_by.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&0x800u16.to_le_bytes());
            central.extend_from_slice(&method.to_le_bytes());
            central.extend_from_slice(&[0; 4]);
            central.extend_from_slice(&crc.to_le_bytes());
            central.extend_from_slice(&(body.len() as u32).to_le_bytes());
            central.extend_from_slice(&(m.data.len() as u32).to_le_bytes());
            central.extend_from_slice(&(m.name.len() as u16).to_le_bytes());
            central.extend_from_slice(&[0; 8]);
            central.extend_from_slice(&(m.mode << 16).to_le_bytes());
            central.extend_from_slice(&offset.to_le_bytes());
            central.extend_from_slice(m.name.as_bytes());
        }
        let cd_offset = out.len() as u32;
        out.extend_from_slice(&central);
        let comment = b"0123456789abcdef0123456789abcdef01234567";
        out.extend_from_slice(&EOCD_SIGNATURE.to_le_bytes());
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&(members.len() as u16).to_le_bytes());
        out.extend_from_slice(&(members.len() as u16).to_le_bytes());
        out.extend_from_slice(&(central.len() as u32).to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(&(comment.len() as u16).to_le_bytes());
        out.extend_from_slice(comment);
        out
    }
}

#[cfg(test)]
mod tests;
