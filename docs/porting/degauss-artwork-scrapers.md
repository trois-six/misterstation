---
type: Porting Notes
title: "Porting notes: Degauss's artwork sources (MiSTer Game Artwork Databases, Libretro) and the scraper's checked gamelist writes"
description: How MiSTerStation adds Degauss's three artwork items to its scraper framework, the MiSTer Game Artwork Databases as a local scraper (MiSTer Artwork), libretro's databases and thumbnails as a scraper (Libretro), and one checked, backed-up gamelist write per scraping run, with their sources and licences, settings, menus, offline paths, costs, deviations and tests.
tags: [porting, degauss, scrapers, artwork, libretro, mister, gamelist, offline]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-12-18T21:00:00Z }
sources:
  - { id: degauss, resource: "https://github.com/giancarloerra/Degauss/blob/761a69f/README.md", title: "Degauss README at 761a69f: Using MiSTer Game Artwork Databases, Scraping with ScreenScraper (gamelist backups), Scraping with Libretro (PolyForm Noncommercial: behaviour only)" }
  - { id: pack-format, resource: "https://github.com/chipster6502/MiSTer_artwork_pack/blob/main/PACK_FORMAT.md", title: "MiSTer Artwork Pack: format specification (layout, TSV files, resolution steps, shared catalogues, distribution)" }
  - { id: pack-readme, resource: "https://github.com/chipster6502/MiSTer_artwork_pack/blob/main/README.md", title: "MiSTer Artwork Pack README (styles, installing, credits)" }
  - { id: update-all, resource: "https://github.com/theypsilon/Update_All_MiSTer", title: "Update_All UpdateAll_2026-12-10_22.45.44: databases.py (ARTWORKDB_*, chipster6502_artwork_db_with_style), settings_screen_model.py (Game Artwork DBs)" }
  - { id: lr-db, resource: "https://github.com/libretro/libretro-database", title: "libretro-database (rdb/, CC BY-SA 4.0)" }
  - { id: lr-thumbs, resource: "https://github.com/libretro-thumbnails/libretro-thumbnails", title: "libretro-thumbnails (Named_Boxarts, Named_Snaps, Named_Titles)" }
  - { id: lr-docs, resource: "https://docs.libretro.com/guides/roms-playlists-thumbnails/", title: "libretro docs: ROMs, playlists and thumbnails (thumbnail file names)" }
  - { id: es-multi, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/guis/GuiScraperMulti.cpp", title: "EmulationStation GuiScraperMulti::acceptResult (updateGamelist per game)" }
  - { id: bat-threaded, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/scrapers/ThreadedScraper.cpp", title: "Batocera ThreadedScraper::acceptResult (saveToGamelistRecovery)" }
  - { id: scrapers, resource: /porting/app-scrapers.md, title: "Scrapers porting notes" }
  - { id: update, resource: /porting/mister-system-update.md, title: "MiSTer native updater (optional databases)" }
---

# Scope

The owner's decision of 2026-12-14 (Degauss parity, "artwork x3"): the
three artwork items of Degauss[^degauss], re-implemented from its README
(its code is not used), inside MiSTerStation's scraper framework
([scrapers](app-scrapers.md)[^scrapers]): the SCRAPE FROM list, the
manual search, the background scraper (SCRAPE NOW), the media
downloads, the merge rules and the SCRAPER menu all work with them as
with Batocera's engines.

| Item | Engine / function | Code |
|---|---|---|
| MiSTer Game Artwork Databases as a local scraper | SCRAPE FROM **MiSTer Artwork** | `src/app/scrapers/mister_artwork_scraper.rs` |
| The databases installed or updated | OPTIONAL DATABASES > **GAME ARTWORK DATABASES** (MiSTer) | `src/app/guis/mister/artwork_databases.rs` |
| Libretro's databases and thumbnails | SCRAPE FROM **Libretro** | `src/app/scrapers/libretro_scraper.rs`, `libretro_rdb.rs` |
| What both share | threaded search, database cache, ROM CRC, names | `src/app/scrapers/local_db.rs` |
| Local pictures read by the media downloads | `HttpReqOptions::allow_local_files` (`file://`) | `src/core/http_req.rs` |
| One checked gamelist write per run, with backups | `gamelist::save_scraped_gamelist` | `src/app/gamelist.rs`, `threaded_scraper.rs` |

# The databases, their sources and licences

## MiSTer Game Artwork Databases

`chipster6502/MiSTer_artwork_pack`[^pack-readme] builds them; the
pictures and tables are published in `chipster6502/artworkdb-<group>`
repositories, one Downloader database per system and pack. Degauss reads
them "installed by MiSTer's Update All and Downloader tools"[^degauss].

* **Content**: per system folder `docs/<System>/` (the MiSTer `games/`
  folder's name), a box pack `Artwork/<key>.jpg` in one of three styles
  (2D boxes, 3D boxes, a screenshot inside a TV frame), a screenshot pack
  `Screenshots/<key>.png` and a title screen pack `Titles/<key>.png`;
  each with `index.tsv` (`name crc size key`: every known dump to the key
  of its picture), `gameinfo.tsv` (`key name year genre developer
  players`), `synopsis_<lang>.tsv` (`key synopsis`, up to six languages)
  and `manifest.tsv` (provenance)[^pack-format]. 39 systems, about
  23,000 pictures per pack (snapshot of 7 October 2026).
* **Keys**: No-Intro names (cartridges), Redump names (CDs), MAME parent
  set names (arcade, Neo Geo).
* **Licence**: the repositories carry no licence file. The README
  credits ScreenScraper (pictures and metadata, by its community) and
  libretro-thumbnails (some screenshots and title screens) and asks to
  "respect their terms when redistributing"[^pack-readme]. MiSTerStation
  redistributes nothing: it reads what the user installed, and copies a
  game's pictures to that user's own media folders, as every scraper
  does. **No file of the databases is in the repository**: the tests
  synthesize their tables and pictures.

## Libretro

* **Databases**: `libretro/libretro-database`[^lr-db], `rdb/<Database>.rdb`
  (RetroArch's `libretrodb` format: MessagePack records), **CC BY-SA
  4.0**. Names, descriptions, publishers, developers, genres, release
  dates, players, CRC-32 (and MD5, SHA-1, serials, not used).
* **Thumbnails**: `libretro-thumbnails`[^lr-thumbs], served by
  `thumbnails.libretro.com/<Database>/Named_{Boxarts,Snaps,Titles}/<name>.png`,
  the name the database's with `&*/:`<>?\|"` as `_`[^lr-docs]. The
  pictures' rights are their creators' (the project's credits).
* Downloaded on request to the user's card, never shipped. The tests
  build their databases with a small MessagePack writer
  (`libretro_rdb::build`); one real database (Virtual Boy, 16 KB) was
  read during development to check the reader, and is not committed.
* The RDB reader is MiSTerStation's own (no RetroArch code, no new
  dependency).

# MiSTer Artwork (the local scraper)

## Where the databases are

`MiSTerArtworkFolder` (SCRAPER > MISTER ARTWORK > DATABASE FOLDER: a
folder holding `docs/`, the `docs` folder itself, or a `file://` URL);
empty (the default): on MiSTer `/media/fat/docs`, then `/media/usb0/docs`
to `/media/usb7/docs`, the first one holding a pack being used for that
system and pack (the format's probing order[^pack-format]: boxes on the
SD card and screenshots on a USB drive work); elsewhere
`~/.emulationstation/mister-artwork/docs`.

## Matching a game

The format's resolution steps[^pack-format], per pack, cheapest first:

1. the file name (without extension) is a key whose picture exists
   (one `stat`);
2. the name is a dump of `index.tsv` (lower case);
3. a trailing `(setname)` is a key (`Shock Troopers (set 1) (shocktro)`);
4. the ROM's CRC-32 and size are a dump of `index.tsv`: hashed only now
   (once for all packs, at most 64 MiB; a zip's recorded CRC; the CRC
   without an iNES, FDS, Lynx, Atari 7800 or SNES copier header too);
5. the title without tags names one game only (`F-Zero (NTSC) [!]` is
   `F-Zero (USA)`); a title several games share is never taken.

A key whose picture is missing falls through. An `.mra` is looked up by
its `<setname>` (as ArcadeDB). The folders of a system are tried in the
format's order: Game Boy then Game Boy Color (and back), the Super Game
Boy with Game Boy's, a `.fds` disk in FDS then NES (a cartridge never gets
the disk's box). A manual search also lists up to seven games whose title
contains the name typed (or the file's); the background scraper takes
only what the steps found.

## What it writes

The metadata of `gameinfo.tsv` (name, year as the 1st of January, genre
and its genre ids, developer, players) and the description of the UI
language (`synopsis_<lang>.tsv`, else English); no publisher (the format
has none), the rating `-1` (none, as ArcadeDB). The pictures, as the
SCRAPER options ask:

| Media | IMAGE SOURCE / switch | Pack |
|---|---|---|
| `image` | SCREENSHOT | Screenshots, else Titles, else boxes |
| `image` | TITLE SCREENSHOT | Titles, else Screenshots, else boxes |
| `image` | BOX 2D (or a box or mix value kept from another engine) | the installed box style, else Screenshots, else Titles |
| `thumbnail` | BOX SOURCE set | the box pack (unless the image took it) |
| `titleshot` | TITLE SHOT | Titles |

They are `file://` URLs downloaded like any media: read on the request's
thread, resized to the scraper's sizes, written atomically to the
system's `images/` (the scraper's existing rules, OVERWRITE MEDIAS
included). Only the results of the local engines may name a local file
(`scraper::reads_local_files`): a `file://` URL a server returns is
refused as an unknown scheme, so a scraper answer can never copy a file
of the card.

The style of the boxes is the one installed; the SCRAPER menu offers BOX
2D for it (the pack is the box, whichever style).

## Installing and updating the databases

* **On MiSTer**: UPDATES > OPTIONAL DATABASES > **GAME ARTWORK
  DATABASES** (also SCRAPER > MISTER ARTWORK > INSTALL OR UPDATE THE
  DATABASES): one row per system in BOXES, SCREENSHOTS and TITLE SCREENS,
  INSTALLED (with the boxes' style: 2D BOXES, 3D BOXES, BOX + SCREENSHOT)
  or NOT INSTALLED. A on a missing box pack asks for the style (the
  cursor on the one Update_All would give the pack: its saved style for
  it, `chipster6502_artwork_db_styles` in
  `Scripts/.config/update_all/update_all.json`, else its default style,
  `chipster6502_artwork_default_style`, else 2D BOXES, as its
  `Config.artwork_style_for`; the store is read each time the screen
  opens, on the menus' worker), then, as
  every optional database, confirms and adds the section Update_All
  writes[^update-all] (`[chipster6502/artworkdb-<system>]`,
  `-screenshots`, `-titles`, `db_url` `.../artworkdb-<group>/db/<system>_<style>.json.zip`)
  where Update_All keeps them, its own drop-in file
  `downloader_chipster6502_artworkdb.ini` next to `downloader.ini`; A on
  an installed one removes it (its files stay), from that file and from
  `downloader.ini`, and turns off Update_All's *Select All* of its kind
  when on, which would add it back. A pack enabled in Update_All shows
  INSTALLED here and can be removed, one added here shows enabled in
  Update_All, and neither tool duplicates the other's (see
  [Update_All's own files](mister-system-update.md#update_alls-own-files);
  before 2026-12-18 they were written to `downloader.ini`, which
  Update_All moves to its file at its next save, and which a removal here
  still clears).
  START UPDATE then installs the pictures with the updater's progress, and
  later updates keep them current; without a network the update fails at
  once, as every update ([updater](mister-system-update.md)[^update]).
  Changing a style is a removal then an addition.
* **Without a network** (any installation): the `docs` folder copied to
  the SD card or a USB drive (from a computer that ran Update_All or
  cloned the media branches), or anywhere DATABASE FOLDER names. Nothing
  else is needed: the scraper never uses the network.
* The updater's catalog keeps the packs out of the general list
  (`managed_prefixes`); the artwork page lists them from the static table
  of the 39 published systems (`mister_artwork_scraper::SYSTEMS`), the
  sections of `downloader.ini` and its drop-ins giving their state
  (`catalog::Places::packs`).

# Libretro

* **Manual searches** (the owner's decision of 2026-12-18): Libretro is
  asked only when it is the selected engine (SCRAPE FROM) or ticked in
  SCRAPER > INCLUDED SCRAPERS, as its first search of a system downloads
  that system's database; MiSTer Artwork, which reads the card, is
  included by default like Batocera's engines
  (`scraper::in_manual_search`, `MANUAL_OPT_IN`). The tick shown is that
  rule's result; Batocera's `DisabledManualScrapers` keeps its meaning
  (the engines unticked: an engine named there is never asked) and is
  read as before, so a value saved before (Libretro not named: ticked,
  the former default) now leaves Libretro out unless it is selected. A
  tick changed on Libretro is saved: ticked, in `EnabledManualScrapers`
  (a MiSTerStation setting, empty by default); unticked, in
  `DisabledManualScrapers` (then left out even when selected). Left as
  shown, nothing is saved for it, so it keeps following SCRAPE FROM.
* SCRAPE FROM **Libretro**, no account. A system's database is
  downloaded the first time a scrape (manual or SCRAPE NOW) needs it, to
  `~/.emulationstation/scrapers/libretro/<Database>.rdb`, checked (read
  back) before it replaces anything, and read from there afterwards.
  SCRAPER > LIBRETRO > **UPDATE THE DATABASES** downloads the saved ones
  again (a busy popup with `n/total`), one failure keeping its saved
  copy. Degauss has no update action (delete the file by hand).
* **LOCAL MIRROR** (`LibretroMirror`): a folder (or `file://` URL)
  holding `rdb/<Database>.rdb` and the thumbnails' `<Database>/Named_*/`
  folders (spaces, or the `_` of libretro-thumbnails' clones), or the
  address of a server laid out so. A folder needs no network at all.
* Matching: the file name against the database's names (letters and
  digits, any case); several dumps of that name, or none: the CRC-32 and
  size (as above); a manual search lists the titles (without tags)
  containing the name. Degauss hashes every ROM first and refuses a name
  match whose hash disagrees; here the name is trusted first, so a
  collection named after No-Intro is scraped without reading the ROMs
  (a renamed file carrying another dump's name gets that dump's
  metadata: the same game).
* Hash-only records (metadata from another catalogue: genre, players)
  complete the named record of their CRC.
* What it writes: the name without the catalogue's tags (the other
  scrapers' names have none; the region and languages come from the file
  name), the description when it is not the name again, publisher,
  developer, release date, players, genre (and genre ids), rating `-1`.
  Pictures: SCREENSHOT `Named_Snaps`, TITLE SCREENSHOT `Named_Titles`,
  BOX `Named_Boxarts`; BOX SOURCE and TITLE SHOT add the others. A
  picture libretro does not have is a 404: no media of that type.
* Arcade and Neo Geo are not mapped: their thumbnails are named after
  MAME's descriptions, not the sets (MiSTer Artwork and ArcadeDB cover
  them). 71 platforms are, on 68 databases (`platform_database`).

## Network and failures

* No request at start or while idle. A scrape asks for the database once
  per system, then one request per picture.
* Without a network the search fails at once with the reason ("THE
  LIBRETRO DATABASE ... COULD NOT BE DOWNLOADED: Couldn't resolve host
  name"); the failure is kept for the system until the run ends, so the
  other games fail at once too instead of trying again. An answer that is
  not a database (a maintenance page) is reported and not kept.

# One checked gamelist write per run

* **ES**: GuiScraperMulti calls `updateGamelist` after every game it
  accepts[^es-multi]. **Batocera**: the background scraper journals each
  game in the recovery files and leaves the gamelists to the next save
  (exit, UPDATE GAMELISTS)[^bat-threaded]; MiSTerStation ported that.
* **Here** (Degauss: "at most one replacement per scrape run, after
  validating the complete proposed XML ... one timestamped ... `.bak`
  copy"[^degauss]): when a background run ends (finished, stopped or
  failed), each system it scraped has its gamelist written once
  (`gamelist::save_scraped_gamelist`), the recovery journal still
  protecting each game until then. A system without change is not
  written. As in ES's scraper, `SaveGamelistsMode` does not prevent it (a
  scrape is an explicit request to change the gamelists);
  `IgnoreGamelist` does.
* The write: the new content is read back with the gamelist reader
  (it must parse, have its `<gameList>` and hold every entry written:
  the kept ones and the changed ones), then the previous file is copied
  to `gamelist.xml.<number>-<YYYYMMDDTHHMMSS>.bak` next to it and synced,
  then the gamelist is replaced atomically (ES's write, AsyncFileIO
  included). If the content fails the check or the backup cannot be
  made, nothing is written (logged); the changes stay in memory and in
  the recovery journal, saved by the next ordinary save. A gamelist that
  cannot be read is left untouched, as ES leaves it.
* **Three backups** are kept per gamelist (`GAMELIST_BACKUPS_KEPT`), the
  oldest removed first: each is a whole copy (a large arcade gamelist is
  several megabytes on a small card), three cover the last runs. Degauss
  keeps them all.
* **Clock**: the backups are ordered by their number (the highest one
  there plus one), not by their date, so a clock at 1970 (no battery, no
  network) or set back never makes two backups collide nor removes the
  newest; the date is for the reader only.
* ES's other saves (exit, the metadata editor, `SaveGamelistsMode`
  "always") are unchanged: no check, no backup.

# Costs

| Feature | Unused | In use |
|---|---|---|
| MiSTer Artwork | nothing (a constant table) | per system scraped: its TSV tables (hundreds of kilobytes to a few megabytes), kept until the run or the search screen ends; per game a few `stat`s, the ROM read only when its name is unknown (up to 64 MiB), the pictures copied |
| Libretro | nothing | per system: its database once on the network (most a few hundred kilobytes, the largest 15 MB), parsed into memory (a few times its size) until the run or the screen ends; per game the pictures' requests |
| GAME ARTWORK DATABASES | nothing | opening reads `downloader.ini` and its drop-ins (as OPTIONAL DATABASES); a change writes Update_All's artwork file (and `downloader.ini` when it lists the pack), a removal reads Update_All's store (a few kilobytes) and writes it when its switch was on |
| Local searches | nothing | one short thread per search (as the ROM hash of ScreenScraper) |
| Checked gamelist write | nothing (only scraping runs) | at the end of a run, per gamelist: one more parse of its content, one copy of the previous file, one `readdir` for the backups |

Nothing is loaded, spawned or polled before the user scrapes with one of
these engines; the databases are dropped when the run ends
(`scraper::release_local_databases`, also when the manual search screen
closes).

# Deviations and decisions

* Degauss uses the databases as a **data source** of its own (a system
  "on Artwork Pack" shows the pack's pictures in place, never written to
  a gamelist). MiSTerStation has no such source: the databases are a
  scraper, their result written to `gamelist.xml` and the pictures copied
  (resized) to the media folders like any scraper's, so the themes,
  collections and the web API see them; a pack update changes nothing
  until the user scrapes again.
* Degauss's Libretro hashes always (CRC, MD5, SHA-1) and lists a name
  match whose hash disagrees for confirmation; MiSTerStation trusts the
  name first and uses the CRC only when the name fails (see above).
* Degauss keeps every backup; MiSTerStation keeps three.
* Libretro is left out of manual searches unless it is the selected
  engine or ticked (the owner's decision of 2026-12-18), so that a manual
  search never downloads a database on its own; Degauss has no
  multi-engine manual search.
* Not taken from Degauss: its per-system "Artwork Pack Match" overrides
  (the manual search does that here), its pack health warnings, its
  "prepared" caches (nothing is prepared: the tables are read when a
  scrape needs them).

# Verification

Unit tests (`cargo test`): `local_db` (ROM identity with and without
copier headers, zips, names, `file://` URLs, dates, the database cache
and its kept failures, the threaded search), `mister_artwork_scraper`
(every resolution step, MRA set names, siblings, manual searches, the UI
language's description, a system without database, the pictures copied
by the media downloads and a server's `file://` URL refused, the roots,
Update_All's sections and styles, short rows), `libretro_rdb` (every
MessagePack form, records, counts, malformed and deeply nested files),
`scraper` (Libretro in manual searches only when selected or ticked,
Batocera's exclusions read as before, what INCLUDED SCRAPERS saves),
`libretro_scraper` (one download then the saved copy, names then CRCs,
the offline failure kept, an invalid answer not kept, a local mirror,
UPDATE THE DATABASES online and offline, platforms and thumbnail names),
`http_req` (`file://` only when allowed, 404 for a missing file, paths),
`gamelist` (a run's checked write and its backup, numbering, the bound,
a clock at 1970 or set back, an invalid content refused),
`artwork_databases` (row values). No test reaches the network.

[^degauss]: Degauss README at 761a69f: Using MiSTer Game Artwork Databases, Scraping with ScreenScraper (gamelist backups), Scraping with Libretro (PolyForm Noncommercial: behaviour only)
[^pack-format]: MiSTer Artwork Pack: format specification (layout, TSV files, resolution steps, shared catalogues, distribution)
[^pack-readme]: MiSTer Artwork Pack README (styles, installing, credits)
[^update-all]: Update_All UpdateAll_2026-12-10_22.45.44: databases.py (ARTWORKDB_*, chipster6502_artwork_db_with_style), settings_screen_model.py (Game Artwork DBs)
[^lr-db]: libretro-database (rdb/, CC BY-SA 4.0)
[^lr-thumbs]: libretro-thumbnails (Named_Boxarts, Named_Snaps, Named_Titles)
[^lr-docs]: libretro docs: ROMs, playlists and thumbnails (thumbnail file names)
[^es-multi]: EmulationStation GuiScraperMulti::acceptResult (updateGamelist per game)
[^bat-threaded]: Batocera ThreadedScraper::acceptResult (saveToGamelistRecovery)
[^scrapers]: Scrapers porting notes
[^update]: MiSTer native updater (optional databases)
