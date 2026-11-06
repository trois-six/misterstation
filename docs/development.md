---
type: Guide
title: Development — Environment, Checks and Conventions
description: The development packages, feature flags, verification commands, ARM test runs and contribution conventions of MiSTerStation.
tags: [misterstation, development, testing, conventions]
status: stable
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-06T23:17:22Z }
sources:
  - id: architecture
    resource: /ARCHITECTURE.md
    title: Architecture and porting rules
  - id: okf
    resource: https://github.com/GoogleCloudPlatform/knowledge-catalog/blob/a1a9aa5d954a24e75389cf54f73d9aefd8b824cb/okf/SPEC.md
    title: Open Knowledge Format v0.2
  - id: conventional-commits
    resource: https://www.conventionalcommits.org/en/v1.0.0/
    title: Conventional Commits 1.0.0
---

# Development — Environment, Checks and Conventions

> Part of the [MiSTerStation documentation](/index.md).
> See also: [Architecture](/ARCHITECTURE.md) · [Porting notes](/porting/) · [Quickstart](/quickstart.md)

# 1. Environment

Debian packages:

```sh
sudo apt install pkg-config cmake libsdl2-dev \
  qemu-user qemu-user-binfmt \
  libvlc-dev \
  libavcodec-dev libavformat-dev libavutil-dev libswscale-dev libswresample-dev \
  libcec-dev dbus-daemon glslc spirv-tools vulkan-validationlayers \
  libfreeimage-dev libfreetype-dev libcurl4-openssl-dev rapidjson-dev \
  libasound2-dev libgl1-mesa-dev fonts-droid-fallback xvfb
```

Plus Rust 1.93 or newer (the `rust-version` of `Cargo.toml`: the
oldest release the pinned dependencies build with), `cargo install
cargo-zigbuild` and zig (`pip install ziglang`, which provides
`python-zig`).

# 2. Feature flags

| Flag | Effect |
|---|---|
| `desktop` (default) | Development window, software renderer |
| `sdl` | SDL2 window, input and audio, linked to the system libSDL2 |
| `sdl-bundled` | SDL2 built from source and linked statically |
| `gl` / `gles` | OpenGL 2.1 / OpenGL ES 2.0 renderer |
| `cec` | HDMI-CEC remotes through the system libCEC |
| `cec-rpi` | `cec` plus ES's legacy Raspberry Pi firmware steps |
| `vlc` / `omxplayer` / `ffmpeg` | Video players: libVLC, omxplayer subprocess, FFmpeg software decoding (static FFmpeg for ARM: `scripts/build-ffmpeg-armv7.sh`) |
| `gl14` / `gles1` | Fixed-function OpenGL 1.4 / OpenGL ES 1.0 renderers |
| `vulkan` | Vulkan renderer |
| `profiling` | ES's profiling macros |
| `perf-stats` | Measurement harness only: counting allocator and per-frame log (`MISTERSTATION_PERF_LOG`), see [the performance baseline](/research/performance-baseline.md) |

# 3. Checks

Every change passes:

```sh
cargo fmt --check
cargo build
cargo build --no-default-features
cargo test
cargo clippy --all-targets -- -D warnings
CARGO_ZIGBUILD_ZIG_PATH=python-zig cargo zigbuild --release \
  --target armv7-unknown-linux-musleabihf --no-default-features --features mister-linux-update,music
scripts/test-arm.sh
```

`scripts/test-arm.sh` builds the test suite for the DE10-Nano target and runs
it under qemu-arm, which catches 32-bit and ARM-specific behavior.

Performance work proves itself with `scripts/profile-screens.sh` (per-screen
scenarios on MiSTerStation and the reference ES: frames, CPU, allocations,
pixels drawn, file system calls, heap and instruction counts, and a
before/after `diff`); see [the performance baseline](/research/performance-baseline.md).
It needs `valgrind`, `heaptrack`, `strace`, `bubblewrap` and the screen
comparison packages (`xvfb`, `xdotool`, `x11-apps`, `imagemagick`).

## Tests and global state

Unit tests run in parallel, one thread each. Most ES singletons are
thread-local in the port (window, renderer, view controller...), so tests
are isolated; a few are process-wide: the settings, the home and exe
paths, the `PowerSaver` statics, the quit request, the log level and file,
the audio device and factory, the volume control, the MAME names, the
installation kind (`core::installation`, with the loaded `batocera.conf`) and the
queue of events pushed from other threads.

* A test that reads or changes that state takes the test lock first:
  `let _lock = crate::core::test_lock::lock();` (also exposed as
  `file_system_util::test_home_lock()` and `test_util::settings_lock()`).
  Fixtures take it too; it is re-entrant.
* In test builds, every mutation of that state, and every read of the
  settings, paths, `PowerSaver` and quit mode from a test's own thread,
  panics when the lock is not held, naming the state and the fix: an
  unguarded test fails every time instead of racing. Worker threads
  spawned by a locked test read freely and may write. Release builds have
  no check (empty inline functions).
* The lock is held until the test's thread ends, so the thread-local
  singletons dropped at thread exit still run under it; the guarded state
  saved when the lock was taken is then restored, and no test leaks
  values into the next ones.
* New process-wide state gets the same treatment: `assert_held` in its
  writers, `assert_read` in its readers when tests depend on its value,
  and a snapshot in `src/core/test_lock.rs`.

# 4. Porting rules

MiSTerStation is a line-by-line port: every ES function, default and quirk
is reproduced, and each area keeps porting notes in [`porting/`](/porting/).
The rules and the mapping of ES's C++ idioms to Rust are in
[Architecture](/ARCHITECTURE.md)[^architecture].

# 5. Conventions

* Code, comments, documentation and commit messages are in English.
* Commits follow Conventional Commits[^conventional-commits]:
  `<type>(<scope>): <description>`.
* `docs/` is an OKF v0.2 bundle[^okf]: every document carries YAML
  frontmatter with a `type`, `index.md` and `log.md` follow the spec, and
  `cargo test` checks conformance (`tests/okf_docs.rs`).

[^architecture]: Architecture and porting rules
[^okf]: Open Knowledge Format v0.2
[^conventional-commits]: Conventional Commits 1.0.0
