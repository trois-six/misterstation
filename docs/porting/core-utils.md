---
type: Porting Notes
title: Core utilities, settings, log, platform, scripting, power saver, HTTP
description: "The base layer of the program: strings, files, dates, numbers, XML, zip archives, settings, log, HTTP, event scripts and system calls."
tags: [porting, es-core, utils, settings, log, xml, pugixml, strftime, printf, strtod, http]
status: draft
sources:
  - { id: es-string-util, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/utils/StringUtil.cpp, title: StringUtil.cpp }
  - { id: es-string-util-h, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/utils/StringUtil.h, title: StringUtil.h }
  - { id: es-fs-util, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/utils/FileSystemUtil.cpp, title: FileSystemUtil.cpp }
  - { id: es-fs-util-h, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/utils/FileSystemUtil.h, title: FileSystemUtil.h }
  - { id: es-time-util, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/utils/TimeUtil.cpp, title: TimeUtil.cpp }
  - { id: es-time-util-h, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/utils/TimeUtil.h, title: TimeUtil.h }
  - { id: es-thread-pool, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/utils/ThreadPool.cpp, title: ThreadPool.cpp }
  - { id: es-thread-pool-h, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/utils/ThreadPool.h, title: ThreadPool.h }
  - { id: es-profiling, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/utils/ProfilingUtil.cpp, title: ProfilingUtil.cpp }
  - { id: es-profiling-h, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/utils/ProfilingUtil.h, title: ProfilingUtil.h }
  - { id: es-log, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/Log.cpp, title: Log.cpp }
  - { id: es-log-h, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/Log.h, title: Log.h }
  - { id: es-settings, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/Settings.cpp, title: Settings.cpp }
  - { id: es-settings-h, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/Settings.h, title: Settings.h }
  - { id: es-platform, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/platform.cpp, title: platform.cpp }
  - { id: es-platform-h, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/platform.h, title: platform.h }
  - { id: es-scripting, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/Scripting.cpp, title: Scripting.cpp }
  - { id: es-scripting-h, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/Scripting.h, title: Scripting.h }
  - { id: es-power-saver, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/PowerSaver.cpp, title: PowerSaver.cpp }
  - { id: es-power-saver-h, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/PowerSaver.h, title: PowerSaver.h }
  - { id: es-http-req, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/HttpReq.cpp, title: HttpReq.cpp }
  - { id: es-http-req-h, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/HttpReq.h, title: HttpReq.h }
  - { id: es-async-handle, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/AsyncHandle.h, title: AsyncHandle.h }
  - { id: pugixml, resource: https://github.com/zeux/pugixml/blob/ee86beb30e4973f5feffe3ce63bfa4fbadf72f38/src/pugixml.cpp, title: pugixml.cpp (v1.15, ES's submodule) }
  - { id: glibc-strftime, resource: https://sourceware.org/glibc/manual/latest/html_node/Formatting-Calendar-Time.html, title: GNU C Library manual, Formatting Calendar Time }
  - { id: appnote, resource: https://pkware.cachefly.net/webdocs/casestudies/APPNOTE.TXT, title: "ZIP File Format Specification (APPNOTE.TXT)" }
  - { id: python-zipfile, resource: https://docs.python.org/3/library/zipfile.html, title: "Python zipfile module" }
---

# Core utilities

The base layer of the program: strings, files, dates, numbers, XML, zip
archives, settings, the log, HTTP, event scripts and system calls. The code
marks ES's quirks `// ES quirk:` and its fixes `// ES bug fixed:`.

## Module map

| ES | Rust | Notes |
|---|---|---|
| `Utils::String` | `core::utils::string_util` | cursors are byte offsets; also Batocera's `toInteger` and the reader of its `key=value` files |
| `Utils::FileSystem` | `core::utils::file_system_util` | the Unix code only |
| `Utils::Time` | `core::utils::time_util` | see [Time formatting](#time-formatting) |
| `Utils::ThreadPool` | `core::utils::thread_pool` | |
| `Utils::Profiling`[^es-profiling] | none | ES only prints an empty table; measuring is done with the `perf-stats` feature ([development guide](../development.md)) |
| pugixml | `core::utils::{pugixml, xml_writer}` | see [XML](#xml) |
| C's `printf("%g")`, `strtod`, `atoi` | `core::utils::c_num` | see [C-locale numbers](#c-locale-numbers) |
| `Log` | `core::log` | behind the `log` crate |
| `Settings` | `core::settings` | see [Settings](#settings) |
| `platform.h` | `core::platform` | |
| `Scripting` | `core::scripting` | see [Scripting](#scripting) |
| `PowerSaver` | `core::power_saver` | |
| `HttpReq` | `core::http_req` | `ureq`, one thread per request |
| `AsyncHandle` | `core::async_handle` | |
| none | `core::utils::zip` | see [Zip archives](#zip-archives) |
| none | `core::utils::base64` | |
| none | `core::sys` | see [System calls](#system-calls-coresys) |

Names are ES's in snake case, with the same arguments. A null pugixml node
is an `Option`; `quitES`'s SDL event is a flag the main loop polls
(`take_pushed_quit_event`). Rust strings are UTF-8, so a file name or an XML
value that is not is converted with replacement characters; `*_bytes`
functions exist where the exact bytes matter.

# XML

ES reads and writes its files with pugixml, whose language is not quite XML,
and its files rely on it. A strict parser would refuse files ES accepts, so
the parser and the writer are ported[^pugixml].

**What pugixml accepts**, and so does this parser:

* several top-level elements (`es_settings.cfg` has no root), text outside
  the root, duplicated attributes, control characters raw or as `&#1;`;
* unknown entities and lone `&` kept as they are; `&#0;` ends the value;
* UTF-8, UTF-16, UTF-32 and Latin-1, detected as pugixml does;
* a document without an element is an error, and an error keeps the tree
  parsed so far. The messages and offsets are pugixml's.

**What it writes** is byte for byte pugixml 1.13 to 1.15's `save_file`: tab
indentation, `<x />` for an element without a child, `<x></x>` around an
empty text, and its escapes. Comments and declarations are not kept, since
the default options drop them when reading. `xml_writer::Writer` writes the
same bytes element by element, without building a tree: a large gamelist or
the settings are saved this way.

**Limits** pugixml does not have. Here code walks the tree by recursion and
a failed allocation ends the program, so these fail with pugixml's "out of
memory" status instead: more than 256 nested levels, a file above 256 MiB.

**Speed.** XML is 10 to 20 % of ES's start, so:

* the parser works in place and the document keeps the parsed buffer as the
  store of its strings, checked as UTF-8 once;
* nodes are entries of two arrays, not allocations;
* long scans look at a machine word at a time. NEON instructions were not
  used: they are not stable Rust on ARMv7 and gain little on runs this
  short.

# C-locale numbers

ES formats and reads numbers with the C library, in the "C" locale.
`core::utils::c_num` does the same in Rust, character for character:
`format_g` (`%g`), `strtod`, `strtof`, `atoi`. The two C libraries differ
on a few inputs (negative NaN, when an overflow is reported) and each target
follows its own, glibc or musl.

# Time formatting

`timeToString` uses `strftime`. ES runs on glibc; the DE10-Nano has musl,
which writes years above 9999 and below 1000 otherwise and fails on an
unknown conversion. `time_util` therefore has its own implementation of
glibc's, in the "C" locale, with its flags, widths and
modifiers[^glibc-strftime]. The result is ES's on every target.

The time zone belongs to the whole process. A lock is shared around each C
call that reads it, and taken alone by `reload_zone`, which the MiSTer's time
zone menu calls.

# Settings

`es_settings.cfg` keeps ES's format, key order and "don't save" list. The
settings are one instance behind a lock, not one per thread: worker threads
read them, and values from the command line are never saved, so copies would
differ.

* **Defaults that follow Batocera** rather than ES, because its behavior is
  the default here: `EnableSounds` off, `CollectionSystemsAuto`
  `all,favorites`, `ThreadedLoading` on, `PowerSaverMode` `default`,
  `Scraper` `ScreenScraper`, `ScraperResizeWidth` 640, `UIMode_passkey`
  `aaaba`, `SortAllSystems` on (on a Batocera installation only), and
  `MaxVRAM` from the machine's memory: 128 MB up to 1 GB of RAM, 256 up to
  2, 384 up to 4, 512 above.
* **Keys of our own**: `Renderer`, `VideoDriver`, `FbDevice`. The keys of
  Batocera's features are written only when they differ from their default,
  so the file stays one ES can read
  ([settings and startup](batocera-settings-startup.md)).
* **Written only when something changed.** ES writes the file and fires
  `config-changed` each time a menu closes; here only when the content
  differs, as Batocera. The file is replaced atomically.
* **Reads are cached.** ES reads several settings at each frame. Each thread
  keeps the last values read, valid until any setting changes
  (`GENERATION`), so a read takes about 85 instructions instead of 540, 11 %
  of an idle frame of the system view. `get_string_with` lends a string
  without copying it.

# Scripting

ES's events, folders and arguments[^es-scripting], with Batocera's scripts
([event scripts](batocera-scripting.md)):

* scripts run in the background, except for the events that must wait
  (`sleep`, `game-start`, `game-end`, `quit`, `reboot`, `shutdown`), which
  stop at the first failure as in ES;
* the script folders are listed once, then again when inotify reports a
  change: an event without a script costs almost nothing;
* identical consecutive `-selected` events run once.

# Zip archives

`core::utils::zip` is the only zip reader of the program: ROM checksums,
CBZ pages, content packages, the MiSTer's updater. It reads stored and
deflated members, ZIP64, and archives with a comment[^appnote].

* **Names** are UTF-8 for what Batocera reads with miniz, and code page 437
  without the UTF-8 flag for the updater, as Python's `zipfile` gives
  Downloader[^python-zipfile].
* **Encrypted members** can be listed for their checksum, never read; the
  installer and the updater refuse such an archive.
* **Nothing lands outside the destination**: `/` and `\` both separate
  folders, `..` is dropped, links are skipped. A member is written beside its
  destination and renamed once its CRC-32 is right, so a failure leaves the
  old file.
* **Memory is bounded**: only the directory of the archive (32 MiB at most)
  is held, members go through a small buffer. Opening reads the last 22
  bytes, then the directory; most archives need nothing more.

# System calls (`core::sys`)

The program's Linux system calls, behind safe functions. Most go through
`rustix`; `core::sys` holds what it cannot express, and the kernel's
structures ([unsafe policy](../ARCHITECTURE.md)).

| Module | What |
|---|---|
| `sys` | `poll`, a netlink socket, the number of CPUs, `shell` (C's `system()`, kept for its handling of signals) |
| `sys::eventfd`, `sys::inotify` | wake-ups, file watches |
| `sys::ioctl`, `input`, `kd`, `fb`, `rtc`, `alsa`, `block` | one safe function per kernel request |
| `sys::mmap` | mappings of files and devices; `FileBytes` reads small files and maps large ones |
| `sys::signal` | the one signal handler: it sets a flag and wakes a thread |
| `sys::ifaddrs`, `sys::rtnetlink` | network interfaces and addresses, read from the kernel as the C libraries do |
| `sys::process`, `sys::time` | child processes, the clock's drift |

`online_cpus` counts the CPUs the program may use, so its thread pools fit
when it is restricted to fewer.

# Deliberate differences

| Area | ES | Here, and why |
|---|---|---|
| `ThreadPool` | idle workers wake every millisecond, `wait()` spins | they sleep until there is work: two cores only |
| `string_util::replace`, paths | several passes per string | one pass, same result; a path that is already generic is not copied |
| `getCanonicalPath` of an absolute path | also asks the current folder and whether the file exists | not needed for the result, as in Batocera |
| the cache of `exists` | whole paths | the folder once, then the file names: 0.5 MB instead of 2.3 with 8,050 games |
| `Log` | | records of the libraries are left out; a panic is written to the log, because error output goes nowhere on a MiSTer |
| `HttpReq` | curl, the system's certificates | `ureq` and `rustls` with Mozilla's certificates built in, which cross-compile statically. Error texts are curl's |
| `PowerSaver`, in `default` mode | the loop sleeps until the screensaver is due, so a clock freezes | it wakes every 40 ms, as Batocera |
| MAME names | loaded at start, one string each (81,000) | loaded on first use, in one block per list. Without an arcade system this alone saves 4 MB of reading |

With the DE10-Nano at about 600 M instructions per second, the work on XML,
paths and names takes about a second off the start with 8,050 games.

# ES bugs fixed

| ES | Problem | Fix |
|---|---|---|
| `getAbsolutePath`, `getCWDPath`[^es-fs-util] | endless recursion when the current folder was deleted or its path is long | resolved against `/` |
| `replace`[^es-string-util] | hangs when the replacement contains the text replaced (a ROM named with `%ROM%`) or the text is empty | replaced once, left to right |
| `endsWith`[^es-string-util] | looks at the first occurrence: `custom-a.cfg.cfg` is ignored | a plain suffix test |
| `toUpper`, `toLower` | ASCII only: "VIDéO" | Batocera's table (Latin, Greek, Cyrillic, Armenian, Georgian), its own mistakes fixed ([sort and filter](batocera-sort-filter.md)) |
| `unicode2Chars` | U+FFFF is badly encoded | fixed |
| `delimitedStringToVector` | crashes on an empty delimiter | the last piece is empty |
| `getCanonicalPath`[^es-fs-util] | a cycle of links loops forever | empty after 40 links, the kernel's limit |
| `resolveSymlink` | ignores the result of `readlink` | uses it |
| `removeCommonPath` | `/home/pi2/x` is taken as inside `/home/pi` | the prefix must end at a `/` |
| `isExecutable` | accepts sockets | regular files only |
| `getEscapedPath` | `` ` ``, `\|`, tabs and newlines are not escaped: a ROM's name can run a command, as root | escaped or quoted. `%ROM%` stays ES's text otherwise ([launch](batocera-launch.md)) |
| `Settings::loadFile`[^es-settings] | a file that does not parse is overwritten with the defaults at the next save | copied to `es_settings.cfg.bak` first |
| `stringToTime`, `localtime`[^es-time-util] | reads past the end; a null result is used | bounded; zeros |
| `ThreadPool()`[^es-thread-pool] | no worker on a one-core machine, so `wait()` never returns | at least one |
| `Scripting::fireEvent`[^es-scripting] | `$` and `` ` `` in a game's name are run by the shell; a script folder found twice runs twice | escaped; once |
| `HttpReq`[^es-http-req] | no time limit when a server stops answering; no size limit | 60 s without data; 32 MiB unless the caller says otherwise |

# Quirks kept

* `trim` strips spaces and tabs only. `vectorToDelimitedString` always
  sorts. A delimiter of several bytes is skipped by one byte only.
* `exists` remembers each answer until the program itself creates or removes
  the file.
* The extension of a name without a dot is `.`; the file name of `/` is `.`;
  the parent of `/a` is empty; `\` becomes `/` even on Unix.
* `stringToTime` skips a character for each literal one of its format
  without checking it; a year below 1900 counts from 1900. A negative time
  is 0.
* `Settings` logs an unknown key, then keeps it with its default, which is
  saved later.
* Errors are also written to the error output, and everything is before the
  log opens[^es-log].
* An event stops at its first empty argument.
* The power saver is off during the screensaver when its wake-up is shorter
  than the mode's[^es-power-saver].
* Any HTTP status is a success (the scrapers rely on it), at most 2
  redirects are followed, no `User-Agent` is sent.

[^es-profiling]: ProfilingUtil.cpp
[^pugixml]: pugixml.cpp (v1.15, ES's submodule)
[^glibc-strftime]: GNU C Library manual, Formatting Calendar Time
[^es-scripting]: Scripting.cpp
[^appnote]: ZIP File Format Specification (APPNOTE.TXT)
[^python-zipfile]: Python zipfile module
[^es-fs-util]: FileSystemUtil.cpp
[^es-string-util]: StringUtil.cpp
[^es-settings]: Settings.cpp
[^es-time-util]: TimeUtil.cpp
[^es-thread-pool]: ThreadPool.cpp
[^es-http-req]: HttpReq.cpp
[^es-log]: Log.cpp
[^es-power-saver]: PowerSaver.cpp
