//! The Linux input subsystem's ABI (`linux/input.h`, `linux/uinput.h`):
//! the structures read from and written to `/dev/input/event*` and
//! `/dev/uinput`, and the evdev request numbers.

use std::io;
use std::os::fd::AsFd;

use bytemuck::{Pod, Zeroable};

use super::ioctl::{self, ValueRequest, io, ior};

/// `struct input_event` as the kernel lays it out for this process.
///
/// The kernel uses `__kernel_ulong_t` seconds/microseconds (32 bits on
/// ARMv7, 64 on x86_64) whatever the libc's `time_t` is; musl's 64-bit
/// `time_t` on 32-bit ARM makes `libc::input_event` the wrong size there,
/// so the layout is spelled out.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct InputEvent {
    pub sec: libc::c_ulong,
    pub usec: libc::c_ulong,
    pub kind: u16,
    pub code: u16,
    pub value: i32,
}

/// `struct input_absinfo`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct AbsInfo {
    pub value: i32,
    pub minimum: i32,
    pub maximum: i32,
    pub fuzz: i32,
    pub flat: i32,
    pub resolution: i32,
}

/// `struct input_id`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct InputId {
    pub bustype: u16,
    pub vendor: u16,
    pub product: u16,
    pub version: u16,
}

// The kernel ABI sizes, checked for each target at compile time.
const _: () = assert!(size_of::<InputEvent>() == 2 * size_of::<libc::c_ulong>() + 8);
const _: () = assert!(size_of::<AbsInfo>() == 24);
const _: () = assert!(size_of::<InputId>() == 8);

/// `EVIOCGID`.
pub const EVIOCGID: u32 = ior(b'E', 0x02, size_of::<InputId>());
/// `EVIOCGNAME(len)`.
pub const fn eviocgname(len: usize) -> u32 {
    ior(b'E', 0x06, len)
}
/// `EVIOCGUNIQ(len)`.
pub const fn eviocguniq(len: usize) -> u32 {
    ior(b'E', 0x08, len)
}
/// `EVIOCGKEY(len)`.
pub const fn eviocgkey(len: usize) -> u32 {
    ior(b'E', 0x18, len)
}
/// `EVIOCGBIT(ev, len)`.
pub const fn eviocgbit(ev: u8, len: usize) -> u32 {
    ior(b'E', 0x20 + ev, len)
}
/// `EVIOCGABS(abs)`.
pub const fn eviocgabs(abs: u8) -> u32 {
    ior(b'E', 0x40 + abs, size_of::<AbsInfo>())
}

/// `EVIOCGID`: the device's bus, vendor, product and version.
pub fn get_id(fd: impl AsFd) -> io::Result<InputId> {
    let mut id = InputId::default();
    ioctl::read(fd, EVIOCGID, &mut id)?;
    Ok(id)
}

/// `EVIOCGNAME(buf.len())`: the device's name, NUL-terminated in `buf`;
/// returns the length the kernel copied (with the NUL).
pub fn get_name(fd: impl AsFd, buf: &mut [u8]) -> io::Result<usize> {
    ioctl::read_bytes(fd, eviocgname(buf.len()), buf).map(|n| n as usize)
}

/// `EVIOCGUNIQ(buf.len())`: the device's unique identifier, as
/// [`get_name`].
pub fn get_uniq(fd: impl AsFd, buf: &mut [u8]) -> io::Result<usize> {
    ioctl::read_bytes(fd, eviocguniq(buf.len()), buf).map(|n| n as usize)
}

/// `EVIOCGBIT(ev, buf.len())`: the bit mask of the codes of event type
/// `ev` the device has (0: the event types).
pub fn get_bit(fd: impl AsFd, ev: u8, buf: &mut [u8]) -> io::Result<usize> {
    ioctl::read_bytes(fd, eviocgbit(ev, buf.len()), buf).map(|n| n as usize)
}

/// `EVIOCGKEY(buf.len())`: the bit mask of the keys held down.
pub fn get_key(fd: impl AsFd, buf: &mut [u8]) -> io::Result<usize> {
    ioctl::read_bytes(fd, eviocgkey(buf.len()), buf).map(|n| n as usize)
}

/// `EVIOCGABS(axis)`: an absolute axis' state and range.
pub fn get_abs(fd: impl AsFd, axis: u8) -> io::Result<AbsInfo> {
    let mut info = AbsInfo::default();
    ioctl::read(fd, eviocgabs(axis), &mut info)?;
    Ok(info)
}

/// `EVIOCGRAB`: grabs the device (its events reach only this descriptor)
/// or releases it.
pub fn grab(fd: impl AsFd, grab: bool) -> io::Result<()> {
    ioctl::value(fd, ValueRequest::EvioCGrab, libc::c_int::from(grab)).map(|_| ())
}

/// `UI_SET_EVBIT`: an event type the uinput device will send.
pub fn uinput_set_evbit(fd: impl AsFd, ev: u16) -> io::Result<()> {
    ioctl::value(fd, ValueRequest::UiSetEvBit, libc::c_int::from(ev)).map(|_| ())
}

/// `UI_SET_KEYBIT`: a key the uinput device will send.
pub fn uinput_set_keybit(fd: impl AsFd, key: u16) -> io::Result<()> {
    ioctl::value(fd, ValueRequest::UiSetKeyBit, libc::c_int::from(key)).map(|_| ())
}

/// `UI_DEV_CREATE`: creates the uinput device set up so far.
pub fn uinput_create(fd: impl AsFd) -> io::Result<()> {
    ioctl::none(fd, io(b'U', 1)).map(|_| ())
}

/// `UI_DEV_DESTROY`: removes the uinput device.
pub fn uinput_destroy(fd: impl AsFd) -> io::Result<()> {
    ioctl::none(fd, io(b'U', 2)).map(|_| ())
}

/// `UI_GET_SYSNAME(buf.len())`: the name of the uinput device's folder
/// under the virtual input devices of sysfs, NUL-terminated in `buf`.
pub fn uinput_get_sysname(fd: impl AsFd, buf: &mut [u8]) -> io::Result<usize> {
    ioctl::read_bytes(fd, ior(b'U', 44, buf.len()), buf).map(|n| n as usize)
}

/// `struct uinput_user_dev` (legacy setup, written to `/dev/uinput`
/// before `UI_DEV_CREATE`).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct UinputUserDev {
    pub name: [u8; 80],
    pub id: InputId,
    pub ff_effects_max: u32,
    pub absmax: [i32; 64],
    pub absmin: [i32; 64],
    pub absfuzz: [i32; 64],
    pub absflat: [i32; 64],
}

const _: () = assert!(size_of::<UinputUserDev>() == 1116);

/// Reads whole events from the input device `fd` into `buf` (one
/// `read(2)`); returns how many were read. A non-blocking device with
/// nothing to read gives a `WouldBlock` error, a removed one 0 or an
/// error.
pub fn read_events(fd: impl AsFd, buf: &mut [InputEvent]) -> io::Result<usize> {
    let n = rustix::io::read(fd, bytemuck::cast_slice_mut::<InputEvent, u8>(buf))?;
    Ok(n / size_of::<InputEvent>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_numbers_match_linux_headers() {
        // values from <linux/input.h> on x86_64 and ARM (same encoding)
        assert_eq!(EVIOCGID, 0x8008_4502);
        assert_eq!(eviocgname(256), 0x8100_4506);
        assert_eq!(eviocguniq(64), 0x8040_4508);
        assert_eq!(eviocgkey(96), 0x8060_4518);
        assert_eq!(eviocgbit(0, 4), 0x8004_4520);
        assert_eq!(eviocgbit(3, 8), 0x8008_4523);
        assert_eq!(eviocgabs(1), 0x8018_4541);
    }

    #[test]
    fn events_are_read_whole() {
        let (rx, tx) = rustix::pipe::pipe().unwrap();
        let events = [
            InputEvent {
                kind: 1,
                code: 2,
                value: 3,
                ..InputEvent::default()
            },
            InputEvent {
                kind: 4,
                ..InputEvent::default()
            },
        ];
        rustix::io::write(&tx, bytemuck::cast_slice(&events)).unwrap();
        let mut buf = [InputEvent::default(); 8];
        assert_eq!(read_events(&rx, &mut buf).unwrap(), 2);
        assert_eq!(buf[..2], events);
    }
}
