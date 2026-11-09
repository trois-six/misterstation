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
//!   that cache: alsa-lib only refreshes it in `snd_mixer_handle_events`
//!   ([`Mixer::handle_events`]), from the control events the mixer
//!   subscribes to when it is loaded (ES never calls it, so changes made by
//!   other programs are not seen there until `VolumeControl` is
//!   re-initialized; Batocera calls it before each reading);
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
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd};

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

/// `struct snd_ctl_elem_list`.
#[repr(C)]
#[derive(Clone, Copy)]
struct ElemList {
    offset: u32,
    space: u32,
    used: u32,
    count: u32,
    pids: *mut ElemId,
    reserved: [u8; 50],
}

/// `struct snd_ctl_event` of an element event (`type` 0: the union's
/// `elem` member, its largest).
#[repr(C)]
#[derive(Clone, Copy)]
struct CtlEvent {
    type_: i32,
    mask: u32,
    id: ElemId,
}

/// `SNDRV_CTL_EVENT_ELEM`.
const SNDRV_CTL_EVENT_ELEM: i32 = 0;
/// `SNDRV_CTL_EVENT_MASK_VALUE`.
const SNDRV_CTL_EVENT_MASK_VALUE: u32 = 1 << 0;
/// `SNDRV_CTL_EVENT_MASK_REMOVE`.
const SNDRV_CTL_EVENT_MASK_REMOVE: u32 = !0;

/// `SNDRV_CTL_ELEM_ACCESS_INACTIVE`.
const SNDRV_CTL_ELEM_ACCESS_INACTIVE: u32 = 1 << 8;

const SNDRV_CTL_IOCTL_CARD_INFO: u32 = ior::<CardInfo>(b'U', 0x01);
const SNDRV_CTL_IOCTL_ELEM_LIST: u32 = iowr::<ElemList>(b'U', 0x10);
const SNDRV_CTL_IOCTL_ELEM_INFO: u32 = iowr::<ElemInfo>(b'U', 0x11);
const SNDRV_CTL_IOCTL_ELEM_READ: u32 = iowr::<ElemValue>(b'U', 0x12);
const SNDRV_CTL_IOCTL_ELEM_WRITE: u32 = iowr::<ElemValue>(b'U', 0x13);
const SNDRV_CTL_IOCTL_SUBSCRIBE_EVENTS: u32 = iowr::<libc::c_int>(b'U', 0x16);

/// Whether an element event concerns the element `id`: a value change or
/// its removal.
fn event_changes(ev: &CtlEvent, id: Option<&ElemId>) -> bool {
    if ev.type_ != SNDRV_CTL_EVENT_ELEM
        || (ev.mask != SNDRV_CTL_EVENT_MASK_REMOVE && ev.mask & SNDRV_CTL_EVENT_MASK_VALUE == 0)
    {
        return false;
    }
    match id {
        None => true,
        Some(id) if id.numid != 0 && ev.id.numid != 0 => id.numid == ev.id.numid,
        Some(id) => {
            id.iface == ev.id.iface
                && id.index == ev.id.index
                && c_str(&id.name) == c_str(&ev.id.name)
        }
    }
}

/// Reads the pending control events of a non-blocking descriptor (none
/// left afterwards), calling `f` for each.
fn read_events(fd: BorrowedFd<'_>, mut f: impl FnMut(&CtlEvent)) -> io::Result<()> {
    let mut events = [zeroed::<CtlEvent>(); 16];
    loop {
        // SAFETY: reads into a valid buffer of its byte size.
        let n = unsafe {
            libc::read(
                fd.as_raw_fd(),
                events.as_mut_ptr().cast(),
                size_of_val(&events),
            )
        };
        if n < 0 {
            let e = io::Error::last_os_error();
            return match e.kind() {
                io::ErrorKind::WouldBlock => Ok(()),
                io::ErrorKind::Interrupted => continue,
                _ => Err(e),
            };
        }
        let count = n as usize / size_of::<CtlEvent>();
        if count == 0 {
            return Ok(());
        }
        events[..count].iter().for_each(&mut f);
    }
}

/// Drains the control events of a mixer's descriptor (see
/// [`Mixer::try_clone_fd`]): true when one changed or removed an element's
/// value, whichever element.
pub fn drain_events(fd: BorrowedFd<'_>) -> io::Result<bool> {
    let mut changed = false;
    read_events(fd, |ev| changed |= event_changes(ev, None))?;
    Ok(changed)
}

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
            CardRef::Index(n) => Ok(Self::loaded(linux::open(
                &format!("/dev/snd/controlC{n}"),
                libc::O_RDWR | libc::O_NONBLOCK,
            )?)),
            CardRef::Id(id) => {
                for n in 0..32 {
                    let Ok(fd) = linux::open(
                        &format!("/dev/snd/controlC{n}"),
                        libc::O_RDWR | libc::O_NONBLOCK,
                    ) else {
                        continue;
                    };
                    let mut info: CardInfo = zeroed();
                    if linux::ioctl_ptr(&fd, SNDRV_CTL_IOCTL_CARD_INFO, &mut info).is_ok()
                        && c_str(&info.id) == id
                    {
                        return Ok(Self::loaded(fd));
                    }
                }
                Err(invalid())
            }
        }
    }

    /// `snd_mixer_load`'s `snd_ctl_subscribe_events(ctl, 1)`: the control
    /// events [`handle_events`](Self::handle_events) reads (the descriptor
    /// is non-blocking, so reading never waits; the ioctls do not care).
    fn loaded(fd: OwnedFd) -> Self {
        let mut on: libc::c_int = 1;
        if let Err(e) = linux::ioctl_ptr(&fd, SNDRV_CTL_IOCTL_SUBSCRIBE_EVENTS, &mut on) {
            log::debug!("ALSA control: cannot subscribe to events: {e}");
        }
        Self { fd }
    }

    /// `snd_mixer_handle_events` for `elem`: reads the pending control
    /// events and, when one changed the element's value, reloads its
    /// cached values.
    pub fn handle_events(&self, elem: &mut SimpleElement) -> io::Result<()> {
        let mut changed = false;
        read_events(self.fd.as_fd(), |ev| {
            changed |= event_changes(ev, Some(&elem.id));
        })?;
        if changed {
            self.reload(elem)?;
        }
        Ok(())
    }

    /// Reads `elem`'s current values into its cache (alsa-lib's
    /// `selem_read` after a value event).
    #[allow(clippy::unnecessary_cast)]
    pub fn reload(&self, elem: &mut SimpleElement) -> io::Result<()> {
        let mut v: ElemValue = zeroed();
        v.id = elem.id;
        linux::ioctl_ptr(&self.fd, SNDRV_CTL_IOCTL_ELEM_READ, &mut v)?;
        for (c, slot) in elem.vol.iter_mut().enumerate() {
            *slot = v.value.integer[c] as i64;
        }
        Ok(())
    }

    /// A second descriptor of the mixer (`dup`): it shares the event queue,
    /// for a wait on the mixer's events ([`drain_events`]).
    pub fn try_clone_fd(&self) -> io::Result<OwnedFd> {
        self.fd.try_clone()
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

    /// The names of the active simple elements that have a playback
    /// volume, in alsa-lib's element order: what Batocera's
    /// `VolumeControl` walks with `snd_mixer_first_elem` /
    /// `snd_mixer_elem_next`, keeping the elements for which
    /// `snd_mixer_selem_has_playback_volume` and `snd_mixer_selem_is_active`
    /// hold. One `ELEM_LIST` and one `ELEM_INFO` per volume control.
    pub fn playback_volume_elements(&self) -> Vec<String> {
        let mut list: ElemList = zeroed();
        if linux::ioctl_ptr(&self.fd, SNDRV_CTL_IOCTL_ELEM_LIST, &mut list).is_err() {
            return Vec::new();
        }
        let mut ids: Vec<ElemId> = vec![zeroed(); list.count as usize];
        list.space = list.count;
        list.pids = ids.as_mut_ptr();
        if linux::ioctl_ptr(&self.fd, SNDRV_CTL_IOCTL_ELEM_LIST, &mut list).is_err() {
            return Vec::new();
        }
        ids.truncate(list.used as usize);

        let mut elements: Vec<(String, u32)> = Vec::new();
        for id in &ids {
            if id.iface != SNDRV_CTL_ELEM_IFACE_MIXER {
                continue;
            }
            let Some(base) = playback_volume_base(c_str(&id.name)) else {
                continue;
            };
            let mut info: ElemInfo = zeroed();
            info.id = *id;
            if linux::ioctl_ptr(&self.fd, SNDRV_CTL_IOCTL_ELEM_INFO, &mut info).is_err()
                || info.type_ != SNDRV_CTL_ELEM_TYPE_INTEGER
                || info.access & SNDRV_CTL_ELEM_ACCESS_INACTIVE != 0
            {
                continue;
            }
            let element = (base.to_owned(), id.index);
            if !elements.contains(&element) {
                elements.push(element);
            }
        }
        sort_simple_elements(&mut elements);
        elements.into_iter().map(|(name, _)| name).collect()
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

/// The simple element of a playback volume control (`"<Name> Playback
/// Volume"`, or the global `"<Name> Volume"`), as alsa-lib's "none"
/// abstraction names it.
fn playback_volume_base(control: &str) -> Option<&str> {
    if let Some(base) = control.strip_suffix(" Playback Volume") {
        return Some(base);
    }
    if control.ends_with(" Capture Volume") {
        return None;
    }
    control.strip_suffix(" Volume")
}

/// alsa-lib's `MIXER_COMPARE_WEIGHT_NOT_FOUND`.
const WEIGHT_NOT_FOUND: i64 = 1_000_000_000;

/// `compare_mixer_priority_lookup`: the 1-based weight of the first
/// `names` entry `name` starts with (consumed, with one following space).
fn priority_lookup(name: &mut &str, names: &[&str], coef: i64) -> i64 {
    for (i, n) in names.iter().enumerate() {
        if let Some(rest) = name.strip_prefix(n) {
            *name = rest.strip_prefix(' ').unwrap_or(rest);
            return i as i64 * coef + 1;
        }
    }
    WEIGHT_NOT_FOUND
}

/// alsa-lib's `get_compare_weight` (`simple_none.c`): well-known names
/// first (Master, Headphone, Speaker, ..., PCM...), then the others.
fn compare_weight(name: &str, idx: u32) -> i64 {
    const NAMES: &[&str] = &[
        "Master",
        "Headphone",
        "Speaker",
        "Tone",
        "Bass",
        "Treble",
        "3D Control",
        "PCM",
        "Front",
        "Surround",
        "Center",
        "LFE",
        "Side",
        "Synth",
        "FM",
        "Wave",
        "Music",
        "DSP",
        "Line",
        "CD",
        "Mic",
        "Video",
        "Zoom Video",
        "Phone",
        "I2S",
        "IEC958",
        "PC Speaker",
        "Beep",
        "Aux",
        "Mono",
        "Playback",
        "Capture",
        "Mix",
    ];
    const NAMES1: &[&str] = &["-"];
    const NAMES2: &[&str] = &[
        "Mono", "Digital", "Switch", "Depth", "Wide", "Space", "Level", "Center",
    ];

    let mut name = name;
    let mut res = priority_lookup(&mut name, NAMES, 1_000_000);
    if res == WEIGHT_NOT_FOUND {
        return WEIGHT_NOT_FOUND;
    }
    if !name.is_empty() {
        // the last word, and the one before it
        let bytes = name.as_bytes();
        let mut i = bytes.len() - 1;
        while i != 0 && bytes[i] != b' ' {
            i -= 1;
        }
        while i != 0 && bytes[i] == b' ' {
            i -= 1;
        }
        if i != 0 {
            while i != 0 && bytes[i] != b' ' {
                i -= 1;
            }
            let mut rest = &name[i..];
            let res1 = priority_lookup(&mut rest, NAMES1, 200);
            if res1 == WEIGHT_NOT_FOUND {
                return res;
            }
            res += res1;
            name = rest;
        } else {
            name = &name[i..];
        }
        let res1 = priority_lookup(&mut name, NAMES2, 20);
        if res1 == WEIGHT_NOT_FOUND {
            return res;
        }
    }
    res + i64::from(idx)
}

/// alsa-lib's simple element order: weight, then name, then index.
fn sort_simple_elements(elements: &mut [(String, u32)]) {
    elements.sort_by(|(a, ai), (b, bi)| {
        compare_weight(a, *ai)
            .cmp(&compare_weight(b, *bi))
            .then_with(|| a.cmp(b))
            .then_with(|| ai.cmp(bi))
    });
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
    fn control_events() {
        assert_eq!(size_of::<CtlEvent>(), 72);
        assert_eq!(SNDRV_CTL_IOCTL_SUBSCRIBE_EVENTS, 0xC004_5516);
        let elem = SimpleElement::detached(0, 100, &[50, 50]);
        let mut ev: CtlEvent = zeroed();
        ev.mask = SNDRV_CTL_EVENT_MASK_VALUE;
        ev.id = elem.id;
        assert!(event_changes(&ev, Some(&elem.id)));
        assert!(event_changes(&ev, None));
        // another element, by name or by number
        copy_name(&mut ev.id.name, "PCM Playback Volume");
        assert!(!event_changes(&ev, Some(&elem.id)));
        assert!(event_changes(&ev, None));
        let mut numbered = elem.id;
        numbered.numid = 4;
        ev.id.numid = 4;
        assert!(event_changes(&ev, Some(&numbered)));
        ev.id.numid = 5;
        assert!(!event_changes(&ev, Some(&numbered)));
        // info or TLV changes are not value changes; a removal is
        ev.id = elem.id;
        ev.mask = 1 << 1;
        assert!(!event_changes(&ev, Some(&elem.id)));
        ev.mask = SNDRV_CTL_EVENT_MASK_REMOVE;
        assert!(event_changes(&ev, Some(&elem.id)));
        ev.type_ = 1;
        assert!(!event_changes(&ev, None));
    }

    #[test]
    fn events_are_drained_from_a_descriptor() {
        // a pipe stands for the control device: two events, the second one
        // a value change, then nothing (non-blocking)
        let mut fds = [0; 2];
        assert_eq!(
            // SAFETY: valid array of two descriptors.
            unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_NONBLOCK | libc::O_CLOEXEC) },
            0
        );
        // SAFETY: fresh descriptors we own.
        let (rx, tx) = unsafe {
            use std::os::fd::FromRawFd;
            (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1]))
        };
        let mut evs = [zeroed::<CtlEvent>(); 2];
        evs[0].mask = 1 << 1;
        evs[1].mask = SNDRV_CTL_EVENT_MASK_VALUE;
        // SAFETY: writes the events' bytes.
        let n = unsafe { libc::write(tx.as_raw_fd(), evs.as_ptr().cast(), size_of_val(&evs)) };
        assert_eq!(n as usize, size_of_val(&evs));
        assert!(drain_events(rx.as_fd()).unwrap());
        assert!(!drain_events(rx.as_fd()).unwrap());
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
    fn playback_volume_controls() {
        assert_eq!(
            playback_volume_base("Master Playback Volume"),
            Some("Master")
        );
        assert_eq!(playback_volume_base("Digital Volume"), Some("Digital"));
        assert_eq!(playback_volume_base("Mic Capture Volume"), None);
        assert_eq!(playback_volume_base("Master Playback Switch"), None);
    }

    #[test]
    fn simple_elements_in_alsa_lib_order() {
        let mut e: Vec<(String, u32)> = [
            ("Zeta", 0),
            ("PCM", 1),
            ("Speaker", 0),
            ("Alpha", 0),
            ("PCM", 0),
            ("Master Mono", 0),
            ("Master", 0),
            ("Headphone", 0),
        ]
        .iter()
        .map(|(n, i)| ((*n).to_owned(), *i))
        .collect();
        sort_simple_elements(&mut e);
        let names: Vec<String> = e.iter().map(|(n, i)| format!("{n},{i}")).collect();
        assert_eq!(
            names,
            [
                "Master,0",
                "Master Mono,0",
                "Headphone,0",
                "Speaker,0",
                "PCM,0",
                "PCM,1",
                "Alpha,0",
                "Zeta,0"
            ]
        );
        assert_eq!(compare_weight("Master", 0), 1);
        assert_eq!(compare_weight("PCM", 2), 7_000_003);
        // a second word not in the table: the index is not added
        assert_eq!(compare_weight("Master Front", 3), 1);
        assert_eq!(compare_weight("Unknown", 0), WEIGHT_NOT_FOUND);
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
