---
type: Porting Notes
title: Audio (AudioManager, Sound, output backends, VolumeControl, background music)
description: How ES's AudioManager, Sound and VolumeControl and the SDL2 audio functions they rely on map to MiSTerStation, including the SDL, ALSA, MiSTer and null output backends, and Batocera's background music, favorite songs and sound menus.
tags: [porting, es-core, es-app, audio, sdl, alsa, mister, batocera, music]
status: draft
generated: { by: claude-code/claude-opus-5-6, at: 2026-12-22T17:43:10Z }
sources:
  - { id: features, resource: /research/batocera/features.md, title: "Inventory of Batocera EmulationStation features" }
  - { id: b-audio-manager, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/AudioManager.cpp, title: Batocera AudioManager.cpp }
  - { id: b-sound, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/Sound.cpp, title: Batocera Sound.cpp }
  - { id: b-favorites, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/FavoriteMusicManager.cpp, title: Batocera FavoriteMusicManager.cpp }
  - { id: b-selector, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiFavoriteMusicSelector.cpp, title: Batocera GuiFavoriteMusicSelector.cpp }
  - { id: b-menu, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp, title: Batocera GuiMenu.cpp }
  - { id: b-volume, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/VolumeControl.cpp, title: Batocera VolumeControl.cpp }
  - { id: b-window, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/Window.cpp, title: Batocera Window.cpp }
  - { id: b-screensaver, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/SystemScreenSaver.cpp, title: Batocera SystemScreenSaver.cpp }
  - { id: b-vc, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/views/ViewController.cpp, title: Batocera ViewController.cpp }
  - { id: b-sv, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/views/SystemView.cpp, title: Batocera SystemView.cpp }
  - { id: b-filedata, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/FileData.cpp, title: Batocera FileData.cpp }
  - { id: b-main, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/main.cpp, title: Batocera main.cpp }
  - { id: sdl-mixer-music, resource: https://github.com/libsdl-org/SDL_mixer/blob/release-2.6.3/src/music.c, title: SDL_mixer 2.6 music.c }
  - { id: alsa-lib-mixer, resource: https://github.com/alsa-project/alsa-lib/blob/master/src/mixer/mixer.c, title: alsa-lib mixer.c }
  - { id: es-audio-manager, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/AudioManager.cpp, title: AudioManager.cpp }
  - { id: es-audio-manager-h, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/AudioManager.h, title: AudioManager.h }
  - { id: es-sound, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/Sound.cpp, title: Sound.cpp }
  - { id: es-sound-h, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/Sound.h, title: Sound.h }
  - { id: es-power-saver, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/PowerSaver.cpp, title: PowerSaver.cpp }
  - { id: es-volume-control, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/VolumeControl.cpp, title: VolumeControl.cpp }
  - { id: es-volume-control-h, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/VolumeControl.h, title: VolumeControl.h }
  - { id: sdl-wave, resource: https://github.com/libsdl-org/SDL/blob/release-2.26.0/src/audio/SDL_wave.c, title: SDL 2.26 SDL_wave.c }
  - { id: sdl-audiocvt, resource: https://github.com/libsdl-org/SDL/blob/release-2.26.4/src/audio/SDL_audiocvt.c, title: SDL 2.26.4 SDL_audiocvt.c }
  - { id: sdl-audiotypecvt, resource: https://github.com/libsdl-org/SDL/blob/release-2.26.0/src/audio/SDL_audiotypecvt.c, title: SDL 2.26 SDL_audiotypecvt.c }
  - { id: sdl-channel-converters, resource: https://github.com/libsdl-org/SDL/blob/release-2.26.0/src/audio/SDL_audio_channel_converters.h, title: SDL 2.26 SDL_audio_channel_converters.h }
  - { id: sdl-resampler-filter, resource: https://github.com/libsdl-org/SDL/blob/release-2.26.0/src/audio/SDL_audio_resampler_filter.h, title: SDL 2.26 SDL_audio_resampler_filter.h }
  - { id: sdl-mixer, resource: https://github.com/libsdl-org/SDL/blob/release-2.26.0/src/audio/SDL_mixer.c, title: SDL 2.26 SDL_mixer.c }
  - { id: sdl-audio, resource: https://github.com/libsdl-org/SDL/blob/release-2.26.0/src/audio/SDL_audio.c, title: SDL 2.26 SDL_audio.c }
  - { id: main-audio, resource: https://github.com/MiSTer-devel/Main_MiSTer/blob/master/audio.cpp, title: Main_MiSTer audio.cpp }
  - { id: main-input, resource: https://github.com/MiSTer-devel/Main_MiSTer/blob/master/input.cpp, title: Main_MiSTer input.cpp (MiSTer_cmd volume command) }
  - { id: main-file-io, resource: https://github.com/MiSTer-devel/Main_MiSTer/blob/master/file_io.cpp, title: Main_MiSTer file_io.cpp }
  - { id: kernel-defconfig, resource: https://github.com/MiSTer-devel/Linux-Kernel_MiSTer/blob/master/arch/arm/configs/MiSTer_defconfig, title: MiSTer kernel defconfig }
  - { id: kernel-mraudio, resource: https://github.com/MiSTer-devel/Linux-Kernel_MiSTer/blob/master/sound/drivers/MiSTer-audio-spi.c, title: MiSTer-audio-spi.c kernel driver }
  - { id: template-alsa, resource: https://github.com/MiSTer-devel/Template_MiSTer/blob/master/sys/alsa.sv, title: Template_MiSTer sys/alsa.sv }
  - { id: template-audio-out, resource: https://github.com/MiSTer-devel/Template_MiSTer/blob/master/sys/audio_out.sv, title: Template_MiSTer sys/audio_out.sv }
  - { id: alsa-lib-simple, resource: https://github.com/alsa-project/alsa-lib/blob/master/src/mixer/simple_none.c, title: alsa-lib simple_none.c }
---

# Audio: porting notes

Part of the line-by-line port described in [the architecture](../ARCHITECTURE.md).
ES plays its UI sounds through SDL2's audio API and sets the system volume
through ALSA's simple mixer. Both are reproduced without C libraries on
the DE10-Nano: the SDL functions ES depends on are ported from SDL 2.26,
and ALSA is reached through the kernel ioctls.

## Module mapping

| ES / SDL | Rust | Notes |
|---|---|---|
| `AudioManager` | `core::audio_manager` | module functions over process-wide state |
| `Sound` | `core::sound::Sound` | `std::shared_ptr<Sound>` is `Arc<Sound>` |
| `VolumeControl` | `app::volume_control` | module functions; Linux branch + MiSTer |
| `SDL_LoadWAV` | `core::audio::wave::load_wav` | SDL 2.26 `SDL_wave.c`[^sdl-wave] |
| `SDL_BuildAudioCVT` / `SDL_ConvertAudio` | `core::audio::cvt::{build_audio_cvt, AudioCvt::convert}` | SDL 2.26.4[^sdl-audiocvt] |
| `SDL_MixAudio` (`AUDIO_S16LSB`) | `core::audio::mix_audio_format` | `SDL_mixer.c`[^sdl-mixer] |
| `SDL_InitSubSystem` / `SDL_OpenAudio` / `SDL_PauseAudio` / `SDL_GetAudioStatus` / `SDL_CloseAudio` / `SDL_QuitSubSystem` | `core::audio::{init_subsystem, open_audio, AudioDevice::pause, AudioDevice::status, drop, quit_subsystem}` | backend selected at open |
| `snd_mixer_*` / `snd_mixer_selem_*` | `core::audio::alsa_ctl::{Mixer, SimpleElement}` | kernel control ioctls |
| Batocera `AudioManager` (music) | `core::audio_manager` | music functions beside ES's |
| `Mix_LoadMUS` and SDL_mixer's decoders | `core::audio::music::MusicStream` | streamed, packet by packet |
| `AudioManager::playSong` (names) | `core::audio::song_title::song_name` | ID3v2, ID3v1, tracker titles |
| `FavoriteMusicManager` | `core::audio::favorite_music` | module functions |
| `GuiFavoriteMusicSelector` and the music rows of `GuiMenu` | `app::guis::gui_favorite_music_selector` | through the `menu_stubs` hooks |

## API mapping details

| ES | Rust |
|---|---|
| `AudioManager::getInstance()` | `audio_manager::get_instance() -> bool` (creates it like ES; `true` when it exists) |
| `AudioManager::getInstance()->init()` / `deinit()` / `play()` / `stop()` | `audio_manager::init()` / `deinit()` / `play()` / `stop()` |
| `registerSound(sp)` / `unregisterSound(sp)` | `register_sound(&Arc<Sound>)` / `unregister_sound(&Arc<Sound>)` |
| `mixAudio(void*, Uint8*, int)` | private `mix_audio(&mut [u8]) -> bool` (the device callback) |
| `SDL_GetAudioStatus()` (PowerSaver) | `audio_manager::get_audio_status()` |
| `Sound::get(path)` / `getFromTheme(theme, view, elem)` | `Sound::get(&str)` / `Sound::get_from_theme(&ThemeData, view, elem)` |
| `Sound::getData()` | `get_data() -> Option<Arc<[u8]>>` |
| `getPosition` / `setPosition` / `getLength` / `getLengthMS` | same names, bytes / ms |
| `VolumeControl::getInstance()->getVolume()` / `setVolume(v)` / `init()` / `deinit()` | `volume_control::get_volume()` / `set_volume(v)` / `init()` / `deinit()` |

Additions: `volume_control::{get_instance, watch_changes, raw_to_percent,
percent_to_raw, MisterVolume}`, `Sound::path`, `audio::set_device_factory`
(tests, or a front end bringing its own output).

Batocera's music API:

| Batocera | Rust |
|---|---|
| `AudioManager::isInitialized()` | `audio_manager::is_initialized()` |
| `getInstance()->init()` | `init()` (opens the device), or the lean `resume_music()` (the device opens with the first song) |
| `getInstance()->deinit()` | `deinit()` (also stops and forbids the music) |
| `playRandomMusic(continueIfPlaying)` / `stopMusic(fadeOut)` | `play_random_music(bool)` / `stop_music(bool)` |
| `changePlaylist(theme, force)` | `change_playlist(&ThemeData, system_theme_folder, force)` |
| `isSongPlaying()` / `getSongName()` / `getCurrentSongPath()` | same names, snake case |
| `setVideoPlaying(bool)` / `getMaxMusicVolume()` | `set_video_playing(bool)` / `get_max_music_volume()` |
| `Settings::setInt("MusicVolume")` from the slider | `set_music_volume(linear)` (setting and live volume) |
| `update(deltaTime)`, `songNameChanged()`... | none: the ramp runs on the audio thread, the toast is posted when the name changes |

## AudioManager and Sound

* `init` opens the device with ES's spec: 44100 Hz, `AUDIO_S16` (LSB),
  stereo, 4096 sample frames per callback, paused[^es-audio-manager].
  Failures log ES's messages (`Error initializing SDL audio!`,
  `AudioManager Error - Unable to open SDL audio: ...`).
* `mixAudio` is line for line: silence the stream, for every playing sound
  `restLength = length - position` clipped to the stream, `SDL_MixAudio` at
  `SDL_MIX_MAXVOLUME` (saturating S16 add), `stillPlaying` when the sound
  has more data, then `setPosition`, which stops and rewinds a sound at or
  past its end. When nothing plays, the device pauses itself, unless it
  was resumed while the callback ran (the sound that resumed it plays),
  as SDL's device lock guarantees.
* PowerSaver: `init` registers `power_saver::set_audio_check` with ES's
  `if (SDL_GetAudioStatus() == SDL_AUDIO_PAUSED) getInstance()->deinit();`
  [^es-power-saver]. So, as in ES, the device is closed on the main loop
  iteration after the last sound ended and reopened by the next
  `Sound::play` (through `getInstance()`).
* `Sound::init` loads with the `SDL_LoadWAV` port and converts with the
  `SDL_BuildAudioCVT` + `SDL_ConvertAudio` port to S16 stereo 44.1 kHz.
  `Sound::play` checks `EnableSounds` (as does `getInstance`), exactly where
  ES does[^es-sound]. `sMap` caches every requested path forever.
* Attached source (not in ES, 2026-11-11): `attach_source(fn)` mixes
  another sound into the device after the sounds (`mixAudio` calls it
  last, as a sound server adds VLC's output to ES's): the FFmpeg player's
  video sound on SDL builds, so that the music, the sounds and the video
  play on one SDL device, which an ALSA `hw` device without a sound
  server requires (see the [video notes](core-video.md), "ES bugs
  fixed"). Attaching opens the device with ES's spec when it is closed
  (whatever `EnableSounds` says; Batocera's `init` for the music is not
  run) and resumes it; while a source is attached the callback reports
  playing, `stop` does not pause (as for a song) and `deinit` opens the
  device again after closing it (VLC's own output played on across
  `deinit`; the views stop their videos before a game launches).
  `detach_source` only forgets it: the device pauses itself at its next
  chunk when nothing else plays and PowerSaver closes it, as after a
  sound. One source at a time; nothing is allocated, no thread or device
  exists for it while none is attached.
* Locking replaces `SDL_LockAudio`: each sound's state has its own mutex;
  the mixer holds the sound list then a sound; the device is never paused
  or closed while either is held (both wait for the callback).

## SDL ports

* **WAV loader**: every function of `SDL_wave.c` used by `SDL_LoadWAV`:
  RIFF/WAVE chunk walk with SDL's hints (`SDL_WAVE_RIFF_CHUNK_SIZE`,
  `SDL_WAVE_TRUNCATION`, `SDL_WAVE_FACT_CHUNK`, `SDL_WAVE_CHUNK_LIMIT`, read
  from the environment like `SDL_GetHint`), plain and extensible `fmt `,
  PCM 8/16/24/32 (24 widened to S32), IEEE float 32, A-law, mu-law, MS ADPCM
  and IMA ADPCM, truncation handling, SDL's error texts.
* **Converter**: SDL's filter chain (byteswap, to F32, channel conversion,
  resampler, from F32) with its `len_mult` / `len_ratio` bookkeeping, which
  bounds the resampler's output exactly like SDL's buffer. The resampler is
  SDL's bandlimited sinc (`SDL_ResampleAudio`) with its filter table
  copied verbatim[^sdl-resampler-filter] and its quirk that output frames 0
  and 1 are computed for the same time. Channel converters: every
  `N -> stereo` of SDL[^sdl-channel-converters].
* **SIMD rounding**: SDL runs SSE2 (x86-64) or NEON (ARM) converters.
  They give the scalar code's floats, except `F32 -> S16`, whose 8-sample
  blocks clamp to [-1, 1] before scaling and round to nearest (SSE2) or
  toward zero (NEON), while the scalar code maps <= -1.0 to -32768 and
  truncates[^sdl-audiotypecvt]. The block/tail split assumes SDL's buffer
  is 16-byte aligned (as `new Uint8[]` returns it) and is reproduced per
  target architecture.
* **Verification**: with `--features sdl-bundled`, tests compare
  `SDL_LoadWAV_RW`, `SDL_BuildAudioCVT` and `SDL_ConvertAudio` of the
  bundled SDL 2.26.4 with the ports, byte for byte, over 14 formats (PCM
  8/16/24/32, float with clipping, A-law, mu-law, 1/2/4/6 channels, 8 to
  96 kHz), MS ADPCM, truncated IMA ADPCM and error messages.

## Output backends

`audio::open_audio(spec, callback)` opens SDL's device 1 equivalent,
paused; the backend pulls mixed samples through the callback:

1. **SDL2** (feature `sdl`): ES's raw calls (`SDL_OpenAudio(&spec, NULL)`,
   `SDL_PauseAudio(1)` from the callback...). Errors are ES's. The same
   module (`audio/sdl.rs`) has the program's other SDL audio device,
   `SdlOutput` (`SDL_OpenAudioDevice`, a device of its own with the audio
   subsystem held while it is open, closed on drop): the screen reader's
   speech opens one (the FFmpeg player's sound is mixed into device 1
   instead, see "AudioManager and Sound"). Its callback runs
   the `MixCallback` given at open (boxed as SDL's `userdata`, freed after
   the device is closed) and leaves silence when it returns `false` or
   panics. Every SDL audio call is in that module.
2. **`/dev/MrAudio`** (Linux, no SDL, when present: MiSTer), see below.
3. **ALSA PCM** (Linux, no SDL): the first `/dev/snd/pcmC*D*p` (card 0
   device 0 first, ALSA's default), opened directly with
   `SNDRV_PCM_IOCTL_HW_REFINE` / `HW_PARAMS` / `PREPARE` / `WRITEI_FRAMES`
   / `DRAIN`: interleaved, S16_LE (else S32_LE), stereo, 44100 Hz if
   available (else 48000, ...), and a buffer of about two callback chunks
   like SDL's ALSA backend. Underruns re-`PREPARE`. An existing device
   that cannot be opened (`EBUSY`) is an open error, as with SDL.
4. **Null**: no output device at all; the samples are discarded in real
   time, so sounds still advance, end and release the device.

Backends 2-4 share a writer thread (`threaded.rs`, not compiled with
`sdl` outside tests) doing what SDL's audio
thread does: wait while paused, call the callback for 4096 frames, pause
when it says so, adapt the rate when the hardware does not run at 44.1
kHz (linear interpolation, stateful across chunks:
`linear_resampler.rs`, which the music streams use too), write. Buffers are
allocated at open; the loop does not allocate. The callbacks run
without the output's state lock (the writer thread takes the clients'
mixing state out for the chunk and puts it back), so pausing, resuming
or querying a device never waits for a callback reading a file (the
music on a slow disk). Non-blocking sinks
(MrAudio, null) are paced on the monotonic clock with one chunk queued
ahead; MrAudio asks for less (`PcmSink::max_queued`, 4000 frames, 83
ms) and is written in pieces of half that, each once at most that half
is left to play: `alsa.sv` reads faster than 48 kHz (`hurryup`, +64 Hz
and more) once 16 KiB (4096 frames) are queued and until less than 1 KiB
is left, which ran the FPGA ahead of the writer's clock (2026-11-11; the
queue was one to two chunks, 93 to 186 ms, so it always hurried). Menu
sounds on MiSTer are heard that much earlier; the writer's margin
before an underrun is 42 ms instead of 93 (still to measure on a
DE10-Nano with the music decoding). Closing does not block the UI: the
thread drains (ALSA `DRAIN`) and exits, and the next open joins it first.

**When a chunk is heard** (not in SDL, 2026-11-11): every backend tells
the callback when the first frame of the chunk it fills will be heard,
`audio::chunk_play_time()` (a thread-local set on the audio thread before
the call), which the FFmpeg player synchronizes its picture on (see the
[video notes](core-video.md), "Audio and picture sync"):

* SDL: the callback's time plus two chunks (`2 * samples / freq`, 186 ms
  for ES's spec). SDL has no call for it; its ALSA backend opens the
  hardware with a period of `samples` frames and two periods and calls
  back right after a write returned, with the buffer full (read on the
  Raspberry Pi 4: 4096 and 8192 frames); ffplay assumes the same of every
  SDL backend. A late callback only makes the estimate later.
* native: the chunk's start, now plus the hardware's delay for ALSA
  (`SNDRV_PCM_IOCTL_DELAY`, once per chunk) or the pacing clock's
  position (start plus frames written) for MrAudio and the null device,
  plus, for each call, the client's samples already queued before it in
  the chunk.

The output is **shared**: a device opened while the writer thread runs
(the FFmpeg video player's, beside `AudioManager`'s) becomes another
client of it instead of opening the hardware a second time. Each chunk
(the first device's period converted to the hardware rate) sums every
playing client with saturation; each client keeps its own rate adapter
and a small FIFO, and its callback is called as often as needed to fill a
chunk. This is what PulseAudio or PipeWire do for SDL's devices; without
it, two writers to `/dev/MrAudio` interleave garbage and an ALSA `hw`
device refuses the second one (`EBUSY`), so music and a video's sound
could not play together. The thread exists only while a device is open.

### Kernel interface (no unsafe code here)

The ALSA structures (`snd_ctl_elem_id`, `snd_ctl_elem_info`,
`snd_ctl_elem_value`, `snd_ctl_card_info`, `snd_ctl_event`,
`snd_pcm_hw_params`...) and one safe function per request live in
`core::sys::alsa`: the structures are `Pod` with their padding spelled
out (the 4 bytes before `snd_ctl_elem_value`'s 8-byte aligned union, the
tail of `snd_ctl_elem_list`), and the two that carry a pointer the kernel
follows are built inside `core::sys` from a slice: `ctl_elem_list` fills
a `&mut [ElemId]`, `pcm_writei` takes the bytes of whole frames, so the
kernel cannot read or write outside them. `alsa_ctl`, `alsa_pcm` and
`mraudio` hold no `unsafe`; the devices are opened with std
(`OpenOptions`, close-on-exec), and `/dev/MrAudio` is written with
`Write::write_all` (interrupted writes retried, a 0-byte write an error,
as before).

## MiSTer audio

MiSTer Linux exposes **no ALSA PCM device for the HPS audio path**: the
kernel config enables `snd-dummy` (card 0, silent) and USB audio, and the
HPS path is the `MiSTer-audio-spi` driver (`CONFIG_SND_MISTER_AUDIO=y`)
[^kernel-defconfig], which is a plain character device, `/dev/MrAudio`
[^kernel-mraudio]:

* each `write()` copies interleaved S16LE stereo into a 512 KiB DMA ring
  (about 2.7 s) and sends the new write pointer to the FPGA over SPI; it
  never blocks and never reports an overrun;
* the core's `sys/alsa.sv` reads the ring at 48 kHz, slightly faster while
  more than 16 KiB are queued, and on its first data after a core load
  jumps its read pointer to the write pointer[^template-alsa];
* `sys/audio_out.sv` adds it to the core's audio before the master volume
  attenuation[^template-audio-out], so it is heard with any core built with
  ALSA support (the template's default), the menu core included.

Hence the MrAudio backend: resample 44.1 to 48 kHz, pace writes on the
clock with less than 16 KiB queued (see "Output backends"), write 10 ms
of silence at open (absorbed by the first-data jump).
Main_MiSTer itself never opens `/dev/MrAudio` (no reference in its
sources), and the MiSTer root filesystem ships no `asound.conf` routing
ALSA's default device to it.

## VolumeControl

* Linux branch[^es-volume-control]: mixer card from `AudioCard`, element
  from `AudioDevice`, index 0, through `alsa_ctl`, which implements
  alsa-lib's "none" simple-mixer semantics[^alsa-lib-simple]: element
  `<Name>` is the integer control `<Name> Playback Volume` (or `<Name>
  Volume`), its range is the control's min/max.
* `getVolume`: `(raw - min) * 100.0 / (max - min) + 0.5` truncated when
  `raw - min > 0`, else 0, clamped to 0-100. `setVolume`: clamped, then
  `volume * (max - min) / 100 + min` in integer arithmetic, written to the
  front left then front right channels. Set-then-get does not always
  round-trip (50 on a 0-31 range reads back 48), as in ES.
* Log messages are ES's (`VolumeControl::init() - Failed to find mixer
  elements!`...).
* **MiSTer**: the heard volume is Main_MiSTer's master volume
  (`vol_att`: attenuation 0-7, 6 dB per step, bit 4 mutes)[^main-audio],
  set through `/dev/MiSTer_cmd` with `volume <0-7>` / `volume mute` /
  `volume unmute`[^main-input] and saved in `/media/fat/config/Volume.dat`.
  On a MiSTer the ALSA mixer is not used. Mapping: 0 % mutes; 1-100 % is
  level `ceil(p * 8 / 100) - 1` (level 7 = attenuation 0) followed by an
  unmute; reading gives 0 when muted, else `(level + 1) * 100 / 8`
  (12, 25, 37, 50, 62, 75, 87, 100), which maps back to the same level.
  The state is read from `Volume.dat` at `init` and then tracked, and only
  changes are sent (each command shows Main's volume OSD).
* Batocera's mixer fallback (AU10[^features]): when the `AudioDevice`
  element is missing, `init` logs `Unable to find mixer <name> -> Search
  for alternative mixer` and takes the first active simple element with a
  playback volume, in alsa-lib's element order (the well-known names
  first: Master, Headphone, Speaker, ..., PCM...; then by name and
  index)[^b-volume][^alsa-lib-mixer]; `Failed to find mixer elements!`
  only when there is none. The controls are listed with
  `SNDRV_CTL_IOCTL_ELEM_LIST` (one `ELEM_INFO` per volume control), once,
  only when the configured element is missing. ES's behavior kept
  otherwise; not used on a MiSTer.
* Batocera's fresh reading (P5[^features]): `getVolume` handles the
  mixer's pending control events first, as Batocera's
  (`snd_mixer_handle_events`)[^b-volume], so a change made by another
  program is read (ES keeps the value read at load or last set). The mixer
  subscribes to its card's control events when it is loaded
  (`SNDRV_CTL_IOCTL_SUBSCRIBE_EVENTS`, as alsa-lib's load does) and its
  descriptor is non-blocking; an event changing the element's value
  (matched by control number) reloads its cached values (`ELEM_READ`). Cost:
  one `read` returning `EAGAIN` per `getVolume` without events; the kernel
  merges the pending events of a control, so the queue stays bounded.
* Changes made outside, shown by the volume box (P5): while the window's
  volume box is on (`VolumePopup`), `volume_control::watch_changes(true)`
  (called by `window_overlays`) has the main loop's wait watch them
  through `core::wait_fds` (no thread or timer with the native backends):
  * ALSA: a `dup` of the mixer's descriptor (it shares the event queue);
    when an event changed a value, the element is reloaded at the next
    frame and a different percentage is reported to the box;
  * MiSTer: an inotify watch on `Volume.dat`'s folder (`IN_CLOSE_WRITE`,
    `IN_MOVED_TO`). Main_MiSTer saves the file one second after the last
    volume change it got (`save_volume`), as a temporary file renamed over
    it (`FileSave`)[^main-audio][^main-file-io], so a change made with
    Main's keys shows about a second later. The file read is tracked from
    then on and a different percentage is reported. A save seen less than
    one second after a command of ours cannot include it yet (Main restarts
    its delay with each change) and is not read: Main saves again after
    it. Other files of the folder (Main's `<core>_volume.cfg`, the
    temporary file) are read from the inotify buffer and dropped.
  The watch follows `init` / `deinit` (closed around a game). A descriptor
  that fails (a USB sound card removed: the poll reports an error) stops
  the watch, logged. Cost: one descriptor (two on ALSA counting the
  mixer's); on a MiSTer, `Volume.dat` read once per save of Main.

## Background music (Batocera)

Batocera replaced ES's mixer with SDL_mixer (music, `Mix_LoadWAV`
sounds); the port keeps ES's mixer and mixes the music into its device
callback, before the sounds (SDL_mixer's order), with
`SDL_MixAudioFormat`'s volume scaling[^b-audio-manager][^sdl-mixer-music].
Batocera's behavior is the default (`audio.bgmusic` on); with no music
file nothing plays and nothing stays open.

### Songs and playlists (AU1, AU2)

* Songs are files with Batocera's audio extensions (`.mp3 .wav .ogg
  .flac .mod .xm .stm .s3m .far .it .669 .mtm .opus`), searched
  recursively in the first folder having any of: the theme's music folder
  (`<sound name="directory">` of the `system` view, with
  `audio.thememusics` and without `audio.persystem`), the user's music
  (`music` path), the bundled music (`system.music`),
  `~/.emulationstation/music`. With `audio.persystem` (ONLY PLAY
  SYSTEM-SPECIFIC MUSIC FOLDER) only the sub-folders named after the
  system's theme folder are entered.
* A random song plays once with a 1 s fade-in (SDL_mixer's steps: one per
  device chunk, 11 for 4096 frames); at its end the UI thread starts
  another (`musicEnd_callback`, posted from the audio thread). The 40 %
  last played (floor of 40 % of the candidates) are avoided (up to `n - 1`
  draws); a song that fails to open is dropped and another drawn.
* `changePlaylist` (system view cursor, game list, after a game or the
  screensaver): a theme's `<sound name="bgsound">` in the `system` view
  loops for its system (`audio.thememusics`); leaving it, or with
  `audio.persystem`, or forced, a new random song starts; otherwise the
  current song continues across systems.
* Favorites (AU4): with `audio.useFavoriteMusic`, songs are drawn from
  `favorites.m3u` (user music folder, else bundled; `path;name` lines)
  only; an empty playlist turns the setting off (and saves it)[^b-favorites].
* `deinit` (game launch, screensaver with `StopMusicOnScreenSaver`, SV1)
  stops the music and forbids it until `init` or `resume_music`.

### Song titles (AU3)

On a new song, `audio.display_titles` shows a toast `U+F028` + two spaces
+ name for `audio.display_titles_time` seconds (the window's notification
duration). The name: a tracker module's header title; for MP3 the ID3v2
`TIT2` + `" - "` + `TPE1` (v2.2 `TT2`/`TP1` too), else the ID3v1 tag as
`" - title - artist"` (Batocera's leading separator); else the file name
without extension. Only the tag bytes are read (frames other than the
two texts are skipped with a seek, cover art included).

### Volume and video (AU5, AU6)

* MUSIC VOLUME is `MusicVolume` 0-100 (default 128, shown as 100), applied
  as `10^((v - 100) / 40) * 128` (0 mutes, 50 % gives 7/128), live while
  the slider moves.
* While a video with sound plays (`set_video_playing`, with
  `VideoLowersMusic` and `VideoAudio`), the music volume falls to 5 % of
  the maximum (at least 1) by one unit per 8 ms and comes back the same
  way; a lower maximum applies at once. Batocera does it in
  `Window::update`; here it is computed per device chunk on the audio
  thread, so it needs no frame.

### Decoding (cost)

* `MusicStream` decodes on the audio thread, one packet at a time (an MP3
  frame, a Vorbis packet, a FLAC block, 4096 WAV frames): about 20-30 KB
  of buffers per song (decoder state and one packet), never the track;
  the head is read at open (MP3 files are not scanned for their length).
  Other rates are converted to 44.1 kHz by linear interpolation (SDL_mixer
  uses SDL's sinc stream, too heavy for the Cortex-A9).
* Decoders: WAV (PCM 8-32, float, A-law, mu-law) always; MP3 (`nanomp3`,
  a minimp3 port), Ogg Vorbis (`lewton`) and FLAC (`claxon`) with the
  feature `music` (default; the DE10-Nano build must enable it). Sizes on
  armv7 (release, LTO): MP3 +62 KB, Vorbis +128 KB, FLAC +47 KB, about
  +230 KB together. Opus and tracker modules are not decoded (they fail
  to open, and another song is drawn).
* CPU while a song plays: MP3 / Vorbis at 44.1 kHz stereo about 5-8 % of
  one Cortex-A9 core (inventory estimate), plus the device thread's rate
  conversion on a MiSTer. One `readdir` per music folder per playlist
  change (the walk is kept until the theme folder, the system with
  `audio.persystem` or a forced change invalidates it), one tag read per
  song.
* Off or no music: no decoder, no device, no thread; the search is a
  failed `opendir` per folder, done once per playlist.

### MiSTer

The music plays through `/dev/MrAudio` like ES's sounds (the menu core
has ALSA support), at Main_MiSTer's master volume; a launched core
releases the device (`deinit` at launch) and the music starts again when
the menu comes back. A video's sound is another client of the same
writer (see output backends); on SDL builds it is mixed into
`AudioManager`'s device (see "AudioManager and Sound").

### Menus (AU7)

* SOUND SETTINGS, after ES's rows: MUSIC VOLUME, then a MUSIC group:
  FRONTEND MUSIC (on: `playRandomMusic()`, off: `stopMusic()`), DISPLAY
  SONG TITLES, SONG TITLE DISPLAY DURATION (2-120 s), ONLY PLAY
  SYSTEM-SPECIFIC MUSIC FOLDER and PLAY SYSTEM-SPECIFIC MUSIC (both
  `changePlaylist(current system, true)`), LOWER MUSIC WHEN PLAYING VIDEO,
  PLAY ONLY SONGS FROM YOUR FAVORITES PLAYLIST (off without favorites),
  SELECTION OF FAVORITE SONGS[^b-menu].
* FAVORITE SONGS: one switch per song of the user's and bundled music
  folders (by name), saved to the playlist on close; SELECT closes[^b-selector].
* QUICK ACCESS, while a song plays: SKIP TO THE NEXT SONG ("NOW PLAYING:
  name"), SAVE CURRENT SONG TO / REMOVE CURRENT SONG FROM THE FAVORITES
  PLAYLIST; each reopens the menu.

### Network sources

MUSIC SOURCE (internet radio, Plex, Jellyfin, Audius) plays in place of
these songs, through the same device callback: see the
[music sources notes](batocera-music-sources.md). `MusicStream` takes any
packet decoder for it, and follows a stream that changes its rate.

### Navigation sounds (AU9)

`Sound` loads a `.wav` path with ES's `SDL_LoadWAV` port, unchanged; other
paths are recognized from their first bytes (RIFF goes to the same
loader; Ogg Vorbis, MP3 and FLAC are decoded whole by the music decoders
once, then converted by SDL's converter like a WAV), as `Mix_LoadWAV`
accepts them[^b-sound].

### Batocera quirks kept

* `stopMusic(true)`'s fade-out is cut at once by `Mix_HaltMusic`: the
  music always stops at once.
* `playSong` compares the new path with the current *name*; the ID3v1
  name starts with `" - "` and ends with `" - "` without artist.
* The history keeps one song more than its size (truncated before the
  push); a playlist with no music leaves `mPlayingSystemThemeSong` at
  `"none"`, so each system change looks for music again (here from the
  kept walk, no I/O).
* PLAY ONLY SONGS FROM YOUR FAVORITES PLAYLIST passes its new value as
  `continueIfPlaying`: turning it off starts another song.

### Batocera bugs fixed

| Batocera | Symptom | Fix |
|---|---|---|
| `decode_text_frame` | ID3v2.4 UTF-8 titles decoded as UTF-16 (garbage) | UTF-8 decoded |
| `playSong` | ISO-8859-1 tags passed as raw bytes (invalid UTF-8, broken accents) | converted to UTF-8; C strings cut at their NUL |
| `openSoundSettings` | the favorites switch's save function runs at every close: closing SOUND SETTINGS skipped the song | only when the switch changed |
| `setVideoPlaying` | no longer called by any video component: LOWER MUSIC WHEN PLAYING VIDEO does nothing | the port's video components call it (see below) |
| QUICK ACCESS / music switches | `getState().getSystem()` asserts when no system is shown | nothing done then |

### Deviations

* The song was decoded, and its file read, with the music lock and the
  output's state lock held (SDL_mixer holds SDL's device lock the same
  way): on a slow USB disk or a network share, the UI thread waited for
  the disk in a navigation sound (`Sound::play` unpausing the device),
  `get_audio_status` and `stop_music`. The audio thread now takes the
  song out of the music lock to decode a chunk (`take_for_decoding`,
  `return_after_decoding`: a song stopped or replaced meanwhile is
  dropped when it comes back, and its end is posted once it is back),
  and the threaded output calls its devices' callbacks without its state
  lock (see "Output backends"). With SDL's backend, whose device lock is
  SDL's, `audio_manager::play` no longer unpauses a device a loaded song
  keeps playing (a no-op that waited for that lock).
* The music folder walk is kept until the playlist changes (Batocera walks
  at every song): files added while the song plays are seen at the next
  forced change (after a game, the screensaver, a menu switch).
* Songs are resampled linearly; tracker modules and Opus do not play.
* The volume ramp is per device chunk (93 ms) instead of per frame.
* MUSIC VOLUME sits after ES's rows (the hook's place), not after SYSTEM
  VOLUME; SHOW OVERLAY WHEN VOLUME CHANGES belongs to the volume overlay
  (P5).
* `Sound` registers and loads as in ES (Batocera loads only while its
  mixer is initialized and `EnableSounds` is on).

### Integration

Wired (done). The calls Batocera makes from other files, where the port
makes them, and the test that checks each:

| Where | Call | Test |
|---|---|---|
| `es_main.rs`, `run`, once the views are shown (after `go_to_start` / the input configuration) | `gui_favorite_music_selector::play_music_for_current_view(false)` (Batocera's `main`[^b-main]) | `es_main::tests::the_music_starts_with_the_view_and_after_a_core` |
| `es_main.rs`, `run`, with the screensaver (`install_music_hooks`, once) | `system_screen_saver::set_music_hooks(Some(MusicHooks { stop: audio_manager::deinit, restore }))`; the screensaver tests `StopMusicOnScreenSaver` itself, at its start (not when loading the next video) and when leaving it; `restore` is `audio_manager::resume_music()` then, with `audio.bgmusic`, `play_music_for_current_view(true)` (SV1[^b-screensaver]) | `es_main::tests::the_screensaver_stops_and_restores_the_music` |
| `es_main.rs`, `install_music_hooks` | `video::set_playing_listener(Some(audio_manager::set_video_playing))`: the players report a video with sound starting and stopping, which lowers the music with `VideoLowersMusic` (AU5) | `es_main::tests::videos_with_sound_lower_the_music` |
| `es_main.rs`, `suspend_for_core` return (MiSTer core loaded from Main's menu) | `audio_manager::resume_music(); gui_favorite_music_selector::play_music_for_current_view(true)` | `es_main::tests::the_music_starts_with_the_view_and_after_a_core` |
| `file_data.rs`, `launch_game`, after `window::init()` / `volume_control::init()` | `audio_manager::resume_music()` then, with the launched game's (source) system, `audio_manager::change_playlist(&system.get_theme(), system.get_theme_folder(), true)`[^b-filedata] | `file_data::batocera_tests::the_music_of_the_game_system_comes_back_after_a_launch` |
| `view_controller.rs`, `go_to_game_list` | `if audio_manager::is_initialized() { audio_manager::change_playlist(&system.get_theme(), system.get_theme_folder(), false); }`[^b-vc] | `view_controller::tests::game_lists_change_the_music_playlist` |
| `system_view.rs`, `on_cursor_changed` | the same with the selected system[^b-sv] | `system_view::tests::the_selected_system_changes_the_music_playlist` |
| `view_controller.rs`, `input` (after START) | L3 outside the game lists, or R3, pressed: `audio_manager::play_random_music(false)`, input consumed (N9) | `view_controller::tests::l3_and_r3_skip_to_the_next_song` |
| `window_impl.rs`, `process_notification_messages` | a new message starting with `audio_manager::SONG_TITLE_ICON` first removes the toasts whose message contains it (Batocera's `processSongTitleNotifications`[^b-window]) | `window_impl::tests::a_song_title_replaces_the_previous_ones` |
| build docs (`quickstart.md`, `development.md`, `ARCHITECTURE.md`, `CLAUDE.md`) | the DE10-Nano command has `--features mister-linux-update,music` | - |

Without a song or with `audio.bgmusic` off, none of these opens the
audio device or plays anything (`es_main::tests::
no_song_or_no_background_music_opens_no_device`): `change_playlist`
returns after recording the system, `play_random_music` returns at once,
and the device opens only once a song file opened.

## Preserved quirks

* `getInstance()` returns null with sounds disabled, yet
  `registerSound`/`unregisterSound`/`play` are called through it: they only
  touch statics, so sounds are still registered (module functions here).
* Creating any sound (`Sound::get`) creates the AudioManager, which opens
  the audio device; PowerSaver closes it again on the next loop iteration.
* `getLengthMS` divides a byte count by 44100 and 2 and multiplies by 0.75
  ("I have no idea why the *0.75 is necessary").
* alsa-lib's cache: values are served from the cache, refreshed only by
  the control events (`getVolume` handles them, as Batocera's; ES never
  does, so there changes made by other programs appear only after
  `deinit`/`init`).
* Setting a channel the control lacks (mono controls) or an out-of-range
  value is a successful no-op; writing an unchanged value does nothing.
* The SDL resampler computes frames 0 and 1 for the same time, and uses the
  whole interpolation factor with the table difference.

## ES bugs fixed

Marked `// ES bug fixed:` in the code.

| ES | Symptom in ES | Fix |
|---|---|---|
| `Sound::init` (`Sound.cpp:69-79`[^es-sound]) | `SDL_BuildAudioCVT`'s result is ignored: for a WAV SDL cannot convert (more than 8 channels, absurd rates) ES copies the data into a zero-sized buffer (heap overflow) and plays it unconverted, as S16 stereo 44.1 kHz noise | the failure goes to ES's own "Error converting sound ... to 44.1kHz, 16bit, stereo format!" branch: the sound stays silent |
| `VolumeControl` (`src/app/volume_control.rs`) | an empty volume range (`max == min`) divides by zero (undefined conversion) | reads 100 |
| `Sound::init` (`Sound.cpp`[^es-sound]) | a sound is loaded and converted whole whatever its size: a small file asks for gigabytes (a FLAC or ADPCM WAV of silence, a WAV at 1 Hz resampled x 44100) and the frontend runs out of memory | a sound whose samples take more than `MAX_SOUND_BYTES` (32 MiB, about 3 minutes of S16 stereo 44.1 kHz), decoded (`music::decode_all` stops there) or converted (`len_ratio`, checked before converting), goes to ES's "Error loading sound" / "Error converting sound" branches: it stays silent |

## Deliberate differences

* `~AudioManager` calls `deinit` a second time after `sInstance = NULL`;
  that pass has no effect and is not reproduced. ES's static destructors at
  exit are not run (the process exit releases the device).
* The resampler's output time is `i / outrate` (SDL 2.26.4) rather than
  2.26.0's `outtimeincr * i`; the two differ in rounding, so 2.26.0 and
  2.26.4 themselves produce slightly different resampled sounds. Compilers
  that fuse multiply-adds (GCC on AArch64) also make SDL's own output vary.
* Device-side rate adaptation (hardware not at 44.1 kHz, always on MiSTer)
  is linear interpolation instead of SDL's `SDL_AudioStream` sinc, to save
  CPU on the Cortex-A9.
* ALSA: the hardware device is opened directly (no dmix, no PulseAudio /
  PipeWire plugin); the mixer card names understood are `default` (card
  0), `hw:N`, `hw:ID`, `hw:CARD=ID` (also `plughw:`, `sysdefault:`) and
  bare ids. On desktops where ALSA's `default` is a sound-server plugin, ES
  would drive the server's volume; here card 0's hardware control is used.
* The null backend replaces ES's behavior on machines without audio (SDL
  init failing, sounds never finishing): sounds advance and end silently.
* The WAV data buffer grows with what can be read instead of being
  allocated at the declared chunk size.
* `VolumeControl::originalVolume`, which `init` fills and nothing reads
  (ES never restores it), is not kept (removed with its unused accessor,
  2026-11-16).

## Verification

* `cargo test`: WAV parsing (all codecs, extensible headers, errors,
  truncation), converter (known sample sequences, `len_mult`, SIMD
  rounding per target, resampler frame counts), SDL_MixAudio saturation
  and volume math, Sound/AudioManager lifecycle with a fake device
  (mixing, end of sound, pause, PowerSaver close, replay, EnableSounds),
  volume percent/raw rounding, MiSTer level mapping and command diffing,
  ALSA ioctl numbers and structure layouts; the control events (layout,
  value events matched by number or name, draining a descriptor), the
  `Volume.dat` saves seen through a real inotify watch (renamed and
  written in place, other files dropped, overflow and removed watch), the
  MiSTer state tracked from the saves and the second after a command.
* `cargo test --features sdl-bundled`: byte-exact comparison with SDL
  2.26.4 (see [SDL ports](#sdl-ports)).
* Play times (`threaded.rs`, `sdl.rs`): a chunk heard after the ALSA
  delay or at the pacing clock's position, never before now; each call of
  a callback after the samples it queued; a sink wanting less than a
  chunk queued written in pieces; SDL's two-chunk latency. Measured end
  to end through the FFmpeg player on a Raspberry Pi 4 (see the [video
  notes](core-video.md), "Audio and picture sync").
* Music (`cargo test`): the shared output mixing two devices; WAV
  streaming (PCM 8/16/24, float, unsupported codecs), mono / multichannel
  to stereo, resampling, decoding errors ending a song; with `music`, the
  MP3 / Vorbis / FLAC fixtures (`tests/fixtures/audio`, 0.5 s tones)
  played to their end and loaded as sounds; ID3v2 (v2.2-2.4, every text
  encoding, skipped picture), ID3v1, tracker and file-name titles; the
  favorites file; the music volume curve and the video ramp; the
  AudioManager lifecycle with the fake device (fade-in, title toast, end
  of song and next song, stale ends, `deinit` / `resume_music`, PowerSaver
  keeping a playing song, skipped unplayable songs, history, per-system
  folders, theme folder and looping system song, favorites only, sounds
  mixed over the music, nothing opened without music); the menus (rows,
  live MUSIC VOLUME, favorites switch, FAVORITE SONGS saving, QUICK ACCESS
  rows); alsa-lib's element order and the `ELEM_LIST` layout.
* Not exercised by tests: real ALSA hardware, `/dev/MrAudio` on a
  DE10-Nano, Main_MiSTer's response to the volume commands, the decoders'
  CPU use on a Cortex-A9.

[^es-audio-manager]: AudioManager.cpp
[^es-power-saver]: PowerSaver.cpp
[^es-sound]: Sound.cpp
[^es-volume-control]: VolumeControl.cpp
[^sdl-wave]: SDL 2.26 SDL_wave.c
[^sdl-audiocvt]: SDL 2.26.4 SDL_audiocvt.c
[^sdl-audiotypecvt]: SDL 2.26 SDL_audiotypecvt.c
[^sdl-channel-converters]: SDL 2.26 SDL_audio_channel_converters.h
[^sdl-resampler-filter]: SDL 2.26 SDL_audio_resampler_filter.h
[^sdl-mixer]: SDL 2.26 SDL_mixer.c
[^main-audio]: Main_MiSTer audio.cpp
[^main-input]: Main_MiSTer input.cpp (MiSTer_cmd volume command)
[^main-file-io]: Main_MiSTer file_io.cpp
[^kernel-defconfig]: MiSTer kernel defconfig
[^kernel-mraudio]: MiSTer-audio-spi.c kernel driver
[^template-alsa]: Template_MiSTer sys/alsa.sv
[^template-audio-out]: Template_MiSTer sys/audio_out.sv
[^alsa-lib-simple]: alsa-lib simple_none.c
[^features]: Inventory of Batocera EmulationStation features
[^b-audio-manager]: Batocera AudioManager.cpp
[^b-sound]: Batocera Sound.cpp
[^b-favorites]: Batocera FavoriteMusicManager.cpp
[^b-selector]: Batocera GuiFavoriteMusicSelector.cpp
[^b-menu]: Batocera GuiMenu.cpp
[^b-volume]: Batocera VolumeControl.cpp
[^b-window]: Batocera Window.cpp
[^b-screensaver]: Batocera SystemScreenSaver.cpp
[^b-vc]: Batocera ViewController.cpp
[^b-sv]: Batocera SystemView.cpp
[^b-filedata]: Batocera FileData.cpp
[^b-main]: Batocera main.cpp
[^sdl-mixer-music]: SDL_mixer 2.6 music.c
[^alsa-lib-mixer]: alsa-lib mixer.c
