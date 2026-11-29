//! 7z disc archives: listed and extracted with `sevenz-rust2` (pure Rust,
//! linked by feature `mister-linux-update` for the Linux image's archive,
//! which every MiSTer build has). Main_MiSTer cannot read a 7z at all, so
//! only disc archives are listed (`es_systems.cfg`) and unpacked.
//!
//! Memory: one decoder thread; the LZMA/LZMA2 dictionary of every block is
//! read from the headers first and an archive needing more than
//! [`MAX_DICTIONARY`] is refused (7-Zip's "ultra" level uses 64 MiB, its
//! largest setting 1.5 GiB, more than the DE10-Nano has). A solid archive
//! is decoded once, in order.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use super::{
    FLUSH_EVERY, Listed, Phase, Plan, Step, UnpackError, create_folders, drop_cache, fill,
    member_path, sync_folders,
};

/// The largest LZMA dictionary accepted.
pub(super) const MAX_DICTIONARY: u64 = 128 * 1024 * 1024;

/// `FILE_ATTRIBUTE_REPARSE_POINT` (a Windows link).
const REPARSE_POINT: u32 = 0x400;
/// The high 16 bits of the attributes hold a Unix mode (p7zip, 7-Zip on
/// Unix).
const UNIX_EXTENSION: u32 = 0x8000;

fn open(archive: &Path) -> Result<sevenz_rust2::ArchiveReader<File>, UnpackError> {
    sevenz_rust2::ArchiveReader::open(archive, sevenz_rust2::Password::empty()).map_err(|e| {
        let text = e.to_string();
        let lower = text.to_ascii_lowercase();
        // encrypted headers are decoded with AES, which is not linked
        if lower.contains("password") || lower.contains("aes") {
            UnpackError::Unsupported(format!("{}: encrypted", archive.display()))
        } else if matches!(e, sevenz_rust2::Error::UnsupportedCompressionMethod(_)) {
            UnpackError::Unsupported(format!(
                "{}: 7z compression method {text}",
                archive.display()
            ))
        } else {
            UnpackError::Corrupt(format!("{}: {text}", archive.display()))
        }
    })
}

/// The coders this build decodes (`sevenz-rust2` without its optional
/// features): copy, LZMA, LZMA2, the branch filters, BCJ2 and delta.
/// BZip2, PPMd, Deflate, Zstandard, Brotli, LZ4 and AES are not linked.
const SUPPORTED_CODERS: [&[u8]; 13] = [
    &[0x00],                   // copy
    &[0x03, 0x01, 0x01],       // LZMA
    &[0x21],                   // LZMA2
    &[0x03],                   // delta
    &[0x03, 0x03, 0x01, 0x03], // BCJ x86
    &[0x03, 0x03, 0x01, 0x1B], // BCJ2
    &[0x03, 0x03, 0x02, 0x05], // PPC
    &[0x03, 0x03, 0x04, 0x01], // IA64
    &[0x03, 0x03, 0x05, 0x01], // ARM
    &[0x0A],                   // ARM64
    &[0x03, 0x03, 0x07, 0x01], // ARM Thumb
    &[0x03, 0x03, 0x08, 0x05], // SPARC
    &[0x0B],                   // RISC-V
];

/// A coder's name for the messages.
fn coder_name(id: &[u8]) -> String {
    match id {
        [0x04, 0x02, 0x02] => "BZip2".to_owned(),
        [0x03, 0x04, 0x01] => "PPMd".to_owned(),
        [0x04, 0x01, 0x08] => "Deflate".to_owned(),
        [0x04, 0x01, 0x09] => "Deflate64".to_owned(),
        [0x04, 0xF7, 0x11, 0x01] => "Zstandard".to_owned(),
        [0x04, 0xF7, 0x11, 0x02] => "Brotli".to_owned(),
        [0x04, 0xF7, 0x11, 0x04] => "LZ4".to_owned(),
        _ => id.iter().map(|b| format!("{b:02X}")).collect(),
    }
}

/// The dictionary a coder needs, for LZMA and LZMA2.
pub(super) fn dictionary(id: &[u8], props: &[u8]) -> Option<u64> {
    match id {
        [0x21] => props.first().map(|&b| {
            if b >= 40 {
                u64::from(u32::MAX)
            } else {
                u64::from(2 | (b & 1)) << (b / 2 + 11)
            }
        }),
        [3, 1, 1] => props
            .get(1..5)
            .map(|d| u64::from(u32::from_le_bytes([d[0], d[1], d[2], d[3]]))),
        _ => None,
    }
}

/// The members of `archive`, checked for what this reader can extract.
pub(super) fn list(archive: &Path) -> Result<Vec<Listed>, UnpackError> {
    let reader = open(archive)?;
    let content = reader.archive();
    for block in &content.blocks {
        for coder in &block.coders {
            let id = coder.encoder_method_id();
            // 06 F1 07 01: AES-256 + SHA-256
            if id == [6, 0xf1, 7, 1] {
                return Err(UnpackError::Unsupported(format!(
                    "{}: encrypted",
                    archive.display()
                )));
            }
            if !SUPPORTED_CODERS.contains(&id) {
                return Err(UnpackError::Unsupported(format!(
                    "{}: 7z compression method {} (use LZMA or LZMA2)",
                    archive.display(),
                    coder_name(id)
                )));
            }
            if let Some(dict) = dictionary(id, coder.properties())
                && dict > MAX_DICTIONARY
            {
                return Err(UnpackError::Unsupported(format!(
                    "{}: a {} MB dictionary needs more memory than the MiSTer has",
                    archive.display(),
                    dict >> 20
                )));
            }
        }
    }
    Ok(content
        .files
        .iter()
        .map(|f| {
            let attributes = if f.has_windows_attributes {
                f.windows_attributes
            } else {
                0
            };
            let symlink = attributes & REPARSE_POINT != 0
                || (attributes & UNIX_EXTENSION != 0
                    && (attributes >> 16) & 0o170_000 == 0o120_000);
            let unsupported = if f.is_anti_item {
                Some(format!("\"{}\": a deletion item", f.name))
            } else if f.has_stream && f.size > 0 && !f.has_crc {
                Some(format!("\"{}\": no CRC-32", f.name))
            } else {
                None
            };
            let name = if f.is_directory && !f.name.ends_with(['/', '\\']) {
                format!("{}/", f.name)
            } else {
                f.name.clone()
            };
            Listed {
                name,
                size: f.size,
                // the CRC-32 of the member, in the low bits
                crc: f.crc as u32,
                symlink,
                unsupported,
            }
        })
        .collect())
}

/// Writes the members below the hidden folder (see `super::extract`); the
/// reader checks each member's CRC-32 at its end.
pub(super) fn extract(
    plan: &Plan,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Phase, u64, u64),
    fault: &mut dyn FnMut(Step) -> Result<(), UnpackError>,
    buf: &mut [u8],
) -> Result<(), UnpackError> {
    let folders = create_folders(plan)?;
    let mut reader = open(&plan.archive)?;
    reader.set_thread_count(1);
    let source = File::open(&plan.archive).ok();
    // by their path in the archive (a cartridge in RAM is one of them)
    let by_path: HashMap<&str, usize> = plan
        .members
        .iter()
        .enumerate()
        .filter(|(_, m)| !m.dir)
        .map(|(n, m)| (m.source.as_str(), n))
        .collect();
    let mut failure: Option<UnpackError> = None;
    let mut done = 0u64;
    let result = reader.for_each_entries(|entry, data| {
        let stop = |failure: &mut Option<UnpackError>, e: UnpackError| {
            *failure = Some(e);
            Err(sevenz_rust2::Error::Other("stopped".into()))
        };
        if entry.is_directory {
            return Ok(true);
        }
        let Some(&n) = member_path(&entry.name)
            .ok()
            .and_then(|(p, _)| by_path.get(p.as_str()))
        else {
            // not extracted (a solid block is decoded through it)
            return match std::io::copy(data, &mut std::io::sink()) {
                Ok(_) => Ok(true),
                Err(e) => stop(
                    &mut failure,
                    UnpackError::Corrupt(format!("{}: {e}", plan.archive.display())),
                ),
            };
        };
        let path = plan.temp.join(&plan.members[n].path);
        let mut out = match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(out) => out,
            Err(e) => {
                return stop(
                    &mut failure,
                    UnpackError::io(format!("create {}", path.display()), e),
                );
            }
        };
        let write_err = |e| UnpackError::io(format!("write {}", path.display()), e);
        let mut unflushed = 0u64;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return stop(&mut failure, UnpackError::Cancelled);
            }
            let read = match fill(data, buf) {
                Ok(read) => read,
                Err(e) => {
                    return stop(
                        &mut failure,
                        UnpackError::Corrupt(format!("{}: {e}", plan.archive.display())),
                    );
                }
            };
            if read == 0 {
                break;
            }
            if let Err(e) = out.write_all(&buf[..read]) {
                return stop(&mut failure, write_err(e));
            }
            done += read as u64;
            unflushed += read as u64;
            if unflushed >= FLUSH_EVERY {
                drop_cache(&out);
                if let Some(s) = &source {
                    drop_cache(s);
                }
                unflushed = 0;
            }
            progress(Phase::Extracting, done, plan.total);
        }
        if let Err(e) = out.sync_all() {
            return stop(&mut failure, write_err(e));
        }
        drop_cache(&out);
        match fault(Step::Written(n)) {
            Ok(()) => Ok(true),
            Err(e) => stop(&mut failure, e),
        }
    });
    if let Some(e) = failure {
        return Err(e);
    }
    result.map_err(|e| UnpackError::Corrupt(format!("{}: {e}", plan.archive.display())))?;
    // empty files have no stream
    for m in plan.members.iter().filter(|m| !m.dir && m.size == 0) {
        let path = plan.temp.join(&m.path);
        if std::fs::symlink_metadata(&path).is_err() {
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .map_err(|e| UnpackError::io(format!("create {}", path.display()), e))?;
        }
    }
    if let Some(s) = &source {
        drop_cache(s);
    }
    sync_folders(&folders)
}
