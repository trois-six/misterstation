---
type: Porting Notes
title: "Library index: a cache of the systems' folder scans and gamelists"
description: "How MiSTerStation keeps a per-system cache of what a system's folder scan and gamelist reading give (the owner's decision of 2026-12-14 on lever 8 of the start-up study), with its file format, how its validity is checked from every input the scan read, how it is rebuilt in the background at the lowest priority, how the loader uses it, what stays identical to ES, its costs and its tests."
tags: [porting, library-index, cache, startup, gamelist, systemdata, mister, de10-nano]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-12-21T12:00:00Z }
sources:
  - { id: study, resource: ../research/startup-large-library.md, title: "Start-up time and memory with a large library on the DE10-Nano (lever 8 and the owner's decision)" }
  - { id: app-data, resource: app-data.md, title: "App data model: porting notes (Threaded loading, Gamelist recovery)" }
  - { id: es-system, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/SystemData.cpp", title: "ES SystemData.cpp (populateFolder, loadSystem)" }
  - { id: es-gamelist, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/Gamelist.cpp", title: "ES Gamelist.cpp (parseGamelist)" }
  - { id: degauss, resource: "https://github.com/giancarloerra/Degauss", title: "Degauss README (a persistent index of about 300 bytes a game)" }
---

# Library index

Not a port: neither ES nor Batocera has it. The start-up study found that
reading the folders and gamelists of a large library is the part of the
start that grows with the library (lever 8, 0.4-1.2 s warm and 1-2 s cold
estimated for 12,600 scraped games)[^study]; Degauss keeps such an index on
the card[^degauss]. The owner's decision of 2026-12-14, implemented here:

* MiSTerStation always works without it: the folder scans and the
  gamelist reading stay the reference, and what is shown, the files
  written and ES's file formats stay ES's;
* when it is present and valid, it replaces the folder scans and the
  gamelist reading at start;
* when it is missing or stale, it is rebuilt in the background with no
  visible effect: lowest priority, nothing blocking, the UI never waits.

Code: `src/app/library_index.rs` (format, validity, loading, the
builder), `src/core/utils/input_deps.rs` (what a computation read), the
hooks in the readers (`file_system_util`, `pugixml::load_file`, the
settings' getters, `log`), `SystemData::create` (the switch).

## What is cached

One system's `populate` (ES's `populateFolder` and `parseGamelist`,
Batocera's scan rules, the recovery entries, the multi-disc removal,
MiSTerStation's game drives and ROM sets)[^es-system][^es-gamelist]: its
result is the system's file tree, and everything else it leaves behind.
The index of a system holds:

| part | what |
|---|---|
| tree | every node in tree order (children in insertion order: the sort that follows is stable), with its type, its path (the name alone when it is its folder's path, `/`, the name), whether the scan listed it, and its whole `MetaDataList` (type, values buffer, Batocera's side list, changed flag) |
| result | `populate`'s return value (false: the system stopped early, no sort, no theme) |
| log | the messages `populate` logged, level and text, written again when the index is used, in the same place of the loading log |
| effects | what `populate` did to process-wide state: the `exists` answers it put in ES's cache, the folders it listed for `PreloadMedias`, the gamelist size its recovery entries are for |
| inputs | every input it read, with the answer it got (below) |

The root folder's metadata is stored too. The arcade flags of a game are
a cache computed on first use: not stored.

## Validity

An index is valid when every input the scan read gives the same answer
again. The inputs are not listed by hand: the readers record them while
the index is built (`input_deps::record`), so a rule added to the scan
later is covered as long as it reads through them.

| input | recorded by | checked by |
|---|---|---|
| a folder's listing | `getDirectoryFiles`, `getDirContent` | listing it again: the number of entries and a hash of their names and types (order-free sum of a fixed-key SipHash per entry) |
| a `stat`-like answer | `exists`, `isDirectory`, `isRegularFile`, `isSymlink` | asking again, without ES's `exists` cache |
| a link's target | `getCanonicalPath` | resolving again |
| a file read | `XmlDocument::load_file` (gamelists, recovery entries, ROM set catalogues), the multi-disc sheets | its size and modification time (seconds and nanoseconds), taken on the open file before reading |
| a setting | the settings' getters (`get_bool`... `with_string`), the per-system overrides through them | reading it again |
| recovery entries | the recovery replay | whether the system has a recovery folder (the folder and its files: listing and file reads above) |
| arcade databases | the builder, for arcade and Neo Geo systems (read once per process, so maybe not by this system's reading) | each resource's path and signature |
| game files' content | `note_content_read` (a zip's directory, an MRA) | nothing: always valid (read again at the next scan of the system) |
| the program | the file's header | version, commit, the binary's size and modification time, the format |
| the process | the file's header | the home folder, the installation kind (ES or Batocera), the reporting level (debug lines are only kept at debug) |
| the system | the file's header | its `es_systems.cfg` entry as loaded (environment, names, game drive folders, the folders whose archives another system lists) and whether `HiddenSystems` hides it |

What makes it reliable:

* **Folders are listed again, not trusted by their modification time.**
  A folder's time changes when an entry is added or removed by Linux's
  FAT and exFAT drivers, but nothing guarantees it on a card or drive
  written by another system's FAT or exFAT driver; the listing is what
  the scan reads anyway. The gamelists, the biggest part of the reading,
  are checked by a `stat`.
* **Times are compared for equality, never ordered**: a clock at 1970 or
  wrong at every boot does not matter. Inode and device numbers are not
  used: FAT and exFAT make them up at each mount.
* **No race leaves a stale index valid**: an input is recorded as the scan
  saw it, before the scan used it (a file's signature is taken on the open
  file, before it is read); a change after that gives another answer at
  the next check.
* **Limits**: a gamelist rewritten to the same size within the file
  system's time resolution (10 ms on exFAT, 2 s on FAT) of the index's
  build by a program that keeps no other trace is not seen: the same
  limit as `make` or git's default checks. UPDATE GAMELISTS always scans
  (the gamelists are packed then: the index is not read) and rebuilds.

## File format

`~/.emulationstation/cache/library/<system>.idx` (Batocera's
configuration folder on a Batocera installation), one file per system:
the systems load on separate workers, and a change rewrites one file.
The name keeps lowercase letters, digits, `-` and `_`, and writes any
other byte as `%XX` (FAT and exFAT ignore case and refuse some
characters). Files of systems no longer configured are removed by the
builder after a loading.

```
magic "MSLIBIX\x01" | payload length (u32 LE) | CRC-32 of the payload (u32 LE) | payload
payload: format | program stamp | system name | system key
         | inputs | effects | log messages | result
         | root path | root metadata | tree (children count, then each node:
           flags, path or name, metadata, children count for a folder)
```

Numbers are LEB128, strings their length then their UTF-8 bytes. A file
is read whole (at most 256 MB, pugixml's bound for a gamelist), its magic,
length and CRC checked before anything else; every read is
bounds-checked, every string validated as UTF-8, every metadata buffer
checked (offsets in order, on character boundaries, keys known for the
list's type), folders deeper than 256 refused: a damaged, truncated or
foreign file is never trusted and never crashes, the system is scanned
and the index rebuilt. The tree is read without recursion.

Writes are atomic (`write_file_atomic`: a temporary file, synced, then
renamed): a reader sees the old file or the new one, and a power cut
leaves one of them.

## Loading

`SystemData::create` of a system `loadConfig` loads (not the web API's
`loadSystem(name)`, not `SystemData::new`) asks `library_index::load`
before `populate`: on the loader's worker, the index file is read, its
header checked, every input checked (folder listings last), then the tree
built, the effects and the log replayed, and `populate`'s result returned.
On any mismatch the root is left empty and `populate` runs as before; the
system is noted for a build. Everything after `populate` is unchanged
(the sort, the theme, the empty system check, the collections, the
groups), and so are the loader pool and its ordered log (the replayed
lines are held back with the system's) and the visible-first asset
loading, which comes after the systems are loaded.

With the index the loader does not read the gamelists (a `stat` each)
and builds no XML document; it still lists every folder the scan listed.

## Building

Only a system whose reading parsed a gamelist gets an index: what the
index saves is that parse (its folders are listed again to check the
index), and an index file is one more file to read. Measured on the
board's library of 94 systems, most of them without a gamelist: an index
for every system started 0.1 s later cold (94 more files read) and
changed nothing warm. A system without a gamelist is not queued (its
gamelist as ES looks for it: with game drives, a system whose only
gamelist is on another storage's folder is not indexed), unless its
reading read game files' content: multi-game zips or arcade MRAs (see
[Degauss's library features](degauss-library-features.md)), which note
it once per scan (`note_content_read`: a `DEP_CONTENT` input during a
build, always valid, the system queued otherwise); such content is read
again when the system is scanned again (a listed folder changed, a
setting it read changed, UPDATE GAMELISTS), Degauss's rebuild rule.

A system is queued for a build when:

* `loadConfig` scanned it (no index, or a stale one) and it has a
  gamelist;
* MiSTerStation changed its files: a gamelist written (synchronously or by
  `AsyncFileIO`'s writer, once written), a gamelist tool's save, a
  recovery entry written or its folder removed, a game deleted.

The builder starts from the main loop, once 30 frames in a row (half a
second at 60 Hz) left the display unchanged, not drawn or drawn without
a change (`ui_idle`: one atomic load per frame while there is no work;
a theme's clock or indicator redrawn now and then without a change does
not count as activity), or when the power saver's standby begins
(`ui_rests`: the loop then waits for events and draws nothing): never
during the start's last steps, a transition, a scroll or the return from
a game. Measured: started at
the end of the loading instead, it delayed a first start's usable system
view by 0.2-0.4 s (the second core and the card shared with the system
view's loading).

One thread (`library-index`, `nice` 19, which also gives it the lowest
best-effort I/O priority) is started when there is work and ends when the
queue is empty: nothing runs or waits while idle. It builds one system at
a time: the system created as `loadSystem` creates it (no sort, no
theme), its `populate` run with the inputs and the log recorded
(`library_index::building()`: the gamelist code then neither waits for
the UI's writes, nor packs, nor sets the recovery sizes of the session),
the file written, the graph dropped. While a game runs no build starts
(`pause`/`resume` around the launch); one in progress finishes. Nor does
one start while the program ends (the systems saved on exit are indexed
after the next start).

A build is the same code as the scan, run later: the index is the scan's
result by construction, not a second implementation of it. A system whose
reading records `Dep::Uncacheable` gets no index (for a future reader
that cannot be recorded).

## Interaction with the rest

* **Edits from the UI** (scraping, metadata, favorites, deletions,
  gamelist saves): every one ends in a file written (a gamelist, a
  recovery entry) or a ROM removed, which changes an input; the index is
  then stale and the system queued for a build at once, so the next start
  uses an index again.
* **Free when unused** does not apply in the usual way (it is on by
  default); with `LibraryIndex` off (a setting without a menu, for
  troubleshooting) nothing is read, written or started.
* **Tests**: off in test builds unless a test turns it on
  (`TestEnable`); the builder thread never starts there
  (`run_queued_now` runs the queue on the test's thread).

## Deliberate differences

* **Files written**: the index files, under the configuration folder's
  `cache/library` (a cache: deleting it changes nothing but the next
  start's time).
* **Log**: with a valid index, a system's loading log lines are the
  scan's, written again; a database read once for every system (the arcade
  names) logs its reading when it is first read, which may be later (or
  never) since the index does not read it. At debug level, one line per
  system says whether its index was used and, if not, why.
* **Reads**: the gamelists are `stat`ed, not read, and the index file is
  read instead.

## Costs

Measured on the DE10-Nano with the start-up study's setup (menu core,
carbon, 1920x1080, scratch homes on the SD card's exFAT; the
[study](../research/startup-large-library.md), "The library index"),
12,600 scraped games over ten systems:

| | scan | index |
|---|---|---|
| system view usable, warm / cold (s) | 2.48 / 4.03 | 1.99 / 3.61 |
| the systems' loading, warm: wall / process CPU (ms) | 1127 / 1376 | 688 / 791 |
| VmHWM after the start, warm (MB) | 39.9 | 39.5 |

* **Index files**: 5.6 MB (about 440 bytes a game; the gamelists are 7.5
  MB); the board's library of 94 systems: 0.30 MB (three systems with a
  gamelist).
* **Checking an index**: a `stat` per gamelist and the folders listed
  again, as the scan lists them; decoding it builds the same tree without
  the XML document (the heap peak 0.4 MB lower).
* **Building** (a first start, or after a save): 1.5-1.6 s of CPU at `nice`
  19 for the 12,600 games, 2.6-2.7 s of wall time, starting about 1.1 s
  after the ready flag; the first start itself is the scan's. Frames while
  it runs: 52 per second against 54-57 with a held key, the longest frames
  in the same range. Its heap peak: one system's tree and gamelist document
  on top of the UI's (3 MB here, at most the largest system's); 1.3 MB of
  RSS stays after it (pages the allocator keeps).
* **Writes**: one file per indexed system after a scan or a save,
  atomically (written, synced, renamed): 0.5 MB for a 1,260-game scraped
  system.
* **Off** (`LibraryIndex` false): nothing read, written or started; the
  readers' hooks cost one thread-local flag read each.

Not measured: the ARMv7 instruction counts of the hooks (one
thread-local load per setting read or `stat`, none per frame).

[^study]: Start-up time and memory with a large library on the DE10-Nano (lever 8 and the owner's decision)
[^degauss]: Degauss README (a persistent index of about 300 bytes a game)
[^es-system]: ES SystemData.cpp (populateFolder, loadSystem)
[^es-gamelist]: ES Gamelist.cpp (parseGamelist)
