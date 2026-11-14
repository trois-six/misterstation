---
type: Porting Notes
title: "Batocera settings and startup: system configuration, added keys, paths, command line, ready flag"
description: "How MiSTerStation adds Batocera's system-level key/value store, per-system overrides, the setting keys of Batocera's features, the configurable directory layout, the new command-line options and the ready flag file, with what each costs and how it stays free when unused."
tags: [batocera, settings, system-conf, paths, command-line, startup, boot-video]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-14T10:00:00Z }
sources:
  - { id: features, resource: /research/batocera/features.md, title: "Inventory of Batocera EmulationStation features (A1, A2, A3, A14, A15)" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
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

Wave 0 of the Batocera features[^features] (items A1, A2, A3, A14, A15
and the setting keys of the later waves). Batocera's behavior is the
default with no switch back to ES's[^decisions]; `es_settings.cfg` stays
ES's own while the added keys are left alone. Everything below is
re-implemented from Batocera's behavior, not copied.

Batocera's `es_settings.cfg` keeps its settings in a `<config>` element; ES's has them at the top level. Both are read, as Batocera reads both (`Settings::load_file_from`); the file is written in ES's form, and on a Batocera installation in Batocera's form, with Batocera's defaults and key names ([installation notes](batocera-installation.md), "`es_settings.cfg` and `batocera.conf`"). Before this, a Batocera file read as empty and the next save wrote the defaults over it (found on a Batocera cabinet).

| Item | Rust |
|---|---|
| Added setting keys | `core::settings` (`added_default`, `ADDED_DEFAULTS`) |
| A1 system-level key/value store | `core::system_conf` (new) |
| A2 per-system overrides | `core::system_conf::{system_bool_setting, system_string_setting, system_override}` |
| A3 directory layout (`emulationstation.ini`) | `core::paths` (new) |
| A14 command-line options | `app::es_main::parse_args`, `play_video`, `boot_video_loop` |
| A15 ready flag | `core::platform::{set_ready_flag, is_ready_flag_set}`, written by `es_main::run` |

# Added setting keys

* `ADDED_DEFAULTS` lists every `Settings` key of Batocera's G and S
  features the later waves read, with Batocera's defaults[^batocera-settings]
  (e.g. `DrawClock` true, `FolderViewMode` `never`, `ShowFoldersFirst`
  true, `UseOSK` true, `audio.bgmusic` true, `INPUT P1NAME`..`P8NAME`
  `DEFAULT`). It is sorted and searched by binary search.
* The keys are **not inserted** in the maps: a getter falls back to the
  table when the key is unset (no allocation, no "unset setting" log, no
  insertion: ES's insert-on-get quirk is kept for every other key).
* `saveFile` skips an added key whose value is its default, and always
  skips `ExitOnRebootRequired` and `AlternateSplashScreen` (set by
  `--exit-on-reboot-required` / `--splash-image`, never saved, whatever
  their type). So a file saved with the added keys left alone, or set back
  to their defaults, is byte-identical to ES's
  (`tests/es_reference_settings.rs` checks it against the reference ES).
* Keys ES already has: their defaults follow Batocera's
  (`EnableSounds`, `TransitionStyle`, `StartupSystem`,
  `CollectionSystemsAuto`, `SortAllSystems` on a Batocera installation,
  `UIMode_passkey`, `Scraper`, `ScraperResizeWidth`, `MaxVRAM`,
  `ThreadedLoading`: the owner's decision of 2026-11-01;
  `PowerSaverMode` `default` since 2026-11-11, the cabinet's POWER SAVER
  MODE showing DISABLED where Batocera shows DEFAULT), listed in
  `settings::BATOCERA_DEFAULTED_KEYS`; the reference tests switch them
  back to ES's (`settings::use_es_defaults`) and record them as
  documented deviations ([core utilities](core-utils.md), "Deliberate
  differences")[^es-settings]. `MonitorID` keeps ES's.
* Not added: class-B keys (netplay, RetroArch, Kodi, Windows-only
  `ShowOnlyExit` / `HidJoysticks` / `AlwaysOnTop`; `ScrapePadToKey` is added
  since 2026-11-11, for PADTOKEY SETTINGS), and
  the ES-compatibility switches `features.md` proposed (`WriteReadyFlag`,
  `ThemedSplash`, `GamelistDecorations`...), since Batocera's behavior has
  no switch.
* Run-time keys (`<system>.sort`, `<system>.ungroup`...): the
  non-inserting `get_bool_or` / `get_int_or` / `get_float_or` /
  `get_string_or` / `with_string`, and `set_*_unless_default`, which
  removes the key when it is set to its default (Batocera saves only
  non-default values).
* Cost: one binary search over ~150 static entries on the first read of
  an unset added key; nothing stored, nothing saved.

# A1: system-level key/value store (`core::system_conf`)

* Keys `global.<option>`, `<system>.<option>`,
  `<system>["<rom file>"].<option>` and other system keys, kept in
  `es_settings.cfg` as `<string>` entries (Batocera's own behavior when it
  has no `batocera.conf`)[^batocera-systemconf]: no new file. On a
  Batocera installation the store is Batocera's `batocera.conf`, and the
  paths below are Batocera's ([installation notes](batocera-installation.md)).
* `set(name, "")` and `set(name, "auto")` remove the key (unless the key
  is an added setting with another default, like `Language`, mapped from
  `system.language`). Nothing is stored for an option at its default.
* `get_current_game_setting(system, path, option)`: game, then system,
  then global; an empty or `auto` value falls through; the global value is
  returned as is.
* `configuration_name`: `<system>["<file name>"]`, the file name without
  `=` and `#`.
* Booleans are `"1"` / `"0"` strings; `get_bool(name, default)` follows
  `SystemConf::getBool` (default true: anything but `"0"`).
* `config` (Batocera's `batocera.conf` path) is not supported: the keys
  always live in `es_settings.cfg`.
* Cost: one map lookup per level; the composed key is built in a reused
  per-thread buffer (no allocation once warmed up). With no key set the
  settings file is ES's own.

# A2: per-system overrides

* `system_bool_setting(system, name)`: `<system>.<name>` `"1"` / `"0"`
  overrides the global bool `name`, any other value uses it
  (`SystemData::getBoolSetting`).
* `system_string_setting(system, name)`: `<system>.<name>` when neither
  empty nor `auto`, else the global string (`FolderViewMode`, `ShowFlags`).
* `system_override` and `set_system_override` for the other cases.
* Hooking them into `SystemData` / `FileData` (FavoritesFirst,
  ShowHiddenFiles, FolderViewMode, sort...) belongs to the wave-1 agents
  that own those files.

# A3: directory layout (`core::paths`)

* `Paths` holds Batocera's folders and files (root, log, screenshots,
  saves, music, themes, padtokey, decorations, shaders, video filters,
  RetroAchievements sounds, time zones, manual, version info,
  Kodi)[^batocera-paths]; `paths::get()` returns them for the current home
  folder.
* Defaults are ES's paths: `~/.emulationstation` for the configuration
  and the log, `/etc/emulationstation/themes` and
  `~/.emulationstation/themes` for the themes; Batocera's generic-build
  paths for the folders ES has not (`~/.emulationstation/music`,
  `padtokey`, `notice.pdf`); empty for the others.
* `~/.emulationstation/emulationstation.ini` (`key=path` lines) moves them:
  a detection pass (folders next to the configuration folder), then the
  overrides, as Batocera does.
* Lean: Batocera probes three locations at every start; MiSTerStation
  reads only `~/.emulationstation/emulationstation.ini`, on the first
  `paths::get()`, with one `open` that fails when the file is absent
  (no I/O at all if no feature asks for a path). With the file, the
  detection pass costs ~20 `stat`s and one small read, once.
* Batocera bug fixed: file keys (`manual`, `versioninfo`, `kodi`) could
  not be overridden, since every value had to be a folder; they must be an
  existing file here.
* The result is cached with the home and binary folders it was computed
  for, so `--home` (processed before any use) and tests changing the home
  get fresh paths.
* Moving ES's own files (`es_log.txt`, the themes ES scans) to these paths
  is left to the owners of `core::log` and `core::theme_data`.

# A14: command-line options

Every ES option is kept, including `--no-confirm-quit` and `--scrape`
that Batocera removed[^es-main]. Added[^batocera-main]:

| Option | Effect |
|---|---|
| `--video FILE` | boot video mode: plays the file full screen, then exits |
| `--videoduration N` | stops the boot video after `N` tenths of a second of playback |
| `--exit-on-reboot-required` | `ExitOnRebootRequired` (not saved) |
| `--no-startup-game` | `CmdLine::no_startup_game` (the startup game, E10, is wave 1) |
| `--splash-image PATH` | `AlternateSplashScreen` (not saved; used by the splash, A16) |
| `--fullscreen` | `FullscreenBorderless` false |
| `--anti-aliasing 0\|2\|4` | `AntiAliasing`; any other value prints `Invalid anti-aliasing supplied.` and exits |

* `--video` is also MiSTerStation's video driver option: a driver name
  (`fbdev`, `sdl`, `desktop`) selects the driver, anything else is a boot
  video file; a missing value still prints `Invalid video driver
  supplied.`.
* Batocera's `--resolution` also turns `FullscreenBorderless` off and its
  `--home` skips a value starting with `-`: ES's behavior is kept for ES's
  options.
* Boot video (`playVideo`): removes the ready flag, opens the display
  (on a MiSTer it takes the screen from Main_MiSTer), plays the video with
  the build's player (`video::create_video_component`), stops at the end
  of the duration, when the ready flag appears or on a quit event (or
  `SIGTERM` on a MiSTer), then closes everything and exits with 0, before
  the log is opened (like Batocera).
* Batocera bug fixed: the loop never advanced its last tick, so each frame
  counted the whole time since the start and `--videoduration` stopped
  far too early; frame deltas are measured here.
* Lean: the loop sleeps to stay near 60 frames per second (Batocera relies
  on the vsync of `swapBuffers`, which the software renderer has not).
* The players report the end of the file (`set_on_video_ended`): the boot video stops there.
* Subtitles beside the video: Batocera's `VideoVlcComponent` lets libVLC
  load the subtitle file next to the media (`sub-autodetect-file`), and
  its build writes `splash.srt` beside `splash.mp4` (the version, over
  the first two seconds)[^batocera-splash]. The `vlc` player gets it from
  libVLC; the FFmpeg player is asked to do the same
  (`set_sidecar_detection(true)`, read on its decoder thread), with
  libVLC's file matching and decoding (its other videos only try
  `<video base name>.srt`),
  SubRip only (see [the video notes](core-video.md), "FFmpeg player").
  Today's Batocera image plays its boot splash outside ES, with mpv
  (`S28splash`: `--sub-auto` exact by default, `splash.screen.subtitle=0`
  gives `--no-sub-auto`, libass with DejaVu Sans); `--video` follows ES's
  libVLC path instead: same file, same cue, libVLC's style (white, black
  outline, 6.25 % of the picture height) rather than libass's.
* Without a video player (neither `vlc` nor `ffmpeg`), `--video` logs
  `Boot video not played: this build has no video player` and exits at
  once instead of drawing black frames until the ready flag.
* Cost: none unless an option is given; the boot video is a second,
  short-lived process (display, decoder, one `stat` of the flag per frame
  on `/tmp`; with the FFmpeg player, one listing of the video's folder and
  of its four subtitle folders and one read of the subtitle file when it
  starts).

# A15: ready flag

* `/tmp/emulationstation.ready` (empty) is written once the start view is
  shown, right before the main loop, as Batocera does after loading
  ([^batocera-api]); boot scripts and the boot video wait for it. No
  switch: Batocera's behavior.
* Cost: one file creation at startup on `/tmp` (tmpfs on MiSTer).

# Verification

* `cargo test --lib settings`: added keys sorted and distinct from ES's,
  read without insertion, saved only when changed, the command-line keys
  never saved, the non-inserting API.
* `cargo test --lib system_conf`: get/set/removal, `system.language`,
  booleans, configuration names, the game → system → global cascade,
  per-system overrides, no change to the settings when nothing is set.
* `cargo test --lib paths`: defaults, detection and overrides from an
  `emulationstation.ini`, the cache following the home folder.
* `cargo test --lib es_main`: the new options, `--video` driver or file,
  the boot video loop's four ends; `cargo test --lib platform`: the ready
  flag.
* `tests/es_reference_settings.rs` (strict run): added keys set to their
  defaults on our side only leave `saveFile` byte-identical to ES's.

[^features]: Inventory of Batocera EmulationStation features (A1, A2, A3, A14, A15)
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^batocera-settings]: Batocera Settings.cpp
[^batocera-systemconf]: Batocera SystemConf.cpp
[^batocera-paths]: Batocera Paths.cpp
[^batocera-main]: Batocera main.cpp
[^batocera-api]: Batocera ApiSystem.cpp
[^es-settings]: EmulationStation Settings.cpp
[^es-main]: EmulationStation main.cpp
[^batocera-splash]: Batocera batocera-splash package (splash.srt)
