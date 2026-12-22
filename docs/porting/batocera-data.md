---
type: Porting Notes
title: "Batocera reference data: genres, user tags, arcade and input-device game databases, ROM hashing"
description: "How MiSTerStation adds Batocera's genre ids and localized genre tree, user tags, merged arcade ROM database, light-gun / wheel / trackball / spinner game database and ROM hasher, with the bundled data files, their costs and the differences from Batocera."
tags: [batocera, genres, tags, mame, arcade, lightgun, hashing, scrapers, data]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-12-21T08:24:44Z }
sources:
  - { id: features, resource: /research/batocera/features.md, title: "Inventory of Batocera EmulationStation features (D6, D7, D11, D33, D34, G-6, S30)" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: bato-genres, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/Genres.cpp, title: "Batocera Genres.cpp" }
  - { id: bato-filetag, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/FileTag.cpp, title: "Batocera FileTag.cpp" }
  - { id: bato-mamenames, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/MameNames.cpp, title: "Batocera MameNames.cpp" }
  - { id: bato-hasher, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/ThreadedHasher.cpp, title: "Batocera ThreadedHasher.cpp" }
  - { id: bato-api, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/ApiSystem.cpp, title: "Batocera ApiSystem.cpp (getMD5, getCRC32)" }
  - { id: bato-filedata, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/FileData.cpp, title: "Batocera FileData.cpp (checkCrc32, checkMd5)" }
  - { id: bato-ss, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/scrapers/ScreenScraper.cpp, title: "Batocera ScreenScraper.cpp" }
  - { id: bato-resources, resource: https://github.com/batocera-linux/batocera-emulationstation/tree/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/resources, title: "Batocera resources (genres.xml, gamesdb.xml, arcaderoms.xml)" }
  - { id: es-mamenames, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/MameNames.cpp, title: "EmulationStation MameNames.cpp" }
  - { id: upstream, resource: /research/batocera/upstream-2026-12.md, title: "Batocera upstream review, December 2026" }
---

# Batocera reference data

Wave 1c of the Batocera features[^features]: D6, D7, D33, D34 and the
ROM hasher (D11, G-6, S30), re-implemented from Batocera's behavior,
Batocera's behavior by default[^decisions]. ES's files stay compatible:
ES's MAME name files keep answering for every set they know.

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
| `resources/gamesdb.xml` | 213 KB | 2,967 games of 32 systems with their light gun, wheel, trackball and spinner (`arcade`: MAME set names; others: normalized names); Batocera's copy of upstream d9649ec3[^upstream] (2026-12-16: Hikaru, Gaelco, Star Wars Racer, Rave Racer, Aqua Jet, Wave Runner, N64 racing sequels, Halo Fireteam Raven flags; Gun Survivor 2 and `swracer` flags removed) |
| `resources/arcaderoms.xml` | 4.6 MB | 61,114 MAME 0.280 sets: display name, BIOS, device, vertical (and `cloneof`, not read); Batocera's copy of upstream e9dc3ceb (2026-12-20). It starts with a UTF-8 BOM, which the flat reader skips as pugixml does (without it the file fell back to a pugixml DOM parse). The parsed table grows with the sets (about 15 %) and is only read for arcade lookups ES's files cannot answer |

The flag images of Batocera's `resources/flags` are not added here: no
item of this wave uses them (the region flags are V4, wave 2), and their
origin is not recorded in Batocera's repository.

## Genres (D6)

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

## User tags (D7)

A constant table of nine tags (`FINISHED`, `IN PROGRESS`, `DROPPED`,
`ON HOLD`, `SLOW`, `NOT WORKING`, `BUGGY`, `LIKED`, `DISLIKED`) with their
icon-font glyphs[^bato-filetag]. Stored in the `tags` metadata as a comma
list. No cost.

## Arcade ROM database (D33) and input-device games (D34)

ES's `mamenames.xml`, `mamebioses.xml` and `mamedevices.xml` are still
read at startup by `mame_names::init` exactly as ES does[^es-mamenames].
Batocera replaced them by `arcaderoms.xml` and `gamesdb.xml`[^bato-mamenames];
here the three lookups ES has are merged:

* for a set ES's files know (in any of the three), ES's answer: the
  differential tests against the reference ES build are unchanged. ES's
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
(upstream 2d9ba704 / ea3601b7[^upstream]: a game listed in `gamesdb.xml`
takes only its own classification, a shorter id it contains no longer
adds its flags), else the union of the flags of the system's ids its
normalized name contains. Callers should cache the result per game (one
`u8`). The system tables keep every id of a system that has games with
an input device (184 more entries for the ids without one, Batocera's
`mNonArcadeGames`), sorted, so the exact lookup is a binary search.

`gun_type(name, system)` (not in Batocera's ES, whose `configgen` reads
it) returns the peripheral a non-arcade game's `<gun type="...">` names
(`justifier`), from the longest id its normalized name contains: the
MiSTer Sinden cores choose the game's gun with it ([MiSTer
notes](mister.md), "Sinden cores: the gun set up"). It is read only for
a light gun game launched on a Sinden core; the dozen such entries are
kept with the parsed file.

Cost, free when unused:

* `gamesdb.xml` is parsed on the first input-flag or arcade-name lookup
  ES cannot answer (6 ms on the development PC, ~60 ms estimated on the
  DE10-Nano): ~2,900 boxed ids in sorted arrays (~100 KB).
* `arcaderoms.xml` is parsed only for arcade lookups ES's files cannot
  answer, `is_vertical`, or an arcade system that has games of its own in
  `gamesdb.xml`: one string arena and a sorted array of 12-byte records,
  binary-searched: 2.8 MB resident (2.2 MB of strings, 0.6 MB of
  records). It is read by a flat scan of the file's bytes
  (`ArcadeRoms::read_flat`, the shape of the bundled file: a `<roms>`
  root of empty `<rom .../>` elements, the five named references), the
  pugixml port parsing any other content as before; the test
  `bundled_arcade_roms_are_flat` checks both give the same sets. Before,
  the document cost ~11 MB more at the peak and ~1 s on the DE10-Nano's
  Cortex-A9 (0.1 s on the development PC); the flat scan keeps only the
  3.5 MB file in memory beside the tables and does a fraction of the
  work (estimated 0.1-0.2 s on the A9, to measure). Batocera loads it
  for any system, into a hash map of ~8 MB.
* Names no id can be (not in ES nor Batocera): MiSTer's `arcade` system
  names its `.mra` files through MAME names, and most installations have
  no gamelist for it, so every file was looked up at each start, and
  read and parsed ES's three files (4.2 MB) and `arcaderoms.xml`
  (3.5 MB) for stems (`Pac-Man (Midway)`, `1942 (Revision B)`) that no
  MAME id can match: about 8 MB read from the SD card (0.4-0.8 s cold),
  1-1.5 s of the loader's CPU before the first frame, 11 MB of peak heap
  and ~4 MB kept (estimated, to measure with `perf-stats` on the board).
  `get_real_name`, `is_bios`, `is_device`, `is_vertical` and the arcade
  branch of `input_flags` now first check the name against the shape of
  the ids of the bundled files (`ES_IDS`: `[a-z0-9_]`, at most 30 bytes;
  `ROM_IDS`: letters, digits, `_` and `-`, at most 32 bytes; pinned with
  the files' sizes by the test `bundled_ids_have_the_pinned_shapes`): a
  name of another shape answers as a set the files do not list, without
  reading them. The shape is used only when the files are the bundled
  copies (one `stat` each, once: a copy of another size, such as a
  user's override, is always read). `gamesdb.xml`, whose `arcade` ids
  have spaces and capitals, is still asked (~60 ms, already read for the
  input-device icons). Names and hidden sets are unchanged; the "Parsing
  XML file" lines of those four files are no longer logged on such a
  setup (ES logs them at every start, MiSTerStation already at the
  first lookup that needs them).
* A non-arcade lookup searches the system's sorted ids for its name,
  then scans them (a few hundred `contains` on a short string: a few
  microseconds) when none is equal.
* Loading an arcade or Neo Geo system needs neither table when its
  gamelist names its games (wave 6, phase B). The scan creates its files
  unnamed and names those the gamelist leaves without a name afterwards
  (`FileData::new_unnamed`, `name_if_unnamed`: same names as ES's
  constructor gives, nothing reads them in between). Hiding BIOS and
  device sets (`isArcadeAsset`) asks
  `mame_names::may_be_bios_or_device` first: a set is one only if
  `mamebioses.xml` or `mamedevices.xml` lists it, or `arcaderoms.xml`
  sets `bios` or `device` on it, so those ~11,000 names (read once by a
  plain scan of the three files, without a document, without logging;
  ~150 KB) answer "certainly not" for every other file; a candidate
  (`neogeo.zip`) is looked up in the tables as before. A file the scan
  cannot be sure about (not UTF-8, an attribute it cannot read, a value
  with a reference) disables the shortcut. On the `huge` home (1,334
  named arcade and Neo Geo games): `mamenames.xml` and `gamesdb.xml` no
  longer read (resource bytes 8.12 -> 3.78 MB, opens 17 -> 15), the
  tables never built (live heap -5.2 MB), and the "Parsing XML file"
  lines of the four files no longer logged at start-up (they appear at
  the first lookup that needs a table, as before for a setup without
  arcade systems).
* **Known ids** (start-up study, lever 5): `build.rs` makes two Bloom
  filters from the five bundled databases, `mame_names::known_ids`: the
  names a lookup can find (`<mamename>`, `<bios>` and `<device>` texts,
  every `id` of `arcaderoms.xml`, the `id`s of `gamesdb.xml`'s arcade
  systems: about 57,000), and the BIOS and device sets (`<bios>`,
  `<device>`, the `arcaderoms.xml` elements with a `bios` or `device`
  attribute: about 7,000). The names are taken generously (also trimmed,
  with references decoded); 32 and 48 bits a name and 16 hashes (262 KB
  in the binary) give about one false "maybe" in 3 million unlisted names
  and one in 500 million names of no BIOS or device set, which matters: a
  library names hundreds of files through them, and one false "maybe"
  reads the files (24 bits a name, a first try, gave one in 100,000, and
  the board's 744 `.mra` stems hit one). When the five files at their resource paths
  have the bundled copies' sizes (one `stat` each, once), a name the
  filters rule out answers at once: `get_real_name` gives the name
  itself, `is_bios`, `is_device` and `may_be_bios_or_device` are false,
  exactly what the files answer for it. A test checks that every name the
  program's own readers find in the bundled files is in them. On the
  board's real library, MiSTer's `arcade` system read the three files of
  the BIOS and device candidates for its `.mra` files (`ASO`,
  `megaforcu`: some have an id's shape), then all five databases (8 MB:
  `mamenames.xml`, `arcaderoms.xml` a second time, `gamesdb.xml`) to name
  what its gamelist leaves unnamed, mostly folders no database lists
  (`_alternatives`, `cores` and the 360 folders under `_alternatives`,
  `_APB`, `_720_Degrees`...). Measured in the
  [start-up study](../research/startup-large-library.md) ("Levers
  applied").

## ROM hasher (D11, G-6, S30)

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
DE10-Nano, bound by the SD card (~6 s per 128 MB read). Dependencies:
`md5` (pure Rust, no dependency, ~5 KB of code), `crc32fast` and
`flate2` (already linked through `png`, same versions). Binary size: no
change until the hasher is called (the ARMv7 release binary is
6,203,008 bytes, the unreferenced code being dropped by LTO); once
wired, an estimated 20 to 30 KB (MD5, the zip reader, the run logic).
The zip reader is now the shared `core::utils::zip` (one copy for the
hasher, the CBZ viewer, the content installer and the MiSTer updater);
the hasher opens archives with `Options::MINIZ`: UTF-8 names, encrypted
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
* Lutro, Atomiswave and Naomi have no platform id in ES's list, so their
  archives are extracted for hashing until such ids exist.

## Integration left to other modules

Done in the [integration pass](batocera-integration.md): the MAME input flags and the vertical flag
cached per game in `FileData` (one byte). Done since: the metadata
editor's TAGS and GENRES rows (`gui_meta_data_ed.rs`), the ScreenScraper
hash hook storing the computed `md5` (`screen_scraper_extensions.rs`),
`hasher::start` from FIND ALL GAMES WITH NETPLAY/ACHIEVEMENTS and the
RetroAchievements indexing (`retro_achievements.rs`), and
`genres::convert_genre_to_genre_ids` on first use by the collections and
the metadata editor.

The genre filter and the per-genre collections use the genre ids
(`genres::genre_filter_ids`, see the
[sort and filter notes](batocera-sort-filter.md)), and `md_genre` and
`{game:genre}` show the database's localized names
(`genres::display_genre`).

## Verification

* Unit tests: `app::genres::tests` (tree, localized names, name index,
  conversion, filters, bundled file), `app::file_tag::tests`,
  `core::mame_names::tests` (Batocera parsing, merged lookups, input
  flags, bundled files), `app::hasher::tests` (files, zip archives
  built in the test, 7z listing, ScreenScraper query, background run).
* The ES reference tests (`es_reference_data` `MameNames`,
  `es_reference_gamelist`) still pass: every name they check is known to
  ES's files or to neither database.

[^features]: Inventory of Batocera EmulationStation features (D6, D7, D11, D33, D34, G-6, S30)
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^bato-genres]: Batocera Genres.cpp
[^bato-filetag]: Batocera FileTag.cpp
[^bato-mamenames]: Batocera MameNames.cpp
[^bato-hasher]: Batocera ThreadedHasher.cpp
[^bato-api]: Batocera ApiSystem.cpp (getMD5, getCRC32)
[^bato-filedata]: Batocera FileData.cpp (checkCrc32, checkMd5)
[^bato-ss]: Batocera ScreenScraper.cpp
[^bato-resources]: Batocera resources (genres.xml, gamesdb.xml, arcaderoms.xml)
[^es-mamenames]: EmulationStation MameNames.cpp
