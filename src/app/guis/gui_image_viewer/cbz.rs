//! The CBZ part of Batocera's image viewer (`loadCbz`, J2): the pages of
//! a zip archive of images, read from the archive one at a time.
//!
//! Lean: Batocera extracts every page to a temporary folder (`/tmp`, which
//! is RAM on a MiSTer) on a thread pool; here a page is read from the
//! archive into memory when it is shown, decoded, and the compressed bytes
//! dropped. Only the central directory is kept while the viewer is open.

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};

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
/// The largest central directory read.
const MAX_CENTRAL_DIRECTORY: u64 = 16 * 1024 * 1024;
/// The largest page read (compressed or not): larger entries are skipped
/// like corrupt ones.
pub const MAX_PAGE_BYTES: u64 = 64 * 1024 * 1024;

/// The image types a page may be.
///
/// Batocera bug fixed: Batocera kept the `.jpg` entries only, so the PNG,
/// JPEG-named and WebP pages most comic archives also hold were missing.
const PAGE_EXTENSIONS: [&str; 6] = [".jpg", ".jpeg", ".png", ".gif", ".webp", ".bmp"];

/// One page of the archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    method: u16,
    flags: u16,
    compressed_size: u64,
    size: u64,
    local_offset: u64,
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

/// An open CBZ archive: its pages, in reading order.
#[derive(Debug)]
pub struct Archive {
    file: File,
    pages: Vec<Entry>,
}

impl Archive {
    /// Opens `path` and lists its pages (`loadCbz`): image entries not
    /// starting with `__` (`__MACOSX`), sorted by name without case.
    pub fn open(path: &str) -> io::Result<Self> {
        let mut file = File::open(path)?;
        let mut pages: Vec<Entry> = read_central_directory(&mut file)?
            .into_iter()
            .filter(|e| {
                let lower = e.name.to_lowercase();
                !e.name.starts_with("__")
                    && !lower.ends_with('/')
                    && PAGE_EXTENSIONS.iter().any(|ext| lower.ends_with(ext))
            })
            .collect();
        pages.sort_by_cached_key(|e| e.name.to_lowercase());
        Ok(Self { file, pages })
    }

    /// The number of pages.
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// The page names (tests).
    pub fn page_names(&self) -> Vec<&str> {
        self.pages.iter().map(|e| e.name.as_str()).collect()
    }

    /// The content of page `index` (stored or deflated, CRC not checked:
    /// the image decoder rejects a damaged page).
    pub fn read_page(&mut self, index: usize) -> io::Result<Vec<u8>> {
        let entry = self.pages.get(index).ok_or_else(invalid)?.clone();
        if entry.flags & 1 != 0 || entry.size > MAX_PAGE_BYTES {
            // encrypted, or too large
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
        let mut out = Vec::with_capacity(entry.size as usize);
        match entry.method {
            0 => {
                compressed.take(MAX_PAGE_BYTES).read_to_end(&mut out)?;
            }
            8 => {
                flate2::bufread::DeflateDecoder::new(compressed)
                    .take(MAX_PAGE_BYTES)
                    .read_to_end(&mut out)?;
            }
            _ => return Err(invalid()),
        }
        Ok(out)
    }
}

/// The entries of the central directory.
fn read_central_directory(file: &mut File) -> io::Result<Vec<Entry>> {
    let len = file.seek(SeekFrom::End(0))?;
    // the end record (22 bytes) is followed by a comment of at most 65535
    // bytes
    let tail_len = len.min(22 + 65535);
    let mut tail = vec![0u8; usize::try_from(tail_len).map_err(|_| invalid())?];
    file.seek(SeekFrom::Start(len - tail_len))?;
    file.read_exact(&mut tail)?;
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
        file.seek(SeekFrom::Start(locator_pos))?;
        file.read_exact(&mut locator)?;
        if u32_at(&locator, 0) == ZIP64_LOCATOR_SIGNATURE {
            let mut record = [0u8; 56];
            file.seek(SeekFrom::Start(u64_at(&locator, 8)))?;
            file.read_exact(&mut record)?;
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
    file.seek(SeekFrom::Start(cd_offset))?;
    file.read_exact(&mut cd)?;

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
            name: String::from_utf8_lossy(&cd[at + 46..at + 46 + name_len]).into_owned(),
            flags: u16_at(&cd, at + 8),
            method: u16_at(&cd, at + 10),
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

/// Applies the ZIP64 extra field (id 1): the 64-bit values of the fields
/// stored as `0xFFFFFFFF`, in order.
fn read_zip64_extra(entry: &mut Entry, mut extra: &[u8]) {
    while extra.len() >= 4 {
        let id = u16_at(extra, 0);
        let len = usize::from(u16_at(extra, 2));
        if extra.len() < 4 + len {
            return;
        }
        if id == 1 {
            let mut field = &extra[4..4 + len];
            let mut next = |value: &mut u64| {
                if *value == 0xFFFF_FFFF && field.len() >= 8 {
                    *value = u64_at(field, 0);
                    field = &field[8..];
                }
            };
            next(&mut entry.size);
            next(&mut entry.compressed_size);
            next(&mut entry.local_offset);
            return;
        }
        extra = &extra[4 + len..];
    }
}
