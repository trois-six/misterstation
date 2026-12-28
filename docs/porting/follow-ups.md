---
type: Reference
title: Known limits
description: What MiSTerStation does not do, or does differently from EmulationStation and Batocera without meaning to, by subject.
tags: [porting, limits, deviations]
status: stable
sources:
  - id: theme-rendering
    resource: /porting/batocera-theme-rendering.md
    title: "Batocera theme dialect: rendering in the core components"
  - id: retroachievements
    resource: /porting/batocera-retroachievements.md
    title: Batocera RetroAchievements
---

# Known limits

What is missing or not right yet. The *deliberate* differences are in each
subject's own page, under "Deliberate differences". The plans are in the
[roadmap](../roadmap.md).

# Themes

* Theme GLSL files and the video shaders `crt` and `blur` are not drawn.
  The `shadow` shader has hard edges, the `border` shader square
  corners[^theme-rendering].
* The menu and screen shaders `crt`, `pixelate` and the region blurs are not
  drawn. The blur behind a menu is an approximation by box blurs.
* `resources/` folders inside a theme are ignored, including the glyph
  pictures of `resources/fontoverrides` (the favorite star of carbon,
  ckau-book and knulli).
* `{global:cheevos}` is always false and `{global:cheevosUser}` always empty
  in a theme's expressions.
* `systemInfoCountOnly` is accepted and has no effect, and the system
  view's text has one form for all systems, where Batocera has variants
  for collections and for entries that are not games.
* `systemInfoDelay`, `animateSelection` and `logoBackgroundImage` are
  accepted and have no effect either. The storyboards of the events `open`,
  `staticImage`, `activateNext`, `activatePrev`, `deactivateNext` and
  `deactivatePrev` are never played
  ([theme format](batocera-theme-format.md)).
* The splash screen ignores the `SplashScreenProgress` setting, and of
  `splash.xml` the text glow, rounded corners, linear smoothing and
  `{game:...}` values.
* Outside a Batocera installation the theme selector lists only ES's two
  theme folders, whatever `emulationstation.ini` says.
* Outside a Batocera installation `FontScale` has no effect, and MENU FONT
  SCALE, THEME FONT SCALE, FULL SCREEN MENUS and FORCE SMALL SCREEN THEMING
  are not in the developer menu.
* The game grid's `imageSource` knows `image`, `marquee` and `thumbnail`:
  `fanart`, `titleshot`, `boxart`, `cartridge`, `mix` and `marqueeortext` show
  the thumbnail.
* Bindings on the children of the default `gridtile` and the `<shader>` of a
  `:selected` tile's image are not applied. An `.m3u` entry that is an
  animation shows its first frame.
* A theme's `batteryIcon` without pictures shows nothing: there are no default
  ones.
* Large animated GIFs play slower than their own speed on a DE10-Nano.
* Small differences seen against Batocera: an extra column of logos at the
  right of ckau-book's system view; the logo size and side panels of
  art-book-next's; the header picture of NeoGeo's; the place of the label
  in the tiles of carbon's grid; how soon a long name scrolls in a list; the
  height of knulli's selection bar.
* RetroPie themes with `PreloadUI` off: pictures that share a file can be
  a pixel larger or smaller than in ES, because the views are made in
  another order.

# Performance

* Hypermax-Plus-PixN's system view never rests: 38 animations repeat forever
  and its video is turned, which the FPGA's video layer cannot show. It
  runs at 20 to 25 frames a second on a DE10-Nano. The theme's "Animation
  off" option stops it.
* Inside a light gun's border, camera pages are not used and the commands
  hidden by a full-screen picture are still drawn.
* On a still screen the main loop wakes at the refresh rate to update the
  components, though it draws nothing.
* Loading a library on several threads keeps several gamelists in memory at
  once: with 8,050 games, 8 to 10 MB above the loading on one thread.
* Fonts over 512 KB and PDFs over 16 MB are read through a memory mapping:
  a file cut short, or a drive pulled out while one is shown, ends the
  program.

# Menus and game lists

* The LANGUAGE and REGION filters see only what the gamelist says.
  Batocera also finds them in the file name; here REDETECT does.
* CLEAN GAMELISTS and RESET GAMELISTS USAGE DATA also work on hidden
  systems.
* A game's metadata can be edited while a scraper runs in the background;
  Batocera refuses it.
* The results of a manual search on several scrapers do not show which media
  each one has, nor which one failed.
* The archives of Lutro, Atomiswave and Naomi games are hashed by their
  content, where Batocera hashes the archive.
* With SHOW MULTI-GAME ZIPS AS FOLDERS, a game inside a zip has no
  RetroAchievements hash and cannot be deleted from the menu, and the
  per-game options set on a zip of one game do not follow to its game.
* A GIF that must be resized cannot be scraped: its download fails, as in ES.
* The command line scraper (`--scrape`) asks its questions and scrapes
  nothing, as in ES.
* The ANTI-ALIASING setting is saved and has no effect.
* HIDE WHEN RUNNING A GAME removes the launch screen only: the window is
  still closed and opened again at each launch.
* French is the only complete translation. German, Spanish, Italian,
  Portuguese (Brazil and Portugal), Japanese, Korean, Simplified Chinese and
  Russian lack about 600 of some 2,660 messages, and the 25 others more than
  half: these show in English.
* Some texts stay in English: a collection's generated description, the
  loading screen's two messages and the names of the file tags. Some others
  are translated in French only: the MiSTer's clock, network share,
  Bluetooth pairing and controller screens.

# Input

* Steering wheels are recognized through udev's `ID_INPUT_WHEEL`, which
  Batocera sets: there are none on a MiSTer or on a plain Raspberry Pi OS.
* The driver of an arcade encoder decides how often a pad is read (10 ms for
  a DragonRise). `u-boot.txt` can force 1 ms; no menu does it.
* Classic `/dev/input/js*` joysticks, Steam controllers and rumble are not
  supported by the native input ([backend notes](backend-native.md)).
* Outside a Batocera installation, the second device of an OpenFIRE, Fusion
  Piggie, Retro Shooter or X-Gunner light gun is still seen as a gamepad, a
  Wiimote or a Steam Deck trackpad is not a light gun in the menus, and the
  GunCon 3 and the Retro Shooter are not calibrated.
* The buttons that a light gun other than the Sinden sends as keyboard keys
  act as keys, not as its Start or Select.
* The order of the guns in LIGHTGUNS does not reach the Sinden driver, whose
  settings for a second gun follow its own numbering.

# Sound and video

* Opus files and tracker modules (`.mod`, `.xm`, `.s3m`, `.it`) are listed as
  music and skipped.
* Radio stations that offer only HLS or MP4 streams are not listed.
* With the libVLC player, and for the screen reader's speech, the sound uses
  an output of its own: on an ALSA device without a sound server it cannot
  play together with the music.
* The FFmpeg player reads only SubRip (`.srt`) subtitles, and draws them
  without styles.
* The screen reader opens its output at 22,050 Hz: a voice made at 16 kHz
  (MBROLA) plays too fast.
* omxplayer, on the old Raspberry Pi systems, places its video on the whole
  screen even inside a light gun's border.

# On a MiSTer

* An update of MiSTerStation itself is announced. It is downloaded only on a
  card that holds `downloader_misterstation.ini`; otherwise the release is
  installed from files, or with START LOCAL MEDIA UPDATE, and files that it
  no longer has stay in `resources/`.
* The BIOS check does not know the cores that only keep a file chosen in their
  own menu (Super Game Boy, PCXT, Tandy 1000, MSX...), nor whether a file is the
  right one ([notes](mister-bios.md#left-out)).
* A backup of the user's data is restored by hand, with a computer.
* There is no plane mode. The network screen shows the addresses, not whether
  the internet answers. The information screen has no warning when space is
  low.
* Loading a save state at launch presses each core's own keys after a delay.
  A slow card can make it miss.
* The menu for an arcade game's buttons shows the `.mra`'s own; it does not
  write a different set for one core.
* Game drives: the gamelist is recovered after a crash on the SD card only;
  drives set to be ignored forever are not listed; FORMAT & MERGE makes one
  partition of 2 TiB at most.
* A zip or an `.mra` replaced by another file of the same name is seen at
  the next UPDATE GAMELISTS, not at the next start.
* Cores installed by the Downloader or Update_All scripts are not in
  INSTALLED BY THE UPDATES.
* The arcade games of a RomM server are not listed: it has the ROM sets, not
  the `.mra` files the cores need.
* WEP and enterprise Wi-Fi networks are listed but cannot be joined.
* The firewall set up by MiSTer's scripts is not restored after a Linux
  update; the security page shows it.
* Reinstalling the same Linux release is not seen as an update: the settings
  kept for updates are not applied again.
* Physical discs: the subchannel is not read (no CD+G graphics), a disc of
  several sessions is read as one, and a game on several discs cannot change
  disc.
* Light guns: the button maps are not written for GUN4IR, OpenFIRE and
  Blamcon guns, nor for a GunCon behind a RetroZord or Reflex Adapt adapter:
  their buttons are defined once in Main's menu. The `_m` maps and
  `controller_unique_mapping` of `MiSTer.ini` are not handled for guns.
* A game in a 7z archive cannot be the game started at boot.
* The on-screen keyboard's Japanese and Korean keys show empty boxes: their
  font is not on MiSTer's Linux.
* The first start of a video reduced by more than two shows black lines for
  a few frames.
* The analog output for a CRT stays with the official menu core: no FPGA
  composition there ([CRT notes](mister-crt.md)). Scrolling can tear on a
  CRT, and there is no 480i.

# On a Batocera installation

* The list of Wine runners holds what `es_features.cfg` names, not what the
  system reports.
* The game lists are not reloaded after a game installed from
  `windows_installers`.
* RomM's save sync does not cover the memory cards and save folders of the
  standalone emulators (PCSX2, Dolphin, PPSSPP, RPCS3...). The PlayStation 3
  packages and Switch updates of a RomM server are not installed.

# Web API

* On a computer with several users, any local user can drive the frontend
  through the web API once it is on.

# RetroAchievements

These have no hash, so no achievement is found[^retroachievements]: Atari
Jaguar CD as CHD, encrypted 3DS programs, GameCube and Wii games in RVZ,
WIA, GCZ or WBFS.

[^theme-rendering]: Batocera theme dialect: rendering in the core components
[^retroachievements]: Batocera RetroAchievements
