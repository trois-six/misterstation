---
type: Porting Notes
title: CEC input (CECInput with libCEC)
description: "How the TV's remote control drives the UI through HDMI-CEC, with libCEC as an optional feature."
tags: [porting, es-core, input, cec, libcec, ffi, raspberry-pi]
status: draft
sources:
  - { id: es-cecinput, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/CECInput.cpp, title: CECInput.cpp }
  - { id: es-cecinput-h, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/CECInput.h, title: CECInput.h }
  - { id: es-inputmanager, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/InputManager.cpp, title: InputManager.cpp }
  - { id: es-cmake, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/CMakeLists.txt, title: CMakeLists.txt }
  - { id: es-findlibcec, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/CMake/Packages/FindlibCEC.cmake, title: FindlibCEC.cmake }
  - { id: es-main, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/main.cpp, title: main.cpp }
  - { id: libcec-types, resource: https://github.com/Pulse-Eight/libcec/blob/master/include/cectypes.h, title: libCEC cectypes.h (8.1.7 installed as /usr/include/libcec/cectypes.h) }
  - { id: libcec-cecc, resource: https://github.com/Pulse-Eight/libcec/blob/master/include/cecc.h, title: libCEC C API cecc.h }
  - { id: libcec-loader, resource: https://github.com/Pulse-Eight/libcec/blob/master/include/cecloader.h, title: libCEC cecloader.h }
  - { id: libcec-types-7, resource: https://github.com/Pulse-Eight/libcec/blob/libcec-7.1.1/include/cectypes.h, title: libCEC 7.1.1 cectypes.h }
  - { id: rpi-userland, resource: https://github.com/raspberrypi/userland/tree/master/interface/vmcs_host, title: Raspberry Pi userland vmcs_host headers }
---

# CEC input

With CEC, the TV's remote control drives the UI through the HDMI cable. ES
uses libCEC for it, as a build option. So does MiSTerStation: the feature is
off by default, and off in the MiSTer's build, whose Linux has no libCEC.

| ES build | Cargo |
|---|---|
| without libCEC | default |
| with libCEC | `--features cec`, needs `libcec-dev` (libCEC 4 or later) |
| on an old Raspberry Pi system (`/opt/vc`) | `--features cec-rpi` |

| ES | Rust |
|---|---|
| `CECInput`[^es-cecinput] | `src/core/cec_input.rs` |
| libCEC's headers | `src/core/cec_input/libcec.rs`, with `cec` only |
| `FindlibCEC.cmake`[^es-findlibcec] | `build.rs` |

# How it works

`init` starts libCEC, looks for up to 10 adapters and opens the first. The
TV shows the device as `MiSTerStation` (ES: `RetroPie ES`). `deinit` closes
it, before a game for example, so another program can use the adapter. On an
old Raspberry Pi the firmware's TV and CEC services are also restarted and
stopped[^rpi-userland].

A key of the remote arrives on one of libCEC's threads, which queues
`Event::CecButtonDown` or `CecButtonUp`. The
[input manager](core-input.md) turns it into an input of the "CEC" device,
configured like a pad.

Without the feature nothing produces these events, but the names of the keys
are still known: an `es_input.cfg` written on a Raspberry Pi can hold CEC
entries, and they must show with their names[^libcec-types].

# libCEC's interface

ES uses the C++ interface[^libcec-loader]; the port declares the few
functions and structures it needs of the C one[^libcec-cecc], in the same
library. Some fields exist only from libCEC 5, 7 or 8[^libcec-types-7];
`build.rs` reads the installed version and chooses. A test compiled with the
installed headers compares the size and the fields' places, so a libCEC that
differs fails the tests instead of corrupting memory.

# Deliberate differences

| ES | Here | Why |
|---|---|---|
| `SDL_PushEvent` from libCEC's threads | a queue behind a lock | the input manager belongs to the main thread |
| a pushed event ends the wait for events | while an adapter is open, waits are cut in 10 ms slices | the event source cannot be woken from outside. Without an adapter nothing changes |
| libCEC loaded at run time | linked | ES links it too |

# ES bugs fixed

| ES | Fix |
|---|---|
| the callbacks given to libCEC are a local variable, gone after the constructor | kept until libCEC is released |
| a null alert parameter is printed | nothing is printed |
| an adapter's name that fills its array is read past its end | bounded |

# Quirks kept

* `getButtonCountByDevice` gives 0 for CEC: ES tests a macro that is never
  defined.
* Two command codes of libCEC that ES does not name are `Unknown` in the log.

[^es-cecinput]: CECInput.cpp
[^es-findlibcec]: FindlibCEC.cmake
[^rpi-userland]: Raspberry Pi userland vmcs_host headers
[^libcec-types]: libCEC cectypes.h (8.1.7 installed as /usr/include/libcec/cectypes.h)
[^libcec-loader]: libCEC cecloader.h
[^libcec-cecc]: libCEC C API cecc.h
[^libcec-types-7]: libCEC 7.1.1 cectypes.h
