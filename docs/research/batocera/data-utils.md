---
type: Research Report
title: "Batocera findings: data and utilities"
description: "Working notes behind the Batocera fork report for the data and utilities area, with quotes, commits and the checked-but-not-applicable lists."
tags: [research, batocera]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-01T09:00:00Z }
sources:
  - id: batocera-es
    resource: https://github.com/batocera-linux/batocera-emulationstation/tree/703116c6a
    title: batocera-emulationstation at 703116c6a
  - id: es
    resource: https://github.com/RetroPie/EmulationStation/tree/d9efd746a983a382d9fe031b5336317455dd0d4d
    title: EmulationStation (RetroPie fork)
---

# Batocera findings: utilities, settings, logging, data model, gamelist persistence

Scope: StringUtil, FileSystemUtil, TimeUtil, MathUtil, ThreadPool, Settings, Log, platform,
Gamelist, FileData, SystemData, MetaData, FileSorts, FileFilterIndex, CollectionSystemManager,
SystemScreenSaver, PlatformId, main.cpp.

Method: `git log --no-merges 9d793dbb..HEAD` on those files (about 1,400 commits; subjects
filtered by keyword, promising diffs read), plus function-by-function comparison of
`d9efd746` and Batocera HEAD (`703116c6a`). Every item below was checked against
`d9efd746`. "Verified" means I read the d9efd746 code and confirmed the defect, or ran it.

Links: `https://github.com/batocera-linux/batocera-emulationstation/commit/<hash>`.
ES paths are at d9efd746. Rust paths are relative to the MiSTerStation repo.

Port status: CollectionSystemManager, SystemScreenSaver and main.cpp are still `todo!()`
stubs (`src/app/collection_system_manager.rs`, `system_screen_saver.rs`, `es_main.rs`), so
items about them are notes for the wave 4b port.

## Ranked summary

| # | Bucket | Item | Batocera | Status | Rust port | 1:1 risk |
|---|---|---|---|---|---|---|
| 1 | b | `updateGamelist` re-reads and parses gamelist.xml even when nothing changed (every system, at every exit in "on exit" mode) | cdfaed6d1 | verified | same cost (`gamelist.rs:263-277` before `:287-307`) | none (logs only) |
| 2 | a | `getAbsolutePath` recurses forever and crashes when `getcwd` fails (deleted cwd, cwd of 512 bytes or more) | 4f2b7f9f8 (later rewritten) | verified, ran: SIGSEGV | same bug (`file_system_util.rs:137-150`, `:330-344`) | none (only crash paths change) |
| 3 | a | Custom collection `.cfg` saved with CRLF: no line matches, and the next save loses every entry | 7e04660e4 | verified | not ported yet | low |
| 4 | a | Unknown tags and attributes of a `<game>` entry are deleted when that entry is rewritten | 057bc34fe | verified | same (`gamelist.rs` update path) | low (keeps data ES drops) |
| 5 | b | `populateFolder` does one `stat` for every non-game entry (all media files in `images/`, `videos/`...); `readdir` already gives `d_type` | 69ad4218f, d1625289a | verified (code); gain not measured | same (`system_data.rs:305`) | none with correct fallbacks |
| 6 | b | `parseGamelist` does one `stat` per entry for files the scan has just found | 2c8f20594 | verified (code); gain not measured | same (`gamelist.rs:161`) | none (1:1-safe variant) |
| 7 | b/mem | Each `CollectionFileData` deep-copies the source metadata (all-games doubles metadata RAM) | 2e7fe3ef9 | verified | same (`file_data.rs:184`, `:503-508`; `meta_data.rs:148` `Cow`) | none (Rc variant) |
| 8 | b | `es_settings.cfg` is rewritten every time any options menu closes, even with no change | 665f8288a | verified | same (`settings.rs:474-481`) | none (skip the write, keep the events) |
| 9 | b | `populateCustomCollection` / `saveCustomCollection` copy the whole all-games map per collection | 97fb8b6da | verified | not ported yet | none |

---

## 1. Skip re-reading gamelist.xml when no entry is dirty (b)

* **Batocera**: [cdfaed6d1](https://github.com/batocera-linux/batocera-emulationstation/commit/cdfaed6d1d32ee6fbaed29a64cc07a21dfade3dc), "GameList : Small optimisation when saving" (2019-11-27). File: `es-app/src/Gamelist.cpp`.
* **ES d9efd746** `es-app/src/Gamelist.cpp:228-244`: it loads and parses the existing file first:
  ```cpp
  if(Utils::FileSystem::exists(xmlReadPath))
  {
      pugi::xml_parse_result result = doc.load_file(xmlReadPath.c_str());
  ```
  Only then, at `:259-278`, does it walk all files to collect the `wasChanged()` ones. Nothing is written when none changed (`numUpdated > 0` at `:338`), so the read and parse are wasted. `SystemData::~SystemData` (`SystemData.cpp:56-60`) calls `writeMetaData()` for every system when `SaveGamelistsMode` is `"on exit"`, which is ES's default (`Settings.cpp:106`). So **every gamelist.xml of every system is read and fully parsed at every exit**. Collection systems return early, in `writeMetaData` at `:609`.
* **Batocera's change**: it collects the dirty files first and returns before any I/O:
  ```cpp
  for (auto file : files) if (file->getMetadata().wasChanged()) dirtyFiles.push_back(file);
  if (dirtyFiles.size() == 0) return;
  ```
  The same commit also matches XML entries through `getCanonicalPath` (see section d: do not take that part).
* **Observable behavior**: none for the files. The only difference is that, when nothing changed, the parse-error log and the "Could not find <gameList>" log are no longer printed at exit.
* **Rust port**: same cost. `src/app/gamelist.rs:263-277` parses (roxmltree, then converts to a `Document`) before the change scan at `:287-307`.
* **Proposal**: in `update_gamelist`, move the `get_files_recursive` / `was_changed` scan (and the "Found no root folder" check) before the `exists` / `load_file` block, and return when both change lists are empty. Document it in `docs/porting/app-data.md` under "Deliberate differences": "no re-read when nothing changed; parse errors of an unchanged gamelist are not logged again at exit".
* **Value**: high on the DE10-Nano. Exit and power-off take seconds less with large scraped gamelists on SD or USB (MBs of XML per system, a slow SD, an A9 parser).

## 2. `getAbsolutePath` infinite recursion when `getcwd` fails (a)

* **Batocera**: [4f2b7f9f8](https://github.com/batocera-linux/batocera-emulationstation/commit/4f2b7f9f8c59f7c5513d8391bf2c912f362de5ec), "fix: getcwd in daemon". It enlarged the buffer to 2048 bytes and tried to stop the recursion. Its version is itself broken (`std::string base; if (base == "") base = "/";` is always true). Batocera later rewrote `getAbsolutePath` to never recurse on the base (HEAD `FileSystemUtil.cpp:787-793`, through 69ad4218f / 6b3fe9263).
* **ES d9efd746**: `FileSystemUtil.h:25` declares `getAbsolutePath(path, _base = getCWDPath())`. `FileSystemUtil.cpp:205-211`:
  ```cpp
  char temp[512];
  return (getcwd(temp, 512) ? getGenericPath(temp) : "");
  ```
  And `:405-411`:
  ```cpp
  const std::string base = isAbsolute(_base) ? getGenericPath(_base) : getAbsolutePath(_base);
  ```
  The base is resolved **before** checking whether `path` is absolute. With `_base == ""`, `getAbsolutePath("")` takes the default `getCWDPath()`, which is `""` again: unbounded recursion, then stack overflow. Every `getCanonicalPath` of an existing path goes through it, including `setExePath` at startup, `Font` loads and the symlink check in `populateFolder`. So ES crashes at startup whenever its cwd was deleted, or the cwd path is 512 bytes or longer.
  **Verified by running it**: ES's `FileSystemUtil.cpp` compiled with a 10-line harness, `chdir` into a directory then `rmdir` it, then `getAbsolutePath("/abs/path")` exits with code 139 (SIGSEGV).
* **Rust port**: same bug. `src/core/utils/file_system_util.rs:330-344` calls `get_absolute_path(base, &get_cwd_path())` when the base is not absolute. `:137-150` uses a 512-byte buffer and returns `""` on failure. Rust aborts on the stack overflow.
* **Proposal**: in `get_absolute_path`, when `base` is empty and `get_cwd_path()` is also empty, stop recursing and use `"/"`, which is what Batocera intended. Optionally raise the `getcwd` buffer to `PATH_MAX` (4096). Both only change cases where ES crashes, so the 1:1 risk is none. Record it as a "crash not reproduced" deviation in `docs/porting/core-utils.md`, next to `remove_common_path(p, p)`.
* **Relevance**: the MiSTer frontend may be started from scripts on removable media (`/media/usb0`), where the cwd can vanish.

## 3. Custom collections with CRLF line endings (a)

* **Batocera**: [7e04660e4](https://github.com/batocera-linux/batocera-emulationstation/commit/7e04660e4e06469f963d935dc4b1f9bce4122d5e), "Fix custom collections when .cfg file uses \r\n to split lines". File: `es-app/src/CollectionSystemManager.cpp`.
* **ES d9efd746** `CollectionSystemManager.cpp:1028-1030`:
  ```cpp
  for(std::string gameKey; getline(input, gameKey); )
  {
      ... allFilesMap.find(gameKey);
  ```
  `getline` keeps the `\r`, so no line matches: the collection loads empty, and every entry logs "Couldn't find game referenced". Data loss follows: the user then adds one game, `needsSave` is set, and `saveCustomCollection` (`:101-132`) rewrites the file from the in-memory children, so **all the original entries are gone**. This is realistic on MiSTer, where SD cards are routinely edited on Windows.
* **Batocera's change**: `resolveRelativePath(Utils::String::trim(gameKey), ...)`. Batocera's `trim` strips ` \t\r\n` (ES's `trim` strips only space and tab).
* **Rust port**: not ported yet (`collection_system_manager.rs` is a stub).
* **Proposal**: when porting `populate_custom_collection`, strip only one trailing `\r` from each line, not a full trim: trimming would also change keys with genuine leading or trailing spaces. Document it as a deviation in the CollectionSystemManager porting notes. 1:1 risk: low (only a file name genuinely ending in `\r` would behave differently).

## 4. Unknown gamelist tags and attributes dropped when an entry is rewritten (a)

* **Batocera**: [057bc34fe](https://github.com/batocera-linux/batocera-emulationstation/commit/057bc34fedb292448adb95a54a86d4f86bc5a2ab), "Gamelists/Metadata : Make non destructive -> If unknown elements / attributes are found, keep them". Files: `es-app/src/MetaData.cpp`, `MetaData.h`.
* **ES d9efd746**: `MetaData.cpp:79-103` (`createFromXML`) reads only the declared keys (`name` ... `lastplayed`). `updateGamelist` removes the whole old node of a changed file (`Gamelist.cpp:318`, `root.remove_child(fileNode)`), and `addFileDataNode` (`:188-210`) rebuilds it from the metadata only. So as soon as a game is launched (`playcount`/`lastplayed` change) or edited, its entry loses every child element ES does not know and every attribute. Typical losses from Skraper, Skyscraper or other frontends: `<md5>`, `<crc32>`, `<region>`, `<lang>`, `<genreid>`, `<boxback>`, `<fanart>`, `<manual>`, `<wheel>`, `<bezel>`, and `id="..." source="..."` attributes. Unchanged entries are kept byte-for-byte, which is why this is easy to miss. GAMELISTS.md does not document the loss.
* **Batocera's change**: it stores unknown elements and attributes in the `MetaDataList` (`mUnKnownElements`) and re-appends them in `appendToXML`. That costs per-game RAM for every loaded game.
* **Rust port**: same loss (`gamelist.rs` `update_gamelist` removes the node; `add_file_data_node` rebuilds from `MetaDataList`).
* **Proposal (zero runtime memory)**: `update_gamelist` already holds the old node in the re-read `Document`. When it removes the node of a changed file, keep the old node's children whose name is not a declared metadata key, plus its attributes. Append them after the metadata in the new node; nested content is kept verbatim, which beats Batocera's text-only copy. Documented deviation in `app-data.md` ("non-destructive rewrite of changed entries"), or behind a setting if strict file identity with ES is preferred. Gamelists with only ES tags produce identical output.

## 5. Use `readdir`'s `d_type` instead of a `stat` per non-game entry (b)

* **Batocera**: [69ad4218f](https://github.com/batocera-linux/batocera-emulationstation/commit/69ad4218f464996ab226ce1fa9f331fd94a5a7b4), "Loading speed improvements using file caching". It was reworked in [d1625289a](https://github.com/batocera-linux/batocera-emulationstation/commit/d1625289a) ([FileCache] rewrite) and [587e37f32](https://github.com/batocera-linux/batocera-emulationstation/commit/587e37f32) (symlinks in subfolders). HEAD: `getDirectoryFiles()` returns `FileInfo{path, hidden, directory}` filled from `d_type`, and `populateFolder` uses `fileInfo.directory`.
* **ES d9efd746** `SystemData.cpp:97-137`: `getDirContent(folderPath)` lists names only. Each entry whose extension is not a ROM extension then pays `Utils::FileSystem::isDirectory(filePath)`, a `stat64` (`:127`). In the common layout `roms/<sys>/{images,videos,marquees,media}/...`, every media file (often several per game) costs one `stat`. On FAT/exFAT, a `stat` is a linear directory lookup; on CIFS/NFS it is a network round trip. Each folder also pays `isDirectory` plus `isSymlink` (`:76`, `:83`).
* **Rust port**: identical. `get_dir_content` (`file_system_util.rs:39-72`) drops `DirEntry::file_type()`, and `populate_folder` (`system_data.rs:305`) calls `is_directory`.
* **Proposal**: add a typed listing (for example `get_dir_content_typed(path) -> Vec<(String, Option<bool /*is_dir*/>)>`, same byte-wise sort). Take `Some(is_dir)` from `DirEntry::file_type()` only for `DT_DIR` / `DT_REG`. Use `None` (so `is_directory` / `stat`, exactly ES's semantics) for `DT_LNK` (ES follows symlinks), `DT_UNKNOWN` and anything else. `populate_folder` then calls `is_directory` only for `None`. Results are identical. Keep `get_dir_content` for the other callers.
* **Do not copy Batocera's details**: it treats `DT_UNKNOWN` as "not a directory", which is wrong on filesystems without `d_type`. It resolves `DT_LNK` with `stat(resolveSymlink(path))`, which is wrong for relative link targets. Its global cache adds negative "dir/*" entries.
* **Status**: verified in the code; the gain was not measured. Measure on the DE10-Nano with a Skraper-style SD and a CIFS share.

## 6. No `exists()` stat in `parseGamelist` for files the scan just found (b)

* **Batocera**: [2c8f20594](https://github.com/batocera-linux/batocera-emulationstation/commit/2c8f20594ca31a5b063497a7129abaf669765344), "New Optimizations when loading systems". It looks the path up in a `fileMap` built during the scan and **drops** the `exists()` fallback, which is a behavior change: entries for existing files the scan skipped are ignored.
* **ES d9efd746** `Gamelist.cpp:154`: `if(!trustGamelist && !Utils::FileSystem::exists(path))` runs for every `<game>` / `<folder>` entry, then `findOrCreateFile` walks the tree. `exists` caches its answer, but the cache is cold here (`populateFolder` never calls it), so this is one `stat` per entry of a file just read by `readdir`.
* **Rust port**: same (`gamelist.rs:161`, then `find_or_create_file`).
* **Proposal (1:1-safe)**: when `!trust_gamelist`, first walk the in-memory tree (`get_children_by_filename` per path component, no creation). If the file is found and the scan saw it as a regular file or a real directory (from item 5's `d_type`, so not a symlink, whose target may be broken), insert `path -> true` into the `exists` cache without a `stat`, then continue exactly like ES. Otherwise call `exists()` as ES does. This keeps the same answers, logs and cache contents. Value: one fewer lookup per gamelist entry, large on exFAT directories with thousands of ROMs and on network shares. Not measured.

## 7. Collection entries deep-copy their source's metadata (b, memory)

* **Batocera**: [2e7fe3ef9](https://github.com/batocera-linux/batocera-emulationstation/commit/2e7fe3ef961467355d28bd1abf258b6382dbb366), "Perfs/Memory : Optimized Collections loading & memory usage". `CollectionFileData::getMetadata()` returns the source's `MetaDataList`, with no copy.
* **ES d9efd746** `FileData.cpp:330-362`: the constructor and `refreshMetadata()` do `metadata = mSourceFileData->metadata;`, a full map copy including `desc`. `getAllGamesCollection()` (`CollectionSystemManager.cpp:759-767`) populates the all-games collection on demand, also for custom collections. So with "All games" or any custom collection, every game's metadata exists twice; favorites and last-played add more copies.
* **Why not share like Batocera**: ES relies on the snapshot. `updateCollectionSystem` (`:265-267`) removes a collection entry from the collection's filter index *before* `refreshMetadata()`, using the old values. Sharing would decrement the wrong index keys.
* **Rust port**: `MetaDataList.values: Box<[Cow<'static, str>]>` (`meta_data.rs:148`); `new_collection` (`file_data.rs:184`) and `refresh_metadata` (`:503-508`) `clone()` it deeply.
* **Proposal (1:1-safe)**: make the owned variant reference-counted, for example `enum Value { Default(&'static str), Shared(Rc<str>) }`. Clones then copy only pointers, and `set` replaces a value instead of mutating a shared one, so snapshot semantics are kept exactly. Saves roughly the scraped text size per collection entry (descriptions dominate; tens of MB for 20k scraped games with all-games on). Check that the threaded loader's `LoadedSystem` "closed graph" `Send` argument still holds (it does: no `Rc<str>` is shared across systems at load time). Pure implementation change; note it under "MetaData" in `app-data.md`.

## 8. Do not rewrite es_settings.cfg when nothing changed (b)

* **Batocera**: [665f8288a](https://github.com/batocera-linux/batocera-emulationstation/commit/665f8288aca8cd132e588a40f30f68b7a8cab840). The setters set `mWasChanged` only when the value differs, and `saveFile()` returns early when it is false. The same commit also stops saving default values; see section d.
* **ES d9efd746**: `GuiSettings::save()` (`GuiSettings.cpp:23-32`, same in `GuiScreensaverOptions.cpp`) runs whenever the menu closes, as long as it has save functions (always). It calls `Settings::saveFile()` (`Settings.cpp:210-247`), which always `save_file`s and fires `config-changed` and `settings-changed`. So just opening and closing an options menu writes the SD card.
* **Rust port**: same (`settings.rs:474-481`).
* **Proposal (1:1-safe)**: keep the bytes last read or written. In `save_file`, serialize and compare: if they are equal, skip the file write but **still fire both events**, so scripts see exactly what ES does. The only difference is the file's mtime. Costs a few KB of RAM. Document it in `core-utils.md`. The first save after startup may still write once, because ES's formatting can differ from a hand-edited file.

## 9. CollectionSystemManager: map copies (b; for the wave 4b port)

* **Batocera**: [97fb8b6da](https://github.com/batocera-linux/batocera-emulationstation/commit/97fb8b6da) ("FileData : Big refactoring") shares one `pMap` across all custom collections. [2c59d8382](https://github.com/batocera-linux/batocera-emulationstation/commit/2c59d8382b8143a2965b92887bf470394a858b31) passes `CollectionSystemData` by const reference.
* **ES d9efd746**: `CollectionSystemManager.cpp:1025` copies the all-games map for each custom collection:
  ```cpp
  std::unordered_map<std::string,FileData*> allFilesMap = getAllGamesCollection()->getRootFolder()->getChildrenByFilename();
  ```
  `:104` copies a collection's map on every save. `updateCollectionSystem(FileData*, CollectionSystemData sysData)` (`:248`) copies the struct for every collection, on every `refreshCollectionSystems`, which runs at each launch and edit.
* **Proposal**: when porting, borrow (`Ref`) instead of cloning. There is no observable effect, so no deviation note is needed beyond "no copy".

---

## c. Optional features in this area (brief)

* **Gamelist recovery journal** ([db629c7a8](https://github.com/batocera-linux/batocera-emulationstation/commit/db629c7a8), [3d0d128bf](https://github.com/batocera-linux/batocera-emulationstation/commit/3d0d128bf), [a7693b612](https://github.com/batocera-linux/batocera-emulationstation/commit/a7693b612)): each metadata change is written immediately as a one-entry XML under `~/.emulationstation/recovery/<system>/`, merged at load, and deleted after a successful gamelist save. It protects "on exit" mode against SIGTERM, crashes and power cuts, which are common on MiSTer. Cost: one small file write per change, and a directory listing per system at load. If wanted, put it behind a setting. A cheaper alternative for MiSTer: an atomic write plus "always" mode.
* **`<gametime>` metadata** ([0e918900d](https://github.com/batocera-linux/batocera-emulationstation/commit/0e918900d)): play time; new tag, schema change.
* **Unicode-aware case folding for sorting and search** ([bb38cbe46](https://github.com/batocera-linux/batocera-emulationstation/commit/bb38cbe46), [7e5ea0e38](https://github.com/batocera-linux/batocera-emulationstation/commit/7e5ea0e38)): it changes sort order and filter keys, so only behind a setting.
* **Rescan depth limit** ([b69fb143c](https://github.com/batocera-linux/batocera-emulationstation/commit/b69fb143c)): limits ROM subfolder recursion. Useful for huge trees, but a behavior change.

## d. Not to take (brief)

* **[3278cefcd](https://github.com/batocera-linux/batocera-emulationstation/commit/3278cefcd6052fbf067b0224a45cea46d168bb85)** (save even if gamelist.xml fails to parse): pugixml keeps only the nodes before the error, and roxmltree keeps none. Writing would destroy every entry after the error. ES's refusal (`Gamelist.cpp:233-237`) is the safer behavior; keep it.
* **Canonical-path matching in `updateGamelist`** (part of cdfaed6d1): `getCanonicalPath` on every XML entry costs an `lstat` per path component per save, and changes matching semantics.
* **Not saving default-valued settings** (part of 665f8288a): it changes the file content and the upgrade semantics (defaults changed by a new version would apply silently).
* **Skipping `images/`, `videos/`, `manuals/` and dot folders while scanning** ([5dd93e92f](https://github.com/batocera-linux/batocera-emulationstation/commit/5dd93e92f), [34729ff18](https://github.com/batocera-linux/batocera-emulationstation/commit/34729ff18)): a behavior change (systems with `.png` ROMs, PICO-8). Item 5 gets most of the gain without it.
* **Dropping `exists()` for gamelist entries not found by the scan** (2c8f20594): a behavior change; use item 6's variant.
* **Batocera's global FileCache with negative "dir/*" entries**: stale answers, and its `DT_UNKNOWN` / `DT_LNK` bugs (see item 5).
* **Not applicable to d9efd746** (already fixed in ES, or the code does not exist there):
  * [d08bc5e0e](https://github.com/batocera-linux/batocera-emulationstation/commit/d08bc5e0e) (12 AM/PM): ES uses `strftime`.
  * [2cff0ea36](https://github.com/batocera-linux/batocera-emulationstation/commit/2cff0ea36) (`.\` paths): ES's `getGenericPath` already converts `\`.
  * [17d41546d](https://github.com/batocera-linux/batocera-emulationstation/commit/17d41546d) (`getFileSize` of 8 GB files): no `getFileSize` in ES.
  * [a5521e456](https://github.com/batocera-linux/batocera-emulationstation/commit/a5521e456) (`splitAny`): Batocera-only function.
  * [5c3e3555f](https://github.com/batocera-linux/batocera-emulationstation/commit/5c3e3555f) (changed flag reset in the FileData constructor): already in ES (`FileData.cpp:27`).
  * [61b9844bf](https://github.com/batocera-linux/batocera-emulationstation/commit/61b9844bf) (O(n²) destructor): ES's `~FileData` does not delete children.
  * [4429fa9c6](https://github.com/batocera-linux/batocera-emulationstation/commit/4429fa9c6) / [5a22a8476](https://github.com/batocera-linux/batocera-emulationstation/commit/5a22a8476) (last played): already in ES.
  * [42ab4d4f6](https://github.com/batocera-linux/batocera-emulationstation/commit/42ab4d4f6) (screensaver): ES's screensaver code differs.
  * f98013a24, a4800456e, 3f268837b: regressions of Batocera's own refactors.
* **Already avoided by the Rust port**:
  * [7085f54b7](https://github.com/batocera-linux/batocera-emulationstation/commit/7085f54b7) (multithreaded logging crash): `log.rs` uses a `Mutex<BufWriter>`.
  * Batocera's `chars2Unicode` bounds fix: `string_util.rs` `byte_at` returns 0 past the end.
  * [45ec41c1f](https://github.com/batocera-linux/batocera-emulationstation/commit/45ec41c1f) / [06b68f09e](https://github.com/batocera-linux/batocera-emulationstation/commit/06b68f09e) (faster comparisons): sort keys are computed once per file.
  * ThreadPool busy-waiting: the port uses condition variables.

## Related observations (not from Batocera, found while comparing)

* **Concurrent async gamelist writes can corrupt the file** (ES `Gamelist.cpp:373-387`, Rust `gamelist.rs`, `std::fs::write` in a spawned thread). With `AsyncFileIO` and "always" mode, two quick save points for the same system start two writers on the same path. Both truncate, then write from offset 0; if the earlier, longer content lands last, the file ends with leftover bytes of the longer version. Status: reasoned from the code, not reproduced.
* **No atomic writes anywhere**: gamelist.xml, es_settings.cfg and collection `.cfg` are truncated in place (`save_file`, `ofstream`). Batocera does not fix this either. A power cut during a save leaves a truncated file, which item d-1 then refuses to update forever. Suggested deviation: write `path.tmp`, then `fsync` and `rename`, and serialize per-path async writes. That would fix both points above.
* **ES quirk to keep and document**: `deleteCollectionFiles` sets `needsSave` on a copy (`CollectionSystemManager.cpp:326-338`), so deleting a game does not mark its custom collections dirty. Batocera has the same code.
