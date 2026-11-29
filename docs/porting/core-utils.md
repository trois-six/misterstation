---
type: Porting Notes
title: Core utilities, settings, log, platform, scripting, power saver, HTTP
description: How ES's es-core utility layer (StringUtil, FileSystemUtil, TimeUtil, ThreadPool, ProfilingUtil, Log, Settings, platform, Scripting, PowerSaver, HttpReq, AsyncHandle) and pugixml's parser and writer map to MiSTerStation's Rust modules.
tags: [porting, es-core, utils, settings, log, xml, pugixml, strftime, printf, strtod, http]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-29T20:00:00Z }
sources:
  - { id: es-string-util, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/utils/StringUtil.cpp, title: StringUtil.cpp }
  - { id: es-string-util-h, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/utils/StringUtil.h, title: StringUtil.h }
  - { id: es-fs-util, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/utils/FileSystemUtil.cpp, title: FileSystemUtil.cpp }
  - { id: es-fs-util-h, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/utils/FileSystemUtil.h, title: FileSystemUtil.h }
  - { id: es-time-util, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/utils/TimeUtil.cpp, title: TimeUtil.cpp }
  - { id: es-time-util-h, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/utils/TimeUtil.h, title: TimeUtil.h }
  - { id: es-thread-pool, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/utils/ThreadPool.cpp, title: ThreadPool.cpp }
  - { id: es-thread-pool-h, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/utils/ThreadPool.h, title: ThreadPool.h }
  - { id: es-profiling, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/utils/ProfilingUtil.cpp, title: ProfilingUtil.cpp }
  - { id: es-profiling-h, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/utils/ProfilingUtil.h, title: ProfilingUtil.h }
  - { id: es-log, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/Log.cpp, title: Log.cpp }
  - { id: es-log-h, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/Log.h, title: Log.h }
  - { id: es-settings, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/Settings.cpp, title: Settings.cpp }
  - { id: es-settings-h, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/Settings.h, title: Settings.h }
  - { id: es-platform, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/platform.cpp, title: platform.cpp }
  - { id: es-platform-h, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/platform.h, title: platform.h }
  - { id: es-scripting, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/Scripting.cpp, title: Scripting.cpp }
  - { id: es-scripting-h, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/Scripting.h, title: Scripting.h }
  - { id: es-power-saver, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/PowerSaver.cpp, title: PowerSaver.cpp }
  - { id: es-power-saver-h, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/PowerSaver.h, title: PowerSaver.h }
  - { id: es-http-req, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/HttpReq.cpp, title: HttpReq.cpp }
  - { id: es-http-req-h, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/HttpReq.h, title: HttpReq.h }
  - { id: es-async-handle, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/AsyncHandle.h, title: AsyncHandle.h }
  - { id: pugixml, resource: https://github.com/zeux/pugixml/blob/ee86beb30e4973f5feffe3ce63bfa4fbadf72f38/src/pugixml.cpp, title: pugixml.cpp (v1.15, ES's submodule) }
  - { id: glibc-strftime, resource: https://sourceware.org/glibc/manual/latest/html_node/Formatting-Calendar-Time.html, title: GNU C Library manual, Formatting Calendar Time }
  - { id: es-reference, resource: /es-reference.md, title: Reference comparison against the real EmulationStation }
  - { id: batocera, resource: /research/batocera/report.md, title: "What MiSTerStation could take from Batocera's EmulationStation fork" }
  - { id: appnote, resource: https://pkware.cachefly.net/webdocs/casestudies/APPNOTE.TXT, title: "ZIP File Format Specification (APPNOTE.TXT)" }
  - { id: python-zipfile, resource: https://docs.python.org/3/library/zipfile.html, title: "Python zipfile module" }
---

# Core utilities: porting notes

Part of the line-by-line port described in [the architecture](../ARCHITECTURE.md).
Every function of each ES file is ported in ES's order, with ES's comments;
quirks are kept and marked `// ES quirk:` in the code.

## Module mapping

| ES | Rust | Notes |
|---|---|---|
| `Utils::String` | `core::utils::string_util` | cursors are byte offsets; `format` replaced by `format!`; also Batocera's `toInteger` and the `key=value` line reader of its files (`key_value_lines`: `batocera.conf`, path overrides, theme subsets) |
| `Utils::FileSystem` | `core::utils::file_system_util` | Unix branches only |
| `Utils::Time` | `core::utils::time_util` | C `mktime` / `localtime_r`; glibc's `strftime` reimplemented (see [Time formatting](#time-formatting)); Batocera's `secondsToString` as `seconds_to_string` (units translated by the caller: theme expressions translate, the details panel does not) and `seconds_to_clock` (day separator: a space in theme expressions, `:` in the system `gameTime` binding) |
| `Utils::ThreadPool` | `core::utils::thread_pool::ThreadPool` | |
| `Utils::Profiling` + `Profile*` macros[^es-profiling] | not ported | ES's only probe is `ProfileDump()` at exit (`main.cpp`), behind `USE_PROFILING`: an empty table. Measurements use the `perf-stats` feature and the `profiling` cargo profile ([development](../development.md)) |
| pugixml parser (`xml_document::load_file` / `load_string` / `load_buffer`, `xml_node`, `xml_attribute`, `xml_text`, `as_int`...) | `core::utils::pugixml` (new) | see [XML](#xml) |
| pugixml writer (`append_child`, `save_file`...) | `core::utils::xml_writer` (new) | see [XML](#xml) |
| (none: C `printf("%g")`, `strtod`, `strtof` of the C library) | `core::utils::c_num` (new) | see [C-locale numbers](#c-locale-numbers) |
| `Log` | `core::log` | sink of the `log` crate facade |
| `Settings` | `core::settings` | free functions over a process-wide instance |
| `platform.h` | `core::platform` | |
| `Scripting` | `core::scripting` | with Batocera's event scripts, see [Scripting](#scripting) |
| `PowerSaver` | `core::power_saver` | free functions over atomics; `leave_instant_mode` is the menus' "back to `default` from `instant`" (`setString("PowerSaverMode", "default"); PowerSaver::init()`) |
| `HttpReq` | `core::http_req::HttpReq` | `ureq` on a thread per request |
| `AsyncHandle` | `core::async_handle::{AsyncHandle, AsyncHandleBase}` | trait + embedded base |
| (none: Batocera's `Utils::Zip` on miniz, Downloader's `zipfile`) | `core::utils::zip` (new) | see [Zip archives](#zip-archives) |
| (none: `httplib`'s `base64_encode`, OpenSSH's fingerprints) | `core::utils::base64` (new) | standard base64, padded or not; the HfsDB login and the MiSTer SSH key fingerprints. CRC-32 is `crc32fast` everywhere (web image cache names included); a file's MD5 is `app::hasher::md5_of` |

## API mapping details

| ES | Rust |
|---|---|
| `chars2Unicode(s, cursor&)` | `chars2_unicode(s, &mut cursor)` |
| `unicode2Chars(u)` | `unicode2_chars(u) -> String`, `unicode2_chars_bytes(u) -> Vec<u8>` (byte-exact) |
| `scramble(in, key)` | `scramble(&str, &str) -> String`, `scramble_bytes(&[u8], &[u8])` (byte-exact) |
| `delimitedStringToVector(s, d, sort = false)` | `delimited_string_to_vector(s, d, sort)` |
| `getDirContent(path, recursive = false)` | `get_dir_content(path, recursive) -> Vec<String>` |
| `getAbsolutePath(path, base = getCWDPath())` | `get_absolute_path(path, &get_cwd_path())` |
| `removeCommonPath(path, common, bool& contains, skip)` | `remove_common_path(path, common, skip) -> (String, bool)` |
| `DateTime` operators / `Duration` getters | same names; `PartialOrd` on the time, `From<&DateTime> for TimeT` |
| `stringToTime(s, fmt = "%Y%m%dT%H%M%S")` | `string_to_time(s, DEFAULT_FORMAT)` |
| `ThreadPool::wait(work, delay = 50)` | `wait_with(&mut work, delay)` |
| `Log::get(level)` + `~Log()` | `log::error!` ... `log::debug!`; `format_line` builds one line |
| `Settings::getInstance()->getX(n)` | `settings::get_x(n)`; `getString` returns an owned `String` |
| `quitES(mode)` + `SDL_PushEvent(SDL_QUIT)` | `quit_es(mode)`; the main loop polls `take_pushed_quit_event()` |
| `Scripting::fireEvent(name, a1 = "", ..., a4 = "")` | `fire_event(name, &[a1, ...])` |
| `PowerSaver::mode` | `power_saver::Mode` (`value()` is ES's `int`) |
| `HttpReq::Status` `REQ_*` | `http_req::Status::*` (`Display` prints the integer, like ES's `<<`) |
| `HttpReq::getContent()` (`std::string`) | `get_content() -> &[u8]`, `get_content_string()` |
| `pugi::xml_document doc; doc.load_file(p)` | `let mut doc = XmlDocument::new(); doc.load_file(p) -> XmlParseResult` |
| `if(!result) ... result.description()` | `if !result.ok() { ... result.description() }`; `result.offset`, `result.encoding` |
| `node.child(n)`, `node.next_sibling(n)`, `node.children(n)` (null nodes) | `child(n) -> Option<XmlNode>`, `next_sibling_named(n)`, `children_named(n)` |
| `node.attribute(n).value()` / `.as_int()` | `attribute(n) -> Option<XmlAttribute>`, `.value()`, `.as_int()`... |
| `node.text().get()` / `.as_float(def)` / `.as_string(def)`, `child_value()` | `text().get()`, `text().as_float(def)`, `text().as_string(def)`, `text().data() -> Option<&str>`, `child_value()` |
| modifiable `xml_document` (`load_file` + edits + `save_file`) | `xml_writer::Document` (`load_file` / `load_string` / `load_buffer` return the `XmlParseResult`) |

No pre-existing signature of the stubs was changed. Additions: the `*_bytes`
variants, `log::install` / `log::format_line`, `settings::Settings` (the
struct, used by tests), `platform::{take_pushed_quit_event, get_quit_mode}`,
`power_saver::set_audio_check`, `time_util::DEFAULT_FORMAT` and the
`Duration::get_*` getters.

## XML

### Parser (`core::utils::pugixml`)

ES's XML library is pugixml 1.15 (submodule `ee86beb`), and every ES file
loader uses `load_file` (`load_string` for ScreenScraper answers) with the
default options, `parse_default` = `parse_cdata | parse_escapes |
parse_wconv_attribute | parse_eol`. MiSTerStation ports pugixml's DOM
parser instead of using a conforming XML parser, because pugixml accepts a
different language and ES's files rely on it[^pugixml]:

* encoding detection like `get_buffer_encoding`: UTF-8 (BOM skipped),
  UTF-16 and UTF-32 from their BOMs or from `<` / `<?` patterns, Latin-1
  from `<?xml ... encoding="ISO-8859-1"?>` or `latin1`; non-UTF-8 input is
  converted with pugixml's decoders (invalid sequences skipped);
* the in-place parser (`xml_parser::parse_tree`, `parse_question`,
  `parse_exclamation`, the DOCTYPE scanners, the `strconv_*` functions and
  their gaps), with every parse option; ES only uses the defaults;
* the statuses, `description()` texts and error offsets, including the
  final-character (`endch`) handling and the `No document element found`
  check;
* the node API ES uses, with pugixml's null nodes as `Option`.

Nodes and attributes are two arrays indexed by `u32` (no allocation per
node); the parse buffer is decoded in place exactly like pugixml, and the
names and values are the C strings in it: the buffer, validated as UTF-8
once, is kept as the document's string table (see "Performance" below;
a buffer that is not valid UTF-8 has its strings copied into a new table,
lossily converted). pugixml's value conversions (`as_int`,
`as_uint` with its saturating `0x` parser, `as_float` / `as_double` through
`strtod`, `as_bool`) and `set_value` formats (`%.9g`, `%.17g`) live there
too and are re-exported by `xml_writer`; the `strtod` and `%.*g` they use
are `core::utils::c_num`'s (see [C-locale numbers](#c-locale-numbers)).

Resource limits (not in pugixml, which parses any depth iteratively and
fails with `status_out_of_memory` when an allocation fails, where Rust
aborts):

* elements nested deeper than 256 levels (`MAX_DEPTH`) fail the parse with
  `status_out_of_memory`, the tree parsed before them kept: the code
  walking the tree here recurses (the copy into `xml_writer`, its writer,
  the theme loader), so a few kilobytes of `<a><a><a>...` in a gamelist,
  a theme or a scraper answer overflowed the stack. Real files nest fewer
  than ten levels;
* `load_file` refuses a file larger than 256 MiB (`MAX_FILE_SIZE`) with
  `status_out_of_memory`, and allocates the file buffer fallibly (the same
  status instead of an abort);
* the nodes reserved before parsing (one per `<` byte) are capped at
  256 Ki nodes (11 MiB): a file of `<` reserved 44 times its size before
  failing at its first tag. Larger documents grow while parsing.

### Writer (`core::utils::xml_writer`)

pugixml's `save_file` output (versions 1.9 to 1.15, `format_default`, tab
indent) is reproduced by porting its `node_output` state machine and its
escaping tables[^pugixml]:

* `<?xml version="1.0"?>` and a newline first, unless the document has a
  declaration node;
* children indented with tabs; childless elements as `<x />`; text inline
  (`<x>text</x>`); an element holding only an empty text node as `<x></x>`
  (released pugixml; only pugixml master writes `<x />`);
* escaping of pugixml 1.13-1.15 (the versions current distributions ship):
  text escapes `& < >` and control characters except tab/LF/CR; attribute
  values escape `& < "` and all control characters, never `'` or `>`;
  control characters as two-digit `&#NN;`; a value ends at its first NUL.

`Document::load_file` / `load_string` / `load_buffer` parse with the
pugixml port and copy the tree (elements, attributes, PCDATA and CDATA:
what `parse_default` keeps; no comments, PIs, declaration, DOCTYPE or
whitespace-only text), so `load` + edits + `save` gives ES's bytes; on a
parse error the document holds the partial tree, like pugixml's.

`Writer` writes the same bytes as `Document::save` while the document is
produced, element by element (`start_element`, `attribute`, `text`,
`end_element`), or node by node from a parsed document (`dom_node`),
without building the tree: `node_output`'s state machine run as the nodes
come. Tests check it against `Document::save` on settings-like,
gamelist-like and mixed documents, and on parsed documents.

### pugixml behavior preserved

* Control characters load, raw or as references (`&#1;`, `&#01;`,
  `&#x1b;`), and are written back as `&#NN;`; ES writes them when a
  scraped description contains one.
* Unknown entities and malformed references (`&nbsp;`, `&amp`, `&#;`,
  `&#1a;`, a lone `&`) stay verbatim; `&#0;` ends the value (C string);
  surrogates and code points above U+10FFFF are encoded like pugixml's
  UTF-8 writer (then stored lossily, see below); `&#X41;` (capital X) is
  not a reference.
* Text outside the root element is skipped, several top-level elements
  are kept (`es_settings.cfg`), `]]>` and `>` are ordinary text, duplicated
  attributes and namespace prefixes are plain names, a raw NUL ends the
  document, a non-top-level `<?xml ...?>` is skipped.
* A document without any element fails with `No document element found`.
* A Latin-1 file without non-ASCII byte is parsed in place without a
  terminator: its last character is checked as pugixml's `endch` (a
  trailing `<` is `Could not determine tag type`).
* `load_file` reports `File was not found` for any `fopen` failure and
  `Error reading from file/stream` for directories and other non-regular
  files.

## C-locale numbers

ES formats floats with `std::ostream << float` (`%g`, precision 6) and
pugixml's `set_value` (`%.9g`, `%.17g`), and reads them with `std::stof`
(`strtof`), pugixml's `as_float` / `as_double` and `atof` (`strtod`). ES
never calls `setlocale(LC_NUMERIC)`, so these are the C library's "C"
locale conversions. `core::utils::c_num` implements them in Rust (no
libc call, no `unsafe`), character for character:

* `format_g(value, precision)`: Rust's exact `{:.*e}` rounding (ties to
  even, as the C libraries in the default rounding mode), the `%f` style
  when the decimal exponent X satisfies `-4 <= X < precision` and the `%e`
  style otherwise, trailing zeros and a trailing `.` removed, an exponent
  of at least two digits, `inf` / `-inf` / `nan` / `-nan`; a precision of
  0 counts as 1. `ostream_float` is `format_g(f64::from(value), 6)`.
* `strtod` / `strtof`: the longest prefix of C's grammar (C `isspace`,
  a sign, a decimal number whose exponent is only taken with a digit, a
  `0x` number with an optional binary exponent, `0x` alone reading as
  `0`, `inf` / `infinity`, `nan` / `nan(chars)` with its closing
  parenthesis, any case), converted by Rust's correctly rounded parser
  (decimal, straight to `f32` for `strtof`: no double rounding) or by an
  exact binary rounding to nearest even (hexadecimal). They return the
  value, the bytes consumed (`endptr - nptr`) and whether C sets
  `ERANGE`: an overflow to infinity, or a nonzero number whose result is
  subnormal or zero and inexact (glibc's rule).
* `atoi`: glibc's `(int) strtol(s, NULL, 10)` (C `isspace`, a sign, the
  leading digits, saturated to the `long` range, then narrowed to
  `int`). It is the one C `atoi` of the port (metadata, sorts, command
  line, image playlists, the cue sheet reader, `wpa_supplicant.conf`);
  Batocera's `Utils::String::toInteger` (digits up to `.`, a space or a
  line break, anything else gives 0) is `string_util::to_integer`, and
  `to_integer_i64` for the callers that keep its 64-bit value (theme
  expressions, `Retry-After`).
* musl's differences are reproduced on musl targets (the DE10-Nano's C
  library): `-nan` reads as a NaN without its sign; a decimal number
  rounded up to a power of two (into the next binade) reports no
  `ERANGE`; a hexadecimal number reports `ERANGE` from the exponent of
  its first eight significant digits only (musl's `hexfloat`: some
  overflows to infinity and underflows to zero go unreported) or when a
  power of two rounds to zero.

The tests compare both against the C library, glibc on the development
PC and musl under `qemu-arm`: about 60 000 `%.*g` conversions (random
bit patterns, widened floats, short decimals, precisions 0 to 18) and
60 000 `strtod` / `strtof` inputs (shortest representations of random
numbers, random strings of the grammar's pieces: values, consumed
lengths and `ERANGE`), plus a table of glibc's outputs with musl's
differences marked.

## Time formatting

`timeToString` is C `strftime` into a 256 byte buffer. ES is built
against glibc, whose results differ from musl's, the DE10-Nano's C
library: musl writes years above 9999 with a `+` (`+172340101`), pads
years below 1000 to four digits (`0005`), computes `%C` / `%y` / `%g`
differently for negative years and fails the whole conversion on an
unknown specifier (`%v`). `time_util` therefore formats with its own
implementation of glibc's `strftime` in the "C" locale (ES never calls
`setlocale`): every conversion, the GNU flags `_ - 0 ^ #`, field widths,
the `E` and `O` modifiers (no era or alternative digits in the C locale),
unknown conversions copied as written, a final `%` printed, `""` when the
result needs 256 bytes or more[^glibc-strftime]. It was written from
glibc's documented and observed behavior (no glibc code) and is checked
against the C library on glibc targets (about 200 000 format and date
combinations) and against ES's `timeToString`[^es-reference].

The C library's time zone is process-wide, and a zone change on musl
goes through `TZ` (see the MiSTer time zone menu), which musl's and
glibc's `localtime_r` read with an unlocked `getenv`. `time_util` holds
a lock (`ZONE`, a `RwLock<()>`) shared around each C call (`mktime`,
`localtime_r`, `tzset` and the zone name of `%Z`, read while the lock
is still held), and `reload_zone` takes it alone around `setenv` and
`tzset`. An uncontended read lock is one atomic operation per log line.

## Settings

* `setDefaults` is complete. Branches: `_RPI_` not defined (`MaxVRAM` 100,
  `AudioDevice` "Master"), `_OMX_` not defined (`ScreenSaverOmxPlayer`
  false, no `Subtitle*` keys)[^es-settings].
* MiSTerStation settings (marked block at the end of `set_defaults`):
  `Renderer` ("gl" with the `gl` feature, else "software"), `VideoDriver`
  ("sdl" with `sdl`, else "desktop" with `desktop`, else "fbdev"),
  `FbDevice` ("/dev/fb0"). They are strings, so (like every ES string)
  they are always saved.
* The keys of Batocera's features (`ADDED_DEFAULTS`, Batocera's defaults)
  are not inserted by `setDefaults`: the getters
  fall back to the table, and `saveFile` skips them while they hold their
  default, so the saved file stays ES's. Non-inserting getters
  (`get_*_or`, `with_string`) and `set_*_unless_default` serve the keys
  built at run time; `core::system_conf` (system-level keys) and
  `core::paths` (`emulationstation.ini`) build on them. See
  [Batocera settings and startup](batocera-settings-startup.md).
* Keys earlier MiSTerStation versions saved and no longer read
  (`REMOVED_KEYS`: `MiSTerSystemMenus`) still load from an old file like
  any unknown key, and `saveFile` leaves them out so they do not linger.
* `core::platform` also writes Batocera's ready flag
  (`/tmp/emulationstation.ready`, `set_ready_flag`, `is_ready_flag_set`).
* File format: multi-root XML, bools, ints, floats, strings, then maps,
  each in key order; the "don't save" list applies to bools, ints and
  floats only.
* The instance is process-wide behind a `Mutex`, not thread-local: ES has
  one instance that worker threads also read, and values set from the
  command line are never saved, so per-thread copies would diverge.
* `settings::reset()` (not in ES, hidden from the docs) drops the
  instance so the next use creates it again from the file, as a new
  process would; the reference tests use it to compare the loading of
  `es_settings.cfg` with ES's.
* `saveFile` writes the bytes of `xml_writer::Document::save_file` with
  `xml_writer::Writer` (`Settings::to_xml`, see "Performance" below),
  atomically like `Document::save_file` (temporary file, `fsync`,
  rename); `InputManager::writeDeviceConfig` writes `es_input.cfg` the
  same atomic way.
* `saveFile` writes only when the file's content changes (Batocera's
  `mWasChanged`): nothing is written, logged or fired (`config-changed`,
  `settings-changed`) when no value changed since the file was read or
  written, or when the values give the content last read or written (a
  value changed and set back; a menu's save functions storing the
  values it showed). ES writes and fires at every call. `Settings` keeps
  where it stands (`FileState`): read and unchanged, or the hash of the
  last content, taken before the first change after the file was read
  (one serialization, at the first change). Found on the cabinet: UPDATE
  GAMELISTS rewrote `es_settings.cfg` unchanged (the reload deletes the
  menus, whose destructor saves, see the [menus notes](batocera-menus.md);
  `ParseGamelistOnly` turned off and back). A missing or unparseable
  file is written by the first save, as ES's first `saveFile` creates it.
  The reference test records an unchanged file left as it is as a
  documented deviation, then compares the file both write after a change.
  `batocera.conf`
  (`system_conf::save`) is likewise not rewritten when its text would
  not change (Batocera rewrites it identical when a key was set to `""`
  without a line).

### Performance: the lookup cache

ES reads several settings on every frame: `DebugImage` in every
`ImageComponent::render`, `DebugText` in every `TextComponent::render`,
`DebugGrid` in `ComponentGrid::render`, `DrawFramerate` and
`ScreenSaverTime` in `Window::render`, `ScreenSaverBehavior` in
`SystemScreenSaver::renderScreenSaver`[^es-settings]. Each was a mutex, a
B-tree walk of string keys (about ten `memcmp`), then for Batocera's keys
left at their default a binary search of `ADDED_DEFAULTS`: about 540
instructions per call, 12 % of an idle iteration of the system view
(19 calls per frame).

* `get_bool`, `get_int`, `get_float` answer from a per-thread cache:
  32 entries of 64 bytes (the key inline, up to 38 bytes, its length and
  its first and last eight bytes as two words, and the value's bits),
  probed four at a time from a hash of the words. A key of up to 16
  bytes (every per-frame key) compares as two words and a length, with
  fixed-offset loads: no allocation, no lock, no `memcpy` or `memcmp` on
  a hit: 85 instructions per call on average in the idle system view
  (x86-64 callgrind), against 540.
* An entry is current while `GENERATION` (an atomic counter) still holds
  the value it was read at. Every change bumps it under the instance lock:
  the setters, `set_*_unless_default`, `loadFile`, `reset`, and the test
  lock's restore. A miss reads the value and the generation together
  under the lock, so a cached value is always the instance's: the
  semantics stay ES's, including the unset-key path, which still logs
  and inserts on the first read (the next reads hit the inserted value,
  as in ES). A reader on another thread that synchronized with a setter
  sees the bump (coherence of the atomic). When the counter wraps (2^32
  changes) it skips 0, which marks empty entries.
* `get_string_with(name, f)` lends the string value to `f` instead of
  copying it (same semantics as `get_string`), from a second per-thread
  cache of 8 entries whose `String` buffers are reused; the value is
  taken out of its entry while `f` runs, so `f` may read settings too.
  `get_string` copies from it (one allocation, as ES).
  `SystemScreenSaver::renderScreenSaver` uses it for
  `ScreenSaverBehavior` and `ScreenSaverGameInfo`: no allocation per
  frame.
* Memory: 2 KB plus 0.5-0.6 KB of thread-local storage per thread
  (the values' buffers come on top, bounded by 8 values per thread that
  reads strings). Keys longer than 38 bytes (none of ES's or Batocera's
  fixed keys) bypass the cache.
* `get_bool_or`, `with_string` and the other non-inserting getters of
  the keys built at run time are not cached: none is read per frame.

Measured (`scripts/profile-screens.sh`, callgrind, x86-64; instructions
spent in the settings getters per main loop iteration, then the DE10-Nano
estimate at 600 M instructions per second):

| Scenario / phase | Before | After | DE10-Nano per frame |
|---|---|---|---|
| `idle` / `idle` (system view) | 10,971 | 1,670 | 16 µs saved |
| `menu` / `menu-idle` | 19,203 | 3,008 | 27 µs saved |
| `gamelist-detailed` / `list-idle` | 21,500 | 3,142 | 31 µs saved |
| `metadata-editor` / `editor-idle` | 32,583 | 5,106 | 46 µs saved |

A whole idle iteration of the system view went from 86,000 to 76,400
instructions (-11 %), and every iteration allocates once less
(`ScreenSaverBehavior` is no longer copied).

## Scripting

`fire_event` keeps ES's events, folders, order, arguments and quoting
fix[^es-scripting], with Batocera's event scripts on top (features X1-X4,
see [Batocera event scripts](batocera-scripting.md)):

* Batocera's run-time folder `/var/run/emulationstation/scripts` after
  ES's two, each folder used once; then Batocera's single scripts (`.sh`,
  `.py`... directly in a script folder) with the event name first.
* Scripts run in the background (Batocera), their output appended to
  `es_script_stdout.log` / `es_script_stderr.log` in the log folder
  (emptied once per event). Only `sleep`, `game-start`, `game-end`,
  `quit`, `reboot` and `shutdown` (`scripting::waits_for`) wait as in
  ES, stop at the first failure and return its status; the other events
  return 0. The background scripts that ended are reaped at the next
  event and whenever the main loop is about to wait for events
  (`scripting::reap_children`, one atomic load when none runs), so they
  do not stay zombies while nothing is scripted.
* The folders are listed once and again after inotify reported a change
  (one non-blocking `read` per event): ES's two `stat`s per event are
  gone, and an event without scripts allocates and runs nothing.
* Consecutive identical `-selected` events run once.
* Batocera's `game-selected` / `system-selected` are fired through
  `fire_game_selected` / `fire_system_selected`.

## Zip archives

`core::utils::zip` is the one zip reader of the program (not part of
ES). It replaced three private readers with the same parsing: the ROM
hasher's (also used by the image viewer's CBZ archives), the content
installer's and the MiSTer updater's.

| Caller | Opens with | Uses |
|---|---|---|
| `app::hasher` (`get_md5`, `get_crc32`, the RetroAchievements hash) | `Options::MINIZ` | the single ROM's MD5 through `open_entry`, its header CRC, an unchecked owned reader (`Entry::raw_reader`) |
| `guis::gui_image_viewer::cbz` | `Options::MINIZ` | `read_to_vec` with the 64 MiB page limit |
| `app::content_installer` | `Options::INSTALLER` | `total_size` (free space), `extract_all` |
| `mister::system::update` (`store`, `importer`, `linux` tests) | `Options::PYTHON` | `read_to_vec` (zipped JSON), `extract_to` (cancel, sync), `sanitize_member_path` (also for 7z) |

What it reads: the end record (searched backwards through a comment of
up to 65535 bytes), ZIP64 end records and extra fields, the central
directory (at most 32 MiB), stored (0) and deflated (8) members[^appnote].
Each caller keeps its original behavior where they differed:

* **Names**: UTF-8 (invalid sequences replaced) for the Batocera callers,
  the bytes miniz returns; CP437 unless the UTF-8 flag is set for the
  updater, as Python's `zipfile` decodes them[^python-zipfile] (Downloader's
  file lists are matched against those names).
* **Encrypted members**: listed by the hasher (miniz lists them, and
  `getCRC32` returns their header CRC), reading one fails; an archive
  holding one is refused by the installer and the updater.

Where the three differed in strictness, the strictest is kept for all:

* A member never yields more than its recorded size; at its end the data
  must stop (a longer member is an error, as in the hasher's reader) and
  the CRC-32 must match, also for an empty member (the other two readers
  skipped the check when the size was 0). A truncated member is an error.
* Path sanitizing for extraction (`sanitize_member_path`): `/` and `\`
  both separate components (the installer's rule; the updater split on
  `/` only), `.`, `..` and empty components are dropped, so nothing lands
  outside the destination. `extract_all` skips symbolic links.
* `extract_to` writes a member to a new file next to its destination
  (`<path>.<pid>.<n>.part`, `O_CREAT | O_EXCL`, so never through a link)
  and renames it over the destination once it is complete and its CRC-32
  checked: a regular file there is replaced atomically, a symbolic link
  there is replaced, never followed. A member that fails or is cancelled
  leaves no partial file and the destination untouched (the updater
  truncated the destination through any link and removed the partial
  file on cancel only; the installer, through miniz, did neither).
  With `sync`, the content is flushed before the rename.
* The central directory is bounded (32 MiB; the updater had no bound),
  and a file shorter than 4 bytes is refused instead of panicking (the
  updater's end record search indexed past it).
* ZIP64 archives and members are read by every caller (only the hasher
  read them; the others refused them).
* `total_size` saturates at `u64::MAX` instead of wrapping (release
  builds have no overflow checks): two ZIP64 members whose sizes add past
  2^64 made the installer's free space check pass, and an archive filled
  the disk before its extraction failed.

Memory stays bounded: only the central directory is held (about 80 bytes
plus the name per member); a member streams through the caller's buffer
(64 KiB in the installer and the updater, the hasher's 64 KiB hashing
buffer) and the inflater's 32 KiB window; the only whole-member reads are
the ones the callers ask for (a CBZ page, up to 64 MiB; a zipped JSON).
The end record is looked for in the last 22 bytes first: nearly every zip
has no comment, and those bytes are then the record the backward search
finds; only otherwise is the tail read (up to 64 KiB, once per open, as
before). Before, every open read `min(size, 64 KiB)` into a new buffer:
most cartridge zips are smaller, so the whole file was read to plan a
MiSTer launch or a save-state question (2,000 opens and up to 128 MB
read for a populate with the save-state icon on, estimated; now 22 bytes
and the directory per open). The
parsing is compiled once (`&mut dyn Read + Seek`), only the member
readers are generic. Nothing runs or is allocated until a caller opens
an archive.

Binary size of the DE10-Nano build (`armv7-unknown-linux-musleabihf`,
release, `mister-linux-update,music`, stripped): 11,462,808 bytes
with the three readers, 11,452,328 bytes with the shared one (-10,480
bytes). No crate was added: `flate2` and `crc32fast` were already linked.

Tests: `src/core/utils/zip/tests.rs` (stored and deflated members, CRC,
size and truncation errors, empty members, the size limit of
`read_to_vec`, ZIP64 end records and extra fields, encrypted members per
option, UTF-8 and CP437 names, extraction below the destination with
progress, symbolic links skipped, partial files removed, cancel, path
sanitizing, a long comment, the bytes an open reads without and with a
comment); the archives of the callers' tests come from
its `test_zip` builder.

## System calls (`core::sys`)

Not an ES file: the program's Linux system calls, behind safe functions
(see the "Unsafe policy" section of [the architecture](../ARCHITECTURE.md)).
Most go through `rustix` (pure Rust, direct system calls with its
`linux_raw` backend on every target built here, no allocation or thread
of its own); `core::sys` holds what `rustix` cannot express safely, and
the kernel structures of the `ioctl` requests:

| Module | What | Unsafe inside |
|---|---|---|
| `sys` | `poll` over raw `pollfd` arrays (the backends' wait loops), `poll_in`, `netlink_socket`, `strerror` (std's `strerror_r` text), `online_cpus`, `shell` (C's `system()`, kept: it blocks `SIGCHLD` and ignores `SIGINT`/`SIGQUIT` while it waits, which `std::process::Command` does not) | `poll`, `system` |
| `sys::eventfd` | `EventFd`: the wake-ups (power saver, `wait_fds`, workers), async-signal-safe `signal` | none |
| `sys::inotify` | one watch and event reader for every watcher (scripts, `Volume.dat`, the evdev device folder, `corename`) | none |
| `sys::ioctl` | the private helpers: the size and direction a request encodes are asserted against a `Pod` argument, which one memory helper (`mem`) passes as its bytes; `value` (requests taking an integer by value, `LOOP_SET_FD` among them), `none`, `fionread` | the raw call, `mem` |
| `sys::input`, `kd`, `fb`, `rtc`, `alsa`, `block` | one function per request with its kernel structure (`Pod`, padding spelled out); ALSA's two structures holding a pointer are built from a slice inside `sys` | none |
| `sys::mmap` | `Mmap`, `DeviceMap` (framebuffer, `/dev/mem`), `FileBytes` (read when small, mapped when large) | `mmap`, `munmap`, the slices |
| `sys::signal` | the one signal handler: sets a flag, signals an `EventFd` (both set by a signal's first `catch`, read lock-free from a `OnceLock`; another `catch` of it with other ones fails), forwards to a thread (`tgkill`), installed without `SA_RESTART`; `IgnoredInterrupts`, `SIGINT` and `SIGQUIT` ignored while a game runs (`platform::run_game_command`, as `system()` does) | `sigaction` (one helper), the zeroed action, `tgkill` |
| `sys::ifaddrs`, `sys::rtnetlink` | `getifaddrs` as a `Vec` of names, flags, IP addresses and prefixes, from the rtnetlink dumps the C libraries make (`RTM_GETLINK`, then `RTM_GETADDR`), parsed with bounds checks (`rtnetlink`, shared with MiSTer's network events); musl's entries: link names and flags, IPv4 labels, `IFA_LOCAL` before `IFA_ADDRESS`; the `AF_PACKET` entries, which no caller reads, left out. Compared with glibc's and musl's `getifaddrs` (13 entries, IPv4 and IPv6, same order) | none |
| `sys::process`, `sys::time` | `kill`, `open_max`, the daemons' child set-up (`pre_exec`: `setsid` and `umask` through `rustix`), `adjtimex` | `pre_exec`, `close_range`, `fcntl`, `adjtimex` |

Differences from the libc calls they replace:

* `online_cpus` counts the processors of the affinity mask
  (`sched_getaffinity`), what musl's `sysconf(_SC_NPROCESSORS_ONLN)`
  returns on the DE10-Nano; glibc counts the online processors, the same
  number unless the program is restricted to fewer (then the thread pools
  size to what it may use). `std::thread::available_parallelism` was not
  used: it reads cgroup files.
* `gethostname` is `uname`'s node name, which glibc and musl return.
* `now()` (`time(NULL)`) is `SystemTime::now()`, the same clock in whole
  seconds.
* An interrupted inotify read is retried, where the evdev reader stopped
  draining (it saw the rest at its next wake-up).

Costs: the wrappers are the system calls the code made before, without
allocation; `poll` keeps the callers' reused `pollfd` vectors.

## Deliberate differences

* **Defaults of ES's own keys follow Batocera** (the owner's decision):
  `EnableSounds` false, `CollectionSystemsAuto` `all,favorites`,
  `SortAllSystems` true on a Batocera installation only (ES's false
  elsewhere, for ES's system order: decision of 2026-11-11),
  `ThreadedLoading` true, `PowerSaverMode` `default` (decision of
  2026-11-11, with Batocera's 40 ms wake-up in standby, see the
  `PowerSaver::getTimeout` row below), `Scraper`
  `ScreenScraper`, `ScraperResizeWidth` 640, `UIMode_passkey` `aaaba`,
  and `MaxVRAM` from the system RAM (128 MB up to 1 GB, 256 up to 2 GB,
  384 up to 4 GB, 512 above). The reference test compares the rest of
  the settings logic with ES's defaults (`settings::use_es_defaults`)
  and records these as documented deviations.

| Area | ES | MiSTerStation | Why |
|---|---|---|---|
| `ThreadPool` | idle workers poll every 1 ms, `wait()` spins on `yield` | condition variables; `wait_with` returns as soon as the work is done | same results, no busy CPU on a 2-core board |
| `Settings` getters | `std::map` lookup on every call | per-thread cache validated by a generation counter; `get_string_with` lends the value without a copy | same values; per-frame reads cost 85 instructions instead of 540 (see "Performance: the lookup cache") |
| `string_util::replace` | rescans from offset 0 after each replacement | resumes `len(replace) - 1` bytes before the last replacement | identical result, O(n) instead of O(n²) |
| `get_escaped_path` | one pass per special character | single pass | provably identical: generic paths contain no `\` |
| `get_generic_path` | repeated `find`/`erase` | single pass; a generic path is borrowed (`generic_path`), see [Performance](#performance) | identical result |
| strings that are not UTF-8 | raw bytes | lossy UTF-8 (`unicode2_chars` of surrogates / U+FFFF, `scramble`, non-UTF-8 file names, XML names and values: raw Latin-1 without declaration, `&#xD800;`) | Rust strings are UTF-8; byte-exact `*_bytes` variants exist |
| `Log` | every `LOG` line | only this crate's records; `trace!` ignored | dependencies log through the same facade |
| panics | (C++: a crash leaves nothing in the log) | `log::install_panic_hook` (from `main`, after `Log::open`) writes the message, place and thread (and a backtrace with `RUST_BACKTRACE`) as an error line and flushes the file, then the default hook prints it to stderr | release builds abort on a panic (`panic = "abort"`) and stderr goes nowhere on MiSTer and Batocera; the `catch_unwind` safety nets only matter in debug and test builds |
| `HttpReq` | curl multi handle advanced by `status()` | one thread per request, `status()` polls it | same non-blocking API |
| `HttpReq` errors | `curl_easy_strerror` | the same texts (curl 7.88) mapped from `ureq` errors | |
| `HttpReq` TLS | system OpenSSL + CA store | rustls + bundled Mozilla roots | cross-compiles statically for the DE10-Nano |
| `PowerSaver::getTimeout` audio check | calls SDL and `AudioManager` | calls the hook registered with `set_audio_check` | the audio manager is another module |
| `PowerSaver::getTimeout` in the `default` (and `disabled`) mode | the screensaver's timeout: in standby the loop sleeps until the screensaver is due, time-driven changes (a clock, a marquee) freeze until an event | Batocera's 40 ms (`instant` and `enhanced` keep ES's timeouts) | Batocera's behavior; `default` is now the default mode (Batocera's), and its standby wakes 25 times a second where the former default (`disabled`, never in standby) ran the loop at the refresh rate |
| `quitES` | `SDL_PushEvent(SDL_QUIT)` | flag polled with `take_pushed_quit_event` | event sources are pluggable |
| `BLANK_DATE` | computed at static init | computed on first use | same value |
| `timeToString` | the C library's `strftime` | glibc's `strftime` reimplemented | identical to ES on glibc on every target (musl's differs) |

## Performance

`file_system_util` normalizes every path argument with `getGenericPath`
and builds new path strings, like ES; on a large collection that work
(`FileData`, gamelists, the theme) dominated start-up after XML
parsing. Same results, measured with the harness on `large-startup`
(30 systems, 8,050 games):

* `generic_path` returns a `Cow`: a path that is already generic (paths
  built by the program are) is borrowed, not copied; `get_generic_path`
  keeps ES's `String` API. The check is `memchr` for `\` and a
  branch-free scan for `//` the compiler vectorizes.
* Strings built from valid strings (the slow path of `generic_path`,
  `get_escaped_path`, `remove_common_path`, folder entries) are not
  decoded again with `from_utf8_lossy`: every edit is on an ASCII byte,
  so the pieces between them are copied as `str`. Only bytes read from
  the system (`readdir` names, `getcwd`, `readlink`, `$HOME`) are
  validated, once.
* Folder entries are joined in one allocation (`entry_path`), `getParent`
  in `getCanonicalPath` truncates in place, `resolveRelativePath`
  concatenates in one allocation.
* `exists_as(path, same_file)`: `exists` of `path` answered by `exists` of
  another spelling of the same file, so the theme loader `stat`s a file
  once for all its `<system>/../` spellings (see
  [ThemeData](core-theme.md)); `path` is cached like `exists`
  does, and an earlier answer for `path` wins.
* `getCanonicalPath` of an absolute path skips ES's `exists(path)` and
  `getCWDPath()` (as Batocera does): an absolute path is its own absolute
  path, so they cannot change the result; they cost a `getcwd` per call
  and a `stat` per new path. The only difference is internal: such a path
  is no longer put in `exists`'s cache as a side effect (a later `exists`
  of the same string `stat`s it then). `get_canonical_path_with` takes
  the symbolic link checks (`lstat`, then `readlink` for a link) from the
  caller: a theme loading pass asks each folder once (see
  [the Batocera theme notes](batocera-theme.md)). A test
  compares both with ES's function, kept as written, on links (absolute,
  relative, chained, dangling, cycles), `.`, `..`, `//`, `\`, relative
  and built-in paths.
* `exists`'s cache (ES's `pathExistsIndex`, a map of whole path strings)
  is stored by folder (`ExistsIndex`): a path is split at its last `/`,
  the folder part is kept once with a table of the file names it holds.
  The split is exact (`folder + name` is the path as given), so the keys,
  answers and updates are ES's; a test compares it with a map of whole
  paths on edge cases (empty, `/`, `//`, no `/`, trailing `/`, `./`,
  `..`). The games of a gamelist share their folder: with 8,050 games
  (one `stat` per game, ES's) the cache held a full copy of each path
  (1.37 MB of strings and 0.96 MB of table at the start-up peak,
  heaptrack); it now holds the file names (0.16 MB) and a table per
  folder (0.30 MB): 2.33 -> 0.46 MB, and the live heap at the first frame
  of `large-startup` went from 34.58 to 33.13 MB (336 allocations more,
  out of 225 k: the folders' tables). With real paths
  (`/media/fat/games/SNES/...`, shorter than the harness's) the saving is
  smaller: about the folder's length, plus 8 bytes of table slot, per
  game. Lookups hash the folder and the name instead of the path: the
  same bytes hashed, one more table probe (`exists` is called once per
  game at load).

| Function (`large-startup`, callgrind, inclusive, to the first frame) | Instructions before | After |
|---|---|---|
| `get_generic_path` / `generic_path` | 339 M | 65 M |
| `get_file_name` (64,000 calls) | 196 M | 51 M |
| `String::from_utf8_lossy` | 159 M | below 1 M |
| `exists` | 51 M | 31 M |
| whole start-up (with the theme changes) | 3.06 G | 2.80 G |

About 0.44 s less on the DE10-Nano (600 M instructions per second) with
8,050 games; no extra memory. `FileData::new` (`app/file_data.rs`) still
calls `get_file_name` / `get_stem` / `get_extension` per game, each
returning an owned `String`.

The equivalence of the fast and general paths is tested
(`generic_path_borrows_generic_paths_and_agrees_with_es` compares with
ES's byte loop on every combination of ten path pieces).

## ES bugs fixed

Marked `// ES bug fixed:` in the code; the reference tests classify each
difference they meet as a documented deviation ("core-utils ES bugs
fixed: ...")[^es-reference].

| ES | Symptom in ES | Fix |
|---|---|---|
| `getAbsolutePath` (`FileSystemUtil.cpp:405-411`[^es-fs-util]), `getCWDPath` (`:205-212`) | when `getcwd` fails (cwd deleted, or 512 bytes or longer) the `""` base is resolved against `""` again forever: stack overflow, e.g. at startup through `setExePath` (Batocera study, A2[^batocera]) | without a cwd the base is resolved against `/`; the `getcwd` buffer is `PATH_MAX` bytes |
| `replace` (`StringUtil.cpp:190-200`[^es-string-util]) | rescans from the start after each replacement: hangs when `with` contains `replace` (a ROM path containing `%ROM%` hangs the launch) or `replace` is empty; `replace("aab", "ab", "b")` is `"b"` | occurrences replaced once, left to right; an empty `replace` changes nothing |
| `endsWith` (`StringUtil.cpp:212-216`[^es-string-util]) | compares the *first* occurrence with `size - end.size` (unsigned): `"custom-a.cfg.cfg"` does not end with `".cfg"` (that custom collection is ignored), `endsWith("x", "")` is false, a suffix one byte longer than the string "matches" | plain suffix test |
| `toUpper` / `toLower` (`StringUtil.cpp`[^es-string-util]) | byte-wise `toupper` / `tolower` in the C locale (ES never calls `setlocale`), i.e. ASCII only: upper-cased text keeps its lower-case accented letters ("VIDéO", "DéVELOPPEUR" in a French menu title, an option list or a theme's `forceUppercase`) | Batocera's `toUpper` / `toLower` and its case table (640 letters: Latin, Greek, Cyrillic, Armenian, Georgian, circled and full-width), with Batocera's own encoding bugs fixed (see the [sort and filter notes](batocera-sort-filter.md)); letters outside the table, such as `ß`, are unchanged; ASCII text costs one copy as before. Every upper- or lower-casing of text goes through them (the `proper` theme function and `system.sortedBy` are Batocera's `proper`: the first character upper-cased, the rest lower-cased) |
| `unicode2Chars` (`StringUtil.cpp:68`[^es-string-util]) | `< 0xFFFF`: U+FFFF gets the overlong four byte form | `<= 0xFFFF` |
| `delimitedStringToVector` with an empty delimiter (`StringUtil.cpp:251-270`[^es-string-util]) | ends with `substr(length() + 1)`: throws (crash) | the last piece is `""` |
| `getCanonicalPath` (`FileSystemUtil.cpp:334-397`[^es-fs-util]) | a symlink cycle (in a ROM folder, say) loops forever | `""` after 40 symlinks (the kernel's `MAXSYMLINKS`), like an unreadable link |
| `resolveSymlink` (`FileSystemUtil.cpp:562-595`[^es-fs-util]) | returns the `st_size` buffer whatever `readlink` did: a non-symlink gives `st_size` NULs, a `/proc` link (size 0) gives `""` | `readlink`'s result, `""` on failure |
| `removeCommonPath` (`FileSystemUtil.cpp:542`[^es-fs-util]) | plain string prefix test, then drops one more byte: `/home/pi2/x` with `/home/pi` gives `/x` (saved as `.//x` or `~//x`, which resolves to another file), `/a` with `/` gives `""`; `removeCommonPath(p, p)` throws (crash) | the prefix must end at a `/` (or be `/`); `p, p` gives `""` |
| `Settings::loadFile` (`Settings.cpp:249-262`[^es-settings]) | an `es_settings.cfg` that does not parse leaves the defaults loaded, and the next save (any setting changed) writes only the defaults and the changed values over it: the user's settings are lost without a word | the file is copied to `es_settings.cfg.bak` when the parse fails (logged); a failed save is logged too (ES is silent) |
| `getEscapedPath` (`FileSystemUtil.cpp:295-330`[^es-fs-util]) | the list of characters to escape misses `` ` `` and `\|`, and a newline or a tab cannot be escaped with a backslash: a ROM file named ``Game `reboot`.zip`` (or with a tab or newline in its name) runs commands through `%ROM%`, as root on Batocera | `` ` `` and `\|` escaped too; a control character is put in single quotes (`'<tab>'`), which every POSIX shell (dash, bash, busybox's `ash`) reads as itself. The launch command's `%ROM%` is ES's own text, with ES's backslash added only before the characters ES's list misses, where they would run (SEC-7, the [launch notes](batocera-launch.md)); this function's text is the `game-start` event's argument. Tested through every shell found (`sh`, which is dash on Debian, `dash`, `bash`, `busybox sh`): every ASCII byte and names with a newline or a tab come back as the path, no name running a command; the arguments of every path without a control character are unchanged |
| `isExecutable` (`FileSystemUtil.cpp:781-797`[^es-fs-util]) | `(st_mode & S_IFREG) == S_IFREG` also accepts sockets | the whole type is compared (`S_ISREG`), as its comment intends |
| `stringToTime` (`TimeUtil.cpp`[^es-time-util]) | literal format characters can push the cursor more than one byte past the string's NUL: undefined behavior | reads `'\0'` there |
| `localtime` results (`TimeUtil.cpp`[^es-time-util]) | dereferenced without a check (null for an unrepresentable time) | a zeroed struct |
| `ThreadPool()` (`ThreadPool.cpp:11`[^es-thread-pool]) | `hardware_concurrency() - 1` workers: none on one core, and `wait()` never returns once work is queued (ES's only caller needs more than 2 cores) | at least one worker |
| `Scripting::fireEvent` (`Scripting.cpp:39-47`[^es-scripting]) | arguments wrapped in double quotes without escaping, script path bare: the shell expands `$`, `` ` `` and `\` in game names and paths (`Ca$h` arrives as `Ca`, a name can run commands); a space or `"` in the path breaks the command | path and arguments double-quoted with `\`, `"`, `$` and `` ` `` escaped: scripts receive them verbatim |
| `Scripting::fireEvent` (`Scripting.cpp:19-27`[^es-scripting]) | with the binary in `~/.emulationstation`, the exe and home script folders are the same folder: its scripts run twice | each folder used once |
| `HttpReq` (`HttpReq.cpp:43-95`[^es-http-req]) | no read timeout: a transfer the server stops answering stays `REQ_IN_PROGRESS` forever; in the port, a dropped `HttpReq` leaked its thread, socket and buffer for good (Batocera study, A7[^batocera]) | 60 s per-read timeout (`READ_TIMEOUT`, ureq `timeout_per_read`, like curl's `LOW_SPEED_TIME`), curl's "Timeout was reached"; the 300 s connect timeout is kept |
| `HttpReq::write_content` (`HttpReq.cpp:199-205`[^es-http-req]) | the body is appended to memory without limit: an endless answer, or a `Content-Length` of a few GB (from a scraper server or a man in the middle), runs the board out of memory, and on 32-bit the port's capacity reservation aborted | a request without options is bounded by `DEFAULT_MAX_CONTENT_SIZE` (32 MiB), like Batocera's requests with options: a longer body, or a longer declared length, fails with "Response too large" |

## Preserved quirks

* `delimitedStringToVector` skips only one byte of a multi-byte delimiter
  (ES only splits on `,` and ` `)[^es-string-util];
  `vectorToDelimitedString` always sorts and drops the delimiter after
  leading empty items (ES joins collection names, never empty).
* `trim` strips only space and tab.
* `exists` caches every answer forever (keyed by the path as given); only
  `removeFile` / `createDirectory` update it[^es-fs-util].
* `getExtension` of a name without dot is `"."`; `getFileName("/")` is
  `"."`; `getParent("/a")` is `""`.
* `getGenericPath` turns `\` into `/` even on Unix.
* `getCanonicalPath` roots missing relative paths at `/` (a missing path
  stays missing either way).
* `stringToTime`: literal format characters skip a character without
  checking it and are not counted; the first byte read past the end is
  the string's terminating `'\0'`, like in ES (`"2020-0"` with `%Y-%m-%d`
  is 2016-01-01 after `mktime`). Reading further is an ES bug fixed (see
  above). Years below 1900 are years since 1900[^es-time-util].
* `DateTime::setTime` clamps negative times to 0 (so `not-a-date-time` is
  0).
* `ThreadPool` workers exit once `wait()` was called and the queue is
  empty[^es-thread-pool].
* `Settings::getX` of an unknown key logs, then inserts the default, which
  is later saved; `setDefaults` clears only the bool and int maps (it only
  runs on an empty instance); strings ignore the "don't save" list (which
  holds no string setting)[^es-settings].
* `Log` echoes errors (and everything at debug level) to stderr, and writes
  to stderr with an error banner before `Log::open`[^es-log].
* `Scripting::fireEvent` stops at the first empty argument; the first
  failing script ends the event (for the events still waited for, see
  [Scripting](#scripting))[^es-scripting].
* `PowerSaver::runningScreenSaver` disables the power saver while the
  screensaver runs if the wake-up time is below the mode[^es-power-saver].
* `HttpReq`: any HTTP status is `REQ_SUCCESS` (no `CURLOPT_FAILONERROR`;
  the scrapers rely on it, see the scraper notes);
  `REQ_BAD_STATUS_CODE` and `REQ_INVALID_RESPONSE` are never produced; at
  most 2 redirects; no `User-Agent`[^es-http-req].

## Performance

Wave 6 (hot spots #5 and #13 of the
[performance baseline](../research/performance-baseline.md)): XML parsing
was 10-20 % of start-up, and the MAME names 62 % of the start-up
allocations of the fixture home.

* **Parser string table** (`pugixml`): the strings were copied out of the
  parse buffer one by one, each validated as UTF-8, into a new table. The
  parsed buffer is now validated once, as a whole, and kept as the table
  (a range of a `str` between two character boundaries is valid UTF-8,
  so a string whose ends are boundaries needs no check of its own). The
  in-place compaction of escapes leaves stale bytes behind a string
  (pugixml leaves them, nothing reads them); they are cleared, so that an
  escape next to a multi-byte character does not make the buffer invalid
  UTF-8. A buffer that is still not valid UTF-8 (raw Latin-1, a surrogate
  reference) takes the copying path, unchanged. RAM: the document keeps
  the parse buffer (its file's size) instead of a copy of its strings, and
  the peak during a parse no longer holds both. A test parses edge cases,
  invalid input and bundled files both ways with every option set and
  compares the trees and results. The `<` count sizing the node array is
  counted in byte-wide lanes (vectorized), and string lengths are measured
  with `memchr`.
* **Writer** (`xml_writer::Writer`): writes while the document is produced
  (see above), instead of building a `Document` (one `String` per name,
  value and text) then saving it. `gamelist.xml` saves use it (see
  [app data](app-data.md)), and so do `es_settings.cfg` saves
  (see "Settings writer" below).
* **MAME names** (`mame_names`): ES keeps one `std::string` per name (81 k
  strings with the bundled files: 81 k allocations, 1.8 MB of heap). Each
  list is now one string with end offsets (`NameList`): 8 allocations,
  the same binary searches over the same file order. The three files are
  flat lists; a file of that shape (valid UTF-8 without BOM, comments and
  elements without attributes, text with the five named references, no
  carriage return or NUL) is read in one pass straight into the lists
  (`read_flat_list`), without a document; any other file is parsed by the
  pugixml port from the bytes already read, as before. Tests compare the
  two on the bundled files and edge cases, and check that files outside
  the shape go to pugixml. The merged lookup's sorted index (built on the
  first name ES's files do not have) uses the stable sort, which merges
  the files' sorted runs: 126 k string comparisons instead of 722 k.

Measured (callgrind `Ir`, allocation counters of `perf-stats`), before ->
after, with the data model changes of [app data](app-data.md):

| Scenario | Metric | Before | After |
|---|---|---|---|
| `startup` (fixture home) | `Ir` to the first frame | 266 M | 145 M |
| `startup` | `MameNames()` | 189 M | 73 M |
| `startup` | allocations before the first frame | 88,325 | 7,346 |
| `startup` | heap peak | 21.0 MB | 18.1 MB |
| `large-startup` (8,050 games) | XML parsing, MAME files included | 453 M | 272 M |
| `large-startup` | allocations before the first frame | 1,074,665 | 469,186 |

On the DE10-Nano (600 M instructions per second, estimated): 0.2 s less
CPU to the first frame of the fixture home, 0.65 s with 8,050 games. Cost:
no cache, nothing resident added; a parsed document holds its file's
bytes instead of a copy of its strings while it lives (every document is
dropped after loading, the theme file cache at the end of a theme load).

### Start-up CPU (wave 6, phase B)

* **Word-at-a-time scans** (`pugixml`): `scan_until` for the stop types
  of the `strconv_*` functions (text, attribute values in every
  conversion, CDATA, comments: four to eight ASCII characters each) looks
  at a machine word at a time (4 bytes on the DE10-Nano, 8 on 64-bit)
  with the "has a zero byte" bit trick, instead of one table lookup per
  byte; `c_strlen` (the string table's lengths) uses the same scan
  instead of `memchr`, whose set-up cost more than the few words of most
  strings. Plain integer code: no SIMD intrinsics (ARMv7 NEON intrinsics
  are not stable Rust, and LLVM does not vectorize these early-exit loops
  usefully for the Cortex-A9), no `unsafe`. The other scans (white space,
  names) stay byte by byte with the table: their runs are a few bytes.
  Tests check that each stop set is the table's type, compare the word
  and table scans on random buffers at every offset (and a stop at every
  position of a word next to bytes that borrow), and parse edge cases,
  bundled files and 2,000 random documents both ways with every option
  set (same trees, statuses and offsets).
* **Settings writer** (`Settings::to_xml`): `saveFile` writes with
  `xml_writer::Writer` instead of building a `Document` (a node, a name
  and two attributes with their strings per setting, about 7 allocations
  each, plus a `String` per formatted value); numbers are formatted into
  one reused buffer. A test compares the bytes with the document's for the
  defaults and for extreme values, escapes, NUL bytes, empty names and
  empty maps.
* **MAME names on first use**: ES's `MameNames::init` at start-up is gone;
  the lookups create the instance (see the
  [main program notes](app-main.md), "Deliberate differences").

Measured (callgrind `Ir` on the development PC, `perf-stats` counters;
labels `wp4-before` / `wp4-after`, and `wp4-menu-before` /
`wp4-menu-after` for the settings), before -> after:

| Scenario | Metric | Before | After |
|---|---|---|---|
| `startup` (fixture home, no arcade system) | `Ir` to the first frame | 148 M | 85 M |
| `startup` | bytes read to the first frame | 4.68 MB | 0.43 MB |
| `startup` | heap peak / RSS peak | 18.1 / 30.5 MB | 16.0 / 27.4 MB |
| `large-startup` (8,050 games, an arcade system) | `Ir` to the first frame | 828 M | 785 M |
| `large-startup` | XML parsing (`load_buffer_impl`, MAME and Batocera files included) | 199 M | 161 M |
| `large-startup` | `parse_tree` | 138 M | 115 M |
| `menu` | one `es_settings.cfg` save (74 entries, without the event scripts) | 183 k | 116 k |
| `menu` | allocations per save (counted from the code) | about 500 | about 5 |

On the DE10-Nano (600 M instructions per second, estimated): 0.1 s less
CPU to the first frame without arcade or Neo Geo systems; about 0.07 s
with 8,050 games (on ARMv7 the table loop costs about 7 instructions per
byte and the word scan about 4 for text, so the gain there is at least
the PC's). Cost: none in RAM (no table, no cache); the settings save
keeps one output buffer of about 64 bytes per entry while it runs.

## Verification

* Characterization tests in every module (`cargo test`): UTF-8 cursors,
  `removeParenthesis`, `delimitedStringToVector` with sort, all the string
  quirks above; path normalization edge cases, canonical paths through
  absolute and relative symlinks, sorted recursive listings, the `exists`
  cache, home / exe / cwd paths; ISO round trips, parsing quirks,
  `daysInMonth` / `daysInYear`; thread pool completion with a panicking
  item; settings defaults count (46 bools, 16 ints, 24 + 3 strings, 3 maps),
  save format, load / save round trip, backward compatibility; XML output
  byte-exact for settings-like, gamelist-like and mixed documents, and a
  `gamelist.xml` round trip; log rotation and line format; script order and
  arguments; power saver timeouts; HTTP against a local server (success,
  404 page, redirect limit, refused connection, bad URL, headers sent).
* `cargo build`, `cargo build --no-default-features`, `cargo test`,
  `cargo clippy --all-targets` (all feature sets) pass for these modules.
* `CARGO_ZIGBUILD_ZIG_PATH=python-zig cargo zigbuild --release --target
  armv7-unknown-linux-musleabihf --no-default-features` builds, including
  `ring` (rustls' crypto provider). The ARM target is built with
  `--cfg=libc_unstable_musl_v1_2` (see `.cargo/config.toml`) so `time_t`
  is 64-bit like ES on 64-bit or time64 systems; without it, dates before
  1901 or after 2038 overflowed (caught by `scripts/test-arm.sh`).
* `scripts/test-arm.sh` runs the whole test suite as ARM binaries under
  qemu-arm: all tests pass.
* pugixml: unit tests of the parser (`src/core/utils/pugixml/tests.rs`:
  options, references, encodings, statuses and offsets, partial trees,
  `load_file` statuses, the `endch` case), checked against pugixml 1.15;
  the differential round trip compares `load_buffer` + `save`, error
  descriptions and offsets with ES's pugixml on ~1 360 documents (edge
  cases, every truncation of two documents, damaged random documents;
  80 000 with `ES_REFERENCE_ITERATIONS=40000`): no difference[^es-reference].
* `strftime`: `strftime_matches_the_c_library` compares every conversion
  with flags, widths and modifiers on years from -2147481748 to
  2147483647 with glibc's; the reference tests compare `timeToString` on
  years 1 to 10000 and above with ES, natively and on ARM (musl).

[^pugixml]: pugixml.cpp (v1.15, ES's submodule): `xml_parser`, `strconv_*`, `get_buffer_encoding`, `node_output`, `text_output_escaped`, `chartypex_table`
[^glibc-strftime]: GNU C Library manual, Formatting Calendar Time
[^es-reference]: Reference comparison against the real EmulationStation
[^es-settings]: Settings.cpp
[^es-string-util]: StringUtil.cpp
[^es-fs-util]: FileSystemUtil.cpp
[^es-time-util]: TimeUtil.cpp
[^es-thread-pool]: ThreadPool.cpp
[^es-profiling]: ProfilingUtil.cpp
[^es-log]: Log.cpp
[^es-scripting]: Scripting.cpp
[^es-power-saver]: PowerSaver.cpp
[^es-http-req]: HttpReq.cpp
[^batocera]: What MiSTerStation could take from Batocera's EmulationStation fork
[^appnote]: ZIP File Format Specification (APPNOTE.TXT)
[^python-zipfile]: Python zipfile module
