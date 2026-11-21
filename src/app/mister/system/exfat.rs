//! A new MBR partition table with one exFAT partition, written natively
//! (Batocera's NEW DRIVE DETECTED > FORMAT & MERGE on MiSTer).
//!
//! MiSTer's Linux image has no `mkfs.exfat`, `sfdisk` or `fdisk` (and
//! MiSTerStation runs no shell script for the system): the partition
//! table and the file system are written here, following the exFAT
//! specification (Microsoft, 2019) and the layout `mkfs.exfat`
//! (exfatprogs) gives:
//!
//! * the MBR: one partition of type `0x07` from 1 MiB to the end of the
//!   disk (at most 2^32 sectors, MBR's limit), the old GPT headers (the
//!   first MiB and the last 33 sectors) cleared;
//! * the volume: the main and backup boot regions (boot sector, 8
//!   extended boot sectors, OEM and reserved sectors, the checksum
//!   sector), one FAT, then the cluster heap holding the allocation
//!   bitmap, the up-case table, the root directory, `games` and one empty
//!   folder per system (`games/<folder>`), each chained in the FAT;
//! * clusters of 4 KiB below 256 MiB, 32 KiB below 32 GiB, 128 KiB above
//!   (`mkfs.exfat`'s), the FAT and the heap aligned on 1 MiB (on the
//!   cluster below 64 MiB);
//! * the up-case table maps each BMP character to its single-character
//!   upper case (Rust's Unicode tables), compressed with identity runs;
//!   its checksum and the names' hashes use it.
//!
//! The kernel reads it (`exfat`), and so do Main_MiSTer and the cores
//! (through Linux). Only an image file or a block device opened by the
//! caller is written: the checks that the device may be erased are the
//! caller's ([`super::game_drive`]).

use std::fs::File;
use std::io;
use std::os::unix::fs::FileExt;

/// The partition's start: 1 MiB.
const PARTITION_START_BYTES: u64 = 1 << 20;
/// MBR's largest partition, in sectors.
const MBR_MAX_SECTORS: u64 = u32::MAX as u64;
/// The partition type of exFAT (and NTFS) in an MBR.
const PARTITION_TYPE_EXFAT: u8 = 0x07;
/// Bytes zeroed at a time.
const CHUNK: usize = 1 << 20;

/// The layout of an exFAT volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Geometry {
    pub sector_size: u32,
    /// The volume's length, in sectors.
    pub volume_sectors: u64,
    pub sectors_per_cluster: u32,
    /// In sectors from the volume's start.
    pub fat_offset: u32,
    pub fat_length: u32,
    pub heap_offset: u32,
    pub cluster_count: u32,
}

fn align_up(v: u64, a: u64) -> u64 {
    v.div_ceil(a) * a
}

impl Geometry {
    /// The layout of a volume of `volume_bytes` on sectors of
    /// `sector_size` bytes (512 to 4096); `None` when it is too small (1
    /// MiB) or too large.
    pub fn new(volume_bytes: u64, sector_size: u32) -> Option<Self> {
        if !sector_size.is_power_of_two() || !(512..=4096).contains(&sector_size) {
            return None;
        }
        let ss = u64::from(sector_size);
        let volume_sectors = volume_bytes / ss;
        if volume_bytes < 1 << 20 {
            return None;
        }
        let cluster_bytes: u64 = if volume_bytes < 256 << 20 {
            4 << 10
        } else if volume_bytes < 32 << 30 {
            32 << 10
        } else {
            128 << 10
        };
        let spc = (cluster_bytes / ss).max(1);
        let align = if volume_bytes < 64 << 20 {
            spc
        } else {
            spc.max((1 << 20) / ss)
        };
        let fat_offset = align_up(24, align);
        let estimate = volume_sectors / spc;
        let fat_length = ((estimate + 2) * 4).div_ceil(ss);
        let heap_offset = align_up(fat_offset + fat_length, align);
        let cluster_count = volume_sectors.checked_sub(heap_offset)? / spc;
        if !(16..=0xFFFF_FFF5).contains(&cluster_count) || heap_offset > u64::from(u32::MAX) {
            return None;
        }
        Some(Self {
            sector_size,
            volume_sectors,
            sectors_per_cluster: spc as u32,
            fat_offset: fat_offset as u32,
            fat_length: fat_length as u32,
            heap_offset: heap_offset as u32,
            cluster_count: cluster_count as u32,
        })
    }

    pub fn cluster_bytes(&self) -> u64 {
        u64::from(self.sectors_per_cluster) * u64::from(self.sector_size)
    }

    /// The byte offset of cluster `n` (from 2) in the volume.
    pub fn cluster_offset(&self, n: u32) -> u64 {
        (u64::from(self.heap_offset) + u64::from(n - 2) * u64::from(self.sectors_per_cluster))
            * u64::from(self.sector_size)
    }

    /// Clusters needed for `bytes` (at least one).
    fn clusters_for(&self, bytes: u64) -> u32 {
        bytes.div_ceil(self.cluster_bytes()).max(1) as u32
    }
}

/// `((sum & 1) ? 0x80000000 : 0) + (sum >> 1) + byte`, the exFAT
/// specification's 32-bit checksum step.
fn sum32(sum: u32, byte: u8) -> u32 {
    sum.rotate_right(1).wrapping_add(u32::from(byte))
}

/// The 16-bit step (entry sets, name hashes).
fn sum16(sum: u16, byte: u8) -> u16 {
    sum.rotate_right(1).wrapping_add(u16::from(byte))
}

/// The upper case of each BMP character, as the up-case table gives it.
pub fn upcase(c: u16) -> u16 {
    if (0xD800..=0xDFFF).contains(&c) {
        return c;
    }
    let Some(ch) = char::from_u32(u32::from(c)) else {
        return c;
    };
    let mut up = ch.to_uppercase();
    match (up.next(), up.next()) {
        (Some(u), None) if (u as u32) <= 0xFFFF => u as u16,
        _ => c,
    }
}

/// The compressed up-case table: the mappings, with runs of identity
/// mappings written `0xFFFF, length`; it covers the whole BMP.
pub fn upcase_table() -> Vec<u8> {
    let mut out: Vec<u16> = Vec::new();
    let mut i: u32 = 0;
    while i <= 0xFFFF {
        let c = i as u16;
        if upcase(c) == c {
            let mut run = 1u32;
            while i + run <= 0xFFFF && run < 0xFFFF && upcase((i + run) as u16) == (i + run) as u16
            {
                run += 1;
            }
            if run > 2 {
                out.push(0xFFFF);
                out.push(run as u16);
            } else {
                out.extend((i..i + run).map(|x| x as u16));
            }
            i += run;
        } else {
            out.push(upcase(c));
            i += 1;
        }
    }
    out.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// The checksum of the up-case table (its directory entry's).
fn table_checksum(table: &[u8]) -> u32 {
    table.iter().fold(0, |s, &b| sum32(s, b))
}

/// A DOS date and time (exFAT timestamps, UTC).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timestamp(pub u32);

impl Timestamp {
    /// Now, in UTC.
    pub fn now() -> Self {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        Self::from_unix(secs)
    }

    /// The timestamp of `secs` seconds after 1970 (UTC), from 1980.
    pub fn from_unix(secs: u64) -> Self {
        let days = (secs / 86_400) as i64;
        let rem = secs % 86_400;
        // civil date from days (Howard Hinnant's algorithm)
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = doy - (153 * mp + 2) / 5 + 1;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = yoe + era * 400 + i64::from(month <= 2);
        let year = (year - 1980).clamp(0, 127) as u32;
        let (h, m, s) = (rem / 3600, (rem / 60) % 60, rem % 60);
        Self(
            (year << 25)
                | ((month as u32) << 21)
                | ((day as u32) << 16)
                | ((h as u32) << 11)
                | ((m as u32) << 5)
                | (s as u32 / 2),
        )
    }
}

/// Why a name cannot be a file name on exFAT.
fn valid_name(name: &str) -> bool {
    let units = name.encode_utf16().count();
    (1..=255).contains(&units)
        && name != "."
        && name != ".."
        && !name
            .chars()
            .any(|c| (c as u32) < 0x20 || "\"*/:<>?\\|".contains(c))
}

/// The directory entries (32 bytes each) of a folder named `name` whose
/// data is `length` bytes from `first_cluster`.
fn folder_entries(name: &str, first_cluster: u32, length: u64, time: Timestamp) -> Vec<u8> {
    let units: Vec<u16> = name.encode_utf16().collect();
    let name_entries = units.len().div_ceil(15);
    let secondary = 1 + name_entries;
    let mut e = vec![0u8; 32 * (1 + secondary)];
    // file
    e[0] = 0x85;
    e[1] = secondary as u8;
    e[4..6].copy_from_slice(&0x10u16.to_le_bytes()); // directory
    for at in [8, 12, 16] {
        e[at..at + 4].copy_from_slice(&time.0.to_le_bytes());
    }
    e[22] = 0x80; // UTC
    e[23] = 0x80;
    e[24] = 0x80;
    // stream extension
    let s = &mut e[32..64];
    s[0] = 0xC0;
    s[1] = 0x01; // allocation possible, FAT chain
    s[3] = units.len() as u8;
    let hash = units
        .iter()
        .flat_map(|&u| upcase(u).to_le_bytes())
        .fold(0u16, sum16);
    s[4..6].copy_from_slice(&hash.to_le_bytes());
    s[8..16].copy_from_slice(&length.to_le_bytes());
    s[20..24].copy_from_slice(&first_cluster.to_le_bytes());
    s[24..32].copy_from_slice(&length.to_le_bytes());
    // file names
    for (k, chunk) in units.chunks(15).enumerate() {
        let n = &mut e[64 + 32 * k..96 + 32 * k];
        n[0] = 0xC1;
        for (j, u) in chunk.iter().enumerate() {
            n[2 + 2 * j..4 + 2 * j].copy_from_slice(&u.to_le_bytes());
        }
    }
    let checksum = e
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != 2 && *i != 3)
        .fold(0u16, |c, (_, &b)| sum16(c, b));
    e[2..4].copy_from_slice(&checksum.to_le_bytes());
    e
}

/// A run of clusters, chained in the FAT.
#[derive(Debug, Clone, Copy)]
struct Chain {
    first: u32,
    count: u32,
}

/// Writes `data` at `offset` of `dev`, then zeros up to `len` bytes.
fn write_padded(dev: &File, offset: u64, data: &[u8], len: u64) -> io::Result<()> {
    dev.write_all_at(data, offset)?;
    zero(
        dev,
        offset + data.len() as u64,
        len.saturating_sub(data.len() as u64),
    )
}

/// Writes `len` zero bytes at `offset` of `dev`.
fn zero(dev: &File, mut offset: u64, mut len: u64) -> io::Result<()> {
    let buf = vec![0u8; CHUNK.min(len as usize)];
    while len > 0 {
        let n = (len as usize).min(buf.len());
        dev.write_all_at(&buf[..n], offset)?;
        offset += n as u64;
        len -= n as u64;
    }
    Ok(())
}

/// What [`format_volume`] made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Formatted {
    pub geometry: Geometry,
    /// The volume serial number, as `blkid` shows it (`XXXX-XXXX`).
    pub uuid: String,
    /// The folders made in `games/` (the valid names, once each).
    pub folders: Vec<String>,
}

/// Writes an exFAT volume of `geometry` at byte `offset` of `dev` (its
/// partition starting at sector `partition_offset` of the disk), with
/// `games/<folder>` for each of `folders` (invalid names and repeats,
/// without case, skipped). `progress` gets the percentage written.
#[allow(clippy::too_many_arguments)]
pub fn format_volume(
    dev: &File,
    offset: u64,
    partition_offset: u64,
    geometry: Geometry,
    serial: u32,
    folders: &[String],
    time: Timestamp,
    progress: &mut dyn FnMut(u8),
) -> io::Result<Formatted> {
    let g = geometry;
    let ss = u64::from(g.sector_size);
    let cluster = g.cluster_bytes();

    let mut names: Vec<String> = Vec::new();
    for f in folders {
        if valid_name(f) && !names.iter().any(|n| n.eq_ignore_ascii_case(f)) {
            names.push(f.clone());
        }
    }

    // the cluster heap's content
    let bitmap_bytes = u64::from(g.cluster_count).div_ceil(8);
    let table = upcase_table();
    let mut games_dir: Vec<u8> = Vec::new();
    let mut next = 2u32;
    let mut alloc = |count: u32| {
        let c = Chain { first: next, count };
        next += count;
        c
    };
    let bitmap = alloc(g.clusters_for(bitmap_bytes));
    let upcase_chain = alloc(g.clusters_for(table.len() as u64));
    let root = alloc(1);
    let games_len_entries: u64 = names
        .iter()
        .map(|n| 32 * (2 + n.encode_utf16().count().div_ceil(15)) as u64)
        .sum();
    let games = alloc(g.clusters_for(games_len_entries));
    let subdirs: Vec<Chain> = names.iter().map(|_| alloc(1)).collect();
    if next - 2 > g.cluster_count {
        return Err(io::Error::other("the drive is too small"));
    }
    for (name, chain) in names.iter().zip(&subdirs) {
        games_dir.extend(folder_entries(name, chain.first, cluster, time));
    }
    let used = next - 2;

    // the boot region
    let mut boot = vec![0u8; 12 * ss as usize];
    {
        let b = &mut boot[..ss as usize];
        b[0..3].copy_from_slice(&[0xEB, 0x76, 0x90]);
        b[3..11].copy_from_slice(b"EXFAT   ");
        b[64..72].copy_from_slice(&partition_offset.to_le_bytes());
        b[72..80].copy_from_slice(&g.volume_sectors.to_le_bytes());
        b[80..84].copy_from_slice(&g.fat_offset.to_le_bytes());
        b[84..88].copy_from_slice(&g.fat_length.to_le_bytes());
        b[88..92].copy_from_slice(&g.heap_offset.to_le_bytes());
        b[92..96].copy_from_slice(&g.cluster_count.to_le_bytes());
        b[96..100].copy_from_slice(&root.first.to_le_bytes());
        b[100..104].copy_from_slice(&serial.to_le_bytes());
        b[104..106].copy_from_slice(&0x0100u16.to_le_bytes());
        b[108] = g.sector_size.trailing_zeros() as u8;
        b[109] = g.sectors_per_cluster.trailing_zeros() as u8;
        b[110] = 1; // one FAT
        b[111] = 0x80;
        b[112] = (u64::from(used) * 100 / u64::from(g.cluster_count)) as u8;
        b[510] = 0x55;
        b[511] = 0xAA;
    }
    for k in 1..=8 {
        let end = (k + 1) * ss as usize;
        boot[end - 2] = 0x55;
        boot[end - 1] = 0xAA;
    }
    let checksum = boot[..11 * ss as usize]
        .iter()
        .enumerate()
        .filter(|(i, _)| !matches!(i, 106 | 107 | 112))
        .fold(0u32, |c, (_, &b)| sum32(c, b));
    for chunk in boot[11 * ss as usize..].chunks_mut(4) {
        chunk.copy_from_slice(&checksum.to_le_bytes());
    }

    progress(0);
    // the boot regions, then zeros up to the FAT
    dev.write_all_at(&boot, offset)?;
    dev.write_all_at(&boot, offset + 12 * ss)?;
    zero(dev, offset + 24 * ss, (u64::from(g.fat_offset) - 24) * ss)?;
    progress(5);

    // the FAT
    let fat_bytes = u64::from(g.fat_length) * ss;
    let mut fat_head = Vec::with_capacity(4 * (next as usize));
    fat_head.extend(0xFFFF_FFF8u32.to_le_bytes());
    fat_head.extend(0xFFFF_FFFFu32.to_le_bytes());
    let mut chains = vec![bitmap, upcase_chain, root, games];
    chains.extend(&subdirs);
    for c in &chains {
        for k in 0..c.count {
            let v = if k + 1 == c.count {
                0xFFFF_FFFF
            } else {
                c.first + k + 1
            };
            fat_head.extend(v.to_le_bytes());
        }
    }
    let fat_at = offset + u64::from(g.fat_offset) * ss;
    let fat_zone = (u64::from(g.heap_offset) - u64::from(g.fat_offset)) * ss;
    dev.write_all_at(&fat_head, fat_at)?;
    let mut done = fat_head.len() as u64;
    while done < fat_zone {
        let n = (fat_zone - done).min(CHUNK as u64 * 8);
        zero(dev, fat_at + done, n)?;
        done += n;
        progress((5 + done * 80 / fat_zone.max(1)) as u8);
    }
    debug_assert!(fat_head.len() as u64 <= fat_bytes);

    // the allocation bitmap
    let mut bits = vec![0u8; bitmap_bytes as usize];
    for c in 0..used {
        bits[(c / 8) as usize] |= 1 << (c % 8);
    }
    write_padded(
        dev,
        offset + g.cluster_offset(bitmap.first),
        &bits,
        u64::from(bitmap.count) * cluster,
    )?;
    // the up-case table
    write_padded(
        dev,
        offset + g.cluster_offset(upcase_chain.first),
        &table,
        u64::from(upcase_chain.count) * cluster,
    )?;
    // the root: label (none), bitmap, up-case table, games
    let mut root_dir = vec![0u8; 32 * 3];
    root_dir[0] = 0x83;
    root_dir[32] = 0x81;
    root_dir[32 + 20..32 + 24].copy_from_slice(&bitmap.first.to_le_bytes());
    root_dir[32 + 24..32 + 32].copy_from_slice(&bitmap_bytes.to_le_bytes());
    root_dir[64] = 0x82;
    root_dir[64 + 4..64 + 8].copy_from_slice(&table_checksum(&table).to_le_bytes());
    root_dir[64 + 20..64 + 24].copy_from_slice(&upcase_chain.first.to_le_bytes());
    root_dir[64 + 24..64 + 32].copy_from_slice(&(table.len() as u64).to_le_bytes());
    root_dir.extend(folder_entries(
        "games",
        games.first,
        u64::from(games.count) * cluster,
        time,
    ));
    write_padded(
        dev,
        offset + g.cluster_offset(root.first),
        &root_dir,
        cluster,
    )?;
    write_padded(
        dev,
        offset + g.cluster_offset(games.first),
        &games_dir,
        u64::from(games.count) * cluster,
    )?;
    for c in &subdirs {
        zero(dev, offset + g.cluster_offset(c.first), cluster)?;
    }
    progress(100);

    Ok(Formatted {
        geometry: g,
        uuid: format!("{:04X}-{:04X}", serial >> 16, serial & 0xFFFF),
        folders: names,
    })
}

/// The MBR of a disk of `disk_sectors` with one exFAT partition from 1
/// MiB: the sector and the partition's start and length (sectors).
pub fn mbr(disk_sectors: u64, sector_size: u32, signature: u32) -> (Vec<u8>, u64, u64) {
    let start = PARTITION_START_BYTES / u64::from(sector_size);
    let length = disk_sectors.saturating_sub(start).min(MBR_MAX_SECTORS);
    let mut m = vec![0u8; sector_size as usize];
    m[440..444].copy_from_slice(&signature.to_le_bytes());
    let p = &mut m[446..462];
    p[0] = 0x00;
    // CHS fields beyond CHS's range (LBA is used)
    p[1..4].copy_from_slice(&[0xFE, 0xFF, 0xFF]);
    p[4] = PARTITION_TYPE_EXFAT;
    p[5..8].copy_from_slice(&[0xFE, 0xFF, 0xFF]);
    p[8..12].copy_from_slice(&(start as u32).to_le_bytes());
    p[12..16].copy_from_slice(&(length as u32).to_le_bytes());
    m[510] = 0x55;
    m[511] = 0xAA;
    (m, start, length)
}

/// Erases the disk `dev` of `disk_bytes` (sectors of `sector_size`) and
/// writes an MBR with one exFAT partition holding `games/<folder>` for
/// each of `folders`.
pub fn format_disk(
    dev: &File,
    disk_bytes: u64,
    sector_size: u32,
    folders: &[String],
    progress: &mut dyn FnMut(u8),
) -> io::Result<Formatted> {
    let ss = u64::from(sector_size);
    let disk_sectors = disk_bytes / ss;
    let (sector, start, length) = mbr(disk_sectors, sector_size, rand::random());
    let geometry = Geometry::new(length * ss, sector_size)
        .ok_or_else(|| io::Error::other("unsupported drive size"))?;
    // the old GPT (primary and backup) and boot code
    if disk_sectors > 33 {
        zero(dev, (disk_sectors - 33) * ss, 33 * ss)?;
    }
    write_padded(dev, 0, &sector, start * ss)?;
    let formatted = format_volume(
        dev,
        start * ss,
        start,
        geometry,
        rand::random::<u32>().max(1),
        folders,
        Timestamp::now(),
        progress,
    )?;
    dev.sync_all()?;
    Ok(formatted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::process::Command;

    fn u16_at(b: &[u8], at: usize) -> u16 {
        u16::from_le_bytes([b[at], b[at + 1]])
    }

    fn u32_at(b: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
    }

    fn u64_at(b: &[u8], at: usize) -> u64 {
        u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
    }

    #[test]
    fn geometry_like_mkfs_exfat() {
        let g = Geometry::new(64 << 20, 512).unwrap();
        assert_eq!(g.sectors_per_cluster, 8);
        assert_eq!(g.fat_offset, 2048);
        assert_eq!(g.heap_offset % 2048, 0);
        let g = Geometry::new(8 << 30, 512).unwrap();
        assert_eq!(g.cluster_bytes(), 32 << 10);
        let g = Geometry::new(1 << 40, 512).unwrap();
        assert_eq!(g.cluster_bytes(), 128 << 10);
        assert!(u64::from(g.fat_length) * 512 >= (u64::from(g.cluster_count) + 2) * 4);
        assert!(
            u64::from(g.heap_offset)
                + u64::from(g.cluster_count) * u64::from(g.sectors_per_cluster)
                <= g.volume_sectors
        );
        let g = Geometry::new(2 << 20, 512).unwrap();
        assert_eq!(g.fat_offset, 24);
        assert_eq!(Geometry::new(512 << 10, 512), None);
        assert_eq!(Geometry::new(64 << 20, 1000), None);
        let g = Geometry::new(300 << 20, 4096).unwrap();
        assert_eq!(g.sectors_per_cluster, 8);
    }

    #[test]
    fn upcase_table_covers_the_bmp() {
        let t = upcase_table();
        // decompress as the kernel does
        let mut index: u32 = 0;
        let mut skip = false;
        let mut map = vec![0u16; 0x10000];
        for v in t.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])) {
            assert!(index <= 0xFFFF);
            if skip {
                index += u32::from(v);
                skip = false;
            } else if u32::from(v) == index {
                index += 1;
            } else if v == 0xFFFF {
                skip = true;
            } else {
                map[index as usize] = v;
                index += 1;
            }
        }
        assert_eq!(index, 0x10000);
        assert_eq!(map[usize::from(b'a')], u16::from(b'A'));
        assert_eq!(map[0xE9], 0xC9); // é
        assert_eq!(map[usize::from(b'A')], 0);
        assert!(t.len() < 8192, "{}", t.len());
    }

    #[test]
    fn dos_timestamps() {
        // 2026-11-10 12:34:56 UTC
        let t = Timestamp::from_unix(1_794_314_096);
        assert_eq!(t.0 >> 25, 46);
        assert_eq!((t.0 >> 21) & 0xF, 11);
        assert_eq!((t.0 >> 16) & 0x1F, 10);
        assert_eq!((t.0 >> 11) & 0x1F, 12);
        assert_eq!((t.0 >> 5) & 0x3F, 34);
        assert_eq!(t.0 & 0x1F, 28);
        assert_eq!(Timestamp::from_unix(0).0 >> 25, 0);
    }

    #[test]
    fn names() {
        assert!(valid_name("NES"));
        assert!(valid_name("Atari7800"));
        assert!(!valid_name(""));
        assert!(!valid_name("a/b"));
        assert!(!valid_name("a:b"));
        assert!(!valid_name(".."));
    }

    /// Reads a cluster chain of the FAT.
    fn chain(img: &[u8], vol: usize, g: &Geometry, first: u32) -> Vec<u32> {
        let fat = vol + g.fat_offset as usize * g.sector_size as usize;
        let mut out = vec![first];
        let mut c = first;
        loop {
            let next = u32_at(img, fat + 4 * c as usize);
            if next == 0xFFFF_FFFF {
                return out;
            }
            assert!(next >= 2 && next < g.cluster_count + 2, "bad chain");
            out.push(next);
            c = next;
        }
    }

    /// The folders named in a directory's data.
    fn dir_names(data: &[u8]) -> Vec<(String, u32)> {
        let mut out = Vec::new();
        let mut i = 0;
        while i + 32 <= data.len() && data[i] != 0 {
            if data[i] != 0x85 {
                i += 32;
                continue;
            }
            let secondary = usize::from(data[i + 1]);
            let set = &data[i..i + 32 * (1 + secondary)];
            let sum = set
                .iter()
                .enumerate()
                .filter(|(k, _)| *k != 2 && *k != 3)
                .fold(0u16, |c, (_, &b)| sum16(c, b));
            assert_eq!(sum, u16_at(set, 2), "entry set checksum");
            assert_eq!(set[32], 0xC0);
            let len = usize::from(set[35]);
            let units: Vec<u16> = (0..len)
                .map(|k| u16_at(set, 64 + 32 * (k / 15) + 2 + 2 * (k % 15)))
                .collect();
            let hash = units
                .iter()
                .flat_map(|&u| upcase(u).to_le_bytes())
                .fold(0u16, sum16);
            assert_eq!(hash, u16_at(set, 36), "name hash");
            assert_eq!(u16_at(set, 4), 0x10);
            out.push((String::from_utf16(&units).unwrap(), u32_at(set, 52)));
            i += set.len();
        }
        out
    }

    fn folders() -> Vec<String> {
        [
            "NES",
            "SNES",
            "nes",
            "A Very Long Folder Name For Two Entries",
            "bad:name",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    }

    /// Formats a disk image and checks it by reading it back, then with
    /// exfatprogs' `fsck.exfat` and `dump.exfat` when installed.
    fn check_image(disk_bytes: u64, sector_size: u32) {
        let t = tempfile::tempdir().unwrap();
        let path = t.path().join("disk.img");
        let dev = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&path)
            .unwrap();
        dev.set_len(disk_bytes).unwrap();
        // an old GPT signature to clear
        dev.write_all_at(b"EFI PART", u64::from(sector_size))
            .unwrap();
        let mut last = 0;
        let f = format_disk(&dev, disk_bytes, sector_size, &folders(), &mut |p| {
            assert!(p >= last);
            last = p;
        })
        .unwrap();
        assert_eq!(last, 100);
        assert_eq!(
            f.folders,
            ["NES", "SNES", "A Very Long Folder Name For Two Entries"]
        );
        drop(dev);
        let img = std::fs::read(&path).unwrap();
        let ss = sector_size as usize;

        // the MBR
        assert_eq!(&img[510..512], &[0x55, 0xAA]);
        assert_eq!(img[446 + 4], 0x07);
        let start = u32_at(&img, 446 + 8) as usize;
        let length = u32_at(&img, 446 + 12) as u64;
        assert_eq!(start * ss, 1 << 20);
        assert_eq!(length, disk_bytes / sector_size as u64 - start as u64);
        assert!(img[ss..ss + 8].iter().all(|&b| b == 0), "GPT cleared");

        // the boot regions
        let vol = start * ss;
        let b = &img[vol..vol + 12 * ss];
        assert_eq!(&b[3..11], b"EXFAT   ");
        assert_eq!(b, &img[vol + 12 * ss..vol + 24 * ss], "backup boot region");
        let sum = b[..11 * ss]
            .iter()
            .enumerate()
            .filter(|(i, _)| !matches!(i, 106 | 107 | 112))
            .fold(0u32, |c, (_, &x)| sum32(c, x));
        assert!(b[11 * ss..].chunks(4).all(|c| u32_at(c, 0) == sum));
        let g = f.geometry;
        assert_eq!(u64_at(b, 72), g.volume_sectors);
        assert_eq!(u64_at(b, 64), start as u64);
        assert_eq!(
            crate::app::mister::fs_probe::identify(&img[vol..vol + 4096])
                .unwrap()
                .uuid,
            f.uuid
        );

        // the root directory and what it points to
        let root = g.cluster_offset(u32_at(b, 96)) as usize + vol;
        let r = &img[root..root + 32 * 6];
        assert_eq!(r[0], 0x83);
        assert_eq!(r[32], 0x81);
        assert_eq!(r[64], 0x82);
        let table_at = vol + g.cluster_offset(u32_at(r, 64 + 20)) as usize;
        let table_len = u64_at(r, 64 + 24) as usize;
        assert_eq!(
            table_checksum(&img[table_at..table_at + table_len]),
            u32_at(r, 64 + 4)
        );
        let bitmap_at = vol + g.cluster_offset(u32_at(r, 32 + 20)) as usize;
        let root_names = dir_names(&img[root..root + g.cluster_bytes() as usize]);
        assert_eq!(root_names.len(), 1);
        assert_eq!(root_names[0].0, "games");
        let games_chain = chain(&img, vol, &g, root_names[0].1);
        let games_at = vol + g.cluster_offset(games_chain[0]) as usize;
        let sub = dir_names(&img[games_at..games_at + g.cluster_bytes() as usize]);
        assert_eq!(
            sub.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(),
            f.folders
        );
        // every used cluster is in the bitmap
        for (_, first) in &sub {
            let c = first - 2;
            assert!(img[bitmap_at + (c / 8) as usize] & (1 << (c % 8)) != 0);
            assert_eq!(chain(&img, vol, &g, *first), [*first]);
        }

        // exfatprogs, when installed (Debian: exfatprogs)
        let part = t.path().join("part.img");
        std::fs::write(&part, &img[vol..vol + (length as usize) * ss]).unwrap();
        check_with_exfatprogs(&part, &f.uuid, g.volume_sectors);
    }

    /// exfatprogs' own checks of the volume `part`, each when its tool is
    /// installed (Debian: exfatprogs).
    fn check_with_exfatprogs(part: &Path, uuid: &str, volume_sectors: impl std::fmt::Display) {
        let installed = crate::test_support::on_path;
        if installed("fsck.exfat")
            && let Ok(out) = Command::new("fsck.exfat").arg("-n").arg(part).output()
        {
            let text = String::from_utf8_lossy(&out.stdout).into_owned()
                + &String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "fsck.exfat:\n{text}");
        }
        if installed("dump.exfat")
            && let Ok(out) = Command::new("dump.exfat").arg(part).output()
        {
            let text = String::from_utf8_lossy(&out.stdout).into_owned();
            assert!(out.status.success(), "dump.exfat:\n{text}");
            // (printed without leading zeros)
            let serial = u32::from_str_radix(&uuid.replace('-', ""), 16).unwrap();
            assert!(
                text.to_lowercase().contains(&format!("{serial:x}")),
                "{text}"
            );
            assert!(text.contains(&format!("{volume_sectors}")), "{text}");
        }
    }

    #[test]
    fn formats_a_small_disk_image() {
        check_image(64 << 20, 512);
    }

    #[test]
    fn formats_a_larger_disk_image_with_32k_clusters() {
        check_image(300 << 20, 512);
    }

    #[test]
    fn formats_a_4k_sector_disk_image() {
        check_image(80 << 20, 4096);
    }

    #[test]
    fn too_small() {
        let t = tempfile::tempfile().unwrap();
        t.set_len(1 << 20).unwrap();
        assert!(format_disk(&t, 1 << 20, 512, &[], &mut |_| {}).is_err());
    }
}
