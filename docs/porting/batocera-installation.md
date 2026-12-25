---
type: Porting Notes
title: "Running in place of Batocera's ES on a Batocera installation"
description: "How MiSTerStation takes Batocera's conventions, menus and scripts when it replaces Batocera's EmulationStation on a Batocera installation, and what it does differently there."
tags: [batocera, installation, paths, input, buttons, system-conf, locale, launch, menus, scripts, bios, decorations, store, update, disks, leds, netplay, padtokey, evmapy, bluetooth, wifi, hotkeys, storage]
status: draft
sources:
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
---

# Running in place of Batocera's ES on a Batocera installation

MiSTerStation can replace Batocera's EmulationStation on a Batocera
installation (Batocera 43.1 on a Raspberry Pi 4 is the reference). There
it takes Batocera's conventions and menus. Nothing described here applies
elsewhere (RetroPie, MiSTer), and all of it costs one `stat` at startup.

Batocera's work is done by its scripts. MiSTerStation calls the same ones,
with the same arguments and at the same moments, so Batocera's own tools
see what the menus set.

# Detection (`core::installation`)

* The marker is `/usr/share/batocera/batocera.version`, Batocera's own
  version file[^b-paths]. It is in the read-only system image, so it exists
  from the first boot whatever the user data holds, and no other
  distribution has it. `/userdata/system/batocera.conf` was rejected (it
  can be copied to another machine, or be missing), and so were the
  partition label and `/boot/batocera-boot.conf` (they belong to the boot
  medium).
* `installation::is_batocera()` does one `stat` the first time, then an
  atomic load.

# Confirm and cancel buttons

| | ES / RetroPie / MiSTer | Batocera installation |
|---|---|---|
| Confirm (`button_ok()`) | `"a"` (east) | `"b"` (south)[^b-inputconfig] |
| Cancel (`button_back()`) | `"b"` | `"a"` |
| `InvertButtons` on | swapped | swapped |

* Every screen and help prompt uses `button_ok()` / `button_back()`
  (Batocera's `BUTTON_OK` / `BUTTON_BACK`), never ES's literal `"a"` and
  `"b"`. So `InvertButtons` swaps the two buttons in ES's own screens too,
  as its label says.
* The default keyboard configuration maps Return and Escape to them.
* The input configuration screen asks for `B` (south) first, never lets it
  be skipped, and applies Batocera's one-button rule to
  `A`[^b-guiinputconfig]. The labels stay ES's ("BUTTON B / SOUTH").

# File layout (`core::paths`)

`Paths::batocera(home)` is Batocera's `Paths()`[^b-paths]:
`/userdata/system` is the home folder, `/userdata` its parent. Both follow
`HOME`, so a run with another `HOME` keeps its files apart.

| Path | ES | Batocera installation |
|---|---|---|
| Configuration (`paths::user_es()`): settings, input, log, collections, `themesettings`, `gamelists/`, `tmp/`, `recovery/`, `gamecontrollerdb.txt`... | `~/.emulationstation` | `/userdata/system/configs/emulationstation` |
| Program data (`es_systems.cfg`, `es_features.cfg`, `es_input.cfg`, `es_systems_*.cfg`, scripts, resources) | the binary's folder (`/etc/emulationstation` for `es_systems.cfg` and `es_features.cfg`) | `/usr/share/emulationstation` |
| Theme sets | `/etc/emulationstation/themes`, then `~/.emulationstation/themes` | `/userdata/themes`, `/usr/share/emulationstation/themes`, the configuration folder's `themes`, `/etc/emulationstation/themes` (a later folder's set wins) |
| Game launch logs | the configuration folder | `/userdata/system/logs` |
| Screenshots, saves, user music, decorations, shaders, sounds | (empty) | `/userdata/...` |
| System music, decorations, shaders, key mappings, time zones, manual, version | | Batocera's `/usr/share/...` |
| System configuration | `es_settings.cfg` | `/userdata/system/batocera.conf` |

* `es_systems.cfg` is looked up as the configuration folder's
  `es_systems_custom.cfg`, its `es_systems.cfg`, Batocera's, then
  RetroPie's `/etc` one. The `es_systems_*.cfg` overlays come from the
  configuration and program folders.
* Resources come from the configuration folder, the binary's, Batocera's,
  then the working folder. For images, Batocera's folder comes before the
  binary's, so the menus have Batocera's switches, arrows, stars and help
  icons. Deliberate difference: Batocera searches its program folder
  first for everything, but MiSTerStation's fonts, translations, shaders,
  data files and identity images (`splash.svg`, `window_icon_256.png`) must
  win over those of Batocera's ES.
* `emulationstation.ini`, in the configuration folder, overrides the paths.

# `es_settings.cfg` and `batocera.conf`

`es_settings.cfg` is read in both forms (ES's top-level entries,
Batocera's `<config>` element)[^settings-startup] and written here in
Batocera's[^b-settings]: a `<config>` root, the entries of each type
sorted by name, and only the values that differ from Batocera's default.
A file Batocera wrote is written back byte for byte while nothing changes,
so the user can go back to Batocera's ES. Details:

* The defaults compared with are those of the added keys
  (`ADDED_DEFAULTS`), Batocera 43.1's for the keys only Batocera has, then
  ES's. A key without default is written only when it is not `false`, `0`
  or empty.
* `HideWindow` and `MaxVRAM`, whose defaults here are not Batocera 43.1's,
  are written back while they hold a value read from the file.
* Keys that ES names otherwise are written under Batocera's names:
  `ScreenSaverSwapImageTimeout`, `SlideshowScreenSaverCustomImageSource`,
  `SlideshowScreenSaverImageDir`, `SaveGamelistsOnExit` (for
  `SaveGamelistsMode`; a mode Batocera does not have stays under ES's key)
  and `VSync` (for `SavedVSync`).
* Nothing is written when the content would not change.
* While one of the secrets it can hold is set (`ScreenScraperPass`,
  `HfsDBPass`, `IGDBSecret`, `WebApiToken`), the file has mode 0600. ES and
  Batocera leave it readable by the machine's other users.
  `batocera.conf` keeps Batocera's permissions.

`core::system_conf` (Batocera's `SystemConf`[^b-systemconf]) is backed by
`batocera.conf`: `key=value` lines read once at the first lookup, with
Batocera's defaults. `system_conf::save`, run with `settings::save_file`,
writes the changed keys in place: a key's line, or its commented-out line,
takes the new value; an emptied key (or `auto`, but for `audio.device`)
loses its line; a new key is appended. Every other line is written back
byte for byte, whatever its encoding or line ending. The file is not
created when missing.

* Batocera quirk kept: a value set back to its default keeps its line.
  Batocera means to remove it but looks the default up with the `=`
  appended; other tools may read these lines.
* The per-system overrides (`<system>.FolderViewMode`...) stay settings, as
  in Batocera.
* Cost: the file read once (28 KB on a used cabinet), one mutex and one map
  search per lookup.

# Language

Batocera's ES takes its language from the environment through
gettext[^b-locale], and its launcher exports `LC_ALL` and `LANG` from
`batocera.conf`'s `system.language`[^b-linux]. Here
(`es_main::startup_language`) the first of `LC_ALL`, `LC_MESSAGES` and
`LANG` that names a language wins, else `system.language`. The LANGUAGE
picker writes `system.language`, which the launcher exports at the next
start. The other features that depend on the language (keyboard layout,
genres, scrapers, region flags) read `system.language`.

# Launching games

* sway starts Batocera's launcher, so `SWAYSOCK`, `WAYLAND_DISPLAY`,
  `XDG_RUNTIME_DIR` and the rest reach ES and then the games;
  `emulatorlauncher` needs `SWAYSOCK` to ask sway for the
  outputs[^b-linux]. MiSTerStation started by that launcher inherits all of
  it. Started another way with only `WAYLAND_DISPLAY`,
  `installation::compositor_env` adds what is missing to the game's
  command: `SWAYSOCK` and `I3SOCK` (from the `sway-ipc.*.sock` file of
  `XDG_RUNTIME_DIR`; one directory listing, only in that case) and
  `XDG_SESSION_TYPE=wayland`.
* The command runs as Batocera's `ProcessStartInfo::run`[^b-platform]: its
  errors go to `/userdata/system/logs/es_launch_stderr.log`, the first 300
  lines of its output to `es_launch_stdout.log`, and its exit status is
  kept.
* The errors of the other scripts go to the program's own error output, as
  with Batocera's ES: messages of Batocera's scripts there are normal.

# Quitting

Batocera's launcher restarts ES until it finds `/tmp/shutdown.please` or
`/tmp/reboot.please`, and Batocera has no `sudo`. So `platform::quit_files`
leaves Batocera's flags (`/tmp/restart.please` too) and runs `shutdown -r
now` or `shutdown -P -h now`[^b-platform], in place of ES's `/tmp/es-*` and
`sudo shutdown`.

# Menu behaviors and font scale with every theme

Elsewhere, some of Batocera's behaviors apply only with a theme made for
Batocera. Here they apply with every theme, as in Batocera
([rendering notes](batocera-theme-rendering.md)[^theme-rendering]):

* **Menus** (`menu_theme::batocera_menu_behaviors()`): the opening
  animations and the game menu's side panel, the blinking text cursor,
  RESET in ES's text popup, the wider slider on small outputs.
* **Font scale** (`FontScale`, Batocera's
  `ScreenSettings::fontScale`[^b-renderer]): every font but the menu
  theme's is 1.31 times larger below 720 lines, 1.5 times below 320, or as
  the setting says. Batocera bug fixed: a theme font that only sets
  `fontPath` was scaled twice[^b-font].
* **Default font**: ES's default font paths load Batocera's
  `ubuntu_condensed.ttf`, and Hebrew falls back to its Rubik; both are
  bundled. A theme naming a file keeps it ([resources notes](core-resources.md)).
* **Text lists**: Batocera's layout (rows from the top, the cursor's row
  centered, partial rows at the edges).
* **`md_video`'s snapshot**: the game's image, not ES's thumbnail
  ([game list notes](batocera-gamelist.md)).
* **First view**: it appears at once at startup and after a reload that goes
  back to the start, without the theme's transition[^b43-viewcontroller].
  ES plays it.
* **Descriptions under the menu rows** wrap to as many lines as they need;
  only the rows with an action keep one line that scrolls when selected.

# Main menu, submenus and help bar

The main menu is Batocera 43.1's[^b43-guimenu] (`gui_menu::batocera`). A
row that needs a script is shown only when the script is in `/usr/bin`
(Batocera's `isScriptingSupported`[^b43-apisystem]).

| Entry | What it holds |
|---|---|
| RETROACHIEVEMENTS | as elsewhere |
| GAME SETTINGS | update of the game lists, RetroAchievements and netplay accounts, BIOS check, save states, the global game options (those `es_features.cfg` declares, else Batocera's own rows), PER SYSTEM ADVANCED CONFIGURATION |
| CONTROLLER & BLUETOOTH SETTINGS | mapping, Bluetooth, hotkeys, keyboard encoders, trackballs ([below](#bluetooth-wi-fi-networks-hotkeys-and-keyboard-to-pads)), light guns, display options, players |
| USER INTERFACE SETTINGS | theme, screensaver, transitions, clock, help, battery, game list options, icons |
| GAME COLLECTION SETTINGS | Batocera 43.1's menu ([collections notes](app-collections.md)[^app-collections]) |
| SOUND SETTINGS | system and music volume, music, navigation and video sounds |
| NETWORK SETTINGS | IP address, internet status, host name, Wi-Fi |
| SCRAPER | Batocera 43.1's tabbed screen, see below |
| UPDATES & DOWNLOADS | content downloader, themes, bezel project, software update |
| SYSTEM SETTINGS | information, language, keyboard, time zone, power saving, screen reader, UI mode; brightness, battery charging, video and audio outputs, rotation, splash, overclock, DMD, MULTISCREENS; LED HARDWARE; storage; services, security, developer options |
| QUIT | restart, suspend, shut down, fast shut down, each after its question |

* In Kid and Kiosk modes: INFORMATION, UNLOCK USER INTERFACE MODE and QUIT.
* QUICK ACCESS gets the plane mode switch (`batocera-planemode`) and
  Batocera's quit rows.
* OVERCLOCK, KEYBOARD LAYOUT, STORAGE DEVICE, SECURITY, the font scales,
  VIDEO OUTPUT and SCREEN ROTATION say REBOOT REQUIRED when they change; the
  last two quit instead when started with `--exit-on-reboot-required`.
* **SCRAPER**[^b43-scraperstart]: the tabs SCRAPE, OPTIONS and ACCOUNTS.
  Each tab is saved when left and rebuilt when shown. The filters are
  remembered, where 43.1 always starts on "missing any media" and "last 15
  days". HfsDB is MiSTerStation's addition ([scraper notes](app-scrapers.md)).
* **SELECT in a game list**[^b43-gamelistoptions]: Batocera 43.1's VIEW
  OPTIONS screen. ES's LAUNCH SYSTEM SCREENSAVER, collection edit mode,
  random collection and metadata editor entries are not there; Batocera has
  the metadata editor in the game's menu. FILTER GAMES BY TEXT shows
  Batocera's magnifier from its own resources; the icon is not bundled, its
  licence being unknown.
* **Help bar of the system view**[^b43-systemview]: RANDOM on X and SEARCH
  on Y, or NETPLAY on X and SEARCH/RANDOM on Y with netplay on. F1 runs
  Batocera's file manager, with the screen, sound and input released as for
  a game.
* Kodi is not there: Batocera 43.1's build does not have it.

## Differences from Batocera's menus

* The footer names MiSTerStation.
* INTERNET STATUS is a row of ours. Three addresses are pinged at once on a
  thread of their own: the menu opens at once and the answer comes within
  2 s. Batocera pings them in turn while it builds the menu, which can
  block it for 6 s without an uplink.
* A new language applies at once; Batocera asks for a restart.
* Batocera bugs fixed: user text (Wi-Fi name and key, time zone, audio
  device...) is quoted for the shell; with the current storage missing from
  the list, closing SYSTEM SETTINGS set the storage again and asked for a
  reboot each time (a choice is now saved only when it differs from the one
  shown when the menu opened); a disk of 1024 TB or more read past the list
  of units.

# System tools

Nothing of them exists until a tool opens. A tool runs its list script once
when it opens, on the UI thread as Batocera or behind "PLEASE WAIT", and the
long scripts run on a worker blocked on their pipe.

## BIOS check

MISSING BIOS CHECK[^b43-bios] runs `batocera-systems` and shows its result
in two tabs (installed systems, all), a group per system and a row per file
with its status and MD5. With CHECK BIOS FILES BEFORE RUNNING A GAME
(`CheckBiosesAtLaunch`, on), a launch runs `batocera-systems --filter
<system>` first and asks before it starts a game whose system misses a
file[^b43-viewcontroller]. Batocera bug fixed: a game launched from a
collection was checked under the collection's name, that is never; its own
system is used.

## Shader sets, video filters, decorations

* A shader set is a folder with a `rendering-defaults.yml`, a video filter a
  `.filt` file, a decoration set a folder of the decorations. The user's
  come before Batocera's. Decoration sets show a preview for the system on
  screen.
* When `es_features.cfg` declares `shaderset` and `bezel`, as Batocera 43.1's
  does, those options list the sets. Otherwise GAME SETTINGS shows
  Batocera's own rows (`global.shaderset`, `global.videofilters`,
  DECORATIONS), and each system its own ([option
  menus](batocera-emulator-menus.md)).
* Batocera bug fixed: a video filter present in both folders was listed
  twice.

## Content downloader and bezel project

* CONTENT DOWNLOADER[^b43-store] lists the packages of `batocera-store list`
  in a tab per repository, grouped by system; those of another architecture
  are left out. Installs and removals go to the background queue.
* THE BEZEL PROJECT[^b43-bezel] installs, updates and removes a system's
  bezels. Once installed a system uses them, unless it chose a set or the
  global set is AUTO; once removed it goes back to AUTO.
* The queue (`content_installer`[^b43-installer]) runs the scripts on its
  worker; their lines (`<text> >>> <percent>`) move the progress card.
* Difference: after an item is done, the list is asked again on the worker,
  where Batocera waits for it on the UI thread.
* Batocera bugs fixed: removing a system's bezels left the system using
  them; the bezel list still offered INSTALL after an install.

## Software update

START UPDATE[^b43-update] checks the network, asks `batocera-config
canupdate`, then the user. `batocera-upgrade` runs on a thread of its own,
its output in `logs/batocera-upgrade.log` and its progress on a card. When
it is done the card says REBOOT TO APPLY and the entry becomes APPLY UPDATE.
The thread sleeps on the script's pipe and ends with it. The automatic check
(`updates.enabled`) runs 30 s after the start, then every 24 hours
([updater notes](mister-system-update.md)).

Batocera bug fixed: when `canupdate` did not print the version as one line,
Batocera showed nothing and its busy screen stayed for good; the question is
then "REALLY UPDATE?".

## DMD, MULTISCREENS, LED HARDWARE

* **DMD**: the server (`dmd_real` or `dmd_simulator`, through
  `batocera-services`), the format and the ZeDMD's brightness.
* **MULTISCREENS**: output, mode and rotation of the backglass and DMD
  screens, and the backglass theme.
* **LED HARDWARE** is shown when `/sys/class/leds` has an LED Batocera
  knows[^b-master-controllers]: on/off, mode, color, brightness, and for the
  battery mode an editor of 1 to 8 levels. A single-color LED has only the
  switch. Later versions of Batocera have these rows in the controller menu;
  they are in SYSTEM SETTINGS, as in 43.1.
* Batocera bugs fixed: the color of an LED whose channels are not in the
  order red, green, blue was read wrong; a malformed color ended ES.

## Backup, install, eject, format

* **BACKUP USER DATA** and **INSTALL ON A NEW DISK**[^b43-disks]:
  `batocera-sync` and `batocera-install` behind a busy screen. The install
  needs the network for the list of architectures and a switch to be turned
  on.
* **EJECT AN EXTRA DISK**: the merged drives of `batocera-storage-manager
  list_ejectable`; the game lists are reloaded afterwards. It runs on the
  worker, where Batocera freezes the screen while the disk is synced.
* **BATTERY CHARGING** and **GRAPHICS CARD** (from later versions of
  Batocera): shown when `batocera-battery-charge list` names charge modes,
  and when `batocera-resolution listGpus` names several cards.
* **FORMAT A DISK** (developer options)[^b43-formatter]: in the background
  with a card, one at a time. Batocera bug fixed: a format that ended at
  once left the "running" mark set, which refused every later one.

## Storage requests (GAME DRIVE DETECTED, NEW DRIVE DETECTED)

For each drive plugged in, Batocera's udev rules run
`batocera-storage-manager detect`. For a drive with a `roms` folder that is
not merged yet, or a blank disk over 4 GB, the script waits until the web
API's `GET /isIdle` says true, then posts a line to
`POST /storage/event`[^b-storage-manager][^b43-http]. MiSTerStation serves
that route on a Batocera installation only, and shows
Batocera's boxes[^b43-window] through the queue it shares with
[MiSTer's game drives](mister-game-drives.md) (`guis::storage_requests`).

| Event line (split on `:`, empty fields kept) | Question | Buttons |
|---|---|---|
| `REQUEST_MERGE:<partition>:<model>:<size>:<mount point>[:<id>]` | GAME DRIVE DETECTED: merge its games now and on future boots? | NO, IGNORE THIS TIME / NO, IGNORE FOREVER / YES, MERGE DRIVE (YES / NO without an id) |
| `REQUEST_FORMAT:<disk>[:<model>[:<size>[:<id>]]]` | NEW DRIVE DETECTED: format and prepare it? (all data erased) | NO, IGNORE THIS TIME / NO, IGNORE FOREVER / YES, FORMAT & MERGE, which asks ARE YOU SURE? (without an id: NO, IGNORE / YES, FORMAT & MERGE) |

| Answer | Command (`batocera-storage-manager`, on a worker thread) |
|---|---|
| merge | `merge '<mount point>'` |
| ignore forever | `ignore '<id>'` |
| format | `format '<disk>' '<fs>'`, with EXTRA DRIVE FILESYSTEM TYPE (`system.external_disk_format`, `btrfs` when unset) |

* One box at a time; the other lines wait. When the queue is empty after a
  merge or a format, even a failed one, the game lists are reloaded. The
  script's own messages arrive through `POST /notify`.
* That reload runs `batocera-preupdate-gamelists-hook` before the systems
  are read again; so do UPDATE GAMELISTS, `/reloadgames` and the reload
  after an eject. Only UPDATE GAMELISTS checks the gamelists against the
  files.
* Batocera quirk kept: an id holding a `:` is cut there. The script's ignore
  list matches the id without its last `:` part, so ignoring such a drive
  still works.
* Batocera bugs fixed: B pressed the last button (merge or format), it
  answers NO; the mount point, disk and id are quoted for the shell; a full
  reload of the game lists while a box was shown closed it without an answer
  and blocked the queue for the session.
* Differences: a trailing line break in the body is ignored, and an empty
  body answers `400`.
* With the web API turned off (ENABLE WEB API, on by default here, on
  127.0.0.1), the script gives up after 300 s and nothing is shown. Drives
  already merged still mount at boot.
* Cost: nothing until the first line arrives, then a queue and one
  short-lived thread per answer that runs a command.

## Video driver

INFORMATION ends with Batocera's VIDEO DRIVER group[^b43-renderer]: the
graphics API, then what the driver says of itself (vendor, renderer, version
and shaders for GL, the device's name for Vulkan). It is asked when the
screen opens.

# Every theme parsed by Batocera's rules

Here the `auto` theme dialect means `batocera`: every theme is parsed by
Batocera's rules, RetroPie themes included, as Batocera's ES does. The
visible effect is in themes made for both, such as Neon-Magenta or
Slick-MOD: their `menu` view, which ES ignores, styles the menus.
`ThemeDialect` `retropie` forces ES's parse. Elsewhere `auto` keeps ES's
parse for every theme ES loads.

# Other Batocera behaviors with every theme

* Batocera's defaults: `SortSystems` is `manufacturer`, `SortAllSystems` is
  on, and the web API is on, on 127.0.0.1, because Batocera's services need
  it ([web API notes](batocera-web-api.md)). Elsewhere the systems keep ES's
  order.
* With `SortSystems` empty, the order is Batocera's: the game systems as
  loaded, the custom collections by name, the automatic collections, then
  the bundle. ES's `SortAllSystems` is ignored then.
* `md_genre` shows the genres in the UI language.

# Netplay

RetroArch netplay as Batocera 43.1 has it. In plain ES mode the same
netplay works for RetroArch commands ([launch
notes](batocera-launch.md#netplay-in-plain-es-mode)); on a MiSTer there is
none (`%NETPLAY%` is empty and the theme bindings say `false`).

* **Which games**: with `global.netplay` on, a game whose emulator and core
  declare netplay in `es_features.cfg`, or, without that file, whose command
  has `%NETPLAY%`[^b43-filedata].
* **Launch** (`file_data::netplay`): `%NETPLAY%` becomes `-netplaymode host`,
  or `-netplaymode client` or `spectator` with the room's address, port,
  session and password. It is added to the command when the core declares
  netplay and the command lacks it. Joining with the host's core switches to
  the emulator holding it. An empty nickname becomes `BATOCERA Player`.
* **START A NETPLAY GAME** (game menu)[^b43-gameoptions]: host, announce
  publicly, player and viewer passwords.
* **System view**[^b43-systemview]: X opens the lobby and a long press on Y
  picks a random system. A theme's `netplay` action opens the lobby too.
* **Lobby** (`gui_net_play`)[^b43-guinetplay]: the rooms of the libretro
  lobby (`global.netplay.lobby` names another) and of the LAN hosts that
  answer RetroArch's discovery broadcast. A room is matched to a game by its
  netplay CRC32, else by name on a system holding the room's core; a game
  found by name gets its CRC32. A row shows the host, the versions, whether
  the ROM is the same, and the passwords.
* **NETPLAY SETTINGS**[^b43-guinetplaysettings]: nickname, port (55435),
  relay server, what the lobby shows, and the index of the games' CRC32. The
  community relays are read from Batocera's own
  `community_relay_servers.xml`[^b43-relays]. Turning netplay on indexes the
  new games; INDEX NEW GAMES AT STARTUP is off by default.
* **Batocera bugs fixed**: the lobby's address, session and password went
  into the shell command as received, they are quoted; watching kept the
  game's core, and RetroArch refuses a spectator with another one; a theme
  action opened the lobby with netplay off; LAN hosts answering after the
  online list never appeared; the order of the rooms was not a valid one.
* **Cost**: with netplay off, one configuration lookup per launch, help bar
  and game menu. An open lobby has one download and one thread blocked on
  its LAN socket for at most 20 s; both end with the screen.

# Pad to keyboard (evmapy key files)

Batocera's `evmapy` sends keyboard keys for pad inputs while a game runs,
from JSON `.keys` files. MiSTerStation edits those files as Batocera's ES
does (`app::keyboard_mapping`[^b43-keyboardmapping],
`gui_key_mapping_editor`, `gui_keyboard_layout`).

* **Files**[^b43-filedata-keys]: a game's `<rom>.keys` (`padto.keys` inside a
  folder game), else its `.p2k.cfg` (ScreenScraper's format); a system's
  `/userdata/system/configs/evmapy/<system>.keys`, with Batocera's
  `/usr/share/evmapy/<system>.keys` as its starting point. Batocera's files
  are never written. At launch `emulatorlauncher` merges the ROM's file, the
  user's `<system>.keys`, `<emulator>.keys` and `any.keys`, Batocera's files
  and the hotkeys. The editor opens only a game's or a system's file.
* **Content**: `actions_player1` to `4` and `actions_gun<N>`, arrays of
  actions with a `trigger` (an input, or several together), a `type` (`key`,
  `mouse`, `exec`), a `target`, and optional `mode`, `hold` and
  `description`.
* **Entries** (with `evmapy` installed)[^b43-gameoptions]: EDIT or CREATE
  PADTOKEY PROFILE in the game's menu and in ADVANCED SYSTEM OPTIONS, when the
  emulator and core have the `padtokeyboard` feature; VIEW PAD TO KEYBOARD
  INFORMATION in the game list's menu and in restricted UI modes.
* **Editor**[^b43-keymappingeditor]: a tab per player, a row per input, the
  combinations with HOTKEY, and MOUSE CURSOR (which stick moves the mouse).
  Confirm picks the keys on Batocera's keyboard picture[^b43-keyboardlayout],
  Y edits the description, X deletes the mapping, START saves.
* **Batocera bug fixed**: Batocera's editor writes back only what it shows,
  so saving loses the actions with other keys (the hotkeys), the gun actions
  and `hold`. Here what is not shown or not changed is written back as read,
  at its place; only the layout of the text changes (4 spaces, as Batocera
  writes it).
* Other Batocera bugs fixed: converting a `.p2k.cfg` gave player 3's keys to
  player 2 when player 2 had none; moving in the keyboard picture read
  outside a shorter row.
* The scrapers can download a game's `.p2k.cfg` (PADTOKEY SETTINGS,
  [scraper notes](app-scrapers.md)).
* Cost: a cached `stat` of the game's files when its menu opens; the files
  are parsed when a menu needs them. The open picker holds about 210 KB of
  SVG and a raster of 1.5 MB at 1280x720, drawn again per move.

# Bluetooth, Wi-Fi networks, hotkeys and keyboard-to-pads

These menus are Batocera 43.1's[^b43-controllers]. Each runs its scripts
when it opens and saves; scans, detections, pairings and removals run behind
a busy screen.

## Wi-Fi

* WIFI SSID opens the networks `batocera-wifi list` knows[^b43-guiwifi];
  REFRESH scans, INPUT MANUALLY types a name. The settings are applied by
  `batocera-wifi enable <ssid> <key> <country>` when the menu closes, or at
  once for ENABLE WIFI.
* **WI-FI NETWORKS**[^bato-menu-703] takes the place of WIFI SSID and WIFI
  KEY where the installed `batocera-wifi` keeps several networks: the script
  is read for the commands `connected`, `configure` and
  `connect`[^bato-wifi-script], which 43.1's does not have. It lists the
  networks of `batocera.conf` (`wifi.ssid`, then `wifi2.*`, `wifi3.*`...),
  marks the connected one, and adds, uses and forgets networks. The scripts
  Batocera waits for on the UI thread run off it.
* The key is never written to the log: `es_log.txt` shows `<redacted>`.
  Batocera's ES logs it in clear, in a file users attach to reports.

## Bluetooth

Shown once ENABLE BLUETOOTH is on (`controllers.bluetooth.enabled`):

* PAIR BLUETOOTH PADS AUTOMATICALLY[^b43-threadedbt]: `batocera-bluetooth
  trust input` pairs the pads it finds for 60 s, one run at a time.
* PAIR A BLUETOOTH DEVICE MANUALLY[^b43-btpair]: the devices found, live from
  `batocera-bluetooth live_devices` while the screen is open; confirm pairs
  one.
* BLUETOOTH DEVICE LIST[^b43-btdevices]: connect, disconnect, forget, remove
  all.

## Hotkeys, encoders, trackballs

* **JOYSTICKS HOTKEYS**: the action of HOTKEY + each button for player 1
  (`batocera-joysticks-hotkeys`, `/userdata/system/configs/hotkeys.keys`).
  Hotkeys copied for the other players into `evmapy/any.keys` do not follow a
  change made here, as with Batocera's ES. HOTKEY + the button given to the
  control center shows the [control center](batocera-control-center.md).
* **GLOBAL HOTKEYS**: the keys of any device; a new one is declared by
  pressing it twice within 4 s (`batocera-hotkeys`).
* **KEYBOARDTOPADS**[^b43-k2p]: the keyboard encoders (JammaSD, I-PAC...), the
  pads they stand for and the key of each input. A key belongs to one input.
  The encoder must be plugged again after a change.
* **TRACKBALLS AND SPINNERS** (from later versions of Batocera): declare a
  device by moving it within 8 s, list them, remove a declared one.

## Batocera bugs fixed there

* Text and device values are quoted for the shell. A hotkey button whose
  name is not made of letters, digits, `_` and `-` is left out.
* Closing PAIR A BLUETOOTH DEVICE MANUALLY left the discovery running: the
  script is interrupted, so its own handler ends it.
* A device announced again, once its name was known, got a second row.
* A pairing thread that could not start ended the program.
* JOYSTICKS HOTKEYS wrote its file at each close, which froze the actions
  shown as DEFAULT; it is written only when a choice changed.
* In the encoder editor, a new key for an input kept the former key as well.
* The trackball menu was rebuilt from a worker thread.

[^b-paths]: Batocera Paths.cpp
[^b-inputconfig]: Batocera InputConfig.cpp (BUTTON_OK, AssignActionButtons)
[^b-guiinputconfig]: Batocera GuiInputConfig.cpp
[^settings-startup]: Batocera settings and startup
[^b-settings]: Batocera Settings.cpp (saveFile)
[^b-systemconf]: Batocera SystemConf.cpp
[^b-locale]: Batocera LocaleES.cpp
[^b-linux]: batocera.linux (emulationstation-standalone, sway-launch, S31emulationstation, /etc/sway/config; read on a Batocera 43.1 installation)
[^b-platform]: Batocera Platform.cpp (ProcessStartInfo::run, processQuitMode)
[^theme-rendering]: Batocera theme dialect: rendering in the core components
[^b-renderer]: Batocera Renderer.cpp (ScreenSettings::fontScale)
[^b-font]: Batocera Font.cpp (Font::get, getFromTheme)
[^b43-viewcontroller]: Batocera 43.1 ViewController.cpp (launch)
[^b43-guimenu]: Batocera 43.1 GuiMenu.cpp (main menu, game, UI, sound, network, updates, system, developer and quit menus)
[^b43-apisystem]: Batocera 43.1 ApiSystem.cpp (the scripts and their arguments)
[^app-collections]: Collections porting notes (collection settings menu)
[^b43-scraperstart]: Batocera 43.1 GuiScraperStart.cpp
[^b43-gamelistoptions]: Batocera 43.1 GuiGamelistOptions.cpp
[^b43-systemview]: Batocera 43.1 SystemView.cpp (getHelpPrompts, input)
[^b43-bios]: Batocera 43.1 GuiBios.cpp
[^b43-store]: Batocera 43.1 GuiBatoceraStore.cpp
[^b43-bezel]: Batocera 43.1 GuiBezelInstaller.cpp
[^b43-installer]: Batocera 43.1 ContentInstaller.cpp
[^b43-update]: Batocera 43.1 GuiUpdate.cpp (GuiUpdate, ThreadedUpdater)
[^b-master-controllers]: Batocera GuiControllersSettings.cpp (master, 2026-12-22)
[^b43-disks]: Batocera 43.1 GuiBackupStart.cpp, GuiBackup.cpp, GuiInstallStart.cpp, GuiInstall.cpp
[^b43-formatter]: Batocera 43.1 ThreadedBluetooth.cpp (ThreadedFormatter)
[^b-storage-manager]: batocera.linux batocera-storage-manager (read on a Batocera 43.1 installation, /usr/bin/batocera-storage-manager)
[^b43-http]: Batocera 43.1 HttpServerThread.cpp (POST /storage/event)
[^b43-window]: Batocera 43.1 Window.cpp (processStorageRequest)
[^b43-renderer]: Batocera 43.1 Renderer_GLES20.cpp (getDriverInformation)
[^b43-filedata]: Batocera 43.1 FileData.cpp (isNetplaySupported, getlaunchCommand)
[^b43-gameoptions]: Batocera 43.1 GuiGameOptions.cpp (START A NETPLAY GAME, padtokey entries)
[^b43-guinetplay]: Batocera 43.1 GuiNetPlay.cpp (the netplay lobby)
[^b43-guinetplaysettings]: Batocera 43.1 GuiNetPlaySettings.cpp
[^b43-relays]: Batocera 43.1 community_relay_servers.xml
[^b43-keyboardmapping]: Batocera 43.1 KeyboardMapping.cpp (KeyMappingFile)
[^b43-filedata-keys]: Batocera 43.1 FileData.cpp (getKeyboardMappingFilePath, hasKeyboardMapping, p2k files)
[^b43-keymappingeditor]: Batocera 43.1 GuiKeyMappingEditor.cpp
[^b43-keyboardlayout]: Batocera 43.1 GuiKeyboardLayout.cpp (key picker)
[^b43-controllers]: Batocera 43.1 GuiControllersSettings.cpp
[^b43-guiwifi]: Batocera 43.1 GuiWifi.cpp
[^bato-menu-703]: Batocera GuiMenu.cpp at 703116c6 (openWifiNetworks, useWifiNetwork)
[^bato-wifi-script]: batocera-wifi
[^b43-threadedbt]: Batocera 43.1 ThreadedBluetooth.cpp
[^b43-btpair]: Batocera 43.1 GuiBluetoothPair.cpp
[^b43-btdevices]: Batocera 43.1 GuiBluetoothDevices.cpp and GuiBluetoothDeviceOptions.cpp
[^b43-k2p]: Batocera 43.1 GuiKeyboardtopads.cpp
