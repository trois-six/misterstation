---
type: Porting Notes
title: "Batocera reference data: genres, tags, arcade sets, controller games and ROM hashes"
description: "The data files and tables behind genres, user tags, arcade names, light gun and wheel games, and the ROM hasher: what each file holds, when it is read and what it costs."
tags: [batocera, genres, tags, mame, arcade, lightgun, hashing, scrapers, data]
status: draft
sources:
  - { id: bato-genres, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/Genres.cpp, title: "Batocera Genres.cpp" }
  - { id: bato-filetag, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/FileTag.cpp, title: "Batocera FileTag.cpp" }
  - { id: bato-mamenames, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/MameNames.cpp, title: "Batocera MameNames.cpp" }
  - { id: bato-hasher, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/ThreadedHasher.cpp, title: "Batocera ThreadedHasher.cpp" }
  - { id: bato-api, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/ApiSystem.cpp, title: "Batocera ApiSystem.cpp (getMD5, getCRC32)" }
  - { id: bato-filedata, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/FileData.cpp, title: "Batocera FileData.cpp (checkCrc32, checkMd5)" }
  - { id: bato-ss, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/scrapers/ScreenScraper.cpp, title: "Batocera ScreenScraper.cpp" }
  - { id: bato-resources, resource: https://github.com/batocera-linux/batocera-emulationstation/tree/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/resources, title: "Batocera resources (genres.xml, gamesdb.xml, arcaderoms.xml)" }
  - { id: es-mamenames, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/MameNames.cpp, title: "EmulationStation MameNames.cpp" }
---

# Batocera reference data

Batocera knows more about games than ES: a tree of localized genres, user
tags, a larger arcade database, the games made for a light gun, a wheel, a
trackball or a spinner, and the hashes of the ROMs. MiSTerStation has the
same data and the same behavior. ES's MAME name files keep answering for
every set they know, and a file is read only when something asks for what
it holds.

## Module mapping

| Batocera | Rust |
|---|---|
| `Genres` (`init`, `getGameGenres`, `genreExists`, `fromGenreName`, `getGameGenre`, `genreStringFromIds`, `getGenreFiltersNames`, `convertGenreToGenreIds`), `GameGenre::getLocalizedName`, `GENRE_*` | `app::genres` (module functions on the lazily loaded `Genres`; `GameGenre`, `GenreLocale`, `GENRE_*`) |
| `FileTag::Values`, `FileTag::getDisplayIcons` | `app::file_tag::{values, get_display_icons}`, plus the editor helpers `editor_label`, `selected_names`, `join_names` |
| `MameNames` (`getRealName`, `isBiosOrDevice`, `isVertical`, `isLightgun`, `isWheel`, `isTrackball`, `isSpinner`), `ArcadeRomType` | `core::mame_names::{get_real_name, is_bios, is_device, is_bios_or_device, is_vertical, input_flags, is_lightgun, is_wheel, is_trackball, is_spinner, ArcadeRomType}` |
| `ApiSystem::getMD5`, `getCRC32`, `Utils::FileSystem::getFileMd5`, `getFileCrc32`, `Utils::Zip::ZipFile` (hashing part), `SystemData::shouldExtractHashesFromArchives` | `app::hasher::{get_md5, get_crc32, get_file_md5, get_file_crc32, should_extract_hashes_from_archives}`, `core::utils::zip` (shared, see [core utilities](core-utils.md)) |
| `ScreenScraperRequest` ROM part (`&md5`, `&crc`, `&romtaille`) | `app::hasher::{screen_scraper_rom_query, RomQueryParams, RomQuery}` |
| `FileData::checkCrc32`, `checkMd5`, `ThreadedHasher` (`start`, `stop`, `isRunning`, `checkCloseIfRunning`, `pause`, `resume`) | `app::hasher::{start, stop, is_running, check_close_if_running, pause, resume, HasherRun, HashSpec, CRC32, MD5}` |

## Data files

Copied unmodified from Batocera's `resources/`[^bato-resources] (MIT,
credited in `LICENSES/batocera-data.txt`):

| File | Size | Content |
|---|---|---|
| `resources/genres.xml` | 38 KB | 149 genres (one commented out), ScreenScraper ids, one level of sub-genres, names in English, French, German, Spanish, Portuguese and Japanese, alternative names |
| `resources/gamesdb.xml` | 213 KB | 2,967 games of 32 systems with their light gun, wheel, trackball and spinner (`arcade`: MAME set names; others: normalized names); upstream commit d9649ec3 |
| `resources/arcaderoms.xml` | 4.6 MB | 61,114 MAME 0.280 sets: display name, BIOS, device, vertical and `cloneof` (read for the [versions of a game](batocera-versions.md)); upstream commit e9dc3ceb. It starts with a UTF-8 BOM, which the reader skips |

Batocera's flag images are not among them: their origin is not recorded in
Batocera's repository. The region flags in `resources/flags` are SVGs of
the flag-icons project.

## Genres

* The genres are parsed on the first call of any `genres` function
  (Batocera parses them at startup on its thread pool), into a
  `OnceLock`: file order, an id map, and a name index of upper-cased
  names in every language, `PARENT / CHILD` paths and alternative names
  (top-level names in Batocera's order French, German, English, Spanish,
  Portuguese, Japanese; sub-genre names added in a second pass without
  overwriting)[^bato-genres].
* `convert_genre_to_genre_ids` maps the free-text `genre` to the
  in-memory `genres` metadata: the whole text, else each `,` part, else
  the last `/` piece of a part naming a genre; ids ascending, joined by
  `,`; unknown genres leave `genres` untouched (debug log
  `UNKNOWN GENRE : ...`).
* Batocera converts every game's genre when the gamelists load; here
  `game_genre_ids` / `genre_filter_ids` derive the ids on demand (the
  in-memory `genres` ids when set, else the conversion of the genre
  text, nothing written), for the genre filter and the per-genre
  collections; a game without genre answers without loading the table.
* The localized names follow `system.language` (`fr`, `pt`/`br`, `de`,
  `es`, `ja`, else English), read once per run like Batocera.
* The tree uses indexes into the genre list instead of Batocera's
  pointers; `parent_of` / `children_of` give the links.

Cost: nothing until used; then one parse of 38 KB (a few ms on the
DE10-Nano) and ~60 KB resident. A conversion is one or a few hash-map
probes on an upper-cased copy of the genre.

## User tags

A constant table of nine tags (`FINISHED`, `IN PROGRESS`, `DROPPED`,
`ON HOLD`, `SLOW`, `NOT WORKING`, `BUGGY`, `LIKED`, `DISLIKED`) with their
icon-font glyphs[^bato-filetag]. Stored in the `tags` metadata as a comma
list. No cost.

## Arcade sets and controller games

ES's `mamenames.xml`, `mamebioses.xml` and `mamedevices.xml` are still
read at startup by `mame_names::init` exactly as ES does[^es-mamenames].
Batocera replaced them by `arcaderoms.xml` and `gamesdb.xml`[^bato-mamenames];
here the three lookups ES has are merged:

* for a set ES's files know (in any of the three), ES's answer. ES's
  files are not entirely sorted, so ES's binary search misses some names
  they list (`tms5220` is not a device for ES): whether a name is listed
  is checked exactly, through a sorted index of the three lists built on
  the first miss (~200 KB, a few ms), and ES's (quirky) answer kept for
  every listed name;
* for any other set (MAME sets newer than ES's list, the `arcade` games
  of `gamesdb.xml`, or a setup without ES's files), Batocera's: display
  name (`arcaderoms.xml`, then `gamesdb.xml`), BIOS and device flags.

`is_vertical` and the input-device flags are Batocera's only.

`input_flags(name, system, is_arcade)` returns the four input flags at
once (Batocera evaluates `isLightgun`, `isWheel`... separately, each
scanning the system's list): for an arcade system, the `arcade` entry of
`gamesdb.xml` when the set has one, nothing when `arcaderoms.xml` knows
the set, otherwise (as for other systems) the flags of the system's id
equal to its normalized name when there is one, whatever its flags
(a game listed in `gamesdb.xml` takes only its own classification, not
that of a shorter id it contains), else the union of the flags of the system's ids its
normalized name contains. Callers should cache the result per game (one
`u8`). The system tables keep every id of a system that has games with
an input device (184 more entries for the ids without one, Batocera's
`mNonArcadeGames`), sorted, so the exact lookup is a binary search.

`gun_type(name, system)` (not in Batocera's ES, whose `configgen` reads
it) returns the peripheral a non-arcade game's `<gun type="...">` names
(`justifier`), from the longest id its normalized name contains: the
MiSTer Sinden cores choose the game's gun with it ([MiSTer
notes](mister.md#what-a-gun-launch-writes)). It is read only for
a light gun game launched on a Sinden core; the dozen such entries are
kept with the parsed file.

### When the files are read

The two databases and ES's three files are 9 MB together, seconds of
reading and parsing on an SD card and a Cortex-A9. Three things keep them
closed most of the time.

* **On demand.** `gamesdb.xml` is parsed at the first controller or name
  lookup ES cannot answer (6 ms on a PC, about 60 ms estimated on the
  DE10-Nano; about 100 KB kept). `arcaderoms.xml` is parsed only for
  arcade lookups ES's files cannot answer, for `is_vertical`, or for an
  arcade system that has games of its own in `gamesdb.xml`. It is read by
  a flat scan of its bytes (`ArcadeRoms::read_flat`) into one string arena
  and a sorted array of 12-byte records, 2.8 MB resident. A DOM parse of
  the same file costs about 11 MB more at the peak and 1 s on the
  Cortex-A9; it remains the fallback for a file of another shape.
  Batocera loads the file at startup into a hash map of about 8 MB.
* **Known ids.** `build.rs` makes two Bloom filters from the five bundled
  files (`mame_names::known_ids`, 262 KB in the binary): the names a
  lookup can find (about 57,000) and the BIOS and device sets (about
  7,000). A name they rule out answers at once, exactly as the files
  would: MiSTer's `arcade` system looks up hundreds of `.mra` names and
  folders (`_alternatives`, `Pac-Man (Midway)`...) that no database lists,
  and would otherwise read all five files at each start. The filters are
  used only when the files have the bundled copies' sizes (one `stat`
  each, once), so a user's own copy is always read. One false "maybe"
  reads the files, hence their size: 32 and 48 bits a name and 16 hashes
  give about one in 3 million unlisted names, and one in 500 million for
  BIOS and device sets, where 24 bits a name gave one in 100,000, too many
  for a large library.
* **Shape of the ids.** With the same condition, a name with characters or
  a length no id of the bundled files has is answered without them.

A gamelist that names its games makes most lookups unnecessary: the scan
creates its files unnamed and names only those the gamelist leaves without
a name (`FileData::new_unnamed`, `name_if_unnamed`), with the names ES's
constructor gives. Hiding the BIOS and device sets asks
`may_be_bios_or_device` first: for a name the filters let through, it reads the
names of those sets (about 11,000, 150 KB) by a plain scan of the files,
and only a candidate goes to the tables. A file the scan cannot be sure
about disables this shortcut.

ES logs the "Parsing XML file" lines of its files at every start;
MiSTerStation logs them when a lookup reads them. What this saves at
startup is in [performance](../performance.md#starting).

A controller lookup of a game that is not an arcade one searches the
system's sorted ids, then scans them when none is equal: a few
microseconds.

## ROM hasher

* `get_md5` / `get_crc32` (any thread, blocking): the file streamed
  through a 64 KiB buffer; the CRC32 covers the first 64 MiB
  (RetroArch's netplay limit)[^bato-filedata]. With
  `from_zip_contents` (`should_extract_hashes_from_archives`: not arcade,
  Neo Geo, Daphne, Dreamcast), a zip with a single ROM (`.txt` files and
  folders aside) gives the MD5 of the inflated ROM or the CRC32 of its
  header, a 7z the MD5 of `7zr x -so` or the first `CRC = ` of
  `7zr l -slt`[^bato-api]; anything else the file's hash.
* `screen_scraper_rom_query` (worker thread): the ScreenScraper search
  parameters[^bato-ss]: the cached MD5 (and CRC) of a ROM over 1 MiB,
  else the MD5 of the ROM (an `.m3u` playlist: of its first content file)
  up to 128 MiB, then `&romtaille=<size>`. The computed MD5 is returned
  (lower-case, as Batocera stores it) for the caller to cache in `md5`.
  ScreenScraper's ROM request (`screen_scraper::ScreenScraperRomRequest`)
  runs it on a short-lived thread.
* `start(HasherRun, silent)` (UI thread): Batocera's `ThreadedHasher`[^bato-hasher].
  The games needing a hash (empty metadata, or all with `force`) become
  jobs holding only their path, label and archive flag; `max(1, cores /
  2)` worker threads take them, update the progress card
  (`[system] name`, percent) and post the hashes to the UI thread, which
  stores them upper-case (`crc32`, `md5`, or a caller's `HashSpec` such
  as RetroAchievements' `cheevosHash`) and journals the game in the
  gamelist recovery; `on_game_hashed` follows (RetroAchievements sets
  `cheevosId` there). The last worker closes the card and the UI thread
  shows `completed_message`. `stop` ends the run after the current games;
  `pause` makes the workers wait on a condition variable.

Cost: nothing at startup and nothing on the UI thread but the job list
and the metadata writes; while a run is going, one worker thread on the
DE10-Nano, bound by the SD card (~6 s per 128 MB read). Archives are read by the
shared zip reader (`core::utils::zip`); the hasher opens them with `Options::MINIZ`: UTF-8 names, encrypted
entries listed (their header CRC is the CRC32, their MD5 is empty).

## Batocera bugs fixed

* `Genres::fromGenreName` returned the genre of the failed whole-name
  lookup (dereferencing an end iterator) when a `/` part matched: the
  matching part's genre is returned.
* `getIndexedName` kept the digits inside `(...)` and `[...]` tags (an
  operator precedence slip): `Duck Hunt (1985)` is `duckhunt`, not
  `duckhunt1985`.
* `getMD5` of a 7z piped `7zr x -so` into `md5sum`, giving the MD5 of
  nothing when `7zr` is missing (MiSTer): the archive itself is hashed
  then.

## Batocera quirks kept

* `fromGenreName` also tries a name without `/` trimmed, and
  `convertGenreToGenreIds` splits every part on `/` (both from a
  `find("/") >= 0` that is always true).
* The genre locale is read once per run; a `system.language` without `_`
  is compared as is (`FR` is English).
* Batocera's `GENRE_WHEEL`, `GENRE_TRACKBALL` and `GENRE_SPINNER` (ids
  that name other genres in `genres.xml`) are unused there and not
  ported.
* A set both BIOS and device in `arcaderoms.xml` is a device only.
* ScreenScraper: ROMs of 1 MiB or less are hashed again even with a
  cached MD5; the computed MD5 is lower-case while `checkMd5` stores
  upper-case; the "first" content file of a playlist is the first of the
  sorted set Batocera builds.
* `get_file_md5`: a read error ends the hash (the MD5 of what was read).

## Differences from Batocera

* Lazy loading of every data file (Batocera: genres and both arcade files
  at startup).
* ES's MAME files answer first (see above).
* `gamesdb.xml`: a system listed twice has its lists merged (Batocera
  keeps the last list of each kind; its checker script forbids
  duplicates).
* Upper-casing for genre names maps every character with a
  single-character Unicode upper case (Batocera: its own table).
* The 7z fallback extraction to a temporary directory (same `7zr`
  command, only reached when it already failed) is not done.
* The hasher stores a hash only when it changed, and journals the game
  only then.
* The archives of Lutro, Atomiswave and Naomi are looked into for hashing;
  Batocera hashes them whole, as other arcade sets.

## Who uses it

The genre filter and the per-genre collections use the genre ids
(`genres::genre_filter_ids`, see the
[sort and filter notes](batocera-sort-filter.md)), and `md_genre` and
`{game:genre}` show the database's localized names
(`genres::display_genre`). The arcade and controller flags are cached per
game in `FileData` (one byte). The computed `md5` of a scraped ROM is
stored by the ScreenScraper engine
([scraper engines](batocera-scraper-engines.md)), and the hasher's runs
are started by FIND ALL GAMES WITH NETPLAY/ACHIEVEMENTS and the
[RetroAchievements](batocera-retroachievements.md) indexing.

[^bato-genres]: Batocera Genres.cpp
[^bato-filetag]: Batocera FileTag.cpp
[^bato-mamenames]: Batocera MameNames.cpp
[^bato-hasher]: Batocera ThreadedHasher.cpp
[^bato-api]: Batocera ApiSystem.cpp (getMD5, getCRC32)
[^bato-filedata]: Batocera FileData.cpp (checkCrc32, checkMd5)
[^bato-ss]: Batocera ScreenScraper.cpp
[^bato-resources]: Batocera resources (genres.xml, gamesdb.xml, arcaderoms.xml)
[^es-mamenames]: EmulationStation MameNames.cpp
