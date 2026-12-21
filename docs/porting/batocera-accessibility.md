---
type: Porting Notes
title: Batocera screen reader (text to speech)
description: How MiSTerStation adds Batocera's screen reader (feature T1) by driving an external espeak-ng process whose sound goes through its own audio output, what is said and when, what it costs on and off, the differences from Batocera, and how to install espeak-ng on MiSTer and Raspberry Pi OS.
tags: [batocera, accessibility, tts, screen-reader, espeak, audio]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-12-21T08:18:39Z }
sources:
  - { id: features, resource: /research/batocera/features.md, title: "Inventory of Batocera EmulationStation features" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: bato-tts, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/TextToSpeech.cpp, title: "Batocera TextToSpeech.cpp" }
  - { id: bato-list, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/ComponentList.cpp, title: "Batocera ComponentList.cpp (saySelectedLine)" }
  - { id: bato-msgbox, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/guis/GuiMsgBox.cpp, title: "Batocera GuiMsgBox.cpp" }
  - { id: bato-filedata, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/FileData.cpp, title: "Batocera FileData.cpp (setSelectedGame)" }
  - { id: bato-vc, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/views/ViewController.cpp, title: "Batocera ViewController.cpp (F3, launch)" }
  - { id: bato-menu, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp, title: "Batocera GuiMenu.cpp (SCREEN READER row)" }
  - { id: espeak-ng, resource: https://github.com/espeak-ng/espeak-ng/blob/1.52.0/src/espeak-ng.c, title: "espeak-ng 1.52.0 command line program" }
  - { id: core-audio, resource: /porting/core-audio.md, title: "Audio porting notes" }
  - { id: locale, resource: /porting/batocera-locale.md, title: "Batocera UI translation, right-to-left layout and language switching" }
  - { id: upstream, resource: /research/batocera/upstream-2026-12.md, title: "Batocera upstream review, December 2026" }
---

# Batocera screen reader (text to speech)

Feature T1 of the [Batocera inventory](../research/batocera/features.md)[^features]:
the screen reader, re-implemented from Batocera's behavior[^bato-tts]
with Batocera's default (`TTS` off)[^decisions]. Module:
`core::text_to_speech` (`src/core/text_to_speech.rs`).

## Module mapping

| Batocera | Rust |
|---|---|
| `TextToSpeech::getInstance()->isEnabled()` | `text_to_speech::is_enabled()` (a thread-local `bool`) |
| `say(text, expand)` | `text_to_speech::say(text, expand)` |
| `enable(v, playSay)`, `toogle()` | `enable(on, announce)`, `toggle()`; `set_from_user(on)` also keeps `TTS` and explains a missing espeak |
| `say(" ")` before a launch | `text_to_speech::stop()` (`FileData::launch_game`) |
| `ComponentList::saySelectedLine` | `ComponentList::say_selected_line`, with `GuiComponent::speech_text` per element |
| `MenuComponent::onShow` (called by `Window::pushGui`) | `menu_component::say_shown_menus`, called by `window::push_gui` while the reader is on |
| `FileData::setSelectedGame` (speech part) | `views::gamelist::say_selected_game`, called with the `game-selected` event by `set_selected_game`, only while the game list is shown (`ISimpleGameListView::showing`, Batocera's `mShowing`) |
| libespeak (`espeak_Synth`, `espeak_Cancel`), SAPI on Windows | an `espeak-ng` / `espeak` process per utterance, played through MiSTerStation's output |

## What is said, and when

As Batocera[^bato-list][^bato-msgbox][^bato-filedata][^bato-vc]:

| Event | Said |
|---|---|
| A menu opens (any GUI holding a menu is pushed) | the selected row |
| The list cursor stops on another row | the row's label, then its value appended: a text, `ENABLED` / `DISABLED` for a switch, a slider's value and suffix (`50%`), an option list's selected name |
| A value changes in place: a switch toggled, a slider moved (each press), an option list cycled with left / right (upstream 8b294705[^upstream]) | the new value, as the cursor says it (`ENABLED` / `DISABLED`, `55%`, the selected name), interrupting (`text_to_speech::say_value`: nothing built while the reader is off) |
| A button gets the focus (menu buttons, message box buttons) | its text, appended |
| A message box opens | its text, then its focused button appended |
| A toast or popup appears | its message, appended |
| The system view shows, the carousel stops on a system | the system's full name |
| A game list shows, its cursor stops on a game (list, detailed, video and grid views) | the game's name, then its description appended |
| A game is launched | nothing more: the reader is silenced |
| F3 (keyboard), OTHER SETTINGS > SCREEN READER (TEXT TO SPEECH) | "SCREEN READER ENABLED" / "SCREEN READER DISABLED", `TTS` saved |

An interrupting `say` cuts what is being said; an appended one (Batocera's
`expand`) is said after it. All texts are the UI's translated strings
(`locale::tr`, see the [locale notes](batocera-locale.md)[^locale]);
game and system names and descriptions are said as they are. Icon glyphs of
the icon font (private-use characters, in toasts) are left out.

The voice follows the UI language (the `Language` setting), read each time
an espeak process starts, so a language switch is heard at the next
utterance: the language code espeak-ng and espeak both know (`fr`, `de`,
`pt-br`, `pt-pt`, `es-mx`, `en-gb`, `zh` for Chinese, `nb` for both
Norwegian languages...), English for the languages espeak has no voice for
(Galician, Occitan), as Batocera's `default` voice.

## Backend

Batocera links libespeak (Linux) or SAPI (Windows)[^bato-tts]. MiSTerStation
links nothing: it runs the `espeak-ng` program (else `espeak`):

* **Lookup**, only when the reader is turned on: the folder of
  MiSTerStation's binary first, then `PATH`; `espeak-ng` anywhere before
  `espeak`. A program next to the binary with an `espeak-ng-data` (or
  `espeak-data`) folder beside it gets `ESPEAK_DATA_PATH` set to that folder,
  so a self-contained copy works without installing anything system-wide.
* **One process per utterance**: `espeak-ng --stdout --stdin -v <voice>`
  reads the text from its standard input until it is closed, writes a WAV
  stream (44-byte header, then 22050 Hz mono S16 samples) to its standard
  output and exits[^espeak-ng]. What is said during one input event (the
  game's name and its description) is gathered and written once the event
  is handled (`window::defer`), so it is one process, and a text interrupted
  in the same event never reaches espeak.
* **Interruption**: the process is killed (`SIGKILL`) and its pipe dropped;
  it is collected (non-blocking `waitpid`) at the next utterance, or when
  the reader stops.
* **Appending**: what is appended while an utterance plays is queued and
  given to the next process when it ends.
* **Start-up latency**: one *spare* process is started ahead with the
  current voice; it loads its data and waits for its text. An utterance
  takes it (a new one is started if the language changed) and starts the
  next spare.
* **Sound**: the samples go through MiSTerStation's own output, not
  espeak's: a client of the shared native output (`/dev/MrAudio` on MiSTer,
  ALSA elsewhere) at 22050 Hz, converted by the output's per-client rate
  adapter, or an SDL device of its own in SDL builds. MiSTer Linux has no
  mixer: espeak playing through ALSA (`asound.conf` writes to `/dev/MrAudio`)
  would garble the music and the navigation sounds MiSTerStation writes
  there[^core-audio]. It also means espeak needs no audio support at all.
* **End of an utterance**: the device callback reads the pipe without
  blocking; at the end of the stream it posts to the UI thread, which
  collects the process, starts the queued text or closes the output. No
  thread and no timer of its own; the output's writer thread runs only
  while something plays (the shared output pauses and closes as usual).

### Persistent process or one per utterance

A persistent espeak (line mode, one line per utterance) cannot be
interrupted: its queue can only be dropped by killing it, which is what
almost every utterance does while the user navigates (each cursor stop
interrupts the previous one). It would be respawned at each interruption
anyway, so it costs the same CPU and adds a queue to manage. espeak 1.48
also does not flush its standard output after each line, so the end of an
utterance would stay in its buffer. Hence one process per utterance, with
the spare process hiding espeak's start-up.

## Cost

Measured on the development PC (Intel Core Ultra 7 265H) with espeak-ng
1.52.0 built without audio, and estimated for the DE10-Nano's Cortex-A9
(about 15 to 20 times slower for this code; not yet measured on the board).

| Item | Off | On |
|---|---|---|
| Call sites | one thread-local `bool` read each (cursor stops, pushes, focus changes, toasts, message boxes, view shows, launches); no string built | the texts built (a few short strings per event) |
| Startup | one settings read (`TTS`) | espeak looked up (a few `stat`s: binary folder, `PATH`) |
| `ComponentList` | 4 bytes per list (`old_cursor`) | |
| Processes | none | one spare espeak waiting while idle (measured 4.2 MB RSS, 1.1 MB of it private, on x86; about the same on ARM), one more while speaking |
| espeak start-up (hidden by the spare) | | measured 12 ms CPU per process on the PC; estimated 100-200 ms on the Cortex-A9 |
| Synthesis | | measured about 700 times real time on the PC; estimated 35-50 times on the Cortex-A9 (20-30 ms for a game name) |
| Spawn, kill (UI thread) | | `posix_spawn` and `kill`: estimated under 1 ms each on the Cortex-A9; nothing waits for a killed process |
| Audio | | the output's writer thread while speaking (as for a navigation sound), a pipe read per 46 ms chunk |
| Binary size | the module and its call sites: a few KB (pure Rust, no library) | |

## Deviations from Batocera

| Batocera | MiSTerStation | Why |
|---|---|---|
| libespeak linked (feature flag), its own audio output | `espeak-ng` program, sound through MiSTerStation's output | no C dependency; MiSTer has no mixer for a second audio writer |
| Voice from `LANG` / `LANGUAGE` at start-up (Linux), about 20 locales mapped | from the `Language` setting at each utterance, every UI language with an espeak voice | the voice follows the UI language, also after a switch |
| SCREEN READER row in SYSTEM SETTINGS, hidden when the build has no speech | OTHER SETTINGS > USER INTERFACE (hook `menu_stubs::accessibility_rows`), always shown; turning it on without espeak shows what to install and keeps `TTS` off | the port's SYSTEM SETTINGS only exists on MiSTer; espeak is looked up only when needed |
| The switch shows `TTS` | shows whether the reader runs | `TTS` on without espeak would show a switch that does nothing |
| `say(" ")` before a launch | `stop()`: the processes are killed and the output closed | frees the audio output and the memory for the emulator |
| A message box says its text twice (start and end of its constructor) | once, at the end, then the focused button | the first one was always cut by the second |
| Pushing a GUI calls `onShow` on it | `window::push_gui` only says its menus (ES's push calls no `onShow`) | ES's components keep ES's behavior |
| A multi-select list says its values (internal objects) | its selected names (what the row shows) | the values are not meant for the user |
| F3 not consumed (input goes on to the view) | the same | |
| A password row's value (`*********`) read out as it is shown | a masked text (`*********`, or only the dots of a password field) is said as "password" (translated) | the owner's password entry decision; see the [on-screen keyboard notes](batocera-input-http.md) |

## Batocera bugs fixed

| Batocera | Symptom | Fix |
|---|---|---|
| `ComponentList::saySelectedLine` | a row with a description (`MultiLineMenuEntry`) is said without its label | the entry's label is said |
| `ComponentList::saySelectedLine` | a multi-select list's values interrupt the row's label | appended like any value |
| `ComponentList::saySelectedLine` with a right-to-left UI | the mirrored row is said value first | said label first |
| F3 | toggles the reader even when the keyboard configuration maps F3 to an input | left to that input, like F5 |
| Lists report a stopped cursor on the key press and again on its release | the selected system or game is said twice, the first one cut | a text interrupting the same text still being said (and what the same event appends to it) is dropped |
| `enable(false)` | says "SCREEN READER DISABLED", then terminates espeak at once (the message is cut) | the message is said, then the processes and the output go |

## Installing espeak-ng

The reader looks for `espeak-ng` (else `espeak`) in MiSTerStation's folder,
then in `PATH`. Turning the reader on without it shows: "THE SCREEN READER
NEEDS ESPEAK-NG (OR ESPEAK), WHICH WAS NOT FOUND. INSTALL IT, OR COPY THE
ESPEAK-NG PROGRAM AND ITS ESPEAK-NG-DATA FOLDER TO <folder>."

### Raspberry Pi OS, Debian, Ubuntu

```sh
sudo apt install espeak-ng
```

`/usr/bin/espeak-ng` is in `PATH`; its data is found by espeak-ng itself.

### MiSTer

MiSTer Linux ships no espeak and no package manager. Copy a static ARMv7
`espeak-ng` and its `espeak-ng-data` folder next to MiSTerStation's binary:

```
<MiSTerStation folder>/espeak-ng
<MiSTerStation folder>/espeak-ng-data/
```

A static binary without audio support (MiSTerStation plays the sound) is
built from espeak-ng's sources with zig as the cross compiler (checked:
a 416 KB static ARM EABI5 binary, giving the same samples under `qemu-arm`
as the native build):

```sh
git clone --branch 1.52.0 https://github.com/espeak-ng/espeak-ng
printf '#!/bin/sh\nexec zig cc -target arm-linux-musleabihf -mcpu=cortex_a9 "$@"\n' > armcc
printf '#!/bin/sh\nexec zig ar "$@"\n' > armar
chmod +x armcc armar
cmake -S espeak-ng -B build-arm -DCMAKE_SYSTEM_NAME=Linux -DCMAKE_SYSTEM_PROCESSOR=arm \
  -DCMAKE_C_COMPILER=$PWD/armcc -DCMAKE_CXX_COMPILER=$PWD/armcc -DCMAKE_AR=$PWD/armar \
  -DUSE_LIBPCAUDIO=OFF -DUSE_ASYNC=OFF -DUSE_MBROLA=OFF -DUSE_LIBSONIC=OFF \
  -DUSE_KLATT=OFF -DUSE_SPEECHPLAYER=OFF -DBUILD_SHARED_LIBS=OFF \
  -DCMAKE_EXE_LINKER_FLAGS=-static -DCMAKE_BUILD_TYPE=MinSizeRel
cmake --build build-arm --target espeak-ng-bin
```

The data files are the same on ARM and x86 (both little-endian): take the
`espeak-ng-data` folder of a desktop build or of Debian's `espeak-ng-data`
package (25 MB). It can be trimmed to `phondata`, `phonindex`, `phontab`,
`intonations`, the `lang` and `voices` folders and the dictionaries of the
languages used (`en_dict`, `fr_dict`...), about 1.5 MB.

## Verification

* `core::text_to_speech` tests: off by default and silent; interruptions,
  appends and icon glyphs; masked passwords said as "password"; repeated
  texts; toggling and its announcements;
  no espeak (message box, `TTS` kept off); voices of the UI languages;
  program lookup (`espeak-ng` first, data folder next to it); the audio
  callback (header skipped, mono samples doubled, end of stream posted);
  with a fake espeak script: batching, the spare process and its voice,
  queueing behind a playing utterance, interruption, `stop`, and turning
  off after the announcement.
* Call sites: menu rows and values, multi-select lists, description rows
  and buttons (`menu_component`); message box text and buttons
  (`gui_msg_box`); toasts (`gui_info_popup`); the system view
  (`system_view`); the game and its description (`detailed_game_list_view`);
  F3 and its mapping (`view_controller`); the OTHER SETTINGS switch with
  and without espeak (`gui_menu`).
* The reference tests and the screen comparisons are unchanged (the reader
  is off there).
* A static ARMv7 espeak-ng was built and run under `qemu-arm`; speech on the
  DE10-Nano itself is not verified yet.

[^features]: Inventory of Batocera EmulationStation features
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^bato-tts]: Batocera TextToSpeech.cpp
[^bato-list]: Batocera ComponentList.cpp (saySelectedLine)
[^bato-msgbox]: Batocera GuiMsgBox.cpp
[^bato-filedata]: Batocera FileData.cpp (setSelectedGame)
[^bato-vc]: Batocera ViewController.cpp (F3, launch)
[^bato-menu]: Batocera GuiMenu.cpp (SCREEN READER row)
[^espeak-ng]: espeak-ng 1.52.0 command line program
[^core-audio]: Audio porting notes
[^locale]: Batocera UI translation, right-to-left layout and language switching
[^upstream]: Batocera upstream review, December 2026
