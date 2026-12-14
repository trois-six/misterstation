//! The Linux console's keyboard and display requests (`linux/kd.h`,
//! `TIOCLINUX`), none of which encodes its size.

use std::io;
use std::os::fd::AsFd;

use bytemuck::{Pod, Zeroable};

use super::ioctl::{self, ValueRequest};

const KDGETMODE: u32 = 0x4B3B;
const KDGKBMODE: u32 = 0x4B44;
const KDGKBENT: u32 = 0x4B46;
const KDGKBDIACR: u32 = 0x4B4A;
const KDGKBLED: u32 = 0x4B64;
const TIOCLINUX: u32 = 0x541C;
/// `TIOCLINUX` subcode: the keyboard's shift state.
const TIOCL_GETSHIFTSTATE: u8 = 6;

/// `KD_TEXT` / `KD_GRAPHICS`.
pub const KD_TEXT: libc::c_int = 0;
pub const KD_GRAPHICS: libc::c_int = 1;

/// `KDGETMODE`: the console's mode (`KD_TEXT`, `KD_GRAPHICS`).
pub fn get_mode(fd: impl AsFd) -> io::Result<libc::c_int> {
    let mut mode: libc::c_int = 0;
    // the kernel writes an int
    ioctl::legacy(fd, KDGETMODE, size_of::<libc::c_int>(), &mut mode)?;
    Ok(mode)
}

/// `KDSETMODE`: switches the console to `mode`.
pub fn set_mode(fd: impl AsFd, mode: libc::c_int) -> io::Result<()> {
    ioctl::value(fd, ValueRequest::KdSetMode, mode).map(|_| ())
}

/// `K_UNICODE`: the console keyboard types UTF-8.
pub const K_UNICODE: libc::c_int = 3;
/// `K_OFF`: the console keyboard types nothing (its keys still reach the
/// input devices' readers).
pub const K_OFF: libc::c_int = 4;

/// `KDSKBMODE`: sets the console keyboard's mode.
///
/// # Errors
///
/// The `ioctl` fails (not a virtual console, or no permission).
pub fn set_kb_mode(fd: impl AsFd, mode: libc::c_int) -> io::Result<()> {
    ioctl::value(fd, ValueRequest::KdSkbMode, mode).map(|_| ())
}

/// `KDGKBMODE`: the keyboard mode (`K_RAW`, `K_XLATE`, `K_UNICODE`...).
pub fn get_kb_mode(fd: impl AsFd) -> io::Result<libc::c_int> {
    let mut mode: libc::c_int = 0;
    // the kernel writes an int
    ioctl::legacy(fd, KDGKBMODE, size_of::<libc::c_int>(), &mut mode)?;
    Ok(mode)
}

/// `KDGKBLED`: the keyboard's lock flags (`K_*LOCK` bits).
pub fn get_kb_led(fd: impl AsFd) -> io::Result<u8> {
    let mut flags: u8 = 0;
    // the kernel writes a char
    ioctl::legacy(fd, KDGKBLED, 1, &mut flags)?;
    Ok(flags)
}

/// `KDSETLED`: lights the keyboard's LEDs (`K_*LOCK` bits; the LEDs then
/// stop following the console's lock flags).
///
/// # Errors
///
/// The `ioctl` fails (not a virtual console, or no permission).
pub fn set_led(fd: impl AsFd, leds: u8) -> io::Result<()> {
    ioctl::value(fd, ValueRequest::KdSetLed, libc::c_int::from(leds)).map(|_| ())
}

/// `VT_ACTIVATE`: asks the kernel to bring virtual terminal `vt` (`1` for
/// `tty1`) to the front, on any console descriptor (`/dev/tty0`). The
/// switch happens later, on the console's work queue, and the kernel
/// ignores it while the front terminal is in `KD_GRAPHICS`: the caller
/// waits for the change itself (`/sys/class/tty/tty0/active`), not with
/// `VT_WAITACTIVE`, which would then wait forever.
///
/// # Errors
///
/// The `ioctl` fails (not a virtual console, no permission, no such VT).
pub fn vt_activate(fd: impl AsFd, vt: u32) -> io::Result<()> {
    let vt = libc::c_int::try_from(vt).map_err(|_| io::Error::from_raw_os_error(libc::ENXIO))?;
    ioctl::value(fd, ValueRequest::VtActivate, vt).map(|_| ())
}

/// `TIOCLINUX` / `TIOCL_GETSHIFTSTATE`: the shift state of the keyboard.
pub fn get_shift_state(fd: impl AsFd) -> io::Result<u8> {
    let mut state = TIOCL_GETSHIFTSTATE;
    // the kernel reads the subcode and writes the state over it
    ioctl::legacy(fd, TIOCLINUX, 1, &mut state)?;
    Ok(state)
}

/// `struct kbentry`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct KbEntry {
    kb_table: u8,
    kb_index: u8,
    kb_value: u16,
}

/// `KDGKBENT`: entry `index` of keymap table `table`.
pub fn get_kb_entry(fd: impl AsFd, table: u8, index: u8) -> io::Result<u16> {
    let mut kbe = KbEntry {
        kb_table: table,
        kb_index: index,
        kb_value: 0,
    };
    ioctl::legacy(fd, KDGKBENT, size_of::<KbEntry>(), &mut kbe)?;
    Ok(kbe.kb_value)
}

/// `struct kbdiacrs`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct KbDiacrs {
    kb_cnt: libc::c_uint,
    kbdiacr: [[u8; 3]; 256],
}

/// `KDGKBDIACR`: the accent table, as (diacritic, base, result).
pub fn get_kb_diacr(fd: impl AsFd) -> io::Result<Vec<[u8; 3]>> {
    let mut diacrs = KbDiacrs::zeroed();
    ioctl::legacy(fd, KDGKBDIACR, size_of::<KbDiacrs>(), &mut diacrs)?;
    let count = (diacrs.kb_cnt as usize).min(diacrs.kbdiacr.len());
    Ok(diacrs.kbdiacr[..count].to_vec())
}

const _: () = assert!(size_of::<KbEntry>() == 4);
const _: () = assert!(size_of::<KbDiacrs>() == 4 + 3 * 256);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_fail_cleanly_on_a_non_console() {
        let file = tempfile::tempfile().unwrap();
        assert!(get_mode(&file).is_err());
        assert!(get_kb_mode(&file).is_err());
        assert!(get_kb_led(&file).is_err());
        assert!(get_shift_state(&file).is_err());
        assert!(get_kb_entry(&file, 0, 0).is_err());
        assert!(get_kb_diacr(&file).is_err());
        assert!(set_mode(&file, KD_TEXT).is_err());
        assert!(vt_activate(&file, 2).is_err());
    }
}
