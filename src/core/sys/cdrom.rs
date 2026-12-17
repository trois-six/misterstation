//! CD-ROM drives (`linux/cdrom.h`): the drive's state, a disc's table of
//! contents, its raw sectors and the read speed (MiSTer's physical discs,
//! `app::mister::system::disc`).
//!
//! The requests are the kernel's generic CD-ROM layer (`drivers/cdrom`),
//! which the SCSI CD driver (`sr`, USB drives included) answers with MMC
//! commands: `CDROMREADRAW` is one `READ CD` of one 2352-byte sector,
//! whatever the sector's type (data or audio).

use std::io;
use std::os::fd::AsFd;

use bytemuck::{Pod, Zeroable};

use super::ioctl::{self, ValueRequest};

/// `CDROMREADTOCHDR`: the first and last track numbers.
const CDROMREADTOCHDR: u32 = 0x5305;
/// `CDROMREADTOCENTRY`: one entry of the table of contents.
const CDROMREADTOCENTRY: u32 = 0x5306;
/// `CDROMREADRAW`: one raw sector, addressed in MSF.
const CDROMREADRAW: u32 = 0x5314;
/// `CDROM_DISC_STATUS`: what the disc holds.
const CDROM_DISC_STATUS: u32 = 0x5327;
/// `CDSL_CURRENT`: the drive's current slot.
const CDSL_CURRENT: libc::c_int = libc::c_int::MAX;
/// `CDROM_LBA`: entries addressed by logical block.
const CDROM_LBA: u8 = 0x01;
/// `CDROM_DATA_TRACK`: the control bit of a data track.
const CDROM_DATA_TRACK: u8 = 0x04;
/// `CDROM_LEADOUT`: the lead-out's track number.
pub const LEADOUT: u8 = 0xAA;
/// `CD_FRAMESIZE_RAW`: a raw sector's bytes.
pub const RAW_SECTOR: usize = 2352;
/// `CD_MSF_OFFSET`: the two seconds before logical block 0.
const MSF_OFFSET: u32 = 150;
/// `CD_FRAMES`, `CD_SECS`: sectors per second, seconds per minute.
const FRAMES: u32 = 75;
const SECS: u32 = 60;

/// `CDROM_DRIVE_STATUS`'s answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriveStatus {
    /// `CDS_NO_INFO`: the drive cannot tell.
    NoInfo,
    /// `CDS_NO_DISC`.
    NoDisc,
    /// `CDS_TRAY_OPEN`.
    TrayOpen,
    /// `CDS_DRIVE_NOT_READY`: spinning up, or reading the disc.
    NotReady,
    /// `CDS_DISC_OK`.
    DiscOk,
}

/// `CDROM_DRIVE_STATUS`: whether a disc is in and readable.
pub fn drive_status(fd: impl AsFd) -> io::Result<DriveStatus> {
    Ok(
        match ioctl::value(fd, ValueRequest::CdromDriveStatus, CDSL_CURRENT)? {
            1 => DriveStatus::NoDisc,
            2 => DriveStatus::TrayOpen,
            3 => DriveStatus::NotReady,
            4 => DriveStatus::DiscOk,
            _ => DriveStatus::NoInfo,
        },
    )
}

/// `CDS_AUDIO`: `CDROM_DISC_STATUS` of a disc with audio tracks only.
pub const DISC_AUDIO: libc::c_int = 100;

/// `CDROM_DISC_STATUS`: what the disc holds (`CDS_AUDIO` 100, `CDS_DATA_1`
/// 101, `CDS_DATA_2` 102, `CDS_XA_2_1` 103, `CDS_XA_2_2` 104, `CDS_MIXED`
/// 105; 0 to 4 as [`drive_status`] without a readable disc).
pub fn disc_status(fd: impl AsFd) -> io::Result<libc::c_int> {
    ioctl::none(fd, CDROM_DISC_STATUS)
}

/// `struct cdrom_tochdr`.
#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct TocHeader {
    first: u8,
    last: u8,
}

/// `struct cdrom_tocentry` (12 bytes on every target: the address is a
/// union with an `int`).
#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct RawTocEntry {
    track: u8,
    /// `cdte_adr:4` (low bits), `cdte_ctrl:4` (high bits).
    adr_ctrl: u8,
    format: u8,
    _pad: u8,
    lba: i32,
    datamode: u8,
    _pad2: [u8; 3],
}

/// An entry of a disc's table of contents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TocEntry {
    /// The track number, [`LEADOUT`] for the lead-out.
    pub track: u8,
    /// Its first logical block (its `INDEX 01`).
    pub lba: u32,
    /// A data track (else audio).
    pub data: bool,
}

/// The table of contents: every track, then the lead-out.
pub fn read_toc(fd: impl AsFd) -> io::Result<Vec<TocEntry>> {
    let fd = fd.as_fd();
    let mut header = TocHeader::default();
    ioctl::legacy(fd, CDROMREADTOCHDR, size_of::<TocHeader>(), &mut header)?;
    if header.first == 0 || header.first > header.last || header.last > 99 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("bad table of contents ({}-{})", header.first, header.last),
        ));
    }
    let mut toc = Vec::with_capacity(usize::from(header.last - header.first) + 2);
    for track in (header.first..=header.last).chain([LEADOUT]) {
        let mut entry = RawTocEntry {
            track,
            format: CDROM_LBA,
            ..RawTocEntry::default()
        };
        ioctl::legacy(fd, CDROMREADTOCENTRY, size_of::<RawTocEntry>(), &mut entry)?;
        let lba = u32::try_from(entry.lba).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("track {track} at block {}", entry.lba),
            )
        })?;
        toc.push(TocEntry {
            track,
            lba,
            data: (entry.adr_ctrl >> 4) & CDROM_DATA_TRACK != 0,
        });
    }
    Ok(toc)
}

/// The MSF address (minute, second, frame) of logical block `lba`.
pub fn lba_to_msf(lba: u32) -> [u8; 3] {
    let at = lba + MSF_OFFSET;
    let clamp = |v: u32| u8::try_from(v).unwrap_or(u8::MAX);
    [
        clamp(at / (FRAMES * SECS)),
        clamp((at / FRAMES) % SECS),
        clamp(at % FRAMES),
    ]
}

/// `CDROMREADRAW`: logical block `lba` as its 2352 raw bytes (a data
/// sector with its sync, header and error correction; an audio sector's
/// samples, little-endian).
pub fn read_raw(fd: impl AsFd, lba: u32, sector: &mut [u8; RAW_SECTOR]) -> io::Result<()> {
    // the kernel reads the start address (`struct cdrom_msf`) from the
    // buffer, then writes the sector over it
    sector[..3].copy_from_slice(&lba_to_msf(lba));
    sector[3..6].fill(0);
    ioctl::legacy(fd, CDROMREADRAW, RAW_SECTOR, sector).map(|_| ())
}

/// `CDROM_SELECT_SPEED`: the read speed, in multiples of 176.4 KB/s (0:
/// the drive's fastest).
pub fn select_speed(fd: impl AsFd, speed: u16) -> io::Result<()> {
    ioctl::value(fd, ValueRequest::CdromSelectSpeed, libc::c_int::from(speed)).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn structures_have_the_kernel_layout() {
        assert_eq!(size_of::<TocHeader>(), 2);
        assert_eq!(size_of::<RawTocEntry>(), 12);
        assert_eq!(std::mem::offset_of!(RawTocEntry, lba), 4);
        assert_eq!(std::mem::offset_of!(RawTocEntry, datamode), 8);
    }

    #[test]
    fn msf_addresses() {
        assert_eq!(lba_to_msf(0), [0, 2, 0]);
        assert_eq!(lba_to_msf(16), [0, 2, 16]);
        // 74 minutes
        assert_eq!(lba_to_msf(74 * 60 * 75 - 150), [74, 0, 0]);
        assert_eq!(lba_to_msf(4500 + 75 + 3 - 150), [1, 1, 3]);
    }

    #[test]
    fn requests_fail_cleanly_on_a_regular_file() {
        let file = tempfile::tempfile().unwrap();
        assert!(drive_status(&file).is_err());
        assert!(disc_status(&file).is_err());
        assert!(read_toc(&file).is_err());
        let mut sector = [0u8; RAW_SECTOR];
        assert!(read_raw(&file, 16, &mut sector).is_err());
        assert!(select_speed(&file, 4).is_err());
    }
}
