//! Gzip games (`Game.nes.gz`, `Disk.dsk.gz`): one member, named like the
//! archive without `.gz`, inflated with `flate2`'s pure Rust backend
//! (already linked for the zips). Main_MiSTer reads a gzip only as a UEF
//! tape (`support/uef`), so every other gzip is extracted.
//!
//! The member's size and CRC-32 come from the trailer (RFC 1952: CRC32,
//! ISIZE, the size modulo 2^32): an archive of 4 GiB or more is refused,
//! no more than the trailer's size is ever written (a member larger than
//! its trailer says is damaged), `flate2` checks the CRC-32 and the size
//! at the end, and a gzip of several members (concatenated, as `pigz -i`
//! or `bgzip` write) is refused.

use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use super::{
    FLUSH_EVERY, Listed, Phase, Plan, Step, UnpackError, create_folders, drop_cache, fill,
    sync_folders,
};

/// `FLG`'s reserved bits (RFC 1952): set, the file is not a gzip this
/// reader knows.
const RESERVED_FLAGS: u8 = 0xe0;

/// The member's name: the archive's without `.gz`.
pub(super) fn member_name(archive: &Path) -> Option<&str> {
    let name = archive.file_name()?.to_str()?;
    let stem = name.get(..name.len().checked_sub(3)?)?;
    (name[stem.len()..].eq_ignore_ascii_case(".gz") && !stem.is_empty()).then_some(stem)
}

/// The one member of `archive`, from its header and trailer.
pub(super) fn list(archive: &Path) -> Result<Vec<Listed>, UnpackError> {
    let name = member_name(archive)
        .ok_or_else(|| UnpackError::Unsupported(format!("{}: no name", archive.display())))?;
    let corrupt = |why: &str| UnpackError::Corrupt(format!("{}: {why}", archive.display()));
    let mut file = File::open(archive)
        .map_err(|e| UnpackError::io(format!("open {}", archive.display()), e))?;
    let read_err = |e| UnpackError::read(archive, e);
    let mut header = [0u8; 10];
    file.read_exact(&mut header)
        .map_err(|_| corrupt("not a gzip file"))?;
    if header[..3] != [0x1f, 0x8b, 8] {
        return Err(corrupt("not a gzip file (or not deflated)"));
    }
    if header[3] & RESERVED_FLAGS != 0 {
        return Err(UnpackError::Unsupported(format!(
            "{}: unknown gzip flags",
            archive.display()
        )));
    }
    let len = file.seek(SeekFrom::End(0)).map_err(read_err)?;
    if len >= 1 << 32 {
        return Err(UnpackError::Unsupported(format!(
            "{}: a gzip of 4 GiB or more",
            archive.display()
        )));
    }
    if len < 18 {
        return Err(corrupt("truncated"));
    }
    let mut trailer = [0u8; 8];
    file.seek(SeekFrom::End(-8)).map_err(read_err)?;
    file.read_exact(&mut trailer).map_err(read_err)?;
    let crc = u32::from_le_bytes([trailer[0], trailer[1], trailer[2], trailer[3]]);
    let size = u32::from_le_bytes([trailer[4], trailer[5], trailer[6], trailer[7]]);
    Ok(vec![Listed {
        name: name.to_owned(),
        size: u64::from(size),
        crc,
        symlink: false,
        unsupported: None,
    }])
}

/// A decoding error: `flate2` reports bad data (a bad deflate stream, a
/// CRC-32 or size mismatch) as `InvalidInput`.
fn decode_error(archive: &Path, e: std::io::Error) -> UnpackError {
    if e.kind() == std::io::ErrorKind::InvalidInput {
        UnpackError::Corrupt(format!("{}: {e}", archive.display()))
    } else {
        UnpackError::read(archive, e)
    }
}

/// Writes the member below `plan.temp` (see `super::extract`).
pub(super) fn extract(
    plan: &Plan,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Phase, u64, u64),
    fault: &mut dyn FnMut(Step) -> Result<(), UnpackError>,
    buf: &mut [u8],
) -> Result<(), UnpackError> {
    let folders = create_folders(plan)?;
    let archive = &plan.archive;
    let source = File::open(archive)
        .map_err(|e| UnpackError::io(format!("open {}", archive.display()), e))?;
    let pages = source.try_clone().ok();
    let mut decoder = flate2::bufread::GzDecoder::new(BufReader::new(source));
    let mut done = 0u64;
    for (n, m) in plan.members.iter().enumerate().filter(|(_, m)| !m.dir) {
        let path = plan.temp.join(&m.path);
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|e| UnpackError::io(format!("create {}", path.display()), e))?;
        let write_err = |e| UnpackError::io(format!("write {}", path.display()), e);
        let mut written = 0u64;
        let mut unflushed = 0u64;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(UnpackError::Cancelled);
            }
            let read = fill(&mut decoder, buf).map_err(|e| decode_error(archive, e))?;
            if read == 0 {
                break;
            }
            written += read as u64;
            // never more than the trailer says (a bomb, or damaged)
            if written > m.size {
                return Err(UnpackError::Corrupt(format!(
                    "{}: larger than its trailer says ({} bytes)",
                    archive.display(),
                    m.size
                )));
            }
            out.write_all(&buf[..read]).map_err(write_err)?;
            done += read as u64;
            unflushed += read as u64;
            if unflushed >= FLUSH_EVERY {
                drop_cache(&out);
                if let Some(s) = &pages {
                    drop_cache(s);
                }
                unflushed = 0;
            }
            progress(Phase::Extracting, done, plan.total);
        }
        if written != m.size {
            return Err(UnpackError::Corrupt(format!(
                "{}: {written} bytes, its trailer says {}",
                archive.display(),
                m.size
            )));
        }
        out.sync_all().map_err(write_err)?;
        drop_cache(&out);
        fault(Step::Written(n))?;
    }
    // one member only: nothing after its trailer
    let mut rest = decoder.into_inner();
    let at_end = rest
        .fill_buf()
        .map_err(|e| UnpackError::read(archive, e))?
        .is_empty();
    if !at_end {
        return Err(UnpackError::Unsupported(format!(
            "{}: a gzip of several members",
            archive.display()
        )));
    }
    if let Some(s) = &pages {
        drop_cache(s);
    }
    sync_folders(&folders)
}
