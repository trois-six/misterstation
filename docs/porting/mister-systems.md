---
type: Porting Notes
title: "The MiSTer systems catalogue: slots, platforms and what is left out"
description: "How the systems of resources/mister/es_systems.cfg are described, how the MGL slot of each file type is checked against the core's CONF_STR and Main_MiSTer's matching, the disk images whose drive is read from the file, the choices made for shared folders, core variants, platforms and scrapers, and the cores the catalogue leaves out and why."
tags: [mister, catalogue, es_systems, mgl, cores, slots, scrapers, platforms]
status: draft
sources:
  - { id: main, resource: "https://github.com/MiSTer-devel/Main_MiSTer/tree/ac2e102990fd4e3df83809565873db2d25037ecf", title: "Main_MiSTer at ac2e102 (menu.cpp: MGL <file> matching; mra_loader.cpp: MGL parse; support/st/st_tos.cpp: tos_mgl_load; user_io.cpp: Archie)" }
  - { id: main-minimig, resource: "https://github.com/MiSTer-devel/Main_MiSTer/commit/aa271e41eb", title: "Main_MiSTer aa271e41eb: MGL files of the Minimig CD32 and CDTV (index 4 and 5)" }
  - { id: main-iigs, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/0d89452/support/iigs/iigs_fmt.cpp", title: "Main_MiSTer iigs_fmt.cpp: the classes of Apple IIgs disk images" }
  - { id: confstr, resource: "https://github.com/MiSTer-devel", title: "The cores' sources (MiSTer-devel/<core>_MiSTer): the CONF_STR of each core's top .sv" }
  - { id: distribution, resource: "https://github.com/MiSTer-devel/Distribution_MiSTer/tree/25d73b7c2293ac93024e431564a8d6cb8225bba0", title: "Distribution_MiSTer db.json: the official cores and games folders" }
  - { id: update-all, resource: "https://github.com/theypsilon/Update_All_MiSTer/blob/69ac49d50eef86cd18910bc189a8b2670c3a003e/src/update_all/databases.py", title: "Update_All databases.py: the databases it offers" }
  - { id: degauss, resource: "https://github.com/giancarloerra/Degauss/tree/761a69f8ee87a66118cdabe4153e9939ecbd6cca", title: "Degauss assets/systems.toml (folders, extensions and core names, facts only)" }
  - { id: zaparoo, resource: "https://github.com/ZaparooProject/zaparoo-core/tree/a44aae19f44e07b25efa83918e550ce57b50526b", title: "Zaparoo Core: mister/catalog/catalog.json (MGL slots) and screenscraper/systems.go (ScreenScraper system ids)" }
  - { id: ngage, resource: "https://github.com/MiSTer-devel/NGage_MiSTer/blob/main/README.md", title: "NGage_MiSTer README (game cards as .mmc images)" }
  - { id: gnw, resource: "https://github.com/MiSTer-devel/GameAndWatch_MiSTer/blob/master/README.md", title: "GameAndWatch_MiSTer README (.gnw packages)" }
---

# Scope

`resources/mister/es_systems.cfg` is the catalogue of the systems
MiSTerStation shows on a MiSTer: 195 systems, the arcade, Main's
favorites and the installed cores among them. It covers the cores of the
official distribution and of Update_All's databases that have a game
library, and the libraries Degauss knows[^distribution][^update-all][^degauss].
The list, with folders and cores, and the attributes of `<mister>` are in
[MiSTerStation on MiSTer](../MISTER.md#es_systemscfg). This document says
how an entry is made and why it is the way it is.

A system is an ordinary ES `<system>` with a `<mister>` child
(`src/app/mister/spec.rs`):

* `<path>` and `folder=`: the games folders. A system shows only when its
  folder exists, so an entry nobody uses costs one `stat` per start;
* `<slot>`: what Main is told for each extension (the MGL `<file>`);
* `<core>`: another core running the same games, offered in CORE VERSION;
* `<platform>`: what the scrapers ask for;
* `<theme>`: the theme's folder;
* the manufacturer, year and hardware type come from
  `resources/systems.tsv`, by system name.

How the catalogue is updated without a release:
[MiSTer notes](mister.md#catalogue-updates-without-a-release).

# How a slot is checked

An MGL gives Main a file with a `type` (`f`: load, `s`: mount) and an
`index`. Main has no table of its own for them: while it draws the core's
menu, it compares them with each entry of the core's configuration string,
`CONF_STR` (`MENU_GENERIC_MAIN1` in `menu.cpp`)[^main]:

* only `F` and `S` entries count, after their conditions (`H`, `D`) and
  their page (`P1`...), all pages taken together;
* the entry's index is the digit after `F`, `S`, `FS`, `FC` or `SC`; an
  entry with no digit has index 0;
* when several entries match, the **last** one wins;
* when none matches, nothing is loaded since Main 20261203. Older versions
  took the first entry, which hid wrong indexes.

So each slot of the catalogue carries the exact digit of the core's
`CONF_STR`[^confstr], which every version of Main accepts. When Degauss's
or Zaparoo's tables disagree with the `CONF_STR`[^degauss][^zaparoo], the
`CONF_STR` wins. For the few cores without public source (Tandy 1000,
Memotech MTX, the MiSTer Frontier ports, MegaVGMDrive), the slot is the
one both tables agree on.

Users keep their own `es_systems.cfg`, and files made from earlier
catalogues hold indexes that only worked by the "first entry" rule.
`spec::CORRECTED_SLOTS` reads those as the right ones, for the 15 cores
concerned.

## Slots that are not the obvious ones

| System | Slot | Why |
|---|---|---|
| `colecovision` | `f0` of the ColecoAdam core | the ColecoVision core has two loaders without a digit, so an MGL always reaches the last one, for SG-1000 games. Cartridges run in the Adam core, which has the BIOS built in; it must be installed. `.sg` files stay on the ColecoVision core |
| `pcfx` | discs in `s0` | `s2` is the FX-BMP memory card |
| `macintosh` | floppies in `s2` | `f1` loads a ROM |
| `vic20` | disks in `s1` | |
| `cdimono1` | discs in `s0` | |
| `atarist` | `s0` floppy A, `s2` hard disk | Main has its own loader (`tos_mgl_load`: `s0`/`s1` floppies, `s2`/`s3` ACSI disks, `f2` cartridge, `f0` TOS)[^main] |
| `amiga`, `amigacd32` | `f0`, `s4` | Main has its own loader for the Minimig: below 4 a floppy, 4 a CD32 disc, 5 a CDTV disc[^main-minimig] |

## Delays and resets

`delay` is the time Main waits before it loads the file: 1 to 3 seconds,
enough for the core to start. A core whose machine only looks at its drive
at power-on also gets a `<reset>` after the file: the Sharp X1, MZ-2500,
Sony SMC-777 and Basic Master Level 3 (their disks), the hard disk of the
PC/AT 286, and the Atari Jaguar.

# Drives told by the image

Two cores have drives that share extensions: a `.dsk` of the Apple Lisa is
a floppy or a hard disk, a `.po`, `.2mg` or `.dsk` of the Apple IIgs may
be a 5.25" disk, a 3.5" disk or a hard disk. In Main's menu the user
chooses the drive, and Main refuses an IIgs image mounted in a drive of
another kind[^main-iigs]. An extension alone cannot decide.

`mister::disk_layout` looks at the image when such a game starts (its size
and its first 84 bytes: `WOZ`, `2IMG` and DiskCopy 4.2 headers) and picks
the drive:

| Core | Hard disk | 3.5" | 5.25" |
|---|---|---|---|
| `Apple-Lisa` | `s0` | `s1` | |
| `Apple-IIgs` | `s0` | `s2` | `s3` |

An image it does not recognize keeps the catalogue's slot, and so does a
slot naming another drive (a user's own file). The rule is in the program
rather than in the catalogue, so it also serves an older
`es_systems.cfg`.

# Choices

* **One system per kind of game, not per core.** Game Boy and Game Boy
  Color, or Master System and Game Gear, are separate systems on one core
  and often one folder. `setname` gives the second one its own settings in
  Main.
* **Two-player cores** (Game Gear, Game Boy, GBA) are systems of their
  own, because they have their own games folders; they use the one-player
  platform and theme. The Lynx's has no folder of its own, so it is a
  `<core>` of the Lynx.
* **Game & Watch is two systems**, `gameandwatch` (`.bin`) and `gnw`
  (`.gnw` packages[^gnw]): two cores, two folders, and a system has one
  `<path>`.
* **Music** (`nesmusic`, `snesmusic`, `vgmplay`) has the platform
  `ignore`: nothing to scrape.
* **Extensions left out on purpose**: `.vhd` of the N-Gage (the drives of
  its firmware, the games being `.mmc` cards[^ngage]); `.bin` of the
  Macintosh family and the FM Towns (the tracks of a CD, already listed by
  its `.cue`); `.stc` of the Atari ST (a cartridge is seen only at the next
  reset). Archives are listed only by the systems that can load or unpack
  them ([archived games](mister-unpack.md)). Satellaview `.bs` files are
  in `snes`.
* **Neo Geo Pocket** uses the official NGPC core and its `NGPC` folder;
  jotego's builds are `<core>`s.
* **Power Macintosh 7300** exists as two files, at 100 and 70 MHz: the
  70 MHz one is a `<core>`.
* **`alias="LISA"`**: the Lisa's games folder has two names in use.
* **Workstations** (Sun, HP, SGI, NeXT, RS/6000, AlphaStation) list disk
  and CD images: a "game" is an installed system.

# What is left out

| Core | Why |
|---|---|
| Acorn Archimedes | Main ignores the files of an MGL for this core[^main] |
| Ondra SPO 186 | no loader in its menu |
| Commodore CDTV | needs a CDTV preset saved in the core by the user |
| FM-8, and the PCjr and Tandy modes of the PCXT core | need a given build or preset of a core; the PCjr and Tandy 1000 have cores of their own, which are used |
| Cray X-MP, Groovy | no game files: the first's disk images are not programs one picks, the second shows an emulator running on a PC |
| AY-3-8500, VT52, Chess, Donut, Flappy Bird, Game of Life, Slug Cross, Epoch Galaxy II, Tomy Scramble, GBMidi, GenMidi, InputTest, ADCTest, MiSTerLaggy, memtest | no game library: the core is the game, or a tool |
| the ARM ports of Update_All's MultiDatabases (Diablo, Quake, Duke Nukem 3D, Sonic Mania...) | programs with data of their own, started as cores: an MGL gives them no file |
| Y/C, LLAPI and Dual SDRAM builds | not systems: other builds of a system's core, found and offered in CORE VERSION ([core builds](mister-core-variants.md)) |

A core that is not in the catalogue can still be started from the MiSTer
Cores system, which lists every installed core
([cores and MGL files](mister-mgl.md)). Arcade cores (jotego's, the
Coin-Op Collection...) come with `.mra` files, listed by `arcade`.

# Platforms, scrapers and themes

* ES's and Batocera's platform names are used wherever they exist. The
  machines neither knows have names of ours, in
  `platform_id::MISTERSTATION_NAMES`: MAME's short names where there is
  one (`jupace`, `mz2500`, `cgenie`...). `cdimono1` and `sv328` are aliases
  of known platforms.
* A machine with no database of its own uses its closest relative: the
  SC-3000 is scraped as an SG-1000, the Macintosh models as `macintosh`.
* On a MiSTer, ScreenScraper uses Batocera's list of its systems, which
  knows many more machines than ES's. Twelve of our own platforms have a
  ScreenScraper system too, added to both lists: `mc10`, `cgenie`,
  `exl100`, `jupace`, `laser310`, `p2000t`, `mz2500`, `sordm5`, `vg5000`,
  `myvision`, `pocketchallengev2` and `tamagotchi`.
* `<theme>` is Batocera's folder name when it has one, else the system's
  name.

# Checks

`catalogue::validate` checks a whole file: unique names, ES's required
elements, known platforms, a slot for every extension, indexes of one
digit, delays of 1 to 3 seconds, cores in the distributions' folders, and
one system listing the archives of a shared folder. The same function
guards a catalogue before it is installed on the MiSTer. The tests run it
on the shipped file (`shipped_es_systems_cfg_is_valid` and
`shipped_zips_are_listed_by_one_system_per_folder` in `spec.rs`), and
those of `platform_id.rs` check the names.

They cannot check an index against a core: a new or changed slot is read
in the core's `CONF_STR`, then tried on a MiSTer with an MGL.

[^main]: Main_MiSTer at ac2e102
[^main-minimig]: Main_MiSTer aa271e41eb
[^main-iigs]: Main_MiSTer iigs_fmt.cpp
[^confstr]: The cores' sources
[^distribution]: Distribution_MiSTer db.json
[^update-all]: Update_All databases.py
[^degauss]: Degauss assets/systems.toml
[^zaparoo]: Zaparoo Core
[^ngage]: NGage_MiSTer README
[^gnw]: GameAndWatch_MiSTer README
