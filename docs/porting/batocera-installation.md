---
type: Porting Notes
title: "Running in place of Batocera's ES on a Batocera installation"
description: "How MiSTerStation detects a Batocera installation and then takes Batocera's conventions in place of ES's (confirm and cancel buttons, file layout, batocera.conf, es_settings.cfg form, language, game launch environment and logs, quit flags, menu behaviors, font scale, default font, text list layout and video snapshot with every theme, Batocera 43.1's main menu, submenus, system scripts, netplay, pad-to-keyboard profiles (evmapy key files), Bluetooth pairing, Wi-Fi network picker, hotkeys, keyboard-to-pads and system view help bar, and its system tools: BIOS check, shader, filter and decoration sets, content downloader, bezel project, software update, DMD, multi-screen and LED settings, backup, install, eject and format, video driver information, and the GAME DRIVE DETECTED / NEW DRIVE DETECTED prompts of batocera-storage-manager's storage events), with nothing changed elsewhere and one stat at startup as the cost."
tags: [batocera, installation, paths, input, buttons, system-conf, locale, launch, sway, wayland, menus, scripts, help-prompts, bios, decorations, store, update, disks, leds, netplay, padtokey, evmapy, bluetooth, wifi, hotkeys, storage, game-drives]
status: draft
generated: { by: claude-code/claude-opus-5-6, at: 2026-12-23T05:45:55Z }
sources:
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: settings-startup, resource: /porting/batocera-settings-startup.md, title: "Batocera settings and startup" }
  - { id: theme-rendering, resource: /porting/batocera-theme-rendering.md, title: "Batocera theme dialect: rendering in the core components" }
  - { id: b-paths, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/Paths.cpp, title: "Batocera Paths.cpp" }
  - { id: b-inputconfig, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/InputConfig.cpp, title: "Batocera InputConfig.cpp (BUTTON_OK, AssignActionButtons)" }
  - { id: b-guiinputconfig, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/guis/GuiInputConfig.cpp, title: "Batocera GuiInputConfig.cpp" }
  - { id: b-master-controllers, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/master/es-app/src/guis/GuiControllersSettings.cpp, title: "Batocera GuiControllersSettings.cpp (master, 2026-12-22)" }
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
  - { id: b43-guinetplay, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiNetPlay.cpp, title: "Batocera 43.1 GuiNetPlay.cpp (the netplay lobby)" }
  - { id: b43-guinetplaysettings, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiNetPlaySettings.cpp, title: "Batocera 43.1 GuiNetPlaySettings.cpp" }
  - { id: b43-filedata, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/FileData.cpp, title: "Batocera 43.1 FileData.cpp (isNetplaySupported, getlaunchCommand)" }
  - { id: b43-viewcontroller, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/views/ViewController.cpp, title: "Batocera 43.1 ViewController.cpp (launch)" }
  - { id: b43-gameoptions, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiGameOptions.cpp, title: "Batocera 43.1 GuiGameOptions.cpp (START A NETPLAY GAME, padtokey entries)" }
  - { id: b43-relays, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/resources/community_relay_servers.xml, title: "Batocera 43.1 community_relay_servers.xml" }
  - { id: b43-keyboardmapping, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/KeyboardMapping.cpp, title: "Batocera 43.1 KeyboardMapping.cpp (KeyMappingFile)" }
  - { id: b43-keymappingeditor, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiKeyMappingEditor.cpp, title: "Batocera 43.1 GuiKeyMappingEditor.cpp" }
  - { id: b43-keyboardlayout, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiKeyboardLayout.cpp, title: "Batocera 43.1 GuiKeyboardLayout.cpp (key picker)" }
  - { id: b43-filedata-keys, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/FileData.cpp, title: "Batocera 43.1 FileData.cpp (getKeyboardMappingFilePath, hasKeyboardMapping, p2k files)" }
  - { id: b43-guiwifi, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiWifi.cpp, title: "Batocera 43.1 GuiWifi.cpp" }
  - { id: bato-menu-703, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp, title: "Batocera GuiMenu.cpp at 703116c6 (openWifiNetworks, useWifiNetwork)" }
  - { id: bato-wifi-script, resource: https://github.com/batocera-linux/batocera.linux/blob/master/package/batocera/core/batocera-scripts/scripts/batocera-wifi, title: "batocera-wifi" }
  - { id: b43-threadedbt, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/ThreadedBluetooth.cpp, title: "Batocera 43.1 ThreadedBluetooth.cpp" }
  - { id: b43-btpair, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiBluetoothPair.cpp, title: "Batocera 43.1 GuiBluetoothPair.cpp" }
  - { id: b43-btdevices, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiBluetoothDevices.cpp, title: "Batocera 43.1 GuiBluetoothDevices.cpp and GuiBluetoothDeviceOptions.cpp" }
  - { id: b43-k2p, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiKeyboardtopads.cpp, title: "Batocera 43.1 GuiKeyboardtopads.cpp" }
  - { id: b43-bios, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiBios.cpp, title: "Batocera 43.1 GuiBios.cpp" }
  - { id: b43-viewcontroller, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/views/ViewController.cpp, title: "Batocera 43.1 ViewController.cpp (checkLaunchOptions)" }
  - { id: b43-store, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiBatoceraStore.cpp, title: "Batocera 43.1 GuiBatoceraStore.cpp" }
  - { id: b43-bezel, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiBezelInstaller.cpp, title: "Batocera 43.1 GuiBezelInstaller.cpp" }
  - { id: b43-update, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiUpdate.cpp, title: "Batocera 43.1 GuiUpdate.cpp (GuiUpdate, ThreadedUpdater)" }
  - { id: b43-installer, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/ContentInstaller.cpp, title: "Batocera 43.1 ContentInstaller.cpp" }
  - { id: b43-disks, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiInstallStart.cpp, title: "Batocera 43.1 GuiBackupStart.cpp, GuiBackup.cpp, GuiInstallStart.cpp, GuiInstall.cpp" }
  - { id: b43-formatter, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/ThreadedBluetooth.cpp, title: "Batocera 43.1 ThreadedBluetooth.cpp (ThreadedFormatter)" }
  - { id: b43-renderer, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/renderers/Renderer_GLES20.cpp, title: "Batocera 43.1 Renderer_GLES20.cpp (getDriverInformation)" }
  - { id: b43-scraperstart, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiScraperStart.cpp, title: "Batocera 43.1 GuiScraperStart.cpp" }
  - { id: b43-gamelistoptions, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiGamelistOptions.cpp, title: "Batocera 43.1 GuiGamelistOptions.cpp" }
  - { id: app-collections, resource: /porting/app-collections.md, title: "Collections porting notes (collection settings menu)" }
  - { id: b43-window, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/Window.cpp, title: "Batocera 43.1 Window.cpp (processStorageRequest)" }
  - { id: b43-http, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/services/HttpServerThread.cpp, title: "Batocera 43.1 HttpServerThread.cpp (POST /storage/event)" }
  - { id: b-storage-manager, resource: https://github.com/batocera-linux/batocera.linux, title: "batocera.linux batocera-storage-manager (read on a Batocera 43.1 installation, /usr/bin/batocera-storage-manager)" }
  - { id: upstream, resource: /research/batocera/upstream-2026-12.md, title: "Batocera upstream review, December 2026" }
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
  `/usr/share/emulationstation/resources`, then the working folder's;
  for the images (`.svg`, `.png`, `.jpg`) Batocera's folder comes before
  the binary's, as in Batocera, so the menus look as in Batocera (its
  `on.svg` / `off.svg` switches, `arrow.svg` and `option_arrow.svg`, star,
  help, battery and checkbox icons, `button.png`)[^b-paths]. Deviation:
  Batocera looks in its program folder first for every resource;
  MiSTerStation's other resources (fonts, translations, shaders, data
  files) and its identity images (`splash.svg`, `window_icon_256.png`)
  must win over Batocera ES's, so the binary's come first for them.
* `emulationstation.ini` (in the configuration folder) still overrides
  the paths; the detection pass is skipped (Batocera overwrites what it
  finds).
* `paths::user_es()` is computed from the home folder (no
  `emulationstation.ini` read): the configuration files are found before
  the other paths are needed.

# `es_settings.cfg` and `batocera.conf`

* `es_settings.cfg` is read in both forms (ES's top-level entries,
  Batocera's `<config>` element)[^settings-startup] and written on a Batocera installation in
  Batocera's form[^b-settings]: a `<config>` root, the entries of each
  type sorted by name, only the values that differ from Batocera's
  default (a key without default only when it is not `false` / `0` /
  empty), Batocera's "don't save" list (with ES's, applied to the strings
  too), maps at their default left out. Batocera's tools and its own ES
  keep reading it, and a file Batocera wrote is written back byte for
  byte while nothing changes. Elsewhere ES's form, unchanged.
  * The defaults compared with are the added keys' (`ADDED_DEFAULTS`),
    Batocera 43.1's for the keys only Batocera has (`AllImagesAsync`,
    `INPUT P1`..`P5`, `SystemVolume`), then ES's
    (Batocera's on a Batocera installation for the keys of
    `BATOCERA_DEFAULTED_KEYS`).
  * `HideWindow` and `MaxVRAM`, whose default here is not Batocera
    43.1's, are written back while they hold a value read from the file,
    even when it is our default (`PowerSaverMode` was one too until its
    default became Batocera's `default`, 2026-11-11).
  * Nothing is written when the content would not change (Batocera's
    `mWasChanged`): UPDATE GAMELISTS no longer rewrites `es_settings.cfg`
    and `batocera.conf` unchanged ([core utilities](core-utils.md),
    "Settings").
  * Keys ES renames are written under Batocera's names, the only ones
    Batocera reads: `ScreenSaverSwapImageTimeout`,
    `SlideshowScreenSaverCustomImageSource`, `SlideshowScreenSaverImageDir`,
    `SaveGamelistsOnExit` (`false` for `SaveGamelistsMode` `never`; a
    mode Batocera does not have stays under ES's key), and `VSync` for
    `SavedVSync` (Batocera's `VSync` is read into `SavedVSync`).
  * A port bug fixed (found on the cabinet): the defaults compared with
    were ES's only, so a `false` or `""` value of an added key
    (`CheckBiosesAtLaunch`, `HiddenSystemsShowGames`, `VideoLowersMusic`,
    `audio.display_titles`, `SortSystems`...) was dropped as a key
    without default at its zero value, and the owner's choice flipped
    back to Batocera's default at the next start; the renamed keys and
    `VSync` were lost the same way.
  * Security fix (not in ES or Batocera): while one of the secrets it can
    hold is set (`ScreenScraperPass`, `HfsDBPass`, `IGDBSecret`,
    `WebApiToken`), the file is written with mode 0600, its temporary
    file created so (`file_system_util::write_file_atomic_private`);
    without a secret the file keeps its mode. ES and Batocera write it
    with the umask (0644: other local users of a desktop could read the
    passwords). `batocera.conf` (the RetroAchievements password, the
    Wi-Fi key) keeps Batocera's permissions.
* `core::system_conf` (Batocera's `SystemConf`) is backed by
  `batocera.conf`[^b-systemconf]: `key=value` lines read once at the first
  lookup (`#` / `;` lines, lines without `=`, empty keys or values
  skipped), Batocera's defaults (`system.hostname`, `kodi.enabled`,
  `audio.bgmusic`, `wifi.enabled`, `global.retroachievements*`...), values
  stored as given (`""` and `auto` remove the line when saved, except
  `audio.device`). `system_conf::save` writes the changed keys back in
  place: a key's line, or its commented-out line, takes the new value; an
  emptied key's lines are removed; a new key is appended; the file is not
  created when missing. The other lines are written back byte for byte,
  as Batocera's `std::getline` does (a port bug fixed: the file went
  through a lossy UTF-8 conversion, so a Latin-1 SSID or comment anywhere
  became U+FFFD at every save, and CRLF endings became LF). It runs with
  `settings::save_file`. Batocera's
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
* The other commands keep Batocera's outputs: `ApiSystem::executeScript(command)`
  (`api_system::execute_script`: the internet check's `ping`, `batocera-store
  refresh`...) runs through `system()`, so their output and errors go to the
  program's own; the `popen` ones (`executeEnumerationScript`,
  `executeScript(command, func)`: `batocera-store list`...) read the output
  and leave the errors to the program's error output. Checked on the
  cabinet: Batocera's own ES prints the same `expr` / `sed` errors (of a
  Batocera script both programs run) on its error output as MiSTerStation
  does.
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
in Batocera ([rendering notes](batocera-theme-rendering.md),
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
  ([resources notes](core-resources.md), "Batocera's default
  font"). Hebrew text falls back to Batocera's Rubik, bundled byte for
  byte, instead of ES's OpenSans Hebrew. ES's fonts elsewhere.
* Game list text lists: Batocera's layout (rows from the top, the
  cursor's row centered with partial rows at the edges, clipped at the
  box, `lines`), decided when the theme is applied
  ([rendering notes](batocera-theme-rendering.md), "Text lists").
* `md_video`'s snapshot in the video, grid and game carousel views: the
  game's image (`batocera_details::view_video_snapshot`), not ES's
  thumbnail ([game list notes](batocera-gamelist.md)).
* Start view: Batocera's `goToStart(true)` at start-up and after
  `ReloadAndGoToStart` (`ViewController::go_to_start_at_startup`): its
  `goToSystemView` realigns the camera on the system shown, so the first
  view appears at once, without the theme's transition[^b43-viewcontroller].
  ES's `goToStart()` plays it (with `fade` and a start system other than
  the first, a black frame before the first view); kept elsewhere.
* Descriptions under the menu rows: Batocera's
  `addWithDescription(label, description, comp)` (switches, option lists
  and the rows built that way) wraps the description to as many lines as
  it needs (`multiLine`); only the rows with an action keep one line that
  scrolls when selected.

# Main menu, submenus and help bar

On a Batocera installation the main menu is Batocera 43.1's
(`GuiMenu`, `BATOCERA` build)[^b43-guimenu], from
`gui_menu::batocera`; elsewhere ES's menu with Batocera's additions and
the MiSTer menus, unchanged.

| Entry (full UI) | What it holds |
|---|---|
| RETROACHIEVEMENTS | as elsewhere (shown with an account and the menu item on) |
| GAME SETTINGS | TOOLS (UPDATE GAMELISTS, RETROACHIEVEMENTS when not a main entry), ACCOUNTS (RETROACHIEVEMENT SETTINGS, NETPLAY SETTINGS with a system supporting netplay and `7zr`), BIOS SETTINGS with `batocera-systems` (MISSING BIOS CHECK, CHECK BIOS FILES BEFORE RUNNING A GAME), SAVESTATES (`global.autosave`, `global.incrementalsavestates`, `global.savestates`), DEFAULT GLOBAL SETTINGS (aspect ratio, video mode from `batocera-resolution listModes`, smoothing, rewind, integer scaling, SHADER SET, VIDEO FILTER, DECORATIONS, LATENCY REDUCTION, AI GAME TRANSLATION, each hidden when `es_features.cfg` declares the global option, then the catalog's global options and AUTOCONFIGURE CONTROLLERS), SYSTEM SETTINGS (PER SYSTEM ADVANCED CONFIGURATION) |
| CONTROLLER & BLUETOOTH SETTINGS | the controller menu with Batocera's title and mapping text (south confirms), BLUETOOTH (ENABLE BLUETOOTH: `controllers.bluetooth.enabled`, `batocera-bluetooth enable/disable` at once, the menu reopened; with Bluetooth on: PAIR BLUETOOTH PADS AUTOMATICALLY, PAIR A BLUETOOTH DEVICE MANUALLY, BLUETOOTH DEVICE LIST), BEHAVIOR (JOYSTICKS HOTKEYS, RESTRICT JOYSTICKS HOTKEYS TO EXIT: `global.exithotkeyonly`, GLOBAL HOTKEYS, KEYBOARDTOPADS, TRACKBALLS AND SPINNERS); see "Bluetooth, Wi-Fi networks, hotkeys and keyboard-to-pads" |
| USER INTERFACE SETTINGS | APPEARANCE (THEME SET sorted without case, THEME CONFIGURATION or GAMELIST VIEW STYLE), DISPLAY OPTIONS (screensaver, list and launch transitions, media while scrolling, clock, help, battery), GAMELIST OPTIONS, ICONS; the views reloaded and the main menu rebuilt as Batocera does |
| GAME COLLECTION SETTINGS | Batocera 43.1's: COLLECTIONS TO DISPLAY, CREATE CUSTOM COLLECTION, OPTIONS (with START ON SYSTEM and START ON GAMELIST), see the [collections notes](app-collections.md), "Batocera 43.1's menu"[^app-collections] |
| SOUND SETTINGS | VOLUME (system volume, music volume, volume overlay), MUSIC, SOUNDS (navigation sounds, video preview audio) |
| NETWORK SETTINGS (with `batocera-wifi`) | IP ADDRESS (Batocera's `queryIPAddress`), INTERNET STATUS (`ping` of 8.8.8.8, 1.1.1.1, 9.9.9.9; not in Batocera, air-gap rule: the three at once, on a thread of their own, the row showing `...` until they answer; Batocera pings them in turn while it builds the menu, which blocked the UI up to 6 s with a link but no uplink, and cost six process starts even when they failed at once; now the menu opens at once and the status comes within 2 s), SHOW NETWORK INDICATOR, HOSTNAME (`system.hostname`), ENABLE WIFI (applied at once, the menu reopened), WIFI SSID (picked from the networks found, or typed), WIFI KEY (or [WI-FI NETWORKS](#bluetooth-wi-fi-networks-hotkeys-and-keyboard-to-pads)), WIFI COUNTRY (ISO 3166 list); saving runs `batocera-wifi enable <ssid> <key> <country>` or `disable` when they changed |
| SCRAPER | the SCRAPER menu (Batocera's scraper screen holds these options in tabs) |
| UPDATES & DOWNLOADS | DOWNLOADS (CONTENT DOWNLOADER with `batocera-store`, THEMES, THE BEZEL PROJECT with `batocera-es-thebezelproject`, each after the network check), SOFTWARE UPDATES with `batocera-upgrade` (CHECK FOR UPDATES `updates.enabled`, `1` when `batocera.conf` has no line, the automatic check of the [updater notes](mister-system-update.md) running `batocera-config canupdate` 30 s after the start then every 24 h, UPDATE TYPE `updates.type` stable / butterfly, saved at once, START UPDATE or APPLY UPDATE) |
| SYSTEM SETTINGS | SYSTEM (INFORMATION, LANGUAGE (REGION), KEYBOARD LAYOUT and VARIANT with `batocera-keyboard`, TIME ZONE with `batocera-timezone`, 12-hour clock, POWER SAVING MODE, SCREEN READER, USER INTERFACE MODE), HARDWARE (BRIGHTNESS of `/sys/class/backlight` and SHOW OVERLAY WHEN BRIGHTNESS CHANGES, BATTERY CHARGING with `batocera-battery-charge`, VIDEO OUTPUT `batocera-config lsoutputs`, VIDEO MODE `es.resolution`, AUDIO OUTPUT and PROFILE with `batocera-audio`, SCREEN ROTATION `display.rotate`, SPLASH SETTING, OVERCLOCK with `batocera-overclock`, DMD, MULTISCREENS), LED HARDWARE (with a colour LED), STORAGE (STORAGE DEVICE with `batocera-config storage`, BACKUP USER DATA with `batocera-sync`, INSTALL ON A NEW DISK with `batocera-install`, EJECT AN EXTRA DISK, EXTRA DRIVE FILESYSTEM TYPE), ADVANCED (SERVICES with `batocera-services`, SECURITY with `batocera-config getRootPassword`, FRONTEND DEVELOPER OPTIONS) |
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
* Rows shared with ES's menus (`gui_menu`'s `add_loading_rows`,
  `add_enable_filters_row`, `confirm_restricted_ui_mode`), so that the two
  copies cannot drift. Port bugs fixed by the sharing: FRONTEND DEVELOPER
  OPTIONS hides OPTIMIZE IMAGES VRAM USE under a GPU renderer, as OTHER
  SETTINGS does (only the software renderer reduces images; the row did
  nothing there), and ENABLE GAME FILTERING reloads the views when it
  changes, as ES's ENABLE FILTERS does (the lists kept or lacked the UI
  mode's filters until the next start, Batocera's behavior). USER
  INTERFACE MODE keeps Batocera's text, its "Basic"/"Full" without
  question and its log line.
* The `batocera.conf` choices saved only when changed (VIDEO OUTPUT,
  VIDEO MODE and SCREEN ROTATION of every screen, EXTRA DRIVE FILESYSTEM
  TYPE) share `save_conf_on_change`, and the rotation rows
  `add_rotation_row`: the choice shown when the menu opened is the
  reference. Port bug fixed: SYSTEM SETTINGS compared the first screen's
  rotation with the stored value, so a `display.rotate` that is not a
  choice (shown as AUTO) was saved as `auto`, with REBOOT REQUIRED, at
  every close (MULTISCREENS already compared with the choice shown).
* Game list options (SELECT in a game list)[^b43-gamelistoptions]:
  Batocera 43.1's VIEW OPTIONS screen with a BACK button: NAVIGATION
  (RESET FILTERS when filtered, FILTER GAMES BY TEXT, OTHER FILTERS,
  SELECT RANDOM GAME, JUMP TO GAME BEGINNING WITH THE LETTER, SORT GAMES
  BY, the last one from a placeholder too), DYNAMIC COLLECTION / CUSTOM
  COLLECTION (EDIT DYNAMIC COLLECTION FILTERS, DELETE COLLECTION) or
  COLLECTION (CREATE NEW DYNAMIC COLLECTION) in every UI mode, VIEW
  OPTIONS (GAMELIST VIEW STYLE, VIEW CUSTOMIZATION), OPTIONS (VIEW PAD TO
  KEYBOARD INFORMATION, ADVANCED SYSTEM OPTIONS), at most 85 % of the
  screen high. ES's LAUNCH SYSTEM SCREENSAVER, collection edit mode,
  random collection and metadata editor entries are not offered there
  (Batocera has the metadata editor in the game menu). The sort is saved
  from a placeholder only in the collections bundle, as Batocera. FILTER
  GAMES BY TEXT (FILTRER LES JEUX PAR NOM, 43.1's French) ends with the
  menu theme's `searchIcon`, else Batocera's magnifier `:/search.svg`,
  found among Batocera's own resources on the installation (Batocera's
  images are looked up first there); it is not bundled (an Adobe
  Illustrator export of unknown origin and licence), so without it the
  menu's arrow is shown.
* SCRAPER (main menu)[^b43-scraperstart]: Batocera 43.1's tabbed screen
  (`gui_scraper_start::open_batocera`): SCRAPE (SOURCE: SCRAPE FROM,
  saved as soon as it changes; FILTERS: GAMES TO SCRAPE FOR, IGNORE
  RECENTLY SCRAPED GAMES, SYSTEMS INCLUDED; the SCRAPE NOW button), OPTIONS
  (SETTINGS: IMAGE / BOX / LOGO SOURCE, PREFERED REGION, OVERWRITE NAMES /
  DESCRIPTIONS / MEDIAS; SCRAPE FOR: the media the configured scraper
  offers, COMMUNITY RATING among them; MANUAL SCRAPE: INCLUDED SCRAPERS)
  and ACCOUNTS (SCREENSCRAPER, IGDB, and HfsDB, MiSTerStation's
  addition). Each tab is rebuilt when shown, after saving the one left;
  LEFT / RIGHT switch tabs (Batocera's `MenuComponent`: the option lists
  change through their popup); the help bar shows only BACK and CLOSE.
  The filters are remembered (`ScraperMediaFilter`,
  `RecentlyScrappedFilter`, as 703116c6a; 43.1 always starts on "missing
  any media" and "last 15 days"). Elsewhere the SCRAPER menu stays ES's
  with Batocera's rows after ES's and SCRAPE NOW ([scrapers
  notes](app-scrapers.md)).
* Help bar of the system view[^b43-systemview]: CHOOSE, SELECT, RANDOM
  (X), SEARCH (Y, with the all-games collection), or with netplay on
  NETPLAY (X) and SEARCH/RANDOM (Y), Batocera's literal `b`
  NAVIGATION BAR (dropped as a duplicate of SELECT, as in Batocera) and
  FILES (F1, full UI; the image is Batocera's `:/help/F1.svg`); no QUICK
  ACCESS prompt. F1 on a keyboard runs `filemanagerlauncher` with the
  screen, sound and input released, as a game runs. The main menu's
  prompts were already Batocera's.
* Not ported: Kodi (not in Batocera 43.1's build). The system tools,
  netplay, pad to keyboard, Bluetooth, the Wi-Fi network picker, the
  hotkeys and keyboard-to-pads are in the next sections.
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
  its `default.png`), for the system on screen (none without one): the
  carousel's system on the system view, the game list's elsewhere
  (`getSelectedSystem`, upstream d82d8b98[^upstream]; the state's system
  was the one last entered).
* Batocera 43.1's catalog declares `shaderset` (GAME RENDERING &
  SHADERS) and `bezel` (DECORATIONS): its options then list these sets
  (AUTO, NONE, the sets in capitals; the decoration sets with their
  preview in the choice popup, Batocera's row template, tinted with the
  menu's text color as Batocera does; the spacer before the name is as
  tall as a preview only on a row that has one, upstream d82d8b98). Elsewhere these options keep the
  catalog's choices.
* Without the catalog's options, GAME SETTINGS shows Batocera's own
  rows: SHADER SET (`global.shaderset`), VIDEO FILTER
  (`global.videofilters`) and DECORATIONS (DECORATION SET, STRETCH BEZELS,
  SHOW TATTOO OVER BEZEL, TATTOO CORNER, CUSTOM .PNG IMAGE PATH, RESIZE
  TATTOO), each when something is installed.
* Batocera bug fixed: a video filter in both folders was listed twice
  (its file name was compared with the names without extension).
* The per-system SHADER SET (`<system>.shaderset`), VIDEO FILTER
  (`<system>.videofilter`) and DECORATIONS rows Batocera adds for the
  `shaders`, `videofilters` and `decoration` flags of `<features>` are
  there with the other legacy rows ([option menus](batocera-emulator-menus.md));
  Batocera 43.1's catalog sets none of these flags (shared features
  stand for them).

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
* LED HARDWARE, when `/sys/class/leds` has an LED Batocera knows
  (`multicolor`, `:rgb:joystick_rings`, `rgb:l1` with a
  `multi_intensity` file, addressable `l:b1` channels, the handhelds
  driven by `batocera-led-handheld`, the single-colour `left_joystick`),
  as upstream 898d007d[^b-master-controllers]: ENABLE LED
  (`led.enabled`, applied at once); LED MODE (`led.mode`: STATIC,
  RAINBOW, CHROMA, PULSE, BATTERY); COLOR PRESET, RED, GREEN, BLUE
  (written while the sliders move, `led.colour`; a colour chosen brings
  the static mode back); LED BRIGHTNESS (`led.brightness`) when the LED
  has one. In battery mode, a bar of the levels
  (`batocera-led-handheld battery_profile`) and their editor replace the
  colour: 1 to 8 levels with their colour and effect, and what is shown
  with the charger plugged in (`led.battery.levels`, `.charging`,
  `.full`). A single-colour LED has only ENABLE LED. The first look
  stops the handheld daemon's colour changes (`batocera-led-handheld
  block_color_changes`, absent on the Pi), but in battery mode. Never
  shown on a MiSTer: the menu is a Batocera installation's. Deviation:
  upstream has these rows in CONTROLLER SETTINGS, they stay in SYSTEM
  SETTINGS here, as in 43.1. Batocera 43.1's ES does not call
  `batocera-brightness`. Tested with fake devices and scripts only.
* Batocera bug fixed: the colour of an LED whose channels are not in the
  order red, green, blue was read in the wrong order.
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
* BATTERY CHARGING (SYSTEM SETTINGS > HARDWARE, after BRIGHTNESS;
  upstream c3743ce9[^upstream]): AUTO, then FAST, STANDARD and LONG LIFE
  as `batocera-battery-charge list` offers them (other names left out),
  with its description; saved in `system.battery.chargemode` (AUTO:
  empty) and applied by `batocera-battery-charge set <mode>` when
  changed. No row when the script lists nothing (no script, or no
  battery with charge modes): one script run each time the menu opens.
* GRAPHICS CARD (FRONTEND DEVELOPER OPTIONS, after OVERSCAN; upstream
  93fd6a49): with more than one card in `batocera-resolution listGpus`
  (`<id> <name>` lines), AUTO then the cards by name; saved in
  `display.gpu` (AUTO: empty) when changed, a restart required. One
  script run each time the menu opens.
* FORMAT A DISK (FRONTEND DEVELOPER OPTIONS, with `batocera-format`):
  DEVICE TO FORMAT, FILE SYSTEM, FORMAT NOW after "ARE YOU SURE YOU WANT
  TO FORMAT THIS DRIVE?"; the format runs in the background with a card
  (FORMATTING DEVICE, the script's lines), exit code 69 asking for a
  reboot; A DRIVE IS ALREADY BEING FORMATTED. while one runs
  (`ThreadedFormatter`[^b43-formatter]).
* Batocera bug fixed: Batocera marked a format running after starting
  its thread, which cleared the mark when done: a format ending at once
  left the mark set, refusing every later format; the mark is set first.

## Storage requests (GAME DRIVE DETECTED, NEW DRIVE DETECTED)

Batocera 43.1's udev rules run `batocera-storage-manager detect <dev>`
for each drive plugged in; the script mounts it and, for a drive with a
`roms` folder not yet in `mergerfs.roms` (`batocera-boot.conf`) or a
blank disk over 4 GB, waits until `GET /isIdle` answers true, then posts
a line to the web API's `POST /storage/event`[^b-storage-manager]
(`send_notification`, in the background with `curl`). Batocera's ES
queues the line on its UI thread (`Window::processStorageRequest`[^b43-window]
from the route[^b43-http]). MiSTerStation serves the route on a Batocera
installation (`services::http_api`, same access rules as every route:
local clients without a token) and shows the same boxes through the
queue it shares with MiSTer's game drives
(`guis::storage_requests`, see the [game drives notes](mister-game-drives.md)):

| Event line (split on `:`, empty fields kept) | Box | Buttons |
|---|---|---|
| `REQUEST_MERGE:<partition>:<model>:<size>:<mount point>[:<id>]` (5 fields at least) | GAME DRIVE DETECTED, DEVICE, MODEL, SIZE, MOUNT, "Merge games from this drive partition now?", "(This will also apply on future boots)" | with an id: NO, IGNORE THIS TIME / NO, IGNORE FOREVER / YES, MERGE DRIVE; without: YES / NO |
| `REQUEST_FORMAT:<disk>[:<model>[:<size>[:<id>]]]` (2 fields at least) | NEW DRIVE DETECTED, DEVICE, MODEL and SIZE (N/A when empty), "Format and prepare this drive for game storage?", "(ALL EXISTING DATA WILL BE ERASED)" | with an id: NO, IGNORE THIS TIME / NO, IGNORE FOREVER / YES, FORMAT & MERGE (then ARE YOU SURE? NO / YES); without: NO, IGNORE / YES, FORMAT & MERGE |

The answers run the script as Batocera's `ApiSystem`[^b43-apisystem]
(`system()`, on a worker thread, then the next request on the UI
thread):

| Button | Notification | Command | Then |
|---|---|---|---|
| YES, MERGE DRIVE (YES) | "Merge requested... Please wait." | `batocera-storage-manager merge '<mount point>'` | the next request; MERGE FAILED / "Please check the logs." (OK) when it fails |
| NO, IGNORE FOREVER | "Adding drive to ignore list..." | `batocera-storage-manager ignore '<id>'` | the next request (the result is not checked, as Batocera) |
| YES, FORMAT & MERGE, YES | "Starting format process..." | `batocera-storage-manager format '<disk>' '<fs>'`, `<fs>` from `system.external_disk_format` (EXTRA DRIVE FILESYSTEM TYPE), `btrfs` when unset | the next request; FORMAT FAILED / "Please check the logs." (OK) when it fails |
| NO, IGNORE THIS TIME, NO, NO, IGNORE, ARE YOU SURE? NO | | | the next request |

* One box at a time: a line arriving while a box or its command is in
  progress waits for it. When the queue is empty after a merge or a
  format (failed or not, as Batocera's `needReload`), the game lists are
  reloaded (`reloadAllGames`, `view_controller::reload_all_games`) and
  "Reloaded the games list..." is shown.
* The script's own messages ("Merging Drive...", "Storage Expanded
  Successfully", "Formatting sdb...", "Drive Ignored"...) arrive through
  `POST /notify`, as with Batocera's ES.
* The log line is Batocera's: `Storage Request Received via API: <line>`;
  then `Running <command>` (and `Error executing <command>`).
* Batocera quirk kept: the line is split on every `:`, so an id holding
  a `:` (some `ID_SERIAL`s) is cut there; the script's ignore list
  matches the id without its last `:` part, which keeps ignoring such a
  drive working.
* Batocera bug fixed: B on the three-button boxes and on NEW DRIVE
  DETECTED pressed the last button (YES, MERGE DRIVE or YES, FORMAT &
  MERGE); it answers NO, IGNORE THIS TIME (NO, IGNORE), as on MiSTer.
* Batocera bug fixed: the mount point, disk and id came from the request
  and were put between double quotes in the shell command; they are
  quoted for the shell (`api_system::shell_quote`).
* Batocera bug fixed (Q-6, 2026-11-16): a full reload of the game lists
  while a box is shown (`reloadAllGames` deletes every window,
  `ViewController.cpp:1363-1376` of Batocera 43, from the web API's
  `/reloadgames` or a menu) removed the box without a button, so
  `isProcessing` stayed set and every later request waited for the rest
  of the session. A box closed without an answer goes on with the queue
  (a close hook, checked after the event: a button closes its box before
  calling its function); on MiSTer too
  (`a_box_removed_without_an_answer_goes_on_with_the_queue`).
* Differences: a trailing line break of the body is ignored (as
  `/launch`'s); an empty body answers Batocera's `400` "400 bad request -
  body is missing" in plain text, an accepted line `200` "OK". Outside a
  Batocera installation the route stays `404` (MiSTer watches its drives
  itself).
* The web API is on by default on a Batocera installation, bound to
  127.0.0.1 ([web API notes](batocera-web-api.md)). Turned off by the
  user (ENABLE WEB API), `batocera-storage-manager` gets no answer from
  `/isIdle`, gives up after 300 s ("TIMEOUT: Gave up waiting for ES to
  accept" in `/var/log/batocera-storage.log`) and nothing is shown;
  merged drives still mount and merge at boot (the script's job).
* The game list reload after the queue runs
  `batocera-preupdate-gamelists-hook` (when installed) once the views
  are gone, before the systems are read again, as Batocera's
  `reloadAllGames(window, true, true)`; so do UPDATE GAMELISTS, the web
  API's `/reloadgames` and the reload after EJECT
  (`view_controller::reload_all_games_with_triggers`). The script runs
  the `preupdate-gamelists-*` hooks of `/usr/share/emulationstation/hooks`,
  waited for on the UI thread as Batocera does. `/reloadgames` and the
  eject reload keep the gamelist settings (Batocera's
  `updateGameLists` false); only UPDATE GAMELISTS' YES checks the
  gamelists against the files.
* Batocera's web API reports no storage-request state (`isProcessing`
  is private to `processStorageRequest`, `/isIdle` does not look at it):
  none is added (`storage_requests::is_processing` is for the tests).
* Cost: nothing exists until the first line arrives (no state, no
  thread); then a queue, and one short-lived thread per answer that runs
  a command.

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

* Defaults that are Batocera's on a Batocera installation only (owner's
  decisions of 2026-11-11): `SortSystems` `manufacturer` and
  `SortAllSystems` on (elsewhere ES's order: `""` and off), and the web
  API on, on 127.0.0.1, with every route for this machine's clients, as
  Batocera's services need ([web API notes](batocera-web-api.md)).
* System order with `SortSystems` empty (the owner's setting): Batocera's
  (the game systems as loaded, the custom collections by name, the
  automatic collections, then the bundle); ES's `SortAllSystems`, which
  Batocera does not have, is ignored there
  ([collections notes](app-collections.md)).
* `md_genre`: the genres in the UI language (Batocera's `getGenre()`,
  [game list notes](batocera-gamelist.md)).

# Netplay

On a Batocera installation, RetroArch netplay as Batocera 43.1 has it.
In plain ES mode the same netplay works for RetroArch commands (the
owner's decision of 2026-11-21, [launch notes](batocera-launch.md),
"Netplay in plain ES mode"); on a MiSTer nothing changes (`%NETPLAY%`
stays empty, no game supports netplay, the theme bindings say `false`).

* **Which games**: `global.netplay` on (`batocera.conf`) and a game whose
  emulator and core declare netplay (`es_features.cfg`, else
  `netplay="true"`), or, without `es_features.cfg`, whose command has
  `%NETPLAY%` (`FileData::isNetplaySupported`)[^b43-filedata]. Netplay is
  *activated* when a system supports it (`isNetplayActivated`).
* **Launch** (`file_data::netplay`): a launch hosts (`-netplaymode
  host`), joins (`-netplaymode client -netplayport <port> -netplayip
  <ip> [-netplaysession <s>] [-netplaypass <p>]`) or watches
  (`spectator`) through `%NETPLAY%`, added to the command when the core
  declares netplay but the command lacks it; joining with the host's core
  switches to the emulator holding it (`-emulator %EMULATOR% -core %CORE%`
  added when missing). Every launch follows `ViewController::launch`'s
  rules[^b43-viewcontroller]: no netplay without `global.netplay`, an
  address or a supporting game; a lobby hosted when AUTOMATICALLY CREATE
  LOBBY is on. An empty `global.netplay.nickname` becomes `BATOCERA
  Player` (Batocera's application name; Batocera 43.1 ships no
  `about.info`).
* **START A NETPLAY GAME** (game menu, after LAUNCH)[^b43-gameoptions]:
  HOST A NETPLAY GAME (after the network check), PUBLICLY ANNOUNCE GAME
  (`global.netplay_public_announce`), PLAYER PASSWORD and VIEWER PASSWORD
  (`global.netplay.password`, `global.netplay.spectatepassword`).
* **System view**[^b43-systemview]: with netplay on and activated, X opens
  the lobby (YOU ARE NOT CONNECTED TO A NETWORK without an address), the
  help bar shows NETPLAY on X and SEARCH/RANDOM on Y, and a long press on Y
  selects a random system; netplay off, X is RANDOM and a long press on Y
  searches like a short one (Batocera 43.1). A theme's `netplay` action
  opens the lobby.
* **Lobby** (`gui_net_play`, CONNECT TO NETPLAY)[^b43-guinetplay]: the
  rooms of the libretro lobby (`global.netplay.lobby`, else
  `http://lobby.libretro.com/list/`) and of the LAN hosts answering
  RetroArch's discovery broadcast (`RANQ` / `RANS` on the netplay port,
  20 seconds). Rooms are matched to the games by the netplay CRC32
  (`crc32` metadata), else by name on a system holding the room's core
  (Batocera's core name table); a game found by name gets its CRC32.
  Groups LAN GAMES, ONLINE GAMES (or AVAILABLE / UNAVAILABLE GAMES with
  SHOW UNAVAILABLE GAMES), same ROM first, then core here. A row: image,
  name and system, host (name, country, frontend), core and RetroArch
  versions, SAME ROM / DIFFERENT ROM / UNKNOWN ROM VERSION, UNAVAILABLE
  CORE, a lock or an eye for passwords. JOIN GAME / WATCH GAME launch the
  game with the room's address (its relay's for a relay room). REFRESH,
  CLOSE, busy animation while loading.
* **NETPLAY SETTINGS** (GAME SETTINGS > ACCOUNTS, with a system supporting
  netplay and `7zr`)[^b43-guinetplaysettings]: ENABLE NETPLAY, NICKNAME,
  PORT (55435 when unset), USE RELAY SERVER (none, New York, Madrid,
  Montreal, São Paulo, the community relays of Batocera's own
  `community_relay_servers.xml`[^b43-relays], read from its resources
  folder, not bundled, custom), CUSTOM RELAY SERVER, AUTOMATICALLY CREATE
  LOBBY, SHOW RELAY SERVER GAMES ONLY, SHOW UNAVAILABLE GAMES, INDEX NEW
  GAMES AT STARTUP, INDEX GAMES (netplay CRC32 only). A community relay is
  stored as Batocera does (`global.netplay.relay=custom`, its address in
  `global.netplay.customserver`, a user's own address kept in
  `.customserver.backup`). Turning netplay on indexes the new games
  silently; INDEX NEW GAMES AT STARTUP (`NetPlayCheckIndexesAtStart`, off
  by default) indexes them at startup with `global.netplay` on.
* Batocera bugs fixed: the lobby's address, session and password went into
  the shell command as received (now quoted unless made of letters,
  digits, `.`, `:`, `_`, `-`); watching kept the game's core (RetroArch
  refuses a spectator with another core); `showNetplay` opened the lobby
  with netplay off from a theme action; LAN hosts answering after the
  online list was shown never appeared; a LAN room's `host_method` was
  uninitialized; the rooms' comparator was not a strict weak ordering.
* Cost: nothing while netplay is off or the lobby closed (one
  `batocera.conf` lookup per launch, per help bar and per game menu; with
  netplay on, the systems' netplay check when the system view's prompts
  are built). The lobby: one download (its thread wakes the main loop
  when done), the JSON parsed and the rooms matched on the UI thread with
  a CRC32 index built once per list (one pass over the netplay systems'
  games), the CRC32 of games found by name on the background worker, and
  a LAN thread blocked in `poll` on its UDP socket and on the screen's
  end, at most 20 seconds and ended at once when the screen closes or
  REFRESH restarts it. No polling, nothing kept after the screen closes.

# Pad to keyboard (evmapy key files)

On a Batocera installation, Batocera's `evmapy` sends keyboard keys for
pad inputs while a game runs, from JSON `.keys` files; MiSTerStation
edits them as Batocera's ES does (`app::keyboard_mapping`,
`gui_key_mapping_editor`, `gui_keyboard_layout`)[^b43-keyboardmapping].
Elsewhere nothing of this exists (no entry, no file check, the game
binding `hasKeyboardMapping` is false).

* Files: a game's `<rom>.keys` (`<folder>/padto.keys` for a folder
  game), and its `<rom>.p2k.cfg` (`<folder>/.p2k.cfg`, ScreenScraper's
  pad-to-key format) read as a mapping when there is no `.keys` file; a
  system's `/userdata/system/configs/evmapy/<system>.keys`, else
  Batocera's `/usr/share/evmapy/<system>.keys` as its starting point (the
  user's file is written, Batocera's never)[^b43-filedata-keys]. A game
  without its file starts from its system's mapping. At launch,
  Batocera's `emulatorlauncher` merges, trigger by trigger, the ROM's
  file, the user's `<system>.keys`, `<emulator>.keys`, `any.keys`,
  Batocera's files and the hotkeys file (read on Batocera 43.1's
  `configgen/utils/evmapy.py`).
* A file holds `actions_player1` to `4` (and `actions_gun<N>`), arrays of
  actions: `trigger` (an input, or a list pressed together), `type`
  (`key`, `mouse`, `exec`), `target` (a key or a list), `mode`, `hold`,
  `description`. The editor shows the actions whose inputs and keys it
  knows (Batocera's input and key lists: the pad, `hotkey`, the sticks'
  directions; letters, digits, function keys, modifiers, keypad, mouse
  buttons).
* Batocera bug fixed: Batocera's editor wrote back only what it showed,
  so saving dropped every action with another key (`KEY_EXIT`,
  `KEY_CONTEXT_MENU`... the hotkeys), the players after the fourth, the
  gun actions, `hold` and any other member, and rewrote the list form
  and order of the inputs and keys. Here the file keeps its document:
  the actions not shown are written back as read at their place, an
  unchanged action as read, a changed one in Batocera's form with its
  other members; an action defined again for the same inputs replaces
  the hidden one; the top-level members keep their order (a new player
  goes after the players before it). The text is RapidJSON's
  `PrettyWriter` form (4 spaces), as Batocera writes it.
* Batocera bug fixed: converting a `.p2k.cfg` file left out the players
  without mapping, so player 3's keys became player 2's; the players keep
  their number. The conversion is read in memory (Batocera writes the
  `.keys` file and deletes it at once).
* Entries[^b43-gameoptions] (with `evmapy` in `/usr/bin`): the game
  menu's OPTIONS, after SCRAPE, EDIT PADTOKEY PROFILE (the game has its
  file) or CREATE PADTOKEY PROFILE (its emulator and core have the
  `padtokeyboard` feature of `es_features.cfg`), not for a folder; VIEW
  PAD TO KEYBOARD INFORMATION instead of OPTIONS (kid and kiosk modes,
  placeholders) for a game with a mapping. The game list's OPTIONS
  menu: VIEW PAD TO KEYBOARD INFORMATION (the game's mapping, else its
  system's when valid) before ADVANCED SYSTEM OPTIONS. A system's
  ADVANCED SYSTEM OPTIONS: EDIT or CREATE PADTOKEY PROFILE when its
  emulator and core have the feature, before LAUNCH THIS GAME AT
  STARTUP's place.
* PAD TO KEYBOARD CONFIGURATION[^b43-keymappingeditor] (ES's menu look,
  Batocera's window size and columns): a tab per player (PLAYER 1, and
  read only the players with mappings), a row per input (D-pad, buttons,
  sticks, shoulders, triggers, stick presses, then COMBINATIONS: HOTKEY +
  START / EAST / SOUTH / NORTH / WEST and the file's other
  combinations) with its icons, keys (`CTRL+C`, `MOUSE LEFT`, `(exec)`
  for another type) and description, then MOUSE CURSOR (EMULATE MOUSE
  CURSOR: no, left or right stick; the stick's direction rows then
  hidden and their key actions dropped, as Batocera). A picks the keys,
  Y edits the description, X deletes the mapping, START saves and closes
  every menu, back asks SAVE CHANGES?; SAVE, DELETE (the file, when it
  has a mapping) and CANCEL, or CLOSE when read only (always outside
  the full UI mode).
* Key picker[^b43-keyboardlayout]: Batocera's keyboard picture
  (`kblayout.svg`, in Batocera's resources: no picker where it is
  missing, as Batocera), the action's keys red, the combination being
  built (X) blue, the cursor light blue; A or START picks, Y clears,
  back cancels; the arrows skip the gaps and the cells of a wide key and
  wrap around. Batocera bug fixed: Batocera read outside a shorter row when
  moving up or down from the mouse buttons (undefined behavior); the
  cursor stops at the row's last key. Lean: the recolored SVG is
  rasterized from memory at its drawn size on each move, where Batocera
  writes `/tmp/kblayout-1.svg` / `-2.svg` and loads them back.
* The import of ScreenScraper's `.p2k.cfg` files (`FileData::importP2k`,
  the `PadToKey` media) under PADTOKEY SETTINGS (`ScrapePadToKey`):
  ScreenScraper's `sp2kcfg` is taken with the result
  (`screen_scraper.rs`) and written by `keyboard_mapping::game_import_p2k`
  from the background scraper, the game menu's SCRAPE and the metadata
  editor's save (see the [scraper notes](app-scrapers.md)).
* The owner's cabinet: `/userdata/system/configs/evmapy/any.keys` is not
  a file the editor opens (only a game's and `<system>.keys` are), so it
  is never written; its hotkeys keep applying to players 2 to 4 through
  `emulatorlauncher`'s merge. The apple2 ROM file (`Mr. Robot and his
  Robot Factory (1984)(Datamost)[b].dsk.keys`, players 1 to 3: Y ENTER,
  X SPACE, L2 1, R2 2 with descriptions) is shown by VIEW PAD TO KEYBOARD
  INFORMATION / EDIT PADTOKEY PROFILE as Batocera shows it; it is
  written only when saved after a change, the actions not changed kept
  as written (their text reformatted to 4-space indentation).
* Cost: nothing until a menu opens: one cached `stat` of the game's
  `.keys` and `.p2k.cfg` files when its menu opens (and per game for a
  theme binding `{game:hasKeyboardMapping}`, plus one `stat` of the ROM
  path for folder games, as Batocera); the system's file parsed when
  the game list's OPTIONS menu opens (as Batocera); the file parsed when
  the editor opens, written on save; the picker holds the SVG text
  (about 210 KB) and one raster of its drawn size (about 1.5 MB at
  1280x720), rasterized again per cursor move.

# Bluetooth, Wi-Fi networks, hotkeys and keyboard-to-pads

On a Batocera installation, the rest of CONTROLLER & BLUETOOTH SETTINGS
and the Wi-Fi network picker, as Batocera 43.1 has them, through
Batocera's scripts[^b43-controllers][^b43-apisystem] (read on the
cabinet: `batocera-bluetooth`, `batocera-wifi`,
`batocera-joysticks-hotkeys`, `batocera-hotkeys`, `keyboardToPads`).
Elsewhere nothing changes (the MiSTer system menus keep their own
Bluetooth and Wi-Fi screens).

* **WIFI SSID** (NETWORK SETTINGS, Wi-Fi on) opens `GuiWifi`[^b43-guiwifi]
  in place of the text popup: the networks `batocera-wifi list` knows
  (connman's services), each picked with the confirm button; REFRESH
  scans (`batocera-wifi scanlist`, behind the busy popup), as does
  opening it with no network known or the NO WI-FI NETWORKS FOUND row;
  INPUT MANUALLY opens the text popup (the on-screen keyboard with
  `UseOSK`).
* **WI-FI NETWORKS** (after 43.1[^bato-menu-703], with upstream's
  c690c327; `gui_menu/batocera/wifi_networks.rs`) takes the place of WIFI
  SSID and WIFI KEY where the installed `batocera-wifi` keeps several
  networks: the script has the commands `connected`, `configure` and
  `connect`[^bato-wifi-script]. Batocera's ES does not look, it is built
  for the script it ships with; here `/usr/bin/batocera-wifi` is read
  when NETWORK SETTINGS or the picker opens, and 43.1's script keeps
  43.1's rows.
  * The networks of `batocera.conf` (`wifi.ssid` / `wifi.key`, then
    `wifi2.*`, `wifi3.*`...), the connected one marked; ADD A WI-FI
    NETWORK, connected as soon as its menu closes; a network's menu with
    its name and key, USE and FORGET (asked first, the others are
    renumbered). Once a new network answered, the list is made again
    before the result is said, so that it shows it connected (c690c327).
  * Closing NETWORK SETTINGS runs `batocera-wifi enable` after a change
    of country, `configure` after a change of networks.
  * The picker marks the connected network; picking it says ALREADY
    CONNECTED.
  * Off the UI thread, where Batocera waits on it: `connected` (the list
    shows, then the mark), `configure`, and `enable` on closing (behind
    PLEASE WAIT). ENABLE WIFI itself still waits for its script, as on
    43.1. The keys are never logged.
  * Written from the sources, not tried with a `batocera-wifi` that has
    these commands (the cabinet runs 43.1).
* **BLUETOOTH**, with Bluetooth on (`controllers.bluetooth.enabled`, the
  entries appear when the menu reopens after ENABLE BLUETOOTH):
  * PAIR BLUETOOTH PADS AUTOMATICALLY (`ThreadedBluetooth`[^b43-threadedbt]):
    `batocera-bluetooth trust input` on a thread of its own (the agent
    pairs the pads it finds for 60 s), its status lines on a SCANNING
    BLUETOOTH progress card; one at a time (BLUETOOTH SCAN IS ALREADY
    RUNNING.). The card is closed and the scan marked over by a guard the
    thread's job owns, so a thread that cannot start (its job dropped
    unrun) ends the scan too (Batocera's `std::thread` throws and the
    program ends; the port logged it and stayed "running" until a
    restart). `api_system::runner::spawn` returns the failure, which the
    caller logs.
  * PAIR A BLUETOOTH DEVICE MANUALLY (`GuiBluetoothPair`[^b43-btpair]):
    while the screen is open, `batocera-bluetooth live_devices` streams
    the devices the agent discovers (`<device id name type status />`
    lines, read on a thread of its own and posted to the UI thread): a row
    per device (its name, its address under it, the theme's icon for its
    type or FontAwesome's), removed when reported gone; the busy
    animation until the first one. The confirm button pairs it
    (`batocera-bluetooth trust <mac>`, behind the busy popup) and closes
    the screen once paired; CANCEL or back closes it. A listing thread
    that cannot start lists nothing, as a script that cannot run, and
    closing the screen then runs no `stop_live_devices` (no discovery
    was started).
  * BLUETOOTH DEVICE LIST (`GuiBluetoothDevices`[^b43-btdevices]): the
    paired devices of `batocera-bluetooth list`, "(Connected)" for a
    connected one; a device opens DEVICE OPTIONS (`GuiBluetoothDeviceOptions`:
    CONNECT or DISCONNECT, FORGET, each after its question, then the list
    reloaded); REMOVE ALL runs `batocera-config forgetBT`; a line of an
    older script (`<mac> <name>`) removes that device after a question.
* **BEHAVIOR**: JOYSTICKS HOTKEYS, RESTRICT JOYSTICKS HOTKEYS TO EXIT,
  GLOBAL HOTKEYS, KEYBOARDTOPADS, TRACKBALLS AND SPINNERS.
  * JOYSTICKS HOTKEYS: a row per HOTKEY + button of
    `batocera-joysticks-hotkeys` (player 1's actions of
    `/userdata/system/configs/hotkeys.keys`, else Batocera's), choices
    DEFAULT (<the default action>), NONE and the actions of `--values`
    with Batocera's names; saving runs `batocera-joysticks-hotkeys
    --<button> <action>...` and, for the CONTROL CENTER action, stores
    the button in `HOTKEY_CONTROLCENTER`.
  * HOTKEY + the `HOTKEY_CONTROLCENTER` button (`a` by default) of player
    1's pad shows the [control center](batocera-control-center.md) on the
    frontend's window, or runs `batocera-controlcenter` (waited for, as
    Batocera's main loop does) when it cannot; the event goes no
    further.
  * GLOBAL HOTKEYS: DECLARE A NEW GLOBAL HOTKEY (4 s to press the key
    twice: `batocera-hotkeys --detect`; one key found is added with no
    action and the menu rebuilt, else NO GLOBAL HOTKEY DETECTED or MORE
    THAN ONE GLOBAL HOTKEY DETECTED), then the hotkeys of `batocera-hotkeys`
    device by device (a group per device); saving removes the hotkeys set
    to NONE (`--remove`, as Batocera cleans them) and sets the others
    changed (`--set`).
  * KEYBOARDTOPADS: the encoders `keyboardToPads --search` finds (udev's
    `ID_INPUT_KEYBOARDTOPADS`: JammaSD, I-PAC...), NO DEVICE FOUND (JAMMASD,
    IPAC, ...) without one. An encoder opens `GuiKeyboardtopads`[^b43-k2p]:
    tabs PLAYER 1 to 4 (JOYSTICK NAME, then the 17 pad inputs with their
    help image and the key giving each, then the keys of other inputs)
    and HOTKEYS (each action of `batocera-hotkeys --values` and its key);
    a row waits 4 s for a key on the encoder (`batocera-hotkeys --detect
    --count 1 --nowait --evformat --device <path>`; no key clears it), the
    key taken from every other row using it (KEY ASSIGNED TWICE). Closing
    after a change warns about pads named without keys or keys without a
    name, saves (`keyboardToPads --set`, pad by pad: the pads after the
    first unnamed or empty one removed with `--device-keep`) and asks to
    plug the encoder again.
  * TRACKBALLS AND SPINNERS (upstream aa9c7d8b[^upstream]): DECLARE A NEW
    TRACKBALL and DECLARE A NEW SPINNER (8 s to move the device behind
    the busy popup, `batocera-trackballs-spinners --detect-trackball` /
    `--detect-spinner --save-detection`, then the list read again), then
    the devices `batocera-trackballs-spinners --list --xml` knows, a
    TRACKBALLS and a SPINNERS group; a device the user declared is
    `<name> - USER DEFINED` and offers its removal (DO YOU WANT TO REMOVE
    THIS TRACKBALL / SPINNER, `--unregister <key>`, the list read again).
    Batocera bug fixed: Batocera rebuilt the menu on the busy popup's
    worker thread; here on the UI thread when the detection ends.
* Batocera bugs fixed: user text and device values reach the scripts
  quoted for the shell (addresses, encoder names, keys, configurations);
  closing PAIR A BLUETOOTH DEVICE MANUALLY ran only `stop_live_devices`,
  which ends the script's `tail` but leaves the agent's discovery on (the
  script exits without signaling it): the listing runs in a process group
  of its own and is interrupted first (`SIGINT`), so the script's own
  handler ends the discovery and removes its files; a device announced
  again (its name learned later) got a second row, it is replaced;
  JOYSTICKS HOTKEYS wrote `hotkeys.keys` on every close of the menu,
  freezing the actions shown as DEFAULT to the current defaults: it is
  written when a choice changed; in the keyboard-to-pads editor, a new key
  for an input kept the input's former key, so both gave the input once
  saved while the row showed the new one: the former key is removed;
  `setJoysticksHotkeys` put each button name (read from `hotkeys.keys`
  through the script's XML) into the command unquoted: a button that is
  not made of letters, digits, `_` and `-` is left out, with a warning;
  saving the Wi-Fi logged `Running batocera-wifi enable 'ssid' 'KEY'
  'country'` at the default level, the key in clear in `es_log.txt`
  (which users attach to reports and `batocera-support` bundles): the
  key is logged as `<redacted>` (`api_system::enable_wifi_command`, with
  `core::utils::redact`, which MiSTer's own Wi-Fi code shares).
* The owner's cabinet: `/userdata/system/configs/evmapy/any.keys` (player
  1's hotkeys copied to players 2 to 4) is not touched by JOYSTICKS
  HOTKEYS, which changes player 1's actions in `hotkeys.keys` only; a
  hotkey changed there is not followed by players 2 to 4 until
  `any.keys` is edited the same way (as with Batocera's ES).
* Cost: nothing until a submenu opens; each runs its scripts when it
  opens and saves (on the UI thread as Batocera, the scans, detections,
  pairing and removals behind the busy popup on the shared worker). The
  live device list: one thread blocked on the script's output while the
  screen is open (no polling), stopped when it closes; the automatic
  pairing: one thread for the script's minute. The control center check:
  a map lookup per joystick button event, on a Batocera installation
  only.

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
(help prompts, netplay prompts, X, action); `gui_menu::batocera` also
checks NETPLAY SETTINGS and the Wi-Fi picker from WIFI SSID;
`file_data::netplay` (modes, rules, commands), `gui_net_play`
(lobby JSON, LAN answers, matching, list), `gui_net_play_settings` (rows,
relay keys, relay file), `gui_game_options` (START A NETPLAY GAME);
`keyboard_mapping` (load, save keeping the unknown actions and members,
`.p2k.cfg`, game and system files), `gui_keyboard_layout` (cursor moves,
key colors), `gui_key_mapping_editor` (rows, read-only view, delete, save
on back and START, DELETE); `api_system` (Bluetooth, hotkey and
keyboard-to-pads commands and outputs as on the cabinet, the live list's
stop), `threaded_bluetooth`, `gui_wifi`, `gui_bluetooth_pair`,
`gui_bluetooth_devices` (with the device options),
`gui_controllers_settings::batocera` (entries, hotkey choices, writes,
global hotkey declaration, encoders) and `gui_keyboardtopads` (pages, key
moves, save on close); `guis::storage_requests` (the event lines, the
boxes, the queue, each answer's command with the commands' fake, the
reload and the notifications) and `services::http_api` (`POST
/storage/event` on a Batocera installation only).

On the cabinet, without formatting anything:

* Events posted by hand, naming no real drive, each answered NO, IGNORE
  THIS TIME (or B), which runs nothing:
  `curl -d 'REQUEST_MERGE:sdz1:Test Drive:1G:/media/none:TEST-ID'
  http://127.0.0.1:1234/storage/event` (three buttons),
  the same without `:TEST-ID` (YES / NO: answer NO),
  `REQUEST_FORMAT:sdz:Test Drive:1G:TEST-ID` and `REQUEST_FORMAT:sdz`;
  two posted together show one after the other.
* A USB drive with a `roms` folder that is not merged: GAME DRIVE
  DETECTED once the script posts it (after its `/isIdle` check), its
  device, model, size and mount as `lsblk` gives them; NO, IGNORE THIS
  TIME. Unplugging it runs Batocera's own `remove` (its eject: the
  `mergerfs.roms` line rewritten, the pool rebuilt if one runs, a
  reload), as with Batocera's ES: note `/boot/batocera-boot.conf`
  before and check it after.
* YES, MERGE DRIVE, NO, IGNORE FOREVER (it writes `ignore.drives` in
  `/boot/batocera-boot.conf`) and FORMAT & MERGE only with a scratch USB
  stick the owner provides, the boot configuration restored afterwards.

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
[^b43-guinetplay]: Batocera 43.1 GuiNetPlay.cpp (the netplay lobby)
[^b43-guinetplaysettings]: Batocera 43.1 GuiNetPlaySettings.cpp
[^b43-filedata]: Batocera 43.1 FileData.cpp (isNetplaySupported, getlaunchCommand)
[^b43-viewcontroller]: Batocera 43.1 ViewController.cpp (launch)
[^b43-gameoptions]: Batocera 43.1 GuiGameOptions.cpp (START A NETPLAY GAME, padtokey entries)
[^b43-relays]: Batocera 43.1 community_relay_servers.xml
[^b43-keyboardmapping]: Batocera 43.1 KeyboardMapping.cpp (KeyMappingFile)
[^b43-keymappingeditor]: Batocera 43.1 GuiKeyMappingEditor.cpp
[^b43-keyboardlayout]: Batocera 43.1 GuiKeyboardLayout.cpp (key picker)
[^b43-filedata-keys]: Batocera 43.1 FileData.cpp (getKeyboardMappingFilePath, hasKeyboardMapping, p2k files)
[^b43-guiwifi]: Batocera 43.1 GuiWifi.cpp
[^bato-menu-703]: Batocera GuiMenu.cpp at 703116c6 (openWifiNetworks, useWifiNetwork)
[^bato-wifi-script]: batocera-wifi
[^b43-threadedbt]: Batocera 43.1 ThreadedBluetooth.cpp
[^b43-btpair]: Batocera 43.1 GuiBluetoothPair.cpp
[^b43-btdevices]: Batocera 43.1 GuiBluetoothDevices.cpp and GuiBluetoothDeviceOptions.cpp
[^b43-k2p]: Batocera 43.1 GuiKeyboardtopads.cpp
[^b43-controllers]: Batocera 43.1 GuiControllersSettings.cpp
[^b43-scraperstart]: Batocera 43.1 GuiScraperStart.cpp
[^b43-gamelistoptions]: Batocera 43.1 GuiGamelistOptions.cpp
[^app-collections]: Collections porting notes (collection settings menu)
[^b43-window]: Batocera 43.1 Window.cpp (processStorageRequest)
[^b43-http]: Batocera 43.1 HttpServerThread.cpp (POST /storage/event)
[^b-storage-manager]: batocera.linux batocera-storage-manager (read on a Batocera 43.1 installation, /usr/bin/batocera-storage-manager)
[^upstream]: Batocera upstream review, December 2026
[^b-master-controllers]: Batocera GuiControllersSettings.cpp (master, 2026-12-22)
