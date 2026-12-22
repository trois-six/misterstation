---
type: Porting Notes
title: "Porting notes: Degauss's library features (multi-game zips as folders, arcade games without ROMs hidden)"
description: How MiSTerStation re-implements two library features of the Degauss MiSTer frontend from its documented behaviour, a zip holding several games shown as a folder of them and a zip holding one listed as that game, launched through Main_MiSTer's zip paths, and the arcade MRAs whose ROM zips are missing hidden from the game lists, with Degauss's rules, the deviations, the library index, the costs and the tests.
tags: [porting, degauss, mister, zip, arcade, mra, gamelist, library-index]
status: draft
generated: { by: claude-code/claude-opus-5-6, at: 2026-12-22T15:00:00Z }
sources:
  - { id: degauss, resource: "https://github.com/giancarloerra/Degauss/blob/v1.3.4/README.md", title: "Degauss README v1.3.4: ZIP libraries, Neo Geo ROM sets, Options → Library (PolyForm Noncommercial: behaviour only)" }
  - { id: degauss-zip, resource: "https://github.com/giancarloerra/Degauss/blob/v1.3.4/docs/zip-libraries.md", title: "Degauss docs/zip-libraries.md v1.3.4 (behaviour only)" }
  - { id: main-file-io, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/file_io.cpp", title: "Main_MiSTer file_io.cpp (FileIsZipped, findPrefixDir)" }
  - { id: main-mra, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/support/arcade/mra_loader.cpp", title: "Main_MiSTer support/arcade/mra_loader.cpp (set_arcade_root, get_arcade_root, the rom and part zips)" }
  - { id: es-system, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/SystemData.cpp", title: "ES SystemData.cpp (populateFolder)" }
---

# Scope

The owner's decision of 2026-12-14 ("every Degauss feature we lack"):
two features of Degauss's library[^degauss], re-implemented from its
README and its ZIP notes[^degauss-zip] (its code is not used), on top of
the 1:1 ES scan (`populateFolder`[^es-system]) and the MiSTer launcher.
Neither changes what ES or Batocera does by default.

| Feature | Setting (default) | Row | Code |
|---|---|---|---|
| Multi-game zips as folders | `MiSTerZipFolders` (off) | UI SETTINGS > GAMELIST OPTIONS > SHOW MULTI-GAME ZIPS AS FOLDERS | `src/app/mister/zip_library.rs`, `src/app/system_data/mister_scan.rs` |
| Arcade games without ROMs hidden | `MiSTerHideArcadeWithoutRoms` (off, as Degauss) | UI SETTINGS > GAMELIST OPTIONS > HIDE ARCADE GAMES WITHOUT ROMS | `src/app/mister/arcade_roms.rs`, `src/app/system_data/mister_scan.rs` |

The rows show on a MiSTer only (`framebuffer::is_mister`), in ES's form
of the menu; a change reloads the game lists when the menu closes (the
`reload_games` flag of the menu's finalizer).

# Multi-game zips as folders

## Degauss's rules followed

* A system that does not launch a zip whole reads each zip as a library:
  several games the system launches make a folder, its internal folders
  taken from the members' paths (explicit folder records or implied by
  the paths); a system already launching zips keeps the archive as one
  game; a Neo Geo zip the catalogue names is a ROM set, never opened.
* A game is launched through Main's zip path,
  `<folder>/<archive>.zip/<folder>/<game>`, nothing extracted: Main's
  `FileIsZipped` cuts the path after its first `.zip`[^main-file-io] and
  miniz finds the member by its stored bytes, ASCII case ignored.
* What Main cannot open is left out (`zip_library::games`):
  * the whole archive when its central directory does not hold together
    (truncated, a bad signature, count, size or offset, invalid ZIP64
    data), a member's data lying past the archive's end, a masked local
    header (general purpose bit 13), or an archive path holding a `.zip`
    earlier (Main would open another file) or a control character;
  * a member alone when it is encrypted, compressed with a method other
    than stored or deflated, a nested archive (a `.zip` in its path), a
    symbolic link, a name with a traversal or empty segment, a backslash
    or colon, a control character or leading or trailing whitespace, a
    name over 260 bytes or a full path over 1,023 (Main's buffers), a
    name that is not UTF-8 (whatever the UTF-8 flag says: the raw bytes
    are what Main compares), and every member of a group whose paths are
    the same without ASCII case, or a file whose path is also a folder's
    (Main's lookup could land on either: none is chosen).
* At most 100,000 members and 16 MiB of central directory, checked before
  anything is allocated (`zip::Limits`); ZIP64 archives are read.
* Folders deeper than 12 levels below the system's folder (the folders
  holding the archive and the archive included) are left out with their
  games.
* Each member left out is logged
  (`MiSTer: zip <archive>: member <name>: <reason>`, the name escaped),
  and each archive left out (`MiSTer: zip <archive>: skipped: <reason>`),
  once per scan of the system (not at a reading from the library index,
  nor at a launch).
* A zip holding one game lists that game in the zip's folder, by its
  path in the zip (`Game.zip/inner.sms`, `Game.zip/In/inner.sms`: the
  same launch target as the zip had), its name the member's
  (`inner`)[^degauss-zip]; the owner's decision of 2026-12-22.
* Gamelist entries of the games bind to their full path
  (`./Pack.zip/Hand/Sonic.gg`, `./Game.zip/inner.sms`), a `<folder>` entry
  to the archive (`./Pack.zip`); an entry for a member that is not listed
  is "does not exist" as any missing file. A one-game zip's archive-level
  entry (`./Game.zip`) is its game's while it has none of its own
  (Degauss: "a single supported game retains existing archive/title
  metadata matching"; see "Existing entries" below).
* Before a launch the archive is opened again and the member looked up as
  Main looks it up (`zip_library::check_member`, from
  `unpack::launch_path`): a member gone or renamed since the scan, or one
  the scan would skip, is reported with its reason instead of handing
  Main a path it cannot open.

## Which systems

`zip_library::applies_to`: a system launched through MGLs (not
`mode="direct"`, not Main's Cores menu's) whose zips Main reads member by
member:

* the systems listing `.zip` whose core loads files whole (the 37
  console and handheld systems of the shipped catalogue whose zips are
  launched through their member, see [zipped games](mister-unpack.md));
* the systems loading ROM sets (the Neo Geo), for the zips its
  `romsets.xml` does not name.

Not: a system whose core mounts disc images (its zips are unpacked in
place on their first launch: a folder of discs read through the zip would
be unusable, every backward seek inflating the track again), a system
with a `<slot>` listing `.zip` (the core loads the zip itself), the
arcade system (`mode="direct"`), and the systems that do not list zips
(the computers: their disk images are mounted, read only from a zip).

## What the scan does

In `populate_folder_from`, for a zip (`ScanRules::zips`,
`SystemData::add_zip_library`), when the setting is on and ES's depth
limit lets the scan enter the zip as a folder:

| Games in the zip | System listing `.zip` | Neo Geo (zip not named by the catalogue) |
|---|---|---|
| none | a game, as before (ES's rule) | not listed, as before |
| one | the game by its path in the zip (`Game.zip/inner.sms`), in the zip's folder | the game by its path in the zip (`Lone.zip/Only.neo`) |
| several | a folder (`Pack.zip`) holding the games and their folders | the same |
| unreadable | a game, as before | not listed |

The folder and its games are "listed" (the gamelist reading finds them
without a `stat`), named as ES names files (the stem: `Pack`, `Sonic`).
Folders inside the zip follow ES's `IndexDirectoryDepth` too.

A one-game zip's game sits in the folder holding the zip, keyed in it by
its path from that folder (`Game.zip/inner.sms`, `FileData::child_key_in`)
instead of its name: two zips holding a member of the same name
(`A.zip/game.sms`, `B.zip/game.sms`) are two games, and
`gamelist::find_file` finds it by its path (a segment not found is looked
up with the rest of the path, one more hash lookup on a miss only). Any
other file is keyed by its name, as in ES; the check costs a search for a
`/` in the name. The library index stores such a game by its full path
(not relative to its folder), as it stores any path that is not
`<folder>/<name>`.

## Existing entries

What binds to a zip's path when the switch is turned on, for a zip that
holds one game (the owner accepted that links may be lost; the cheap,
safe parts are kept):

| What | Switch on | Switch off again |
|---|---|---|
| `gamelist.xml` entry `./Game.zip` (name, scraped media, favorite, hidden, play count...) | the game's metadata, in memory, when the gamelist has no `./Game.zip/<member>` entry (the game's own entry wins, wherever it is in the file); not marked changed, so nothing is written | the zip's, unchanged |
| A change to the game (favorite, play, edit, scrape) | written as its own entry, `./Game.zip/<member>` (ES's normal save adds an entry for a changed file); the `./Game.zip` entry stays as it was, as Degauss never overwrites the archive-level row | the zip's own entry is used again; the member's entry stays in the file, "does not exist" while off |
| Favorites | follow, they are the `favorite` metadata | the zip's |
| Custom collections naming `.../Game.zip` | show the game (looked up when the zip is not found: the games listed in place of their zip, mapped once per collection file); a collection saved while on names the member | a collection naming `.../Game.zip/<member>` shows the zip (the archive of a member path not found), once |
| The automatic collections (last played, most played...) | from the metadata, so they follow it | the zip's |
| Per-game options (`<system>["Game.zip"].<key>`) | not carried (keyed by file name: `<system>["inner.sms"]`) | the zip's again |
| The zip's `<folder>` entry (a zip that held several games) | ignored, nothing created | unchanged |

Two limits: with `ParseGamelistOnly`, a `./Game.zip` entry still lists the
zip itself (nothing is scanned); and an unsaved change of `./Game.zip`
recovered after a crash replaces the game's own entry when the switch was
turned on in between.

Nothing rewrites `gamelist.xml` to move an entry: the user's file changes
only through ES's and Batocera's normal saves. The gamelist tools keep
both kinds of entries: UPDATE GAMELISTS' packing keeps an entry whose
path goes through a zip that exists (no `stat` finds a member: before,
it removed the entries of every game inside a zip, a bug of the first
version fixed here), and CLEAN GAMELISTS keeps the entry of a zip listed
as its game and those of a zip's games while the zip is listed whole.
The launch target, so Main's saves and save states (named after the
member), are the same either way.

Costs: free while off (the zip lookups in the gamelist reading, CLEAN
GAMELISTS and the custom collections run only when a zip's path is not in
the tree, and then read the setting and stop). On, the map of the games
listed in place of their zip is made once per gamelist reading, at the
first zip entry the tree does not hold (one pass over the system's games,
a string search per path), and dropped after it.

## Deviations from Degauss

* **Off by default** (Degauss always reads its zips): reading every zip's
  central directory at a scan is I/O ES does not do, and the project's
  rule is that an addition costs nothing until the user turns it on; the
  small Degauss features are opt-in for the same reason.
* **A damaged zip of a system listing zips stays listed** (Degauss skips
  it): ES lists files by their extension; the launch then reports the
  error. The Neo Geo's (not listed by ES) is left out, as Degauss.
* **Per-game options do not follow** a one-game zip's game (keyed by
  file name); Degauss has none.
* **No pictures on the folder row** from the one game it holds, unless
  FOLDER ARTWORK FROM A SINGLE GAME is on (see the
  [navigation features](degauss-navigation-features.md)): ES's folder rows
  use the folder's own gamelist entry.
* **No report screen**: the skips go to the log only (Degauss's rebuild
  dashboard, `--report` and `--audit` have no equivalent).
* **Scraping** a game of a zip hashes its member (`hasher::zip_member`:
  MD5 and CRC-32 for ScreenScraper and the local databases); the
  RetroAchievements hash of such a game is not computed (it reads the
  archive as one file).
* **DELETE GAME** is not offered for a game of a zip (it is not a file of
  its own).

## Owner decisions

* 2026-12-14: both features, off by default.
* 2026-12-22: a zip holding one game lists its game, as Degauss (the
  first version kept the zip as one game); zip folders stay **off by
  default**; the Neo Geo zips its catalogue does not name are listed by
  their games (as folders, or the one game) as they are; a zip or MRA
  edited in place (same name) is seen at the next scan (a folder change,
  the setting changed, UPDATE GAMELISTS), as described in "The library
  index".

# Arcade games without ROMs

## Degauss's rules followed

Degauss's Options → Library → Hide Arcade Games with Missing ROMs[^degauss]:
off by default; on, the arcade games at the top of the arcade folder
whose required ROM zip is absent are hidden; embedded ROMs, uncertain
entries and sub-folders stay visible; no file is removed and no zip
opened; switching it off restores the list.

## What a required zip is (Main's loader)

`arcade_roms::required_zips` reads the MRA as Main's
`mra_loader.cpp`[^main-mra] does: inside a `<rom>`, each `<part>` with a
`name` is read from its own `zip` attribute, else its `<rom>`'s, a
`|`-separated list Main tries in order, so one present is enough. A part
with hexadecimal data (no `name`) needs nothing; a part outside a `<rom>`
is ignored, as Main ignores it.

Where Main looks (`set_arcade_root`, `get_arcade_root(0)`): its MAME root
is the folder holding the first `mame` folder `findGamesDir("mame")`
finds[^main-file-io], in its order (each USB drive's root then its
`games`, the network share, the CIFS share, the SD card: Update_All's
`/media/fat/games/mame`), else the MRA's arcade folder
(`/media/fat/_Arcade`); a zip is `<root>/mame/<zip>`, or `<root><zip>`
when it starts with `/` (Update_All's `/hbmame/<set>.zip`); `..` in a
name is resolved as text.

## What the scan does

`SystemData::misses_arcade_roms`, for an `.mra` at depth 0 of a system
listing `.mra` files (not Main's Cores menu's systems: favorites and
cores): the first such file reads the setting and, when on, makes the
check (`arcade_roms::Check`: the MAME root found once); each MRA is read
(at most 4 MiB, one buffer for the scan) and each zip's folder listed
once per scan, the names compared without case as the SD card's exFAT
does. A game whose requirement has no zip present is not added (a debug
log line names the zip).

Visible whatever the ROMs: the MRAs of sub-folders (`_Alternatives`,
`_Organized`...), an MRA holding its ROMs, and one this cannot tell about:
unreadable, over 4 MiB, a part naming no zip, a zip name that is not a
`.zip` (Main also reads a plain folder of ROM files by that name).

## Deviations from Degauss

* Presence is compared without case (exFAT's rule): on a case-sensitive
  USB drive a zip differing by case counts as present (the game stays
  visible, the safe side).

# The library index

Both features read game files' content (a zip's central directory, an
MRA), which only the [library index](library-index.md) keeps from one
start to the next. A scan that reads such content notes it once
(`library_index::note_content_read`): during a build, a `DEP_CONTENT`
input is recorded, which gives the system an index even without a
gamelist (the other systems without a gamelist still get none); outside
one, the system is queued for a build. That input is always valid:
Degauss's rule, the content is read again when the system is scanned
again, which happens when a folder the scan listed changes (a zip or an
MRA added, removed or renamed; a ROM zip added or removed in a listed
ROM folder), when the setting changes (a recorded input), and with
UPDATE GAMELISTS (always a scan). A zip rewritten under the same name, or
an MRA edited in place, is seen at the next of those: one `stat` per game
at each start would be the price of seeing it sooner.

# Costs

Free when unused: with both settings off, a scan reads the setting once
per system holding a zip (or a top-level MRA), nothing else; no thread,
no timer, nothing kept.

On, estimated for the DE10-Nano (not measured on the board yet):

* **Zips**: per zip, one `open`, one `fstat`, a 22-byte read of the end
  record and one read of the central directory (about 100 bytes for a
  one-game zip; seeks over FAT/exFAT chains are cached), the directory
  freed once its game paths are taken: roughly 0.3-1 ms per zip on the SD
  card, so 1-3 s for a 3,000-zip system at its first scan, then nothing
  while its index is valid (the folders are listed again as the index's
  check always does). Memory: one central directory at a time (16 MiB at
  most, a few KB in practice), plus the folder's nodes in the tree.
* **Arcade**: per top-level MRA, one `open` and one read (3-10 KB, up to
  4 MiB for MRAs carrying their ROMs as text), parsed by a scan of its
  tags without a DOM; one listing per ROM folder (`mame`, `hbmame`) and
  scan, kept as a set of lowercase names while the scan runs (about
  40 bytes a zip: 0.5 MB for 12,000 zips): roughly 1-2 s for the 3,000
  MRAs of a full `_Arcade` at the first scan, then nothing while the
  arcade system's index is valid; the index's check then lists `mame`
  and `hbmame` again (tens of milliseconds for 12,000 zips), and up to 16
  failed `stat`s find the MAME root.
* **Launch** of a game of a zip: its central directory read once more.

# Tests

* `mister::zip_library::tests`: which systems, Main's split, the games
  in order and the depth limit, every member rule, ambiguous groups, the
  archive-level refusals, the limits, the check before a launch.
* `mister::arcade_roms::tests`: the zips of an MRA (comments, CDATA,
  entities, quoted `>`, parts outside a `<rom>`, data parts), the
  systems, Main's MAME root order, presence from the listings (case,
  `/hbmame/`, `../hbmame/`, alternatives, folders, embedded and unreadable
  MRAs), the arcade folder as the root without a `mame` folder.
* `system_data::tests::degauss`: the scan with the setting off and on
  (folders, a one-game zip listed as its game, an unreadable zip, the
  gamelist binding), the zip's entry given to its game, the game's own
  entry first, a change saved to its own entry, the switch turned off
  again, two zips holding members of the same name, the gamelist tools
  keeping both kinds of entries,
  ES's depth limit inside a zip, the Neo Geo's zips, the hidden MRAs and
  the visible ones, the library index of a system without a gamelist (a
  zip added and the setting make it stale; a content change waits for
  the next scan).
* `collection_system_manager::tests::custom_collections_find_zips_as_they_are_listed`.
* `hasher::tests::games_inside_a_multi_game_zip`,
  `mister::unpack::tests` (the launch path of a game of a zip).

[^degauss]: Degauss README v1.3.4: ZIP libraries, Neo Geo ROM sets, Options → Library (PolyForm Noncommercial: behaviour only)
[^degauss-zip]: Degauss docs/zip-libraries.md v1.3.4 (behaviour only)
[^main-file-io]: Main_MiSTer file_io.cpp (FileIsZipped, findPrefixDir)
[^main-mra]: Main_MiSTer support/arcade/mra_loader.cpp (set_arcade_root, get_arcade_root, the rom and part zips)
[^es-system]: ES SystemData.cpp (populateFolder)
