//! Port of `es-core/src/AudioManager.{h,cpp}`: the singleton that owns the
//! audio device and mixes the registered [`Sound`]s into it.
//!
//! ES's class only has static members besides the instance pointer, and
//! callers reach them through `AudioManager::getInstance()->...` even when
//! that pointer is null (sounds disabled): the methods only touch statics,
//! so it works. Here they are module functions over process-wide state
//! (the device callback runs on another thread), and [`get_instance`]
//! reports whether the instance exists, creating it like `getInstance()`.
//!
//! The device is one of [`crate::core::audio`]'s backends, opened with ES's
//! `SDL_OpenAudio` spec. `PowerSaver::getTimeout`'s
//! `if (SDL_GetAudioStatus() == SDL_AUDIO_PAUSED) deinit();` is registered
//! with [`power_saver::set_audio_check`] by [`init`].
//!
//! Locks: the sound list, then a sound (the mixer's order); the device is
//! never driven while either is held, because closing or pausing a device
//! waits for its callback.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use log::error;

use super::audio::{self, AUDIO_S16, AudioDevice, AudioSpec, AudioStatus, MIX_MAXVOLUME};
use super::power_saver;
use super::settings;
use super::sound::Sound;
use super::test_lock;

/// `AudioManager::sAudioFormat`.
static AUDIO_FORMAT: Mutex<AudioSpec> = Mutex::new(AudioSpec {
    freq: 0,
    format: 0,
    channels: 0,
    silence: 0,
    samples: 0,
    size: 0,
});
/// `AudioManager::sSoundVector`.
static SOUND_VECTOR: Mutex<Vec<Arc<Sound>>> = Mutex::new(Vec::new());
/// `AudioManager::sInstance != nullptr`.
static INSTANCE: AtomicBool = AtomicBool::new(false);
/// The device opened by `SDL_OpenAudio` (SDL's device 1).
static DEVICE: Mutex<Option<Box<dyn AudioDevice>>> = Mutex::new(None);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `mixAudio`: the device callback. Returns `false` when no sound is left
/// playing, which pauses the device (ES: `SDL_PauseAudio(1)` here).
fn mix_audio(stream: &mut [u8]) -> bool {
    let len = stream.len() as u32;
    let mut still_playing = false;

    //initialize the buffer to "silence"
    stream.fill(0);

    //iterate through all our samples
    let sounds = lock(&SOUND_VECTOR);
    for sound in sounds.iter() {
        let mut sound = sound.lock_state();
        if sound.is_playing() {
            //calculate rest length of current sample
            let mut rest_length = sound.get_length().wrapping_sub(sound.get_position());
            if rest_length > len {
                //if stream length is smaller than smaple lenght, clip it
                rest_length = len;
            }
            //mix sample into stream
            let pos = sound.get_position() as usize;
            if let Some(data) = sound.get_data() {
                let end = (pos + rest_length as usize).min(data.len());
                audio::mix_audio_format(
                    stream,
                    &data[pos.min(end)..end],
                    AUDIO_S16,
                    rest_length,
                    MIX_MAXVOLUME,
                );
            }
            if sound.get_position() + rest_length < sound.get_length() {
                //sample hasn't ended yet
                still_playing = true;
            }
            //set new sound position. if this is at or beyond the end of the sample, it will stop automatically
            let new_position = sound.get_position() + rest_length;
            sound.set_position(new_position);
        }
        //advance to next sound
    }

    //we have processed all samples. check if some will still be playing
    //if not: pause audio till a Sound::play() wakes us up
    still_playing
}

/// `getInstance`: creates the instance (which opens the audio device) if
/// there is none and `EnableSounds` is on. Returns whether it exists (ES's
/// pointer is non-null).
pub fn get_instance() -> bool {
    //check if an AudioManager instance is already created, if not create one
    if !INSTANCE.load(Ordering::SeqCst) && settings::get_bool("EnableSounds") {
        // AudioManager::AudioManager() { init(); }
        INSTANCE.store(true, Ordering::SeqCst);
        init();
    }
    INSTANCE.load(Ordering::SeqCst)
}

/// What `PowerSaver::getTimeout` does first.
fn power_saver_audio_check() {
    if get_audio_status() == AudioStatus::Paused {
        get_instance();
        deinit();
    }
}

/// `init`: initializes the audio subsystem and opens the device, paused.
pub fn init() {
    test_lock::assert_held("audio_manager::init");
    if let Err(e) = audio::init_subsystem() {
        error!("Error initializing SDL audio!\n{e}");
        return;
    }
    power_saver::set_audio_check(Some(power_saver_audio_check));

    //stop playing all Sounds
    for sound in lock(&SOUND_VECTOR).iter() {
        if sound.is_playing() {
            sound.stop();
        }
    }

    //Set up format and callback. Play 16-bit stereo audio at 44.1Khz
    let spec = AudioSpec {
        freq: 44100,
        format: AUDIO_S16,
        channels: 2,
        samples: 4096,
        ..AudioSpec::default()
    };
    *lock(&AUDIO_FORMAT) = spec;

    //Open the audio device and pause
    let already_open = lock(&DEVICE).is_some();
    let result = if already_open {
        Err("Audio device is already opened".to_string())
    } else {
        audio::open_audio(&spec, mix_audio)
    };
    match result {
        Ok(device) => *lock(&DEVICE) = Some(device),
        Err(e) => error!("AudioManager Error - Unable to open SDL audio: {e}\n"),
    }
}

/// `deinit`: stops everything and closes the device and the subsystem.
///
/// ES's `sInstance = NULL` then runs `~AudioManager`, which calls `deinit`
/// a second time; that second pass has no effect (nothing playing, device
/// already closed) and is not reproduced.
pub fn deinit() {
    test_lock::assert_held("audio_manager::deinit");
    //stop all playback
    stop();
    //completely tear down SDL audio. else SDL hogs audio resources and emulators might fail to start...
    let device = lock(&DEVICE).take();
    drop(device);
    audio::quit_subsystem();
    INSTANCE.store(false, Ordering::SeqCst);
}

/// `registerSound`.
pub fn register_sound(sound: &Arc<Sound>) {
    get_instance();
    lock(&SOUND_VECTOR).push(sound.clone());
}

/// `unregisterSound`.
pub fn unregister_sound(sound: &Arc<Sound>) {
    get_instance();
    let mut sounds = lock(&SOUND_VECTOR);
    if let Some(i) = sounds.iter().position(|s| Arc::ptr_eq(s, sound)) {
        sounds[i].stop();
        sounds.remove(i);
        return;
    }
    error!("AudioManager Error - tried to unregister a sound that wasn't registered!");
}

/// `play`: unpauses the device.
pub fn play() {
    get_instance();

    //unpause audio, the mixer will figure out if samples need to be played...
    if let Some(device) = lock(&DEVICE).as_mut() {
        device.pause(false);
    }
}

/// `stop`: stops every sound and pauses the device.
pub fn stop() {
    //stop playing all Sounds
    for sound in lock(&SOUND_VECTOR).iter() {
        if sound.is_playing() {
            sound.stop();
        }
    }
    //pause audio
    if let Some(device) = lock(&DEVICE).as_mut() {
        device.pause(true);
    }
}

/// `SDL_GetAudioStatus()`: the state of the opened device.
pub fn get_audio_status() -> AudioStatus {
    lock(&DEVICE)
        .as_ref()
        .map_or(AudioStatus::Stopped, |d| d.status())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::core::audio::MixCallback;
    use crate::core::audio::wave::test_util::{s16, wav};
    use crate::core::utils::file_system_util;

    /// The fake device: tests run its callback by hand.
    pub(crate) struct Fake;
    pub(crate) static FAKE_PAUSED: AtomicBool = AtomicBool::new(true);
    pub(crate) static FAKE_OPENS: Mutex<u32> = Mutex::new(0);
    static FAKE_CALLBACK: Mutex<Option<MixCallback>> = Mutex::new(None);

    impl AudioDevice for Fake {
        fn pause(&mut self, pause_on: bool) {
            FAKE_PAUSED.store(pause_on, Ordering::SeqCst);
        }
        fn status(&self) -> AudioStatus {
            if FAKE_PAUSED.load(Ordering::SeqCst) {
                AudioStatus::Paused
            } else {
                AudioStatus::Playing
            }
        }
    }

    fn open_fake(spec: &AudioSpec, cb: MixCallback) -> Result<Box<dyn AudioDevice>, String> {
        assert_eq!(
            (spec.freq, spec.format, spec.channels, spec.samples),
            (44100, AUDIO_S16, 2, 4096)
        );
        *lock(&FAKE_OPENS) += 1;
        *lock(&FAKE_CALLBACK) = Some(cb);
        FAKE_PAUSED.store(true, Ordering::SeqCst);
        Ok(Box::new(Fake))
    }

    /// One device callback, pausing like the real backends do.
    pub(crate) fn run_callback(len: usize) -> Vec<i16> {
        let cb = lock(&FAKE_CALLBACK).expect("device opened");
        let mut stream = vec![0x55u8; len];
        if !cb(&mut stream) {
            FAKE_PAUSED.store(true, Ordering::SeqCst);
        }
        stream
            .chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]))
            .collect()
    }

    /// Sets up the fake device and the settings; hold the guard.
    pub(crate) fn setup() -> crate::core::test_lock::TestLock {
        let guard = file_system_util::test_home_lock();
        audio::set_device_factory(Some(open_fake));
        settings::set_bool("EnableSounds", true);
        deinit();
        guard
    }

    fn write_wav(dir: &tempfile::TempDir, name: &str, samples: &[i16]) -> String {
        let path = dir.path().join(name);
        std::fs::write(&path, wav(1, 2, 44100, 16, 4, &s16(samples))).unwrap();
        path.to_str().unwrap().to_string()
    }

    #[test]
    fn sound_lifecycle_with_the_mixer_and_power_saver() {
        let _guard = setup();
        let dir = tempfile::tempdir().unwrap();
        // 6000 frames = 24000 bytes: one full callback (16384) + 7616
        let samples: Vec<i16> = (0..12000).map(|i| (i % 100) as i16).collect();
        let path = write_wav(&dir, "a.wav", &samples);

        let opens = *lock(&FAKE_OPENS);
        let sound = Sound::get(&path);
        // registering created the instance, which opened the device paused
        assert!(INSTANCE.load(Ordering::SeqCst));
        assert_eq!(*lock(&FAKE_OPENS), opens + 1);
        assert_eq!(get_audio_status(), AudioStatus::Paused);
        assert!(Arc::ptr_eq(&sound, &Sound::get(&path)));
        assert_eq!(sound.get_length(), 24000);
        assert_eq!(sound.get_length_ms(), 204);
        assert!(!sound.is_playing());

        sound.play();
        assert!(sound.is_playing());
        assert_eq!(get_audio_status(), AudioStatus::Playing);

        let out = run_callback(16384);
        assert_eq!(out[..], samples[..8192]);
        assert_eq!(sound.get_position(), 16384);
        assert_eq!(get_audio_status(), AudioStatus::Playing);

        let out = run_callback(16384);
        assert_eq!(out[..3808], samples[8192..]);
        assert!(out[3808..].iter().all(|&s| s == 0), "rest is silence");
        assert!(!sound.is_playing());
        assert_eq!(sound.get_position(), 0);
        assert_eq!(get_audio_status(), AudioStatus::Paused);

        // PowerSaver closes the paused device
        power_saver::get_timeout();
        assert!(!INSTANCE.load(Ordering::SeqCst));
        assert_eq!(get_audio_status(), AudioStatus::Stopped);

        // play() recreates the instance and replays from the start
        sound.play();
        assert!(INSTANCE.load(Ordering::SeqCst));
        assert_eq!(get_audio_status(), AudioStatus::Playing);
        run_callback(4000);
        assert_eq!(sound.get_position(), 4000);
        sound.play();
        assert_eq!(sound.get_position(), 0, "replay rewinds");
        assert!(sound.is_playing());

        stop();
        assert!(!sound.is_playing());
        assert_eq!(get_audio_status(), AudioStatus::Paused);

        unregister_sound(&sound);
        assert!(!lock(&SOUND_VECTOR).iter().any(|s| Arc::ptr_eq(s, &sound)));
        deinit();
        audio::set_device_factory(None);
    }

    #[test]
    fn sounds_mix_with_saturation() {
        let _guard = setup();
        let dir = tempfile::tempdir().unwrap();
        let a = Sound::get(&write_wav(&dir, "loud.wav", &[30000, -30000, 100, 100]));
        let b = Sound::get(&write_wav(&dir, "loud2.wav", &[10000, -10000, 1, -1, 7, 7]));
        a.play();
        b.play();
        let out = run_callback(16);
        assert_eq!(out, [32767, -32768, 101, 99, 7, 7, 0, 0]);
        assert!(!a.is_playing() && !b.is_playing());
        assert_eq!(get_audio_status(), AudioStatus::Paused);
        deinit();
        audio::set_device_factory(None);
    }

    #[test]
    fn disabled_sounds_do_not_play_or_open_the_device() {
        let _guard = setup();
        settings::set_bool("EnableSounds", false);
        let dir = tempfile::tempdir().unwrap();
        let sound = Sound::get(&write_wav(&dir, "off.wav", &[1, 2]));
        // still registered (ES calls registerSound on a null instance)
        assert!(lock(&SOUND_VECTOR).iter().any(|s| Arc::ptr_eq(s, &sound)));
        assert!(!get_instance());
        sound.play();
        assert!(!sound.is_playing());
        assert_eq!(get_audio_status(), AudioStatus::Stopped);
        settings::set_bool("EnableSounds", true);
        audio::set_device_factory(None);
    }

    #[test]
    fn missing_and_empty_sounds() {
        let _guard = setup();
        let empty = Sound::get("");
        assert_eq!(empty.get_length(), 0);
        assert!(empty.get_data().is_none());
        empty.play();
        assert!(!empty.is_playing());
        let missing = Sound::get("/nonexistent/sound.wav");
        assert!(missing.get_data().is_none());
        assert_eq!(missing.path(), "/nonexistent/sound.wav");
        deinit();
        audio::set_device_factory(None);
    }

    #[test]
    fn mono_22khz_sound_is_converted_on_load() {
        let _guard = setup();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mono.wav");
        std::fs::write(&path, wav(1, 1, 22050, 16, 2, &s16(&[1000; 100]))).unwrap();
        let sound = Sound::get(path.to_str().unwrap());
        // 100 frames at 22050 -> 200 stereo frames of 4 bytes
        assert_eq!(sound.get_length(), 800);
        deinit();
        audio::set_device_factory(None);
    }
}
