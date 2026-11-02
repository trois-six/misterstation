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

use std::sync::{Mutex, MutexGuard, PoisonError};

use log::{debug, error, info};

use crate::app::mister::command::{Command, CommandWriter, Volume};
use crate::app::mister::framebuffer;
use crate::core::settings;
use crate::core::test_lock;

#[cfg(target_os = "linux")]
use crate::core::audio::alsa_ctl::{
    Mixer, SCHN_FRONT_LEFT, SCHN_FRONT_RIGHT, SCHN_MONO, SimpleElement,
};

/// Main_MiSTer's saved master volume (`FileSaveConfig("Volume.dat")`).
const MISTER_VOLUME_DAT: &str = "config/Volume.dat";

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
    original_volume: i32,
    internal_volume: i32,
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
            original_volume: 0,
            internal_volume: 0,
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
                // Main keeps its config under its root folder, which is the
                // USB drive when `device.bin` selects USB storage
                #[cfg(feature = "mister-system")]
                let path = crate::app::mister::system::main_root_dir(
                    &crate::app::mister::system::Roots::system(),
                )
                .join(MISTER_VOLUME_DAT);
                #[cfg(not(feature = "mister-system"))]
                let path = format!(
                    "{}/{MISTER_VOLUME_DAT}",
                    crate::app::mister::paths::MEDIA_FAT
                );
                // Main's default vol_att is 0 (loudest, not muted)
                let vol_att = std::fs::read(&path)
                    .ok()
                    .and_then(|b| b.first().copied())
                    .unwrap_or(0);
                self.mister = Some(MisterVolume::from_vol_att(vol_att));
                debug!("VolumeControl::init() - Using Main_MiSTer volume");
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
    }

    fn deinit(&mut self) {
        //deinitialize audio mixer interface
        self.mister = None;
        #[cfg(target_os = "linux")]
        if self.mixer_handle.is_some() {
            self.mixer_handle = None;
            self.mixer_elem = None;
        }
    }

    fn get_volume(&self) -> i32 {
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
        let vc = VolumeControl {
            mixer_handle: None,
            mixer_elem: Some(SimpleElement::detached(0, 31, &[16, 3])),
            mixer_card: String::new(),
            mixer_name: String::new(),
            mixer_index: 0,
            mister: None,
            original_volume: 0,
            internal_volume: 0,
        };
        // getVolume reads the mono (= front left) channel
        assert_eq!(vc.get_volume(), 52);
    }
}
