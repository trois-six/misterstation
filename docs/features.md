---
type: Product Specification
title: Features — What MiSTerStation Does
description: The complete feature set MiSTerStation reproduces from EmulationStation, plus the MiSTer FPGA and platform additions, each with its porting status.
tags: [misterstation, features, product]
status: draft
generated: { by: claude-code/claude-opus-5-6, at: 2026-12-25T13:30:00Z }
sources:
  - id: es
    resource: https://github.com/RetroPie/EmulationStation/tree/d9efd746a983a382d9fe031b5336317455dd0d4d
    title: EmulationStation (RetroPie fork)
  - id: roadmap
    resource: /roadmap.md
    title: Roadmap
---

# Features — What MiSTerStation Does

> Part of the [MiSTerStation documentation](index.md).
> See also: [Quickstart](quickstart.md) · [Roadmap](roadmap.md) · [MiSTer FPGA](MISTER.md)

MiSTerStation reproduces every feature of EmulationStation, the RetroPie
fork[^es], screen for screen. The status column says whether the code is
ported (merged, tested) or still to come; the [roadmap](roadmap.md)[^roadmap]
tracks the remaining waves.

# EmulationStation features

| Area | Feature | Status |
|---|---|---|
| Systems | Systems declared in `es_systems.cfg` (paths, extensions, commands, platforms, themes), ROM folders scanned with ES's rules | Ported |
| Systems | System carousel with transitions, quick system select, random system | Ported |
| Game lists | `gamelist.xml` read and updated in place, metadata (name, description, images, video, marquee, rating, dates, developer, publisher, genre, players, favorite, hidden, kid game, play count, last played) | Ported |
| Game lists | Basic, detailed, video and grid views, folders, jump to letter, random game | Ported |
| Sorting and filtering | Every ES sort type and the filter index (genre, players, publisher, rating, favorites, hidden, kid game) | Ported |
| Collections | Automatic (all games, last played, favorites), custom and random collections, bundled custom collections | Ported |
| Themes | ES theme format: views, elements, variables, includes, features, resolution, theme sets, extras | Ported |
| Components | Images (resize, tile, crop, color shift), nine-patch, text, buttons, switches, sliders, help bar, busy indicator | Ported |
| Components | Lists, grids, menus, option lists, text and date editing | Ported |
| Video | Video snaps in game lists and screensaver (libVLC like ES, FFmpeg software decoding on MiSTer, omxplayer on legacy Raspberry Pi) | Ported |
| Video | Builds without a video player show the snapshot in place of each video, as the theme shows it for a game without a video ([notes](porting/core-video.md)) | Ported |
| Video | Batocera's boot video (`--video`) with the subtitle file beside it (`splash.srt`), drawn by libVLC or the FFmpeg player | Ported |
| Menus | Main menu, scraper, sound, UI settings, game collections, other settings, input configuration, quit | Ported |
| Scraping | TheGamesDB and ScreenScraper engines, command-line scraper | Ported |
| Scraping | Single game and batch scraping screens | Ported |
| Metadata | Metadata editor, favorites toggle | Ported |
| UI modes | Full, Kiosk and Kid modes with the passkey sequence | Ported |
| Screensavers | Dim, black, random video, slideshow, with screensaver controls | Ported |
| Input | Keyboard and gamepad configuration in `es_input.cfg`, SDL-compatible numbering and GUIDs, HDMI-CEC remotes | Ported |
| Sound | Theme navigation sounds, system volume | Ported |
| System | Power saver, sleep, `es_settings.cfg`, scripting events, restart/shutdown/reboot | Ported |
| Launching | Emulators through `<command>` with ES's tag expansion, play count and last played updates | Ported |

# MiSTer FPGA

| Feature | Status |
|---|---|
| Draws on the MiSTer Linux framebuffer at an exact integer scale of the video mode | Ported |
| Launches cores through MGL files and `/dev/MiSTer_cmd`, arcade games as `.mra` | Ported |
| Survives Main_MiSTer's restart, waits for the menu core, takes the screen back | Ported |
| `es_systems.cfg` for 195 MiSTer systems, compatible with ES themes ([guide](MISTER.md#es_systemscfg)); its updates without a release ([guide](MISTER.md#systems-catalogue-updates)) | Ported |
| Volume through Main_MiSTer, Linux audio through `/dev/MrAudio` | Ported |
| Game drives: the games of merged USB drives and network shares shown with the SD card's in Main_MiSTer's order, Batocera's GAME DRIVE DETECTED and NEW DRIVE DETECTED prompts, FORMAT & MERGE as exFAT ([notes](porting/mister-game-drives.md)) | Ported |
| The MiSTer's Linux side from SYSTEM SETTINGS: Wi-Fi, Bluetooth pairing, network shares, `MiSTer.ini` video and audio options, updates of the cores, Main_MiSTer and the Linux image ([MiSTer guide](MISTER.md)) | Ported |
| MiSTerStation's menu core: the interface and a video layer composed in the FPGA, videos converted and scaled there, the software path where a theme needs effects the core lacks ([notes](porting/mister-fpga.md)) | Ported, tested on the DE10-Nano |
| The menu core loaded by MiSTerStation when `misterstation-menu.rbf` is installed; 1920x1080 by default with it, 960x540 on the official menu core | Ported, tested on the DE10-Nano |
| Picture on an analog screen through the official menu core, screen rotation and offsets ([guide](MISTER.md#the-analog-output-crt-output)) | Ported, not tested on a real CRT |
| Core builds (nightlies, Dual SDRAM, RetroAchievements...) chosen per system or game ([guide](MISTER.md#core-builds-and-retroachievements)) | Ported |
| Physical discs in an optical drive ([guide](MISTER.md#physical-discs)) | Ported, not tested with a real drive |
| Zips of several games, arcade games without their ROMs hidden (both off by default), personal folders ([guide](MISTER.md#multi-game-zips-and-arcade-roms)) | Ported |
| Artwork and texts from databases on the card ([guide](MISTER.md#scraping-from-local-databases)) | Ported |
| Menu music from internet radios, Audius, Plex and Jellyfin ([guide](MISTER.md#menu-music-from-the-network)) | Ported; radios and Audius tested on the DE10-Nano, not yet a real Plex or Jellyfin server |
| The games of a RomM server ([guide](MISTER.md#romm)) | Ported, tested on the DE10-Nano with a stand-in server |
| Offline updates from the card or a USB drive ([guide](MISTER.md#offline-updates)) | Ported |

# Batocera features

Batocera's EmulationStation features (menus, `batocera.conf`, theme
format extensions, RetroAchievements, web API, downloaders, netplay,
game options...) are listed with their status in the
[Batocera feature list](research/batocera/features.md). Its RomM
integration (the games of a server at home in the lists, downloaded when
launched) is described in [its notes](porting/batocera-romm.md).

# Platforms and rendering

| Feature | Status |
|---|---|
| Software renderer redrawing only what changed, for boards without a GPU | Ported |
| OpenGL 2.1 and OpenGL ES 2.0 renderers through SDL2 | Ported |
| Fixed-function OpenGL 1.4 and OpenGL ES 1.0 renderers (ES's legacy renderers) | Ported |
| Vulkan 1.0 renderer, pixel-equivalent to the others (not in ES) | Ported |
| Linux framebuffer + evdev, SDL2 (window or KMS/DRM), development window | Ported |
| Static ARMv7 binary for the DE10-Nano, test suite run under qemu | Ported |

[^es]: EmulationStation (RetroPie fork)
[^roadmap]: Roadmap
