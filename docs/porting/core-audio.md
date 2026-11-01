---
type: Porting Notes
title: Audio (AudioManager, Sound, output backends, VolumeControl)
description: How ES's AudioManager, Sound and VolumeControl and the SDL2 audio functions they rely on map to MiSTerStation, including the SDL, ALSA, MiSTer and null output backends.
tags: [porting, es-core, es-app, audio, sdl, alsa, mister]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-01T14:00:00Z }
sources:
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
  - { id: kernel-defconfig, resource: https://github.com/MiSTer-devel/Linux-Kernel_MiSTer/blob/master/arch/arm/configs/MiSTer_defconfig, title: MiSTer kernel defconfig }
  - { id: kernel-mraudio, resource: https://github.com/MiSTer-devel/Linux-Kernel_MiSTer/blob/master/sound/drivers/MiSTer-audio-spi.c, title: MiSTer-audio-spi.c kernel driver }
  - { id: template-alsa, resource: https://github.com/MiSTer-devel/Template_MiSTer/blob/master/sys/alsa.sv, title: Template_MiSTer sys/alsa.sv }
  - { id: template-audio-out, resource: https://github.com/MiSTer-devel/Template_MiSTer/blob/master/sys/audio_out.sv, title: Template_MiSTer sys/audio_out.sv }
  - { id: alsa-lib-simple, resource: https://github.com/alsa-project/alsa-lib/blob/master/src/mixer/simple_none.c, title: alsa-lib simple_none.c }
---

# Audio: porting notes

Part of the line-by-line port described in [the architecture](/ARCHITECTURE.md).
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

Additions: `volume_control::{get_instance, original_volume, raw_to_percent,
percent_to_raw, MisterVolume}`, `Sound::path`, `audio::set_device_factory`
(tests, or a front end bringing its own output).

## AudioManager and Sound

* `init` opens the device with ES's spec: 44100 Hz, `AUDIO_S16` (LSB),
  stereo, 4096 sample frames per callback, paused[^es-audio-manager].
  Failures log ES's messages (`Error initializing SDL audio!`,
  `AudioManager Error - Unable to open SDL audio: ...`).
* `mixAudio` is line for line: silence the stream, for every playing sound
  `restLength = length - position` clipped to the stream, `SDL_MixAudio` at
  `SDL_MIX_MAXVOLUME` (saturating S16 add), `stillPlaying` when the sound
  has more data, then `setPosition`, which stops and rewinds a sound at or
  past its end. When nothing plays, the device pauses itself, atomically
  with the callback as with SDL's device lock.
* PowerSaver: `init` registers `power_saver::set_audio_check` with ES's
  `if (SDL_GetAudioStatus() == SDL_AUDIO_PAUSED) getInstance()->deinit();`
  [^es-power-saver]. So, as in ES, the device is closed on the main loop
  iteration after the last sound ended and reopened by the next
  `Sound::play` (through `getInstance()`).
* `Sound::init` loads with the `SDL_LoadWAV` port and converts with the
  `SDL_BuildAudioCVT` + `SDL_ConvertAudio` port to S16 stereo 44.1 kHz.
  `Sound::play` checks `EnableSounds` (as does `getInstance`), exactly where
  ES does[^es-sound]. `sMap` caches every requested path forever.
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
   `SDL_PauseAudio(1)` from the callback...). Errors are ES's.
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

Backends 2-4 share a writer thread (`threaded.rs`) doing what SDL's audio
thread does: wait while paused, call the callback for 4096 frames, pause
when it says so, adapt the rate when the hardware does not run at 44.1
kHz (linear interpolation, stateful across chunks), write. Buffers are
allocated at open; the loop does not allocate. Non-blocking sinks
(MrAudio, null) are paced on the monotonic clock with one chunk queued
ahead. Closing does not block the UI: the thread drains (ALSA `DRAIN`) and
exits, and the next open joins it first.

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
clock, write 10 ms of silence at open (absorbed by the first-data jump).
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

## Preserved quirks

* `getInstance()` returns null with sounds disabled, yet
  `registerSound`/`unregisterSound`/`play` are called through it: they only
  touch statics, so sounds are still registered (module functions here).
* Creating any sound (`Sound::get`) creates the AudioManager, which opens
  the audio device; PowerSaver closes it again on the next loop iteration.
* `getLengthMS` divides a byte count by 44100 and 2 and multiplies by 0.75
  ("I have no idea why the *0.75 is necessary").
* alsa-lib's cache: `getVolume` returns the value read when the mixer was
  loaded or last set by ES (ES never calls `snd_mixer_handle_events`), so
  changes made by other programs appear only after `deinit`/`init`.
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

## Verification

* `cargo test`: WAV parsing (all codecs, extensible headers, errors,
  truncation), converter (known sample sequences, `len_mult`, SIMD
  rounding per target, resampler frame counts), SDL_MixAudio saturation
  and volume math, Sound/AudioManager lifecycle with a fake device
  (mixing, end of sound, pause, PowerSaver close, replay, EnableSounds),
  volume percent/raw rounding, MiSTer level mapping and command diffing,
  ALSA ioctl numbers and structure layouts.
* `cargo test --features sdl-bundled`: byte-exact comparison with SDL
  2.26.4 (see [SDL ports](#sdl-ports)).
* Not exercised by tests: real ALSA hardware, `/dev/MrAudio` on a
  DE10-Nano, Main_MiSTer's response to the volume commands.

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
[^kernel-defconfig]: MiSTer kernel defconfig
[^kernel-mraudio]: MiSTer-audio-spi.c kernel driver
[^template-alsa]: Template_MiSTer sys/alsa.sv
[^template-audio-out]: Template_MiSTer sys/audio_out.sv
[^alsa-lib-simple]: alsa-lib simple_none.c
