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
    check_headers(archive)?;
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

/// The largest 7z header read: the next header as stored, and an encoded
/// (compressed) header once decoded. A header takes about 100 bytes a
/// file: 16 MiB is well over 100,000 files.
pub(super) const MAX_HEADER: u64 = 16 * 1024 * 1024;

/// What an encoded header's streams information is read from: its first
/// bytes (a few dozen in practice).
const ENCODED_HEADER_READ: u64 = 4096;

/// The signature a 7z archive starts with.
const SIGNATURE: [u8; 6] = [b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C];

// Property ids of 7z's headers (7-Zip's `7zFormat.txt`).
const K_END: u8 = 0x00;
const K_PACK_INFO: u8 = 0x06;
const K_UNPACK_INFO: u8 = 0x07;
const K_SIZE: u8 = 0x09;
const K_CRC: u8 = 0x0A;
const K_FOLDER: u8 = 0x0B;
const K_CODERS_UNPACK_SIZE: u8 = 0x0C;
const K_ENCODED_HEADER: u8 = 0x17;

/// Why [`check_start_header`] or [`check_next_header`] refuse an archive.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum HeaderError {
    /// Not a 7z archive, or a header that does not hold together.
    Corrupt(&'static str),
    /// A header or a dictionary needing more memory than the MiSTer has
    /// (its size in bytes).
    TooLarge(&'static str, u64),
}

/// Checks what `sevenz-rust2` allocates from the headers before it reads
/// them: the stored next header ([`MAX_HEADER`]), and for an encoded
/// header the dictionaries of its coders ([`MAX_DICTIONARY`]) and its
/// decoded size ([`MAX_HEADER`]). `ArchiveReader::open` reads the next
/// header whole and decodes an encoded one with any dictionary, so a
/// crafted archive could otherwise exhaust the memory on a 32-bit board.
/// One 32-byte read and one of at most 4 KiB.
fn check_headers(archive: &Path) -> Result<(), UnpackError> {
    use std::io::{Read, Seek, SeekFrom};

    let fail = |e: HeaderError| match e {
        HeaderError::Corrupt(why) => {
            UnpackError::Corrupt(format!("{}: {why}", archive.display()))
        }
        HeaderError::TooLarge(what, size) => UnpackError::Unsupported(format!(
            "{}: a {} MB {what} needs more memory than the MiSTer has",
            archive.display(),
            size >> 20
        )),
    };
    let io = |e| UnpackError::io(format!("read {}", archive.display()), e);
    let mut file = File::open(archive).map_err(io)?;
    let mut start = [0u8; 32];
    if file.read_exact(&mut start).is_err() {
        return Err(fail(HeaderError::Corrupt("not a 7z archive")));
    }
    let (offset, size) = check_start_header(&start).map_err(fail)?;
    if size == 0 {
        return Ok(());
    }
    let mut head = vec![0u8; size.min(ENCODED_HEADER_READ) as usize];
    let at = offset
        .checked_add(32)
        .ok_or(HeaderError::Corrupt("next header out of range"))
        .map_err(fail)?;
    file.seek(SeekFrom::Start(at)).map_err(io)?;
    if file.read_exact(&mut head).is_err() {
        return Err(fail(HeaderError::Corrupt("next header out of range")));
    }
    check_next_header(&head).map_err(fail)
}

/// The next header's offset (after the 32 bytes of the signature header)
/// and size, from the signature header, the size within [`MAX_HEADER`].
pub(super) fn check_start_header(start: &[u8; 32]) -> Result<(u64, u64), HeaderError> {
    if start[..6] != SIGNATURE {
        return Err(HeaderError::Corrupt("not a 7z archive"));
    }
    let u64_at = |i: usize| {
        let mut b = [0u8; 8];
        b.copy_from_slice(&start[i..i + 8]);
        u64::from_le_bytes(b)
    };
    let (offset, size) = (u64_at(12), u64_at(20));
    if size > MAX_HEADER {
        return Err(HeaderError::TooLarge("header", size));
    }
    Ok((offset, size))
}

/// Checks the start of the next header: when it is an encoded header,
/// the dictionaries of its coders and the sizes it decodes to. A plain
/// header is read by `sevenz-rust2` within its stored size, which bounds
/// every count it holds.
pub(super) fn check_next_header(head: &[u8]) -> Result<(), HeaderError> {
    let mut r = HeaderReader { data: head };
    if r.byte()? != K_ENCODED_HEADER {
        return Ok(());
    }
    let mut nid = r.byte()?;
    if nid == K_PACK_INFO {
        r.number()?; // the position of the packed streams
        let streams = r.count()?;
        loop {
            match r.byte()? {
                K_SIZE => {
                    for _ in 0..streams {
                        r.number()?;
                    }
                }
                K_CRC => r.digests(streams)?,
                K_END => break,
                _ => return Err(HeaderError::Corrupt("bad pack information")),
            }
        }
        nid = r.byte()?;
    }
    if nid != K_UNPACK_INFO {
        return Ok(());
    }
    if r.byte()? != K_FOLDER {
        return Err(HeaderError::Corrupt("bad unpack information"));
    }
    let folders = r.count()?;
    if r.byte()? != 0 {
        return Err(HeaderError::Corrupt("external folders"));
    }
    let mut outputs = 0u64;
    for _ in 0..folders {
        outputs = outputs.saturating_add(r.folder()?);
    }
    if r.byte()? != K_CODERS_UNPACK_SIZE {
        return Err(HeaderError::Corrupt("bad unpack information"));
    }
    for _ in 0..outputs {
        let size = r.number()?;
        if size > MAX_HEADER {
            return Err(HeaderError::TooLarge("header", size));
        }
    }
    Ok(())
}

/// Reads 7z's header encodings from a byte slice.
struct HeaderReader<'a> {
    data: &'a [u8],
}

impl<'a> HeaderReader<'a> {
    fn byte(&mut self) -> Result<u8, HeaderError> {
        let (&b, rest) = self
            .data
            .split_first()
            .ok_or(HeaderError::Corrupt("truncated header"))?;
        self.data = rest;
        Ok(b)
    }

    fn bytes(&mut self, n: u64) -> Result<&'a [u8], HeaderError> {
        let n = usize::try_from(n)
            .ok()
            .filter(|&n| n <= self.data.len())
            .ok_or(HeaderError::Corrupt("truncated header"))?;
        let (bytes, rest) = self.data.split_at(n);
        self.data = rest;
        Ok(bytes)
    }

    /// 7z's `NUMBER`: the first byte's leading one bits count the bytes
    /// that follow (little-endian), its other bits are the high part.
    fn number(&mut self) -> Result<u64, HeaderError> {
        let first = self.byte()?;
        let mut mask = 0x80u8;
        let mut value = 0u64;
        for i in 0..8 {
            if first & mask == 0 {
                let high = u64::from(first & mask.wrapping_sub(1));
                return Ok(value | (high << (8 * i)));
            }
            value |= u64::from(self.byte()?) << (8 * i);
            mask >>= 1;
        }
        Ok(value)
    }

    /// A count of items each taking at least one byte: at most what is
    /// left.
    fn count(&mut self) -> Result<u64, HeaderError> {
        let n = self.number()?;
        if n > self.data.len() as u64 {
            return Err(HeaderError::Corrupt("count past the header's end"));
        }
        Ok(n)
    }

    /// `n` CRC-32 digests: the defined ones' bit field, then their values.
    fn digests(&mut self, n: u64) -> Result<(), HeaderError> {
        let defined = if self.byte()? == 0 {
            let bits = self.bytes(n.div_ceil(8))?;
            bits.iter().map(|b| u64::from(b.count_ones())).sum()
        } else {
            n
        };
        self.bytes(defined.saturating_mul(4))?;
        Ok(())
    }

    /// A folder's coders, each dictionary checked: its number of output
    /// streams (one unpack size each).
    fn folder(&mut self) -> Result<u64, HeaderError> {
        let coders = self.count()?;
        let (mut inputs, mut outputs) = (0u64, 0u64);
        for _ in 0..coders {
            let flags = self.byte()?;
            let id = self.bytes(u64::from(flags & 0x0F))?;
            let (i, o) = if flags & 0x10 == 0 {
                (1, 1)
            } else {
                (self.count()?, self.count()?)
            };
            inputs = inputs.saturating_add(i);
            outputs = outputs.saturating_add(o);
            if flags & 0x20 != 0 {
                let size = self.count()?;
                let props = self.bytes(size)?;
                if let Some(dict) = dictionary(id, props)
                    && dict > MAX_DICTIONARY
                {
                    return Err(HeaderError::TooLarge("dictionary", dict));
                }
            }
            if flags & 0x80 != 0 {
                return Err(HeaderError::Corrupt("alternative coder methods"));
            }
        }
        let binds = outputs
            .checked_sub(1)
            .ok_or(HeaderError::Corrupt("a folder without output"))?;
        for _ in 0..binds {
            self.number()?;
            self.number()?;
        }
        let packed = inputs
            .checked_sub(binds)
            .ok_or(HeaderError::Corrupt("bad bind pairs"))?;
        if packed > 1 {
            for _ in 0..packed {
                self.number()?;
            }
        }
        Ok(outputs)
    }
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
