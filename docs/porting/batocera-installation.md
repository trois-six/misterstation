---
type: Porting Notes
title: "Running in place of Batocera's ES on a Batocera installation"
description: "How MiSTerStation detects a Batocera installation and then takes Batocera's conventions in place of ES's (confirm and cancel buttons, file layout, batocera.conf, es_settings.cfg form, language, game launch environment and logs, quit flags, menu behaviors, font scale, default font, text list layout and video snapshot with every theme, Batocera 43.1's main menu, submenus, system scripts and system view help bar, and its system tools: BIOS check, shader, filter and decoration sets, content downloader, bezel project, software update, DMD, multi-screen and LED settings, backup, install, eject and format, video driver information), with nothing changed elsewhere and one stat at startup as the cost."
tags: [batocera, installation, paths, input, buttons, system-conf, locale, launch, sway, wayland, menus, scripts, help-prompts, bios, decorations, store, update, disks, leds]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-09T08:00:00Z }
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
  - { id: b43-bios, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiBios.cpp, title: "Batocera 43.1 GuiBios.cpp" }
  - { id: b43-viewcontroller, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/views/ViewController.cpp, title: "Batocera 43.1 ViewController.cpp (checkLaunchOptions)" }
  - { id: b43-store, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiBatoceraStore.cpp, title: "Batocera 43.1 GuiBatoceraStore.cpp" }
  - { id: b43-bezel, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiBezelInstaller.cpp, title: "Batocera 43.1 GuiBezelInstaller.cpp" }
  - { id: b43-update, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiUpdate.cpp, title: "Batocera 43.1 GuiUpdate.cpp (GuiUpdate, ThreadedUpdater)" }
  - { id: b43-installer, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/ContentInstaller.cpp, title: "Batocera 43.1 ContentInstaller.cpp" }
  - { id: b43-disks, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiInstallStart.cpp, title: "Batocera 43.1 GuiBackupStart.cpp, GuiBackup.cpp, GuiInstallStart.cpp, GuiInstall.cpp" }
  - { id: b43-formatter, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/ThreadedBluetooth.cpp, title: "Batocera 43.1 ThreadedBluetooth.cpp (ThreadedFormatter)" }
  - { id: b43-renderer, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/renderers/Renderer_GLES20.cpp, title: "Batocera 43.1 Renderer_GLES20.cpp (getDriverInformation)" }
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
  outputs.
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
| GAME SETTINGS | TOOLS (UPDATE GAMELISTS, RETROACHIEVEMENTS when not a main entry), ACCOUNTS (RETROACHIEVEMENT SETTINGS), BIOS SETTINGS with `batocera-systems` (MISSING BIOS CHECK, CHECK BIOS FILES BEFORE RUNNING A GAME), SAVESTATES (`global.autosave`, `global.incrementalsavestates`, `global.savestates`), DEFAULT GLOBAL SETTINGS (aspect ratio, video mode from `batocera-resolution listModes`, smoothing, rewind, integer scaling, SHADER SET, VIDEO FILTER, DECORATIONS, LATENCY REDUCTION, AI GAME TRANSLATION, each hidden when `es_features.cfg` declares the global option, then the catalog's global options and AUTOCONFIGURE CONTROLLERS), SYSTEM SETTINGS (PER SYSTEM ADVANCED CONFIGURATION) |
| CONTROLLER & BLUETOOTH SETTINGS | the controller menu with Batocera's title and mapping text (south confirms), BLUETOOTH (ENABLE BLUETOOTH: `controllers.bluetooth.enabled`, `batocera-bluetooth enable/disable` at once, the menu reopened), BEHAVIOR (RESTRICT JOYSTICKS HOTKEYS TO EXIT: `global.exithotkeyonly`) |
| USER INTERFACE SETTINGS | APPEARANCE (THEME SET sorted without case, THEME CONFIGURATION or GAMELIST VIEW STYLE), DISPLAY OPTIONS (screensaver, list and launch transitions, media while scrolling, clock, help, battery), GAMELIST OPTIONS, ICONS; the views reloaded and the main menu rebuilt as Batocera does |
| GAME COLLECTION SETTINGS | as elsewhere |
| SOUND SETTINGS | VOLUME (system volume, music volume, volume overlay), MUSIC, SOUNDS (navigation sounds, video preview audio) |
| NETWORK SETTINGS (with `batocera-wifi`) | IP ADDRESS (Batocera's `queryIPAddress`), INTERNET STATUS (`ping` of 8.8.8.8, 1.1.1.1, 9.9.9.9), SHOW NETWORK INDICATOR, HOSTNAME (`system.hostname`), ENABLE WIFI (applied at once, the menu reopened), WIFI SSID, WIFI KEY, WIFI COUNTRY (ISO 3166 list); saving runs `batocera-wifi enable <ssid> <key> <country>` or `disable` when they changed |
| SCRAPER | the SCRAPER menu (Batocera's scraper screen holds these options in tabs) |
| UPDATES & DOWNLOADS | DOWNLOADS (CONTENT DOWNLOADER with `batocera-store`, THEMES, THE BEZEL PROJECT with `batocera-es-thebezelproject`, each after the network check), SOFTWARE UPDATES with `batocera-upgrade` (CHECK FOR UPDATES `updates.enabled`, UPDATE TYPE `updates.type` stable / butterfly, saved at once, START UPDATE or APPLY UPDATE) |
| SYSTEM SETTINGS | SYSTEM (INFORMATION, LANGUAGE (REGION), KEYBOARD LAYOUT and VARIANT with `batocera-keyboard`, TIME ZONE with `batocera-timezone`, 12-hour clock, POWER SAVING MODE, SCREEN READER, USER INTERFACE MODE), HARDWARE (BRIGHTNESS of `/sys/class/backlight`, VIDEO OUTPUT `batocera-config lsoutputs`, VIDEO MODE `es.resolution`, AUDIO OUTPUT and PROFILE with `batocera-audio`, SCREEN ROTATION `display.rotate`, SPLASH SETTING, OVERCLOCK with `batocera-overclock`, DMD, MULTISCREENS), LED HARDWARE (with a colour LED), STORAGE (STORAGE DEVICE with `batocera-config storage`, BACKUP USER DATA with `batocera-sync`, INSTALL ON A NEW DISK with `batocera-install`, EJECT AN EXTRA DISK, EXTRA DRIVE FILESYSTEM TYPE), ADVANCED (SERVICES with `batocera-services`, SECURITY with `batocera-config getRootPassword`, FRONTEND DEVELOPER OPTIONS) |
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
  NETPLAY SETTINGS (Batocera's lobby and its settings), Bluetooth
  pairing and device list (`batocera-bluetooth trust`, `list`,
  `connect`, `remove`, `live_devices`), joystick and global hotkeys and
  keyboard-to-pads, the Wi-Fi network list (`batocera-wifi scanlist`),
  and Kodi (not in Batocera 43.1's build). The system tools are in the
  next section.
* Cost: nothing while no menu is open; a menu runs the scripts Batocera's
  runs when it opens or saves, on the UI thread as Batocera does.

# System tools

The tools of Batocera 43.1's menus, through Batocera's scripts
(`api_system`, the recording fake in tests), on a Batocera installation
only.

## BIOS check

* GAME SETTINGS > BIOS SETTINGS (with `batocera-systems`): MISSING BIOS
  CHECK, Batocera's `GuiBios`[^b43-bios]: `batocera-systems` behind
  "PLEASE WAIT" (NO MISSING BIOS FILES when it lists nothing), then two
  tabs (Installed systems, All), a group per system (its full name, or the
  script's name in Batocera's `proper` form), a row per file (the
  invalid or missing icon, the file, the status and its MD5), REFRESH (or
  START) running the script again; Batocera's window size. CHECK BIOS
  FILES BEFORE RUNNING A GAME is the `CheckBiosesAtLaunch` setting (on).
* At launch (`checkLaunchOptions`[^b43-viewcontroller]), after the file
  type check: with the setting and the script, `batocera-systems --filter
  <system>` (on the UI thread, as Batocera); a `MISSING` file asks
  "WARNING: THE SYSTEM HAS MISSING BIOS FILE(S)...", YES launching
  anyway.
* Batocera bug fixed: the files were looked up under the name of the
  system the game was shown in, so a game launched from a collection was
  never checked; the game's own system is used.

## Shader sets, video filters, decorations

* Lists: shader sets are the folders holding a `rendering-defaults.yml`
  under the user's then Batocera's shader configurations (`configs`
  itself excluded); video filters the `.filt` files of the video filter
  folders (none on Batocera unless `emulationstation.ini` names them);
  decoration sets the folders of the user's then Batocera's decorations,
  each with its preview (a `default*` set's `systems/<system>.png`, else
  its `default.png`), for the system on screen (none without one).
* Batocera 43.1's catalog declares `shaderset` (GAME RENDERING &
  SHADERS) and `bezel` (DECORATIONS): its options then list these sets
  (AUTO, NONE, the sets in capitals; the decoration sets with their
  preview in the choice popup, Batocera's row template, tinted with the
  menu's text color as Batocera does). Elsewhere these options keep the
  catalog's choices.
* Without the catalog's options, GAME SETTINGS shows Batocera's own
  rows: SHADER SET (`global.shaderset`), VIDEO FILTER
  (`global.videofilters`) and DECORATIONS (DECORATION SET, STRETCH BEZELS,
  SHOW TATTOO OVER BEZEL, TATTOO CORNER, CUSTOM .PNG IMAGE PATH, RESIZE
  TATTOO), each when something is installed.
* Batocera bug fixed: a video filter in both folders was listed twice
  (its file name was compared with the names without extension).
* Not ported: the per-system SHADER SET, VIDEO FILTER and DECORATIONS
  rows Batocera adds for the `shaders`, `videofilters` and `decoration`
  flags of `<features>` (the port's per-system menu has none of these
  legacy rows; Batocera 43.1's catalog uses none of these flags).

## Content downloader and bezel project

* CONTENT DOWNLOADER (with `batocera-store`), Batocera's
  `GuiBatoceraStore`[^b43-store]: `batocera-store list` (pacman's
  packages as XML) behind "PLEASE WAIT", a tab per repository, the
  packages grouped (a system's packages under its full name, those of a
  system `es_systems.cfg` does not know left out, MISC), the packages of
  another architecture (`uname -m`) left out; each row its icon, the
  description, name, version, packager, repository, size and preview.
  INSTALL, UPDATE, REMOVE go to the background queue (`batocera-store
  install|remove`); SEARCH (or Y) filters on the name, REFRESH runs
  `batocera-store refresh` and `clean-all`, UPDATE INSTALLED CONTENT
  `batocera-store update`.
* THE BEZEL PROJECT (with `batocera-es-thebezelproject`), Batocera's
  `GuiBezelInstaller`[^b43-bezel]: the installed systems of
  `batocera-es-thebezelproject list`, their bezels installed, updated or
  removed through the queue; once installed a system uses them
  (`<system>.bezel=thebezelproject`) unless it chose a set or the global
  set is AUTO; once removed, a system using them goes back to AUTO.
* The queue (`content_installer`, Batocera's `ContentInstaller`[^b43-installer])
  runs the scripts on its worker: their lines move the card
  (`<text> >>> <percent>`), the exit code decides the toast (BEZELS
  INSTALLED SUCCESSFULLY, PACKAGE INSTALLED SUCCESSFULLY...).
* Batocera bugs fixed: removing a system's bezels ran on the UI thread
  without telling the listeners, so the system kept its removed bezels;
  it goes through the queue and the rule applies. The bezel list kept its
  installed states after an install (the row still offered INSTALL); the
  queue's result updates them.
* Lean differences: Batocera asks `batocera-store list` again on the UI
  thread after each item queued; the rows are rebuilt from the list in
  memory, and the list is asked again on the background worker when an
  item is done.

## Software update

* START UPDATE (Batocera's `GuiUpdate` and `ThreadedUpdater`[^b43-update]):
  the network checked (`ping`) and `batocera-config canupdate` asked
  behind the busy animation; NETWORK CONNECTION NEEDED, NO UPDATE
  AVAILABLE, or the question naming the versions (UNOFFICIAL SYSTEM
  MODIFICATIONS DETECTED when `batocera-version --extra` names some).
  YES starts `batocera-upgrade` on a thread of its own, its output in
  `logs/batocera-upgrade.log` and on a card (UPDATING BATOCERA, its step
  and bar); success leaves UPDATE IS READY / REBOOT TO APPLY until the
  restart and turns the entry into APPLY UPDATE (restarting); a failure
  is a toast. UPDATER IS ALREADY RUNNING while it runs.
* Without polling: the updater thread blocks on the script's pipe and
  wakes the UI only when a line changes the card; once the update is
  ready the thread ends and the card's handle is kept (Batocera's thread
  sleeps 12 hours to keep it).
* Batocera bug fixed: with an update whose version `canupdate` did not
  print as one line, Batocera showed nothing and its busy screen stayed,
  eating every input; the question is then "REALLY UPDATE?".

## DMD, MULTISCREENS, LED HARDWARE

* DMD: SERVER (`batocera-services` `dmd_real` / `dmd_simulator`: the old
  server disabled and stopped, the new one enabled and started, a toast
  saying so), FORMAT (`dmd.format`), ZEDMD BRIGHTNESS
  (`dmd.zedmd.brightness`, restarting the server).
* MULTISCREENS: BACKGLASS / INFORMATION SCREEN (THEME of
  `batocera-backglass list-themes`, `backglass.theme`, the backglass
  restarted) and DMD SCREEN: VIDEO OUTPUT (the outputs but the first
  screen's), VIDEO MODE (`batocera-resolution` of that output) and SCREEN
  ROTATION (`global.videooutput2|3`, `es.resolution2|3`,
  `display.rotate2|3`); a change quits with `--exit-on-reboot-required`
  (no toast, as Batocera).
* LED HARDWARE, when `/sys/class/leds` has a colour LED (`multicolor`,
  `:rgb:joystick_rings`, `rgb:l1` with a `multi_intensity` file, or
  addressable `l:b1` channels): ENABLE LED (`led.enabled`), RED, GREEN,
  BLUE (written while the sliders move, `led.colour`), and LED
  BRIGHTNESS (`led.brightness`) when the LED has a brightness. The first
  look stops the handheld daemon's colour changes (`batocera-led-handheld
  block_color_changes`, absent on the Pi). Batocera 43.1's ES does not
  call `batocera-brightness`.
* Batocera bug fixed: a colour that is not three numbers (an empty
  `multi_intensity`, a malformed `led.colour`) threw from `std::stoi` and
  ended ES; it reads as 0.

## Backup, install, eject, format

* BACKUP USER DATA (with `batocera-sync`): TARGET DEVICE (`batocera-sync
  list`: INTERNAL, `DEV <uuid> <label> - <size>`, or NO DEVICE FOUND),
  START runs `batocera-sync sync <uuid>` behind the busy animation (its
  last line as the text, `logs/batocera-sync.log`), then FINISHED or
  "AN ERROR OCCURRED: check the system/logs directory". No question, as
  in Batocera (a copy to the chosen device)[^b43-disks].
* INSTALL ON A NEW DISK (with `batocera-install`): TARGET DEVICE
  (`listDisks`), TARGET ARCHITECTURE (`listArchs`, from Batocera's server,
  the board's preselected), ARE YOU SURE? (a switch that must be on);
  INSTALL runs `batocera-install install <disk> <arch>` the same way, else
  INVALID PARAMETERS; NETWORK REQUIRED alone without architectures.
* EJECT AN EXTRA DISK (SAFELY EJECT A DISK): MERGED DRIVE
  (`batocera-storage-manager list_ejectable`), EJECT after Batocera's
  untranslated question ("YES, EJECT"), "Ejecting..." on a card, then
  "DEVICE EJECTED SAFELY..." whose OK reloads the games (unless the
  scraper or the hasher runs), or "FAILED TO EJECT DEVICE.". Lean
  difference: the eject runs on the background worker (Batocera's on the
  UI thread, freezing the screen while the disk syncs).
* FORMAT A DISK (FRONTEND DEVELOPER OPTIONS, with `batocera-format`):
  DEVICE TO FORMAT, FILE SYSTEM, FORMAT NOW after "ARE YOU SURE YOU WANT
  TO FORMAT THIS DRIVE?"; the format runs in the background with a card
  (FORMATTING DEVICE, the script's lines), exit code 69 asking for a
  reboot; A DRIVE IS ALREADY BEING FORMATTED. while one runs
  (`ThreadedFormatter`[^b43-formatter]).
* Batocera bug fixed: Batocera marked a format running after starting
  its thread, which cleared the mark when done: a format ending at once
  left the mark set, refusing every later format; the mark is set first.

## Video driver

INFORMATION ends with Batocera's VIDEO DRIVER group (`Renderer::
getDriverInformation`[^b43-renderer]): GRAPHICS API (OPENGL ES 2.0 or
OPENGL 2.1 for the GL renderer, OPENGL ES 1.0 / OPENGL 1.4 for the
legacy one, VULKAN, SOFTWARE), then what the driver gives: VENDOR,
RENDERER, VERSION and SHADERS (`GL_SHADING_LANGUAGE_VERSION`) for GL,
the device's name for Vulkan. Asked when the screen opens.

## Costs

Nothing until a tool opens: no thread, file or script before. A tool
runs its list script once when it opens (on the UI thread as Batocera,
or behind "PLEASE WAIT" where Batocera loads in the background), the
long scripts on a worker blocked on their pipe; LED HARDWARE lists
`/sys/class/leds` once per run (the type is kept); GAME SETTINGS lists
the shader (recursively), filter and decoration folders when it opens
(about ten folders on the Pi); the update's ready card costs nothing
until the restart.

# Every theme parsed by Batocera's rules

On a Batocera installation the `auto` theme dialect is `batocera`
(`DialectSetting::on_installation`, applied by
`ThemeEnvironment::from_settings`): every theme is parsed by Batocera's
rules, as Batocera's ES does, RetroPie themes included. The visible
effect on the owner's cabinet: the `menu` view of a "dual" theme such as
Neon-Magenta or Slick-MOD (`formatVersion` 4, a `menu` view in its
`settings.xml`, which ES ignores) styles the menus as in Batocera (dark
frame, the theme's fonts and selector colors) instead of ES's white
frame. Batocera's own `ThemeMenu` defaults are ES's (white frame,
`:/frame.png`): the dark look comes from the themes. `ThemeDialect`
`retropie` still forces ES's parse. Elsewhere `auto` keeps ES's parse for
every theme ES loads. The system and game list views of the owner's five
themes (Alekfull-ARTFLIX, es-theme-carbon, NeoGeo, Neon-Magenta,
Slick-MOD) were compared with the cabinet's Batocera screenshots in both
dialects (a fake Batocera root under bubblewrap, the cabinet's gamelists
and settings): identical but for the menus.

# Other Batocera behaviors with every theme

* System order with `SortSystems` empty (the owner's setting): Batocera's
  (the game systems as loaded, the custom collections by name, the
  automatic collections, then the bundle); ES's `SortAllSystems`, which
  Batocera does not have, is ignored there
  ([collections notes](/porting/app-collections.md)).
* `md_genre`: the genres in the UI language (Batocera's `getGenre()`,
  [game list notes](/porting/batocera-gamelist.md)).

# Verification

Unit tests: `installation` (marker, compositor variables, launch command
and exit status, the files in the configuration folder), `paths`
(Batocera's paths, overrides, cache per installation), `theme_data`
(theme folders), `settings` (Batocera's form), `system_conf`
(`batocera.conf` lines and saving, the store on a Batocera installation),
`es_main` (startup language), `platform` (quit flags), `input_config`,
`gui_input_config` and `switch_component` (buttons), `menu_theme`,
`gui_text_edit_popup`, `environment` and `font` (behaviors, font
scale, default font, the dialect on the installation),
`collection_system_manager` (system order), `text_list_component`, `batocera_details` and
`video_game_list_view` (text list layout and video snapshot with a
RetroPie theme), `api_system` (scripts, quoting, parsing, with the
commands' fake), `gui_menu::batocera` (main menu, submenus, scripts run
on save, quit rows, plane mode, controllers; the system tools in
`tools_tests`: BIOS group and screen, rendering rows and catalog lists,
decorations, downloads, update flow, DMD, multi-screen, LED rows,
backup, install, eject, format), `content_installer` (script jobs and
progress lines), `software` (driver information) and `system_view`
(help prompts).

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
