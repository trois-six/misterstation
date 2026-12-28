---
type: Product Specification
title: Features
description: Everything MiSTerStation does, by subject, and what is specific to a MiSTer, to a Batocera installation or to a PC and a Raspberry Pi.
tags: [misterstation, features, product]
status: draft
sources:
  - { id: mister, resource: /MISTER.md, title: "MiSTerStation on MiSTer FPGA" }
---

# Features

> Part of the [MiSTerStation documentation](index.md).
> See also: [Installing on a MiSTer](install-mister.md) · [Quickstart](quickstart.md) · [MiSTer FPGA](MISTER.md)

MiSTerStation shows your games, launches them and manages everything
around them, from the couch, with a pad. It runs on a MiSTer FPGA, in
place of EmulationStation on RetroPie or on Batocera, and on a PC.

# Your games

* One entry per system, in a carousel, with its artwork, its number of
  games; a search and a quick select from there.
* Game lists as text, details, video, grid or carousel, as the theme
  offers them; the view and the grid's size can be chosen per system.
* For each game: name, description, picture, video, logo, box, manual,
  map, rating, dates, developer, publisher, genres, players, languages
  and regions, play count, time played, your own tags (finished, in
  progress, dropped...).
* Folders shown, flattened, or only when they hold several games; a
  folder previews what it contains.
* Region flags, favorite stars and other icons beside the names; file
  names instead of titles if you prefer.
* Multi-disc games shown as one game.
* The versions of a game (regions, revisions, arcade clones) shown as one
  entry if you like: choose the one launched by default, or be asked each
  time.
* Hidden games, hidden systems, hidden file extensions.
* Several systems grouped under one, by brand or as you like.

# Finding a game

* Jump to a letter, random game, random system.
* Search in a list or in the whole library, tolerant to accents, and
  "find similar games".
* Filters: genre, players, family, publisher, developer, rating, year,
  language, region, tag, favorites, already played, with achievements,
  missing artwork, light gun or wheel games...
* Sorting by name, rating, date, players, time played, system, release
  year, file date and more, remembered per system; favorites first;
  folders first.

# Collections

* Automatic ones: all games, favorites, last played, never played, two
  and four players, arcade, vertical games, games with achievements, one
  per genre, one per arcade board.
* Your own, filled by hand from the game menu.
* Dynamic ones: a saved filter that stays up to date.
* Systems and collections sorted by name, brand or hardware, grouped or
  not.

# Themes

* RetroPie's EmulationStation themes and Batocera's themes, with their
  animations, videos, variants, colour schemes and options.
* Themes downloaded, updated and removed from the menu, or copied to the
  themes folder.
* Transitions, launch effects, splash screens, on-screen clock,
  controller activity and battery.

# Artwork and information

* Scrapers: ScreenScraper, TheGamesDB, ArcadeDB, HfsDB, IGDB, Libretro,
  and on a MiSTer the game artwork databases kept on the card, with no
  network.
* One game or the whole library, in the background, with the media you
  choose: screenshot, title, box, logo, video, fan art, bezel, map,
  manual.
* Your own texts, favorites and play statistics are kept.
* Local pictures and videos beside the games are picked up without
  scraping.
* Metadata edited game by game; game lists checked, cleaned and backed
  up.

# Playing

* The emulator or the core chosen per system and per game, with its
  options (picture ratio, filters, shaders, latency, bezels...).
* Save states listed with their picture and date, a game launched from
  one of them.
* RetroAchievements: your profile, the achievements of each game, which
  games have some.
* Netplay: a lobby of the open games, hosting and joining (with
  RetroArch).
* Pictures, maps and comics (CBZ) on screen, full-screen videos; PDF
  manuals too, except on a MiSTer.
* A game launched at start-up.

# Controllers

* Keyboards, pads, joysticks, mice, touch screens, HDMI-CEC remotes.
* Known pads work at once; the others are configured on screen, button by
  button.
* Which pad is player 1 to 8, notifications when one is plugged or
  removed, OK and back swapped if you like.
* Light guns, Sinden included, with their border, calibration options and
  recoil.
* An on-screen keyboard.

# Sound and screensaver

* Background music from your files or the theme's, with the title shown.
* Internet radios, Audius, your Plex or your Jellyfin server.
* Theme sounds, volume from the pad, videos with their sound or muted.
* Screensavers: dim, black, slideshow, random videos with the game's
  name, launched from there with a button.

# From another device

* A web page on your phone or computer: browse and search the library,
  launch, edit collections, scrape, use it as a remote control. It is off
  until you turn it on, and asks for a token on the network.
* The same web API as Batocera's, for the tools that use it.
* Games of a [RomM](https://romm.app) server at home shown in the lists
  and downloaded when you launch them.
* NFC tags written for Zaparoo.
* Your scripts run on events: a game selected, started, ended...

# For everyone

* 35 languages, right-to-left ones included.
* A screen reader (with espeak-ng).
* Kiosk and kid modes, unlocked by a sequence of buttons.

# On a MiSTer

Details are in [MiSTerStation on MiSTer FPGA](MISTER.md)[^mister].

* 195 systems ready to use: consoles, computers, arcade, handhelds; new
  ones arrive as a small file, without a new version of the program.
* Games started as FPGA cores; MiSTerStation comes back when you leave
  the game.
* The builds of a core side by side: stable, unstable, Dual SDRAM, Y/C,
  RetroAchievements, chosen per system or per game.
* Your own MGL files and Main_MiSTer's favorites, shared both ways.
* Games read inside zips; zips of several games opened as folders; 7z and
  zipped discs unpacked when needed.
* Arcade games whose ROMs are missing can be hidden.
* Personal folders: games of any system, together, in your order.
* Real discs in a USB optical drive, played or copied to the library.
* Games on the card, on USB drives and on network shares, in one library.
* A menu core of its own that lets the FPGA draw the interface at
  1920x1080 and play the videos; without it, MiSTerStation draws alone.
* Rotated screens, and an analog 15 kHz screen.
* The MiSTer's settings, without its menu or its scripts: Wi-Fi, network,
  Bluetooth, controller maps, `MiSTer.ini` profiles, video and audio,
  services and passwords, storage, clock.
* Updates of the cores, of Main_MiSTer and of the Linux system, from the
  network or from files copied to the card, and what changed in each
  core.
* Your saves, settings and game lists backed up to a USB drive or a network
  share.
* The BIOS files your systems miss, and a warning before a game that cannot
  start without one.
* A support file with the logs and the settings, without your passwords, to
  attach to a bug report.
* Installing, configuring and playing work without any network.

# On a Batocera installation

MiSTerStation takes the place of the system's frontend:

* it reads and writes `batocera.conf` and follows Batocera's menus,
  buttons, hotkeys and folders;
* its emulators, their options, bezels, shaders and pad profiles;
* its control center, over the interface and over a running game;
* its system screens: network, Bluetooth, storage, sound and video
  output, updates, services, backup, BIOS check, support file, content
  downloader;
* RomM saves synchronized with the server.

# In place of EmulationStation

* The same files (`es_systems.cfg`, `es_settings.cfg`, `es_input.cfg`,
  `gamelist.xml`, collections, themes), command line and launch commands
  as RetroPie's EmulationStation: nothing to convert, in either
  direction.
* Settings, scraping and controller configuration work the same way.

# Fast and light

* Made for the MiSTer's two 800 MHz cores and 500 MB of memory.
* A software renderer that needs no GPU and redraws only what changes;
  OpenGL, OpenGL ES and Vulkan where there is one.
* A feature you do not use costs nothing: nothing loaded, nothing polled.
* A large library is indexed, so that the next starts are quick.

[^mister]: MiSTerStation on MiSTer FPGA
