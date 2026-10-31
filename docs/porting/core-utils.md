---
type: Porting Notes
title: Core utilities, settings, log, platform, scripting, power saver, HTTP
description: How ES's es-core utility layer (StringUtil, FileSystemUtil, TimeUtil, ThreadPool, ProfilingUtil, Log, Settings, platform, Scripting, PowerSaver, HttpReq, AsyncHandle) and pugixml's writer map to MiSTerStation's Rust modules.
tags: [porting, es-core, utils, settings, log, xml, http]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-10-31T21:45:00Z }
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
  - { id: pugixml, resource: https://github.com/zeux/pugixml/blob/v1.13/src/pugixml.cpp, title: pugixml.cpp (v1.13) }
---

# Core utilities: porting notes

Part of the line-by-line port described in [the architecture](/ARCHITECTURE.md).
Every function of each ES file is ported in ES's order, with ES's comments;
quirks are kept and marked `// ES quirk:` in the code.

## Module mapping

| ES | Rust | Notes |
|---|---|---|
| `Utils::String` | `core::utils::string_util` | cursors are byte offsets; `format` replaced by `format!` |
| `Utils::FileSystem` | `core::utils::file_system_util` | Unix branches only |
| `Utils::Time` | `core::utils::time_util` | C `mktime` / `localtime_r` / `strftime` |
| `Utils::ThreadPool` | `core::utils::thread_pool::ThreadPool` | |
| `Utils::Profiling` + `Profile*` macros | `core::utils::profiling_util` + `profile_begin!` / `profile_end!` / `profile_scope!` / `profile_dump!` | macros active with the `profiling` cargo feature (ES's `USE_PROFILING`) |
| pugixml writer (`append_child`, `save_file`, `as_int`...) | `core::utils::xml_writer` (new) | see [XML writer](#xml-writer) |
| `Log` | `core::log` | sink of the `log` crate facade |
| `Settings` | `core::settings` | free functions over a process-wide instance |
| `platform.h` | `core::platform` | |
| `Scripting` | `core::scripting` | |
| `PowerSaver` | `core::power_saver` | free functions over atomics |
| `HttpReq` | `core::http_req::HttpReq` | `ureq` on a thread per request |
| `AsyncHandle` | `core::async_handle::{AsyncHandle, AsyncHandleBase}` | trait + embedded base |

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

No pre-existing signature of the stubs was changed. Additions: the `*_bytes`
variants, `log::install` / `log::format_line`, `settings::Settings` (the
struct, used by tests), `platform::{take_pushed_quit_event, get_quit_mode}`,
`power_saver::set_audio_check`, `time_util::DEFAULT_FORMAT` and the
`Duration::get_*` getters.

## XML writer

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

Parsing goes through `roxmltree` with pugixml's `parse_default` filtering:
elements, attributes (source order, `xmlns` included) and text are kept;
comments, PIs, declaration, DOCTYPE and whitespace-only text are dropped,
exactly what ES loses when it rewrites `gamelist.xml`. `parse_with` also
accepts what pugixml accepts and roxmltree rejects: several top-level
elements (`es_settings.cfg`), a DOCTYPE, and `&` not starting a known
reference (kept verbatim, like pugixml). These rewrites are tried only after
a plain parse fails. Value helpers: `as_bool` / `as_int` / `as_uint`
(pugixml's saturating parser with `0x`) / `as_float` / `as_double`
(`strtod`), `format_bool` / `format_int` / `format_float` (`%.9g`) /
`format_double` (`%.17g`).

## Settings

* `setDefaults` is complete. Branches: `_RPI_` not defined (`MaxVRAM` 100,
  `AudioDevice` "Master"), `_OMX_` not defined (`ScreenSaverOmxPlayer`
  false, no `Subtitle*` keys)[^es-settings].
* MiSTerStation settings (marked block at the end of `set_defaults`):
  `Renderer` ("gl" with the `gl` feature, else "software"), `VideoDriver`
  ("sdl" with `sdl`, else "desktop" with `desktop`, else "fbdev"),
  `FbDevice` ("/dev/fb0"). They are strings, so (like every ES string)
  they are always saved.
* File format: multi-root XML, bools, ints, floats, strings, then maps,
  each in key order; the "don't save" list applies to bools, ints and
  floats only.
* The instance is process-wide behind a `Mutex`, not thread-local: ES has
  one instance that worker threads also read, and values set from the
  command line are never saved, so per-thread copies would diverge.

## Deliberate differences

| Area | ES | MiSTerStation | Why |
|---|---|---|---|
| `ThreadPool` | idle workers poll every 1 ms, `wait()` spins on `yield` | condition variables; `wait_with` returns as soon as the work is done | same results, no busy CPU on a 2-core board |
| `string_util::replace` | rescans from offset 0 after each replacement | resumes `len(replace) - 1` bytes before the last replacement | identical result, O(n) instead of O(n²) |
| `get_escaped_path` | one pass per special character | single pass | provably identical: generic paths contain no `\` |
| `get_generic_path` | repeated `find`/`erase` | single pass with a no-op fast path | identical result |
| `remove_common_path(p, p)` | `substr(size + 1)` throws (crash) | returns `""` | a crash cannot be meaningfully reproduced |
| `delimited_string_to_vector` with empty delimiter | throws at the end | last piece is `""` | same |
| strings that are not UTF-8 | raw bytes | lossy UTF-8 (`unicode2_chars` of surrogates / U+FFFF, `scramble`, non-UTF-8 file names) | Rust strings are UTF-8; byte-exact `*_bytes` variants exist |
| `Log` | every `LOG` line | only this crate's records; `trace!` ignored | dependencies log through the same facade |
| `Settings` / XML parse errors | pugixml's `description()` text | roxmltree's error text | different parser |
| XML CDATA in parsed files | kept as CDATA | merged into text (escaped on output) | roxmltree does not expose CDATA; equivalent content |
| `HttpReq` | curl multi handle advanced by `status()` | one thread per request, `status()` polls it | same non-blocking API |
| `HttpReq` errors | `curl_easy_strerror` | the same texts (curl 7.88) mapped from `ureq` errors | |
| `HttpReq` TLS | system OpenSSL + CA store | rustls + bundled Mozilla roots | cross-compiles statically for the DE10-Nano |
| `PowerSaver::getTimeout` audio check | calls SDL and `AudioManager` | calls the hook registered with `set_audio_check` | the audio manager is another module |
| `quitES` | `SDL_PushEvent(SDL_QUIT)` | flag polled with `take_pushed_quit_event` | event sources are pluggable |
| `BLANK_DATE` | computed at static init | computed on first use | same value |

## Preserved quirks

* `endsWith` compares the *first* occurrence: `ends_with("abab", "ab")` is
  false, `ends_with("x", "")` false, and true when the suffix is exactly one
  byte longer than the string[^es-string-util].
* `replace` rescans, so `replace("aab", "ab", "b")` is `"b"`; it loops
  forever when `with` contains `replace` or `replace` is empty.
* `delimitedStringToVector` skips only one byte of a multi-byte delimiter;
  `vectorToDelimitedString` always sorts and drops the delimiter after
  leading empty items.
* `toLower` / `toUpper` are ASCII only (C locale); `trim` strips only space
  and tab.
* `unicode2Chars(0xFFFF)` uses the 4-byte form.
* `exists` caches every answer forever (keyed by the path as given); only
  `removeFile` / `createDirectory` update it[^es-fs-util].
* `getExtension` of a name without dot is `"."`; `getFileName("/")` is
  `"."`; `getParent("/a")` is `""`.
* `getGenericPath` turns `\` into `/` even on Unix.
* `getCanonicalPath` roots missing relative paths at `/` and loops forever
  on symlink cycles; `resolveSymlink` of a non-symlink returns `st_size`
  NUL characters.
* `removeCommonPath` is a plain prefix test (`/roms/snes2/a` against
  `/roms/snes` gives `.//a`).
* `isExecutable` accepts sockets (`S_IFREG` mask test).
* `stringToTime`: literal format characters skip a character without
  checking it and are not counted; reads past the end see `'\0'`
  (`"2020-0"` with `%Y-%m-%d` is 2016-01-01 after `mktime`); years below
  1900 are years since 1900[^es-time-util].
* `DateTime::setTime` clamps negative times to 0 (so `not-a-date-time` is
  0).
* `ThreadPool` has no worker on a single-core machine (`wait()` never
  returns with queued work); workers exit once `wait()` was called and the
  queue is empty[^es-thread-pool].
* `Profiling::_end` returns whole seconds (`double` to `int`)[^es-profiling].
* `Settings::getX` of an unknown key logs, then inserts the default, which
  is later saved; `setDefaults` clears only the bool and int maps; strings
  ignore the "don't save" list[^es-settings].
* `Log` echoes errors (and everything at debug level) to stderr, and writes
  to stderr with an error banner before `Log::open`[^es-log].
* `Scripting::fireEvent` quotes arguments without escaping and stops at the
  first empty one; the first failing script ends the event[^es-scripting].
* `PowerSaver::runningScreenSaver` disables the power saver while the
  screensaver runs if the wake-up time is below the mode[^es-power-saver].
* `HttpReq`: any HTTP status is `REQ_SUCCESS` (no `CURLOPT_FAILONERROR`);
  `REQ_BAD_STATUS_CODE` and `REQ_INVALID_RESPONSE` are never produced; at
  most 2 redirects; no `User-Agent`[^es-http-req].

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

[^pugixml]: pugixml.cpp (v1.13), `node_output`, `text_output_escaped`, `chartypex_table`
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
