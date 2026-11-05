//! The RetroAchievements hash of a zip archive's file index (rcheevos'
//! `rc_hash_zip`, re-implemented from its behavior): MS-DOS `.dosz`
//! packages (DOSBox Pure) and Arduboy `.arduboy` packages.
//!
//! Only the central directory is read, nothing is decompressed: each file
//! entry gives its name (lower-case ASCII, `/` separators), a NUL, its
//! CRC32 (4 bytes, little-endian) and its size (8 bytes, little-endian);
//! the entries are sorted bytewise and hashed in that order.

use std::fs::File;
use std::io::{Seek, SeekFrom};

use super::{file_name, finalize, read_full};

/// The `end of central directory record` (22 bytes).
const EOCD_SIZE: usize = 22;
/// A `central directory file header` without its variable fields.
const CDIR_HEADER_SIZE: usize = 46;

fn le16(b: &[u8], at: usize) -> u64 {
    u64::from(u16::from_le_bytes([b[at], b[at + 1]]))
}

fn le32(b: &[u8], at: usize) -> u64 {
    u64::from(u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]))
}

fn le64(b: &[u8], at: usize) -> u64 {
    let mut v = [0u8; 8];
    v.copy_from_slice(&b[at..at + 8]);
    u64::from_le_bytes(v)
}

/// What the filter of [`hash_zip_file`] decides for a file.
pub(super) enum Filter {
    Hash,
    Skip,
    /// Stops the hash (it fails).
    Fail,
}

fn read_at(file: &mut File, offset: u64, buf: &mut [u8]) -> usize {
    if file.seek(SeekFrom::Start(offset)).is_err() {
        return 0;
    }
    read_full(file, buf)
}

/// `rc_hash_zip_file`: appends the index of the archive `file` to `md5`
/// (every file). False when the archive cannot be read.
fn hash_zip_file(md5: &mut md5::Context, file: &mut File) -> bool {
    let Some(records) = zip_records(file, &mut |_, _| Filter::Hash) else {
        return false;
    };
    for record in &records {
        md5.consume(record);
    }
    true
}

/// The sorted index records of the archive `file` that `filter(name,
/// size)` keeps; `None` when the archive cannot be read (or the filter
/// fails).
fn zip_records(
    file: &mut File,
    filter: &mut dyn FnMut(&[u8], u64) -> Filter,
) -> Option<Vec<Vec<u8>>> {
    let archive_size = file.seek(SeekFrom::End(0)).ok()?;
    // Basic sanity checks - reject files which are too small
    if archive_size < EOCD_SIZE as u64 {
        log::debug!("ZIP is too small");
        return None;
    }

    // Find the end of central directory record by scanning the file from
    // the end towards the beginning
    let mut buf = [0u8; 2048];
    let mut ecdh_ofs = archive_size as i64 - buf.len() as i64;
    loop {
        ecdh_ofs = ecdh_ofs.max(0);
        let n = (buf.len() as u64).min(archive_size) as usize;
        if read_at(file, ecdh_ofs as u64, &mut buf[..n]) != n {
            log::debug!("ZIP read error");
            return None;
        }
        if let Some(i) = (0..=n - 4)
            .rev()
            .find(|&i| buf[i] == b'P' && le32(&buf, i) == 0x0605_4b50)
        {
            ecdh_ofs += i as i64;
            break;
        }
        if ecdh_ofs == 0 || (archive_size as i64 - ecdh_ofs) >= (0xFFFF + EOCD_SIZE as i64) {
            log::debug!("Failed to find ZIP central directory");
            return None;
        }
        ecdh_ofs -= buf.len() as i64 - 3;
    }

    // Read and verify the end of central directory record.
    if read_at(file, ecdh_ofs as u64, &mut buf[..EOCD_SIZE]) != EOCD_SIZE {
        log::debug!("Failed to read ZIP central directory");
        return None;
    }
    // Read central dir information from end of central directory header
    let mut total_files = le16(&buf, 0x0A);
    let mut cdir_size = le32(&buf, 0x0C);
    let mut cdir_ofs = le32(&buf, 0x10);

    // Check if this is a Zip64 file (20: the ZIP64 end of central directory
    // locator, 56: the ZIP64 end of central directory header)
    if (cdir_ofs == 0xFFFF_FFFF || cdir_size == 0xFFFF_FFFF || total_files == 0xFFFF)
        && ecdh_ofs >= 20 + 56
    {
        // Read the ZIP64 end of central directory locator if it actually
        // exists
        if read_at(file, ecdh_ofs as u64 - 20, &mut buf[..20]) == 20 && le32(&buf, 0) == 0x0706_4b50
        {
            // Found the locator, now read the actual ZIP64 end of central
            // directory header
            let ecdh64_ofs = le64(&buf, 0x08);
            if ecdh64_ofs <= archive_size.saturating_sub(56)
                && read_at(file, ecdh64_ofs, &mut buf[..56]) == 56
                && le32(&buf, 0) == 0x0606_4b50
            {
                total_files = le64(&buf, 0x20);
                cdir_size = le64(&buf, 0x28);
                cdir_ofs = le64(&buf, 0x30);
            }
        }
    }

    // Basic verificaton of central directory (limit to a 256MB content
    // directory)
    if cdir_size >= 0x1000_0000
        || cdir_size < total_files.saturating_mul(CDIR_HEADER_SIZE as u64)
        || cdir_ofs.saturating_add(cdir_size) > archive_size
    {
        log::debug!("Central directory of ZIP file is invalid");
        return None;
    }

    // Read entire central directory to a buffer
    let mut cdir = vec![0u8; cdir_size as usize];
    if read_at(file, cdir_ofs, &mut cdir) != cdir.len() {
        log::debug!("Failed to read central directory of ZIP file");
        return None;
    }

    let mut records: Vec<Vec<u8>> = Vec::new();
    let mut at = 0usize;
    let mut i_file = 0u64;
    // Now process the central directory file records
    while i_file < total_files && at + CDIR_HEADER_SIZE <= cdir.len() {
        let e = &cdir[at..];
        let signature = le32(e, 0x00);
        let method = le16(e, 0x0A);
        let crc32 = le32(e, 0x10) as u32;
        let mut comp_size = le32(e, 0x14);
        let mut decomp_size = le32(e, 0x18);
        let filename_len = le16(e, 0x1C) as usize;
        let extra_len = le16(e, 0x1E) as usize;
        let comment_len = le16(e, 0x20) as usize;
        // ES quirk (rcheevos'): only the low 16 bits of the external
        // attributes are read
        let external_attr = le16(e, 0x26);
        let mut local_hdr_ofs = le32(e, 0x2A);
        let entry_len = CDIR_HEADER_SIZE + filename_len + extra_len + comment_len;

        // expected central directory entry signature
        if signature != 0x0201_4b50 {
            break;
        }
        i_file += 1;
        if at + CDIR_HEADER_SIZE + filename_len + extra_len > cdir.len() {
            log::debug!("Encountered invalid entry in ZIP central directory");
            return None;
        }
        let name = &e[CDIR_HEADER_SIZE..CDIR_HEADER_SIZE + filename_len];
        let next = at + entry_len;

        // Ignore records describing a directory (we only hash file
        // records)
        if name.is_empty()
            || name.ends_with(b"/")
            || name.ends_with(b"\\")
            || external_attr & 0x10 != 0
        {
            at = next;
            continue;
        }

        // Handle Zip64 fields
        if decomp_size == 0xFFFF_FFFF || comp_size == 0xFFFF_FFFF || local_hdr_ofs == 0xFFFF_FFFF {
            let extra =
                &e[CDIR_HEADER_SIZE + filename_len..CDIR_HEADER_SIZE + filename_len + extra_len];
            let mut x = 0usize;
            while x + 4 < extra.len() {
                let field_end = x + 4 + le16(extra, x + 2) as usize;
                if le16(extra, x) != 0x0001 || field_end > extra.len() {
                    // Not the Zip64 extended information extra field
                    x = field_end;
                    continue;
                }
                let mut field = x + 4;
                for value in [&mut decomp_size, &mut comp_size, &mut local_hdr_ofs] {
                    if *value == 0xFFFF_FFFF {
                        if field_end - field < 8 {
                            log::debug!("Encountered invalid Zip64 file");
                            return None;
                        }
                        *value = le64(extra, field);
                        field += 8;
                    }
                }
                break;
            }
        }

        // Basic sanity check on file record (30: the local header before
        // the compressed data)
        if (method == 0 && decomp_size != comp_size)
            || (decomp_size != 0 && comp_size == 0)
            || local_hdr_ofs.saturating_add(30).saturating_add(comp_size) > archive_size
        {
            log::debug!("Encountered invalid entry in ZIP central directory");
            return None;
        }

        match filter(name, decomp_size) {
            Filter::Fail => return None,
            // this file shouldn't be hashed
            Filter::Skip => {
                at = next;
                continue;
            }
            Filter::Hash => {}
        }

        log::debug!(
            "File in ZIP: {} ({decomp_size} bytes, CRC32 = {crc32:08X})",
            String::from_utf8_lossy(name)
        );
        // the file name (back-slashes to slashes, ASCII upper case to
        // lower case), a terminator, the CRC32 and the decompressed size
        let mut record: Vec<u8> = name
            .iter()
            .map(|&c| {
                if c == b'\\' {
                    b'/'
                } else {
                    c.to_ascii_lowercase()
                }
            })
            .collect();
        record.push(0);
        record.extend_from_slice(&crc32.to_le_bytes());
        record.extend_from_slice(&decomp_size.to_le_bytes());
        records.push(record);
        at = next;
    }

    log::debug!("Hashing {} files in ZIP archive", records.len());
    // Sort the file list (bytewise, over the shorter record)
    records.sort_by(|a, b| {
        let len = a.len().min(b.len());
        a[..len].cmp(&b[..len])
    });
    Some(records)
}

/// `rc_hash_arduboyfx`: the `.hex` and `.bin` files of an `.arduboy`
/// package (its `info.json` and screenshots are not hashed).
pub(super) fn arduboy(path: &str) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let mut filter = |name: &[u8], _: u64| {
        let ext = name.len().checked_sub(4).map(|at| &name[at..]);
        match ext {
            // keep hex and bin
            Some(ext) if ext.eq_ignore_ascii_case(b".hex") || ext.eq_ignore_ascii_case(b".bin") => {
                Filter::Hash
            }
            _ => Filter::Skip,
        }
    };
    let records = zip_records(&mut file, &mut filter)?;
    let mut md5 = md5::Context::new();
    for record in &records {
        md5.consume(record);
    }
    Some(finalize(md5))
}

/// `rc_hash_ms_dos`: the index of a DOSBox Pure `.dosz` package, after its
/// parent's (named by a `<parent>.parent` file of its root) and followed
/// by the index of its `.dosc` companion (the same path ending in `c`)
/// when there is one.
pub(super) fn ms_dos(path: &str) -> Option<String> {
    let mut md5 = md5::Context::new();
    dosz(&mut md5, path, &mut Vec::new()).then(|| finalize(md5))
}

/// `rc_hash_dosz`: appends `path`'s index (after its parent's) and its
/// `.dosc` companion's; `children` are the packages being hashed whose
/// parent `path` is.
fn dosz(md5: &mut md5::Context, path: &str, children: &mut Vec<String>) -> bool {
    let Ok(mut file) = File::open(path) else {
        log::debug!("Could not open file {path}");
        return false;
    };
    let mut parents = 0u32;
    let records = {
        let mut filter = |name: &[u8], size: u64| {
            // A DOSZ file can contain a special empty <base>.dosz.parent
            // file in its root which means a parent dosz file is used
            let parent = name
                .len()
                .checked_sub(7)
                .filter(|&at| at > 0 && name[at..].eq_ignore_ascii_case(b".parent"))
                .map(|at| &name[..at]);
            let Some(parent) = parent else {
                return Filter::Hash;
            };
            if size != 0 || name.contains(&b'/') || name.contains(&b'\\') {
                return Filter::Hash;
            }
            // A DOSZ file can only have one parent file
            parents += 1;
            if parents > 1 {
                return Filter::Fail;
            }
            // process the parent (hashed ahead of this index). if it
            // fails, stop
            if !ms_dos_parent(md5, path, parent, children) {
                return Filter::Fail;
            }
            // We don't hash this meta file so a user is free to rename it
            // and the parent file
            Filter::Skip
        };
        zip_records(&mut file, &mut filter)
    };
    let Some(records) = records else {
        return false;
    };
    for record in &records {
        md5.consume(record);
    }

    // Check if an associated .dosc file exists: swap the z to c and use
    // the same capitalization, hash the file if it exists
    let dosc = if let Some(stem) = path.strip_suffix('z') {
        Some(format!("{stem}c"))
    } else {
        path.strip_suffix('Z').map(|stem| format!("{stem}C"))
    };
    if let Some(Ok(mut file)) = dosc.map(File::open) {
        // Hash the entire contents of the DOSC file
        if !hash_zip_file(md5, &mut file) {
            return false;
        }
    }
    true
}

/// `rc_hash_ms_dos_parent`: hashes the parent package `parent_name` (in
/// `child`'s folder) ahead of the child.
fn ms_dos_parent(
    md5: &mut md5::Context,
    child: &str,
    parent_name: &[u8],
    children: &mut Vec<String>,
) -> bool {
    let dir = &child[..child.len() - file_name(child).len()];
    let parent = format!("{dir}{}", String::from_utf8_lossy(parent_name));
    // Make sure there is no recursion where a parent DOSZ is an already
    // seen child DOSZ
    if children.contains(&parent) {
        log::debug!("Invalid DOSZ file with recursive parents");
        return false;
    }
    children.push(child.to_owned());
    // Fully hash the parent DOSZ ahead of the child
    let ok = dosz(md5, &parent, children);
    children.pop();
    ok
}
