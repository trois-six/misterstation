---
type: Porting Notes
title: Audio (AudioManager, Sound, output backends, VolumeControl, background music)
description: "How MiSTerStation plays ES's menu sounds and Batocera's background music, on SDL, ALSA or the MiSTer's own output, and sets the volume."
tags: [porting, es-core, es-app, audio, sdl, alsa, mister, batocera, music]
status: draft
sources:
  - { id: b-audio-manager, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/AudioManager.cpp, title: Batocera AudioManager.cpp }
  - { id: b-sound, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/Sound.cpp, title: Batocera Sound.cpp }
  - { id: b-favorites, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/FavoriteMusicManager.cpp, title: Batocera FavoriteMusicManager.cpp }
  - { id: b-selector, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiFavoriteMusicSelector.cpp, title: Batocera GuiFavoriteMusicSelector.cpp }
  - { id: b-menu, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp, title: Batocera GuiMenu.cpp }
  - { id: b-volume, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/VolumeControl.cpp, title: Batocera VolumeControl.cpp }
  - { id: b-window, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/Window.cpp, title: Batocera Window.cpp }
  - { id: b-screensaver, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/SystemScreenSaver.cpp, title: Batocera SystemScreenSaver.cpp }
  - { id: b-vc, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/views/ViewController.cpp, title: Batocera ViewController.cpp }
  - { id: b-filedata, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/FileData.cpp, title: Batocera FileData.cpp }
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
  - { id: main-audio, resource: https://github.com/MiSTer-devel/Main_MiSTer/blob/master/audio.cpp, title: Main_MiSTer audio.cpp }
  - { id: main-input, resource: https://github.com/MiSTer-devel/Main_MiSTer/blob/master/input.cpp, title: Main_MiSTer input.cpp (MiSTer_cmd volume command) }
  - { id: main-file-io, resource: https://github.com/MiSTer-devel/Main_MiSTer/blob/master/file_io.cpp, title: Main_MiSTer file_io.cpp }
  - { id: kernel-defconfig, resource: https://github.com/MiSTer-devel/Linux-Kernel_MiSTer/blob/master/arch/arm/configs/MiSTer_defconfig, title: MiSTer kernel defconfig }
  - { id: kernel-mraudio, resource: https://github.com/MiSTer-devel/Linux-Kernel_MiSTer/blob/master/sound/drivers/MiSTer-audio-spi.c, title: MiSTer-audio-spi.c kernel driver }
  - { id: template-alsa, resource: https://github.com/MiSTer-devel/Template_MiSTer/blob/master/sys/alsa.sv, title: Template_MiSTer sys/alsa.sv }
  - { id: template-audio-out, resource: https://github.com/MiSTer-devel/Template_MiSTer/blob/master/sys/audio_out.sv, title: Template_MiSTer sys/audio_out.sv }
  - { id: alsa-lib-simple, resource: https://github.com/alsa-project/alsa-lib/blob/master/src/mixer/simple_none.c, title: alsa-lib simple_none.c }
---

# Audio

ES plays its menu sounds through SDL2 and sets the system volume through
ALSA's mixer. The DE10-Nano's build has neither library: the SDL functions
ES depends on are ported, and ALSA is reached through the kernel. On top of
ES's sounds, MiSTerStation plays Batocera's background music.

## Module map

| ES, SDL, Batocera | Rust |
|---|---|
| `AudioManager` (ES's sounds, Batocera's music) | `core::audio_manager` |
| `Sound` | `core::sound` |
| `VolumeControl` | `app::volume_control` |
| `SDL_LoadWAV` | `core::audio::wave`[^sdl-wave] |
| `SDL_BuildAudioCVT`, `SDL_ConvertAudio` | `core::audio::cvt`[^sdl-audiocvt] |
| `SDL_MixAudio` | `core::audio::mix_audio_format`[^sdl-mixer] |
| `SDL_OpenAudio` and the device | `core::audio::open_audio` |
| ALSA's simple mixer | `core::audio::alsa_ctl` |
| SDL_mixer's decoders | `core::audio::music::MusicStream` |
| the names of songs | `core::audio::song_title` |
| `FavoriteMusicManager` | `core::audio::favorite_music` |
| `GuiFavoriteMusicSelector`, the music rows of the menus | `app::guis::gui_favorite_music_selector` |

# Sounds

`AudioManager` opens the device as ES does[^es-audio-manager]: 44.1 kHz,
16-bit stereo, 4,096 frames per call. The callback adds up the sounds that
play, then pauses the device when none is left. The power saver closes a
paused device at the next loop[^es-power-saver] and the next sound opens it
again, so nothing runs in a silent menu.

* A WAV goes through ports of SDL 2.26's loader and converter, whose output
  is SDL's byte for byte, down to the rounding of its SSE2 and NEON code
  [^sdl-audiotypecvt][^sdl-channel-converters][^sdl-resampler-filter].
* Other files (Ogg Vorbis, MP3, FLAC), recognized from their first bytes,
  are decoded whole by the music decoders, as Batocera's themes
  need[^b-sound].
* **A video's sound joins the same device** (`attach_source`) on a build with
  SDL, because an ALSA device without a sound server opens only once. See
  the [video notes](core-video.md).

# Output backends

`audio::open_audio` picks the first that applies:

1. **SDL2** (feature `sdl`), with ES's calls. The screen reader's speech has
   a second SDL device.
2. **`/dev/MrAudio`**, on a MiSTer.
3. **ALSA**, the first playback device of `/dev/snd`, opened directly. An
   underrun restarts it; a busy device is an error, as with SDL.
4. **Null**: the samples are discarded in real time, so sounds still end and
   release the device.

Backends 2 to 4 share a writer thread that exists only while a device is
open. It converts to the hardware's rate by linear interpolation: SDL's
filter costs too much for a Cortex-A9. A second device opened meanwhile (a
video's sound) becomes another client of the thread, which adds them up, as a
sound server would. Callbacks run without the output's lock, so the UI never
waits for a song read from a slow disk.

**When a chunk is heard.** Before each call the backend gives the time the
chunk will be heard (`audio::chunk_play_time`), which the video player
follows: two chunks later with SDL (what its ALSA driver does), ALSA's own
delay, or the position of the writer's clock.

## MiSTer audio

MiSTer Linux has no ALSA device for the sound the FPGA plays; its card 0 is
a silent dummy[^kernel-defconfig]. The path is `/dev/MrAudio`[^kernel-mraudio]:

* a write copies 16-bit stereo into a 512 KiB ring and never blocks;
* the core reads it at 48 kHz, faster while more than 16 KiB are
  queued[^template-alsa], and mixes it with its own sound before the master
  volume[^template-audio-out]. Any core built with ALSA support plays it, the
  menu core included.

So the backend paces its writes with the clock and keeps at most 83 ms
queued, below the point where the core speeds up; this leaves 42 ms before
an underrun. It writes 10 ms of silence when it opens, which the core skips
after a load.

# Volume

* **ALSA**: the card, control and formulas of ES[^es-volume-control], with
  the semantics of ALSA's simple mixer[^alsa-lib-simple]. A set value does
  not always read back the same (50 gives 48 on a range of 0 to 31), as in
  ES.
* **No such control**: the first with a playback volume, in ALSA's order, as
  Batocera does[^b-volume][^alsa-lib-mixer].
* **MiSTer**: Main_MiSTer's master volume[^main-audio], set with the `volume`
  commands of `/dev/MiSTer_cmd`[^main-input] and read from
  `config/Volume.dat`. It has 8 levels: 0 % mutes, and the rest reads as 12,
  25, 37, 50, 62, 75, 87 or 100. Only changes are sent, since Main shows its
  own volume bar for each.
* **Changes made elsewhere** are seen. ALSA's pending events are read before
  each value, and while the volume box is enabled the main loop also waits
  on them, or on a MiSTer on `Volume.dat`, without a thread or a timer. Main
  saves that file a second after the last change[^main-file-io], so its own
  keys show about a second late, and a save that comes less than a second
  after our own command is ignored.

# Background music

Batocera uses SDL_mixer. Here ES's mixer is kept and the music is mixed in
its callback, before the sounds, with SDL_mixer's
volumes[^b-audio-manager][^sdl-mixer-music]. It is on by default
(`audio.bgmusic`); without a music file nothing opens and nothing runs.
Network sources (radio, Plex, Jellyfin, Audius, RomM) play through the same
path: [music sources](batocera-music-sources.md).

* **Where songs come from**: the first folder that has any of the theme's
  music folder (`audio.thememusics`), the user's (`music`), the bundled one
  (`system.music`), `~/.emulationstation/music`. With `audio.persystem` only
  the sub-folder of the system shown is used.
* **Which one plays**: a random one, with a one-second fade-in, avoiding the
  last 40 % played. A file that does not open is dropped and another drawn.
* **When it changes**: a theme's `<sound name="bgsound">` loops for its
  system; otherwise a song goes on across systems. L3 (outside the game
  lists) and R3 skip it[^b-vc].
* **Favorites**: with `audio.useFavoriteMusic` only `favorites.m3u` is
  used; an empty one turns the setting off[^b-favorites].
* **Around a game** and, with `StopMusicOnScreenSaver`, during the
  screensaver, the music stops and the device closes; it comes back with the
  view[^b-filedata][^b-screensaver].
* **Titles**: `audio.display_titles` shows a notification with the name from
  the file's tags, else the file's name; it replaces the previous
  one[^b-window].
* **Volume**: `MusicVolume` follows Batocera's curve
  (`10^((v - 100) / 40)`). While a video with sound plays it falls to 5 %
  (`VideoLowersMusic`), computed on the audio thread, so no frame is needed.
* **Menus**: the MUSIC group of SOUND SETTINGS, FAVORITE SONGS, and the
  songs' rows in QUICK ACCESS[^b-menu][^b-selector].

`MusicStream` decodes one packet at a time and holds 20 to 30 KB per song,
never the whole track. WAV is always supported; MP3, Ogg Vorbis and FLAC need
the feature `music` (230 KB of program on ARMv7). A song is estimated at 5 to
8 % of one Cortex-A9 core. Opus and tracker modules are not decoded.

## Batocera quirks kept

* The fade-out asked when the music stops is cut at once.
* The name from an ID3v1 tag starts with `" - "`, and ends with it when there
  is no artist.
* Turning PLAY ONLY SONGS FROM YOUR FAVORITES PLAYLIST off starts another
  song.

## Batocera bugs fixed

| Batocera | Problem | Fix |
|---|---|---|
| `decode_text_frame` | UTF-8 titles read as UTF-16 | read as UTF-8 |
| `playSong` | ISO-8859-1 tags kept as raw bytes | converted |
| `openSoundSettings` | closing the menu skips the song | only when the favorites switch changed |
| `setVideoPlaying` | nothing calls it, so LOWER MUSIC WHEN PLAYING VIDEO does nothing | the video players do |
| music switches | fail when no system is shown | nothing is done |

# Deliberate differences

* The conversion to the hardware's rate and the songs' use linear
  interpolation instead of SDL's filter.
* A music folder is listed once per playlist, not per song: files added
  meanwhile are seen after a game, the screensaver or a menu switch.
* Without SDL, ALSA is the hardware itself, without a sound server's plugin.
  Cards are named `default`, `hw:N`, `hw:ID` or by their name.
* Without audio hardware sounds end silently, where ES's never end.
* SDL 2.26.0 and 2.26.4 round differently when resampling; the port is
  2.26.4's.

# ES bugs fixed

| ES | Problem | Fix |
|---|---|---|
| `Sound::init`[^es-sound] | a WAV that SDL cannot convert overflows an empty buffer and plays as noise | the sound stays silent, with ES's message |
| `Sound::init` | a small file can ask for gigabytes once decoded | limited to 32 MiB, about 3 minutes (`MAX_SOUND_BYTES`) |
| `VolumeControl` | division by zero on an empty range | reads 100 |

# Quirks kept

* Sounds are registered even when `EnableSounds` is off; creating one opens
  the device.
* `getLengthMS` multiplies by an unexplained 0.75.
* Setting a channel the control lacks, or a value out of range, succeeds and
  does nothing.
* SDL's resampler computes its first two frames for the same time.

[^sdl-wave]: SDL 2.26 SDL_wave.c
[^sdl-audiocvt]: SDL 2.26.4 SDL_audiocvt.c
[^sdl-mixer]: SDL 2.26 SDL_mixer.c
[^es-audio-manager]: AudioManager.cpp
[^es-power-saver]: PowerSaver.cpp
[^sdl-audiotypecvt]: SDL 2.26 SDL_audiotypecvt.c
[^sdl-channel-converters]: SDL 2.26 SDL_audio_channel_converters.h
[^sdl-resampler-filter]: SDL 2.26 SDL_audio_resampler_filter.h
[^b-sound]: Batocera Sound.cpp
[^kernel-defconfig]: MiSTer kernel defconfig
[^kernel-mraudio]: MiSTer-audio-spi.c kernel driver
[^template-alsa]: Template_MiSTer sys/alsa.sv
[^template-audio-out]: Template_MiSTer sys/audio_out.sv
[^es-volume-control]: VolumeControl.cpp
[^alsa-lib-simple]: alsa-lib simple_none.c
[^b-volume]: Batocera VolumeControl.cpp
[^alsa-lib-mixer]: alsa-lib mixer.c
[^main-audio]: Main_MiSTer audio.cpp
[^main-input]: Main_MiSTer input.cpp (MiSTer_cmd volume command)
[^main-file-io]: Main_MiSTer file_io.cpp
[^b-audio-manager]: Batocera AudioManager.cpp
[^sdl-mixer-music]: SDL_mixer 2.6 music.c
[^b-vc]: Batocera ViewController.cpp
[^b-favorites]: Batocera FavoriteMusicManager.cpp
[^b-filedata]: Batocera FileData.cpp
[^b-screensaver]: Batocera SystemScreenSaver.cpp
[^b-window]: Batocera Window.cpp
[^b-menu]: Batocera GuiMenu.cpp
[^b-selector]: Batocera GuiFavoriteMusicSelector.cpp
[^es-sound]: Sound.cpp
