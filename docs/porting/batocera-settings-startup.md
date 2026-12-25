---
type: Porting Notes
title: "Batocera settings and startup: system configuration, added keys, paths, command line, ready flag"
description: "Batocera's settings keys, system and game options, folders, command-line options, boot video and ready flag, and how es_settings.cfg stays compatible with ES."
tags: [batocera, settings, paths, command-line, startup, boot-video]
status: draft
sources:
  - { id: batocera-settings, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/Settings.cpp, title: "Batocera Settings.cpp" }
  - { id: batocera-systemconf, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/SystemConf.cpp, title: "Batocera SystemConf.cpp" }
  - { id: batocera-paths, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/Paths.cpp, title: "Batocera Paths.cpp" }
  - { id: batocera-main, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/main.cpp, title: "Batocera main.cpp" }
  - { id: batocera-api, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/ApiSystem.cpp, title: "Batocera ApiSystem.cpp" }
  - { id: es-settings, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/Settings.cpp, title: "EmulationStation Settings.cpp" }
  - { id: es-main, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/main.cpp, title: "EmulationStation main.cpp" }
  - { id: batocera-splash, resource: https://github.com/batocera-linux/batocera.linux/blob/master/package/batocera/core/batocera-splash/batocera-splash.mk, title: "Batocera batocera-splash package (splash.srt)" }
---

# Batocera settings and startup

How the settings, paths and options of Batocera are added to ES's while
`es_settings.cfg` stays ES's own as long as they are left alone.

Batocera's `es_settings.cfg` keeps its settings in a `<config>` element, ES's at the
top level. Both are read. The file is written in ES's form, and in Batocera's on a
Batocera installation ([installation
notes](batocera-installation.md#es_settingscfg-and-batoceraconf)).

| Subject | Rust |
|---|---|
| Added setting keys | `core::settings` (`added_default`, `ADDED_DEFAULTS`) |
| Key/value store of the system and game options | `core::system_conf` |
| Per-system overrides | `core::system_conf::{system_bool_setting, system_string_setting, system_override}` |
| Folders (`emulationstation.ini`) | `core::paths` |
| Command-line options, boot video | `app::es_main` |
| Ready flag | `core::platform::set_ready_flag` |

# Added setting keys

* `ADDED_DEFAULTS` holds Batocera's keys with Batocera's defaults[^batocera-settings].
  A key is not inserted when it is read, and is saved only when it differs from its
  default. So a file whose added keys are untouched is ES's, byte for byte.
* Some of ES's own keys take Batocera's default
  (`settings::BATOCERA_DEFAULTED_KEYS`): `EnableSounds`, `TransitionStyle`,
  `StartupSystem`, `CollectionSystemsAuto`, `UIMode_passkey`, `Scraper`,
  `ScraperResizeWidth`, `MaxVRAM`, `ThreadedLoading`, `PowerSaverMode`, and on a
  Batocera installation `SortAllSystems` ([core
  utilities](core-utils.md))[^es-settings].
* `ExitOnRebootRequired` and `AlternateSplashScreen` come from the command line and are
  never saved.
* Batocera's keys for Kodi and for Windows only are not there, nor a switch that would
  turn one of Batocera's behaviors off.
* Cost: a binary search in a static table of about 150 keys.

# System and game options (`core::system_conf`)

* Keys are `global.<option>`, `<system>.<option>` and `<system>["<rom
  file>"].<option>`[^batocera-systemconf]. They are kept in `es_settings.cfg`, as
  Batocera does without a `batocera.conf`, and in `batocera.conf` on a Batocera
  installation.
* An option is looked up for the game, then its system, then `global`; an empty or
  `auto` value falls through. Setting an option to one of these removes the key.
* Booleans are the strings `"1"` and `"0"`.
* Cost: one map lookup per level, without allocation.

# Per-system overrides

`<system>.<name>` replaces a global setting for one system: `"1"` or `"0"` for a
boolean, any text but an empty one or `auto` for a string (`FolderViewMode`,
`ShowFlags`...).

# Folders (`core::paths`)

* The defaults are ES's folders, and those of Batocera's generic build for what ES does
  not have (`~/.emulationstation/music`, `padtokey`)[^batocera-paths].
* `~/.emulationstation/emulationstation.ini` (`key=path` lines) moves them. It is read
  the first time a path is needed: one failed `open` when it is absent.
* Batocera bug fixed: `manual`, `versioninfo` and `kodi`, which are files, could not be
  overridden, because every value had to be a folder.

# Command-line options

Every ES option is kept, including `--no-confirm-quit` and `--scrape`, which Batocera
removed[^es-main]. Batocera's are added[^batocera-main]:

| Option | Effect |
|---|---|
| `--video FILE` | plays the file full screen, then exits |
| `--videoduration N` | stops that video after `N` tenths of a second |
| `--exit-on-reboot-required` | quits instead of asking for a reboot |
| `--no-startup-game` | does not launch the [startup game](batocera-launch.md#startup-game) |
| `--splash-image PATH` | another splash image |
| `--fullscreen` | turns the borderless full screen off |
| `--anti-aliasing 0\|2\|4` | `AntiAliasing`; another value is an error |

`--video` is also MiSTerStation's video driver option: `fbdev`, `sdl` and `desktop`
select the driver, anything else is a file.

**Boot video**: a boot script starts it as a second process while the frontend loads.
It stops at the end of the file or of the duration, when the ready flag appears, or on a
quit event. It takes the screen from Main_MiSTer on a MiSTer. The subtitle file beside
the video is shown, as Batocera's `splash.srt`, which gives the
version[^batocera-splash]; the FFmpeg player follows libVLC's rules for it ([video
notes](core-video.md)). A build without a video player says so in the log and exits.
Batocera bug fixed: each frame counted the whole time since the start, so
`--videoduration` stopped far too early.

# Ready flag

`/tmp/emulationstation.ready` is written once the start view is shown, right before the
main loop[^batocera-api]. Boot scripts and the boot video wait for it.

[^batocera-settings]: Batocera Settings.cpp
[^es-settings]: EmulationStation Settings.cpp
[^batocera-systemconf]: Batocera SystemConf.cpp
[^batocera-paths]: Batocera Paths.cpp
[^es-main]: EmulationStation main.cpp
[^batocera-main]: Batocera main.cpp
[^batocera-splash]: Batocera batocera-splash package (splash.srt)
[^batocera-api]: Batocera ApiSystem.cpp
