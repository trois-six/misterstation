---
type: Research
title: "MiSTer system libraries: MiSTerStation's catalogue against Degauss and the MiSTer distributions"
description: "The diff between the systems MiSTerStation's MiSTer catalogue (resources/mister/es_systems.cfg) knew on 2026-12-18 and the libraries Degauss (1.3.4, then 1.3.6) and the MiSTer distributions (Distribution_MiSTer, Update_All's databases) offer, how each core's MGL parameters were checked against its CONF_STR and Main_MiSTer's matching, the 95 systems added and 17 corrected, what was left out and why, the platform names and scraper ids, the costs, and how the catalogue could be updated without a release."
tags: [research, mister, catalogue, es_systems, mgl, cores, degauss, update_all, scrapers, platforms]
status: draft
generated: { by: claude-code/claude-opus-5-6, at: 2026-12-25T10:30:00Z }
sources:
  - { id: degauss, resource: "https://github.com/giancarloerra/Degauss/tree/761a69f8ee87a66118cdabe4153e9939ecbd6cca", title: "Degauss at 761a69f (v1.3.4: assets/systems.toml, catalogue/revision.json, docs/catalogue-revisions.md, README.md); PolyForm Noncommercial, facts only (folders, extensions, core names), no code copied" }
  - { id: degauss-136, resource: "https://github.com/giancarloerra/Degauss/releases/tag/v1.3.6", title: "Degauss 1.3.5 and 1.3.6 (release notes, assets/systems.toml); facts only" }
  - { id: pcat, resource: "https://github.com/MiSTer-devel/PCAT-286_MiSTer", title: "PCAT-286_MiSTer (CONF_STR and README, 2026-12)" }
  - { id: lisa, resource: "https://github.com/MiSTer-devel/Apple-Lisa_MiSTer", title: "Apple-Lisa_MiSTer (CONF_STR, DISKS.md, 2026-12)" }
  - { id: iigs, resource: "https://github.com/MiSTer-devel/Apple-IIgs_MiSTer", title: "Apple-IIgs_MiSTer (CONF_STR, 2026-12-18)" }
  - { id: main-iigs, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/0d89452/support/iigs/iigs_fmt.cpp", title: "Main_MiSTer at 0d89452: iigs_fmt.cpp, the classes of Apple IIgs disk images" }
  - { id: macppc, resource: "https://github.com/MiSTer-devel/MacPPC7300_MiSTer", title: "MacPPC7300_MiSTer (CONF_STR, the 70 and 100 MHz builds)" }
  - { id: distribution, resource: "https://github.com/MiSTer-devel/Distribution_MiSTer/tree/25d73b7c2293ac93024e431564a8d6cb8225bba0", title: "Distribution_MiSTer db.json at 25d73b7 (2026-12-18): the official cores, games folders and docs" }
  - { id: update-all, resource: "https://github.com/theypsilon/Update_All_MiSTer/blob/69ac49d50eef86cd18910bc189a8b2670c3a003e/src/update_all/databases.py", title: "Update_All at 69ac49d: the databases it offers (jtcores, Coin-Op Collection, LLAPI, Y/C, Dual SDRAM, alt-cores, MiSTer Frontier, MultiDatabases...)" }
  - { id: confstr, resource: "https://github.com/MiSTer-devel", title: "The cores' sources (MiSTer-devel/<core>_MiSTer, default branches of 2026-12-18): the CONF_STR of each core's top .sv" }
  - { id: main, resource: "https://github.com/MiSTer-devel/Main_MiSTer/tree/ac2e102990fd4e3df83809565873db2d25037ecf", title: "Main_MiSTer at ac2e102 (menu.cpp: MGL <file> matching; support/arcade/mra_loader.cpp: MGL parse; support/st/st_tos.cpp: tos_mgl_load; user_io.cpp: Archie)" }
  - { id: main-minimig, resource: "https://github.com/MiSTer-devel/Main_MiSTer/commit/aa271e41eb", title: "Main_MiSTer aa271e41eb (2026-09-23): Minimig CD32 and CDTV MGL file handling (index 4, 5)" }
  - { id: zaparoo, resource: "https://github.com/ZaparooProject/zaparoo-core/tree/a44aae19f44e07b25efa83918e550ce57b50526b", title: "Zaparoo Core at a44aae1: mister/catalog/catalog.json (MGL slots), pkg/database/scraper/screenscraper/systems.go (ScreenScraper system ids)" }
  - { id: ngage, resource: "https://github.com/MiSTer-devel/NGage_MiSTer/blob/main/README.md", title: "NGage_MiSTer README (game cards as .mmc images, boot ROMs)" }
  - { id: gnw, resource: "https://github.com/MiSTer-devel/GameAndWatch_MiSTer/blob/master/README.md", title: "GameAndWatch_MiSTer README (.gnw packages)" }
  - { id: board, resource: "ssh mister (DE10-Nano, read-only, 2026-12-18)", title: "The owner's DE10-Nano: /media/fat/_* core folders, /media/fat/games, downloader.ini" }
---

# MiSTer system libraries

## Summary

On 2026-12-18 MiSTerStation's MiSTer catalogue (`resources/mister/es_systems.cfg`)
had 99 systems; Degauss 1.3.4 knows 192 system libraries[^degauss] and
the official distribution installs 187 non-arcade cores and 182 games
folders[^distribution]. The catalogue then had **194 systems** (195 since
2026-12-25, see [Degauss 1.3.5 and 1.3.6](#degauss-135-and-136)): 95 added
(75 computers, 17 consoles and handhelds, 3 engines and music players),
17 existing ones corrected. 71 platform names were added for the
machines no frontend names, 12 of them with a ScreenScraper system. Every
new system appears only when its games folder exists, as before.

Not added (details below): the cores with no game library (utilities,
single-game LCD handhelds, terminals, test patterns), the Acorn
Archimedes (Main ignores an MGL's files for it), the Ondra SPO 186 (no
OSD loader), the Commodore CDTV (needs a saved CDTV preset), Groovy (not
games), the compatible-core variants that need a core build Degauss
pins (FM-8, PCjr and Tandy on the PCXT core), and "hide arcade games
without ROMs".

## Where the catalogue lives

A MiSTer system is an ordinary ES `<system>` with a `<mister>` child
(`src/app/mister/spec.rs`): the core (`rbf`, relative to `/media/fat`,
no date), the games folder names (`folder=`, also searched on merged
drives and shares), the MGL `<file>` parameters per extension (`<slot
ext type index delay>`, optional `reset_delay`/`reset_hold`, `rbf`,
`setname`), other cores running the same games (`<core>`, offered in
CORE VERSION) and MGL options. `<platform>` drives the scrapers,
`<theme>` the theme folder, and `resources/systems.tsv` the
manufacturer, year and hardware type of each system name. The file is
copied to `~/.emulationstation/es_systems.cfg` by the installer and the
updater (`mister::system::update::release`); a user's own file is kept.

## How the MGL parameters were checked

Main matches an MGL `<file type index>` against the core's `CONF_STR`
while it draws the core's menu (`menu.cpp`, `MENU_GENERIC_MAIN1`)[^main]:
an `F` or `S` entry (after its `H`/`D` hide/disable prefixes and its
`P` page prefix: pages are flattened while an MGL runs) whose type
matches and whose digit after `F`/`S`, `FS`, `FC` or `SC` equals
`index` (no digit is `0`). Two quirks follow, kept by the catalogue:

* **The last match wins.** A core with two unnumbered `F,` entries (the
  ColecoVision's cartridges and SG-1000, the Aquarius's cartridge and
  tape) has both at index 0, and `index="0"` reaches the second one.
* **No match fell back to the first entry** until Main 20261203
  (cdae0f9, 2026-12-02): `submenu` was cleared to 0, so the "F/S option
  not found" test never fired and the menu's first entry was taken. It is
  now -1, and an index that matches nothing loads nothing. The catalogue
  kept such indices at first (the NES's `f1` for `FS,NESFDSNSF`, the Game
  Boy Advance, the Lynx...); since revision 2 every slot has the exact
  digit, and those of the earlier files are corrected as they are read
  ([notes](../porting/mister.md)). The ColecoVision's cartridges, the
  first of two `F,` entries, are out of reach with that Main: they are
  loaded by the Adam core.

The `CONF_STR` of each core was read from its MiSTer-devel repository
(the default branch of 2026-12-18)[^confstr]; Degauss's table[^degauss]
and Zaparoo's catalogue[^zaparoo] were compared with it. Where they
disagree the `CONF_STR` wins (Apogee, Arcadia-style unnumbered loaders:
index 0; IQ 151's floppy A is `S1`; the Apple I's cassette entry is
commented out, its text loader is the only `F`); where the `CONF_STR`
was not available (Tandy 1000, Memotech MTX, the MiSTer Frontier ports,
MegaVGMDrive) Degauss's and Zaparoo's agreement was taken. Delays and
`<reset>`s come from Degauss where it tested them (2 seconds and a reset
after the Sharp X1, MZ-2500, Sony SMC-777 and Basic Master Level 3
disks). Cores Main drives itself: the Atari ST (`tos_mgl_load`: `s0`/`s1`
floppies, `s2`/`s3` ACSI, `f2` cartridge, `f0` TOS), the Minimig
(`index` < 4 a floppy, 4 the CD32 drive, 5 the CDTV drive since
aa271e41eb[^main-minimig]) and the Archimedes (MGL files ignored).

A check script reproducing Main's matching was run on the whole
catalogue against the fetched `CONF_STR`s; the test
`spec::tests::shipped_es_systems_cfg_is_valid` (through
`catalogue::validate`, since 2026-12-18) keeps the table within what
Main can match (one-digit indices, delays of 1 to 3 seconds, cores
under the distributions' folders, known platforms, no extension claimed
twice in a system).

## Systems added

Platform ids in parentheses are ScreenScraper's; "(Batocera)" ones are
in Batocera's map only (used on a Batocera installation; on MiSTer ES's
map applies, see "Scrapers"). The last column names Degauss's entry
for the same core.

| System (`<name>`) | Machine | Games folder | Core | MGL slots (type, index, delay) | Platform (ScreenScraper id) | Theme | Degauss |
|---|---|---|---|---|---|---|---|
| `gamegear2players` | Sega Game Gear (2 players) | `GameGear2P` | `GameGear2P` | `.gg` f2 d1 | `gamegear` (21) | `gamegear` | GameGear2P |
| `gb2players` | Nintendo Game Boy (2 players) | `GAMEBOY2P` | `Gameboy2P` | `.gb .gbc` f1 d2 | `gb` (9) | `gb` | Gameboy2P |
| `gba2players` | Nintendo Game Boy Advance (2 players) | `GBA2P` | `GBA2P` | `.gba` f0 d2 | `gba` (12) | `gba` | GBA2P |
| `gnw` | Nintendo Game and Watch (GNW) | `Game And Watch` | `GameAndWatch` | `.gnw` f0 d1 | `gameandwatch` (52) | `gameandwatch` | no |
| `gameking` | TimeTop GameKing | `GameKing` | `GameKing` | `.bin` f1 d1 | `gameking` (-) | `gameking` | GameKing |
| `pocketstation` | Sony PocketStation | `PocketStation` | `PocketStation` | `.gme .mcs` f1 d1; `.mcd` s1 d1 | `pocketstation` (-) | `pocketstation` | PocketStation |
| `ngage` | Nokia N-Gage | `NGage` | `NGage` | `.mmc .img .bin` s4 d1 | `ngage` (30 (Batocera)) | `ngage` | no |
| `bbcbridge` | BBC Bridge Companion | `BBCBridgeCompanion` | `BBCBridgeCompanion` | `.bin` f1 d1 | `bbcbridge` (-) | `bbcbridge` | BBCBridgeCompanion |
| `loopy` | Casio Loopy | `Loopy` | `Loopy` | `.bin` f1 d1 | `loopy` (98 (Batocera)) | `loopy` | Loopy |
| `myvision` | Nichibutsu My Vision | `MyVision` | `MyVision` | `.bin` f1 d1 | `myvision` (305) | `myvision` | MyVision |
| `studio2` | RCA Studio II | `Studio-II` | `Studio-II` | `.st2 .bin` f1 d1; `.ch8` f3 d1 | `studio2` (-) | `studio2` | Studio-II |
| `supracan` | Funtech Super A'Can | `SuperAcan` | `SuperAcan` | `.bin` f1 d1 | `supracan` (100 (Batocera)) | `supracan` | SuperAcan |
| `sv8000` | Bandai Super Vision 8000 | `SuperVision8000` | `Super_Vision_8000` | `.bin` f1 d1 | `sv8000` (-) | `sv8000` | SuperVision8000 |
| `pippin` | Bandai Pippin | `Pippin` | `BandaiPippin` | `.iso .toast .cue .chd` s4 d1 | `pippin` (-) | `pippin` | Pippin |
| `fmtowns` | FM Towns Marty | `Marty` | `Marty` | `.cue .chd .iso` s0 d1; `.d88 .d77 .hdm` s1 d1; `.vhd .hdd .h0` s4 d1 | `fmtowns` (253) | `fmtowns` | Marty |
| `nesmusic` | Nintendo NES Music (NSF) | `NES` | `NES` | `.nsf` f1 d2 | `ignore` (-) | `nes` | NESMusic |
| `snesmusic` | Nintendo SNES Music (SPC) | `SNES` | `SNES` | `.spc` f4 d2 | `ignore` (-) | `snes` | SNESMusic |
| `3b1` | AT&T UNIX PC (3B1) | `3B1` | `3B1` | `.vhd` s0 d1; `.img` s1 d1 | `3b1` (-) | `3b1` | 3B1 |
| `atom` | Acorn Atom | `AcornAtom` | `AcornAtom` | `.vhd` s0 d1; `.uef .csw` f1 d1 | `atom` (36 (Batocera)) | `atom` | AcornAtom |
| `mc10` | Tandy MC-10 / Matra Alice | `AliceMC10` | `AliceMC10` | `.c10` f1 d1 | `mc10` (311) | `mc10` | AliceMC10 |
| `altair8800` | MITS Altair 8800 | `Altair8800` | `Altair8800` | `.rom` f0 d1 | `altair8800` (-) | `altair8800` | Altair8800 |
| `amstradpcw` | Amstrad PCW | `Amstrad PCW` | `Amstrad-PCW` | `.dsk` s0 d1 | `amstradpcw` (-) | `amstradpcw` | AmstradPCW |
| `apogee` | Apogee BK-01 | `APOGEE` | `Apogee` | `.rka .rkr .gam` f0 d1 | `apogee` (-) | `apogee` | Apogee |
| `apple1` | Apple I | `Apple-I` | `Apple-I` | `.txt` f0 d1 | `apple1` (-) | `apple1` | AppleI |
| `apple3` | Apple III | `Apple-III` | `Apple-III` | `.woz .dsk .do .po .nib .2mg` s0 d1; `.hdv` s4 d1 | `apple3` (-) | `apple3` | Apple-III |
| `lisa` | Apple Lisa | `Apple-Lisa`, `LISA` | `Apple-Lisa` | `.img .image .vhd` s0 d2; `.dsk .dc .dc4 .dc42` s1 d2 (by content) | `lisa` (-) | `lisa` | AppleLisa |
| `bk` | Elektronika BK-0011M | `BK0011M` | `BK0011M` | `.bin` f0 d1; `.dsk .bkd` s1 d1; `.hdi .vhd` s0 d1 | `bk` (93 (Batocera)) | `bk` | BK0011M |
| `bmjr` | Hitachi Basic Master Jr. | `BasicMasterJr` | `BasicMasterJr` | `.bmt .bin` f1 d1 | `bmjr` (-) | `bmjr` | BasicMasterJr |
| `bml3` | Hitachi Basic Master Level 3 / MB-S1 | `BasicMasterL3` | `BasicMasterL3` | `.d88` s0 d2 +reset; `.l3` s2 d2 | `bml3` (-) | `bml3` | BasicMasterL3 |
| `cbm2` | Commodore CBM-II | `CBM-II` | `CBM-II` | `.d80 .d82 .d64` s0 d1; `.prg` f9 d1 | `cbm2` (-) | `cbm2` | CBM-II |
| `pv2000` | Casio PV-2000 | `Casio_PV-2000` | `Casio_PV-2000` | `.bin .rom` f1 d1 | `pv2000` (-) | `pv2000` | CasioPV2000 |
| `alphastation` | DEC AlphaStation 200 | `DecAlphaStation200` | `DECAlphaStation200` | `.img .hda .vhd` s0 d1; `.iso .cue .chd` s2 d1; `.vfd` s3 d1 | `alphastation` (-) | `alphastation` | DECAlphaStation200 |
| `edsac` | EDSAC | `EDSAC` | `EDSAC` | `.tap` f1 d1 | `edsac` (-) | `edsac` | EDSAC |
| `exl100` | Exelvision EXL 100 | `EXL100` | `EXL100` | `.rom .bin` f1 d1; `.k7` f3 d1; `.fd` s0 d1 | `exl100` (96) | `exl100` | EXL100 |
| `fm7` | Fujitsu FM-7 | `FM-7` | `FM-7` | `.t77` f1 d1; `.d77 .d88` s0 d1 | `fm7` (97 (Batocera)) | `fm7` | FM-7 |
| `galaksija` | Galaksija | `Galaksija` | `Galaksija` | `.tap` f0 d1 | `galaksija` (-) | `galaksija` | Galaksija |
| `hp9k385` | HP 9000 Model 385 | `HP9K385` | `HP9K385` | `.img .hdv .raw` s0 d1; `.iso .cue .chd` s2 d1 | `hp9000` (-) | `hp9k385` | HP9K385 |
| `hp9k715` | HP 9000 Model 715/64 | `HP9K715` | `HP9K715` | `.hda .img` s0 d1; `.iso` s3 d1 | `hp9000` (-) | `hp9k715` | HP9K715 |
| `homelab` | Homelab | `Homelab` | `Homelab` | `.htp` f1 d1 | `homelab` (-) | `homelab` | Homelab |
| `rs6000` | IBM RS/6000 7248 | `IBMRS6K7248` | `IBMRS6K7248_90MHz` | `.img .hda .vhd` s0 d1; `.iso .cue .chd` s2 d1; `.ima .vfd` s4 d1 | `rs6000` (-) | `rs6000` | IBMRS6K7248 |
| `iq151` | IQ 151 | `IQ151` | `IQ151` | `.dsk` s1 d1 | `iq151` (-) | `iq151` | IQ151 |
| `interact` | Interact Home Computer | `Interact` | `Interact` | `.cin .k7` f0 d1 | `interact` (-) | `interact` | Interact |
| `jr100` | Panasonic JR-100 | `JR100` | `JR100` | `.prg` f1 d1; `.bas` f2 d1; `.cmt` s1 d1 | `jr100` (-) | `jr100` | JR100 |
| `jupace` | Jupiter Ace | `Jupiter` | `Jupiter` | `.ace` f0 d1 | `jupace` (126) | `jupace` | Jupiter |
| `laser310` | VTech Laser 310 | `Laser` | `Laser310` | `.vz` f1 d1; `.dsk` s1 d1; `.cas .wav` s0 d1 | `laser310` (320) | `laser310` | Laser |
| `laser500` | VTech Laser 350/500/700 | `LASER500` | `Laser500` | `.prg .bin` f1 d1; `.nic .dsk` s0 d1; `.cas .wav` s2 d1 | `laser500` (-) | `laser500` | LASER500 |
| `camplynx` | Camputers Lynx | `Lynx48` | `Lynx48` | `.tap .tzx .wav` f1 d1; `.ldf` s0 d1 | `camplynx` (88 (Batocera)) | `camplynx` | Lynx48 |
| `mtx` | Memotech MTX | `MTX512` | `MTX512` | `.mfl .dsk` s1 d1 | `mtx` (-) | `mtx` | MTX512 |
| `maclc` | Apple Macintosh LC | `MacLC` | `MacLC` | `.dsk` s6 d1; `.img .vhd .hda` s0 d1; `.iso .toast .cue .chd` s4 d1 | `macintosh` (146) | `maclc` | MacLC |
| `macse30` | Apple Macintosh SE/30 | `MACSE30` | `MacSE30` | `.dsk` s0 d1; `.img .vhd` s2 d1; `.iso .toast` s4 d1 | `macintosh` (146) | `macse30` | MACSE30 |
| `maciici` | Apple Macintosh IIci | `MACIICI` | `MacIIci` | `.dsk` s0 d1; `.img .vhd` s2 d1; `.iso .toast` s4 d1 | `macintosh` (146) | `maciici` | MACIICI |
| `maciicx` | Apple Macintosh IIcx | `MACIICX` | `MacIIcx` | `.dsk` s0 d1; `.img .vhd` s2 d1; `.iso .toast` s4 d1 | `macintosh` (146) | `maciicx` | MACIICX |
| `macquadra` | Apple Macintosh Quadra 800 | `MacQuadra800` | `MacQuadra800` | `.hda .vhd` s0 d1; `.iso .toast .cue .chd` s4 d1 | `macintosh` (146) | `macquadra` | MacQuadra800 |
| `macppc` | Apple Power Macintosh 7300 | `MacPPC7300` | `MacPPC7300OC` (`MacPPC7300_OC` before 2026-12), `<core>` `MacPPC7300` | `.hda .vhd` s0 d1; `.iso .toast .cue .chd` s4 d1; `.dsk .img .ima` s6 d1 | `macintosh` (146) | `macppc` | MacPPC7300 |
| `multicomp` | MultiComp | `MultiComp` | `MultiComp` | `.img` s0 d1 | `multicomp` (-) | `multicomp` | MultiComp |
| `next` | NeXT Computer | `NeXT` | `NeXT` | `.vhd .img` s0 d1; `.iso .cue .chd` s3 d1; `.ima .flp .vfd .fd` s4 d1; `.mo .od` s5 d1 | `next` (-) | `next` | NeXT |
| `nextcolor` | NeXTstation Color | `NeXT-Color` | `NeXT-Color` | `.hda .vhd .img` s0 d1; `.iso .cue .chd` s3 d1; `.ima .flp .vfd .fd` s4 d1 | `next` (-) | `nextcolor` | NeXT-Color |
| `neon` | Soyuz-Neon PK-11/16 | `Neon` | `Neon` | `.dsk` s0 d1; `.img` s2 d1 | `neon` (-) | `neon` | Neon |
| `orao` | Orao | `ORAO` | `ORAO` | `.tap` f0 d1 | `orao` (-) | `orao` | Orao |
| `osborne` | Osborne 1 | `Osborne` | `Osborne` | `.img .dsk` s0 d1 | `osborne` (-) | `osborne` | Osborne |
| `p2000t` | Philips P2000T | `P2000T` | `P2000T` | `.cas` s0 d1; `.dsk` s1 d1; `.bin` f2 d1 | `p2000t` (287) | `p2000t` | P2000T |
| `pc6001` | NEC PC-6001 | `PC6001` | `PC6001` | `.rom .bin .60` f2 d1; `.d88` s0 d1; `.p6 .cas .p6t` f1 d1 | `pc6001` (-) | `pc6001` | PC6001 |
| `pc8001` | NEC PC-8001 | `PC8001` | `PC8001` | `.d88` s0 d1; `.cmt .t88 .cas` f1 d1; `.n80` f3 d1; `.rom .bin` f2 d1 | `pc8001` (-) | `pc8001` | PC8001 |
| `pcjr` | IBM PCjr | `PCjr` | `PCjr` | `.img .ima .vfd` s0 d1; `.jrc` f2 d1; `.jrt` f4 d1 | `pcjr` (-) | `pcjr` | PCjr |
| `pdp1` | DEC PDP-1 | `PDP1` | `PDP1` | `.pdp .rim .bin` f1 d1 | `pdp1` (-) | `pdp1` | PDP1 |
| `pmd85` | Tesla PMD 85 | `PMD85` | `PMD85` | `.rmm` f1 d1 | `pmd85` (-) | `pmd85` | PMD85 |
| `pasopia7` | Toshiba Pasopia 7 | `Pasopia7` | `Pasopia7` | `.d88` s0 d1; `.cas .wav` s2 d1 | `pasopia7` (-) | `pasopia7` | Pasopia7 |
| `ql` | Sinclair QL | `QL` | `QL` | `.win` s0 d1; `.mdv` f2 d1 | `ql` (-) | `ql` | QL |
| `rx78` | Bandai RX-78 Gundam | `RX78` | `RX78` | `.bin` f1 d1 | `rx78` (-) | `rx78` | RX78 |
| `sc3000` | Sega SC-3000 / SF-7000 | `SC3000` | `SC3000` | `.sg .sc .bin .rom` f1 d1; `.wav .bit` f2 d1; `.sf7` s0 d1 | `sg-1000` (109) | `sc3000` | SC3000 |
| `sgiindy` | SGI Indy | `SGIIndy` | `SGIIndy` | `.img` s1 d1; `.iso .chd` s3 d1 | `sgiindy` (-) | `sgiindy` | SGIIndy |
| `sharpmz` | Sharp MZ | `SharpMZ` | `SharpMZ` | `.mzf` f2 d1; `.mzt` s0 d1; `.dsk .d88 .d77` s1 d1; `.qdf .mzq` s3 d1 | `sharpmz` (-) | `sharpmz` | SharpMZ |
| `mz2500` | Sharp MZ-2500 | `SharpMZ2500` | `SharpMZ2500` | `.d88 .hdm` s0 d2 +reset; `.mzt` f1 d2 +reset | `mz2500` (314) | `mz2500` | SharpMZ2500 |
| `x1` | Sharp X1 | `SharpX1` | `SharpX1` | `.d88 .2d` s0 d2 +reset; `.tap` s2 d2 +reset | `x1` (220) | `x1` | SharpX1 |
| `smc777` | Sony SMC-777 | `SonySMC777` | `SonySMC777` | `.d88 .1dd .d77` s0 d2 +reset; `.wav` s2 d2 +reset | `smc777` (-) | `smc777` | SonySMC777 |
| `sordm5` | Sord M5 | `Sord M5` | `SordM5` | `.bin .rom` f1 d1; `.cas` f2 d1 | `sordm5` (323) | `sordm5` | SordM5 |
| `specialist` | Specialist / MX | `SPMX` | `Specialist` | `.rks` f0 d1; `.odi` s0 d1 | `specialist` (-) | `specialist` | Specialist |
| `sun2` | Sun-2 | `Sun-2` | `Sun-2` | `.img .vhd` s0 d1; `.qic` s1 d1 | `sun` (-) | `sun2` | Sun-2 |
| `sun3` | Sun-3 | `Sun-3` | `Sun-3` | `.img .vhd` s0 d1; `.qic` s2 d1; `.iso` s4 d1 | `sun` (-) | `sun3` | Sun-3 |
| `sparcstation` | Sun SPARCstation 20 | `SunSparcStation` | `SunSparcStation20_60mhz (+ SunSparcStation20_55mhz)` | `.vhd .img .hda .raw` s0 d1; `.iso .cue .chd` s2 d1 | `sun` (-) | `sparcstation` | SunSparcStation |
| `tk2000` | Microdigital TK2000 | `TK2000` | `TK2000` | `.nib .dsk .do .po` s0 d1; `.ct2` f2 d1 | `tk2000` (-) | `tk2000` | TK2000 |
| `tsconf` | TS-Config | `TSConf` | `TSConf` | `.vhd` s0 d1 | `tsconf` (-) | `tsconf` | TSConf |
| `tandy1000` | Tandy 1000 | `Tandy1000` | `Tandy1000` | `.img .ima .vfd` s0 d1; `.vhd` s2 d1 | `tandy1000` (-) | `tandy1000` | Tandy1000 |
| `einstein` | Tatung Einstein | `TatungEinstein` | `TatungEinstein` | `.dsk` s0 d1 | `einstein` (-) | `einstein` | TatungEinstein |
| `tutor` | Tomy Tutor | `TomyTutor` | `TomyTutor` | `.bin` f2 d1; `.cas` s0 d1 | `tutor` (-) | `tutor` | TomyTutor |
| `uk101` | Compukit UK101 | `UK101` | `UK101` | `.txt .bas .lod` f0 d1 | `uk101` (-) | `uk101` | UK101 |
| `uknc` | Elektronika MS-0511 (UKNC) | `UKNC` | `UKNC` | `.dsk` s0 d1; `.vhd` s2 d1 | `uknc` (-) | `uknc` | UKNC |
| `vg5000` | Philips VG5000 | `VG5000` | `VG5000` | `.k7 .wav` f1 d1 | `vg5000` (261) | `vg5000` | VG5000 |
| `vector06c` | Vector-06C | `VECTOR06` | `Vector-06C` | `.rom .com .c00 .edd` f0 d1; `.fdd` s0 d1 | `vector06c` (-) | `vector06c` | Vector06C |
| `videobrain` | VideoBrain Family Computer | `VideoBrain` | `VideoBrain` | `.bin .vbc` f1 d1 | `videobrain` (-) | `videobrain` | VideoBrain |
| `xl1200` | Symbolics XL1200 | `XL1200` | `XL1200` | `.dd .img .vhd` s0 d1; `.iso` s2 d1 | `xl1200` (-) | `xl1200` | XL1200 |
| `cgenie` | EACA Colour Genie EG2000 | `eg2000` | `eg2000` | `.cas` f1 d1 | `cgenie` (92) | `cgenie` | EG2000 |
| `openbor` | OpenBOR | `OpenBOR` | `OpenBOR_4086 (+ OpenBOR_7533)` | `.pak` s0 d2 | `openbor` (214) | `openbor` | OpenBOR |
| `pico8` | PICO-8 | `PICO-8` | `PICO-8` | `.p8` s0 d2 | `pico8` (234) | `pico8` | Pico8 |
| `vgmplay` | Mega VGM Drive (VGM music) | `MegaVGMDrive` | `MegaVGMdrive_MiSTer` | `.vgm` f1 d1 | `ignore` (-) | `vgmplay` | no |

Notes:

* **Two-player cores** (Game Boy, Game Boy Advance, Game Gear) are
  systems of their own folders, as in the distribution and Degauss,
  with the one-player machine's platform and theme. The Lynx 2P core
  has no folder of its own: it is a `<core>` of the Lynx system.
* **Game & Watch**: the distribution installs two cores, `GnW`
  (`.bin` in `GameNWatch`, the existing `gameandwatch` system) and
  `GameAndWatch` (`.gnw` packages in `Game And Watch`[^gnw]); one
  system has one `<path>`, so the second is the new `gnw` system
  (Degauss scans both folders in one library).
* **NES and SNES music**: `nesmusic` (`.nsf`) and `snesmusic` (`.spc`)
  list the NES and SNES folders with platform `ignore` (no scraping),
  as Degauss's NESMusic and SNESMusic; the NES and SNES systems got the
  matching slots so that a zip of their folder holding music launches.
* **N-Gage** (the QD too: the core tells them apart): the games are game
  cards (`.mmc`, `.img` or `.bin`, mounted in `S4`); the
  core needs `boot0.rom`/`boot1.rom` and the blank `.vhd` drives in
  `games/NGage`[^ngage], which are not listed. The core also mounts a card
  as `.vhd`; that extension stays out because the firmware's drives
  (`boot0.vhd`, `boot1.vhd`, `c.vhd`, `pmm.vhd`) have it.
* **Workstations** (DEC AlphaStation, HP 9000, IBM RS/6000, NeXT, SGI
  Indy, Sun, Symbolics) list their disk and CD images.
* **Mac family**: `.img` is a SCSI disk on the IIci, IIcx and SE/30
  (their floppy slot takes `.dsk`), the CD slots take `.iso`/`.toast`
  (and `.cue`/`.chd` where the core does); a CD's `.bin` tracks are not
  listed. FM Towns Marty does not list `.bin` either (a CD's tracks).
* **Archives**: the new cartridge consoles list `.zip`, `.gz` and `.7z`
  like the existing ones; computers, disc systems and the N-Gage do
  not.

## Degauss 1.3.5 and 1.3.6

Compared on 2026-12-25[^degauss-136]; catalogue revision 3, every slot
read in the core's `CONF_STR`.

| Degauss | Here |
|---|---|
| PC/AT 286 | added: `pcat286`, `games/PCAT-286`, `_Computer/PCAT-286`; floppies `.img .ima .vfd` s0 d1, hard disks `.vhd` s2 d1 with a reset (`S0,IMGIMAVFD`, `S2,VHD`; a hard disk is taken into account at a reset)[^pcat]; platform `pc` as the PC/XT. The system and EGA BIOS are the user's |
| Nokia N-Gage / QD | already there (`ngage`); `.img` and `.bin` cards added |
| Apple Lisa, `games/Apple-Lisa` or `games/LISA` | both listed (`alias="LISA"`); `ProFile` images in `S0`, Sony and Twiggy floppies in `S1`, told by their size[^lisa] |
| Apple IIGS formats and drives | `.iso .img` added; hard disk `S0`, 3.5" `S2`, 5.25" `S3`, told by the content[^iigs] |
| Apple IIGS multi-disk MGLs | nothing to do: an MGL of the games folder is given to Main as it is (Main opens `S5` to `S8` since 14e00c6) |
| Power Macintosh 7300 | the 100 MHz build found under both names, the 70 MHz one offered in CORE VERSION ([notes](../porting/mister-core-variants.md))[^macppc] |

**Disks told by their content** (`mister::disk_layout`). An extension
does not say which drive an Apple disk belongs in: an 800K `.po` is a
3.5" floppy, a 32 MB one a hard disk, and Main refuses an image mounted
in a drive of another class[^main-iigs]. At the launch of a Lisa or IIGS
image, its size and first 84 bytes choose the slot's index, with Main's
own classes (`WOZ` disk type, `2IMG` format and length, `DiskCopy` 4.2,
raw sizes). An unknown or unreadable image keeps the slot of the
catalogue, and a slot naming another drive (a user's file) is kept. The
rule is in the program, not in the catalogue: an older
`es_systems.cfg` gets it, and an older MiSTerStation reads this one.

## Systems corrected

| System | Before | After | Why |
|---|---|---|---|
| `ngp` | `_Arcade/JTNGP`, `games/NGP`, setname `NeoGeoPocket`, zips | `_Console/NGPC`, `games/NGPC` (folder `NGPC,NGP`), JTNGP as a `<core>` (legacy), no zips | jotego's NGP core is in no database any more; the official NGPC core (2026-08) loads `.ngp` from `games/NGPC` (`FS1,NGPNGCNPC`) |
| `ngpc` | `_Arcade/JTNGPC`, `.ngc` | `_Console/NGPC`, `.ngc .npc`, `.ngp` slot for its zips, JTNGPC as a `<core>` | as above |
| `pcfx` | `.cue .chd` in `s2` | `.cue .chd .iso` in `s0` | `S2` is the FX-BMP card; Main's PC-FX support premounts the CD from slot 0 |
| `macintosh` | `.dsk` in `f1` | `.dsk` in `s2` | `F1` is the Mac Plus ROM loader: a floppy was loaded as a ROM |
| `amigacd32` | `s1` | `s4` | Main's Minimig takes `index` < 4 as a floppy drive, 4 as the CD32 drive |
| `cdimono1` | `s1` | `s0` | `S0,CUECHD` (worked through the fallback) |
| `vic20` | `.d64 .g64` in `s0` | `s1` | `S1` is drive #8 (worked through the fallback) |
| `amiga` | `.adf` | `.adf .scp .ipf` | flux images, Minimig 2026-12-05 (Degauss 1.3.4) |
| `videopac` | `.bin` | `.bin .rom` in `f1`, `.bas .wav` tapes in `s0` | `F1,BINROM`, `S0,BASWAV` (Degauss 1.3.3's Odyssey2 tapes) |
| `electron` | `.vhd`, `.uef` | `+ .cas` (`f2`), `.rom` (`f3`), `.adf .adl .adm .ssd .dsd` (`s1`) | the core's tape, cartridge and Plus 3 floppy entries |
| `x68000` | `.d88` | `.d88 .xdf .dim .hdm` | `S0,D88XDFDIMHDM` |
| `apple2` | `.nib .dsk .do .po` | `+ .woz` | `S0,NIBDSKDO PO WOZ` |
| `atarist` | `.st .msa`, `.hd .img` | `+ .stx` (floppies), `.vhd` (ACSI) | Main's ST reads Pasti images; `tos_mgl_load` mounts any ACSI image |
| `atarilynx`, `pcxt` | | `.lyx`; `<core>` AtariLynx2P / PCXT-EGA | the 2P and EGA builds run the same games |
| `nes`, `snes` | | `.nsf` slot, `.spc` slot (`f4`) | the music systems share their folders |

Existing systems also declared 8 platform names no table knew
(`aquarius`, `c128`, `cdimono1`, `chip8`, `enterprise`,
`pocketchallengev2`, `sv328`, `tamagotchi`), each logged as "Unknown
platform" at every start: `cdimono1` and `sv328` are now aliases of the
CD-i and the Spectravideo, the others MiSTerStation platforms (the
Pocket Challenge V2 and the Tamagotchi with their ScreenScraper ids).

## Not added

| Library or core | Source | Why |
|---|---|---|
| Acorn Archimedes (`_Computer/Archie`) | distribution, Degauss | `user_io.cpp` marks an MGL done at once for the Archie: its files are never loaded; the core starts from MiSTerStation's MiSTer Cores system |
| Ondra SPO 186 (`_Computer/Ondra_SPO186`) | distribution (December 2025) | no OSD file loader (tape through the ADC input, Ondra SD) |
| Commodore CDTV (Minimig `index` 5) | Main aa271e41eb, Zaparoo | the CDTV drive exists only with a saved CDTV preset (`setname` config); to do with the Amiga presets |
| FM-8 (FM-7 core, setname), PCjr and Tandy 1000 on the PCXT core, Pippin computer build | Degauss's compatible cores | need a core build and a preset Degauss pins (`minimum_build`); the stand-alone PCjr and Tandy 1000 cores are added |
| Cray X-MP (`_Computer/Cray-XMP`) | distribution, Degauss | Degauss lists its MGL files only (its disk images are not games one picks); a `<mister>` needs a slot, so the core stays in the MiSTer Cores system |
| Groovy (`_Utility/Groovy`, `.gmc`) | Degauss, Zaparoo | not games (GroovyMiSTer's settings) |
| AY-3-8500, VT52, Chess, Donut, Flappy Bird, Game of Life, GBMidi, GenMidi, Slug Cross, Epoch Galaxy II, Tomy Scramble, InputTest, ADCTest, MiSTerLaggy, memtest | distribution | no game library (one built-in game, a test or a terminal); listed by the MiSTer Cores system |
| Diablo, NBlood, Quake, Duke3D, Sonic Mania, 3S-ARM, DreamSTer, Solarus, MiSTer DVD/Hi-Fi | Update_All's MultiDatabases | ARM ports started as cores with their own data, no MGL file items; listed by the MiSTer Cores system |
| jotego (`jtcores`), Coin-Op Collection, Arcade Offset, the Y/C, LLAPI and Dual SDRAM arcade builds | Update_All | arcade `.mra` files, listed by the `arcade` system; console builds are core variants (`mister::core_variants`) |
| `_Console/N64_80MHz` (Degauss's path) | Degauss | the alt-cores database installs `_Other/N64_80MHz`, the catalogue's path |
| Satellaview (`.bs`) as a system | Batocera, MiSTer Artwork | the SNES system lists `.bs`; a system of its own sharing the SNES folder is a possible follow-up |
| Atari ST cartridges (`.stc`) | Degauss | Main loads a cartridge (`f2`) at the next reset only; Degauss's `f0` is the TOS slot |
| Hide arcade games without ROMs | Degauss | not a catalogue change: it reads each MRA's `<rom zip>` names against `games/mame` and `games/hbmame` at load (more files read than ES does); left for its own change |

The owner's DE10-Nano has the same core and games folders as the
distribution database, plus the older `_Computer/MSX1` and no
unofficial database[^board].

December 2026 cores in the distribution: Apple Lisa (2026-12-16), Nokia
N-Gage (2026-12-16), Symbolics XL1200 (12-01), Exelvision EXL 100
(12-02), Philips P2000T (12-03), VideoBrain (12-03), Osborne 1 (12-04),
plus new builds of the Odyssey 2 (tapes), Minimig (flux images), PC-FX,
TS-Config, PC-6001, MSX and CD-i cores: all handled above.

## Platforms and scrapers

* **Platform names.** A machine with an ES or Batocera platform keeps
  it (`atom`, `bk`, `camplynx`, `fm7`, `fmtowns`, `loopy`, `macintosh`,
  `ngage`, `supracan`, `tutor`, `x1`, `gameandwatch`, `openbor`,
  `pico8`; the SC-3000 scrapes as the SG-1000). The others get
  MiSTerStation's names (`platform_id::MISTERSTATION_NAMES`, MAME's short
  name where it has one: `jupace`, `cgenie`, `mc10`, `bml3`...),
  looked up after ES's and Batocera's, so that no system logs an
  unknown platform and the scrapers see a platform they may not know.
* **ScreenScraper.** 12 new platforms have a ScreenScraper system
  (Zaparoo's map[^zaparoo]): Tandy MC-10 311, Colour Genie 92,
  EXL 100 96, Jupiter Ace 126, Laser 310 320, P2000T 287, MZ-2500 314,
  Sord M5 323, VG5000 261, My Vision 305, Pocket Challenge V2 237,
  Tamagotchi 293; they are in both maps (ES's, used on MiSTer, and
  Batocera's), as the Windows platforms are. The others are scraped by
  name without a system. Finding for the owner: on MiSTer, ES's map is
  used, so Batocera-only platforms (the existing Gamate, VC 4000,
  Arcadia, SuperGrafx... and the new Atom, BK, Lynx, FM-7, Loopy,
  Super A'Can, N-Gage, CD-i) are searched without a system id.
* **TheGamesDB, IGDB, HFSDB**: no ids added (none checked for these
  machines). **Libretro**: no libretro-database exists for the new
  machines (the X1, X68000 and FM Towns ones already map). **MiSTer
  Artwork**: the packs cover none of the new systems (the existing
  NGP/NGPC folders keep theirs).
* **Themes.** Batocera's theme folder names where Batocera has the
  machine (`atom`, `bk`, `camplynx`, `fm7`, `fmtowns`, `loopy`,
  `ngage`, `supracan`, `tutor`, `x1`, `vgmplay`, `openbor`, `pico8`,
  `gb2players`... use the one-player machine's), the existing system's
  for its variants (`gamegear`, `gb`, `gba`, `gameandwatch`, `nes`,
  `snes`, `macintosh`'s siblings use their own names), else the system
  name. Most themes have no folder for these machines: ES shows the
  system with the theme's defaults, as for any unthemed system.

## Costs

* **Start**: the file grows from 1,325 to 2,553 lines (90 KB); its parse is a few milliseconds more on the DE10-Nano
  (estimate: pugixml-style parsing at tens of MB/s). Each system costs
  one `stat` of its games folder (ES's `populateFolder`), absent ones
  return at once: 95 more failed lookups in a cached directory, well
  under a millisecond (estimate, to measure with the next start-up
  measurement). With merged game drives, one lookup per folder name and
  drive, as for every system.
* **Platform lookup**: one binary search more per unknown name in ES's
  and Batocera's tables.
* **Memory**: nothing for an absent system (ES does not keep it).
* **Free when unused**: nothing is read, polled or spawned for a system
  whose folder does not exist.

## Updating the catalogue without a release

Degauss publishes catalogue-only revisions: a `catalogue-v1-<n>` tag
whose `revision.json` (revision, minimum app version, byte count,
SHA-256) and `systems.toml` are fetched by a manual "Check for System
Catalogue Updates", validated and activated atomically for the next
start; a user-edited table is never overwritten[^degauss].

MiSTerStation's catalogue is already data (`es_systems.cfg`), so the
same can be done without code in the binary's hot paths:

1. Publish `mister/es_systems.cfg` with a small manifest (catalogue
   revision, minimum MiSTerStation version, size, SHA-256) on the
   release channel the updater already reads (and in
   `misterstation-offline-update/` for air-gapped installations).
2. A CHECK FOR CATALOGUE UPDATES entry (SYSTEM SETTINGS > UPDATES),
   manual like Degauss's, downloads the manifest, refuses a revision for
   a newer MiSTerStation, checks size and hash, parses the file with
   `MisterSpec` (every system valid), and replaces
   `~/.emulationstation/es_systems.cfg` atomically (`system::atomic`)
   only when the installed file is the previous shipped one (its hash
   recorded at install): a user-edited file is left alone and the new
   one saved beside it.
3. The systems are reloaded at the next start (or by ES's "reload
   systems"); a failed or offline check leaves everything in place.

Built on 2026-12-18 (the owner's decision), with these differences
from the design above: no separate manifest (the revision, the format
and the minimum version are attributes of the catalogue's
`<systemList>`, the SHA-256 a `.sha256` file beside it, as for a
MiSTerStation release); the revisions are assets of MiSTerStation's
latest release; an installed catalogue is kept in
`~/.emulationstation/mister-catalogue/` with the previous one, and used
instead of `es_systems.cfg` only while it is newer, so the user's file
is never rewritten. See [the porting notes](../porting/mister.md#catalogue-updates-without-a-release)
and [the guide](../MISTER.md#systems-catalogue-updates).

## Decisions for the owner

1. **`ngp` moved to `games/NGPC`.** The official core uses that folder;
   a library kept in `games/NGP` (jotego's) is still listed on merged
   USB drives but not on the SD card any more. Alternative: keep
   `games/NGP` as the path.
2. **Game & Watch as two systems** (`gameandwatch` for `GnW`'s `.bin`,
   `gnw` for `GameAndWatch`'s `.gnw`), or one system on one of the two
   folders.
3. **Workstations and tools in the system list** (the Sun,
   HP, IBM, DEC, SGI, NeXT and Symbolics machines, MultiComp, TS-Config):
   shown when their folder exists, as Degauss does; they could be
   grouped or hidden by default.
4. **ScreenScraper's map on MiSTer**: use Batocera's map (more systems
   with an id) instead of ES's on MiSTer installations.
5. **Catalogue updates without a release**: built (2026-12-18), see
   "Updating the catalogue without a release".

[^degauss]: Degauss at 761a69f (v1.3.4: assets/systems.toml, catalogue/revision.json, docs/catalogue-revisions.md, README.md); PolyForm Noncommercial, facts only (folders, extensions, core names), no code copied
[^distribution]: Distribution_MiSTer db.json at 25d73b7 (2026-12-18): the official cores, games folders and docs
[^degauss-136]: Degauss 1.3.5 and 1.3.6 release notes and systems.toml; facts only
[^pcat]: PCAT-286_MiSTer (CONF_STR and README)
[^lisa]: Apple-Lisa_MiSTer (CONF_STR, DISKS.md)
[^iigs]: Apple-IIgs_MiSTer (CONF_STR)
[^main-iigs]: Main_MiSTer iigs_fmt.cpp
[^macppc]: MacPPC7300_MiSTer (CONF_STR, the 70 and 100 MHz builds)
[^confstr]: The cores' sources (MiSTer-devel/<core>_MiSTer, default branches of 2026-12-18): the CONF_STR of each core's top .sv
[^main]: Main_MiSTer at ac2e102 (menu.cpp: MGL <file> matching; support/arcade/mra_loader.cpp: MGL parse; support/st/st_tos.cpp: tos_mgl_load; user_io.cpp: Archie)
[^main-minimig]: Main_MiSTer aa271e41eb (2026-09-23): Minimig CD32 and CDTV MGL file handling (index 4, 5)
[^zaparoo]: Zaparoo Core at a44aae1: mister/catalog/catalog.json (MGL slots), pkg/database/scraper/screenscraper/systems.go (ScreenScraper system ids)
[^ngage]: NGage_MiSTer README (game cards as .mmc images, boot ROMs)
[^gnw]: GameAndWatch_MiSTer README (.gnw packages)
[^board]: The owner's DE10-Nano: /media/fat/_* core folders, /media/fat/games, downloader.ini
