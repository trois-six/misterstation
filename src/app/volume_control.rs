//! Port of `es-app/src/VolumeControl.{h,cpp}`: the system volume, as a
//! 0-100 percentage, for the "SYSTEM VOLUME" slider and the video player.
//!
//! The singleton (`VolumeControl::getInstance()`, created on first use and
//! never destroyed) is process-wide state behind the module functions
//! [`init`], [`deinit`], [`get_volume`], [`set_volume`].
//!
//! Linux (ES's `__linux__` branch): the ALSA simple mixer element named by
//! the `AudioDevice` setting, index 0, of the card named by `AudioCard`,
//! through [`crate::core::audio::alsa_ctl`] (kernel control ioctls,
//! alsa-lib's simple-mixer semantics, including its value cache). When
//! that element is missing, Batocera's fallback (AU10) takes the first
//! active element with a playback volume, in alsa-lib's order. The
//! Windows branch is not ported; elsewhere there is no mixer and the volume
//! reads 0, like ES on a mixer that failed to open.
//!
//! MiSTer (not in ES): the volume heard is Main_MiSTer's master volume,
//! which attenuates the core and Linux audio together in the FPGA
//! (`audio_out.sv`: arithmetic shift right by the attenuation, 6 dB per
//! step; bit 4 mutes). Main accepts `volume <0-7>` (level 7 = attenuation
//! 0, loudest), `volume mute` and `volume unmute` on `/dev/MiSTer_cmd` and
//! stores its state in `/media/fat/config/Volume.dat` (one byte,
//! `vol_att & 0x17`). On a MiSTer the ALSA mixer is not used (the only ALSA
//! card there is `snd-dummy`) and the percentage maps to Main's 8 levels:
//!
//! * 0 % is `volume mute`;
//! * 1-100 % is level `ceil(p * 8 / 100) - 1` (1-12 % -> 0, ...,
//!   88-100 % -> 7), sent as `volume <level>` then `volume unmute`;
//! * reading gives 0 when muted, else `(level + 1) * 100 / 8` rounded down
//!   (12, 25, 37, 50, 62, 75, 87, 100), which maps back to the same level.
//!
//! Like alsa-lib's cache, the MiSTer state is read when the control is
//! initialized and then tracked from what is sent; only changes are sent
//! (each command pops Main's volume OSD).
//!
//! Batocera (P5): its volume box shows changes made outside the frontend
//! (other programs, Main_MiSTer's volume keys), which it notices by reading
//! the mixer every 40 ms, `snd_mixer_handle_events` first. Here
//! [`get_volume`] handles the mixer's pending events the same way, and
//! while the window's volume box is on ([`watch_changes`]) the main loop's
//! wait watches the changes (`core::wait_fds`), with no timer:
//!
//! * ALSA: the mixer's control events (a second descriptor of the mixer,
//!   sharing its event queue);
//! * MiSTer: an inotify watch on `Volume.dat`'s folder, for the file Main
//!   saves (a temporary file renamed over it) one second after the last
//!   volume change it got. Until one second after a command of ours, the
//!   file cannot include it yet and is not read (Main saves again after
//!   it).
//!
//! A change seen this way updates the cached volume and is reported to the
//! volume box like [`set_volume`]'s.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use log::{debug, error, info};

use crate::app::mister::command::{Command, CommandWriter, Volume};
use crate::app::mister::framebuffer;
use crate::core::settings;
use crate::core::test_lock;

#[cfg(target_os = "linux")]
use crate::core::audio::alsa_ctl::{
    self, Mixer, SCHN_FRONT_LEFT, SCHN_FRONT_RIGHT, SCHN_MONO, SimpleElement,
};
#[cfg(target_os = "linux")]
use crate::core::wait_fds::{self, Seen, Watch};

/// Main_MiSTer's saved master volume (`FileSaveConfig("Volume.dat")`).
const MISTER_VOLUME_DAT: &str = "config/Volume.dat";

/// The file name of [`MISTER_VOLUME_DAT`].
#[cfg(target_os = "linux")]
const VOLUME_DAT_NAME: &str = "Volume.dat";

/// How long after a volume change Main_MiSTer saves `Volume.dat`
/// (`set_volume`: `vol_set_timeout = GetTimer(1000)`, then `save_volume`).
#[cfg(target_os = "linux")]
const MAIN_VOLUME_SAVE_DELAY: std::time::Duration = std::time::Duration::from_millis(1000);

/// Main_MiSTer's master volume as MiSTerStation knows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MisterVolume {
    /// 0 (quietest) to 7 (loudest): `7 - (vol_att & 7)`.
    pub level: u8,
    /// `vol_att & 0x10`.
    pub muted: bool,
}

impl MisterVolume {
    /// From Main's `vol_att` byte (`Volume.dat`).
    pub fn from_vol_att(vol_att: u8) -> Self {
        Self {
            level: 7 - (vol_att & 7),
            muted: vol_att & 0x10 != 0,
        }
    }

    /// The percentage shown by ES.
    pub fn to_percent(self) -> i32 {
        if self.muted {
            0
        } else {
            (self.level as i32 + 1) * 100 / 8
        }
    }

    /// The state a percentage (already clamped to 0-100) asks for; the
    /// level is kept when muting.
    pub fn from_percent(self, volume: i32) -> Self {
        if volume <= 0 {
            Self {
                muted: true,
                ..self
            }
        } else {
            Self {
                level: ((volume * 8 + 99) / 100 - 1) as u8,
                muted: false,
            }
        }
    }

    /// The commands that take Main from `self` to `target`.
    pub fn commands_to(self, target: Self) -> Vec<Command> {
        let mut cmds = Vec::new();
        if target.muted {
            if !self.muted {
                cmds.push(Command::Volume(Volume::Mute));
            }
            return cmds;
        }
        if target.level != self.level {
            cmds.push(Command::Volume(Volume::Level(target.level)));
        }
        if self.muted {
            cmds.push(Command::Volume(Volume::Unmute));
        }
        cmds
    }
}

/// `class VolumeControl`.
struct VolumeControl {
    #[cfg(target_os = "linux")]
    mixer_handle: Option<Mixer>,
    #[cfg(target_os = "linux")]
    mixer_elem: Option<SimpleElement>,
    /// `mixerCard` / `mixerName` / `mixerIndex`.
    mixer_card: String,
    mixer_name: String,
    mixer_index: u32,
    /// Main_MiSTer's volume, when running on a MiSTer.
    mister: Option<MisterVolume>,
    /// When the last command was sent to Main_MiSTer.
    mister_sent_at: Option<Instant>,
    original_volume: i32,
    internal_volume: i32,
    /// [`watch_changes`]: the changes made outside are watched.
    watch_wanted: bool,
    /// The watch of the mixer's events or of `Volume.dat`.
    #[cfg(target_os = "linux")]
    watch: Option<Watch>,
}

/// `VolumeControl::sInstance` / the static `sharedInstance`.
static INSTANCE: Mutex<Option<VolumeControl>> = Mutex::new(None);

fn instance() -> MutexGuard<'static, Option<VolumeControl>> {
    INSTANCE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `getInstance()->f()`: creates the instance on first use (`init()` and
/// the original volume), then runs `f`.
fn with<R>(f: impl FnOnce(&mut VolumeControl) -> R) -> R {
    let mut guard = instance();
    let vc = guard.get_or_insert_with(VolumeControl::new);
    f(vc)
}

/// Creates the singleton if needed (`VolumeControl::getInstance()`).
pub fn get_instance() {
    with(|_| ());
}

/// `init`: opens the mixer.
pub fn init() {
    test_lock::assert_held("volume_control::init");
    with(VolumeControl::init);
}

/// `deinit`: closes the mixer.
pub fn deinit() {
    test_lock::assert_held("volume_control::deinit");
    with(VolumeControl::deinit);
}

/// `getVolume`: 0-100.
pub fn get_volume() -> i32 {
    with(|vc| vc.get_volume())
}

/// `setVolume`: 0-100 (clamped).
///
/// Batocera (P5): a change of the volume read back is reported to the
/// window's volume box, which Batocera notices by reading the mixer every
/// 40 ms; here the two reads (alsa-lib's cached values, or the MiSTer
/// state kept in memory) happen only when the volume is set.
pub fn set_volume(volume: i32) {
    test_lock::assert_held("volume_control::set_volume");
    let changed = with(|vc| {
        let before = vc.get_volume();
        vc.set_volume(volume);
        let after = vc.get_volume();
        (before != after).then_some(after)
    });
    if let Some(after) = changed {
        crate::core::components::volume_info_component::notify_volume_changed(after);
    }
}

/// Batocera (P5): watches the volume changes made outside MiSTerStation
/// while `on` (the window's volume box is on) and reports them to the box
/// (see the module docs). The watch follows [`init`] / [`deinit`]. Creates
/// the control (opening the mixer) when needed.
pub fn watch_changes(on: bool) {
    test_lock::assert_held("volume_control::watch_changes");
    with(|vc| {
        vc.watch_wanted = on;
        if on {
            vc.start_watch();
        } else {
            vc.stop_watch();
        }
    });
}

/// The watch's callback (UI thread, at the start of a frame): reports the
/// volume when it changed.
#[cfg(target_os = "linux")]
fn on_watch_event(failed: bool) {
    let changed = with(|vc| vc.external_change(failed));
    if let Some(volume) = changed {
        crate::core::components::volume_info_component::notify_volume_changed(volume);
    }
}

/// The watch's filter on the mixer's descriptor: a value changed.
#[cfg(target_os = "linux")]
fn mixer_filter(fd: std::os::fd::BorrowedFd<'_>) -> Seen {
    match alsa_ctl::drain_events(fd) {
        Ok(true) => Seen::Changed,
        Ok(false) => Seen::Nothing,
        Err(e) => {
            error!("VolumeControl: mixer events: {e}");
            Seen::Failed
        }
    }
}

/// The watch's filter on the inotify descriptor: `Volume.dat` saved.
#[cfg(target_os = "linux")]
fn volume_dat_filter(fd: std::os::fd::BorrowedFd<'_>) -> Seen {
    use std::os::fd::AsRawFd;
    // inotify events are 4-byte aligned
    let mut buf = [0u32; 1024];
    let mut seen = Seen::Nothing;
    loop {
        // SAFETY: reads into a valid buffer of its byte size.
        let n = unsafe { libc::read(fd.as_raw_fd(), buf.as_mut_ptr().cast(), size_of_val(&buf)) };
        if n < 0 {
            let e = std::io::Error::last_os_error();
            match e.kind() {
                std::io::ErrorKind::WouldBlock => return seen,
                std::io::ErrorKind::Interrupted => continue,
                _ => {
                    error!("VolumeControl: Volume.dat watch: {e}");
                    return Seen::Failed;
                }
            }
        }
        if n == 0 {
            return seen;
        }
        // SAFETY: the first `n` bytes of the u32 buffer the kernel filled.
        let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), n as usize) };
        match inotify_seen(bytes, VOLUME_DAT_NAME) {
            Seen::Failed => return Seen::Failed,
            Seen::Changed => seen = Seen::Changed,
            Seen::Nothing => {}
        }
    }
}

/// What a buffer of inotify events says about the file `name`: written or
/// moved there (or events lost: `IN_Q_OVERFLOW`), or the watch gone
/// (`IN_IGNORED`: the folder was removed or unmounted).
#[cfg(target_os = "linux")]
fn inotify_seen(mut bytes: &[u8], name: &str) -> Seen {
    let u32_at = |b: &[u8], at: usize| u32::from_ne_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    let mut seen = Seen::Nothing;
    // struct inotify_event: wd, mask, cookie, len, name[len] (NUL-padded)
    while bytes.len() >= 16 {
        let mask = u32_at(bytes, 4);
        let end = (16 + u32_at(bytes, 12) as usize).min(bytes.len());
        let event_name = &bytes[16..end];
        let event_name = &event_name[..event_name
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(event_name.len())];
        if mask & libc::IN_IGNORED != 0 {
            return Seen::Failed;
        }
        if mask & libc::IN_Q_OVERFLOW != 0 || event_name == name.as_bytes() {
            seen = Seen::Changed;
        }
        bytes = &bytes[end..];
    }
    seen
}

/// An inotify descriptor watching the files written or moved into the
/// folder of `path`.
#[cfg(target_os = "linux")]
fn watch_folder_of(path: &std::path::Path) -> std::io::Result<std::os::fd::OwnedFd> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    let dir = path.parent().unwrap_or(std::path::Path::new("."));
    let dir = std::ffi::CString::new(dir.as_os_str().as_bytes())
        .map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
    // SAFETY: plain syscall; the result is checked.
    let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: a fresh descriptor nothing else owns.
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    // SAFETY: a valid descriptor and a NUL-terminated path.
    let wd = unsafe {
        libc::inotify_add_watch(
            fd.as_raw_fd(),
            dir.as_ptr(),
            libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO,
        )
    };
    if wd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(fd)
}

/// Main_MiSTer's `Volume.dat`: Main keeps its config under its root
/// folder, which is the USB drive when `device.bin` selects USB storage.
fn mister_volume_path() -> std::path::PathBuf {
    #[cfg(feature = "mister-system")]
    {
        crate::app::mister::system::main_root_dir(&crate::app::mister::system::Roots::system())
            .join(MISTER_VOLUME_DAT)
    }
    #[cfg(not(feature = "mister-system"))]
    {
        std::path::Path::new(crate::app::mister::paths::MEDIA_FAT).join(MISTER_VOLUME_DAT)
    }
}

/// Main's state saved in `path`.
fn read_mister_volume(path: &std::path::Path) -> MisterVolume {
    // Main's default vol_att is 0 (loudest, not muted)
    let vol_att = std::fs::read(path)
        .ok()
        .and_then(|b| b.first().copied())
        .unwrap_or(0);
    MisterVolume::from_vol_att(vol_att)
}

/// The system volume at startup (`originalVolume`; ES never restores it).
pub fn original_volume() -> i32 {
    with(|vc| vc.original_volume)
}

/// `rawVolume -> 0-100` of `getVolume`.
pub fn raw_to_percent(raw_volume: i64, min_volume: i64, max_volume: i64) -> i32 {
    let mut volume = 0;
    //worked. bring into range 0-100
    let raw_volume = raw_volume - min_volume;
    if raw_volume > 0 {
        // ES: (rawVolume * 100.0) / (maxVolume - minVolume) + 0.5, truncated
        // to int. ES bug fixed: an empty range divides by zero (infinity),
        // whose conversion to int is undefined behavior in ES; Rust's
        // conversion saturates, then the caller clamps to 100.
        volume = ((raw_volume as f64 * 100.0) / (max_volume - min_volume) as f64 + 0.5) as i32;
    }
    //else volume = 0;
    volume
}

/// `0-100 -> rawVolume` of `setVolume` (C `long` integer arithmetic).
pub fn percent_to_raw(volume: i32, min_volume: i64, max_volume: i64) -> i64 {
    //ok. bring into minVolume-maxVolume range and set
    (volume as i64 * (max_volume - min_volume) / 100) + min_volume
}

/// Clamps to 0-100.
fn clamp_percent(volume: i32) -> i32 {
    //clamp to 0-100 range
    volume.clamp(0, 100)
}

impl VolumeControl {
    fn new() -> Self {
        let mut vc = Self {
            #[cfg(target_os = "linux")]
            mixer_handle: None,
            #[cfg(target_os = "linux")]
            mixer_elem: None,
            // ES: "Master" (not a Raspberry Pi / Vero4K build), "default"
            mixer_card: "default".to_string(),
            mixer_name: "Master".to_string(),
            mixer_index: 0,
            mister: None,
            mister_sent_at: None,
            original_volume: 0,
            internal_volume: 0,
            watch_wanted: false,
            #[cfg(target_os = "linux")]
            watch: None,
        };
        vc.init();

        //get original volume levels for system
        vc.original_volume = vc.get_volume();
        vc
    }

    fn init(&mut self) {
        //initialize audio mixer interface
        if framebuffer::is_mister() {
            if self.mister.is_none() {
                self.mister = Some(read_mister_volume(&mister_volume_path()));
                debug!("VolumeControl::init() - Using Main_MiSTer volume");
            }
            if self.watch_wanted {
                self.start_watch();
            }
            return;
        }
        #[cfg(target_os = "linux")]
        {
            //try to open mixer device
            if self.mixer_handle.is_none() {
                // Allow users to override the AudioCard and MixerName in es_settings.cfg
                self.mixer_card = settings::get_string("AudioCard");
                self.mixer_name = settings::get_string("AudioDevice");

                //open mixer
                debug!("VolumeControl::init() - Opened ALSA mixer");
                //ok. attach to defualt card
                match Mixer::attach(&self.mixer_card) {
                    Ok(mixer) => {
                        debug!("VolumeControl::init() - Attached to default card");
                        //ok. register simple element class
                        debug!("VolumeControl::init() - Registered simple element class");
                        //ok. load registered elements
                        debug!("VolumeControl::init() - Loaded mixer elements");
                        //ok. find elements now
                        match mixer.find_selem(&self.mixer_name, self.mixer_index) {
                            Some(elem) => {
                                //wohoo. good to go...
                                debug!("VolumeControl::init() - Mixer initialized");
                                self.mixer_elem = Some(elem);
                                self.mixer_handle = Some(mixer);
                            }
                            None => {
                                // Batocera (AU10): the first active element
                                // with a playback volume
                                info!(
                                    "VolumeControl::init() - Unable to find mixer {} -> Search for alternative mixer",
                                    self.mixer_name
                                );
                                for name in mixer.playback_volume_elements() {
                                    self.mixer_name = name;
                                    info!("mixername : {}", self.mixer_name);
                                    match mixer.find_selem(&self.mixer_name, self.mixer_index) {
                                        Some(elem) => {
                                            //wohoo. good to go...
                                            debug!("VolumeControl::init() - Mixer initialized");
                                            self.mixer_elem = Some(elem);
                                            break;
                                        }
                                        None => {
                                            debug!("VolumeControl::init() - Mixer not initialized");
                                        }
                                    }
                                }
                                if self.mixer_elem.is_some() {
                                    self.mixer_handle = Some(mixer);
                                } else {
                                    error!(
                                        "VolumeControl::init() - Failed to find mixer elements!"
                                    );
                                }
                            }
                        }
                    }
                    Err(_) => {
                        error!("VolumeControl::init() - Failed to attach to default card!");
                    }
                }
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (&self.mixer_card, &self.mixer_name, self.mixer_index);
        }
        if self.watch_wanted {
            self.start_watch();
        }
    }

    fn deinit(&mut self) {
        //deinitialize audio mixer interface
        self.stop_watch();
        self.mister = None;
        #[cfg(target_os = "linux")]
        if self.mixer_handle.is_some() {
            self.mixer_handle = None;
            self.mixer_elem = None;
        }
    }

    fn get_volume(&mut self) -> i32 {
        // Batocera: the changes made by other programs first
        // (`snd_mixer_handle_events`)
        #[cfg(target_os = "linux")]
        if let (Some(mixer), Some(elem)) = (&self.mixer_handle, self.mixer_elem.as_mut())
            && let Err(e) = mixer.handle_events(elem)
        {
            debug!("VolumeControl::getVolume() - mixer events: {e}");
        }
        self.cached_volume()
    }

    /// `getVolume` from the cached values.
    fn cached_volume(&self) -> i32 {
        let mut volume = 0;

        if let Some(m) = self.mister {
            volume = m.to_percent();
        }
        #[cfg(target_os = "linux")]
        if let Some(elem) = &self.mixer_elem {
            //get volume range
            let (min_volume, max_volume) = elem.get_playback_volume_range();
            //ok. now get volume
            match elem.get_playback_volume(SCHN_MONO) {
                Ok(raw_volume) => volume = raw_to_percent(raw_volume, min_volume, max_volume),
                Err(_) => error!("VolumeControl::getVolume() - Failed to get mixer volume!"),
            }
        }
        clamp_percent(volume)
    }

    fn set_volume(&mut self, volume: i32) {
        let volume = clamp_percent(volume);
        //store values in internal variables
        self.internal_volume = volume;

        if let Some(current) = self.mister {
            let target = current.from_percent(volume);
            let writer = CommandWriter::default();
            for cmd in current.commands_to(target) {
                if let Err(e) = writer.send(&cmd) {
                    error!("VolumeControl::setVolume() - Failed to set Main_MiSTer volume: {e}");
                    return;
                }
                self.mister_sent_at = Some(Instant::now());
            }
            self.mister = Some(target);
        }
        #[cfg(target_os = "linux")]
        if let (Some(mixer), Some(elem)) = (&self.mixer_handle, self.mixer_elem.as_mut()) {
            //get volume range
            let (min_volume, max_volume) = elem.get_playback_volume_range();
            let raw_volume = percent_to_raw(volume, min_volume, max_volume);
            if mixer
                .set_playback_volume(elem, SCHN_FRONT_LEFT, raw_volume)
                .is_err()
                || mixer
                    .set_playback_volume(elem, SCHN_FRONT_RIGHT, raw_volume)
                    .is_err()
            {
                error!("VolumeControl::setVolume() - Failed to set mixer volume!");
            }
        }
    }

    /// Starts watching the changes made outside (see [`watch_changes`]),
    /// once the mixer or Main's volume is known.
    fn start_watch(&mut self) {
        #[cfg(target_os = "linux")]
        {
            if self.watch.is_some() {
                return;
            }
            let (fd, filter): (std::io::Result<std::os::fd::OwnedFd>, wait_fds::Filter) =
                if self.mister.is_some() {
                    (watch_folder_of(&mister_volume_path()), volume_dat_filter)
                } else if let Some(mixer) = &self.mixer_handle {
                    (mixer.try_clone_fd(), mixer_filter)
                } else {
                    return;
                };
            match fd {
                Ok(fd) => self.watch = Some(wait_fds::watch(fd, filter, on_watch_event)),
                Err(e) => error!("VolumeControl: cannot watch the volume changes: {e}"),
            }
        }
    }

    /// Stops watching (the descriptor is closed).
    fn stop_watch(&mut self) {
        #[cfg(target_os = "linux")]
        {
            self.watch = None;
        }
    }

    /// A change seen by the watch: the volume when it changed (`None` when
    /// it did not, or when the watch `failed` and stopped).
    #[cfg(target_os = "linux")]
    fn external_change(&mut self, failed: bool) -> Option<i32> {
        if failed {
            error!("VolumeControl: the volume changes are no longer watched");
            self.watch = None;
            return None;
        }
        if self.mister.is_some() {
            if self
                .mister_sent_at
                .is_some_and(|at| at.elapsed() < MAIN_VOLUME_SAVE_DELAY)
            {
                // saved before our last command: Main saves again after it
                return None;
            }
            return self.mister_saved(read_mister_volume(&mister_volume_path()));
        }
        let before = self.cached_volume();
        let (Some(mixer), Some(elem)) = (&self.mixer_handle, self.mixer_elem.as_mut()) else {
            return None;
        };
        if let Err(e) = mixer.reload(elem) {
            error!("VolumeControl: cannot read the mixer: {e}");
            return None;
        }
        let after = self.cached_volume();
        (after != before).then_some(after)
    }

    /// Main's state read from `Volume.dat`, tracked from now on: the
    /// volume when it changed.
    fn mister_saved(&mut self, saved: MisterVolume) -> Option<i32> {
        let current = self.mister?;
        if saved == current {
            return None;
        }
        self.mister = Some(saved);
        let (before, after) = (current.to_percent(), saved.to_percent());
        (after != before).then_some(after)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_to_percent_rounds_like_es() {
        // Master 0..31 (typical HDA): 16 -> 16*100/31 + .5 = 52.1 -> 52
        assert_eq!(raw_to_percent(16, 0, 31), 52);
        assert_eq!(raw_to_percent(31, 0, 31), 100);
        assert_eq!(raw_to_percent(0, 0, 31), 0);
        // offset ranges (dummy card: -50..100)
        assert_eq!(raw_to_percent(-50, -50, 100), 0);
        assert_eq!(raw_to_percent(25, -50, 100), 50);
        assert_eq!(raw_to_percent(26, -50, 100), 51);
        // 0.5 rounds up: 1/200 -> 0.5 + 0.5 = 1
        assert_eq!(raw_to_percent(1, 0, 200), 1);
        // below the minimum stays 0
        assert_eq!(raw_to_percent(-60, -50, 100), 0);
    }

    #[test]
    fn percent_to_raw_truncates_like_es() {
        assert_eq!(percent_to_raw(50, 0, 31), 15);
        assert_eq!(percent_to_raw(100, 0, 31), 31);
        assert_eq!(percent_to_raw(1, 0, 31), 0);
        assert_eq!(percent_to_raw(50, -50, 100), 25);
        // set then get does not always round-trip (ES behavior)
        assert_eq!(raw_to_percent(percent_to_raw(50, 0, 31), 0, 31), 48);
        assert_eq!(raw_to_percent(percent_to_raw(51, 0, 65536), 0, 65536), 51);
    }

    #[test]
    fn clamps() {
        assert_eq!(clamp_percent(-5), 0);
        assert_eq!(clamp_percent(150), 100);
        assert_eq!(clamp_percent(42), 42);
    }

    #[test]
    fn mister_levels_round_trip() {
        let loud = MisterVolume::from_vol_att(0);
        assert_eq!(
            loud,
            MisterVolume {
                level: 7,
                muted: false
            }
        );
        assert_eq!(loud.to_percent(), 100);
        assert_eq!(MisterVolume::from_vol_att(0x17).to_percent(), 0);
        assert_eq!(
            MisterVolume::from_vol_att(0x10),
            MisterVolume {
                level: 7,
                muted: true
            }
        );
        assert_eq!(
            MisterVolume::from_vol_att(7),
            MisterVolume {
                level: 0,
                muted: false
            }
        );

        let percents: Vec<i32> = (0..8)
            .map(|l| {
                MisterVolume {
                    level: l,
                    muted: false,
                }
                .to_percent()
            })
            .collect();
        assert_eq!(percents, [12, 25, 37, 50, 62, 75, 87, 100]);
        for (level, p) in percents.iter().enumerate() {
            assert_eq!(loud.from_percent(*p).level as usize, level);
        }
        assert_eq!(loud.from_percent(1).level, 0);
        assert_eq!(loud.from_percent(13).level, 1);
        assert_eq!(loud.from_percent(88).level, 7);
        assert_eq!(
            loud.from_percent(0),
            MisterVolume {
                level: 7,
                muted: true
            }
        );
    }

    #[test]
    fn mister_commands_only_for_changes() {
        let at = |level, muted| MisterVolume { level, muted };
        assert!(at(5, false).commands_to(at(5, false)).is_empty());
        assert_eq!(
            at(5, false).commands_to(at(3, false)),
            [Command::Volume(Volume::Level(3))]
        );
        assert_eq!(
            at(5, false).commands_to(at(5, true)),
            [Command::Volume(Volume::Mute)]
        );
        assert!(at(5, true).commands_to(at(5, true)).is_empty());
        assert_eq!(
            at(5, true).commands_to(at(5, false)),
            [Command::Volume(Volume::Unmute)]
        );
        assert_eq!(
            at(5, true).commands_to(at(2, false)),
            [
                Command::Volume(Volume::Level(2)),
                Command::Volume(Volume::Unmute)
            ]
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn volume_math_on_a_detached_mixer_element() {
        let mut vc = detached(Some(SimpleElement::detached(0, 31, &[16, 3])));
        // getVolume reads the mono (= front left) channel
        assert_eq!(vc.get_volume(), 52);
    }

    #[cfg(target_os = "linux")]
    fn detached(mixer_elem: Option<SimpleElement>) -> VolumeControl {
        VolumeControl {
            mixer_handle: None,
            mixer_elem,
            mixer_card: String::new(),
            mixer_name: String::new(),
            mixer_index: 0,
            mister: None,
            mister_sent_at: None,
            original_volume: 0,
            internal_volume: 0,
            watch_wanted: false,
            watch: None,
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn main_mister_saves_are_tracked_and_reported_when_heard() {
        let at = |level, muted| MisterVolume { level, muted };
        let mut vc = detached(None);
        assert_eq!(vc.mister_saved(at(3, false)), None, "not a MiSTer");
        vc.mister = Some(at(3, false));
        assert_eq!(vc.mister_saved(at(3, false)), None);
        assert_eq!(vc.mister_saved(at(5, false)), Some(75));
        assert_eq!(vc.mister, Some(at(5, false)));
        assert_eq!(vc.mister_saved(at(5, true)), Some(0));
        // the level changed while muted: tracked, nothing heard changed
        assert_eq!(vc.mister_saved(at(2, true)), None);
        assert_eq!(vc.mister, Some(at(2, true)));

        // until Main saved after our last command, the file is not read
        vc.mister_sent_at = Some(Instant::now());
        assert_eq!(vc.external_change(false), None);
        assert_eq!(vc.mister, Some(at(2, true)));
        // a failed watch stops
        assert_eq!(vc.external_change(true), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn inotify_events_name_the_saved_file() {
        let event = |mask: u32, name: &str| {
            let len = if name.is_empty() {
                0
            } else {
                (name.len() + 1).next_multiple_of(4)
            };
            let mut b = Vec::new();
            b.extend_from_slice(&1i32.to_ne_bytes());
            b.extend_from_slice(&mask.to_ne_bytes());
            b.extend_from_slice(&0u32.to_ne_bytes());
            b.extend_from_slice(&(len as u32).to_ne_bytes());
            let mut n = name.as_bytes().to_vec();
            n.resize(len, 0);
            b.extend_from_slice(&n);
            b
        };
        let saved = event(libc::IN_MOVED_TO, "Volume.dat");
        let other = event(libc::IN_CLOSE_WRITE, "Volume.dat.tmp");
        assert_eq!(inotify_seen(&other, "Volume.dat"), Seen::Nothing);
        assert_eq!(
            inotify_seen(&[other.clone(), saved].concat(), "Volume.dat"),
            Seen::Changed
        );
        assert_eq!(
            inotify_seen(&event(libc::IN_Q_OVERFLOW, ""), "Volume.dat"),
            Seen::Changed
        );
        assert_eq!(
            inotify_seen(&event(libc::IN_IGNORED, ""), "Volume.dat"),
            Seen::Failed
        );
    }

    /// Main's save (a temporary file renamed over `Volume.dat`) seen through
    /// a real inotify descriptor.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_folder_watch_sees_the_saved_file() {
        use std::os::fd::AsFd;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Volume.dat");
        let fd = watch_folder_of(&path).unwrap();
        assert_eq!(volume_dat_filter(fd.as_fd()), Seen::Nothing);
        std::fs::write(dir.path().join("other.cfg"), [1]).unwrap();
        assert_eq!(volume_dat_filter(fd.as_fd()), Seen::Nothing);
        std::fs::write(dir.path().join("Volume.dat.tmp"), [0x13]).unwrap();
        std::fs::rename(dir.path().join("Volume.dat.tmp"), &path).unwrap();
        assert_eq!(volume_dat_filter(fd.as_fd()), Seen::Changed);
        assert_eq!(
            read_mister_volume(&path),
            MisterVolume {
                level: 4,
                muted: true
            }
        );
        // an older Main writes the file in place
        std::fs::write(&path, [0]).unwrap();
        assert_eq!(volume_dat_filter(fd.as_fd()), Seen::Changed);
        assert_eq!(volume_dat_filter(fd.as_fd()), Seen::Nothing);
    }
}
