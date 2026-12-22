//! Port of `es-core/src/AudioManager.{h,cpp}`: the singleton that owns the
//! audio device and mixes the registered [`Sound`]s into it, plus
//! Batocera's background music (not in ES, re-implemented from Batocera's
//! `AudioManager` behavior).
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
//! # Background music (Batocera)
//!
//! Batocera replaced ES's mixer with SDL_mixer; here the music is mixed
//! into ES's device callback, before the sounds (SDL_mixer's order), at
//! the music volume:
//!
//! * a song is a [`MusicStream`] decoded while it plays, on the audio
//!   thread (as SDL_mixer does), 1 s fade-in, played once; its end is
//!   posted to the UI thread, which picks the next song (Batocera's
//!   `musicEnd_callback`): the theme's system song again, else a random
//!   one;
//! * songs come from the theme's music folder, the user's, the bundled
//!   one and `~/.emulationstation/music` (the first that has any),
//!   recursively, sub-folders named after the system only with
//!   `audio.persystem`; the 40 % last played are avoided; a theme's
//!   `bgsound` loops for its system (`audio.thememusics`); with
//!   `audio.useFavoriteMusic`, only the favorite songs
//!   ([`super::audio::favorite_music`]);
//! * the song's name ([`super::audio::song_title`]) is shown as a toast
//!   when it starts (`audio.display_titles`, for
//!   `audio.display_titles_time` seconds);
//! * MUSIC VOLUME (`MusicVolume`, 0-100, logarithmic); while a video with
//!   sound plays (`VideoLowersMusic`), the music falls to 5 % and comes
//!   back afterwards, at Batocera's speed (one volume unit per 8 ms),
//!   computed per device chunk on the audio thread: no frame is needed;
//! * [`deinit`] (game launch, screensaver with `StopMusicOnScreenSaver`)
//!   stops the music and forbids it until [`resume_music`] (or [`init`]);
//! * with a network MUSIC SOURCE ([`super::streaming`]), the music is its
//!   stream: decoded by its own thread, mixed here like a song (volume,
//!   fade-in, videos), from a buffer the audio thread never waits for.
//!
//! # Mixed sources (not in ES)
//!
//! [`attach_source`] mixes another sound into the device, after the
//! sounds: the FFmpeg player's video sound on SDL builds (see
//! `video::audio_out`), where a second SDL device would open the
//! hardware a second time. The device opens for it when it is closed and
//! keeps playing while it is attached; [`detach_source`] lets it pause and
//! close as after a sound.
//!
//! Free when unused: with no music file found, nothing is opened (the
//! search is a failed `opendir` per folder, done again only when the
//! playlist changes); with `audio.bgmusic` off nothing is read at all. The
//! device and its thread exist only while a sound, a song or an attached
//! source plays, as in ES; no timer, no polling.
//!
//! Locks: the music, then the sound list, then a sound (the mixer's
//! order); the device is never driven while any is held, because closing
//! or pausing a device waits for its callback. The song is decoded (its
//! file read) outside the music lock, so that a stalled disk never blocks
//! the UI thread stopping or replacing it.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use log::{debug, error, info};

use super::audio::music::{self, MusicStream};
use super::audio::{
    self, AUDIO_S16, AudioDevice, AudioSpec, AudioStatus, MIX_MAXVOLUME, favorite_music, song_title,
};
use super::paths;
use super::power_saver;
use super::settings;
use super::sound::Sound;
use super::streaming::ring::Ring;
use super::streaming::{self, Started};
use super::test_lock;
use super::theme_data::ThemeData;
use super::utils::file_system_util as fs;
use super::window::{self, UiThread};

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
/// `init`'s spec: 16-bit stereo at 44.1 kHz, 4096 frames per callback.
const SPEC: AudioSpec = AudioSpec {
    freq: 44100,
    format: AUDIO_S16,
    channels: 2,
    silence: 0,
    samples: 4096,
    size: 0,
};
/// The rate of the device's samples (what an attached source adds).
pub const DEVICE_RATE: i32 = SPEC.freq;

/// A sound mixed into the device after the sounds (not in ES): adds its
/// samples (S16LE stereo at [`DEVICE_RATE`]) to the chunk, with
/// saturation. Called on the device's thread: must not allocate or block.
pub type MixSource = fn(&mut [u8]);

/// The attached source; while there is one the device keeps playing.
static SOURCE: Mutex<Option<MixSource>> = Mutex::new(None);

// Batocera's music --------------------------------------------------------

/// Size of last played music history as a percentage of file total.
const LAST_PLAYED_SIZE: f64 = 0.4;
/// `Mix_FadeInMusic(music, 1, 1000)`.
const FADE_IN_MS: i32 = 1000;
/// The song toast's icon (Font Awesome's volume-up, U+F028).
pub const SONG_TITLE_ICON: &str = "\u{F028}";

/// The song the audio thread plays (`mCurrentMusic` once started).
struct Playback {
    /// Tells the posted end of a song from a later song's.
    id: u64,
    stream: SongSource,
    /// SDL_mixer's fade-in: `fade_step` of `fade_steps` device chunks.
    fade_step: i32,
    fade_steps: i32,
    /// The end was reached (and posted to the UI thread).
    finished: bool,
    /// Where the end is posted (`Mix_HookMusicFinished`).
    ui: UiThread,
    /// Decoded samples of one chunk.
    scratch: Vec<i16>,
}

/// Where the samples of the music come from.
enum SongSource {
    /// A local song, decoded by the audio thread.
    File(MusicStream),
    /// A network source, decoded by its own thread
    /// ([`super::streaming`]).
    Net(Arc<Ring>),
}

/// What the device callback reads.
struct MusicMixer {
    /// The song (out while the audio thread decodes it, see `decoding`).
    playback: Option<Box<Playback>>,
    /// `mMusicVolume`: the volume applied (it ramps around videos).
    volume: f32,
    /// The audio thread took `playback` out to decode a chunk without the
    /// lock.
    decoding: bool,
    /// The song taken out was stopped meanwhile: it is dropped when it
    /// comes back.
    cancelled: bool,
    /// The user paused the music: it is not mixed, and the device pauses
    /// (and closes) as after a sound.
    paused: bool,
}

impl MusicMixer {
    /// A song is loaded (possibly being decoded).
    fn loaded(&self) -> bool {
        self.playback.is_some() || (self.decoding && !self.cancelled)
    }
}

static MUSIC: Mutex<MusicMixer> = Mutex::new(MusicMixer {
    playback: None,
    volume: MIX_MAXVOLUME as f32,
    decoding: false,
    cancelled: false,
    paused: false,
});
/// `getMaxMusicVolume()`, for the audio thread.
static MAX_MUSIC_VOLUME: AtomicI32 = AtomicI32::new(MIX_MAXVOLUME);
/// `mVideoPlaying`.
static VIDEO_PLAYING: AtomicBool = AtomicBool::new(false);
static NEXT_PLAYBACK_ID: AtomicU64 = AtomicU64::new(1);
/// `mKeepStreaming`: the next [`deinit`] leaves Batocera's music daemon
/// playing.
static KEEP_STREAMING: Mutex<bool> = Mutex::new(false);

/// Batocera's `AudioManager` members only the UI thread uses.
struct MusicState {
    /// `mInitialized` (as far as the music goes).
    initialized: bool,
    /// `mMusicVolume = getMaxMusicVolume()` is due (Batocera's `init`).
    reset_volume: bool,
    /// `mSystemName`: per system music folder.
    system_name: String,
    /// `mCurrentSong`: song name displayed in pop-ups.
    current_song: String,
    /// `mCurrentThemeMusicDirectory`.
    current_theme_music_directory: String,
    /// `mCurrentMusicPath`: the full path of the currently playing song.
    current_music_path: String,
    /// `mLastPlayed`: recently played songs.
    last_played: VecDeque<String>,
    /// `mPlayingSystemThemeSong` (`"none"` after `init`).
    playing_system_theme_song: String,
    /// The last folder walk: its key and its songs (not in Batocera, which
    /// walks the folders at every song).
    playlist: Option<(String, Vec<String>)>,
}

impl MusicState {
    fn new() -> Self {
        Self {
            initialized: true,
            reset_volume: true,
            system_name: String::new(),
            current_song: String::new(),
            current_theme_music_directory: String::new(),
            current_music_path: String::new(),
            last_played: VecDeque::new(),
            playing_system_theme_song: "none".to_owned(),
            playlist: None,
        }
    }
}

thread_local! {
    static STATE: RefCell<MusicState> = RefCell::new(MusicState::new());
}

fn with_state<R>(f: impl FnOnce(&mut MusicState) -> R) -> R {
    STATE.with_borrow_mut(f)
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `Settings::BackgroundMusic()`.
fn background_music() -> bool {
    settings::get_bool("audio.bgmusic")
}

/// `AudioManager::update(deltaTime)`'s volume ramp: towards 5 % of the
/// maximum while a video plays, back to the maximum afterwards.
fn update_music_volume(volume: &mut f32, delta_time: f32) {
    let delta_vol = delta_time / 8.0;

    let max_vol = MAX_MUSIC_VOLUME.load(Ordering::Relaxed);
    let mut min_vol = max_vol / 20;
    if max_vol > 0 && min_vol == 0 {
        min_vol = 1;
    }

    let video_playing = VIDEO_PLAYING.load(Ordering::Relaxed);
    if video_playing && *volume != min_vol as f32 {
        if *volume > min_vol as f32 {
            *volume -= delta_vol;
            if *volume < min_vol as f32 {
                *volume = min_vol as f32;
            }
        }
    } else if !video_playing && *volume != max_vol as f32 {
        if *volume < max_vol as f32 {
            *volume += delta_vol;
            if *volume > max_vol as f32 {
                *volume = max_vol as f32;
            }
        } else {
            *volume = max_vol as f32;
        }
    }
}

/// SDL_mixer's `music_mixer`: mixes one chunk of the song into `stream`.
/// Returns whether a song is loaded (the device keeps running until the UI
/// thread replaced or stopped it).
fn mix_music(stream: &mut [u8]) -> bool {
    let (mut pb, music_volume) = {
        let mut m = lock(&MUSIC);
        if m.paused {
            return false;
        }
        let MusicMixer {
            playback, volume, ..
        } = &mut *m;
        let Some(pb) = playback.as_mut() else {
            return false;
        };

        // AudioManager::update, once per chunk
        let frames = stream.len() / 4;
        update_music_volume(volume, frames as f32 * 1000.0 / music::MUSIC_RATE as f32);
        let mut music_volume = *volume as i32;
        // Handle fading
        if pb.fade_step < pb.fade_steps {
            pb.fade_step += 1;
            music_volume = (music_volume * pb.fade_step) / pb.fade_steps;
        }

        if pb.finished {
            return true;
        }
        let Some(pb) = take_for_decoding(&mut m) else {
            return false;
        };
        (pb, music_volume)
    };

    // decoded without the lock: the file may be on a slow disk
    let samples = stream.len() / 2;
    if pb.scratch.len() < samples {
        pb.scratch.resize(samples, 0);
    }
    let n = match &mut pb.stream {
        SongSource::File(song) => {
            let n = song.fill(&mut pb.scratch[..samples]);
            pb.finished = n < samples || song.is_ended();
            n
        }
        // (its end is its thread's to tell; silence meanwhile)
        SongSource::Net(ring) => {
            let filled = ring.fill(&mut pb.scratch[..samples]);
            if filled.mark {
                pb.ui.post(streaming::on_mark);
            }
            filled.samples
        }
    };
    audio::mix_samples_s16(&mut stream[..n * 2], &pb.scratch[..n], music_volume);
    // a song stopped meanwhile is dropped outside the lock
    drop(return_after_decoding(pb));
    true
}

/// Takes the song out of `m` for the audio thread to decode a chunk.
fn take_for_decoding(m: &mut MusicMixer) -> Option<Box<Playback>> {
    let pb = m.playback.take()?;
    m.decoding = true;
    Some(pb)
}

/// Puts the song decoded back, and posts its end to the UI thread once it
/// is back (Batocera's `musicEnd_callback` checks the song loaded).
/// Returns it when it was stopped meanwhile.
fn return_after_decoding(pb: Box<Playback>) -> Option<Box<Playback>> {
    let mut m = lock(&MUSIC);
    m.decoding = false;
    if std::mem::take(&mut m.cancelled) || m.playback.is_some() {
        return Some(pb);
    }
    if pb.finished {
        let id = pb.id;
        pb.ui.post(move || music_end(id));
    }
    m.playback = Some(pb);
    None
}

/// `mixAudio`: the device callback. Returns `false` when no sound is left
/// playing, which pauses the device (ES: `SDL_PauseAudio(1)` here).
fn mix_audio(stream: &mut [u8]) -> bool {
    let len = stream.len() as u32;
    let mut still_playing = false;

    //initialize the buffer to "silence"
    stream.fill(0);

    // Batocera: the music first (SDL_mixer mixes it before the channels)
    if mix_music(stream) {
        still_playing = true;
    }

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
    drop(sounds);

    // not in ES: an attached source (a video's sound on SDL builds), after
    // the sounds, as a sound server mixes VLC's own output with ES's
    let source = *lock(&SOURCE);
    if let Some(source) = source {
        source(stream);
        still_playing = true;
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
        // the music may have opened the device already
        if lock(&DEVICE).is_none() {
            init();
        }
    }
    INSTANCE.load(Ordering::SeqCst)
}

/// What `PowerSaver::getTimeout` does first. A loaded song keeps the
/// device playing, so this never stops the music.
fn power_saver_audio_check() {
    if get_audio_status() == AudioStatus::Paused {
        get_instance();
        close_device();
    }
}

/// `init`: initializes the audio subsystem and opens the device, paused.
/// Also Batocera's `init` for the music: allowed again after [`deinit`].
pub fn init() {
    test_lock::assert_held("audio_manager::init");
    resume_music();
    open_device();
}

/// ES's `init` itself: the subsystem, the PowerSaver check, the sounds
/// stopped, the device opened paused.
fn open_device() {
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
    let spec = SPEC;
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
/// Batocera: the music stops too, and is not played again until
/// [`resume_music`] or [`init`] (game launches, screensaver).
///
/// ES's `sInstance = NULL` then runs `~AudioManager`, which calls `deinit`
/// a second time; that second pass has no effect (nothing playing, device
/// already closed) and is not reproduced.
pub fn deinit() {
    test_lock::assert_held("audio_manager::deinit");
    with_state(|s| {
        if s.initialized {
            debug!("AudioManager::deinit");
        }
        s.initialized = false;
        s.playlist = None;
    });
    let keep_streaming = std::mem::take(&mut *lock(&KEEP_STREAMING));
    streaming::suspend(keep_streaming);
    stop_local_music();
    close_device();
}

/// ES's `deinit` itself: the sounds stop, the device closes.
fn close_device() {
    //stop all playback
    stop();
    //completely tear down SDL audio. else SDL hogs audio resources and emulators might fail to start...
    let device = lock(&DEVICE).take();
    drop(device);
    audio::quit_subsystem();
    INSTANCE.store(false, Ordering::SeqCst);

    // not in ES: an attached source keeps playing, as VLC's own output did
    // across `deinit` (the views stop their videos before a game launches,
    // so only the screensaver's `StopMusicOnScreenSaver` gets here with one)
    if lock(&SOURCE).is_some() {
        open_device();
        if let Some(device) = lock(&DEVICE).as_mut() {
            device.pause(false);
        }
    }
}

/// Mixes `source` into the device until [`detach_source`] (not in ES),
/// replacing the source attached before: opens the device with ES's spec
/// when it is closed (whatever `EnableSounds` and the music say) and
/// resumes it. Returns `false`, attaching nothing, when no device could be
/// opened (ES's error is logged).
pub fn attach_source(source: MixSource) -> bool {
    // set first: a callback that starts from now on mixes it and keeps the
    // device playing
    *lock(&SOURCE) = Some(source);
    if lock(&DEVICE).is_none() {
        open_device();
    }
    // a loaded song keeps the device playing (see `play`); otherwise a
    // callback still running may pause it: unpausing waits for that one
    let song = is_song_playing();
    let mut device = lock(&DEVICE);
    let Some(device) = device.as_mut() else {
        *lock(&SOURCE) = None;
        return false;
    };
    if !(song && device.status() == AudioStatus::Playing) {
        device.pause(false);
    }
    true
}

/// Stops mixing the attached source: the device pauses itself when nothing
/// else plays, and PowerSaver closes it, as after a sound.
pub fn detach_source() {
    *lock(&SOURCE) = None;
}

/// Whether a source is attached.
fn has_source() -> bool {
    lock(&SOURCE).is_some()
}

/// `registerSound`.
pub fn register_sound(sound: &Arc<Sound>) {
    get_instance();
    lock(&SOUND_VECTOR).push(sound.clone());
}

/// `unregisterSound`.
#[cfg(test)]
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

    // a loaded song keeps the device playing: unpausing it changes nothing,
    // and would wait for the device's lock, which SDL holds while the
    // callback decodes the song
    if is_song_playing() && get_audio_status() == AudioStatus::Playing {
        return;
    }
    //unpause audio, the mixer will figure out if samples need to be played...
    if let Some(device) = lock(&DEVICE).as_mut() {
        device.pause(false);
    }
}

/// `stop`: stops every sound and pauses the device (unless a song plays:
/// Batocera's `stop` leaves the music alone; nor while a source is
/// attached).
pub fn stop() {
    //stop playing all Sounds
    for sound in lock(&SOUND_VECTOR).iter() {
        if sound.is_playing() {
            sound.stop();
        }
    }
    //pause audio
    // (not in ES: nor an attached source, which plays until detached)
    if is_song_playing() || has_source() {
        return;
    }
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

// Batocera's music ----------------------------------------------------------

/// `isInitialized()`: whether the music may play (not between [`deinit`]
/// and [`resume_music`], and the device did not fail to open).
pub fn is_initialized() -> bool {
    with_state(|s| s.initialized)
}

/// Batocera's `init` for the music, without opening the device (it opens
/// when a song starts): after a game or the screensaver, before
/// [`change_playlist`] / [`play_random_music`].
pub fn resume_music() {
    with_state(|s| {
        if s.initialized {
            return;
        }
        s.initialized = true;
        s.reset_volume = true;
        s.playing_system_theme_song = "none".to_owned();
    });
}

/// `getMaxMusicVolume`: `MusicVolume` (0-100) on a logarithmic scale, 0 to
/// `MIX_MAX_VOLUME`.
pub fn get_max_music_volume() -> i32 {
    let linear_volume = settings::get_int("MusicVolume");
    let logarithmic_volume = if linear_volume == 0 {
        0.0
    } else {
        10f64.powf((linear_volume - 100) as f64 / 40.0) * MIX_MAXVOLUME as f64
    };
    let ret = logarithmic_volume as i32;
    if ret > MIX_MAXVOLUME {
        return MIX_MAXVOLUME;
    }

    if ret < 0 {
        return 0;
    }

    ret
}

/// MUSIC VOLUME: sets `MusicVolume` and applies it to the song playing
/// (Batocera's `update` reads the setting at every frame).
pub fn set_music_volume(linear_volume: i32) {
    settings::set_int("MusicVolume", linear_volume);
    MAX_MUSIC_VOLUME.store(get_max_music_volume(), Ordering::Relaxed);
    streaming::apply_volume();
}

/// `setVideoPlaying`: a video with sound starts (`true`) or stops
/// (`false`); the music is lowered meanwhile with `VideoLowersMusic` (and
/// `VideoAudio`). Batocera keeps this function but no longer calls it;
/// the port's video components do (features inventory AU5).
pub fn set_video_playing(state: bool) {
    // a video stopped while its thread ends (the music state already
    // destroyed): no music to lower or restore
    let initialized = STATE.try_with(|s| s.try_borrow().is_ok_and(|s| s.initialized));
    if !initialized.unwrap_or(false) || !background_music() {
        return;
    }

    if state && (!settings::get_bool("VideoLowersMusic") || !settings::get_bool("VideoAudio")) {
        VIDEO_PLAYING.store(false, Ordering::Relaxed);
        return;
    }

    if VIDEO_PLAYING.swap(state, Ordering::Relaxed) != state {
        streaming::apply_volume();
    }
}

/// `mVideoPlaying`: the music is lowered.
pub(super) fn video_playing() -> bool {
    VIDEO_PLAYING.load(Ordering::Relaxed)
}

/// `isSongPlaying`: a song is loaded.
pub fn is_song_playing() -> bool {
    lock(&MUSIC).loaded()
}

/// `getSongName`.
pub fn get_song_name() -> String {
    with_state(|s| s.current_song.clone())
}

/// `getCurrentSongPath`.
pub fn get_current_song_path() -> String {
    with_state(|s| s.current_music_path.clone())
}

/// `getMusicIn`: the songs of `path`, recursively; with `audio.persystem`
/// only the sub-folders named after the system are entered. One
/// `readdir` per folder (entry types from `d_type`, no `stat`).
fn get_music_in(path: &str, any_system: bool, system_name: &str, out: &mut Vec<String>) {
    for entry in fs::get_directory_files(path) {
        if entry.directory {
            if any_system || system_name == fs::get_file_name(&entry.path) {
                get_music_in(&entry.path, any_system, system_name, out);
            }
        } else if music::is_audio(&entry.path) {
            out.push(entry.path);
        }
    }
}

/// The songs `playRandomMusic` picks from: the first folder having any of
/// the theme's, the user's, the bundled and `~/.emulationstation/music`.
/// Kept until the playlist changes (Batocera walks them at every song).
fn music_files() -> Vec<String> {
    let any_system = !settings::get_bool("audio.persystem");
    let (theme_dir, system_name, cached) = with_state(|s| {
        (
            s.current_theme_music_directory.clone(),
            s.system_name.clone(),
            s.playlist.clone(),
        )
    });
    let p = paths::get();
    let user_es_music = format!("{}/music", p.user_emulation_station);
    let dirs = [
        theme_dir.as_str(),
        p.user_music.as_str(),
        p.music.as_str(),
        user_es_music.as_str(),
    ];
    let key = format!(
        "{}\n{}",
        dirs.join("\n"),
        if any_system { "" } else { system_name.as_str() }
    );
    if let Some((k, files)) = cached
        && k == key
    {
        return files;
    }

    let mut musics = Vec::new();
    for dir in dirs {
        if !dir.is_empty() {
            get_music_in(dir, any_system, &system_name, &mut musics);
        }
        if !musics.is_empty() {
            break;
        }
    }
    with_state(|s| s.playlist = Some((key, musics.clone())));
    musics
}

/// `addLastPlayed`: adds the current song to the last played history,
/// truncating as needed.
fn add_last_played(new_song: &str, total_music: usize) {
    let history_size = (total_music as f64 * LAST_PLAYED_SIZE).floor() as usize;
    if history_size < 1 {
        // Number of songs is too small to bother with
        return;
    }

    with_state(|s| {
        // Batocera quirk: truncated before the push, so the history holds
        // one song more than its size
        while s.last_played.len() > history_size {
            s.last_played.pop_back();
        }
        s.last_played.push_front(new_song.to_owned());
        debug!(
            "Adding {new_song} to last played, {} in history",
            s.last_played.len()
        );
    });
}

/// `songWasPlayedRecently`.
fn song_was_played_recently(song: &str) -> bool {
    with_state(|s| s.last_played.iter().any(|i| i == song))
}

/// `Randomizer::random(n)`: 0 to `n - 1`.
fn random(n: usize) -> usize {
    rand::random_range(0..n.max(1))
}

/// `playRandomMusic(continueIfPlaying = true)`: starts a random song
/// (keeping the current one with `continue_if_playing`).
pub fn play_random_music(continue_if_playing: bool) {
    if !background_music() {
        return;
    }

    // Batocera's network sources
    if is_initialized() && streaming::start(continue_if_playing) == Started::Stream {
        with_state(|s| s.playing_system_theme_song.clear());
        if !is_streaming() {
            stop_local_music();
        }
        return;
    }

    if settings::get_bool("audio.useFavoriteMusic") {
        let favorites_file = favorite_music::get_favorite_music_file_path();
        let favorites = favorite_music::load_favorite_songs(&favorites_file);

        if favorites.is_empty() {
            info!("No favorite music found in {favorites_file}");
            settings::set_bool("audio.useFavoriteMusic", false);
            settings::save_file();
        } else {
            // Normal favorite playback logic
            let random_index = random(favorites.len());
            let chosen_song_path = favorites[random_index].0.clone();

            if is_song_playing() && continue_if_playing {
                return;
            }

            info!(
                "Playing favorite music: {} ({chosen_song_path})",
                favorites[random_index].1
            );
            play_music(&chosen_song_path);
            play_song(&chosen_song_path);
            add_last_played(&chosen_song_path, favorites.len());
            with_state(|s| s.playing_system_theme_song.clear());
            return;
        }
    }

    if is_song_playing() && continue_if_playing {
        return;
    }

    let mut musics = music_files();
    if musics.is_empty() {
        return;
    }

    let path = loop {
        let mut random_index = random(musics.len());

        // Security for retry goto
        let mut max_recent = musics.len() - 1;
        while max_recent > 0 && song_was_played_recently(&musics[random_index]) {
            debug!(
                "Music \"{}\" was played recently, trying again",
                musics[random_index]
            );
            random_index = random(musics.len());

            max_recent -= 1;
        }

        let path = musics[random_index].clone();
        play_music(&path);

        if is_initialized() && !is_song_playing() && background_music() && musics.len() > 1 {
            musics.retain(|m| *m != path);
            continue;
        }
        break path;
    };

    play_song(&path);
    add_last_played(&path, musics.len());
    with_state(|s| s.playing_system_theme_song.clear());
}

/// Opens the device for a song if needed (`Mix_OpenAudio` of Batocera's
/// `init`). A failure is Batocera's failed `init`: no music until the
/// next [`resume_music`].
fn open_music_device() -> bool {
    if lock(&DEVICE).is_some() {
        return true;
    }
    init();
    if lock(&DEVICE).is_some() {
        return true;
    }
    with_state(|s| s.initialized = false);
    false
}

/// `playMusic`: plays `path` once, with a 1 s fade-in.
fn play_music(path: &str) {
    if !is_initialized() {
        return;
    }

    // free the previous music
    stop_local_music();

    if !background_music() {
        return;
    }

    // load a new music
    let stream = match MusicStream::open(path) {
        Ok(s) => s,
        Err(e) => {
            error!("{e} for {path}");
            return;
        }
    };

    if start_playback(SongSource::File(stream)) {
        with_state(|s| s.current_music_path = path.to_owned());
    }
}

/// Plays a network source (called by [`super::streaming`] once it has
/// sound), replacing the local song. False without a sound output.
pub(super) fn play_stream(ring: Arc<Ring>) -> bool {
    stop_local_music();
    is_initialized() && background_music() && start_playback(SongSource::Net(ring))
}

/// Mixes `stream` into the device from now on, with a 1 s fade-in.
fn start_playback(stream: SongSource) -> bool {
    if !open_music_device() {
        return false;
    }

    let max_volume = get_max_music_volume();
    MAX_MUSIC_VOLUME.store(max_volume, Ordering::Relaxed);
    let reset_volume = with_state(|s| std::mem::take(&mut s.reset_volume));

    // Mix_FadeInMusic(mCurrentMusic, 1, 1000): one step per device chunk
    let spec = *lock(&AUDIO_FORMAT);
    let ms_per_step = ((spec.samples as f32 * 1000.0) / spec.freq.max(1) as f32) as i32;
    let fade_steps = (FADE_IN_MS + ms_per_step - 1) / ms_per_step.max(1);
    let playback = Box::new(Playback {
        id: NEXT_PLAYBACK_ID.fetch_add(1, Ordering::Relaxed),
        stream,
        fade_step: 0,
        fade_steps,
        finished: false,
        ui: window::ui_thread(),
        scratch: Vec::with_capacity(spec.samples as usize * 2),
    });
    {
        let mut m = lock(&MUSIC);
        if reset_volume {
            m.volume = max_volume as f32;
        }
        m.playback = Some(playback);
        m.paused = false;
    }

    // Mix_HookMusicFinished(AudioManager::musicEnd_callback): see mix_music
    if let Some(device) = lock(&DEVICE).as_mut() {
        device.pause(false);
    }
    true
}

/// `musicEnd_callback`, on the UI thread: the system's theme song again,
/// else another random song. `id` is the song that ended (a later song
/// started meanwhile ignores it).
fn music_end(id: u64) {
    let current = lock(&MUSIC)
        .playback
        .as_ref()
        .is_some_and(|p| p.id == id && p.finished);
    if !current {
        return;
    }

    let theme_song = with_state(|s| s.playing_system_theme_song.clone());
    if !theme_song.is_empty() {
        play_music(&theme_song);
        return;
    }

    play_random_music(false);
}

/// `stopMusic(fadeOut = true)`: frees the song.
///
/// Batocera quirk: its fade-out (`Mix_FadeOutMusic(500)` succeeds at once)
/// is followed by `Mix_HaltMusic` right away, so the music always stops
/// at once; `fade_out` changes nothing.
///
/// A network source stops too.
pub fn stop_music(_fade_out: bool) {
    streaming::stop();
    stop_local_music();
}

/// Frees the song loaded (or stops mixing the network source).
pub(super) fn stop_local_music() {
    let playback = {
        let mut m = lock(&MUSIC);
        m.paused = false;
        if !m.loaded() {
            return;
        }
        // the song the audio thread decodes is dropped when it is back
        if m.decoding {
            m.cancelled = true;
        }
        m.playback.take()
    };
    drop(playback);
    with_state(|s| s.current_music_path.clear());
}

/// Whether the music mixed is a network source's.
fn is_streaming() -> bool {
    lock(&MUSIC)
        .playback
        .as_ref()
        .is_some_and(|p| matches!(p.stream, SongSource::Net(_)))
}

/// A network source gave up: the local music plays.
pub(super) fn stream_ended() {
    stop_local_music();
    play_random_music(true);
}

/// Pauses the mixing, or goes on (the device was maybe closed meanwhile).
pub(super) fn pause_mixing(paused: bool) {
    {
        let mut m = lock(&MUSIC);
        if m.paused == paused {
            return;
        }
        m.paused = paused;
        if paused || !m.loaded() {
            return;
        }
    }
    if open_music_device()
        && let Some(device) = lock(&DEVICE).as_mut()
    {
        device.pause(false);
    }
}

/// `togglePause`: pauses the music, or plays it again.
pub fn toggle_pause() {
    if streaming::is_active() {
        streaming::toggle_pause();
        return;
    }
    if !is_initialized() {
        return;
    }
    if is_song_playing() {
        let paused = lock(&MUSIC).paused;
        pause_mixing(!paused);
    } else {
        streaming::retry();
        play_random_music(true);
    }
}

/// `nextSong`.
pub fn next_song() {
    if streaming::is_active() {
        streaming::next();
    } else {
        play_random_music(false);
    }
}

/// `previousSong`: the song played before (the last songs are known when
/// there are enough of them, see [`LAST_PLAYED_SIZE`]).
pub fn previous_song() {
    if streaming::is_active() {
        streaming::previous();
        return;
    }
    if !is_initialized() {
        return;
    }
    // mLastPlayed starts with the current song
    let path = with_state(|s| {
        let path = s.last_played.get(1).cloned()?;
        s.last_played.pop_front();
        s.playing_system_theme_song.clear();
        Some(path)
    });
    if let Some(path) = path {
        play_music(&path);
        play_song(&path);
    }
}

/// `getMusicInfo`: what plays, from a network source or the local files.
pub(crate) fn music_info() -> streaming::Info {
    if let Some(info) = streaming::info() {
        return info;
    }
    if !is_song_playing() {
        return streaming::Info::default();
    }
    let paused = lock(&MUSIC).paused;
    streaming::Info {
        title: get_song_name(),
        paused,
        playing: !paused,
        ..streaming::Info::default()
    }
}

/// `prepareGameLaunch`: before the [`deinit`] of a game launch.
pub fn prepare_game_launch() {
    *lock(&KEEP_STREAMING) = streaming::prepare_game_launch();
}

/// `setSongName`: a new name is shown as a toast (`Window::
/// processSongTitleNotifications`) with `audio.display_titles`.
pub(super) fn set_song_name(song: &str) {
    let changed = with_state(|s| {
        if s.current_song == song {
            return false;
        }
        s.current_song = song.to_owned();
        true
    });
    if changed {
        show_song_title();
    }
}

/// `Window::processSongTitleNotifications` (when the name changed).
fn show_song_title() {
    if settings::get_bool("audio.display_titles") {
        let song_name = get_song_name();
        if !song_name.is_empty() {
            // _("Now playing: ") +
            window::display_notification_message(&format!("{SONG_TITLE_ICON}  {song_name}"), -1);
        }
    }
}

/// `playSong`: the name of `song` (see `song_title`) becomes the song
/// name.
fn play_song(song: &str) {
    // Batocera quirk: compares the path with the current name
    if with_state(|s| s.current_song == song) {
        return;
    }

    if song.is_empty() {
        with_state(|s| s.current_song.clear());
        return;
    }

    set_song_name(&song_title::song_name(song));
}

/// `changePlaylist(theme, force = false)`: the music of the system whose
/// theme is `theme`. `system_theme_folder` is the system's theme folder
/// (`getSystemThemeFolder` of a Batocera theme wins).
pub fn change_playlist(theme: &ThemeData, system_theme_folder: &str, force: bool) {
    let folder = match theme.system_theme_folder() {
        "" => system_theme_folder,
        f => f,
    };
    let unchanged = with_state(|s| {
        if !force && s.system_name == folder {
            return true;
        }
        s.system_name = folder.to_owned();
        s.current_theme_music_directory.clear();
        if force {
            s.playlist = None;
        }
        false
    });
    if unchanged {
        return;
    }

    if !background_music() {
        return;
    }

    // Batocera: a stream plays the same for every system, and goes on
    // after a game
    if streaming::is_active() || streaming::selected().is_some() {
        play_random_music(true);
        if streaming::is_active() {
            return;
        }
    }

    let elem = theme.get_element("system", "directory", "sound");

    if settings::get_bool("audio.thememusics") {
        if let Some(elem) = elem
            && elem.has("path")
            && !settings::get_bool("audio.persystem")
        {
            let dir = elem.get_string("path").to_owned();
            with_state(|s| s.current_theme_music_directory = dir);
        }

        let mut bg_sound = String::new();

        if let Some(elem) = theme.get_element("system", "bgsound", "sound")
            && elem.has("path")
            && fs::exists(elem.get_string("path"))
        {
            bg_sound = fs::get_canonical_path(elem.get_string("path"));
            if bg_sound == get_current_song_path() {
                return;
            }
        }

        // Found a music for the system
        if !bg_sound.is_empty() {
            with_state(|s| s.playing_system_theme_song = bg_sound.clone());
            play_music(&bg_sound);
            return;
        }
    }

    let playing_theme_song = with_state(|s| !s.playing_system_theme_song.is_empty());
    if force || playing_theme_song || settings::get_bool("audio.persystem") {
        play_random_music(false);
    }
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

    pub(crate) fn open_fake(
        spec: &AudioSpec,
        cb: MixCallback,
    ) -> Result<Box<dyn AudioDevice>, String> {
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
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| i16::from_le_bytes([c[0], c[1]]))
            .collect()
    }

    /// Sets up the fake device and the settings; hold the guard.
    pub(crate) fn setup() -> crate::core::test_lock::TestLock {
        let guard = file_system_util::test_home_lock();
        audio::set_device_factory(Some(open_fake));
        settings::set_bool("EnableSounds", true);
        *lock(&SOURCE) = None;
        deinit();
        guard
    }

    /// Whether an [`open_exclusive`] device holds the output.
    static EXCLUSIVE_OPEN: AtomicBool = AtomicBool::new(false);

    /// A device of an output that takes one opener (an ALSA `hw` device
    /// without a sound server); otherwise the fake device.
    struct Exclusive;

    impl AudioDevice for Exclusive {
        fn pause(&mut self, pause_on: bool) {
            FAKE_PAUSED.store(pause_on, Ordering::SeqCst);
        }
        fn status(&self) -> AudioStatus {
            Fake.status()
        }
    }

    impl Drop for Exclusive {
        fn drop(&mut self) {
            EXCLUSIVE_OPEN.store(false, Ordering::SeqCst);
        }
    }

    /// Opens an [`Exclusive`] device: fails while one is open.
    pub(crate) fn open_exclusive(
        spec: &AudioSpec,
        cb: MixCallback,
    ) -> Result<Box<dyn AudioDevice>, String> {
        if EXCLUSIVE_OPEN.swap(true, Ordering::SeqCst) {
            return Err("ALSA: Couldn't open audio device: Device or resource busy".into());
        }
        open_fake(spec, cb)?;
        Ok(Box::new(Exclusive))
    }

    /// [`setup`] with an exclusive output.
    pub(crate) fn setup_exclusive() -> crate::core::test_lock::TestLock {
        let guard = setup();
        EXCLUSIVE_OPEN.store(false, Ordering::SeqCst);
        audio::set_device_factory(Some(open_exclusive));
        guard
    }

    /// A video's sound: adds 1000 to the first 64 samples of the chunk.
    fn source_1000(stream: &mut [u8]) {
        audio::mix_samples_s16(stream, &[1000; 64], MIX_MAXVOLUME);
    }

    #[test]
    fn a_source_opens_the_exclusive_device_and_lets_it_close() {
        let _guard = setup_exclusive();
        // whatever EnableSounds says
        settings::set_bool("EnableSounds", false);
        assert_eq!(get_audio_status(), AudioStatus::Stopped);
        let opens = *lock(&FAKE_OPENS);
        assert!(attach_source(source_1000));
        assert_eq!(*lock(&FAKE_OPENS), opens + 1);
        assert_eq!(get_audio_status(), AudioStatus::Playing);
        assert_eq!(run_callback(16), [1000; 8]);
        assert_eq!(get_audio_status(), AudioStatus::Playing);

        // neither stop nor PowerSaver stop it
        stop();
        power_saver::get_timeout();
        assert_eq!(get_audio_status(), AudioStatus::Playing);
        assert_eq!(run_callback(16), [1000; 8]);

        // detached: the device pauses itself, PowerSaver closes it
        detach_source();
        assert_eq!(run_callback(16), [0; 8]);
        assert_eq!(get_audio_status(), AudioStatus::Paused);
        power_saver::get_timeout();
        assert_eq!(get_audio_status(), AudioStatus::Stopped);
        assert!(!EXCLUSIVE_OPEN.load(Ordering::SeqCst));
        settings::set_bool("EnableSounds", true);
        audio::set_device_factory(None);
    }

    #[test]
    fn an_attached_source_mixes_with_the_music_and_sounds() {
        let home = MusicHome::new();
        EXCLUSIVE_OPEN.store(false, Ordering::SeqCst);
        audio::set_device_factory(Some(open_exclusive));
        home.song("a.wav", 10000, 10000);
        play_random_music(true);
        with_state(|s| s.reset_volume = false);
        lock(&MUSIC).playback.as_mut().unwrap().fade_step = 100;
        let opens = *lock(&FAKE_OPENS);

        // the device the music opened: no second open
        assert!(attach_source(source_1000));
        assert_eq!(*lock(&FAKE_OPENS), opens);
        let dir = tempfile::tempdir().unwrap();
        let sound = Sound::get(&write_wav(&dir, "s.wav", &[30000, -30000]));
        sound.play();
        // the music, the sounds, then the source, each saturated
        assert_eq!(
            run_callback(16),
            [32767, -19000, 11000, 11000, 11000, 11000, 11000, 11000]
        );
        detach_source();
        assert_eq!(run_callback(16), [10000; 8]);
        drop(home);
    }

    #[test]
    fn deinit_keeps_an_attached_source_playing() {
        let _guard = setup_exclusive();
        assert!(attach_source(source_1000));
        let opens = *lock(&FAKE_OPENS);
        deinit();
        // closed then opened again for the source, as VLC's own output
        // played on; the music stays stopped
        assert_eq!(*lock(&FAKE_OPENS), opens + 1);
        assert!(!is_initialized());
        assert_eq!(get_audio_status(), AudioStatus::Playing);
        assert_eq!(run_callback(16), [1000; 8]);
        detach_source();
        deinit();
        assert_eq!(get_audio_status(), AudioStatus::Stopped);
        resume_music();
        audio::set_device_factory(None);
    }

    #[test]
    fn no_source_is_attached_without_a_device() {
        let _guard = setup_exclusive();
        // another program holds the output
        EXCLUSIVE_OPEN.store(true, Ordering::SeqCst);
        assert!(!attach_source(source_1000));
        assert!(!has_source());
        assert_eq!(get_audio_status(), AudioStatus::Stopped);
        EXCLUSIVE_OPEN.store(false, Ordering::SeqCst);
        audio::set_device_factory(None);
    }

    pub(crate) fn write_wav(dir: &tempfile::TempDir, name: &str, samples: &[i16]) -> String {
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

    // Batocera's music --------------------------------------------------------

    use crate::core::window;

    /// A music home: `~/.emulationstation/music` and the settings.
    struct MusicHome {
        _guard: crate::core::test_lock::TestLock,
        home: tempfile::TempDir,
    }

    impl MusicHome {
        fn new() -> Self {
            let guard = setup();
            let home = tempfile::tempdir().unwrap();
            file_system_util::set_home_path(home.path().to_str().unwrap());
            std::fs::create_dir_all(home.path().join(".emulationstation/music")).unwrap();
            settings::set_bool("audio.bgmusic", true);
            settings::set_bool("audio.persystem", false);
            settings::set_bool("audio.thememusics", true);
            settings::set_bool("audio.display_titles", true);
            settings::set_bool("audio.useFavoriteMusic", false);
            settings::set_int("MusicVolume", 100);
            VIDEO_PLAYING.store(false, Ordering::SeqCst);
            resume_music();
            Self {
                _guard: guard,
                home,
            }
        }

        fn music_dir(&self) -> String {
            format!(
                "{}/.emulationstation/music",
                self.home.path().to_str().unwrap()
            )
        }

        /// A WAV song of `frames` stereo frames of `value`.
        fn song(&self, rel: &str, frames: usize, value: i16) -> String {
            let path = format!("{}/{rel}", self.music_dir());
            std::fs::create_dir_all(file_system_util::get_parent(&path)).unwrap();
            std::fs::write(
                &path,
                wav(1, 2, 44100, 16, 4, &s16(&vec![value; frames * 2])),
            )
            .unwrap();
            path
        }
    }

    impl Drop for MusicHome {
        fn drop(&mut self) {
            deinit();
            resume_music();
            with_state(|s| *s = MusicState::new());
            audio::set_device_factory(None);
        }
    }

    fn playback_id() -> Option<u64> {
        lock(&MUSIC).playback.as_ref().map(|p| p.id)
    }

    /// Runs what the audio thread posted to the UI thread; returns the
    /// toasts.
    fn run_posted() -> Vec<String> {
        let Some(mut posted) = window::take_posted() else {
            return Vec::new();
        };
        window::process_posted_functions(&mut posted);
        let mut messages: Vec<String> = posted.messages.into_iter().map(|(m, _)| m).collect();
        // what the posted functions queued themselves
        if let Some(more) = window::take_posted() {
            messages.extend(more.messages.into_iter().map(|(m, _)| m));
        }
        messages
    }

    #[test]
    fn music_volume_is_logarithmic() {
        let _guard = setup();
        for (linear, volume) in [(0, 0), (1, 0), (50, 7), (80, 40), (100, 128), (128, 128)] {
            settings::set_int("MusicVolume", linear);
            assert_eq!(get_max_music_volume(), volume, "{linear}");
        }
    }

    #[test]
    fn video_lowers_the_music_and_restores_it() {
        let _guard = setup();
        MAX_MUSIC_VOLUME.store(100, Ordering::SeqCst);
        VIDEO_PLAYING.store(true, Ordering::SeqCst);
        let mut v = 100.0f32;
        update_music_volume(&mut v, 80.0);
        assert_eq!(v, 90.0);
        for _ in 0..20 {
            update_music_volume(&mut v, 80.0);
        }
        assert_eq!(v, 5.0, "5 % of the maximum");
        VIDEO_PLAYING.store(false, Ordering::SeqCst);
        update_music_volume(&mut v, 16.0);
        assert_eq!(v, 7.0);
        for _ in 0..100 {
            update_music_volume(&mut v, 16.0);
        }
        assert_eq!(v, 100.0);
        // a lower maximum applies at once
        MAX_MUSIC_VOLUME.store(40, Ordering::SeqCst);
        update_music_volume(&mut v, 16.0);
        assert_eq!(v, 40.0);
        // tiny maximum: the minimum is 1
        MAX_MUSIC_VOLUME.store(10, Ordering::SeqCst);
        VIDEO_PLAYING.store(true, Ordering::SeqCst);
        for _ in 0..10 {
            update_music_volume(&mut v, 80.0);
        }
        assert_eq!(v, 1.0);
        VIDEO_PLAYING.store(false, Ordering::SeqCst);
        MAX_MUSIC_VOLUME.store(MIX_MAXVOLUME, Ordering::SeqCst);
    }

    #[test]
    fn set_video_playing_follows_the_settings() {
        let home = MusicHome::new();
        settings::set_bool("VideoAudio", true);
        settings::set_bool("VideoLowersMusic", true);
        set_video_playing(true);
        assert!(VIDEO_PLAYING.load(Ordering::SeqCst));
        set_video_playing(false);
        assert!(!VIDEO_PLAYING.load(Ordering::SeqCst));
        settings::set_bool("VideoLowersMusic", false);
        set_video_playing(true);
        assert!(!VIDEO_PLAYING.load(Ordering::SeqCst));
        drop(home);
    }

    #[test]
    fn no_music_opens_nothing() {
        let home = MusicHome::new();
        let opens = *lock(&FAKE_OPENS);
        play_random_music(true);
        assert!(!is_song_playing());
        assert_eq!(*lock(&FAKE_OPENS), opens, "no device without a song");
        assert_eq!(get_audio_status(), AudioStatus::Stopped);

        // off: the folders are not even listed
        home.song("a.wav", 10, 1);
        settings::set_bool("audio.bgmusic", false);
        with_state(|s| s.playlist = None);
        play_random_music(true);
        assert!(!is_song_playing());
        assert!(with_state(|s| s.playlist.is_none()));
        drop(home);
    }

    #[test]
    fn a_song_plays_with_a_fade_in_and_its_title() {
        let home = MusicHome::new();
        let path = home.song("Green Hill.wav", 10000, 1100);
        let opens = *lock(&FAKE_OPENS);
        play_random_music(true);
        assert!(is_song_playing());
        assert_eq!(*lock(&FAKE_OPENS), opens + 1);
        assert_eq!(get_current_song_path(), path);
        assert_eq!(get_song_name(), "Green Hill");
        assert_eq!(get_audio_status(), AudioStatus::Playing);
        assert!(!INSTANCE.load(Ordering::SeqCst), "sounds untouched");
        let toasts = run_posted();
        assert_eq!(toasts, [format!("{SONG_TITLE_ICON}  Green Hill")]);

        // 4096-frame chunks: 11 fade-in steps of the volume (128)
        let out = run_callback(16384);
        assert!(out.iter().all(|&s| s == (1100 * 11) / 128));
        let out = run_callback(16384);
        assert!(out.iter().all(|&s| s == (1100 * 23) / 128));
        for _ in 0..9 {
            run_callback(16384);
        }
        // the song keeps the device playing; PowerSaver leaves it alone
        power_saver::get_timeout();
        assert_eq!(get_audio_status(), AudioStatus::Playing);

        // continue_if_playing keeps the song
        let id = playback_id();
        play_random_music(true);
        assert_eq!(playback_id(), id);
        drop(home);
    }

    #[test]
    fn sounds_mix_over_the_music() {
        let home = MusicHome::new();
        home.song("a.wav", 10000, 10000);
        settings::set_int("MusicVolume", 100);
        play_random_music(true);
        with_state(|s| s.reset_volume = false);
        lock(&MUSIC).playback.as_mut().unwrap().fade_step = 100;
        let dir = tempfile::tempdir().unwrap();
        let sound = Sound::get(&write_wav(&dir, "s.wav", &[30000, -30000]));
        sound.play();
        let out = run_callback(16);
        assert_eq!(
            out,
            [32767, -20000, 10000, 10000, 10000, 10000, 10000, 10000]
        );
        drop(home);
    }

    #[test]
    fn songs_are_stopped_or_replaced_while_they_are_decoded() {
        let home = MusicHome::new();
        let a = home.song("a.wav", 10000, 100);
        let b = home.song("b.wav", 10000, 200);
        play_music(&a);
        // the audio thread takes the song out to decode a chunk (from a
        // stalled disk); the UI thread does not wait for it to stop it
        let pb = take_for_decoding(&mut lock(&MUSIC)).unwrap();
        assert!(is_song_playing());
        stop_music(false);
        assert!(!is_song_playing());
        assert!(get_current_song_path().is_empty());
        // back from decoding: dropped, not played again
        assert!(return_after_decoding(pb).is_some());
        assert!(!is_song_playing());
        assert_eq!(playback_id(), None);

        // replaced while decoded: the new song stays
        play_music(&a);
        let pb = take_for_decoding(&mut lock(&MUSIC)).unwrap();
        play_music(&b);
        let second = playback_id();
        assert!(second.is_some());
        assert!(return_after_decoding(pb).is_some());
        assert_eq!(playback_id(), second);
        assert_eq!(get_current_song_path(), b);

        // decoded and put back
        let pb = take_for_decoding(&mut lock(&MUSIC)).unwrap();
        assert!(return_after_decoding(pb).is_none());
        assert_eq!(playback_id(), second);
        drop(home);
    }

    #[test]
    fn the_end_of_a_song_starts_another() {
        let home = MusicHome::new();
        home.song("a.wav", 5000, 1);
        play_random_music(true);
        let first = playback_id().unwrap();
        run_posted();
        // 5000 frames: the second chunk ends the song
        run_callback(16384);
        assert!(run_posted().is_empty());
        run_callback(16384);
        assert!(lock(&MUSIC).playback.as_ref().unwrap().finished);
        // silence until the UI thread acts; the device keeps running
        assert!(run_callback(16384).iter().all(|&s| s == 0));
        assert_eq!(get_audio_status(), AudioStatus::Playing);
        // musicEnd_callback: the same title does not toast again
        assert!(run_posted().is_empty());
        let second = playback_id().unwrap();
        assert_ne!(first, second);
        assert!(!lock(&MUSIC).playback.as_ref().unwrap().finished);
        // a stale end is ignored
        music_end(first);
        assert_eq!(playback_id(), Some(second));
        drop(home);
    }

    #[test]
    fn deinit_stops_the_music_until_resumed() {
        let home = MusicHome::new();
        home.song("a.wav", 5000, 1);
        play_random_music(true);
        assert!(is_song_playing());
        deinit();
        assert!(!is_song_playing());
        assert!(!is_initialized());
        assert_eq!(get_audio_status(), AudioStatus::Stopped);
        assert_eq!(get_current_song_path(), "");
        play_random_music(true);
        assert!(!is_song_playing());
        resume_music();
        play_random_music(true);
        assert!(is_song_playing());
        // FRONTEND MUSIC off
        stop_music(true);
        assert!(!is_song_playing());
        assert!(!run_callback(16384).iter().any(|&s| s != 0));
        assert_eq!(get_audio_status(), AudioStatus::Paused);
        power_saver::get_timeout();
        assert_eq!(get_audio_status(), AudioStatus::Stopped);
        assert!(is_initialized(), "closing the idle device is not a deinit");
        drop(home);
    }

    #[test]
    fn unplayable_songs_are_skipped() {
        let home = MusicHome::new();
        let good = home.song("b.wav", 100, 1);
        std::fs::write(format!("{}/a.xm", home.music_dir()), b"Extended Module: x").unwrap();
        std::fs::write(format!("{}/c.mp3", home.music_dir()), b"not an mp3").unwrap();
        for _ in 0..10 {
            stop_music(false);
            with_state(|s| s.current_song.clear());
            play_random_music(false);
            assert_eq!(get_current_song_path(), good);
        }
        drop(home);
    }

    #[test]
    fn last_played_history() {
        let home = MusicHome::new();
        // history of floor(5 * 0.4) = 2, plus one (Batocera's order)
        for song in ["a", "b", "c", "d"] {
            add_last_played(song, 5);
        }
        assert_eq!(with_state(|s| s.last_played.clone()), ["d", "c", "b"]);
        assert!(song_was_played_recently("b"));
        assert!(!song_was_played_recently("a"));
        // too few songs to bother
        add_last_played("x", 2);
        assert!(!song_was_played_recently("x"));

        // a played song enters the history (5 songs: size 2)
        for name in ["a", "b", "c", "d", "e"] {
            home.song(&format!("{name}.wav"), 10, 1);
        }
        with_state(|s| s.last_played.clear());
        play_random_music(false);
        let picked = get_current_song_path();
        assert!(song_was_played_recently(&picked));
        drop(home);
    }

    #[test]
    fn per_system_folders() {
        let home = MusicHome::new();
        let root = home.song("root.wav", 10, 1);
        let snes = home.song("snes/x.wav", 10, 1);
        let nes = home.song("nes/deep/y.wav", 10, 1);
        with_state(|s| s.system_name = "snes".into());
        assert_eq!(music_files(), [nes.clone(), root.clone(), snes.clone()]);
        settings::set_bool("audio.persystem", true);
        assert_eq!(music_files(), [root.clone(), snes.clone()]);
        with_state(|s| s.system_name = "nes".into());
        // "deep" is not named after the system
        assert_eq!(music_files(), std::slice::from_ref(&root));
        // the walk is kept while the playlist is the same
        std::fs::remove_file(&root).unwrap();
        assert_eq!(music_files(), [root]);
        drop(home);
    }

    #[test]
    fn theme_music_folder_and_system_song() {
        let home = MusicHome::new();
        crate::core::components::test_util::screen();
        home.song("user.wav", 10, 1);
        let theme_dir = tempfile::tempdir().unwrap();
        let theme_song = format!("{}/theme.wav", theme_dir.path().to_str().unwrap());
        std::fs::write(&theme_song, wav(1, 2, 44100, 16, 4, &s16(&[5; 20]))).unwrap();
        let folder = format!("{}/songs", theme_dir.path().to_str().unwrap());
        std::fs::create_dir_all(&folder).unwrap();
        let in_folder = format!("{folder}/t.wav");
        std::fs::copy(&theme_song, &in_folder).unwrap();

        let with_folder = crate::core::components::test_util::theme(&format!(
            r#"<view name="system"><sound name="directory"><path>{folder}</path></sound></view>"#
        ));
        // first system: the theme folder wins over the user's music
        change_playlist(&with_folder, "snes", false);
        assert_eq!(get_current_song_path(), in_folder);
        // same system again: nothing
        let id = playback_id();
        change_playlist(&with_folder, "snes", false);
        assert_eq!(playback_id(), id);

        // a system song loops for its system
        let with_song = crate::core::components::test_util::theme(&format!(
            r#"<view name="system"><sound name="bgsound"><path>{theme_song}</path></sound></view>"#
        ));
        change_playlist(&with_song, "nes", false);
        let canonical = file_system_util::get_canonical_path(&theme_song);
        assert_eq!(get_current_song_path(), canonical);
        let id = playback_id();
        lock(&MUSIC).playback.as_mut().unwrap().finished = true;
        music_end(id.unwrap());
        assert_eq!(get_current_song_path(), canonical);
        assert_ne!(playback_id(), id);
        // forced on the same song: kept
        let id = playback_id();
        change_playlist(&with_song, "nes", true);
        assert_eq!(playback_id(), id);

        // leaving a system song: random music again
        let plain = crate::core::components::test_util::theme("");
        change_playlist(&plain, "megadrive", false);
        assert!(get_current_song_path().ends_with("/user.wav"));
        // then other systems keep the song
        let id = playback_id();
        change_playlist(&plain, "gb", false);
        assert_eq!(playback_id(), id);

        // without PLAY SYSTEM-SPECIFIC MUSIC the theme is ignored
        settings::set_bool("audio.thememusics", false);
        change_playlist(&with_song, "nes", true);
        assert!(get_current_song_path().ends_with("/user.wav"));
        drop(home);
    }

    #[test]
    fn favorites_only() {
        let home = MusicHome::new();
        home.song("a.wav", 10, 1);
        let fav = home.song("fav.wav", 10, 1);
        assert!(favorite_music::save_song_to_favorites(&fav, "fav"));
        settings::set_bool("audio.useFavoriteMusic", true);
        for _ in 0..5 {
            play_random_music(false);
            assert_eq!(get_current_song_path(), fav);
        }
        // an empty playlist turns the setting off
        assert!(favorite_music::remove_song_from_favorites(&fav, "fav"));
        assert!(!settings::get_bool("audio.useFavoriteMusic"));
        settings::set_bool("audio.useFavoriteMusic", true);
        play_random_music(false);
        assert!(!settings::get_bool("audio.useFavoriteMusic"));
        drop(home);
    }

    #[test]
    fn titles_can_be_hidden() {
        let home = MusicHome::new();
        home.song("a.wav", 10, 1);
        settings::set_bool("audio.display_titles", false);
        play_random_music(true);
        assert_eq!(get_song_name(), "a");
        assert!(run_posted().is_empty());
        drop(home);
    }

    /// A video stopped by a thread-local destructor after the music state
    /// is gone (a screensaver dropped by `exit`) leaves the music alone
    /// instead of aborting on the destroyed thread-local.
    #[test]
    fn a_video_stopping_after_the_music_state_is_destroyed() {
        struct StopsAVideo;
        impl Drop for StopsAVideo {
            fn drop(&mut self) {
                set_video_playing(false);
            }
        }
        thread_local! {
            static VIDEO: RefCell<Option<StopsAVideo>> = const { RefCell::new(None) };
        }
        std::thread::spawn(|| {
            // registered first, destroyed after the music state
            VIDEO.with(|v| *v.borrow_mut() = Some(StopsAVideo));
            STATE.with(|_| {});
        })
        .join()
        .unwrap();
    }
}
