---
type: Porting Notes
title: "Running in place of Batocera's ES on a Batocera installation"
description: "How MiSTerStation detects a Batocera installation and then takes Batocera's conventions in place of ES's (confirm and cancel buttons, file layout, batocera.conf, es_settings.cfg form, language, game launch environment and logs, quit flags, menu behaviors, font scale, default font, text list layout and video snapshot with every theme, Batocera 43.1's main menu, submenus, system scripts and system view help bar), with nothing changed elsewhere and one stat at startup as the cost."
tags: [batocera, installation, paths, input, buttons, system-conf, locale, launch, sway, wayland, menus, scripts, help-prompts]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-08T16:14:06Z }
sources:
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: settings-startup, resource: /porting/batocera-settings-startup.md, title: "Batocera settings and startup" }
  - { id: theme-rendering, resource: /porting/batocera-theme-rendering.md, title: "Batocera theme dialect: rendering in the core components" }
  - { id: b-paths, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/Paths.cpp, title: "Batocera Paths.cpp" }
  - { id: b-inputconfig, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/InputConfig.cpp, title: "Batocera InputConfig.cpp (BUTTON_OK, AssignActionButtons)" }
  - { id: b-guiinputconfig, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/guis/GuiInputConfig.cpp, title: "Batocera GuiInputConfig.cpp" }
  - { id: b-systemconf, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/SystemConf.cpp, title: "Batocera SystemConf.cpp" }
  - { id: b-settings, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/Settings.cpp, title: "Batocera Settings.cpp (saveFile)" }
  - { id: b-locale, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/LocaleES.cpp, title: "Batocera LocaleES.cpp" }
  - { id: b-platform, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/utils/Platform.cpp, title: "Batocera Platform.cpp (ProcessStartInfo::run, processQuitMode)" }
  - { id: b-font, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/resources/Font.cpp, title: "Batocera Font.cpp (Font::get, getFromTheme)" }
  - { id: b-renderer, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/renderers/Renderer.cpp, title: "Batocera Renderer.cpp (ScreenSettings::fontScale)" }
  - { id: b-linux, resource: https://github.com/batocera-linux/batocera.linux, title: "batocera.linux (emulationstation-standalone, sway-launch, S31emulationstation, /etc/sway/config; read on a Batocera 43.1 installation)" }
  - { id: b43-guimenu, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiMenu.cpp, title: "Batocera 43.1 GuiMenu.cpp (main menu, game, UI, sound, network, updates, system, developer and quit menus)" }
  - { id: b43-apisystem, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/ApiSystem.cpp, title: "Batocera 43.1 ApiSystem.cpp (the scripts and their arguments)" }
  - { id: b43-controllers, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiControllersSettings.cpp, title: "Batocera 43.1 GuiControllersSettings.cpp" }
  - { id: b43-sysinfo, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiSystemInformation.cpp, title: "Batocera 43.1 GuiSystemInformation.cpp" }
  - { id: b43-systemview, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/views/SystemView.cpp, title: "Batocera 43.1 SystemView.cpp (getHelpPrompts, input)" }
---

# Running in place of Batocera's ES on a Batocera installation

MiSTerStation replaces Batocera's EmulationStation on a Batocera
installation (first tested on a Batocera 43.1 Raspberry Pi 4 cabinet,
sway / Wayland, GLES). There it takes Batocera's conventions, and nothing
changes elsewhere (RetroPie / ES files, MiSTer)[^decisions].

# Detection (`core::installation`)

* Marker: `/usr/share/batocera/batocera.version`, Batocera's own version
  file (its `Paths::getVersionInfoPath`[^b-paths], read by
  `batocera-version` and the updater). It is part of the read-only
  system image (`/usr` is Batocera's squashfs), so it exists from the
  first boot whatever the user data holds, and no other distribution
  ships it. Rejected: `/userdata/system/batocera.conf` (user data, can be
  copied to another machine or be missing), the `BATOCERA` partition
  label and `/boot/batocera-boot.conf` (boot medium specific).
* `installation::is_batocera()`: one `stat` the first time (at startup),
  then an atomic load. In test builds it is false unless a test sets it
  (`set_batocera_for_test`, restored by the test lock): tests never depend
  on the machine.

# Confirm and cancel buttons

| | ES / RetroPie / MiSTer | Batocera installation |
|---|---|---|
| Confirm (`button_ok()`) | `"a"` (east) | `"b"` (south), Batocera's non-`INVERTEDINPUTCONFIG` build[^b-inputconfig] |
| Cancel (`button_back()`) | `"b"` | `"a"` |
| `InvertButtons` on | swapped | swapped |

* Every screen checks and prompts `button_ok()` / `button_back()`
  (Batocera's `BUTTON_OK` / `BUTTON_BACK`) instead of ES's literal `"a"` /
  `"b"`: about 40 input checks and 30 help prompts in the components,
  dialogs, menus and views. The help bar then shows Batocera's `B` icon
  for the confirm action there (Batocera 43's `button_a.svg` /
  `button_b.svg` are ES's).
* The default keyboard configuration maps Return and Escape to them
  (Batocera's `loadDefaultKBConfig`).
* The input configuration screen asks for `B` (south, the confirm button
  there) before `A` (east), never lets `B` be skipped and applies
  Batocera's one-button rule to `A`, as Batocera's list (`b` SOUTH, `a`
  EAST)[^b-guiinputconfig]. The labels stay ES's ("BUTTON B / SOUTH").
* Behavior change elsewhere: `InvertButtons` now swaps the two buttons in
  ES's own screens too (it only reached the on-screen keyboard and the
  long-press helpers), which is what its label says.
* Cost: one settings lookup and one atomic load per check.

# File layout (`core::paths`)

`Paths::batocera(home)` is Batocera's `Paths()` with `BATOCERA`
defined[^b-paths], `/userdata/system` being the home folder and
`/userdata` its parent (they are under Batocera's launcher, which exports
`HOME=/userdata/system`, and in root's shell; a test run with another
`HOME` keeps its files apart):

| Path | ES | Batocera installation |
|---|---|---|
| Configuration (`paths::user_es()`): `es_settings.cfg`, `es_input.cfg`, `es_log.txt`, collections, `themesettings`, `gamelists/`, `tmp/`, `recovery/`, scrapers' resources, `es_theme_default.xml`, `gamecontrollerdb.txt` | `~/.emulationstation` | `/userdata/system/configs/emulationstation` |
| Program data (`es_systems.cfg`, `es_features.cfg`, `es_input.cfg`, `es_systems_*.cfg`, scripts, resources fallback) | the binary's folder (`/etc/emulationstation` for `es_systems.cfg` and `es_features.cfg`) | `/usr/share/emulationstation` |
| Theme sets | `/etc/emulationstation/themes`, then `~/.emulationstation/themes` | `/userdata/themes`, `/usr/share/emulationstation/themes`, the configuration folder's `themes`, `/etc/emulationstation/themes` (Batocera's order: a later folder's set wins) |
| Logs (game launch logs) | the configuration folder | `/userdata/system/logs` |
| Screenshots, saves, user music, decorations, shaders, sounds | (empty) | `/userdata/...` |
| System music, decorations, shaders, key mappings, time zones, manual, version, Kodi | | Batocera's `/usr/share/...` and `/usr/bin/kodi` |
| System configuration | `es_settings.cfg` | `/userdata/system/batocera.conf` |

* `es_systems.cfg`: the configuration folder's `es_systems_custom.cfg`,
  its `es_systems.cfg`, then `/usr/share/emulationstation/es_systems.cfg`,
  then RetroPie's `/etc` one (Batocera's `getConfigPath`); the
  `es_systems_*.cfg` overlays are read from the configuration and program
  folders.
* Resources: the configuration folder's, the binary's, then Batocera's
  `/usr/share/emulationstation/resources`, then the working folder's.
  Deviation: Batocera looks in its program folder before the binary's;
  MiSTerStation's own resources (fonts, translations, help images) must
  win over Batocera ES's.
* `emulationstation.ini` (in the configuration folder) still overrides
  the paths; the detection pass is skipped (Batocera overwrites what it
  finds).
* `paths::user_es()` is computed from the home folder (no
  `emulationstation.ini` read): the configuration files are found before
  the other paths are needed.

# `es_settings.cfg` and `batocera.conf`

* `es_settings.cfg` is read in both forms (ES's top-level entries,
  Batocera's `<config>` element)[^settings-startup] and written on a Batocera installation in
  Batocera's form[^b-settings]: a `<config>` root, only the values that
  differ from their default (a key without default only when it is not
  `false` / `0` / empty), the "don't save" list applied to the strings
  too, maps at their default left out. Batocera's tools and its own ES
  keep reading it. Elsewhere ES's form, unchanged.
* `core::system_conf` (Batocera's `SystemConf`) is backed by
  `batocera.conf`[^b-systemconf]: `key=value` lines read once at the first
  lookup (`#` / `;` lines, lines without `=`, empty keys or values
  skipped), Batocera's defaults (`system.hostname`, `kodi.enabled`,
  `audio.bgmusic`, `wifi.enabled`, `global.retroachievements*`...), values
  stored as given (`""` and `auto` remove the line when saved, except
  `audio.device`). `system_conf::save` writes the changed keys back in
  place: a key's line, or its commented-out line, takes the new value; an
  emptied key's lines are removed; a new key is appended; the file is not
  created when missing. It runs with `settings::save_file`. Batocera's
  `emulatorlauncher` and `batocera-settings` scripts then see what the
  menus set (emulators and cores, game options, language...).
* Batocera quirk kept: a value set back to its default keeps its line
  (Batocera means to remove it but looks the default up with the `=`
  appended); other tools may read these lines.
* The per-system overrides (`<system>.FolderViewMode`, `.ShowFlags`...)
  stay settings, as in Batocera.
* Cost: the file read once (28 KB on the cabinet), one mutex and one map
  search per lookup; the write only after a change.

# Language

* Batocera's Linux build takes the UI language from the environment
  through gettext (`EsLocale::init`, `setlocale(LC_MESSAGES, "")`)[^b-locale];
  its launcher `emulationstation-standalone` exports `LC_ALL` and `LANG`
  from `batocera.conf`'s `system.language`[^b-linux]. The other features
  (keyboard layout, genres, scrapers, region flags) read `system.language`
  from `batocera.conf`.
* Here (`es_main::startup_language`): the first of `LC_ALL`,
  `LC_MESSAGES`, `LANG` naming a language (`fr_FR.UTF-8` → `fr_FR`; `C` /
  `POSIX` English), else `batocera.conf`'s `system.language`; the other
  features read `system_conf::get("system.language")` (`batocera.conf`).
  The LANGUAGE picker writes `system.language` to `batocera.conf`, which
  Batocera's launcher exports at the next start. Elsewhere the `Language`
  setting, unchanged.

# Launching games

* Batocera's ES inherits its compositor's environment: sway runs
  `exec /usr/bin/emulationstation-standalone` from `/etc/sway/config`,
  so `SWAYSOCK`, `I3SOCK` (`/var/run/sway-ipc.0.sock`),
  `WAYLAND_DISPLAY`, `DISPLAY`, `XDG_SESSION_TYPE` and
  `XDG_RUNTIME_DIR=/var/run` reach ES; the launcher adds `HOME`,
  `LC_ALL` / `LANG`, `SDL_NOMOUSE=1`, a D-Bus session
  (`dbus-run-session`) and `cd /userdata`[^b-linux]. `emulatorlauncher`
  asks sway for the outputs with `swaymsg`, which needs `SWAYSOCK`.
* Started by that launcher in place of Batocera's ES, MiSTerStation
  inherits all of it. Started another way (a shell, a test script
  exporting only `WAYLAND_DISPLAY`), `installation::compositor_env` adds
  what is missing to the game's command: `SWAYSOCK` and `I3SOCK` from the
  `sway-ipc.*.sock` file of `XDG_RUNTIME_DIR` (`/var/run` by default), and
  `XDG_SESSION_TYPE=wayland`; nothing without `WAYLAND_DISPLAY`.
* The command runs as Batocera's `ProcessStartInfo::run`[^b-platform]:
  its error output in `/userdata/system/logs/es_launch_stderr.log`, the
  first 300 lines of its output in `es_launch_stdout.log` (`/dev/null`
  with LOG LEVEL disabled), its exit status kept
  (`installation::batocera_launch_command`).
* Cost: one listing of `XDG_RUNTIME_DIR` per launch, only when `SWAYSOCK`
  is missing.

# Quitting

Batocera's launcher restarts ES in a loop until it finds
`/tmp/shutdown.please` or `/tmp/reboot.please`; Batocera has no `sudo`.
On a Batocera installation `processQuitMode` leaves Batocera's flags
(`/tmp/restart.please`, `/tmp/reboot.please`, `/tmp/shutdown.please`) and
runs `shutdown -r now` / `shutdown -P -h now`[^b-platform]
(`platform::quit_files`); elsewhere ES's (`/tmp/es-*`, `sudo shutdown`).

# Menu behaviors and font scale with every theme

Owner's decision: Batocera's behaviors that apply only with `batocera`
themes elsewhere apply with every theme on a Batocera installation, as
in Batocera ([rendering notes](/porting/batocera-theme-rendering.md),
"Menu behaviors"[^theme-rendering]):

* `menu_theme::batocera_menu_behaviors()` (a `batocera` menu theme, or a
  Batocera installation): the opening animations (main menu, game list
  options, quick access) and the game menu's side panel, the blinking
  text cursor, RESET in ES's text-edit popup, the wider slider on small
  outputs. The menus keep ES's look with RetroPie themes.
* `FontScale` (Batocera's `ScreenSettings::fontScale`[^b-renderer]): every
  font but the menu theme's is 1.31 times larger below 720 output lines,
  1.5 times below 320, or the `FontScale` setting
  (`ThemeEnvironment::font_scale`, applied by `Font::get`; the menu theme's
  fonts keep `MenuFontScale` through `Font::get_unscaled`). 1 elsewhere.
  Batocera bug fixed: Batocera scales a theme font that only sets
  `fontPath` twice (its `getFromTheme` passes the scaled size of the
  original font to `Font::get` again)[^b-font].
* Default font: ES's default font paths (`FONT_PATH_REGULAR`,
  `FONT_PATH_LIGHT`, an empty path) load `ubuntu_condensed.ttf`, Batocera's
  Linux default, bundled byte for byte (`ThemeEnvironment::batocera_fonts`,
  applied by `Font::get` and `Font::get_unscaled`); a theme naming a file
  keeps it. The environment is installed before the window's default
  fonts are made, so the loading screen follows too
  ([resources notes](/porting/core-resources.md), "Batocera's default
  font"). Hebrew text falls back to Batocera's Rubik, bundled byte for
  byte, instead of ES's OpenSans Hebrew. ES's fonts elsewhere.
* Game list text lists: Batocera's layout (rows from the top, the
  cursor's row centered with partial rows at the edges, clipped at the
  box, `lines`), decided when the theme is applied
  ([rendering notes](/porting/batocera-theme-rendering.md), "Text lists").
* `md_video`'s snapshot in the video, grid and game carousel views: the
  game's image (`batocera_details::view_video_snapshot`), not ES's
  thumbnail ([game list notes](/porting/batocera-gamelist.md)).

# Main menu, submenus and help bar

On a Batocera installation the main menu is Batocera 43.1's
(`GuiMenu`, `BATOCERA` build)[^b43-guimenu], from
`gui_menu::batocera`; elsewhere ES's menu with Batocera's additions and
the MiSTer menus, unchanged.

| Entry (full UI) | What it holds |
|---|---|
| RETROACHIEVEMENTS | as elsewhere (shown with an account and the menu item on) |
| GAME SETTINGS | TOOLS (UPDATE GAMELISTS, RETROACHIEVEMENTS when not a main entry), ACCOUNTS (RETROACHIEVEMENT SETTINGS), SAVESTATES (`global.autosave`, `global.incrementalsavestates`, `global.savestates`), DEFAULT GLOBAL SETTINGS (aspect ratio, video mode from `batocera-resolution listModes`, smoothing, rewind, integer scaling, LATENCY REDUCTION, AI GAME TRANSLATION, each hidden when `es_features.cfg` declares the global option, then the catalog's global options and AUTOCONFIGURE CONTROLLERS), SYSTEM SETTINGS (PER SYSTEM ADVANCED CONFIGURATION) |
| CONTROLLER & BLUETOOTH SETTINGS | the controller menu with Batocera's title and mapping text (south confirms), BLUETOOTH (ENABLE BLUETOOTH: `controllers.bluetooth.enabled`, `batocera-bluetooth enable/disable` at once, the menu reopened), BEHAVIOR (RESTRICT JOYSTICKS HOTKEYS TO EXIT: `global.exithotkeyonly`) |
| USER INTERFACE SETTINGS | APPEARANCE (THEME SET sorted without case, THEME CONFIGURATION or GAMELIST VIEW STYLE), DISPLAY OPTIONS (screensaver, list and launch transitions, media while scrolling, clock, help, battery), GAMELIST OPTIONS, ICONS; the views reloaded and the main menu rebuilt as Batocera does |
| GAME COLLECTION SETTINGS | as elsewhere |
| SOUND SETTINGS | VOLUME (system volume, music volume, volume overlay), MUSIC, SOUNDS (navigation sounds, video preview audio) |
| NETWORK SETTINGS (with `batocera-wifi`) | IP ADDRESS (Batocera's `queryIPAddress`), INTERNET STATUS (`ping` of 8.8.8.8, 1.1.1.1, 9.9.9.9), SHOW NETWORK INDICATOR, HOSTNAME (`system.hostname`), ENABLE WIFI (applied at once, the menu reopened), WIFI SSID, WIFI KEY, WIFI COUNTRY (ISO 3166 list); saving runs `batocera-wifi enable <ssid> <key> <country>` or `disable` when they changed |
| SCRAPER | the SCRAPER menu (Batocera's scraper screen holds these options in tabs) |
| UPDATES & DOWNLOADS | DOWNLOADS (THEMES, after the network check), SOFTWARE UPDATES with `batocera-upgrade` (CHECK FOR UPDATES `updates.enabled`, UPDATE TYPE `updates.type` stable / butterfly, saved at once) |
| SYSTEM SETTINGS | SYSTEM (INFORMATION, LANGUAGE (REGION), KEYBOARD LAYOUT and VARIANT with `batocera-keyboard`, TIME ZONE with `batocera-timezone`, 12-hour clock, POWER SAVING MODE, SCREEN READER, USER INTERFACE MODE), HARDWARE (BRIGHTNESS of `/sys/class/backlight`, VIDEO OUTPUT `batocera-config lsoutputs`, VIDEO MODE `es.resolution`, AUDIO OUTPUT and PROFILE with `batocera-audio`, SCREEN ROTATION `display.rotate`, SPLASH SETTING, OVERCLOCK with `batocera-overclock`), STORAGE (STORAGE DEVICE with `batocera-config storage`, EXTRA DRIVE FILESYSTEM TYPE), ADVANCED (SERVICES with `batocera-services`, SECURITY with `batocera-config getRootPassword`, FRONTEND DEVELOPER OPTIONS) |
| QUIT | RESTART SYSTEM, SUSPEND SYSTEM (with `pm-is-supported --suspend`, `batocera-shutdown gui`), SHUTDOWN SYSTEM, FAST SHUTDOWN SYSTEM, each after its question |

* Kid and Kiosk modes: INFORMATION (Batocera's information screen:
  version from `batocera-version`, disk usage, `batocera-info --full`),
  UNLOCK USER INTERFACE MODE, QUIT. The QUICK ACCESS menu gets ENABLE /
  DISABLE PLANE MODE (`batocera-planemode`) and Batocera's quit rows.
* The footer keeps naming MiSTerStation (Batocera's shows
  `BATOCERA.LINUX ES V<version>`).
* `api_system` (Batocera's `ApiSystem`[^b43-apisystem]) runs the scripts
  as Batocera does: `system()` for the actions, the output lines for the
  lists; a feature is offered when its program is in `/usr/bin`
  (`isScriptingSupported`). Batocera bug fixed: user text (Wi-Fi name and
  key, time zone, audio device...) is quoted for the shell, where Batocera
  put it between double quotes. In test builds the commands go to a
  recording fake: no test starts a process.
* Changes needed to apply them: OVERCLOCK, KEYBOARD LAYOUT, STORAGE DEVICE,
  SECURITY and the font scales show REBOOT REQUIRED; VIDEO OUTPUT and
  SCREEN ROTATION too, or quit with `--exit-on-reboot-required`. The
  language applies at once (Batocera asks for a restart).
* Batocera bug fixed: with the current storage missing from
  `batocera-config storage list`, every close of SYSTEM SETTINGS set the
  storage again and asked for a reboot; the choice shown when the menu
  opened is the reference. A size of 1024 TB or more no longer reads past
  the unit list of the disk usage.
* Help bar of the system view[^b43-systemview]: CHOOSE, SELECT, RANDOM
  (X), SEARCH (Y, with the all-games collection), Batocera's literal `b`
  NAVIGATION BAR (dropped as a duplicate of SELECT, as in Batocera) and
  FILES (F1, full UI; the image is Batocera's `:/help/F1.svg`); no QUICK
  ACCESS prompt. F1 on a keyboard runs `filemanagerlauncher` with the
  screen, sound and input released, as a game runs. The main menu's
  prompts were already Batocera's.
* Not ported yet (each entry hidden until it is): NETPLAY on X with SEARCH/RANDOM on Y and
  NETPLAY SETTINGS (Batocera's lobby and its settings), MISSING BIOS
  CHECK (`batocera-systems`), DECORATIONS, SHADER SET and VIDEO FILTER
  rows (hidden anyway when the catalog declares them, as Batocera 43.1's
  does), Bluetooth pairing and device list (`batocera-bluetooth trust`,
  `list`, `connect`, `remove`, `live_devices`), joystick and global
  hotkeys and keyboard-to-pads, the Wi-Fi network list (`batocera-wifi
  scanlist`), the store and the bezel project, software update progress
  (`batocera-upgrade`), DMD, MULTISCREENS and LED settings, backup,
  install, eject and format (`batocera-sync`, `batocera-install`,
  `batocera-storage-manager`, `batocera-format`), the video driver part
  of INFORMATION, and Kodi (not in Batocera 43.1's build).
* Cost: nothing while no menu is open; a menu runs the scripts Batocera's
  runs when it opens or saves, on the UI thread as Batocera does.

# Verification

Unit tests: `installation` (marker, compositor variables, launch command
and exit status, the files in the configuration folder), `paths`
(Batocera's paths, overrides, cache per installation), `theme_data`
(theme folders), `settings` (Batocera's form), `system_conf`
(`batocera.conf` lines and saving, the store on a Batocera installation),
`es_main` (startup language), `platform` (quit flags), `input_config`,
`gui_input_config` and `switch_component` (buttons), `menu_theme`,
`gui_text_edit_popup`, `environment` and `font` (behaviors, font
scale and default font), `text_list_component`, `batocera_details` and
`video_game_list_view` (text list layout and video snapshot with a
RetroPie theme), `api_system` (scripts, quoting, parsing, with the
commands' fake), `gui_menu::batocera` (main menu, submenus, scripts run
on save, quit rows, plane mode, controllers) and `system_view` (help
prompts).

[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^settings-startup]: Batocera settings and startup
[^theme-rendering]: Batocera theme dialect: rendering in the core components
[^b-paths]: Batocera Paths.cpp
[^b-inputconfig]: Batocera InputConfig.cpp (BUTTON_OK, AssignActionButtons)
[^b-guiinputconfig]: Batocera GuiInputConfig.cpp
[^b-systemconf]: Batocera SystemConf.cpp
[^b-settings]: Batocera Settings.cpp (saveFile)
[^b-locale]: Batocera LocaleES.cpp
[^b-platform]: Batocera Platform.cpp (ProcessStartInfo::run, processQuitMode)
[^b-font]: Batocera Font.cpp (Font::get, getFromTheme)
[^b-renderer]: Batocera Renderer.cpp (ScreenSettings::fontScale)
[^b-linux]: batocera.linux (emulationstation-standalone, sway-launch, S31emulationstation, /etc/sway/config; read on a Batocera 43.1 installation)
[^b43-guimenu]: Batocera 43.1 GuiMenu.cpp (main menu, game, UI, sound, network, updates, system, developer and quit menus)
[^b43-apisystem]: Batocera 43.1 ApiSystem.cpp (the scripts and their arguments)
[^b43-systemview]: Batocera 43.1 SystemView.cpp (getHelpPrompts, input)
