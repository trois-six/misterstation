//! The RetroAchievements hash of GameCube and Wii discs, WiiWare packages
//! and Nintendo 3DS programs (rcheevos' `rc_hash_gamecube`,
//! `rc_hash_wii` and `rc_hash_nintendo_3ds`, re-implemented from their
//! behavior).
//!
//! GameCube and Wii images are read as plain files (`.iso`, `.gcm`; the
//! compressed containers RVZ, WIA, GCZ, WBFS and CISO are not read, as by
//! rcheevos). 3DS programs are hashed when their executable is not
//! encrypted (decrypted `.3ds`/`.cci`/`.cxi`/`.cia`, `.3dsx`, `.elf`/
//! `.axf`): the keys of encrypted ones belong to the console and are not
//! available to a frontend.
//!
//! As rcheevos, reads are hashed by the size asked for: past the end of a
//! file the rest is zeroes (rcheevos hashes its buffer's earlier content).

use super::{CHUNK, FileSource, MAX_BUFFER_SIZE, Source, finalize, md5_range};

fn be32(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn le32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// Reads `buf.len()` bytes at `offset`, zeroes past the end of the data.
fn read_zeroed(src: &mut dyn Source, offset: u64, buf: &mut [u8]) -> usize {
    let n = src.read_at(offset, buf);
    buf[n..].fill(0);
    n
}

/// A big-endian `u32` at `offset`.
fn read_be32(src: &mut dyn Source, offset: u64) -> u32 {
    let mut quad = [0u8; 4];
    read_zeroed(src, offset, &mut quad);
    be32(&quad, 0)
}

/// Appends `size` bytes from `offset` to `md5`, one chunk at a time;
/// false when they are past the end of the data (a malformed image: no
/// hash rather than rcheevos' hash of stale buffer content).
fn hash_range(md5: &mut md5::Context, src: &mut dyn Source, offset: u64, size: u64) -> bool {
    if offset.saturating_add(size) > src.len() {
        log::debug!("Data out of the image ({size} bytes at {offset})");
        return false;
    }
    let mut buffer = vec![0u8; CHUNK.min(usize::try_from(size).unwrap_or(CHUNK))];
    let mut pos = offset;
    let end = offset + size;
    while pos < end {
        let want = usize::try_from(end - pos)
            .unwrap_or(CHUNK)
            .min(buffer.len());
        read_zeroed(src, pos, &mut buffer[..want]);
        md5.consume(&buffer[..want]);
        pos += want as u64;
    }
    true
}

/// `rc_hash_nintendo_disc_partition`: a partition's headers (disc header,
/// apploader) and the code and data segments of its `main.dol`; offsets
/// of Wii partitions are stored shifted right by 2 (`wii_shift`).
fn disc_partition(
    md5: &mut md5::Context,
    src: &mut dyn Source,
    part_offset: u64,
    wii_shift: u32,
) -> bool {
    const BASE_HEADER_SIZE: u32 = 0x2440;
    const MAX_HEADER_SIZE: u32 = 1024 * 1024;

    // GetApploaderSize
    let apploader_header_size = 0x20u32;
    let apploader_body_size = read_be32(src, part_offset + u64::from(BASE_HEADER_SIZE) + 0x14);
    let apploader_trailer_size = read_be32(src, part_offset + u64::from(BASE_HEADER_SIZE) + 0x18);
    let header_size = BASE_HEADER_SIZE
        .wrapping_add(apploader_header_size)
        .wrapping_add(apploader_body_size)
        .wrapping_add(apploader_trailer_size)
        .min(MAX_HEADER_SIZE);

    // Hash headers
    let mut buffer = vec![0u8; header_size as usize];
    read_zeroed(src, part_offset, &mut buffer);
    log::debug!("Hashing {header_size} byte partition header");
    md5.consume(&buffer);

    // GetBootDOLOffset: base header size is guaranteed larger than 0x423
    // therefore buffer contains dol_offset right now
    let dol_offset = u64::from(be32(&buffer, 0x420)) << wii_shift;

    // Find offsets and sizes for the 7 main.dol code segments and 11
    // main.dol data segments
    let mut addr = [0u8; 0xD8];
    read_zeroed(src, part_offset + dol_offset, &mut addr);
    for ix in 0..18 {
        let offset = u64::from(be32(&addr, ix * 4)) << wii_shift;
        let size = u64::from(be32(&addr, 0x90 + ix * 4)) << wii_shift;
        if size == 0 {
            continue;
        }
        if ix < 7 {
            log::debug!("Hashing {size} byte main.dol code segment {ix}");
        } else {
            log::debug!("Hashing {size} byte main.dol data segment {}", ix - 7);
        }
        if !hash_range(md5, src, part_offset + offset, size) {
            return false;
        }
    }
    true
}

/// `rc_hash_gamecube`: the disc's boot partition.
pub(super) fn gamecube(path: &str) -> Option<String> {
    let mut src = FileSource::open(path)?;
    // Check Magic Word
    if read_be32(&mut src, 0x1C) != 0xC233_9F3D {
        log::debug!("Not a Gamecube disc");
        return None;
    }
    let mut md5 = md5::Context::new();
    disc_partition(&mut md5, &mut src, 0, 0).then(|| finalize(md5))
}

/// `rc_hash_wii_disc`: the disc header, the region code, then for each
/// partition but the update one its title metadata, and its first 1024
/// clusters' data (encrypted discs) or its headers and `main.dol`.
fn wii_disc(md5: &mut md5::Context, src: &mut dyn Source) -> bool {
    const MAIN_HEADER_SIZE: usize = 0x80;
    const REGION_CODE_ADDRESS: u64 = 0x4E000;
    const CLUSTER_SIZE: u32 = 0x7C00;
    const MAX_CLUSTER_COUNT: u64 = 1024;

    // Check encryption byte - if 0x61 is 0, disc is encrypted
    let mut byte = [0u8; 1];
    read_zeroed(src, 0x61, &mut byte);
    let encrypted = byte[0] == 0;

    // Hash main headers
    let mut buffer = vec![0u8; CLUSTER_SIZE as usize];
    read_zeroed(src, 0, &mut buffer[..MAIN_HEADER_SIZE]);
    log::debug!(
        "Hashing {MAIN_HEADER_SIZE} byte main header for [{}]",
        String::from_utf8_lossy(&buffer[..6])
    );
    md5.consume(&buffer[..MAIN_HEADER_SIZE]);

    // Hash region code
    let mut quad = [0u8; 4];
    read_zeroed(src, REGION_CODE_ADDRESS, &mut quad);
    md5.consume(quad);

    // Scan partition table
    let mut info = [0u32; 8];
    let mut total_partition_count = 0u64;
    for (ix, entry) in info.iter_mut().enumerate() {
        *entry = read_be32(src, 0x40000 + ix as u64 * 4);
        if ix % 2 == 0 {
            total_partition_count += u64::from(*entry);
        }
    }
    if total_partition_count == 0 {
        log::debug!("No partitions found");
        return false;
    }
    // Documentation suggests it should never be more than 4
    if total_partition_count > 16 {
        log::debug!("Too many partitions");
        return false;
    }

    let mut partitions = Vec::new();
    for group in info.as_chunks::<2>().0 {
        let mut at = u64::from(group[1]) << 2;
        for _ in 0..group[0] {
            partitions.push((read_be32(src, at), read_be32(src, at + 4)));
            at += 8;
        }
    }

    // Read each partition
    for (partition, kind) in partitions {
        // Don't hash Update partition
        if kind == 1 {
            continue;
        }
        let base = u64::from(partition) << 2;

        // Hash title metadata
        let tmd_size = read_be32(src, base + 0x2A4).min(CLUSTER_SIZE) as usize;
        let tmd_offset = u64::from(read_be32(src, base + 0x2A8)) << 2;
        read_zeroed(src, base + tmd_offset, &mut buffer[..tmd_size]);
        log::debug!("Hashing {tmd_size} byte title metadata (partition type {kind})");
        md5.consume(&buffer[..tmd_size]);

        // Hash partition. ES quirk (rcheevos'): the data offset, relative
        // to the partition, is used as an offset in the disc
        let part_offset = u64::from(read_be32(src, base + 0x2B8)) << 2;
        let part_size = u64::from(read_be32(src, base + 0x2BC)) << 2;

        if encrypted {
            let cluster_count = (part_size / 0x8000).min(MAX_CLUSTER_COUNT);
            log::debug!(
                "Hashing {cluster_count} encrypted clusters ({} bytes)",
                cluster_count * u64::from(CLUSTER_SIZE)
            );
            for ix in 0..cluster_count {
                read_zeroed(src, part_offset + ix * 0x8000 + 0x400, &mut buffer);
                md5.consume(&buffer);
            }
        } else if !disc_partition(md5, src, u64::from(part_offset as u32), 2) {
            // Decrypted
            log::debug!("Failed to hash Wii partition");
            return false;
        }
    }
    true
}

/// `rc_hash_wiiware`: a `.wad` package's title metadata and contents (at
/// most 64 MiB each).
fn wiiware(md5: &mut md5::Context, src: &mut dyn Source) -> bool {
    let max = MAX_BUFFER_SIZE as u32;
    let align = |v: u32, to: u32| v.wrapping_add(to - 1) & !(to - 1);

    // Each content is individually aligned to a 0x40-byte boundary.
    let cert_chain_size = align(read_be32(src, 0x08), 0x40);
    let ticket_size = align(read_be32(src, 0x10), 0x40);
    let tmd_size = align(read_be32(src, 0x14), 0x40).min(max);
    let tmd_start_addr = 0x40u32
        .wrapping_add(cert_chain_size)
        .wrapping_add(ticket_size);

    // Hash TMD
    log::debug!("Hashing {tmd_size} byte TMD");
    let mut buffer = vec![0u8; tmd_size as usize];
    read_zeroed(src, u64::from(tmd_start_addr), &mut buffer);
    md5.consume(&buffer);
    drop(buffer);

    // Get count of content sections
    let mut pair = [0u8; 2];
    read_zeroed(src, u64::from(tmd_start_addr) + 0x1de, &mut pair);
    let content_count = u32::from(u16::from_be_bytes(pair));
    log::debug!("Hashing {content_count} content sections");
    let mut content_addr = tmd_start_addr.wrapping_add(tmd_size);
    for ix in 0..content_count {
        // Get content section size
        let at = u64::from(tmd_start_addr) + 0x1e4 + 8 + u64::from(ix) * 0x24;
        let content_size = if read_be32(src, at) == 0 {
            // Padding between content should be ignored. But because the
            // content data is encrypted, the size to hash for each content
            // should be rounded up to the size of an AES block (16 bytes).
            align(read_be32(src, at + 4), 0x10)
        } else {
            // size > 4GB, just assume MAX_BUFFER_SIZE
            max
        };
        let buffer_size = content_size.min(max);

        // Hash content
        if !hash_range(md5, src, u64::from(content_addr), u64::from(buffer_size)) {
            return false;
        }
        content_addr = align(content_addr.wrapping_add(content_size), 0x40);
    }
    true
}

/// `rc_hash_wii`: a disc image or a WiiWare package.
pub(super) fn wii(path: &str) -> Option<String> {
    let mut src = FileSource::open(path)?;
    let mut md5 = md5::Context::new();
    // Check Magic Words
    let ok = if read_be32(&mut src, 0x18) == 0x5D1C_9EA3 {
        wii_disc(&mut md5, &mut src)
    } else if read_be32(&mut src, 0x04) == u32::from_be_bytes(*b"Is\0\0") {
        wiiware(&mut md5, &mut src)
    } else {
        log::debug!("Not a supported Wii file");
        false
    };
    ok.then(|| finalize(md5))
}

// Nintendo 3DS -----------------------------------------------------------------

/// `rc_hash_nintendo_3ds_ncch`: an NCCH partition (its header at
/// `ncch_offset` in `header`): the header, crypto flags cleared, and its
/// ExeFS; `None` when it is encrypted.
fn ncch_3ds(
    md5: &mut md5::Context,
    src: &mut dyn Source,
    header: &mut [u8; 0x200],
    ncch_offset: u64,
) -> bool {
    // Offset and size are in "media units" (1 media unit = 0x200 bytes)
    let exefs_offset = u64::from(le32(header, 0x1A0)) * 0x200;
    let exefs_real_size = u64::from(le32(header, 0x1A4)) * 0x200;
    let exefs_buffer_size = exefs_real_size.min(MAX_BUFFER_SIZE);

    // This region is technically optional, but it should always be present
    // for executable content (i.e. games)
    if exefs_offset == 0 || exefs_real_size == 0 {
        log::debug!("ExeFS was not available");
        return false;
    }

    // NCCH flag 7 is a bitfield of various crypto related flags
    let no_crypto_flag = header[0x188 + 7] & 0x04;
    if no_crypto_flag == 0 {
        // rcheevos asks its client for the console's keys (fixed keys
        // included, which need AES): a frontend has none
        log::warn!(
            "cheevos -> encrypted 3DS programs cannot be hashed (they need the console's keys)"
        );
        return false;
    }

    // Clear out crypto flags to ensure we get the same hash for decrypted
    // and encrypted ROMs
    header[0x114..0x118].fill(0);
    header[0x188 + 3] = 0;
    header[0x188 + 7] &= !(0x20 | 0x04 | 0x01);

    log::debug!("Hashing 512 byte NCCH header");
    md5.consume(&header[..]);

    log::debug!("Hashing {exefs_buffer_size} bytes for ExeFS (at NCCH offset {exefs_offset:X})");
    if ncch_offset + exefs_offset + exefs_buffer_size > src.len() {
        log::debug!("Could not read ExeFS data");
        return false;
    }
    hash_range(md5, src, ncch_offset + exefs_offset, exefs_buffer_size)
}

/// `rc_hash_nintendo_3ds_cia_signature_size`.
fn cia_signature_size(header: &[u8]) -> Option<u64> {
    match be32(header, 0) {
        0x010000 | 0x010003 => Some(0x200 + 0x3C),
        0x010001 | 0x010004 => Some(0x100 + 0x3C),
        0x010002 | 0x010005 => Some(0x3C + 0x40),
        other => {
            log::debug!("Invalid signature type {other:08X}");
            None
        }
    }
}

/// `rc_hash_nintendo_3ds_cia`: the main content's NCCH when it is not
/// encrypted.
fn cia_3ds(md5: &mut md5::Context, src: &mut dyn Source, header: &[u8; 0x200]) -> bool {
    // Yes, this is larger than the header, but we only use the beginning
    // of the header
    const CIA_HEADER_SIZE: u64 = 0x2020;
    // sizes are aligned by 64 bytes
    let align = |v: u64| (v + 63) & !63;

    let cert_size = u64::from(le32(header, 0x08));
    let tik_size = u64::from(le32(header, 0x0C));
    let tmd_size = u64::from(le32(header, 0x10));
    let cert_offset = align(CIA_HEADER_SIZE);
    let tik_offset = align(cert_offset + cert_size);
    let tmd_offset = align(tik_offset + tik_size);
    let mut content_offset = align(tmd_offset + tmd_size);

    // Check if this CIA is encrypted, if it isn't, we can hash it right
    // away
    let mut buf = [0u8; 0x30];
    if src.read_at(tmd_offset, &mut buf[..4]) != 4 {
        log::debug!("Could not read TMD signature type");
        return false;
    }
    let Some(signature_size) = cia_signature_size(&buf) else {
        return false;
    };
    let mut pos = tmd_offset + 4 + signature_size + 0x9E;
    if src.read_at(pos, &mut buf[..2]) != 2 {
        log::debug!("Could not read TMD content count");
        return false;
    }
    let content_count = u16::from_be_bytes([buf[0], buf[1]]);
    pos += 2 + (0x9C4 - 0x9E - 2);
    let mut found = false;
    for _ in 0..content_count {
        if src.read_at(pos, &mut buf) != buf.len() {
            log::debug!("Could not read TMD content chunk");
            return false;
        }
        pos += buf.len() as u64;
        // Content index 0 is the main content (i.e. the 3DS executable)
        if u16::from_be_bytes([buf[4], buf[5]]) == 0 {
            found = true;
            break;
        }
        content_offset += u64::from(be32(&buf, 0xC));
    }
    if !found {
        log::debug!("Could not find main content chunk in TMD");
        return false;
    }

    if buf[7] & 1 != 0 {
        log::warn!(
            "cheevos -> encrypted 3DS programs cannot be hashed (they need the console's keys)"
        );
        return false;
    }
    // Not encrypted, we can hash the NCCH immediately
    let mut ncch = [0u8; 0x200];
    if src.read_at(content_offset, &mut ncch) != ncch.len() {
        log::debug!("Could not read NCCH header");
        return false;
    }
    if &ncch[0x100..0x104] != b"NCCH" {
        log::debug!("NCCH header was not at {content_offset:016X}");
        return false;
    }
    ncch_3ds(md5, src, &mut ncch, content_offset)
}

/// `rc_hash_nintendo_3ds_3dsx`: a homebrew program's code segment.
fn three_dsx(md5: &mut md5::Context, src: &mut dyn Source, header: &[u8; 0x200]) -> bool {
    let header_size = u64::from(u16::from_le_bytes([header[4], header[5]]));
    let reloc_header_size = u64::from(u16::from_le_bytes([header[6], header[7]]));
    let code_size = u64::from(le32(header, 0x10)).min(MAX_BUFFER_SIZE);
    // 3 relocation headers are in-between the 3DSX header and code segment
    let code_offset = header_size + reloc_header_size * 3;
    log::debug!("Hashing {code_size} bytes for 3DSX (at {code_offset:08X})");
    if code_offset + code_size > src.len() {
        log::debug!("Could not read 3DSX code segment");
        return false;
    }
    hash_range(md5, src, code_offset, code_size)
}

/// `rc_hash_nintendo_3ds`: an NCSD image (its header and first
/// partition), an NCCH partition, a CIA package, a 3DSX program or an
/// ELF file (whole).
pub(super) fn nintendo_3ds(path: &str) -> Option<String> {
    let mut src = FileSource::open(path)?;
    // NCCH and NCSD headers are both 0x200 bytes
    let mut header = [0u8; 0x200];
    // If we don't have a full header, this is probably not a 3DS ROM
    if src.read_at(0, &mut header) != header.len() {
        log::debug!("Could not read 3DS ROM header");
        return None;
    }

    let mut md5 = md5::Context::new();
    let mut ncch_offset = 0;
    if &header[0x100..0x104] == b"NCSD" {
        // A NCSD container contains 1-8 NCCH partitions. The first
        // partition (index 0) is reserved for executable content. Offset
        // is in "media units" (1 media unit = 0x200 bytes)
        ncch_offset = u64::from(le32(&header, 0x120)) * 0x200;
        // We include the NCSD header in the hash, as that will ensure
        // different versions of a game result in a different hash
        log::debug!("Hashing 512 byte NCSD header");
        md5.consume(header);
        if src.read_at(ncch_offset, &mut header) != header.len() {
            log::debug!("Could not read 3DS NCCH header");
            return None;
        }
        if &header[0x100..0x104] != b"NCCH" {
            log::debug!("3DS NCCH header was not at {ncch_offset:016X}");
            return None;
        }
    }

    if &header[0x100..0x104] == b"NCCH" {
        return ncch_3ds(&mut md5, &mut src, &mut header, ncch_offset).then(|| finalize(md5));
    }
    // Try to identify this as a CIA
    if header[..4] == [0x20, 0x20, 0, 0] {
        log::debug!("Detected CIA, attempting to find executable NCCH");
        return cia_3ds(&mut md5, &mut src, &header).then(|| finalize(md5));
    }
    // This might be a homebrew game, try to detect that
    if &header[..4] == b"3DSX" {
        return three_dsx(&mut md5, &mut src, &header).then(|| finalize(md5));
    }
    // Raw ELF marker (AXF/ELF files): hash entire file
    if &header[..4] == b"\x7fELF" {
        let size = src.len().min(MAX_BUFFER_SIZE);
        return Some(md5_range(&mut src, 0, size, |_| {}));
    }
    log::debug!("Not a 3DS ROM");
    None
}
