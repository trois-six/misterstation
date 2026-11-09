//! Port of `es-core/src/Sound.{h,cpp}`: a sound effect loaded from a WAV
//! file, converted once to the device format (16-bit stereo 44.1 kHz) and
//! mixed by the [`audio_manager`](super::audio_manager).
//!
//! `std::shared_ptr<Sound>` is `Arc<Sound>`: sounds are shared with the
//! audio thread. ES guards the sample state with `SDL_LockAudio`; here each
//! sound's state sits behind its own mutex, taken by the mixer while it
//! mixes that sound (lock order: the sound list, then a sound).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use log::{error, info};

use super::audio::{self, AUDIO_S16, AudioSpec, cvt};
use super::audio_manager;
use super::settings;
use super::theme_data::ThemeData;

/// The most memory a sound's samples may take, decoded or converted:
/// 32 MiB, about 3 minutes of 16-bit stereo 44.1 kHz (theme sounds last a
/// second or two; songs are streamed by the music player instead).
///
/// ES bug fixed: ES loads and converts any sound whole, and a small file
/// can ask for gigabytes: a FLAC or ADPCM WAV of silence, or a WAV at
/// 1 Hz resampled to 44.1 kHz (x 44100). Larger sounds fail to load.
pub(crate) const MAX_SOUND_BYTES: usize = 32 << 20;

/// `Sound::sMap`: every sound ever requested, by path (never emptied).
static S_MAP: Mutex<BTreeMap<String, Arc<Sound>>> = Mutex::new(BTreeMap::new());

/// The members of ES's `Sound` that the mixer reads and writes.
#[derive(Debug, Default)]
pub(crate) struct SoundState {
    path: String,
    sample_format: AudioSpec,
    sample_data: Option<Arc<[u8]>>,
    sample_pos: u32,
    sample_length: u32,
    playing: bool,
}

impl SoundState {
    pub(crate) fn is_playing(&self) -> bool {
        self.playing
    }

    pub(crate) fn get_data(&self) -> Option<&[u8]> {
        self.sample_data.as_deref()
    }

    pub(crate) fn get_position(&self) -> u32 {
        self.sample_pos
    }

    pub(crate) fn set_position(&mut self, new_position: u32) {
        self.sample_pos = new_position;
        if self.sample_pos >= self.sample_length {
            //got to or beyond the end of the sample. stop playing
            self.playing = false;
            self.sample_pos = 0;
        }
    }

    pub(crate) fn get_length(&self) -> u32 {
        self.sample_length
    }
}

/// `class Sound`.
#[derive(Debug)]
pub struct Sound {
    state: Mutex<SoundState>,
}

impl Sound {
    /// `Sound::get`: the cached sound for `path`, created (and registered
    /// with the audio manager) on first use.
    pub fn get(path: &str) -> Arc<Sound> {
        if let Some(sound) = Self::map().get(path) {
            return sound.clone();
        }

        let sound = Arc::new(Sound::new(path));
        // ES: AudioManager::getInstance()->registerSound(sound), which works
        // even when getInstance() returns null (EnableSounds off):
        // registerSound only touches static members.
        audio_manager::register_sound(&sound);
        Self::map().insert(path.to_string(), sound.clone());
        sound
    }

    /// `Sound::getFromTheme`: the sound of element `element` (type "sound",
    /// property "path") of `view`, or the empty sound.
    pub fn get_from_theme(theme: &ThemeData, view: &str, element: &str) -> Arc<Sound> {
        info!(" req sound [{view}.{element}]");

        let elem = theme.get_element(view, element, "sound");
        match elem {
            Some(elem) if elem.has("path") => Self::get(elem.get_string("path")),
            _ => {
                info!("   (missing)");
                Self::get("")
            }
        }
    }

    fn map() -> MutexGuard<'static, BTreeMap<String, Arc<Sound>>> {
        S_MAP.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn new(path: &str) -> Self {
        let sound = Self {
            state: Mutex::new(SoundState::default()),
        };
        sound.load_file(path);
        sound
    }

    /// `SDL_LockAudio` for this sound.
    pub(crate) fn lock_state(&self) -> MutexGuard<'_, SoundState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `loadFile`.
    pub fn load_file(&self, path: &str) {
        self.lock_state().path = path.to_string();
        self.init();
    }

    /// `init`: loads and converts the WAV file.
    pub fn init(&self) {
        if self.lock_state().sample_data.is_some() {
            self.deinit();
        }

        let path = self.lock_state().path.clone();
        if path.is_empty() {
            return;
        }

        //load wav file via SDL
        let wave = match load_sound_file(&path) {
            Ok(w) => w,
            Err(e) => {
                error!("Error loading sound \"{path}\"!\n\t{e}");
                return;
            }
        };
        //build conversion buffer
        // ES bug fixed: ES ignores the result of SDL_BuildAudioCVT. When it
        // fails (more than 8 channels, absurd rates) SDL has zeroed the
        // conversion, ES copies the data into a zero-sized buffer (a heap
        // overflow) and SDL_ConvertAudio returns it unconverted: the raw
        // data was played as 16-bit stereo 44.1 kHz noise. The failure goes
        // to ES's "Error converting sound" branch instead (otherwise
        // unreachable: SDL_ConvertAudio only fails without a buffer).
        //convert buffer to stereo, 16bit, 44.1kHz
        let converted = match cvt::build_audio_cvt(
            wave.spec.format,
            wave.spec.channels,
            wave.spec.freq,
            AUDIO_S16,
            2,
            44100,
        )
        .and_then(|cvt| {
            // see MAX_SOUND_BYTES
            if wave.data.len() as f64 * cvt.len_ratio > MAX_SOUND_BYTES as f64 {
                Err("Sound too large".to_string())
            } else {
                Ok(cvt)
            }
        }) {
            Ok(cvt) => cvt.convert(&wave.data),
            Err(e) => {
                error!(
                    "Error converting sound \"{path}\" to 44.1kHz, 16bit, stereo format!\n\t{e}"
                );
                return;
            }
        };

        //worked. set up member data
        let mut st = self.lock_state();
        st.sample_length = converted.len() as u32;
        st.sample_data = Some(converted.into());
        st.sample_pos = 0;
        st.sample_format.channels = 2;
        st.sample_format.freq = 44100;
        st.sample_format.format = AUDIO_S16;
    }

    /// `deinit`.
    pub fn deinit(&self) {
        let mut st = self.lock_state();
        st.playing = false;

        if st.sample_data.is_some() {
            st.sample_data = None;
            st.sample_length = 0;
            st.sample_pos = 0;
        }
    }

    /// `play`.
    pub fn play(&self) {
        if self.lock_state().sample_data.is_none() {
            return;
        }

        if !settings::get_bool("EnableSounds") {
            return;
        }

        audio_manager::get_instance();

        {
            let mut st = self.lock_state();
            if st.playing {
                //replay from start. rewind the sample to the beginning
                st.sample_pos = 0;
            } else {
                //flag our sample as playing
                st.playing = true;
            }
        }
        //tell the AudioManager to start playing samples
        audio_manager::play();
    }

    /// `isPlaying`.
    pub fn is_playing(&self) -> bool {
        self.lock_state().is_playing()
    }

    /// `stop`.
    pub fn stop(&self) {
        //flag our sample as playing and rewind its position
        let mut st = self.lock_state();
        st.playing = false;
        st.sample_pos = 0;
    }

    /// `getData`: the converted samples (`AUDIO_S16` stereo 44.1 kHz).
    pub fn get_data(&self) -> Option<Arc<[u8]>> {
        self.lock_state().sample_data.clone()
    }

    /// `getPosition`, in bytes.
    pub fn get_position(&self) -> u32 {
        self.lock_state().get_position()
    }

    /// `setPosition`: stops the sound at or beyond its end.
    pub fn set_position(&self, new_position: u32) {
        self.lock_state().set_position(new_position);
    }

    /// `getLength`, in bytes.
    pub fn get_length(&self) -> u32 {
        self.lock_state().get_length()
    }

    /// `getLengthMS`.
    pub fn get_length_ms(&self) -> u32 {
        length_ms(self.get_length())
    }

    /// The path the sound was loaded from (`mPath`).
    pub fn path(&self) -> String {
        self.lock_state().path.clone()
    }
}

/// Batocera's `Mix_LoadWAV` (AU9): ES's `SDL_LoadWAV` for WAV files, and
/// the music decoders for Ogg Vorbis, MP3 and FLAC sounds, decoded once
/// and whole (their samples then go through SDL's converter like a WAV's).
/// A `.wav` path is read by ES's loader directly; other paths are
/// recognized from their first bytes.
fn load_sound_file(path: &str) -> Result<audio::wave::Wav, String> {
    let wave = load_sound_data(path)?;
    // see MAX_SOUND_BYTES
    if wave.data.len() > MAX_SOUND_BYTES {
        return Err("Sound too large".into());
    }
    Ok(wave)
}

/// [`load_sound_file`]'s decoding.
fn load_sound_data(path: &str) -> Result<audio::wave::Wav, String> {
    use super::audio::music::{self, Format};
    use super::utils::file_system_util as fs;

    if fs::get_extension(path).eq_ignore_ascii_case(".wav") {
        return audio::wave::load_wav(path);
    }
    let mut head = [0u8; 12];
    let n = std::fs::File::open(path)
        .and_then(|mut f| {
            use std::io::Read;
            let mut n = 0;
            while n < head.len() {
                match f.read(&mut head[n..])? {
                    0 => break,
                    k => n += k,
                }
            }
            Ok(n)
        })
        .unwrap_or(0);
    match music::detect(&head[..n], path) {
        Some(Format::Wav) | None => audio::wave::load_wav(path),
        Some(_) => {
            let decoded = music::decode_all(path, MAX_SOUND_BYTES)?;
            Ok(audio::wave::Wav {
                spec: AudioSpec {
                    freq: decoded.freq,
                    format: AUDIO_S16,
                    channels: decoded.channels,
                    ..AudioSpec::default()
                },
                data: decoded.data,
            })
        }
    }
}

/// `getLengthMS`'s formula.
fn length_ms(sample_length: u32) -> u32 {
    //44100 samples per second, 2 channels (stereo)
    //I have no idea why the *0.75 is necessary, but otherwise it's inaccurate
    // ES quirk: the length is in bytes (2 per sample), hence the odd factor.
    ((sample_length as f32 / 44100.0f32 / 2.0f32 * 0.75f32) * 1000.0) as u32
}

impl Drop for Sound {
    /// `~Sound`.
    fn drop(&mut self) {
        self.deinit();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn length_ms_keeps_es_formula() {
        // one second of 16-bit stereo 44.1 kHz = 176400 bytes -> 1500 ms
        assert_eq!(length_ms(176_400), 1500);
        assert_eq!(length_ms(24_000), 204);
        assert_eq!(length_ms(0), 0);
    }

    #[test]
    fn unconvertible_sounds_are_not_played() {
        use crate::core::audio::wave::test_util::{s16, wav};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.wav");
        let path = path.to_str().unwrap();
        // ES bug fixed: 10 channels cannot be converted; ES played the raw
        // data as stereo
        std::fs::write(path, wav(1, 10, 44100, 16, 20, &s16(&[1000; 40]))).unwrap();
        assert!(audio::wave::load_wav(path).is_ok());
        assert!(Sound::new(path).lock_state().sample_data.is_none());
        std::fs::write(path, wav(1, 1, 44100, 16, 2, &s16(&[1000; 40]))).unwrap();
        assert!(Sound::new(path).lock_state().sample_data.is_some());
    }

    #[test]
    fn sounds_too_large_are_not_loaded() {
        use crate::core::audio::wave::test_util::{s16, wav};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.wav");
        let path = path.to_str().unwrap();
        // ES bug fixed: 1000 frames at 1 Hz are 176 MB at 44.1 kHz
        std::fs::write(path, wav(1, 1, 1, 16, 2, &s16(&[1000; 1000]))).unwrap();
        assert!(audio::wave::load_wav(path).is_ok());
        assert!(Sound::new(path).lock_state().sample_data.is_none());
        // the same at 200 Hz: under 1 MB
        std::fs::write(path, wav(1, 1, 200, 16, 2, &s16(&[1000; 1000]))).unwrap();
        assert!(Sound::new(path).lock_state().sample_data.is_some());
        // data larger than the limit itself
        let big = vec![0u8; MAX_SOUND_BYTES + 4];
        std::fs::write(path, wav(1, 2, 44100, 16, 4, &big)).unwrap();
        assert!(Sound::new(path).lock_state().sample_data.is_none());
    }

    #[test]
    fn sounds_are_recognized_by_content() {
        use crate::core::audio::wave::test_util::{s16, wav};
        let dir = tempfile::tempdir().unwrap();
        // a WAV whatever its name
        let path = dir.path().join("click.snd");
        std::fs::write(&path, wav(1, 2, 44100, 16, 4, &s16(&[9; 8]))).unwrap();
        let sound = Sound::new(path.to_str().unwrap());
        assert_eq!(sound.get_length(), 16);
        // neither a WAV nor a known format
        let path = dir.path().join("click.bin");
        std::fs::write(&path, b"nothing to hear").unwrap();
        assert!(Sound::new(path.to_str().unwrap()).get_data().is_none());

        // Batocera (AU9): Ogg Vorbis, MP3 and FLAC sounds
        #[cfg(feature = "music")]
        for name in ["tone.ogg", "tone.mp3", "tone.flac", "mono22.mp3"] {
            let path = format!("{}/tests/fixtures/audio/{name}", env!("CARGO_MANIFEST_DIR"));
            let sound = Sound::new(&path);
            // about 0.5 s of 16-bit stereo 44.1 kHz
            let len = sound.get_length();
            assert!((86_000..=105_000).contains(&len), "{name}: {len}");
        }
    }

    #[test]
    fn set_position_stops_at_the_end() {
        let mut st = SoundState {
            sample_length: 100,
            playing: true,
            ..SoundState::default()
        };
        st.set_position(40);
        assert!(st.is_playing());
        assert_eq!(st.get_position(), 40);
        st.set_position(100);
        assert!(!st.is_playing());
        assert_eq!(st.get_position(), 0);
    }
}
