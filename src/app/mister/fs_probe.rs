//! `mister::fs_probe`: not an ES file (platform layer).
//!
//! Which file system a volume holds and its identifier, read from its
//! first 4 KiB the way `blkid` reads them: the identifier names a game
//! drive in the merge / ignore choices (Batocera keys them on the device's
//! id), and the type tells a drive MiSTer can mount (`usbmount`: vfat,
//! exfat, ext4, ntfs) from one to format.
//!
//! The identifiers are spelled as `blkid` prints `UUID=`: `XXXX-XXXX`
//! (upper case) for FAT and exFAT's volume serial number, 16 upper-case
//! digits for NTFS's, the usual dashed lower-case form for ext2/3/4.
//!
//! Cost: one `open` and one 4 KiB read per volume probed.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

/// The bytes [`identify`] looks at.
pub const PROBE_SIZE: usize = 4096;

/// A file system MiSTer's `usbmount` mounts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FsType {
    Vfat,
    Exfat,
    /// ext2, ext3 or ext4.
    Ext,
    Ntfs,
}

impl FsType {
    /// The kernel's (and `blkid`'s) name.
    pub fn name(self) -> &'static str {
        match self {
            FsType::Vfat => "vfat",
            FsType::Exfat => "exfat",
            FsType::Ext => "ext4",
            FsType::Ntfs => "ntfs",
        }
    }
}

/// What a volume holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FsInfo {
    pub fs: FsType,
    /// `blkid`'s `UUID`; empty when the volume has none (a zero serial).
    pub uuid: String,
}

fn u16_le(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn u32_le(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// `XXXX-XXXX` of a FAT or exFAT serial number, empty for 0.
fn dos_serial(serial: u32) -> String {
    if serial == 0 {
        return String::new();
    }
    format!("{:04X}-{:04X}", serial >> 16, serial & 0xFFFF)
}

/// The file system of a volume whose first bytes are `buf` (at least the
/// first 512 bytes; ext needs the first 2 KiB), or `None`.
pub fn identify(buf: &[u8]) -> Option<FsInfo> {
    if buf.len() >= 512 {
        if &buf[3..11] == b"EXFAT   " {
            return Some(FsInfo {
                fs: FsType::Exfat,
                uuid: dos_serial(u32_le(buf, 100)),
            });
        }
        if &buf[3..11] == b"NTFS    " {
            let serial = u64::from_le_bytes(buf[0x48..0x50].try_into().ok()?);
            return Some(FsInfo {
                fs: FsType::Ntfs,
                uuid: if serial == 0 {
                    String::new()
                } else {
                    format!("{serial:016X}")
                },
            });
        }
        let signed = buf[510] == 0x55 && buf[511] == 0xAA;
        if signed && &buf[0x52..0x5A] == b"FAT32   " {
            return Some(FsInfo {
                fs: FsType::Vfat,
                uuid: dos_serial(u32_le(buf, 0x43)),
            });
        }
        if signed && (&buf[0x36..0x3E] == b"FAT16   " || &buf[0x36..0x3E] == b"FAT12   ") {
            return Some(FsInfo {
                fs: FsType::Vfat,
                uuid: dos_serial(u32_le(buf, 0x27)),
            });
        }
    }
    // ext2/3/4: the superblock at 1024, its magic at 0x38
    if buf.len() >= 2048 && u16_le(buf, 1024 + 0x38) == 0xEF53 {
        let u = &buf[1024 + 0x68..1024 + 0x78];
        let uuid = if u.iter().all(|&b| b == 0) {
            String::new()
        } else {
            let hex: String = u.iter().map(|b| format!("{b:02x}")).collect();
            format!(
                "{}-{}-{}-{}-{}",
                &hex[0..8],
                &hex[8..12],
                &hex[12..16],
                &hex[16..20],
                &hex[20..32]
            )
        };
        return Some(FsInfo {
            fs: FsType::Ext,
            uuid,
        });
    }
    None
}

/// Reads up to [`PROBE_SIZE`] bytes of `file` from where it is.
pub fn read_probe(file: &mut File) -> io::Result<Vec<u8>> {
    let mut buf = vec![0u8; PROBE_SIZE];
    let mut n = 0;
    while n < buf.len() {
        match file.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    buf.truncate(n);
    Ok(buf)
}

/// The file system of the volume (a block device or an image file) at
/// `path`.
pub fn probe(path: &Path) -> io::Result<Option<FsInfo>> {
    let mut file = File::open(path)?;
    Ok(identify(&read_probe(&mut file)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exfat_and_fat_serials() {
        let mut b = vec![0u8; 4096];
        b[3..11].copy_from_slice(b"EXFAT   ");
        b[100..104].copy_from_slice(&0x1234_ABCDu32.to_le_bytes());
        assert_eq!(
            identify(&b),
            Some(FsInfo {
                fs: FsType::Exfat,
                uuid: "1234-ABCD".into()
            })
        );

        let mut b = vec![0u8; 512];
        b[510] = 0x55;
        b[511] = 0xAA;
        b[0x52..0x5A].copy_from_slice(b"FAT32   ");
        b[0x43..0x47].copy_from_slice(&0x0A0B_0C0Du32.to_le_bytes());
        assert_eq!(identify(&b).unwrap().uuid, "0A0B-0C0D");
        assert_eq!(identify(&b).unwrap().fs, FsType::Vfat);

        let mut b = vec![0u8; 512];
        b[510] = 0x55;
        b[511] = 0xAA;
        b[0x36..0x3E].copy_from_slice(b"FAT16   ");
        assert_eq!(identify(&b).unwrap().uuid, "");
        // no boot signature: not FAT
        b[510] = 0;
        assert_eq!(identify(&b), None);
    }

    #[test]
    fn ntfs_and_ext() {
        let mut b = vec![0u8; 4096];
        b[3..11].copy_from_slice(b"NTFS    ");
        b[0x48..0x50].copy_from_slice(&0x0123_4567_89AB_CDEFu64.to_le_bytes());
        assert_eq!(identify(&b).unwrap().uuid, "0123456789ABCDEF");

        let mut b = vec![0u8; 4096];
        b[1024 + 0x38..1024 + 0x3A].copy_from_slice(&0xEF53u16.to_le_bytes());
        for (i, x) in b[1024 + 0x68..1024 + 0x78].iter_mut().enumerate() {
            *x = i as u8 * 17;
        }
        let info = identify(&b).unwrap();
        assert_eq!(info.fs, FsType::Ext);
        assert_eq!(info.uuid, "00112233-4455-6677-8899-aabbccddeeff");
        assert_eq!(identify(&b[..1024]), None);
        assert_eq!(identify(&[0u8; 4096]), None);
    }

    #[test]
    fn probes_an_image_file() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("img");
        let mut b = vec![0u8; 8192];
        b[3..11].copy_from_slice(b"EXFAT   ");
        b[100..104].copy_from_slice(&1u32.to_le_bytes());
        std::fs::write(&p, &b).unwrap();
        assert_eq!(probe(&p).unwrap().unwrap().uuid, "0000-0001");
        assert!(probe(&t.path().join("none")).is_err());
    }
}
