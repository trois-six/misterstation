---
type: Porting Notes
title: "Batocera RetroAchievements"
description: "How MiSTerStation adds Batocera's RetroAchievements: the user's own account and web API key, the profile and per-game achievement screens, the RetroAchievements hash of each console computed by the hasher and matched to cheevosId, unlocking through RetroArch options in emulator mode and, on MiSTer, through a Main_MiSTer that supports it (else display only), with the costs and what is left to other files."
tags: [batocera, retroachievements, cheevos, hasher, rcheevos, retroarch, mister]
status: draft
generated: { by: claude-code/claude-opus-5-6, at: 2026-12-22T11:50:38Z }
sources:
  - { id: features, resource: /research/batocera/features.md, title: "Inventory of Batocera EmulationStation features (H1-H7)" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: options, resource: /porting/batocera-options.md, title: "Batocera options engine" }
  - { id: viewers, resource: /porting/batocera-save-states-viewers.md, title: "Batocera save states and media viewers" }
  - { id: menus, resource: /porting/app-guis-menu.md, title: "Menus and their hooks" }
  - { id: b-ra, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/RetroAchievements.cpp, title: "Batocera RetroAchievements.cpp" }
  - { id: b-gui, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiRetroAchievements.cpp, title: "Batocera GuiRetroAchievements.cpp" }
  - { id: b-game, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiGameAchievements.cpp, title: "Batocera GuiGameAchievements.cpp" }
  - { id: b-settings, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiRetroAchievementsSettings.cpp, title: "Batocera GuiRetroAchievementsSettings.cpp" }
  - { id: b-hasher, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/ThreadedHasher.cpp, title: "Batocera ThreadedHasher.cpp and GuiHashStart.cpp" }
  - { id: b-net, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/NetworkThread.cpp, title: "Batocera NetworkThread.cpp (token renewal)" }
  - { id: rcheevos, resource: https://github.com/RetroAchievements/rcheevos/tree/0aea57b03b822cd7982fc31e92df6913cc909c01/src/hash, title: "rcheevos rhash (RetroAchievements' game identification), MIT" }
  - { id: ra-chd, resource: https://github.com/libretro/RetroArch/blob/master/cheevos/cheevos.c, title: "RetroArch cheevos.c (rc_hash_handle_chd_*: the CHD reader RetroArch gives rcheevos) and libretro-common streams/chd_stream.c" }
  - { id: chd-rs, resource: https://github.com/SnowflakePowered/chd-rs, title: "chd-rs 0.4, pure Rust CHD reader, BSD-3-Clause" }
  - { id: ra-api, resource: https://github.com/RetroAchievements/api-docs/tree/main/docs/v1, title: "RetroAchievements web API documentation" }
  - { id: odelot, resource: https://github.com/odelot/Main_MiSTer, title: "odelot's experimental Main_MiSTer with RetroAchievements" }
---

# Batocera RetroAchievements

Wave 3j of the Batocera features[^features]: H1-H7, re-implemented from
Batocera's behavior[^b-ra][^b-gui][^b-game][^b-settings][^b-hasher], with
the owner's decisions[^decisions]: profile and achievement lists
everywhere, with the user's own account and web API key (no project
credentials); unlocking during play as Batocera in emulator mode, display
only on MiSTer unless a Main_MiSTer with RetroAchievements support is
found.

| Item | Rust |
|---|---|
| H1 RETROACHIEVEMENT SETTINGS (Batocera's title and texts; WEB API KEY is MiSTerStation's), login | `app::guis::gui_retro_achievements_settings`, `app::retro_achievements::login` |
| H2 token renewal | `retro_achievements::{token_renewal, apply_token}` |
| H3 profile | `app::guis::gui_retro_achievements` (`show`, `GuiRetroAchievements`) |
| H4 a game's achievements | `app::guis::gui_game_achievements` (`show`, `show_for_game`) |
| H5 hash and indexing | `app::hasher::cheevos` (`get_cheevos_hash`, hasher spec `CHEEVOS`), `retro_achievements::{start_indexing, get_game_list}` |
| H6 support per system, filter, collection, icon | already ported (`SystemData::is_cheevos_supported`, `FileData::has_cheevos`, `file_filter_index`) |
| H7 main menu entry | hook `menu_stubs::retro_achievements` |
| FIND ALL GAMES WITH NETPLAY/ACHIEVEMENTS | hook `menu_stubs::find_achievement_games` (`retro_achievements::find_all_games`) |
| `cheevos` media action of the game lists | `es_main::register_save_states_and_viewers` |

# Account and settings (H1)

System-level keys (kept in `es_settings.cfg`, see `core::system_conf`):

| Key | Row |
|---|---|
| `global.retroachievements` | RETROACHIEVEMENTS |
| `global.retroachievements.username`, `.password` | USERNAME, PASSWORD |
| `global.retroachievements.apikey` | WEB API KEY (MiSTerStation: retroachievements.org, settings, "Keys") |
| `global.retroachievements.token` | the login token (not shown) |
| `global.retroachievements.hardcore`, `.leaderboards`, `.verbose`, `.richpresence`, `.encore`, `.screenshot`, `.challenge_indicators`, `.unofficial` | the OPTIONS switches |
| `global.retroachievements.sound` | UNLOCK SOUND (the `.ogg` files of the `retroachievementsounds` folders) |

Settings: `RetroachievementsMenuitem` (SHOW RETROACHIEVEMENTS ENTRY IN
MAIN MENU, default on) and `CheevosCheckIndexesAtStart` (INDEX NEW GAMES
AT STARTUP, default off).

When the menu closes with RetroAchievements turned on, or the user name
or password changed, or no token: a login (`dorequest.php`, `r=login2`,
POST) gives the token; a failure turns RetroAchievements off with
"UNABLE TO ACTIVATE RETROACHIEVEMENTS:" and the error. Turned on, the new
games are indexed silently. Turned off, the token is dropped.

In MiSTer mode the OPTIONS switches and UNLOCK SOUND are hidden (they
are RetroArch's), as the options engine hides RetroArch options there;
with a Main_MiSTer that earns achievements, HARDCORE MODE is shown
(see "Unlocking").

# Web API (H3, H4)

`https://retroachievements.org/API/<method>.php?...&y=<key>`[^ra-api],
with a `User-Agent` of `MiSTerStation/<version>` (RetroAchievements asks
clients to identify themselves):

| Screen | Request |
|---|---|
| profile | `API_GetUserSummary` (`u`, `g=100`, `a=100`) |
| a game | `API_GetGameInfoAndUserProgress` (`u`, `g`) |
| indexing | `API_GetGameList` (`i=<console>`, `f=1`, `h=1`) |

* Requests run on `GuiLoading`'s shared background worker under the busy
  popup ("PLEASE WAIT"); errors show "AN ERROR OCCURRED" and the message.
  Without a web API key no request is made: "A WEB API KEY IS
  REQUIRED...".
* Session cache (`retro_achievements::cache`): the profile and the last
  16 games, reused for 5 minutes, cleared when a game is launched from
  these screens or the account changes. Nothing on disk; badges are
  downloaded to memory by `WebImageComponent` when drawn.
* The web API's `/runningGame/achievements` routes make the request of a
  game too, for the running one, when a client asks and at most once a
  minute ([web API notes](batocera-web-api.md)).
* The JSON is read with the scrapers' RapidJSON reader and Batocera's
  `jsonInt` / `jsonString` rules (ints and strings either way).
* Profile: title "RETROACHIEVEMENTS - <user>", the avatar left of the
  title, subtitle lines softcore points, points (hardcore), rank
  ("rank / total"); one row per played game with at least one
  achievement won: badge, name and system (the local game's when matched
  by `cheevosId`), points, and a progress bar (softcore blue, hardcore
  gold, "N% (won of total)"). Rows of games not found locally are
  dimmed. A: the game's achievements; X: launch the local game (help
  prompt only then).
* A game: title, icon, subtitle (achievements won softcore / hardcore,
  points, completion); one row per achievement, earned first (hardcore
  first), then by display order: badge (locked badge dimmed),
  description, points, unlock date. LAUNCH button and X when the game is
  local.
* Launching closes every menu (`delete_guis_above_view_controller`) and
  calls `ViewController::launch`.

# Token renewal (H2)

Batocera renews the token every 120 minutes on its network thread[^b-net].
Lean: no timer; opening the profile renews it (login with the stored
password, in the same background job) when it was not checked in the
last 120 minutes of the session. A changed token is stored and given to
RetroArch.

# Hash and indexing (H5)

## The hash

`hasher::cheevos::get_cheevos_hash(console, path, from_zip_contents)`,
Batocera's `getCheevosHash`[^b-ra] with rcheevos' rules re-implemented
from their behavior[^rcheevos]:

* Batocera's plain-MD5 consoles (`consolesWithmd5hashes`) and systems
  without a RetroAchievements console: `hasher::get_md5` (whole file,
  the zip's or 7z's single ROM included).
* Arcade: the set's file name without extension (`nes_smb` for FBNeo's
  console folders); `.neo` cartridges: their ROM data after the 4 KB
  header.
* Other consoles: a zip or 7z holding a single ROM (`.txt` aside) is
  hashed as that ROM when the system's archives are not ROM sets
  (`should_extract_hashes_from_archives`), decompressed on the fly
  (Batocera extracts it to a temporary folder: RAM on MiSTer); otherwise
  the file. The zip entry is read by the shared reader
  (`core::utils::zip`, `Entry::raw_reader`: an owned, buffered reader
  reopened for each restart, without CRC check since some rules read
  only part of the ROM).
* Rules: whole file up to 64 MiB; copier headers skipped (iNES / FDS 16
  bytes, SNES and PC Engine 512, Lynx 64, Atari 7800 128, Super
  Cassette Vision 32); N64 in `.z64` byte order; DS header, ARM9, ARM7
  and icon; Arduboy `.hex` with normalized line endings; `.m3u`: the
  first disc.
* CD images: cue sheets (multi-file, pregaps, sessions), GDI files, CHD
  images (below), raw `.bin` (2352 / 2336 / 2048 sectors, detected from
  the sync pattern and `CD001`), `.iso` and `.cso` (below); ISO 9660
  paths; Sega CD and Saturn, PlayStation, PlayStation 2, PlayStation 3
  (`PS3_GAME\PARAM.SFO` and `PS3_GAME\USRDIR\EBOOT.BIN`), PSP (and
  `.pbp` whole), PC Engine CD (cue and CHD only), PC-FX, 3DO, Neo Geo CD,
  Dreamcast, Atari Jaguar CD (the boot executable of the second
  session's first track, byteswapped or not, and the homebrew loader's
  track 2) and FM Towns (the `.EXP`/`.EXE` executables and
  `AUTOEXEC.BAT` sorted by path, or the first MiB of an `IPL4` boot
  disc; `.hdm`, `.d88` and `.bin` floppies under 2 MB whole) rules.
* GameCube (`hasher::cheevos::nintendo`): the boot partition's headers
  and apploader (at most 1 MiB) and the 18 `main.dol` segments. Wii: the
  disc header, region code, and per partition but the update one its
  title metadata and the first 1024 clusters (encrypted discs) or its
  headers and `main.dol` (decrypted); WiiWare `.wad`: the title metadata
  and contents. Plain files only (`.iso`, `.gcm`, `.wad`).
* Nintendo 3DS: NCSD (`.3ds`, `.cci`) header and first partition, NCCH
  (`.cxi`, `.app`) header (crypto flags cleared) and ExeFS, CIA main
  content, `.3dsx` code segment, `.elf`/`.axf` whole; only programs that
  are not encrypted.
* PlayStation 3 folders (`ps3_file`): `PARAM.SFO` and `EBOOT.BIN` of an
  extracted disc or installed package, whole; a game folder (Batocera's
  `.ps3` folders) is hashed through its `PS3_GAME/USRDIR/EBOOT.BIN` or
  `USRDIR/EBOOT.BIN`.
* MS-DOS (`hasher::cheevos::zip_index`): the file index of a DOSBox Pure
  `.dosz` (or `.zip`) package (each file's lower-case path, CRC32 and
  size, sorted; nothing decompressed), after its parent's (`<parent>
  .parent` marker) and before its `.dosc` companion's. Arduboy
  `.arduboy` packages: the index of their `.hex` and `.bin` files.
* A ROM the rules cannot hash gets `00000000000000000000000000000000`
  (Batocera's), so it is not hashed again by "new games" runs.
* Checked against rcheevos itself: the unit tests' images were hashed
  by rcheevos' `rc_hash_generate_from_file` (commit 0aea57b, built with
  its default CD reader) and give the same 19 hashes (NES, SNES, PCE,
  Lynx, 7800, z64, v64, hex, arcade name, neo, PSX iso and bin, PS2,
  PSP, Sega CD bin, Neo Geo CD, PCE CD cue, Dreamcast GDI, 3DO), and 18
  more for the later consoles (`print_fixture_hashes` writes them with
  `CHEEVOS_FIXTURES=<dir> cargo test --lib print_fixture_hashes --
  --ignored --nocapture`; a ten-line C program linking rcheevos'
  `src/hash` and `src/util/md5.c`, `rc_compat.c` hashes them): Jaguar
  CD cue (byteswapped and not), FM Towns iso, cue and `IPL4` disc,
  GameCube, Wii encrypted and decrypted discs and WiiWare, 3DS NCCH,
  NCSD, CIA and 3DSX, PS3 iso and `EBOOT.BIN`, `.dosz` with and without
  parent and `.dosc`, `.arduboy`.

### CHD images

Owner's decision[^decisions]: a pure Rust CHD reader, no C dependency,
used only while hashing. `hasher::cheevos::chd` on the `chd` crate
(chd-rs 0.4[^chd-rs], BSD-3-Clause, `LICENSES/chd-rs.txt`), the CD
reader rcheevos leaves to its client (RetroArch's
`rc_hash_handle_chd_*`[^ra-chd]):

* Codecs: `cdlz` (LZMA), `cdzl` (Deflate), `cdfl` (FLAC), `cdzs`
  (Zstandard) for CDs, `lzma`, `zlib`, `zstd`, `huff`, `flac` for DVDs,
  uncompressed hunks, V1 to V5 images. Not read: images with a parent,
  the legacy binary track tables of V3 images (`CHCD`, `CHGT`).
* Tracks from the metadata: `CHT2`, `CHTR`, GD-ROM `CHGD`, and `DVD `
  (one 2048-byte track: PS2, PSP and PS3 DVD images). Each track's
  frames follow the previous track's in the CHD, padded to a multiple of
  4; a frame is a hunk unit (2352 bytes of sector, 96 of subcode). A
  virtual pregap (`PGTYPE:V...`) and a postgap take disc sectors but no
  frames; a GD-ROM's track 3 starts at sector 45000.
* A track is read as the raw track file a cue sheet names (`open_bin`:
  sector size, header and first sector from the sync pattern, `CD001`
  and the sector header, the track type otherwise), so every CD console
  hashes a CHD as its cue/bin: `Disc::Chd` keeps the image open for the
  tracks a hash reads. The decoder restores the sync pattern and ECC the
  CD codecs strip (`want_raw_data_sector`); subcode is not decoded; audio
  samples, big-endian in a CHD, are swapped back.
* Checked by the unit tests: CHD images written by the crate's encoder
  (as `chdman createcd` / `createdvd`, every codec alone and chdman's
  default set, sectors with valid ECC so the codecs strip and the reader
  restores them) hash as the cue/bin/GDI/ISO they hold, which rcheevos
  hashes as above (PSX, Sega CD, Saturn, PS2 on a 2048-byte track and a
  DVD image, PSP DVD, PC Engine CD after an audio track, Dreamcast
  GD-ROM, PC-FX, Neo Geo CD, 3DO); FLAC audio reads back exactly.
  `chdman` (Debian `mame-tools`) was not needed.
* Header sizes are checked before the crate opens the image (it
  allocates what the header says at once: buffers of the hunk size per
  codec, the hunk map at 12 bytes per hunk, whose count it truncates to
  32 bits): hunks of 16 MiB or more (MAME creates none) and more than
  2^23 hunks (a 100 MB map, 4 times a dual-layer DVD's in 4 KiB hunks)
  are refused as an unsupported layout. libchdr fails such allocations
  with an error; the crate aborted the frontend.
* Deviation: RetroArch's reader (`chdstream` through `cdfs`) numbers a
  track's sectors from the sum of the previous tracks' frames and offsets
  them by the track's pregap; MiSTerStation numbers them as the cue sheet
  the CHD was made from, so a CHD hashes as its cue/bin (both agree on a
  first data track, the case of PlayStation, Saturn, Sega CD, PS2, PSP,
  3DO and Neo Geo CD discs).

### Compressed ISO images

`.cso` (CISO v0/v1: 2048-byte blocks, raw Deflate or stored) of the CD
consoles (PSP, PS2, PlayStation...): read as the ISO they compress
(`hasher::cheevos::cso`), so they hash as the `.iso`, as PPSSPP's and
PCSX2's own readers give rcheevos. rcheevos' default reader only reads
plain files. CISO v2 and `.zso` (LZ4) are not read.

### Not supported

No hash (logged), with the reason:

* Atari Jaguar CD as a CHD image: CHD metadata has no sessions, the
  boot track is the first of the second session (RetroArch has no hash
  for them either).
* Encrypted 3DS programs (most `.3ds`/`.cia` dumps): their keys belong
  to the console (rcheevos asks its client for them; fixed-key programs
  need AES too).
* GameCube and Wii compressed containers (RVZ, WIA, GCZ, WBFS, CISO):
  rcheevos reads plain disc images only.
* `.chd`, `.cso` and `.arduboy` files inside a zip or 7z archive.

## The hasher

`HashSpec` gains a per-game parameter (`param: fn(&FileData) ->
Option<u32>`, run on the UI thread when a run starts) passed to
`compute`: for `CHEEVOS`, the RetroAchievements console of the game's
system (the first of its platforms with one; Batocera's table plus the
platforms it names differently, FDS, PC Engine CD, 3DS, Playstation 3).

## Indexing

`retro_achievements::start_indexing(kind, force, silent, systems)`,
Batocera's `ThreadedHasher::start`:

1. A run going: asks to stop it (nothing when silent).
2. The games: visible game systems with achievements (and netplay for
   FIND ALL GAMES), without a hash unless forced, of the chosen systems
   (INDEX GAMES); none: "NO GAMES FIT THAT CRITERIA." (not silent).
3. The library: `API_GetGameList` of the consoles of these games only
   (Batocera downloads RetroAchievements' whole hash library and the
   list of official games, several MB), games with achievements, their
   hashes; under the busy popup, or silently on the background worker.
4. The hasher hashes the games (its worker threads); each game hashed
   gets `cheevosId` (the library's game id, or empty), saved to the
   gamelist recovery journal. "INDEXING COMPLETED. UPDATE GAMELISTS TO
   APPLY CHANGES." at the end.

Entry points: RETROACHIEVEMENTS SETTINGS > INDEX GAMES (games to index:
all or only missing, systems included; the system of the viewed game
list preselected), turning RetroAchievements on (silent), FIND ALL GAMES
WITH NETPLAY/ACHIEVEMENTS (all games, CRC32 too), and
`index_at_startup()` with INDEX NEW GAMES AT STARTUP (for the
integrator to call, see below).

# Unlocking during play

* Emulator mode, as Batocera: RetroArch earns the achievements. Its
  settings are written as options of the options engine[^options]
  (`global.retroarch.cheevos_enable`, `cheevos_username`,
  `cheevos_token`, `cheevos_hardcore_mode_enable`,
  `cheevos_leaderboards_enable`, `cheevos_verbose_enable`,
  `cheevos_richpresence_enable`, `cheevos_start_active` (encore),
  `cheevos_auto_screenshot`, `cheevos_challenge_indicators`,
  `cheevos_test_unofficial`, `cheevos_unlock_sound_enable`) when the
  settings menu closes or the token changes, so `%RETROARCHCONFIG%` gives
  them to RetroArch. The token is given, not the password. Turned off:
  `cheevos_enable = false`, the others removed; never turned on: nothing
  written.
* The unlock sound's name stays in `global.retroachievements.sound`
  (`%OPTION:retroachievements.sound%` for a wrapper): RetroArch plays its
  own `unlock.ogg`.
* MiSTer: display only, unless Main_MiSTer earns achievements. The only
  known Main_MiSTer with RetroAchievements[^odelot] (odelot's fork,
  rcheevos' client; modified cores) reads
  `/media/fat/retroachievements.cfg` (`username`, `password`,
  `hardcore`, and its own popup and debug keys) when a core loads.
  Detection (`detect_mister_unlock`): the first time RETROACHIEVEMENTS
  SETTINGS opens on a MiSTer in the session, behind the busy popup, the
  running Main_MiSTer's binary (`/proc/<pid of MiSTer>/exe`, else
  `/media/fat/MiSTer`), then each Main a `main=` line of `MiSTer.ini`
  names (2026-12-16: Update_All and MiSTerStation's installer put the fork
  beside the official Main as `MiSTer_RA`, which `[RA_*]
  main=MiSTer_RA` starts for the cores launched as `RA_<core>`; the menu
  itself runs the official Main), is searched for rcheevos' user agent
  marker (`rcheevos/`) in 64 KB chunks; the answer is kept until an
  update, an install or a rollback of that Main (`reset_mister_unlock`).
  MAIN_MISTER WITH RETROACHIEVEMENTS installs it on request (see the
  [MiSTer core builds notes](mister-core-variants.md)).
  The configuration file need not exist: it is created. When found, the
  menu shows HARDCORE MODE (`global.retroachievements.hardcore`).
* The fork is set up by editing that file by hand, so the menu reads it
  when it opens (`read_mister_config`, as Main_MiSTer reads it: the
  last line of a key wins, keys trimmed) and shows what it holds
  (`seed_from_mister_config`): its account, with RETROACHIEVEMENTS then
  on, and its hardcore switch. When the menu closes,
  `write_mister_config` changes only what differs (`mister_edits`): the
  user name and password when RetroAchievements is on and the file lacks
  or differs from them, removed only when the user turned
  RetroAchievements off in the menu; `hardcore=0|1` when it differs from
  the file (an absent line counts as off, Main_MiSTer's default).
  Opening and closing the menu changes nothing; a login that fails when
  it closes (no network, say) leaves the file alone. The other lines,
  comments and line ends (LF or CRLF) are kept; an edited key keeps its
  first line, its later ones go; a value holding a line break is
  refused, nothing written. The file is replaced through a temporary
  file. The password is in it in clear text, as the fork requires (and
  as in `es_settings.cfg`).
* Fixed after review (W2-1, W2-7): every close used to rewrite the
  account and hardcore lines from MiSTerStation's own settings, erasing
  a hand-written account when RetroAchievements was off here; spaced
  keys (`username = x`) were not matched; a password's line break was
  dropped; CRLF files came back with LF ends.
  Cost: nothing until the menu opens on a MiSTer; then one read of the
  binary (a few MB, mostly in the page cache, once per session), one
  small read of the configuration per opening, and a small file write
  when the account or switch changes.

# Costs

* Off or unused: nothing. No request, thread, file or timer at startup;
  menus read a few keys when built; the hooks are one function call.
* A screen: one HTTPS request (a few KB of JSON) on the shared worker,
  one walk over the games with achievements to match local games (once
  per screen; Batocera walks all games for each row), badges as drawn
  (one request each, memory only, bounded by the texture cache).
* Indexing: one request per console (tens to hundreds of KB, the
  library held as a hash map of about 50 B per hash during the run),
  then the hasher: ROM reads streamed through one 64 KB buffer (rcheevos
  buffers header-stripped ROMs whole: up to 64 MiB), a few sectors per
  disc. One hasher thread on the DE10-Nano. Estimated on the DE10-Nano
  (not measured yet): SD read speed bound, about 6 s per 128 MB.
* A CHD image, only while it is hashed: its header, hunk map (decoded
  whole by the crate, 12 bytes per hunk: about 450 KB for a 700 MB CD,
  up to about 14 MB for a 4.7 GB DVD image with 4 KB hunks) and track
  metadata; one decoded hunk (19 584 bytes for a CD) and its compressed
  bytes; the codecs' state (LZMA dictionary sized for one hunk). A hash
  decodes the few hunks of the sectors it reads (the volume descriptor,
  directories, the boot file), with the ECC of their sectors
  regenerated. Estimated on the DE10-Nano: a few ms per hunk, so well
  under a second per disc, plus the map (tens of ms for a CD).
* A `.cso` image: two index entries and one 2 KB block per block read,
  no index table in memory. Zip packages (`.dosz`, `.arduboy`): their
  central directory only.
* Binary size, measured on the DE10-Nano build (`--no-default-features
  --features mister-linux-update,music`, stripped): 11 462 808 bytes
  before, 11 888 952 after (+416 KiB, +3.7 %): the `chd` crate and its
  codecs (LZMA on lzma-rust2 0.22, the version the updater's
  `sevenz-rust2` 0.24 decodes with; Deflate on zlib-rs; FLAC on claxon, already linked by `music`;
  Zstandard on zrip) and the new rules. Code pages are mapped on demand:
  nothing of it is read from the SD card or held in RAM until a hash
  runs.

# Batocera bugs fixed

* A playlist (`.m3u`) of a plain-MD5 console (Mega Drive, MSX, Apple
  II, PC-88) was hashed as its text; RetroAchievements hashes its first
  disc.
* Only the games hashed in a run got their `cheevosId`: a game indexed
  before its achievements were published never got one without
  re-hashing everything. Games of the same consoles already hashed now
  get their id from the new library (no file read).
* A DOSBox Pure zip holding a single file was hashed as that file
  (extracted as other consoles' archives), which has no MS-DOS hash;
  RetroAchievements hashes the zip's file index, whatever it holds.
* The settings menu's login blocked the UI thread (Batocera calls
  `testAccount` in a save function); it runs under the busy popup.
* `ThreadedHasher`'s constructor downloaded the hash library on the UI
  thread; it is downloaded on the background worker.
* rcheevos' `rc_cd_get_files_recursive` (FM Towns) followed every
  directory record: a disc whose directory lists itself or a parent
  recursed until the stack overflowed, crashing the frontend while
  hashing. Each directory is walked once (by its first sector), at most
  64 levels deep (ISO 9660 allows 8).
* rcheevos' `rc_hash_3do` followed a directory's continuation forever
  when it led back to the same sector (a block size of 0, or a damaged
  disc): the hash never ended. At most 256 directory sectors are read
  (a real 3DO root directory holds a few); the disc then has no hash.

# Deviations

* Web API key typed by the user (owner's decision); Batocera compiles a
  developer login in.
* `API_GetGameList` per console instead of `dorequest.php?r=hashlibrary`
  and `r=officialgameslist` (several MB).
* `.pbp` files are hashed (PSP, whole file): Batocera skipped them for
  its older rcheevos.
* `.cso` images are hashed as the ISO they compress (Batocera skipped
  them; rcheevos' default reader cannot read them).
* PlayStation 3 game folders are hashed through their `EBOOT.BIN`
  (rcheevos expects the `EBOOT.BIN` path; Batocera passed the folder,
  which never hashed).
* GameCube and Wii images whose `main.dol` segments or WiiWare contents
  lie past the end of the file get no hash (rcheevos hashes its buffer's
  earlier content there: only malformed images).
* The game screen's statistics are the subtitle's lines; Batocera draws
  labels, values and a progress bar in the header.
* No network check before the screens (Batocera's `checkNetwork`): a
  request without network fails with its message. The system view's
  `cheevos` action checks, as Batocera's does.
* Results are cached for 5 minutes in the session (Batocera asks every
  time).

# Integration (other agents' files)

Done: GAME SETTINGS (always shown, also without `es_features.cfg`) holds
the ACCOUNTS group with RETROACHIEVEMENTS SETTINGS, and RETROACHIEVEMENTS
when the main menu entry is hidden (`menu_stubs::open_game_settings`);
the game menu's GAME MEDIA has VIEW THIS GAME'S ACHIEVEMENTS
(`gui_game_options.rs`); `es_main` calls
`retro_achievements::index_at_startup()` after the systems load.

* Game menu (`gui_game_options::cheevos_incompatibility`, Batocera's
  `GuiGameOptions`): with `es_features.cfg`, when the game's emulator and
  core (its own choice, else the system's, else the defaults) lack the
  `cheevos` feature, VIEW THIS GAME'S ACHIEVEMENTS carries the
  description "\u{F06A}  CURRENT CORE IS NOT COMPATIBLE: <CORE>" (the
  emulator when the core is empty), then, when some exist, "\u{F05A}
  COMPATIBLE CORE(S): <...>": the system's emulators having the feature
  (by name) and, for the others, their cores having it (`emulator/core`,
  or `core` when both names are equal), upper-cased. The entry still opens
  the achievements. Without `es_features.cfg` no description (every
  feature is supported, as Batocera without its features loaded; the
  entry itself depends on `is_cheevos_supported`'s system list then).
  Cost: on opening the game menu of a game with a `cheevosId`, the
  catalog lookups of the game's emulator and core (already loaded by the
  menu), and of each emulator and core of the system when the core is not
  compatible.
* System view (`SystemView::on_action`, Batocera's `onAction`): the
  `cheevos` action (theme elements' `action` property, mouse clicks)
  opens the profile (`gui_retro_achievements::open_from_system_view`)
  when `retro_achievements::is_active()` and `RetroachievementsMenuitem`
  is off; without a network (no interface address beyond the machine:
  `system_status::ip_address_connected`, the theme installer's check, as
  Batocera's `getIpAddress`), "YOU ARE NOT CONNECTED TO A NETWORK"
  instead. The other actions are Batocera's too (`navigationbar` / `back`, `search`,
  `launch` / `open`, `random`, `prev`, `next`), and `netplay` opens
  Batocera's netplay lobby (`show_netplay`) on a Batocera installation or
  where netplay is available. `on_action` runs when the mouse (I8)
  clicks a theme element with an `onclick` action (`mouse::run_action`),
  as the game list's
  (see the [game list notes](batocera-gamelist.md)). Cost: none until an
  action runs.

Tests: `gui_game_options::tests::achievements_of_a_game_whose_core_is_not_compatible`,
`gui_retro_achievements::tests::system_view_cheevos_action_opens_the_profile`,
`system_view::tests::batocera_theme_actions`.
