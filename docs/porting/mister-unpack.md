---
type: Porting Notes
title: "Porting notes: zipped games on MiSTer (src/app/mister/unpack.rs)"
description: How MiSTer mode launches zipped cartridges through Main_MiSTer's zip paths and unpacks zipped (or 7z) disc images in place on their first launch, with the scope, the safety steps, the data that follows the game, the progress screen, the costs and the board measurements.
tags: [porting, mister, zip, launcher, gamelist, collections, saves]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-21T19:00:00Z }
sources:
  - { id: main-file-io, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/file_io.cpp", title: "Main_MiSTer file_io.cpp (FileIsZipped, FileSeek, FileGenerateSavePath)" }
  - { id: main-menu, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/menu.cpp", title: "Main_MiSTer menu.cpp (MGL file items)" }
  - { id: main-psx, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/support/psx/psx.cpp", title: "Main_MiSTer support/psx/psx.cpp (load_cue, psx_mount_save)" }
  - { id: main-cdi, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/support/cdi/cdi.cpp", title: "Main_MiSTer support/cdi/cdi.cpp (cdi_mount_save)" }
  - { id: main-saturn, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/support/saturn/saturn.cpp", title: "Main_MiSTer support/saturn/saturn.cpp (saturn_mount_save)" }
  - { id: main-chd, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/support/chd/mister_chd.cpp", title: "Main_MiSTer support/chd/mister_chd.cpp (CHD images read through libchdr)" }
  - { id: main-uef, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/support/uef/uef_reader.cpp", title: "Main_MiSTer support/uef/uef_reader.cpp (gzipped UEF tapes inflated)" }
  - { id: main-user-io, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/user_io.cpp", title: "Main_MiSTer user_io.cpp (user_io_file_tx, process_ss)" }
  - { id: msx-core, resource: "https://github.com/MiSTer-devel/MSX1_MiSTer/blob/master/MSX.sv", title: "MSX core MSX.sv (CONF_STR: slot 1 ROM load, F3)" }
  - { id: es-gamelist, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/Gamelist.cpp", title: "EmulationStation Gamelist.cpp" }
  - { id: es-csm, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/CollectionSystemManager.cpp", title: "EmulationStation CollectionSystemManager.cpp" }
  - { id: bato-loading, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiLoading.h", title: "Batocera GuiLoading.h" }
---

# Scope

Not an ES file: a MiSTerStation addition for MiSTer mode (the owner's
decision of 2026-11-21). ES and Batocera launch a zip through the
emulator's command; Batocera's `emulatorlauncher` extracts some archives
to a temporary folder at each launch. On a MiSTer the core is fed by
Main_MiSTer, which reads a member of a zip itself through a path that
goes through the archive (`<game>.zip/<member>`, `FileIsZipped`)[^main-file-io].

| Module | Role |
|---|---|
| `mister::unpack` | archive scope, member paths, the tiers (`classify`), the unpack (space, extract, verify, rename), the journal, memory cards, the member of a cartridge zip |
| `mister::unpack::ram` | the RAM tier: per-launch folders in `/tmp`, the launch's extracted game, its cleanup |
| `mister::unpack::sevenz` | 7z disc archives (`sevenz-rust2`, feature `mister-linux-update`) |
| `mister::spec` | `has_slot_for`, `mounts`, `mounts_any`: which slots read what |
| `mister::launcher::plan_with` | a zip launched through its member |
| `guis::gui_mister_unpack` | the launch hook, the progress popup, the error messages, the data follow-up (`adopt`) |
| `guis::gui_loading` | Batocera's busy popup, with a cancel added (`with_cancel`) |
| `gamelist::move_entry`, `collection_system_manager::replace_game`, `system_conf::move_game_settings` | the game's data moved to the new path |

# The rule (owner's decisions, 2026-11-21 to 2026-11-29)

**Extraction applies only to what MiSTer cannot read directly, or cannot
read at a usable speed.** What Main_MiSTer or a core opens itself is
launched as it is, never touched:

| Format | Read by | Treatment |
|---|---|---|
| zip, a member loaded whole (`type="f"`: a cartridge) | Main, through `<game>.zip/<member>` (`FileIsZipped`, miniz)[^main-file-io] | launched through the zip, at no cost (the "archive untouched" tier for free) |
| CHD (`.chd`) | Main (libchdr in `lib/libchdr`, `support/chd/mister_chd.cpp`) for the CD cores: PSX, Saturn, Mega CD, PC Engine CD, PC-FX, 3DO, CD-i, Minimig (CD32)[^main-chd] | launched as it is; never an archive (`unpack::archive_kind` knows `.zip` and `.7z` only) |
| UEF tapes (`.uef`, gzipped) | Main inflates them itself (`support/uef/uef_reader.cpp`, zlib)[^main-uef] | launched as it is (`.uef` is not an archive extension) |
| zip, a disc image (`type="s"`, mounted) | Main, but `FileSeek` backwards inflates the member again from its start[^main-file-io] (still so in the checked-out Main): every seek back on a 700 MB track costs seconds | not usable: extracted (below) |
| 7z | neither Main nor a core | extracted (below) |
| RAR | neither | not supported (owner's decision, 2026-11-29: no UnRAR dependency); the PC conversion tool could repack such archives as 7z later |

What is extracted follows one rule for cartridges and discs alike:

* **at most 64 MiB** (`ram::LIMIT`; a disc counts all its files, a
  multi-disc set all its discs): extracted at each launch to a
  per-launch folder of the tmpfs `/tmp`, the archive never changed
  ("7z cartridges" below for the details, which hold for discs too);
* **larger**, or an image the core mounts and writes to (a `.vhd`, a
  floppy: a RAM copy would lose its changes): unpacked in place on the
  first launch, with the journal, the space check, the read-back, the
  rename and the data that follows the game ("Disc images" below).

Exception: a zip cartridge always goes through Main's zip path, whatever
its size (Main reads it whole at the core's start; nothing to gain).

The limit: the largest cartridges of the listed systems are the N64's
(512 Mbit, 64 MiB; GBA 32 MiB, MSX 16 MiB, the others less), and the
DE10-Nano has about 440 MB available, shared with Main (board check of
2026-11-21: `MemAvailable` 442 MB), the tmpfs being half of the RAM: 64
MiB in tmpfs while the game runs, plus the 7z decoder's dictionary while
extracting (128 MiB at most, refused above), leaves Main and the core
their room. Most CD images are larger and keep the unpack in place.

# Cartridges: launched through the zip

A zip of a system whose core loads files whole (`type="f"` slots) is
listed (`.zip .ZIP` added to 37 console and handheld systems of the
shipped `es_systems.cfg`) and launched through the member a slot lists:
the MGL's `<file path="/media/fat/games/NES/Zelda.zip/Zelda.nes">`, which
Main opens in the archive as its own file browser does[^main-menu]
(`unpack::launch_path`, called by `plan_with`, so the startup game gets
the same path). The member is the shallowest one a `<slot>` lists, the
first by name (a default slot takes the first file). One read of the
central directory per launch; the archive is never changed.

Not listed: the Neo Geo systems and the arcade system (their zips are ROM
sets that Main loads as sets), the computers (their disk images are
mounted with random access, see below) and the NDS.

Shared folders: a file is listed by its extension, but a zip's is
`.zip` for every system, and telling them apart would mean opening every
zip at each start. Two cases:

* Systems with the same `<path>` (Game Boy, Game Boy Color and Mega Duck
  in `GAMEBOY`; NES and FDS; Master System and Game Gear in `SMS`; PC
  Engine and SuperGrafx; Atari 2600 and 7800; Jaguar and Jaguar CD; the
  three WonderSwan systems): one of them lists zips in the shipped
  `es_systems.cfg` (Game Boy, NES, Master System, PC Engine, Atari 7800,
  Jaguar, WonderSwan) and has the others' slots, with their `setname` or
  `rbf` (a Game Boy Color ROM in a zip under Game Boy still loads as
  GBC). No zip was listed before (`.zip` is new to the file), so no
  gamelist entry, favorite or collection of a zipped game sits under the
  other systems.
* A `folder=` a system borrows on a merged drive (SG-1000 scans the
  `SMS` and `Coleco` folders of the USB drives besides its own
  `SG1000`): at load, `system_data::assign_archive_owners` gives each
  folder two archive-listing systems scan to the system whose `<path>`
  it is (else the first scanning it), and the other skips that folder's
  archives (`SystemData::archive_skip_roots`; folders compared by the
  paths the game drives resolved, no `stat`). SG-1000 keeps the zips of
  its own folder. Nothing changes where no folder is shared.

A disc stays in its system: the system unpacking a zip lists the images
it unpacks (a test holds it), so the unpacked game is listed, after a
restart too, where the zip's entry, favorites and collections were. The
Jaguar folder's zips are the Jaguar system's: Jaguar CD discs are not
unpacked (unzip them by hand), since the unpacked `.cdi` would be listed
by Jaguar CD, not where the zip's entry was. The test
`shipped_zips_are_listed_by_one_system_per_folder` holds these rules.

Main's own split: `FileIsZipped` cuts a path after its **first** `.zip`
in any case (`strcasestr`)[^main-file-io], so a folder or file name
holding `.zip` before the archive's end (`Foo.zip.collection/`,
`My.Zip.Game.zip`, `.zipper/`) would make Main open the wrong file. Such
a path is refused at launch with a message to rename it
(`unpack::check_main_path`, for zips and plain files alike), and a disc
is not unpacked to such a path.

# 7z cartridges

Batocera libraries ship cartridge games as `.7z` (ColecoVision, MSX2...)
and Main cannot read a 7z, so the owner decided on 2026-11-28 to extract
them at each launch and keep the archive untouched (the card stays
usable under Batocera), and on 2026-11-29 to unpack in place, on its
first launch, a game too large for RAM.

* **Listed**: `.7z .7Z` for every system listing `.zip` in the shipped
  `es_systems.cfg` (46, MSX2 included: its `.rom .mx2` cartridges at the
  MSX core's slot 1 ROM loader, `F3`[^msx-core]), with the zips' rules: not for the
  Neo Geo and arcade systems, one system per shared folder
  (`system_data::assign_archive_owners` counts `.7z` as an archive). The
  gamelist entry, favorites, collections and the game's options stay the
  archive's in the RAM tier, exactly as for a zip.
* **The member**: the one a zip would give (`unpack::pick_member`, shared with
  `launch_path`): the shallowest file a `<slot>` lists, first by name,
  else the first file with a default slot. Every member is checked with
  the 7z rules first (codecs, dictionary, CRC-32, links, encryption,
  names), so an archive refused for a disc is refused for a cartridge.
* **RAM tier** (the member at most `ram::LIMIT`, 64 MiB): on the
  loading popup's worker, the tmpfs's free space is checked (`statvfs`,
  the member plus 4 MiB), the member is extracted to
  `/tmp/misterstation-archives/<pid>-<n>/<member's file name>` (one
  decoder thread, the CRC-32 checked by the decoder at the member's end,
  the other members of a solid block decoded and dropped), and the MGL
  names that file (`ram::register`, then `launch_path`). Not read back:
  the archive stays, nothing is lost if the copy is bad.
* **Cleanup**: the per-launch folder is removed once the menu core is
  back (`file_data::launch_mister_core`; Main reads a `type="f"` file[^main-user-io]
  whole at the core's start, and a disc while the core runs, so nothing
  goes earlier), when the launch fails, at the next launch of an archive
  (`gui_mister_unpack::start` empties the root) and at the next start
  (`es_main`, one failed `lstat` when there is nothing). The root is
  created as a folder and refused when it is a link (`/tmp` is writable
  by all); links are removed, never followed.
* **Over the limit** (and a mounted image the core writes to, whatever
  its size: a `.vhd`, a floppy; a RAM copy would lose its changes): the
  archive is unpacked in place as a disc is (below), into `Game/` with its
  layout, read back, the game's data moved to the unpacked file, then
  the 7z deleted. The unpacked file is then a plain cartridge file.
* **Saves and states**: Main names them after the loaded file's name
  (the part after the last `/`: `FileGenerateSavePath`,
  `FileGenerateSavestatePath`)[^main-file-io]; the extracted file has the
  member's name, so `<member>.sav` and `<member>_1.ss` are those of the
  same game launched through a zip (`Game.zip/<member>`), as a plain
  file, or unpacked in place. Main's cheats lookup gives the same file as
  for a zip (`cheats/<core>/<member>.zip`, nothing is next to the
  extracted file).
* **Not supported**: a 7z as the startup game (LAUNCH THIS GAME AT
  STARTUP: `/tmp` is empty at boot; refused with a log line, as a game
  whose MGL cannot be prepared); a zip whose member the core mounts and
  writes to (a `.vhd` in an MSX2 zip) is refused at launch with "unzip
  it" (Main would mount it from the zip, read only).

Costs: free when unused (one failed `lstat` at start); a launch reads
the 7z's headers (a few KB, LZMA-coded) once on the worker, and the save
states service reads them to find the core (`unpack::planning_path`), as
it reads a zip's central directory. The RAM used is the member's size in
tmpfs while the game runs, plus the decoder's dictionary while
extracting (128 MiB at most, refused above).

# Disc images: unpacked in place

A CD core (PSX, Saturn, Mega CD, PC Engine CD, PC-FX, 3DO, CD-i, CD32)
mounts its image (`type="s"`) and reads sectors where the
game asks. Main reads a zipped image too, but `FileSeek` backwards inflates
the member again from its start[^main-file-io]: every seek back on a
700 MB track costs seconds, the core is unusable. So a zipped disc of at
most 64 MiB is extracted in RAM at each launch (every file of the image,
below `<launch>/<archive's name>/`, the folder an unpack in place makes,
so the PSX and CD-i memory cards keep one name; the card a launch
through the zip made is renamed as below), and the first launch of a
larger one unpacks it **in place** and replaces the zip: the card never
holds two copies once done. A folder an unpack cut after its rename left
is finished in place whatever the size.

## What is unpacked

`ViewController::launch` asks `gui_mister_unpack::needs_check` first: a
zip (by its name) of a system with a mounting slot for a disc image
(`.cue .chd .iso .cdi .gdi .ccd .toc`); no I/O. Then, on the popup's
worker, `classify` reads the central directory:

* unpacked when every member is a disc image file (entry points, `.bin
  .img .sub .raw .wav .ogg .flac .mp3 .sbi .m3u`) or a harmless companion
  (`.txt .nfo .diz .md5 .sfv .sha1`), and at least one member is an
  entry point a mounting slot of the system lists;
* kept otherwise (a ROM set in a disc system's folder, a PSX `.exe`, a
  disc with other files): launched through the zip as a cartridge, never
  changed.

The game launched is the shallowest entry point, the first by name
(disc 1 of a multi-disc archive).

## 7z

Main cannot read a 7z at all, so the CD systems list `.7z` too and a 7z
disc archive is unpacked the same way (same scope, folder, safety steps
and data follow-up) with `sevenz-rust2`, the pure Rust reader the Linux
update already links (feature `mister-linux-update`, part of every
MiSTer build; without it `.7z` is not looked into and the launch fails
like any file without a slot). The build links its copy, LZMA, LZMA2,
branch filter (BCJ, BCJ2), and delta decoders only: an archive using
BZip2, PPMd, Deflate, Zstandard, Brotli, LZ4 or encryption is refused
from its headers, before anything is written, naming the method
("use LZMA or LZMA2"). One decoder thread; the LZMA/LZMA2
dictionary of every block is read from the headers and an archive
needing more than 128 MiB is refused (7-Zip's "ultra" level uses 64 MiB,
its largest 1.5 GiB); a solid archive is decoded once, in order; a
member without a CRC-32, a deletion item, encrypted content or a link
(Windows reparse point or Unix mode) refuses the archive. A 7z that is
not a disc archive is refused with a message (Main could not launch it).

## Where the members go

Into a folder named after the archive, the archive's own layout kept
below it: `Game.zip` holding `Game.cue` and its tracks becomes
`Game/Game.cue`, `Game/Game (Track 1).bin`... Why a folder and not files
next to the others:

* a cue sheet's `FILE` names are relative to the cue (Main's `load_cue`
  joins them to the cue's folder[^main-psx]): the archive's layout keeps
  them valid;
* the PSX and CD-i cores name the memory card after the game's
  **folder** (`psx_mount_save(last_dir)`, `cdi_mount_save(last_dir)`,
  extension kept)[^main-psx][^main-cdi]: games unpacked next to each
  other would share `saves/PSX/PSX.sav`. From the zip the folder was the
  archive (`saves/PSX/Game.zip.sav`); unpacked it is `Game/`
  (`saves/PSX/Game.sav`): `migrate_saves` renames the card (never over an
  existing one; an entry below a folder of the archive keeps its card's
  name). The other CD cores name saves and states after the image's own
  name (`FileGenerateSavePath(cue)`)[^main-saturn], which does not change.
* With Batocera's default folder view (`FolderViewMode` `never`) the list
  shows the game where the zip was; with ES's (`always`) it is in a
  folder of its name.

## Safety

This deletes user data, so the order is:

1. Checks before writing: encrypted members, compression methods Main
   cannot read either (only stored and deflated), names that are not
   UTF-8, symbolic links, absolute paths (`/`, `\`, `C:`), empty, `.` or
   `..` components, names equal without case (exFAT), a file holding
   another member, a path Main would split elsewhere (above): the
   archive is refused. The free space (`statvfs`) must hold every file
   and folder rounded up to the cluster size, plus 1 MiB, plus the room
   the data follow-up needs (twice the gamelist's size: it is rewritten
   next to its previous copy).
2. A hidden folder next to the archive, `.unpack-<name>` (neither ES nor
   Main lists dot-files), recreated empty; members written with
   `O_CREAT|O_EXCL`, inflated with their CRC-32 and size checked
   (`zip::EntryReader`), each file synced, then the folders.
3. Every file read back from the card (its pages dropped from the cache
   first) and its CRC-32 and size checked again.
4. `renameat2(RENAME_NOREPLACE)` of the hidden folder to `Game/`: an
   existing file or folder, even empty, is never replaced nor merged; the
   directory synced. On a file system without `RENAME_NOREPLACE`,
   `rename(2)` would replace an empty folder (and a check before it
   races), so `Game/` is claimed with `mkdir` (named in the journal) and
   the members moved into it one by one; on an error midway the claimed
   folder is removed with the hidden one (the zip still holds it all),
   after a power loss midway the journal names both and the next start
   removes them.
5. The game's data moved (below), then the zip deleted, the directory
   synced. When the gamelist cannot be written, nothing changes in memory
   and the zip stays (a message says why); when a collection file cannot
   be written, the game is launched but the zip stays. Either way the
   next launch of the zip finds the folder and finishes.

Until step 4 the back button cancels; on any error or cancel the hidden
folder is removed and the zip is untouched. A journal
(`~/.emulationstation/unpack.journal`, the hidden folder's path) is
written before step 2 and removed after step 4: after a power loss the
next start removes the folder it names (only a `.unpack-` folder; one
failed `open` at start when there is none). A power loss between steps 4
and 5 leaves the folder and the zip: the next launch of the zip finds a
folder holding every member with its size, reads it back against the
archive's CRC-32s (step 3 only) and finishes; a folder that differs
refuses the archive ("already exists").

## The game's data follows it

On the UI thread, once unpacked (`gui_mister_unpack::adopt`). When the
unpacked game was already there (the folder of an unpack interrupted
after the gamelist moved, a copy unpacked by hand, the zip copied back by
a sync tool), its own data wins: its gamelist entry and metadata are
kept, the zip's only fill what it lacks (an empty or default field, the
name when it is the file's), and the zip's entry is removed rather than
renamed into a second entry. The merge is computed once, in memory, and
the one gamelist entry is written from it (with the elements ES does not
know kept from both entries), so the memory and the file hold the same.
Otherwise:

* the gamelist: the `<game>` entry of `Game.zip` names `./Game/Game.cue`,
  every other element kept (unknown ones too), the archive's `crc32`,
  `md5` and `cheevosHash` dropped (they describe the zip's bytes; the
  hasher computes them again when asked); the file rewritten like a tool's
  (previous one kept as `gamelist.xml.old`), whatever `SaveGamelistsMode`
  says, since the file moved;
* in memory: a new game in the tree (its folder created like a gamelist
  entry's, `gamelist::find_or_create_file`) with the archive's metadata
  (name, play count, last played, play time, favorite, hidden, scraped
  media paths, scraper id, `cheevosId`...), indexed, the tree sorted; a
  pending recovery entry ("on exit" saves) moves to it;
* collections: in every loaded collection (automatic or custom) the new
  game replaces the zip's entry, a custom one saved at once; the file of
  a custom collection not loaded yet has its line rewritten (absolute or
  relative, as written);
* the game's own options (`<system>["Game.zip"].<key>`, MGL options and
  core choice included) and the startup game follow it;
* the memory card (PSX, CD-i) as above; the scraped media keep their
  names (the gamelist names them); Main's save states are named after
  the image, which keeps its name;
* the game list is rebuilt with the cursor on the new game, then the
  zip's entry leaves it.

Not followed: a Zaparoo/NFC tag written with the zip's path (the tag is
on the card, not readable here); the playlists of other front-ends.

## The progress screen

Batocera's busy popup (`GuiLoading`, the menu theme's frame and font)
with `EXTRACTING GAME 42% (280 / 663 MB)`, then `CHECKING GAME ...`; the
help bar shows the back button's CANCEL (MiSTerStation addition to
`GuiLoading`: `with_cancel`, the popup says CANCELLING... until the
worker stops). An error is a message box saying why (not enough space
with the megabytes needed and available, damaged archive, unreadable or
refused archive, a file or folder of the game's name exists). No
confirmation is asked before the first unpack: the owner wants the
replacement automatic; the zip is only deleted once the unpacked copy was
read back and checked.

# Deviations from ES and Batocera

* An addition: ES launches a zip through `<command>`; Batocera extracts
  some archives to `/userdata/extractions` at each launch and never
  changes the user's files. MiSTer mode replaces the zip of a disc game
  with its unpacked folder, once.
* `.zip` listed for the systems above in the shipped `es_systems.cfg`
  (MiSTer mode only).
* `GuiLoading` can be cancelled when its caller asks (`with_cancel`).

# Costs

* Free when unused: nothing runs for a game that is not a zip of a disc
  system; at start, one failed `open` of the journal (MiSTer mode).
* A cartridge zip: one read of the central directory per launch (the
  tail of the file and a few KB).
* An unpack: the central directory, one 1 MiB buffer and the inflater's
  32 KiB window; every 32 MiB the written pages and the archive's are
  dropped from the page cache (`fadvise(DONTNEED)`), each file synced at
  its end, so a 700 MB disc does not fill the RAM Main_MiSTer shares. One
  worker thread (the shared `GuiLoading` worker, started for the job and
  ended after). The UI thread is woken when the text changes (each MB or
  percent).
* The buffer is filled before each write: MiSTer mounts `/media/fat`
  `sync,dirsync`, so every `write` waits for the card and its FAT and
  folder entry; writing what the inflater hands out (often a few KB)
  made the extraction twice as slow (below).
* The read-back doubles the card reads of the unpack; it is kept because
  the zip is deleted right after (a fake-capacity card, for one, fails
  silently).

# Tests

`cargo test --lib mister::unpack gui_mister_unpack an_unpacked_game_takes_the_place spec::tests::shipped`
(the 7z tests with `--features mister-linux-update`, the `7z` tool making
the archives):

* scope: only zips of disc systems are looked into; ROM sets,
  cartridges, PSX executables, mixed archives and discs of a system that
  does not mount them are kept; the shallowest first entry point is
  launched;
* safety: traversal, absolute and drive paths, links, names equal on
  exFAT, a file holding a member, Deflate64, a damaged archive; free
  space in clusters; a CRC mismatch, a cancel in each phase and an error
  at each step leave only the zip; a power loss at each step is cleaned
  up by the journal; a power loss after the rename is finished by the
  next launch; an existing folder (other files, same names with another
  content, a file, one created during the unpack) is never replaced; a
  stale hidden folder is replaced; the journal removes only our folders;
* a cue sheet with two tracks (deflated and stored) and a companion
  unpacked, read back, then the zip removed;
* data: the gamelist entry moved with its unknown elements and without
  the archive's hashes, the metadata in memory, the game's options, the
  startup game; the collections (automatic, loaded custom saved, custom
  not loaded rewritten); the PSX memory card renamed, an existing one
  kept, the Saturn's untouched; an unpacked game already there keeps its
  scraped data and its single gamelist entry, the zip's filling only
  what it lacked; a gamelist that cannot be written changes nothing and
  keeps the zip; the room for the gamelist rewrite in the space check;
* paths: a zipped cartridge's member through the zip in the MGL, a
  default slot, nothing loadable, direct systems; where Main splits a
  path (`.zip` in a folder or file name), refused at launch and for an
  unpack; an existing empty folder never replaced, with or without
  `RENAME_NOREPLACE`; without it, a disc unpacked into a claimed folder,
  an error midway leaving only the zip, a power loss midway cleaned up
  by the journal, a memory card never replaced;
* folders: the archives of a folder two systems scan listed by the one
  whose `<path>` it is, the other keeping its own folder's
  (`archives_of_a_shared_folder_are_listed_by_one_system`); memory and
  gamelist holding the same merge;
* 7z: a cue sheet and two tracks (one empty) unpacked; a damaged member
  refused with the archive untouched; a link refused; BZip2, PPMd,
  Deflate and encrypted archives (headers clear or not) refused before
  any write; the dictionary sizes read from LZMA and LZMA2 coders;
* the progress and error texts; the shipped `es_systems.cfg` lists zips
  only where they are launched or unpacked, by one system per shared
  folder, which has the others' slots and an explicit slot for each of
  its own extensions.

# Board check

DE10-Nano, 2026-11-21, a release build (`mister-linux-update,music,ffmpeg`)
run from its own home with a one-system `es_systems.cfg` whose folder was
a scratch folder below `games/PSX`, the launches sent through the web API
(`POST /launch`); the scratch folder, the build and the save folders the
PSX core created were removed afterwards.

* A synthetic disc (`Test Disc.zip`, 1.9 MB: a cue sheet, two tracks,
  a `readme.txt`, 5.4 MB unpacked): unpacked in 1.1 s (0.8 s extracting,
  0.3 s checking) into `Test Disc/`, the zip deleted, no hidden folder
  nor journal left; the MGL named
  `.../Test Disc/Test Disc.cue` (`type="s"`), the PSX core started; back
  on the menu, the gamelist entry was `./Test Disc/Test Disc.cue` with its
  play count.
* A copy of a 663 MB PSX zip (34 members, 736 MB unpacked: a cue sheet
  and 33 tracks), the page cache dropped first:

  | Build | Total | Extracting | Checking | Worker CPU (user + sys) |
  |---|---|---|---|---|
  | writes of what the inflater returns, sync every 32 MiB | 283.9 s | 250.7 s | 33.3 s | 109 s |
  | same, without the periodic sync | 270.0 s | 237.2 s | 32.8 s | 101 s |
  | 1 MiB writes (kept) | **145.4 s** | **113.3 s** | 32.1 s | **81 s (54 + 27)** |

  With the kept build: the UI thread used 9.5 s of CPU over the 145 s
  (Batocera's busy animation and the text), the process' RSS stayed at
  22 MB (+0.5 MB while unpacking), `MemAvailable` went from 442 to 417 MB
  at worst, `Dirty` never above 84 KB (the card is mounted `sync`). For
  comparison on the same card: `cat` of the zip 28.7 s, busybox
  `unzip -p` to `/dev/null` 53 s (44 s user), `unzip -p` to a file then
  `sync` 164 s, `cp` of the zip 91 s. The PSX core started on the
  unpacked cue sheet.
* A planted journal naming a `.unpack-` folder: removed at the next start
  ("an unpack was interrupted, cleaning up ..."), the journal too.
* Not checked on the board: the cancel (unit tests only: the popup's
  back button sets the flag the extraction polls), the PSX memory card
  rename (no card existed), a 7z (the build reads them; unit tests under
  the `mister-linux-update` feature).

A writer thread could overlap the inflating (54 s of CPU) with the
synchronous writes for maybe 30 s less on such a disc; not done (a
second buffer and a thread for a one-time job).

[^main-file-io]: Main_MiSTer file_io.cpp (FileIsZipped, FileSeek, FileGenerateSavePath)
[^main-menu]: Main_MiSTer menu.cpp (MGL file items)
[^main-psx]: Main_MiSTer support/psx/psx.cpp (load_cue, psx_mount_save)
[^main-cdi]: Main_MiSTer support/cdi/cdi.cpp (cdi_mount_save)
[^main-saturn]: Main_MiSTer support/saturn/saturn.cpp (saturn_mount_save)
[^main-chd]: Main_MiSTer support/chd/mister_chd.cpp (CHD images read through libchdr)
[^main-uef]: Main_MiSTer support/uef/uef_reader.cpp (gzipped UEF tapes inflated)
[^main-user-io]: Main_MiSTer user_io.cpp (user_io_file_tx, process_ss)
[^msx-core]: MSX core MSX.sv (CONF_STR: slot 1 ROM load, F3)
