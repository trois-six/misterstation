//! The part of a zip reader the hasher needs (Batocera's
//! `Utils::Zip::ZipFile` on miniz): the central directory, and the
//! streamed content of one entry (stored or deflated), checked against
//! its CRC and size like miniz does.
//!
//! Shared with the image viewer's CBZ archives
//! (`guis::gui_image_viewer::cbz`).

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};

use super::stream;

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
/// The largest central directory read (a ROM archive's is a few KB).
const MAX_CENTRAL_DIRECTORY: u64 = 16 * 1024 * 1024;

/// One entry of the central directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    /// The name, as stored (CP437 or UTF-8).
    pub name: Vec<u8>,
    pub flags: u16,
    pub method: u16,
    pub crc: u32,
    pub compressed_size: u64,
    pub size: u64,
    pub local_offset: u64,
}

impl Entry {
    /// `endsWith(name, "/")`: a folder.
    pub(crate) fn is_folder(&self) -> bool {
        self.name.ends_with(b"/")
    }

    /// `getExtension(name) == ".txt"` (case-sensitive).
    pub(crate) fn is_txt(&self) -> bool {
        let file_name = match self.name.iter().rposition(|&b| b == b'/') {
            Some(slash) => &self.name[slash + 1..],
            None => &self.name[..],
        };
        file_name
            .iter()
            .rposition(|&b| b == b'.')
            .is_some_and(|dot| &file_name[dot..] == b".txt")
    }
}

/// An open zip archive.
pub(crate) struct Zip {
    file: File,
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

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid zip archive")
}

/// The archive's single ROM (Batocera's `getMD5` / `getCRC32`): the only
/// entry that is neither a folder nor a `.txt` file; `None` when the file
/// is not a readable zip or has no or several such entries.
pub(crate) fn single_rom(path: &str) -> Option<(Zip, Entry)> {
    let mut zip = Zip::open(path).ok()?;
    let entries = zip.entries().ok()?;
    let mut roms = entries
        .into_iter()
        .filter(|e| !e.is_txt() && !e.is_folder());
    let rom = roms.next()?;
    if roms.next().is_some() {
        return None;
    }
    Some((zip, rom))
}

impl Zip {
    /// Opens an archive.
    pub(crate) fn open(path: &str) -> io::Result<Self> {
        Ok(Self {
            file: File::open(path)?,
        })
    }

    /// The entries of the central directory, in order.
    pub(crate) fn entries(&mut self) -> io::Result<Vec<Entry>> {
        let len = self.file.seek(SeekFrom::End(0))?;
        // the end record (22 bytes) is followed by a comment of at most
        // 65535 bytes
        let tail_len = len.min(22 + 65535);
        let mut tail = vec![0u8; usize::try_from(tail_len).map_err(|_| invalid())?];
        self.file.seek(SeekFrom::Start(len - tail_len))?;
        self.file.read_exact(&mut tail)?;
        let eocd = (0..tail.len().saturating_sub(21))
            .rev()
            .find(|&i| u32_at(&tail, i) == EOCD_SIGNATURE)
            .ok_or_else(invalid)?;
        let eocd_pos = len - tail_len + eocd as u64;

        let mut count = u64::from(u16_at(&tail, eocd + 10));
        let mut cd_size = u64::from(u32_at(&tail, eocd + 12));
        let mut cd_offset = u64::from(u32_at(&tail, eocd + 16));

        if count == 0xFFFF || cd_size == 0xFFFF_FFFF || cd_offset == 0xFFFF_FFFF {
            // ZIP64: the locator precedes the end record
            let locator_pos = eocd_pos.checked_sub(20).ok_or_else(invalid)?;
            let mut locator = [0u8; 20];
            self.file.seek(SeekFrom::Start(locator_pos))?;
            self.file.read_exact(&mut locator)?;
            if u32_at(&locator, 0) == ZIP64_LOCATOR_SIGNATURE {
                let mut record = [0u8; 56];
                self.file.seek(SeekFrom::Start(u64_at(&locator, 8)))?;
                self.file.read_exact(&mut record)?;
                if u32_at(&record, 0) != ZIP64_EOCD_SIGNATURE {
                    return Err(invalid());
                }
                count = u64_at(&record, 32);
                cd_size = u64_at(&record, 40);
                cd_offset = u64_at(&record, 48);
            }
        }

        if cd_size > MAX_CENTRAL_DIRECTORY || cd_offset.saturating_add(cd_size) > len {
            return Err(invalid());
        }
        let mut cd = vec![0u8; usize::try_from(cd_size).map_err(|_| invalid())?];
        self.file.seek(SeekFrom::Start(cd_offset))?;
        self.file.read_exact(&mut cd)?;

        let mut entries = Vec::new();
        let mut at = 0usize;
        while (entries.len() as u64) < count {
            if at + 46 > cd.len() || u32_at(&cd, at) != CENTRAL_SIGNATURE {
                return Err(invalid());
            }
            let name_len = usize::from(u16_at(&cd, at + 28));
            let extra_len = usize::from(u16_at(&cd, at + 30));
            let comment_len = usize::from(u16_at(&cd, at + 32));
            let end = at + 46 + name_len + extra_len + comment_len;
            if end > cd.len() {
                return Err(invalid());
            }
            let mut entry = Entry {
                name: cd[at + 46..at + 46 + name_len].to_vec(),
                flags: u16_at(&cd, at + 8),
                method: u16_at(&cd, at + 10),
                crc: u32_at(&cd, at + 16),
                compressed_size: u64::from(u32_at(&cd, at + 20)),
                size: u64::from(u32_at(&cd, at + 24)),
                local_offset: u64::from(u32_at(&cd, at + 42)),
            };
            read_zip64_extra(
                &mut entry,
                &cd[at + 46 + name_len..at + 46 + name_len + extra_len],
            );
            entries.push(entry);
            at = end;
        }

        Ok(entries)
    }

    /// The MD5 of an entry's content (`ZipFile::getFileMd5`); `None` when
    /// it cannot be extracted (encrypted, unknown method, bad CRC or
    /// size).
    pub(super) fn entry_md5(&mut self, entry: &Entry) -> Option<String> {
        let mut md5 = md5::Context::new();
        self.read_entry(entry, |chunk| md5.consume(chunk)).ok()?;
        Some(format!("{:x}", md5.finalize()))
    }

    /// The content of an entry as a reader (no CRC or size check: the
    /// RetroAchievements hash reads only parts of some entries). Reopens
    /// the archive, so the reader owns its file.
    pub(crate) fn entry_reader(path: &str, entry: &Entry) -> io::Result<Box<dyn Read + Send>> {
        if entry.flags & 1 != 0 {
            // encrypted
            return Err(invalid());
        }

        let mut file = File::open(path)?;
        let mut local = [0u8; 30];
        file.seek(SeekFrom::Start(entry.local_offset))?;
        file.read_exact(&mut local)?;
        if u32_at(&local, 0) != LOCAL_SIGNATURE {
            return Err(invalid());
        }
        let skip = i64::from(u16_at(&local, 26)) + i64::from(u16_at(&local, 28));
        file.seek(SeekFrom::Current(skip))?;

        let compressed = BufReader::new(file.take(entry.compressed_size));
        match entry.method {
            0 => Ok(Box::new(compressed)),
            8 => Ok(Box::new(flate2::bufread::DeflateDecoder::new(compressed))),
            _ => Err(invalid()),
        }
    }

    /// Streams an entry's content through `f`, then checks its CRC and
    /// size. At most one byte more than the entry's size is read (an
    /// entry larger than it says is an error).
    pub(crate) fn read_entry(&mut self, entry: &Entry, mut f: impl FnMut(&[u8])) -> io::Result<()> {
        if entry.flags & 1 != 0 {
            // encrypted
            return Err(invalid());
        }

        let mut local = [0u8; 30];
        self.file.seek(SeekFrom::Start(entry.local_offset))?;
        self.file.read_exact(&mut local)?;
        if u32_at(&local, 0) != LOCAL_SIGNATURE {
            return Err(invalid());
        }
        let skip = i64::from(u16_at(&local, 26)) + i64::from(u16_at(&local, 28));
        self.file.seek(SeekFrom::Current(skip))?;

        let compressed = BufReader::new((&self.file).take(entry.compressed_size));
        let mut crc = crc32fast::Hasher::new();
        let limit = entry.size.saturating_add(1);
        let size = match entry.method {
            0 => stream(compressed, limit, |chunk| {
                crc.update(chunk);
                f(chunk);
            })?,
            8 => stream(
                flate2::bufread::DeflateDecoder::new(compressed),
                limit,
                |chunk| {
                    crc.update(chunk);
                    f(chunk);
                },
            )?,
            _ => return Err(invalid()),
        };

        if size != entry.size || crc.finalize() != entry.crc {
            return Err(invalid());
        }
        Ok(())
    }
}

/// Applies the ZIP64 extra field (id 1) of a central directory entry: the
/// 64-bit values of the fields stored as `0xFFFFFFFF`, in order.
pub(super) fn read_zip64_extra(entry: &mut Entry, mut extra: &[u8]) {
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
