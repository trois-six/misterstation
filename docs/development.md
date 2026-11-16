---
type: Guide
title: Development — Environment, Checks and Conventions
description: The development packages, feature flags, verification commands, ARM builds (DE10-Nano, Raspberry Pi) and test runs, and contribution conventions of MiSTerStation.
tags: [misterstation, development, testing, conventions]
status: stable
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-16T12:32:00Z }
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

> Part of the [MiSTerStation documentation](index.md).
> See also: [Architecture](ARCHITECTURE.md) · [Porting notes](porting/) · [Quickstart](quickstart.md)

# 1. Environment

Debian packages:

```sh
sudo apt install pkg-config cmake libsdl2-dev \
  qemu-user qemu-user-binfmt libc6-arm64-cross curl make llvm \
  libvlc-dev \
  libavcodec-dev libavformat-dev libavutil-dev libswscale-dev libswresample-dev \
  libcec-dev dbus-daemon glslc spirv-tools vulkan-validationlayers \
  libfreeimage-dev libfreetype-dev libcurl4-openssl-dev rapidjson-dev \
  libasound2-dev libgl1-mesa-dev fonts-droid-fallback xvfb
```

Plus Rust 1.93 or newer (the `rust-version` of `Cargo.toml`: the
oldest release the pinned dependencies build with) with the ARM targets
(`rustup target add armv7-unknown-linux-musleabihf
aarch64-unknown-linux-gnu`), `cargo install cargo-zigbuild` and zig (`pip
install ziglang`, which provides `python-zig`).

# 2. Feature flags

| Flag | Effect |
|---|---|
| `desktop` (default) | Development window, software renderer |
| `music` (default) | MP3, Ogg Vorbis and FLAC background music decoders (pure Rust); without it only WAV plays |
| `sdl` | SDL2 window, input and audio, linked to the system libSDL2 |
| `sdl-bundled` | SDL2 built from source and linked statically |
| `gl` / `gles` | OpenGL 2.1 / OpenGL ES 2.0 renderer |
| `cec` | HDMI-CEC remotes through the system libCEC |
| `cec-rpi` | `cec` plus ES's legacy Raspberry Pi firmware steps |
| `vlc` / `omxplayer` / `ffmpeg` | Video players: libVLC, omxplayer subprocess, FFmpeg software decoding (static FFmpeg for ARM: `scripts/build-ffmpeg.sh`) |
| `gl14` / `gles1` | Fixed-function OpenGL 1.4 / OpenGL ES 1.0 renderers |
| `vulkan` | Vulkan renderer |
| `mister-system` | Native MiSTer Linux system menus (network, Bluetooth, INI, information...) |
| `mister-linux-update` | `mister-system` plus the Linux image and bootloader update (pure-Rust 7z) |
| `pdf` | PDF manuals and magazines in the image viewer (hayro); PC and Raspberry Pi builds only |
| `perf-stats` | Measurement harness only: counting allocator and per-frame log (`MISTERSTATION_PERF_LOG`; `MISTERSTATION_PERF_TIMERS` adds the software renderer's timers, `MISTERSTATION_PERF_DUMP=n` logs every n-th frame's draw commands), see [the performance baseline](research/performance-baseline.md) |

# 3. Checks

Every change passes:

```sh
cargo fmt --check
cargo build
cargo build --no-default-features
cargo test
cargo clippy --all-targets -- -D warnings
CARGO_ZIGBUILD_ZIG_PATH=python-zig cargo zigbuild --release \
  --target armv7-unknown-linux-musleabihf --no-default-features \
  --features mister-linux-update,music,ffmpeg
scripts/test-arm.sh
scripts/build-aarch64.sh
scripts/test-aarch64.sh --features music,ffmpeg
```

`scripts/test-arm.sh` builds the test suite for the DE10-Nano target and runs
it under qemu-arm, which catches 32-bit and ARM-specific behavior.
`scripts/build-aarch64.sh` builds the Raspberry Pi binary (below) and
`scripts/test-aarch64.sh` runs the test suite for that target under
qemu-aarch64, with the release features but `gles` (its libSDL2 cannot be
loaded there) and the same static FFmpeg.

A change that touches only `docs/` and markdown files (`README.md`...)
compiles nothing (no source file includes them): it only needs
`cargo test --test okf_docs`. The binary embeds the commit it is built
from (`MISTERSTATION_GIT_SHA`, set by `build.rs`), so a new commit
recompiles every configuration; setting `MISTERSTATION_GIT_SHA` in the
environment (any value, e.g. `verify`) fixes it and stops `build.rs` from
watching the git HEAD, so checking a series of commits only recompiles
what they change. Release builds leave it unset.

## Raspberry Pi build (aarch64)

`scripts/build-aarch64.sh` builds the binary for Raspberry Pi 3, 4 and 5
running a 64-bit system, Raspberry Pi OS or Batocera:
`target/aarch64-unknown-linux-gnu/release/misterstation`, built with
`cargo zigbuild --release --target aarch64-unknown-linux-gnu.2.17
--no-default-features --features gles,music,ffmpeg`.

* **glibc 2.17**: zig links the binary against the glibc 2.17 symbol
  stubs, the oldest glibc Rust supports on aarch64, so it runs on any
  newer one (Raspberry Pi OS Bookworm: 2.36, Trixie: 2.41, Batocera 43:
  2.40). `GLIBC=<version>` builds against another one.
* **SDL2, dynamic**: the binary loads the system's `libSDL2-2.0.so.0`
  (SDL 2.26 or newer) at run time. To link it without the board's
  library, `scripts/build-sdl2-stub.sh aarch64-unknown-linux-gnu` writes
  `target/sdl2-stub/aarch64-unknown-linux-gnu/libSDL2.so`: empty
  functions for every Linux entry of SDL's `SDL_dynapi_procs.h`, taken
  from the SDL 2.26.4 sources the `sdl2-sys` crate ships, with the soname
  `libSDL2-2.0.so.0`. The build script regenerates it and links with `-L
  native=` that directory. Linking against it also checks that no SDL
  function newer than 2.26 is used. The stub never goes to the board.
* **FFmpeg, static**: `scripts/build-ffmpeg.sh aarch64-unknown-linux-gnu`
  builds the same FFmpeg 9.0.2, with the same configure flags, as the
  DE10-Nano's (generic ARMv8-A with NEON, glibc 2.17), into
  `target/ffmpeg/aarch64-unknown-linux-gnu`. The build script runs it
  once (a few minutes, the tarball is downloaded once into
  `target/ffmpeg/`) and keeps it. Static, because the boards ship
  different FFmpeg majors (Batocera 43: libavcodec 61 and 58; Bookworm:
  59).
* At run time the binary needs only `libSDL2-2.0.so.0`, glibc (`libc`,
  `libm`, `libpthread`, `libdl`) and the GLES driver SDL loads: copy the
  one file to the board. Stripped, it is 15.3 MiB, 5.6 MiB of which is
  FFmpeg.

### A headless Raspberry Pi test board

`scripts/rpi-sdcard.sh` prepares a Raspberry Pi OS Lite SD card (Trixie or
later: the first boot is configured by cloud-init from the boot partition)
that needs nothing after its first boot, for a board left on a TV out of
reach:

```sh
scripts/rpi-sdcard.sh --device /dev/sdX --image raspios-lite-arm64.img.xz \
    --user NAME --hostname misterpi --ssid SSID
ssh NAME@misterpi.local
```

* It writes the image, then `user-data` and `network-config` on the boot
  partition: the user replacing `pi` (the password asked twice and stored
  as a SHA-512 crypt hash), SSH enabled with the key of `--pubkey`
  (default `~/.ssh/id_ed25519.pub`) and password logins refused, the host
  name announced over mDNS, the time zone, console keymap and Wi-Fi
  country (`--timezone`, `--keymap`, `--country`, default French).
* The Wi-Fi key comes from the PC's NetworkManager profile of the same
  SSID, or is asked. The network is joined in **WPA2-PSK only**
  (`key-management: psk`, NetworkManager's `key-mgmt=wpa-psk`): on a
  WPA2/WPA3 transition network the Pi 4's `brcmfmac` fails WPA3 (SAE)
  authentication (`brcmf_cfg80211_external_auth: auth_status iovar
  failed`). Disabling SAE in the driver (`brcmfmac.feature_disable`)
  also works but its bits move between kernel series (SAE_EXT: bit 22 in
  6.12, bit 25 in 6.18), so the script does it at the protocol level.
* `--hdmi 1920x1080@60` forces the first HDMI output on in that mode
  (`video=HDMI-A-1:1920x1080@60D` on the kernel command line), for a TV
  that never signals hotplug, such as the owner's LG TV: the firmware's
  boot messages show, then the kernel finds the output disconnected, no
  frame buffer is created and the TV reports no signal. The TV's EDID is
  still read once the output is on.
* It refuses a device that is neither removable nor on USB/MMC, larger
  than 256 GB or holding a system mount point, and asks for the device
  name before erasing it. `--bootfs DIR` configures an already written
  and mounted boot partition instead.

Performance work proves itself with `scripts/profile-screens.sh` (per-screen
scenarios on MiSTerStation and the reference ES: frames, CPU, allocations,
pixels drawn, file system calls, heap and instruction counts, and a
before/after `diff`); see [the performance baseline](research/performance-baseline.md).
It needs `valgrind`, `heaptrack`, `strace`, `bubblewrap` and the screen
comparison packages (`xvfb`, `xdotool`, `x11-apps`, `imagemagick`).

## Tests and global state

Unit tests run in parallel, one thread each. Most ES singletons are
thread-local in the port (window, renderer, view controller...), so tests
are isolated; a few are process-wide: the settings, the home and exe
paths, the `PowerSaver` statics, the quit request, the log level and file,
the audio device and factory, the volume control, the MAME names, the
installation kind (`core::installation`, with the loaded `batocera.conf`), the
queue of events pushed from other threads and the game drives merged for
the session (`app::mister::game_drives`).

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
  values into the next ones. Before that, the release waits for the
  libVLC cleanup worker (`vlc` builds), which stops the players the test
  dropped and resumes the power saver: that write lands while the test
  still owns the state.
* A shared worker that outlives tests (the libVLC cleanup worker) must
  survive a panicking task: a write to guarded state made with no owner
  panics.
* The refresh event (`power_saver::push_refresh_event`), which ends the
  main loop's wait, is pushed by any test's workers and belongs to the
  test holding the lock: on the thread of a test that does not hold it,
  `take_refresh_event` and `take_refresh_wake` take nothing and
  `refresh_fd` is `None`, so the frames of the other tests never take the
  wake-up a locked test waits for. A locked test still sees the other
  tests' pushes (early wake-ups) and loops until its own condition holds,
  taking each wake-up as the main loop does: the descriptor
  (`take_refresh_wake`), then the event. The release of the lock restores
  the pending flag with a matching descriptor.
* Child processes forked by parallel tests share the test's open files
  until their `exec` closes the descriptors (close-on-exec): a test that
  releases a `flock` and takes it again waits for the copies to close.
* New process-wide state gets the same treatment: `assert_held` in its
  writers, `assert_read` in its readers when tests depend on its value,
  and a snapshot in `src/core/test_lock.rs`.

## Test helpers

`crate::test_support` (`src/test_support.rs`, test builds only) holds the
helpers shared across modules; area-specific ones stay in the `test_util`
modules of their area (components, GUIs, views, scrapers).

* `TempHome::new()`: takes the test lock, then makes a temporary folder
  with `.emulationstation` the home (`path`, `path_str`, `es_dir`). No
  manual save and restore of the home: the lock restores it.
* `set_gamelist_settings()`: the gamelist settings the data, view and GUI
  fixtures share (synchronous reads, no hidden files, no local art, no
  kid or kiosk mode...); each fixture then sets the ones it differs on.
* `fixture_path`, `fixture_string`, `fixture_bytes`: `tests/fixtures/`.
* `geometry(rotate)` and `small_geometry(rotate)`: the two screen
  geometries of the backend tests (`sdl` and GPU features).
* `pump_until(done)`: updates the window until `done` (20 s timeout);
  `run_posted_until(done)`: runs the functions posted to the UI thread
  until `done` (30 s), for background runs.

Accessors and helpers that only the unit tests use (read accessors of
private state, test constructors, oracles) are compiled only in test
builds (`#[cfg(test)]` on the item), so the shipping binaries carry none
and the dead code probe below shows new dead code.

The differential tests against the reference ES share
`tests/es_reference/mod.rs`; `Harness::start_with_shared_home` gives both
sides the same home (`SHARED_HOME`) when the compared values hold `~/`
paths.

## Dead code probe

As a library, the crate exports its `pub` items, so rustc's `dead_code`
lint never reports them. `scripts/dead-code-probe.sh` lists them:

```sh
scripts/dead-code-probe.sh             # the four shipping builds and cfg(test)
scripts/dead-code-probe.sh --optional  # also every optional feature, built and tested
```

It copies the crate into `target/dead-code-probe/crate`, makes the copy a
binary only (`src/lib.rs` becomes the root of `src/main.rs`), and runs
`cargo check --bin misterstation` on it for the default build,
`--no-default-features`, the DE10-Nano set (`mister-linux-update,music,ffmpeg`),
the Raspberry Pi set (`gles,music,ffmpeg`) and `--profile test`. It prints
each item reported dead in every shipping build that compiles its file
(`file:line kind name`; a module gated to one build, such as
`mister::system` or the GL backends, counts in that build alone), tagged `[tests]` when the unit tests use it and `[feature]` when
an optional feature does, then the counts on stderr. The working tree is
never modified; the copy is removed on exit, interrupted or not, and the
build cache stays in `target/dead-code-probe/target`.

Reading the list:

* An item tagged `[tests]` belongs behind `#[cfg(test)]` (or in the test
  modules, or `crate::test_support`), `[feature]` behind its feature's
  `#[cfg]`; an untagged one is dead: delete it.
* The integration tests (`tests/*.rs`) and the doctests use the library
  API, which the probe does not see: check an item's name there before
  removing it (`settings::use_es_defaults`, the `xml_writer` pugixml
  conversions...). A test-only item they also use stays compiled.
* Only items compiled in all four shipping builds can be listed: code
  under a feature (`mister-system`, `ffmpeg`...) dead in that feature's
  build is in that build's JSON (`target/dead-code-probe/out/*.json`),
  not in the list.
* Kept on purpose: complete mirrors of external APIs (SDL scancodes,
  keycodes and modifiers, SDL audio formats, pugixml and rcheevos
  enumerations, libCEC constants), enum variants of ES's or Batocera's
  enumerations, the `is_empty` that clippy's `len_without_is_empty`
  wants next to a public `len`, macro-generated methods unused for one
  type, and the unwired Batocera features tracked as gaps.

# 4. Porting rules

MiSTerStation is a line-by-line port: every ES function, default and quirk
is reproduced, and each area keeps porting notes in [`porting/`](porting/).
The rules and the mapping of ES's C++ idioms to Rust are in
[Architecture](ARCHITECTURE.md)[^architecture].

# 5. Conventions

* Code, comments, documentation and commit messages are in English.
* Commits follow Conventional Commits[^conventional-commits]:
  `<type>(<scope>): <description>`.
* `docs/` is an OKF v0.2 bundle[^okf]: every document carries YAML
  frontmatter with a `type`, `index.md` and `log.md` follow the spec,
  links between documents are relative to the linking file (GitHub
  resolves a leading `/` from the repository root, not from `docs/`), and
  `cargo test` checks conformance and that every link resolves
  (`tests/okf_docs.rs`).

[^architecture]: Architecture and porting rules
[^okf]: Open Knowledge Format v0.2
[^conventional-commits]: Conventional Commits 1.0.0
