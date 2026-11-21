---
type: Porting Notes
title: CEC input (CECInput with libCEC)
description: How ES's HAVE_LIBCEC build of CECInput maps to the `cec` feature, with the libCEC FFI, the event path into InputManager, preserved quirks, deliberate differences and what still needs real hardware.
tags: [porting, es-core, input, cec, libcec, ffi, raspberry-pi]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-21T00:30:00Z }
sources:
  - { id: es-cecinput, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/CECInput.cpp, title: CECInput.cpp }
  - { id: es-cecinput-h, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/CECInput.h, title: CECInput.h }
  - { id: es-inputmanager, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/InputManager.cpp, title: InputManager.cpp }
  - { id: es-cmake, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/CMakeLists.txt, title: CMakeLists.txt }
  - { id: es-findlibcec, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/CMake/Packages/FindlibCEC.cmake, title: FindlibCEC.cmake }
  - { id: es-main, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/main.cpp, title: main.cpp }
  - { id: libcec-types, resource: https://github.com/Pulse-Eight/libcec/blob/master/include/cectypes.h, title: libCEC cectypes.h (8.1.7 installed as /usr/include/libcec/cectypes.h) }
  - { id: libcec-cecc, resource: https://github.com/Pulse-Eight/libcec/blob/master/include/cecc.h, title: libCEC C API cecc.h }
  - { id: libcec-loader, resource: https://github.com/Pulse-Eight/libcec/blob/master/include/cecloader.h, title: libCEC cecloader.h }
  - { id: libcec-types-7, resource: https://github.com/Pulse-Eight/libcec/blob/libcec-7.1.1/include/cectypes.h, title: libCEC 7.1.1 cectypes.h }
  - { id: rpi-userland, resource: https://github.com/raspberrypi/userland/tree/master/interface/vmcs_host, title: Raspberry Pi userland vmcs_host headers }
  - { id: core-input, resource: /porting/core-input.md, title: Core input porting notes }
---

# CEC input: porting notes

Part of the line-by-line port described in [the architecture](../ARCHITECTURE.md);
the rest of the input stack is in [the core input notes](core-input.md)[^core-input].

## Files and features

| ES | Rust |
|---|---|
| `es-core/src/CECInput.{h,cpp}`[^es-cecinput][^es-cecinput-h] | `src/core/cec_input.rs`, tests in `src/core/cec_input/tests.rs` |
| `<libcec/cec.h>`, `<libcec/cecloader.h>` | `src/core/cec_input/libcec.rs` (C API subset, `cec` feature only) |
| `CMake/Packages/FindlibCEC.cmake`, `-DHAVE_LIBCEC`, link lines[^es-findlibcec][^es-cmake] | `build.rs` + Cargo features |

| ES build | Cargo |
|---|---|
| `CEC=OFF` (no `HAVE_LIBCEC`) | default (and MiSTer: no libCEC there) |
| `CEC=ON`: `HAVE_LIBCEC`, link `dl` + libCEC | `--features cec` |
| `CEC=ON` on a legacy Raspberry Pi (`BCMHOST` → `_RPI_`, link `vchiq_arm`, `bcm_host`) | `--features cec-rpi` |

`build.rs` asks pkg-config for `libcec` (>= 4, `CEC_MIN_LIB_VERSION`)
like `FindlibCEC.cmake`, which links it, reads `_LIBCEC_VERSION_CURRENT`
from the installed `version.h` (ES's compile-time
`LIBCEC_VERSION_CURRENT`, written as `config.clientVersion`), and sets
`cfg(libcec_ge5)` / `cfg(libcec_ge8)` for the structure layouts that
depend on `CEC_LIB_VERSION_MAJOR`. Without `cec` the script does nothing
but declare those `cfg`s. A missing libCEC with `cec` on is a build error
naming the Debian package (`libcec-dev`).

`cec-rpi` only covers the CEC part of `_RPI_`; the rest of the port is a
non-`_RPI_` build (see the settings defaults).

## FFI design

ES uses the C++ interface (`CEC::ICECAdapter` obtained through
`cecloader.h`'s `LibCecInitialise`, which `dlopen`s
`libcec.so.<major>`)[^libcec-loader]. The port declares the C API of
`cecc.h`[^libcec-cecc] by hand (no bindgen), against the same
`libcec.so`; each call is the C wrapper of the C++ one:

| ES | Rust (`libcec.rs`) |
|---|---|
| `CEC::ICECCallbacks callbacks; callbacks.Clear()` | `Box<ICECCallbacks>` (`Default`: all `None`) |
| `CEC::libcec_configuration config; config.Clear()` | `libcec_configuration::cleared()`: zeroed, then `libcec_clear_configuration` |
| `config.deviceTypes.Add(...)` (C++ only) | `cec_device_type_list::add`: first `CEC_DEVICE_TYPE_RESERVED` slot |
| `LibCecInitialise(&config)` | `libcec_initialise` |
| `mlibCEC->DetectAdapters(adapters, 10, nullptr, true)` | `libcec_detect_adapters(.., 10, NULL, 1)` |
| `mlibCEC->Open(name)` (default `CEC_DEFAULT_CONNECT_TIMEOUT`) | `libcec_open(.., name, 10000)` |
| `mlibCEC->Close()` | `libcec_close` |
| `UnloadLibCec(mlibCEC)` (`CECDestroy` + `dlclose`) | `libcec_destroy` |
| `vc_host_get_vchi_state`, `vc_vchi_{tv,cec}_{init,stop}`[^rpi-userland] | `libcec::vc` (`cec-rpi`) |

Only the structures these calls touch are declared, `#[repr(C)]`, enums
as `c_int`: `libcec_configuration`, `ICECCallbacks`,
`cec_device_type_list`, `cec_logical_addresses`,
`cec_adapter_descriptor`, `cec_keypress`, `cec_command` (+
`cec_datapacket`), `cec_log_message`, `libcec_parameter`.
Version-dependent fields[^libcec-types][^libcec-types-7]:

| Field | Present from |
|---|---|
| `strDeviceName` size 15 (13 before) | libCEC 5 |
| `libcec_configuration::bAutoPowerOn` | libCEC 5 |
| `libcec_configuration::{bAutonomousMode, iButtonRepeatDelayMs, iDeviceVendorId}` | libCEC 8 |
| `cec_adapter_descriptor::strDeviceName[64]` | libCEC 8 (absent in 7.1.1) |

The layout of the installed header is checked by a test (below), so a
libCEC whose structures differ fails `cargo test --features cec` instead
of corrupting memory; `build.rs` warns for a major version above 8.

## CECInput

| ES | Rust |
|---|---|
| `static CECInput* sInstance` | thread-local `Option<CecInput>` |
| `CECInput::init()` / `deinit()` | `init()` / `deinit()`; `is_initialized()`; `is_open()` (`mlibCEC != nullptr`) |
| `CECInput()` | `CecInput::new()` (one version per feature) |
| `~CECInput()` | `Drop for CecInput` (`cec` only) |
| `mlibCEC` and its `UnloadLibCec` / `Close` calls | `Connection` (`cec` only): the non-null handle, its `Drop` runs `libcec_close` when `libcec_open` succeeded, then `libcec_destroy` |
| `onAlert`, `onCommand`, `onKeyPress`, `onLogMessage` | `unsafe extern "C" fn on_alert` ... (`cec` only) |
| `vchi_tv_and_cec_init` / `_deinit` | same names (`cec-rpi` only) |
| `getAlertTypeString`, `getOpCodeString`, `getKeyCodeString` | `get_alert_type_string`, `get_op_code_string` (`cec` only), `get_key_code_string`; values in `alert`, `opcode` (`cec` only), `user_control_code` |

Constructor, in ES's order: (`cec-rpi`) restart the VideoCore TV and CEC
services "in case we just came back from another app using cec (like
Kodi)"; clear the callbacks and the configuration; install the four
callbacks; device name `MiSTerStation` in place of ES's `RetroPie ES`
(the OSD name the TV shows, so MiSTerStation's by the owner's decision;
13 characters, within CEC's 14); `clientVersion = LIBCEC_VERSION_CURRENT`;
`bActivateSource = 0`; device type playback device; initialise
(`CECInput::LibCecInitialise failed` on null); detect up to 10 adapters
(`CECInput::mAdapter->DetectAdapters failed`, destroy, on `<= 0`; the
descriptors start zeroed, `bytemuck::Zeroable`); log each (`CEC adapter:
<i> path: <strComPath> name: <strComName>`); open the first one by its
`strComName` (`CECInput::mAdapter->Open failed`, destroy). Destructor:
close and destroy an open connection, then (`cec-rpi`) stop the VideoCore
services "in case we are going to launch another app using cec (like
Kodi)". Both error paths' destroy (without close, as in ES) and the
destructor's close and destroy are `Connection`'s `Drop`: the connection
is dropped after the error is logged, and before the VideoCore services
stop and the callbacks are freed (field order of `CecInput`; unsafe
minimization, item 12).

Callbacks (libCEC's threads), all `LogDebug` with ES's texts:

* `onAlert`: `CECInput::onAlert type: <getAlertTypeString> parameter: <paramData as C string>`;
* `onCommand`: `CECInput::onCommand opcode: <getOpCodeString>`;
* `onLogMessage`: `CECInput::onLogMessage message: <message>`;
* `onKeyPress`: logs `CECInput::onKeyPress keycode: <getKeyCodeString>`,
  then pushes `Event::CecButtonUp { code }` when `duration > 0`, else
  `Event::CecButtonDown { code }` (ES: `SDL_USER_CECBUTTONUP` /
  `DOWN` with `user.code = keycode`), through
  `input_manager::push_event_from_any_thread`.

## Name tables

The three switches are ported case by case with ES's strings. They were
checked against libCEC 8.1.7's `/usr/include/libcec/cectypes.h`:

* `getKeyCodeString`: the 87 cases of ES and the 89
  `cec_user_control_code` values (with `MAX` = 0x96 and `UNKNOWN` = 0xFF)
  of the existing table all match the header and ES's strings: **no
  change was needed**; the table is now under test.
* `getOpCodeString` (new, `cec` only): ES's 70 cases. libCEC also has
  `CEC_OPCODE_REPORT_SHORT_AUDIO_DESCRIPTORS` (0xA3) and
  `CEC_OPCODE_REQUEST_SHORT_AUDIO_DESCRIPTORS` (0xA4), which ES does not
  name: they are `Unknown`, as in ES.
* `getAlertTypeString` (new, `cec` only): ES's 6 cases, the whole
  `libcec_alert` enum (implicit values 0 to 5).

Without `cec`, nothing asks for an alert or opcode name (ES's
non-libCEC build answers `Unknown`), so the two functions, their
tables and `input_manager::push_event_from_any_thread` (with the CEC
events, outside tests) are compiled with `cec` only. `getKeyCodeString`
keeps libCEC's table in every
build (deliberate, see [the core input notes](core-input.md)[^core-input]).

## InputManager wiring

ES registers two SDL user events in `InputManager::init`
(`SDL_USER_CECBUTTONDOWN = SDL_RegisterEvents(2)`, `UP` = `DOWN + 1`) in
every build, and `parseEvent` tests them after its switch, also in every
build[^es-inputmanager]. The port keeps this unconditional:

* `backend::Event` gains `CecButtonDown { code: i32 }` and
  `CecButtonUp { code: i32 }`. No `EventSource` produces them; the only
  exhaustive `match` on `Event` is `input_manager::parse_event` (the
  backends build `Event`s or use catch-all arms), so nothing else
  changed.
* `parse_event`: `window->input(getInputConfigByDevice(DEVICE_CEC),
  Input(DEVICE_CEC, TYPE_CEC_BUTTON, code, pressed, false))`, returns
  `true`.
* `DEVICE_CEC`'s `InputConfig` ("CEC", GUID `-2`) is created and loaded
  by `init` after `cec_input::init()`, dropped by `deinit` before
  `cec_input::deinit()`, as before.
* ES quirk kept: `getButtonCountByDevice(DEVICE_CEC)` returns 0, because
  it tests `HAVE_CECLIB` (never defined) instead of `HAVE_LIBCEC`, even
  in a libCEC build.

## Deliberate differences

| Area | ES | Here | Why |
|---|---|---|---|
| Event queue from libCEC's threads | `SDL_PushEvent` into SDL's thread-safe queue | `push_event_from_any_thread`: a `static Mutex<VecDeque<Event>>` drained by `poll_event` / `wait_event_timeout` after this thread's pushed events, before the source's | The input manager state is thread-local |
| Waking `SDL_WaitEventTimeout` (power saver, timeout may be -1[^es-main]) | a pushed event ends the wait (SDL 2 polled every millisecond) | while libCEC is open (`is_open()`), the source is waited on in slices of at most `CEC_WAIT_SLICE_MS` (10 ms); otherwise one plain wait as before | `EventSource` has no wake-up; costs nothing without a CEC adapter |
| `LibCecInitialise` | `dlopen("libcec.so.<major>")`, prints `dlerror()` to stdout on failure | libCEC is linked (ES links it too) | The `dlopen` failure cannot happen when the library is linked |
| Registered event numbers | new numbers on every `init`; events queued before a re-init are no longer recognized | fixed variants | No observable difference for events pushed while libCEC is open |

## ES bugs fixed

| ES | Symptom in ES | Fix |
|---|---|---|
| `config.callbacks` | points to a local of the constructor, which libCEC keeps (dangling pointer) | a `Box` kept in the singleton until after `libcec_destroy` |
| null alert parameter | streams a null `char*` (undefined behavior) | prints nothing (`// ES bug fixed:` in `src/core/cec_input.rs`) |
| adapter names | `strComPath` / `strComName` (fixed `char[1024]` arrays) read as C strings: a name filling its array is read past it | the log reads each array up to its first NUL or its end; the name passed to `libcec_open` gets a NUL in its last byte (unsafe-code review, S10) |

## Verification

* `cargo test` (default build): ES's three tables as a static copy
  (`ALERTS`, `OPCODES`, `KEY_CODES` in the tests, generated from
  `CECInput.cpp`); key names for every value 0 to 0x1FF (only ES's 87 are
  named); alerts and opcodes `Unknown`; singleton; and in
  `input_manager`'s tests, CEC events pushed from another thread, polled
  before the source's events, and turned into `CEC-Button` inputs of the
  CEC config loaded from `es_input.cfg` (press, release, unmapped and
  unnamed codes) on a recording GUI.
* `cargo test --features cec` adds: every table entry against the values
  parsed from the installed `cectypes.h`, and every header constant
  named by ES except the two short-audio-descriptor opcodes and
  `MAX` / `UNKNOWN`; a C program compiled with `cc` against the installed
  headers comparing the size and offsets of every FFI structure;
  `libcec_clear_configuration`'s defaults; the version and `cfg`s against
  `version.h`; the libCEC key press callback, called from another thread,
  producing press / release events; the other callbacks (null alert
  parameter); and `init` with **no CEC adapter** (this machine):
  libCEC initialises, `DetectAdapters failed` is logged, the connection
  is destroyed (libCEC logs `unregistering all CEC clients` through the
  log callback) and the singleton stays with a null connection
  (skipped when `/dev/cec0` exists).
* `cargo clippy --all-targets [--features cec] -- -D warnings`;
  `cargo clippy --lib --features cec-rpi` type-checks the Raspberry Pi
  code (not linked: no `/opt/vc` here); armv7 musl build and
  `scripts/test-arm.sh` without `cec`.

### Needs real hardware

* An actual adapter (Pulse-Eight USB, `/dev/cec0`, Raspberry Pi):
  `Open`, key presses and releases from a TV remote reaching the GUIs,
  the 10 ms wait slicing under the power saver, `Close` on game launch
  and reopen after.
* `cec-rpi` on a legacy Raspberry Pi firmware (`/opt/vc`): linking and
  the VideoCore service restart; the `vc` declarations follow the
  userland headers but were never linked.
* libCEC 4 to 7 layouts (only 8.1.7 was checked; the layout test must
  pass on the target's libCEC).

[^es-cecinput]: CECInput.cpp
[^es-cecinput-h]: CECInput.h
[^es-inputmanager]: InputManager.cpp
[^es-cmake]: CMakeLists.txt
[^es-findlibcec]: FindlibCEC.cmake
[^es-main]: main.cpp
[^libcec-types]: libCEC cectypes.h
[^libcec-cecc]: libCEC C API cecc.h
[^libcec-loader]: libCEC cecloader.h
[^libcec-types-7]: libCEC 7.1.1 cectypes.h
[^rpi-userland]: Raspberry Pi userland vmcs_host headers
[^core-input]: Core input porting notes
