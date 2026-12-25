---
type: Porting Notes
title: "Porting notes: RomM (Batocera's integration of the RomM game server)"
description: How MiSTerStation re-implements Batocera's RomM integration (pairing, the server's games in the lists, downloads, media cache, collections, play time, BIOS files, save sync on Batocera only), for Batocera and for the MiSTer, with what is asked of the server, the files, the costs, the deviations, the gaps and the tests.
tags: [porting, batocera, romm, network, downloads, collections, saves, mister]
status: draft
generated: { by: claude-code/claude-opus-5-6, at: 2026-12-25T09:29:21Z }
sources:
  - { id: batocera-romm, resource: "https://github.com/batocera-linux/batocera-emulationstation/tree/master/es-app/src/romm", title: "batocera-emulationstation, es-app/src/romm (7d539f95, cdf3b9ad, 83a6bdfd, 906f42aa, bcf3fd52, 9e8b4269, 3370b74c)" }
  - { id: batocera-guis, resource: "https://github.com/batocera-linux/batocera-emulationstation/tree/master/es-app/src/guis", title: "batocera-emulationstation, GuiRommSettings, GuiRommPairing, GuiRommDownload, GuiRommSaves" }
  - { id: romm-api, resource: "https://docs.romm.app/", title: "RomM documentation (REST API)" }
  - { id: romm-media, resource: "https://github.com/rommapp/romm/blob/master/backend/endpoints/roms/media.py", title: "RomM, GET /api/roms/media (14933e3c, 02310e09): its parameters and answer only" }
  - { id: upstream, resource: /research/batocera/upstream-2026-12.md, title: "Batocera upstream review, December 2026" }
---

# Scope

RomM[^romm-api] is a server of games one runs at home. Batocera's
EmulationStation gained its integration in December
2026[^batocera-romm][^batocera-guis] ([review](../research/batocera/upstream-2026-12.md)[^upstream]).
It is re-implemented here from its behaviour, in `src/app/romm/` and
`src/app/guis/gui_romm_*.rs`; no code is copied, from Batocera nor from
RomM (AGPL).

| | Batocera installation | MiSTer (and plain ES) |
|---|---|---|
| Pairing, library, media, collections, downloads, play time | yes | yes |
| DOWNLOAD MISSING BIOS, BIOS files at launch | yes | no, not shown |
| SYNC SAVES | yes | no, not shown (owner's decision) |

# For users

1. SYSTEM SETTINGS > ENABLE ROMM INTEGRATION (OTHER SETTINGS where there
   is no SYSTEM SETTINGS). A ROMM entry appears in the main menu.
2. ROMM > SERVER ADDRESS: `nas.local:8080`, `https://romm.example`...
   `http://` is used when nothing is given; no internet is needed.
3. PAIR THIS DEVICE. With RomM 5 a QR code opens the page where the
   device is accepted; with an older one, a pairing code made on the
   server is typed.
4. The library is read in the background. When ROMM LIBRARY UPDATED is
   shown, APPLY LIBRARY CHANGES puts the games in the lists, marked with a
   cloud. Launching one downloads it first; DOWNLOAD FROM ROMM in the
   game's menu queues it instead. DELETE GAME gives the room back, and the
   game stays offered.

The user's files always win: a game already on the card is never
replaced, nor listed twice.

# Modules

| File | Batocera | What |
|---|---|---|
| `config.rs` | `RommConfig` | settings (`romm.*`, Batocera's keys), credentials |
| `client.rs` | `RommClient` | HTTP, errors, resumed downloads |
| `auth.rs` | `RommAuth` | probe, device pairing, pairing codes |
| `platforms.rs`, `mapping.rs`, `media.rs`, `names.rs` | `RommPlatforms`, `RommSync`, `RommMedia` | a game of the server as a game here |
| `sync.rs`, `snapshot.rs`, `service.rs` | `RommSync` | reading the library, its files, the thread |
| `library.rs` | `RommCatalog` | the server's games among ES's |
| `cache.rs` | `RommMediaCache`, `RommCache` | the media and their size |
| `download.rs`, `queue.rs` | `RommDownloader`, `RommWork` | downloads |
| `collections.rs`, `play_sessions.rs`, `bios.rs`, `saves/` | same names | |
| `qr.rs` | qrcodegen | QR codes (byte mode, level L, up to 271 bytes) |

# The server's address and certificates

`http` and `https` both work. A certificate is checked like any other; a
self-signed one is refused with a message naming the switch to turn on,
ALLOW SELF-SIGNED CERTIFICATE (off by default). It is the only way
verification is turned off, for this server only, and never on its own.
With a clock that was never set, HTTPS cannot be checked: the message says
that instead of blaming the certificate; plain HTTP works.

# Secrets

The token is in `credentials.json` (`~/.emulationstation/romm/`, on
Batocera `system/configs/romm/`, as upstream), created with mode 0600. The
MiSTer's exFAT card has no modes: everything runs as root there. The token
is not in `batocera.conf` nor `es_settings.cfg`, is printed as
`<redacted>`, is sent to the paired address only (a path of the server
leading elsewhere is refused), and `core/utils/redact.rs` knows the names
of the pairing's fields. The web API has `GET /romm_sync` (as upstream),
which starts a synchronization and says nothing of the server.

# When the network is used

Nothing is read, started or asked while the integration is off: one
setting is read at start and when the lists are loaded. Once paired:

* at start, one synchronization, in the background, silent when it fails,
  unless ROMM > SYNCHRONIZE AT START is off (`romm.syncatstart`, on by
  default: the owner's decision of 2026-12-22);
* after a game of the server, its play time (when on), and on Batocera its
  save (when on) around the launch;
* everything else is asked for by the user.

There is no timer. A server that is away fails in 5 seconds at most to
connect, in a thread; the lists and the menus show what was last read.

# The library

The first synchronization reads the platforms this installation has a
system for, 100 games at a time; the next ones what changed since. Each
system has a snapshot, `cache/romm/<server>/library/<system>.lib`, written
beside the previous one and renamed once complete: a cancelled or failed
synchronization changes nothing. It stops while a game runs.

RomM's platforms are matched with the systems by the server's own
bindings, the folder's name, then a table of names; the extension of the
file chooses between systems that share a folder (`nes` and `fds`). On a
MiSTer the games go where the system's folder is, on the drive in use, and
a game of several discs goes in a folder of its name, its first disc being
the game; on Batocera it gets a playlist.

The server's games are ordinary games of the lists, marked
`is_remote`: they are never written to a `gamelist.xml`, its recovery
files or the library index, and SCRAPE and EDIT THIS GAME'S METADATA are
not offered for them. Once downloaded, a game's texts and media go into
the gamelist through the usual save.

# Which media

RomM after 5.5.2 lists the files it has on its disk for a set of games,
`GET /api/roms/media`[^romm-media]: up to 500 `rom_ids`, `limit` and
`offset`, `include_shadowed`; the same `roms.read` scope as the games. For
each game, a file has its slot (`box3d`, `logo`...), source, path, size,
format, disc and whether it is *shadowed*, that is, RomM shows another
source's in its place. RomM 5.5.2 and older take `media` for the number of
a game and answer 422.

It is asked for with each page of games, shadowed files included. For each
kind of media, in order:

1. the file RomM shows: the one an editor put in the platform's media
   folders (served by `/api/roms/<id>/media/<slot>`), else its first
   source's;
2. a file the game records, ScreenScraper's then the gamelist's, when RomM
   has it;
3. a shadowed one.

A file that is recorded but missing from the server's disk is never asked
for, and the sizes make MEDIA CACHE SIZE exact before anything is
fetched. The covers, the manual and the screenshots have one source: the
game's own fields say which. Pictures and videos lying beside the game's
files (source `library`) are not used.

An older server is asked once per synchronization, then the media are
taken as recorded, without sizes. A list that fails otherwise, or is not
what RomM answers, costs that page its sizes only; after three, the
synchronization stops asking. At most 500 files a game and paths of 2 KB
are read.

# Games of several discs

Upstream's 9e8b4269 fixes two consequences of adding the server's games
*before* the gamelist and the playlists are read: a playlist that is not on
the device was opened, and media saved in the gamelist replaced the
cache's. Here the server's games are added after both, so neither happens
in general. With PARSE GAMESLISTS ONLY, though, a gamelist describing a
game that is no longer on the card gave the same result: its empty list of
discs (`multidisk`) and its lost media are now forgotten when the game is
found to be the server's. Discs a playlist of the server lists are hidden
by the snapshot, whatever the setting.

# Downloads

A file is received on the same card as `<name>.rommpart`, after a check of
the free space, compared with the announced size (and the MD5 when the
server has the file's own), then renamed without ever replacing a file. A
cut download goes on where it stopped when it is asked again; a cancelled
one is removed. The names of the server are reduced to what exFAT takes;
a path that leaves its folder is refused.

# Save sync (Batocera installation)

`saves/` compares, before a launch, the server's current snapshot with the
one the files come from (a ledger, in Batocera's format), and sends them
after the game. The user chooses when both changed. Before a launch the
server has four seconds to answer.

Files are received and compared with their hash before anything is
replaced, and the previous ones are copied to `save-backups/` (five per
game); without that copy nothing is replaced.

# Costs

By design:

| | Cost |
|---|---|
| Integration off | one setting read at start and by load of the lists |
| Requests for the media | one for each page of 100 games (100 for 10,000 games, as before the choice of the sources was added); one in all with an older server |
| Synchronization | a page of about 1 MB of JSON, 12 bytes per game of the library, 16 bytes per media kept; priority 19 |
| Loading the lists | the snapshots read once, one record at a time |
| Media cache | AUTOMATIC: a tenth of the card, 10 GB at most; 5 GB or a tenth of the card stay free |

Measured on the DE10-Nano on 2026-12-25 (61910d0c), with a stand-in for
the server running on the board itself: 10,000 games of 9.5 KB of JSON
each, on 10 platforms. The stand-in shares the two cores and has no
network delay, so a real server's time differs; the CPU and memory are
MiSTerStation's own.

| | Measured |
|---|---|
| First synchronization | 28.5 s, 18 s of CPU in its thread (1.8 ms a game) |
| Memory during it | 66 MB private at most, 56 MB at rest without RomM |
| Snapshots | 6.9 MB |
| Synchronization at start, nothing new | 2 s, 0.7 s of CPU |
| Update of 50 games | 1.1 s, 0.7 s of CPU |
| First synchronization with 300 covers | 39 s |
| APPLY LIBRARY CHANGES | 1.4 s |
| Start, caches dropped | 2.6 s, 2.0 s without RomM |
| Lists loaded | 78 to 82 MB private: about 2.5 KB a game |

These figures are from before the server's choice of the sources was
followed; what a complete media list costs (one more JSON answer for each
page) is still to be measured on the board.

With tens of thousands of games on the server, the lists themselves are
the cost on a MiSTer: about 75 MB for 30,000 games. SYSTEMS hides the ones
not wanted, whose games are then not loaded.

# Deviations

* **One attempt at start.** Batocera tries six times over a minute; the
  owner's rules leave retries to the user.
* **Nothing is fetched while browsing.** Batocera downloads the media of
  the selected game and ranks the cache by the last time a game was seen,
  which writes a file as one browses; here media come with the
  synchronization and by DOWNLOAD MEDIA AGAIN.
* **The server chooses the source of each media** when it says (see "Which
  media"); Batocera takes ScreenScraper's, then the gamelist's, and does
  not use the media folders nor the other sources.
* **Collections are downloaded by the queue**, one game at a time in the
  background, instead of a popup that holds the screen.
* **Play sessions with an unset clock are not recorded**: their dates
  would be wrong on the server.
* **A `.m3u` among the files of a multi-disc game is ignored**, the
  playlist is made from the discs' numbers.
* **Save sync**: a file of another content than announced is refused; the
  copy of the previous files is required; files equal on both sides are
  adopted even when the ledger is behind; the screenshot of a replaced
  state is not kept.
* The client introduces itself as `misterstation`.

# Gaps

* A media already in the cache is not fetched again when it changes on the
  server, as on Batocera: DOWNLOAD MEDIA AGAIN does it.
* Save sync covers RetroArch's saves and states, MAME, melonDS and the
  states of `es_savestates.cfg`. The memory cards and save folders of
  standalone emulators (PCSX2, Dolphin, PPSSPP, RPCS3...), which Batocera
  reads with its C library `sigil`, are not synchronized; nor PCSX2's
  states (Zstandard archives).
* The PlayStation 3 packages and the Switch updates and add-ons Batocera
  hands to its scripts are not installed: such a file is downloaded as a
  game's file only.
* Arcade games are not listed on a MiSTer: RomM has the ROM sets, not the
  `.mra` files the cores need.
* A favorite set on a game that is not on the card lasts until the lists
  are loaded again (its favorites come from the server's).

# Tests

`cargo test --lib romm` runs against a small HTTP server in the test
process: a server away, silent, refusing the token, cutting a transfer,
lying about sizes and hashes; hostile names and archives; a clock at 1970;
the lists loaded with the server's games, and a gamelist written without
them. The QR codes were read back with `zbarimg` (12 lengths from 5 to
420 characters).

What needs a real server: the pairing with RomM 4 and 5, a large library,
the save channels, the media list (written from RomM's source; no release
had it on 2026-12-25).

Checked on the DE10-Nano with the stand-in of "Costs": a game of the
server launched from the lists is downloaded (same bytes), starts in its
core, and is then listed once, with its texts in the `gamelist.xml`; a
server that is away, or that accepts and never answers, holds neither the
start, the interface nor the end of the program.

[^batocera-romm]: batocera-emulationstation, es-app/src/romm
[^batocera-guis]: batocera-emulationstation, the RomM GUIs
[^romm-api]: RomM documentation (REST API)
[^romm-media]: RomM, GET /api/roms/media
[^upstream]: Batocera upstream review, December 2026
