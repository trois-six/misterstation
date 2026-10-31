//! ALSA simple-mixer volume through the kernel control interface
//! (`/dev/snd/controlC<n>`, `SNDRV_CTL_IOCTL_ELEM_*` of
//! `<sound/asound.h>`), without libasound: the subset of
//! `snd_mixer_*` / `snd_mixer_selem_*` that ES's `VolumeControl` uses,
//! with the semantics of alsa-lib's "none" simple-mixer abstraction
//! (`src/mixer/simple_none.c`):
//!
//! * the simple element `<Name>` index `i` is the control
//!   `"<Name> Playback Volume"` (or the global `"<Name> Volume"`) of the
//!   mixer interface with index `i`, of integer type;
//! * the volume range is the control's integer min/max;
//! * values are read once when the mixer is loaded and then served from
//!   that cache: alsa-lib only refreshes it in `snd_mixer_handle_events`,
//!   which ES never calls, so changes made by other programs are not seen
//!   until `VolumeControl` is re-initialized;
//! * setting a channel the control does not have, or a value outside the
//!   range, does nothing and succeeds; setting the cached value again does
//!   not write; otherwise every channel is written from the cache.
//!
//! Card names: `"default"` is card 0 (alsa-lib's `defaults.ctl.card`);
//! `hw:N`, `hw:ID`, `hw:CARD=ID` (also with `plughw:` / `sysdefault:`) and
//! a bare card id or number select a card. Other alsa-lib configuration
//! (`.asoundrc` redefinitions, PulseAudio/PipeWire `ctl` plugins) is not
//! interpreted.

use std::io;
use std::os::fd::OwnedFd;

use super::linux::{self, c_str, copy_name, ior, iowr};

const SNDRV_CTL_ELEM_IFACE_MIXER: i32 = 2;
const SNDRV_CTL_ELEM_TYPE_INTEGER: i32 = 2;

/// `struct snd_ctl_elem_id`.
#[repr(C)]
#[derive(Clone, Copy)]
struct ElemId {
    numid: u32,
    iface: i32,
    device: u32,
    subdevice: u32,
    name: [u8; 44],
    index: u32,
}

/// `struct snd_ctl_elem_info` (the `value` union as its `integer` member,
/// padded to the union's 128 bytes; 8-byte aligned by its `long long`
/// members).
#[repr(C)]
#[derive(Clone, Copy)]
struct ElemInfo {
    id: ElemId,
    type_: i32,
    access: u32,
    count: u32,
    owner: i32,
    value: InfoValue,
    reserved: [u8; 64],
}

#[repr(C, align(8))]
#[derive(Clone, Copy)]
struct InfoValue {
    min: libc::c_long,
    max: libc::c_long,
    step: libc::c_long,
    _pad: [u8; 128 - 3 * size_of::<libc::c_long>()],
}

/// `struct snd_ctl_elem_value` (`value.integer.value[128]` of `long`,
/// union padded to its `long long` alternative's size).
#[repr(C)]
#[derive(Clone, Copy)]
struct ElemValue {
    id: ElemId,
    indirect: u32,
    value: ValueUnion,
    reserved: [u8; 128],
}

#[repr(C, align(8))]
#[derive(Clone, Copy)]
struct ValueUnion {
    integer: [libc::c_long; 128],
    _pad: [u8; VALUE_UNION_PAD],
}

const VALUE_UNION_PAD: usize = if size_of::<libc::c_long>() == 8 {
    0
} else {
    512 - 128 * size_of::<libc::c_long>()
};

/// `struct snd_ctl_card_info`.
#[repr(C)]
#[derive(Clone, Copy)]
struct CardInfo {
    card: i32,
    pad: i32,
    id: [u8; 16],
    driver: [u8; 16],
    name: [u8; 32],
    longname: [u8; 80],
    reserved_: [u8; 16],
    mixername: [u8; 80],
    components: [u8; 128],
}

const SNDRV_CTL_IOCTL_CARD_INFO: u32 = ior::<CardInfo>(b'U', 0x01);
const SNDRV_CTL_IOCTL_ELEM_INFO: u32 = iowr::<ElemInfo>(b'U', 0x11);
const SNDRV_CTL_IOCTL_ELEM_READ: u32 = iowr::<ElemValue>(b'U', 0x12);
const SNDRV_CTL_IOCTL_ELEM_WRITE: u32 = iowr::<ElemValue>(b'U', 0x13);

/// Zeroed kernel structure.
fn zeroed<T: Copy>() -> T {
    // SAFETY: only used with plain repr(C) integer/array structs, for which
    // all-zero is a valid value.
    unsafe { std::mem::zeroed() }
}

/// `snd_mixer_selem_channel_id_t` values ES uses.
pub const SCHN_MONO: u32 = 0;
pub const SCHN_FRONT_LEFT: u32 = 0;
pub const SCHN_FRONT_RIGHT: u32 = 1;

/// An opened mixer attached to one card (`snd_mixer_t` after
/// `snd_mixer_attach` + `snd_mixer_load`).
pub struct Mixer {
    fd: OwnedFd,
}

/// Parses an ALSA card name into a card index or id.
fn parse_card(name: &str) -> Option<CardRef> {
    if name == "default" {
        return Some(CardRef::Index(0));
    }
    let spec = match name.split_once(':') {
        Some((_, rest)) => rest.split(',').next().unwrap_or(""),
        None => name,
    };
    let spec = spec.strip_prefix("CARD=").unwrap_or(spec);
    if spec.is_empty() {
        return None;
    }
    Some(match spec.parse::<u32>() {
        Ok(n) => CardRef::Index(n),
        Err(_) => CardRef::Id(spec.to_string()),
    })
}

#[derive(Debug, PartialEq, Eq)]
enum CardRef {
    Index(u32),
    Id(String),
}

impl Mixer {
    /// `snd_mixer_attach(handle, card)` + `snd_mixer_load`.
    pub fn attach(card: &str) -> io::Result<Self> {
        let invalid = || io::Error::new(io::ErrorKind::NotFound, format!("no such card: {card}"));
        match parse_card(card).ok_or_else(invalid)? {
            CardRef::Index(n) => Ok(Self {
                fd: linux::open(&format!("/dev/snd/controlC{n}"), libc::O_RDWR)?,
            }),
            CardRef::Id(id) => {
                for n in 0..32 {
                    let Ok(fd) = linux::open(&format!("/dev/snd/controlC{n}"), libc::O_RDWR) else {
                        continue;
                    };
                    let mut info: CardInfo = zeroed();
                    if linux::ioctl_ptr(&fd, SNDRV_CTL_IOCTL_CARD_INFO, &mut info).is_ok()
                        && c_str(&info.id) == id
                    {
                        return Ok(Self { fd });
                    }
                }
                Err(invalid())
            }
        }
    }

    /// `snd_mixer_find_selem` for `name`, `index`.
    // `long` is 32-bit on ARM: the casts are not no-ops there.
    #[allow(clippy::unnecessary_cast)]
    pub fn find_selem(&self, name: &str, index: u32) -> Option<SimpleElement> {
        for suffix in [" Playback Volume", " Volume"] {
            let mut info: ElemInfo = zeroed();
            info.id.iface = SNDRV_CTL_ELEM_IFACE_MIXER;
            copy_name(&mut info.id.name, &format!("{name}{suffix}"));
            info.id.index = index;
            if linux::ioctl_ptr(&self.fd, SNDRV_CTL_IOCTL_ELEM_INFO, &mut info).is_err() {
                continue;
            }
            if info.type_ != SNDRV_CTL_ELEM_TYPE_INTEGER || info.count == 0 {
                continue;
            }
            let channels = (info.count as usize).min(128);
            let mut elem = SimpleElement {
                id: info.id,
                min: info.value.min as i64,
                max: info.value.max as i64,
                vol: vec![0; channels],
            };
            // load: cache the current values
            let mut v: ElemValue = zeroed();
            v.id = elem.id;
            if linux::ioctl_ptr(&self.fd, SNDRV_CTL_IOCTL_ELEM_READ, &mut v).is_ok() {
                for (c, slot) in elem.vol.iter_mut().enumerate() {
                    *slot = v.value.integer[c] as i64;
                }
            }
            return Some(elem);
        }
        None
    }

    /// `snd_mixer_selem_set_playback_volume(elem, channel, value)`.
    #[allow(clippy::unnecessary_cast)]
    pub fn set_playback_volume(
        &self,
        elem: &mut SimpleElement,
        channel: u32,
        value: i64,
    ) -> io::Result<()> {
        if channel as usize >= elem.vol.len() {
            return Ok(());
        }
        if value < elem.min || value > elem.max {
            return Ok(());
        }
        if value == elem.vol[channel as usize] {
            return Ok(());
        }
        elem.vol[channel as usize] = value;
        let mut v: ElemValue = zeroed();
        v.id = elem.id;
        for (c, &val) in elem.vol.iter().enumerate() {
            v.value.integer[c] = val as libc::c_long;
        }
        linux::ioctl_ptr(&self.fd, SNDRV_CTL_IOCTL_ELEM_WRITE, &mut v).map(|_| ())
    }
}

/// A simple mixer element (`snd_mixer_elem_t`) with alsa-lib's value
/// cache.
#[derive(Clone)]
pub struct SimpleElement {
    id: ElemId,
    min: i64,
    max: i64,
    vol: Vec<i64>,
}

impl SimpleElement {
    /// `snd_mixer_selem_get_playback_volume_range`.
    pub fn get_playback_volume_range(&self) -> (i64, i64) {
        (self.min, self.max)
    }

    /// `snd_mixer_selem_get_playback_volume` (cached value).
    pub fn get_playback_volume(&self, channel: u32) -> io::Result<i64> {
        self.vol
            .get(channel as usize)
            .copied()
            .ok_or_else(|| io::Error::from_raw_os_error(libc::EINVAL))
    }

    /// The control's name.
    pub fn name(&self) -> &str {
        c_str(&self.id.name)
    }

    /// An element not backed by a device (tests of the volume math).
    pub fn detached(min: i64, max: i64, values: &[i64]) -> Self {
        let mut id: ElemId = zeroed();
        copy_name(&mut id.name, "Test Playback Volume");
        Self {
            id,
            min,
            max,
            vol: values.to_vec(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kernel_struct_layouts() {
        assert_eq!(size_of::<ElemId>(), 64);
        assert_eq!(size_of::<ElemInfo>(), 272);
        assert_eq!(size_of::<CardInfo>(), 376);
        let wide = size_of::<libc::c_long>() == 8;
        assert_eq!(size_of::<ElemValue>(), if wide { 1224 } else { 712 });
        assert_eq!(SNDRV_CTL_IOCTL_ELEM_INFO, 0xC110_5511);
        assert_eq!(SNDRV_CTL_IOCTL_CARD_INFO, 0x8178_5501);
        if wide {
            assert_eq!(SNDRV_CTL_IOCTL_ELEM_READ, 0xC4C8_5512);
            assert_eq!(SNDRV_CTL_IOCTL_ELEM_WRITE, 0xC4C8_5513);
        } else {
            assert_eq!(SNDRV_CTL_IOCTL_ELEM_READ, 0xC2C8_5512);
        }
    }

    #[test]
    fn card_names() {
        assert_eq!(parse_card("default"), Some(CardRef::Index(0)));
        assert_eq!(parse_card("hw:1"), Some(CardRef::Index(1)));
        assert_eq!(parse_card("plughw:2,0"), Some(CardRef::Index(2)));
        assert_eq!(
            parse_card("hw:CARD=Headphones,DEV=0"),
            Some(CardRef::Id("Headphones".into()))
        );
        assert_eq!(
            parse_card("sysdefault:vc4hdmi"),
            Some(CardRef::Id("vc4hdmi".into()))
        );
        assert_eq!(parse_card("hw:"), None);
    }

    #[test]
    fn detached_element_cache() {
        let e = SimpleElement::detached(-50, 100, &[10, 20]);
        assert_eq!(e.get_playback_volume_range(), (-50, 100));
        assert_eq!(e.get_playback_volume(SCHN_MONO).unwrap(), 10);
        assert_eq!(e.get_playback_volume(SCHN_FRONT_RIGHT).unwrap(), 20);
        assert!(e.get_playback_volume(2).is_err());
        assert_eq!(e.name(), "Test Playback Volume");
    }
}
