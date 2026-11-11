//! ALSA's kernel interface (`sound/asound.h`): the control and PCM
//! requests the ALSA backends make, without libasound.
//!
//! The structures are `Pod` with their padding spelled out, so the kernel
//! reads no uninitialized byte and any bytes it writes are valid. The two
//! that hold a pointer the kernel follows (`snd_ctl_elem_list`,
//! `snd_xferi`) are private: their functions build them from a slice, so
//! the kernel only reads or writes inside it.

use std::io;
use std::os::fd::AsFd;

use bytemuck::{Pod, Zeroable};

use super::ioctl::{self, io as io_none, ior, iow, iowr};

/// `struct snd_ctl_elem_id`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Pod, Zeroable)]
pub struct ElemId {
    pub numid: u32,
    pub iface: i32,
    pub device: u32,
    pub subdevice: u32,
    pub name: [u8; 44],
    pub index: u32,
}

/// `struct snd_ctl_elem_info` (the `value` union as its `integer` member,
/// padded to the union's 128 bytes; 8-byte aligned by its `long long`
/// members).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct ElemInfo {
    pub id: ElemId,
    pub type_: i32,
    pub access: u32,
    pub count: u32,
    pub owner: i32,
    pub value: InfoValue,
    pub reserved: [u8; 64],
}

/// The `integer` member of `snd_ctl_elem_info`'s value union.
#[repr(C, align(8))]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct InfoValue {
    pub min: libc::c_long,
    pub max: libc::c_long,
    pub step: libc::c_long,
    pub _pad: [u8; 128 - 3 * size_of::<libc::c_long>()],
}

/// `struct snd_ctl_elem_value` (`value.integer.value[128]` of `long`,
/// union padded to its `long long` alternative's size).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct ElemValue {
    pub id: ElemId,
    pub indirect: u32,
    /// The padding before the 8-byte aligned union (every target).
    pub _pad: u32,
    pub value: ValueUnion,
    pub reserved: [u8; 128],
}

/// `snd_ctl_elem_value`'s value union, as its `integer` member.
#[repr(C, align(8))]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct ValueUnion {
    pub integer: [libc::c_long; 128],
    pub _pad: [u8; VALUE_UNION_PAD],
}

const VALUE_UNION_PAD: usize = if size_of::<libc::c_long>() == 8 {
    0
} else {
    512 - 128 * size_of::<libc::c_long>()
};

/// `struct snd_ctl_card_info`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct CardInfo {
    pub card: i32,
    pub pad: i32,
    pub id: [u8; 16],
    pub driver: [u8; 16],
    pub name: [u8; 32],
    pub longname: [u8; 80],
    pub reserved_: [u8; 16],
    pub mixername: [u8; 80],
    pub components: [u8; 128],
}

/// `struct snd_ctl_elem_list`: `pids` points to `space` ids the kernel
/// writes (an address: a pointer-sized integer keeps the type `Pod`).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ElemList {
    offset: u32,
    space: u32,
    used: u32,
    count: u32,
    pids: usize,
    reserved: [u8; 50],
    /// The tail padding to the pointer's alignment.
    _pad: [u8; ELEM_LIST_PAD],
}

const ELEM_LIST_PAD: usize = if size_of::<usize>() == 8 { 6 } else { 2 };

/// `struct snd_ctl_event` of an element event (`type` 0: the union's
/// `elem` member, its largest).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct CtlEvent {
    pub type_: i32,
    pub mask: u32,
    pub id: ElemId,
}

const SNDRV_CTL_IOCTL_CARD_INFO: u32 = ior(b'U', 0x01, size_of::<CardInfo>());
const SNDRV_CTL_IOCTL_ELEM_LIST: u32 = iowr(b'U', 0x10, size_of::<ElemList>());
const SNDRV_CTL_IOCTL_ELEM_INFO: u32 = iowr(b'U', 0x11, size_of::<ElemInfo>());
const SNDRV_CTL_IOCTL_ELEM_READ: u32 = iowr(b'U', 0x12, size_of::<ElemValue>());
const SNDRV_CTL_IOCTL_ELEM_WRITE: u32 = iowr(b'U', 0x13, size_of::<ElemValue>());
const SNDRV_CTL_IOCTL_SUBSCRIBE_EVENTS: u32 = iowr(b'U', 0x16, size_of::<libc::c_int>());

/// `SNDRV_CTL_IOCTL_CARD_INFO`: the card's ids and names.
pub fn ctl_card_info(fd: impl AsFd) -> io::Result<CardInfo> {
    let mut info = CardInfo::zeroed();
    ioctl::read(fd, SNDRV_CTL_IOCTL_CARD_INFO, &mut info)?;
    Ok(info)
}

/// `SNDRV_CTL_IOCTL_SUBSCRIBE_EVENTS`: (un)subscribes the control
/// descriptor to the element events.
pub fn ctl_subscribe_events(fd: impl AsFd, on: bool) -> io::Result<()> {
    let mut on = libc::c_int::from(on);
    ioctl::read_write(fd, SNDRV_CTL_IOCTL_SUBSCRIBE_EVENTS, &mut on).map(|_| ())
}

/// `SNDRV_CTL_IOCTL_ELEM_LIST` without room for ids: the card's element
/// count.
pub fn ctl_elem_count(fd: impl AsFd) -> io::Result<u32> {
    let mut list = ElemList::zeroed();
    ioctl::read_write(fd, SNDRV_CTL_IOCTL_ELEM_LIST, &mut list)?;
    Ok(list.count)
}

/// `SNDRV_CTL_IOCTL_ELEM_LIST` from the first element: fills `ids` and
/// returns how many the kernel wrote.
pub fn ctl_elem_list(fd: impl AsFd, ids: &mut [ElemId]) -> io::Result<usize> {
    let mut list = ElemList::zeroed();
    // the kernel writes at most `space` ids through `pids`: inside `ids`
    list.space = u32::try_from(ids.len()).unwrap_or(u32::MAX);
    list.pids = ids.as_mut_ptr() as usize;
    ioctl::read_write(fd, SNDRV_CTL_IOCTL_ELEM_LIST, &mut list)?;
    Ok((list.used as usize).min(ids.len()))
}

/// `SNDRV_CTL_IOCTL_ELEM_INFO`: the element `info.id`'s type, access and
/// range.
pub fn ctl_elem_info(fd: impl AsFd, info: &mut ElemInfo) -> io::Result<()> {
    ioctl::read_write(fd, SNDRV_CTL_IOCTL_ELEM_INFO, info).map(|_| ())
}

/// `SNDRV_CTL_IOCTL_ELEM_READ`: the values of the element `value.id`.
pub fn ctl_elem_read(fd: impl AsFd, value: &mut ElemValue) -> io::Result<()> {
    ioctl::read_write(fd, SNDRV_CTL_IOCTL_ELEM_READ, value).map(|_| ())
}

/// `SNDRV_CTL_IOCTL_ELEM_WRITE`: writes the values of the element
/// `value.id`.
pub fn ctl_elem_write(fd: impl AsFd, value: &mut ElemValue) -> io::Result<()> {
    ioctl::read_write(fd, SNDRV_CTL_IOCTL_ELEM_WRITE, value).map(|_| ())
}

/// Reads whole control events from the control descriptor `fd` into `buf`
/// (one `read(2)`); returns how many were read.
pub fn ctl_read_events(fd: impl AsFd, buf: &mut [CtlEvent]) -> io::Result<usize> {
    let n = rustix::io::read(fd, bytemuck::cast_slice_mut::<CtlEvent, u8>(buf))?;
    Ok(n / size_of::<CtlEvent>())
}

/// `struct snd_mask`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct SndMask {
    pub bits: [u32; 8],
}

/// `struct snd_interval`; `flags` holds the `openmin:1, openmax:1,
/// integer:1, empty:1` bit-fields.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct SndInterval {
    pub min: u32,
    pub max: u32,
    pub flags: u32,
}

/// `struct snd_pcm_hw_params`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct HwParams {
    pub flags: u32,
    pub masks: [SndMask; 3],
    pub mres: [SndMask; 5],
    pub intervals: [SndInterval; 12],
    pub ires: [SndInterval; 9],
    pub rmask: u32,
    pub cmask: u32,
    pub info: u32,
    pub msbits: u32,
    pub rate_num: u32,
    pub rate_den: u32,
    pub fifo_size: libc::c_ulong,
    pub reserved: [u8; 64],
}

/// `struct snd_xferi`: `buf` points to `frames` frames the kernel reads
/// (an address, as in [`ElemList`]).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct XferI {
    result: libc::c_long,
    buf: usize,
    frames: libc::c_ulong,
}

const SNDRV_PCM_IOCTL_HW_REFINE: u32 = iowr(b'A', 0x10, size_of::<HwParams>());
const SNDRV_PCM_IOCTL_HW_PARAMS: u32 = iowr(b'A', 0x11, size_of::<HwParams>());
const SNDRV_PCM_IOCTL_DELAY: u32 = ior(b'A', 0x21, size_of::<libc::c_long>());
const SNDRV_PCM_IOCTL_PREPARE: u32 = io_none(b'A', 0x40);
const SNDRV_PCM_IOCTL_DRAIN: u32 = io_none(b'A', 0x44);
const SNDRV_PCM_IOCTL_WRITEI_FRAMES: u32 = iow(b'A', 0x50, size_of::<XferI>());

/// `SNDRV_PCM_IOCTL_HW_REFINE`: narrows `params` to what the device can do.
pub fn pcm_hw_refine(fd: impl AsFd, params: &mut HwParams) -> io::Result<()> {
    ioctl::read_write(fd, SNDRV_PCM_IOCTL_HW_REFINE, params).map(|_| ())
}

/// `SNDRV_PCM_IOCTL_HW_PARAMS`: installs `params`.
pub fn pcm_hw_params(fd: impl AsFd, params: &mut HwParams) -> io::Result<()> {
    ioctl::read_write(fd, SNDRV_PCM_IOCTL_HW_PARAMS, params).map(|_| ())
}

/// `SNDRV_PCM_IOCTL_DELAY`: the frames written that the hardware has not
/// played yet (`snd_pcm_delay`).
// (`c_long` is `i64` on 64-bit targets only)
#[allow(clippy::useless_conversion)]
pub fn pcm_delay(fd: impl AsFd) -> io::Result<i64> {
    let mut delay: libc::c_long = 0;
    ioctl::read(fd, SNDRV_PCM_IOCTL_DELAY, &mut delay)?;
    Ok(i64::from(delay))
}

/// `SNDRV_PCM_IOCTL_PREPARE`.
pub fn pcm_prepare(fd: impl AsFd) -> io::Result<()> {
    ioctl::none(fd, SNDRV_PCM_IOCTL_PREPARE).map(|_| ())
}

/// `SNDRV_PCM_IOCTL_DRAIN`.
pub fn pcm_drain(fd: impl AsFd) -> io::Result<()> {
    ioctl::none(fd, SNDRV_PCM_IOCTL_DRAIN).map(|_| ())
}

/// `SNDRV_PCM_IOCTL_WRITEI_FRAMES` of the whole frames of `frames` (each
/// `frame_bytes` bytes): returns how many frames the device took.
pub fn pcm_writei(fd: impl AsFd, frames: &[u8], frame_bytes: usize) -> io::Result<usize> {
    assert!(frame_bytes > 0, "pcm_writei: empty frames");
    let mut x = XferI {
        result: 0,
        // the kernel only reads through it, `frames` frames: inside the slice
        buf: frames.as_ptr() as usize,
        frames: (frames.len() / frame_bytes) as libc::c_ulong,
    };
    // `_IOW`, but the kernel also writes `result` back into the structure:
    // passed as a mutable argument of the size it uses
    ioctl::legacy(
        fd,
        SNDRV_PCM_IOCTL_WRITEI_FRAMES,
        size_of::<XferI>(),
        &mut x,
    )?;
    Ok(x.result.max(0) as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_struct_layouts() {
        assert_eq!(size_of::<ElemId>(), 64);
        assert_eq!(size_of::<ElemInfo>(), 272);
        assert_eq!(size_of::<CardInfo>(), 376);
        assert_eq!(size_of::<CtlEvent>(), 72);
        let wide = size_of::<libc::c_long>() == 8;
        assert_eq!(size_of::<ElemValue>(), if wide { 1224 } else { 712 });
        assert_eq!(std::mem::offset_of!(ElemValue, value), 72);
        assert_eq!(SNDRV_CTL_IOCTL_ELEM_INFO, 0xC110_5511);
        assert_eq!(SNDRV_CTL_IOCTL_CARD_INFO, 0x8178_5501);
        assert_eq!(SNDRV_CTL_IOCTL_SUBSCRIBE_EVENTS, 0xC004_5516);
        let pointer_wide = size_of::<*const u8>() == 8;
        assert_eq!(size_of::<ElemList>(), if pointer_wide { 80 } else { 72 });
        assert_eq!(
            SNDRV_CTL_IOCTL_ELEM_LIST,
            if pointer_wide {
                0xC050_5510
            } else {
                0xC048_5510
            }
        );
        if wide {
            assert_eq!(SNDRV_CTL_IOCTL_ELEM_READ, 0xC4C8_5512);
            assert_eq!(SNDRV_CTL_IOCTL_ELEM_WRITE, 0xC4C8_5513);
        } else {
            assert_eq!(SNDRV_CTL_IOCTL_ELEM_READ, 0xC2C8_5512);
        }
    }

    #[test]
    fn pcm_struct_layouts() {
        let wide = size_of::<libc::c_ulong>() == 8;
        assert_eq!(size_of::<HwParams>(), if wide { 608 } else { 604 });
        assert_eq!(size_of::<XferI>(), if wide { 24 } else { 12 });
        if wide {
            // values from <sound/asound.h> on x86_64
            assert_eq!(SNDRV_PCM_IOCTL_HW_REFINE, 0xC260_4110);
            assert_eq!(SNDRV_PCM_IOCTL_HW_PARAMS, 0xC260_4111);
            assert_eq!(SNDRV_PCM_IOCTL_WRITEI_FRAMES, 0x4018_4150);
            assert_eq!(SNDRV_PCM_IOCTL_DELAY, 0x8008_4121);
        } else {
            assert_eq!(SNDRV_PCM_IOCTL_HW_PARAMS, 0xC25C_4111);
            assert_eq!(SNDRV_PCM_IOCTL_WRITEI_FRAMES, 0x400C_4150);
            assert_eq!(SNDRV_PCM_IOCTL_DELAY, 0x8004_4121);
        }
        assert_eq!(SNDRV_PCM_IOCTL_PREPARE, 0x4140);
        assert_eq!(SNDRV_PCM_IOCTL_DRAIN, 0x4144);
    }

    #[test]
    fn requests_fail_cleanly_on_another_file() {
        let file = tempfile::tempfile().unwrap();
        assert!(ctl_subscribe_events(&file, true).is_err());
        assert!(ctl_card_info(&file).is_err());
        assert!(ctl_elem_count(&file).is_err());
        assert!(ctl_elem_list(&file, &mut [ElemId::zeroed(); 2]).is_err());
        assert!(pcm_prepare(&file).is_err());
        assert!(pcm_delay(&file).is_err());
        assert!(pcm_writei(&file, &[0; 8], 4).is_err());
    }

    #[test]
    fn events_are_read_whole() {
        let (rx, tx) = rustix::pipe::pipe().unwrap();
        let mut evs = [CtlEvent::zeroed(); 2];
        evs[1].mask = 1;
        rustix::io::write(&tx, bytemuck::cast_slice(&evs)).unwrap();
        let mut buf = [CtlEvent::zeroed(); 4];
        assert_eq!(ctl_read_events(&rx, &mut buf).unwrap(), 2);
        assert_eq!(buf[1].mask, 1);
    }
}
