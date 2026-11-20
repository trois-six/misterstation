---
type: Guide
title: Development — Environment, Checks and Conventions
description: The development packages, feature flags, verification commands, ARM builds (DE10-Nano, Raspberry Pi) and test runs, and contribution conventions of MiSTerStation.
tags: [misterstation, development, testing, conventions]
status: stable
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-20T22:39:40Z }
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
sudo apt install just pkg-config cmake libsdl2-dev 7zip \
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

The checks are recipes of the `justfile` at the root (`just` lists them;
Debian package `just`, 1.40 or newer). The GitHub workflows call the same
recipes, so a local run and a CI run check the same things.

| Recipe | What it runs |
|---|---|
| `just docs` | the documentation test (`tests/okf_docs.rs`, built with rustc alone: about a second, no crate build) |
| `just ci` | the light CI of pull requests: rustfmt, the unsafe allow-list, clippy of the default build |
| `just check` | `docs` when only `docs/` and markdown files changed since `origin/main`, `verify` otherwise |
| `just verify` | the verification list below, as three parallel groups |
| `just verify-host`, `just verify-armv7`, `just verify-aarch64` | one group each |
| `just abi-fixture` | the compositor ABI fixture against misterstation-menu's model |
| `just verify-features` | every optional feature: clippy and the library tests (before a release) |
| `just msrv` | `cargo check --all-targets` with Cargo.toml's `rust-version` (before a release) |
| `just build-mister`, `just build-pi` | the release binaries |
| `just package-mister [rbf]`, `just package-pi` | the release tarballs in `dist/` (below) |
| `just release [rbf]` | all of the above, as the release workflow |
| `just guard` | reserved for the regression guards of a later wave (prints "not yet") |

Every change passes the verification list (`just verify`):

```sh
# host: just verify-host
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo clippy --all-targets --no-default-features -- -D warnings
cargo clippy --all-targets --no-default-features --features mister-linux-update,music -- -D warnings
ES_REFERENCE_STRICT=1 ES_REFERENCE_REQUIRED=1 MISTERSTATION_TESTS_REQUIRE=dbus,7z,cjk cargo test
# DE10-Nano: just verify-armv7 build-mister
CARGO_ZIGBUILD_ZIG_PATH=python-zig cargo-zigbuild clippy --all-targets \
  --target armv7-unknown-linux-musleabihf --no-default-features \
  --features mister-linux-update,music,ffmpeg -- -D warnings
scripts/test-arm.sh --features mister-linux-update,music,ffmpeg
CARGO_ZIGBUILD_ZIG_PATH=python-zig cargo zigbuild --release \
  --target armv7-unknown-linux-musleabihf --no-default-features \
  --features mister-linux-update,music,ffmpeg
# Raspberry Pi: just verify-aarch64 build-pi
CARGO_ZIGBUILD_ZIG_PATH=python-zig FFMPEG_DIR=$PWD/target/ffmpeg/aarch64-unknown-linux-gnu \
  cargo-zigbuild clippy --all-targets --target aarch64-unknown-linux-gnu.2.17 \
  --no-default-features --features gles,music,ffmpeg -- -D warnings
scripts/test-aarch64.sh --features music,ffmpeg
scripts/build-aarch64.sh
# misterstation-menu checked out next to this repository: just abi-fixture
scripts/check-compositor-fixture.sh ../misterstation-menu
```

* **Warnings**: every build of the list is a clippy run with `-D
  warnings` (the old `cargo build` and `cargo build
  --no-default-features` lines showed only their last line), the
  DE10-Nano and Raspberry Pi feature sets included. The test build links
  the default binary, so `cargo build` is not repeated.
* **ES reference**: `cargo test` runs the differential tests strict and
  required (dev profile, ~15 s; the release-profile run it replaced spent
  ~4 minutes linking). `just es-reference` (`scripts/build-es-reference.sh`)
  builds the reference ES once.
* **ARM**: `scripts/test-arm.sh` builds the test suite for the DE10-Nano
  target with the shipped features and runs it under qemu-arm, which
  catches 32-bit, musl and ARM-specific behavior, and runs the Linux image
  extractor on its fixture (`tests/mister_linux_7z.rs`, a few-KB release
  archive packed like the real ones, BCJ2 + LZMA2). With `ffmpeg` it
  links the static FFmpeg of `scripts/build-ffmpeg-armv7.sh`, built on
  its first run. `scripts/build-aarch64.sh` builds the Raspberry Pi
  binary (below) and `scripts/test-aarch64.sh` runs the test suite for
  that target under qemu-aarch64, with the release features but `gles`
  (its libSDL2 cannot be loaded there) and the same static FFmpeg.
* **Parallel groups**: `scripts/verify.sh` (`just verify`) runs the host,
  armv7 and aarch64 groups at once, the ARM ones in their own target
  directories (`target/verify-armv7`, `target/verify-aarch64`: cargo
  locks a target directory for a whole build, host build scripts
  included), with their output in `target/verify/<group>.log` and a
  summary of test results, warnings, skips and failures at the end. The
  crate is one large compilation unit, mostly built on one core, so the
  three groups fit on the development PC. `scripts/verify.sh armv7` runs
  one group.
* **ABI fixture**: `tests/fixtures/mister/compositor_model.txt` holds the
  menu core C model's outputs the compositor ABI tests read; the check
  rebuilds it with `compositor_model_gen.c` against misterstation-menu's
  `model/` and fails on any difference but the descriptors' minor version
  word (MiSTerStation writes ABI 1.0 on purpose, the core accepts 1.x).
  `just verify` runs it when the menu repository is checked out
  (`MISTERSTATION_MENU_REPO`, default `../misterstation-menu`) and prints
  a `SKIPPED` line otherwise.

A change that touches only `docs/` and markdown files (`README.md`...)
compiles nothing (no source file includes them): it only needs
the documentation test, `just docs` (or `cargo test --test okf_docs`). The binary embeds the commit it is built
from (`MISTERSTATION_GIT_SHA`, set by `build.rs`), so a new commit
recompiles every configuration; setting `MISTERSTATION_GIT_SHA` in the
environment (any value, e.g. `verify`) fixes it and stops `build.rs` from
watching the git HEAD, so checking a series of commits only recompiles
what they change. The justfile sets `verify` unless the variable is set;
`just release` and the release workflow set the commit (`git rev-parse
--short=7 HEAD`).

## Continuous integration

GitHub-hosted runners only (2-vCPU Linux runners for private
repositories), within GitHub Free's **2,000 runner minutes a month**,
shared by the account's private repositories (misterstation and
misterstation-menu), which must not be exceeded. Every job is billed
rounded up to the minute. The integrator pushes to main about 25 times a
day, each push verified locally first (`just verify`): CI is a safety
net, not the gate, and **nothing runs on a push to main**.

| Workflow | Trigger | Jobs | Billed minutes per run (estimate) |
|---|---|---|---|
| `ci.yml` | pull request | `changes` (paths filter), `docs` (`just docs`), `light` (`just ci`) | code change: 1 + 1 + 4 = **6**; documentation only: **2** |
| `ci.yml` | by hand on main | the same, saving the dependency cache pull requests restore | ~10 (dependencies cold) |
| `release.yml` | `v*` tag, or by hand | `host` (ES reference build, `just verify-host`), `armv7` (`just verify-armv7`, `just build-mister`), `aarch64` (`just verify-aarch64`, `just build-pi`), `features` (`just verify-features` under Xvfb), `msrv`, `menu` (menu core download, `just abi-fixture`), `package` (tarballs, draft release) | ~45 + 55 + 50 + 35 + 12 + 1 + 2 = **~200** |

Expected month for misterstation, with 30 pull requests (one run each on
average, a third of them documentation only), 2 manual cache runs and
2-4 releases:

| | Runs | Minutes |
|---|---|---|
| pull requests, code | 20 | 120 |
| pull requests, documentation only | 10 | 20 |
| manual cache runs | 2 | 20 |
| releases | 2-4 | 400-800 |
| **misterstation** | | **560-960** |
| misterstation-menu (its `docs/ci.md`) | | ~135 |
| **both repositories** | | **~700-1,100** |

That keeps 45-65 % of the quota free for re-runs, extra releases and the
regression guards of a later wave (`just guard`, reserved: the cheap
ones, such as cargo-deny or an unsafe count, will join `just ci`; the
heavy ones, such as instruction-count baselines under qemu, fuzzing or a
coverage floor, the release workflow). A release is the expensive unit:
more than six in a month is what would reach the quota.

* **The light CI stays under 5 minutes of wall time, with about a minute
  left for the cheap guards**: `just ci` is rustfmt, the unsafe
  allow-list and clippy of every target of the default build
  (type-checked, nothing linked). Measured on the development PC limited
  to two cores (`taskset -c 0,1`, under the load of other builds,
  dependencies cached): clippy of the crate 1 min 26 s; on a runner,
  with setup (checkout, toolchain, `just`, cache restore: about a
  minute), about 3-4 minutes. The test suite does not fit: building its
  library test binary alone was still compiling after 8 minutes on the
  same two cores.
* **Dependency cache**: `Swatinem/rust-cache`, saved only by runs on main
  (a pull request's cache is visible to that pull request alone). Since
  nothing runs on a push to main, run `ci.yml` by hand on main after a
  `Cargo.lock` or toolchain change, and after a week without pull requests
  (GitHub evicts caches unused for 7 days); otherwise the first run of a
  pull request checks the dependencies too (about 8 minutes).
* **Releases** run the whole verification list as parallel jobs (wall
  time about an hour), plus every optional feature, the MSRV and the
  packaging; the tarballs are attached to a draft release, published by
  hand after a board test.
* **Docs-only changes** run `just docs` alone (the `changes` job's paths
  filter: everything but `docs/**` and `**/*.md`). A release always runs
  everything: it ships binaries.
* **Secrets**: `MENU_REPO_TOKEN`, a fine-grained token with "Contents:
  read" on misterstation-menu (both repositories are private), lets the
  release take the menu core from misterstation-menu's latest release (or
  the `menu_tag` input) and check the ABI fixture against that tag.
  Without it the release ships without the menu core (`install.sh` keeps
  the installed one), with a warning.
* **Every job has a timeout**, and runs of the same pull request or ref
  cancel the one in progress.

When the repositories become public, Actions minutes on standard runners
are free and unlimited (and the runners have 4 vCPUs): add `push:
branches: [main]` to `ci.yml` with a `test` job running `cargo test`
(the host tests without the ES reference build), and a nightly
`schedule:` to the release checks (with a gate that skips the run when
main did not move since the last successful one) so that the ARM groups,
the optional features and the heavy guards run every day rather than at
each release. The menu repository's `docs/ci.md` says the same for its
workflow.

## Release packaging

`scripts/package-release.sh` writes a reproducible tarball (sorted
members, owner 0, dates from `SOURCE_DATE_EPOCH`, default the last
commit's) with a `SHA256SUMS` inside and `<tarball>.sha256` next to it;
the binary's ELF machine is checked (ARM for MiSTer, AArch64 for the Pi).

* `scripts/package-release.sh mister <binary> <out.tar.gz> [misterstation-menu.rbf]`
  (`just package-mister`): the layout `resources/mister/install.sh`
  expects: `misterstation`, `resources/` (without `resources/mister/`),
  `mister/es_systems.cfg`, `mister/misterstation.sh`, `install.sh`, and
  the menu core when given (built on the PC from misterstation-menu, no
  Quartus in CI).
* `scripts/package-release.sh pi <binary> <out.tar.gz>` (`just
  package-pi`): `misterstation` and `resources/`.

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
  until their `exec` closes the descriptors (close-on-exec): a `flock`
  is released by unlocking before the close (the updater's run lock
  does), since closing one descriptor leaves the lock to the copies.
  The same holds for a socket a test expects closed, and a loaded
  machine delays threads and fake daemons: a test waiting for another
  thread, a socket or a child uses `test_support::wait_until(WAIT, ..)`
  (a 30 s deadline, polled every 2 ms), never a number of tries.
  A program a test writes and then runs (a script, a fake tool) is
  written with `test_support::write_by_child`: the copy of a descriptor
  the test opened for writing makes an `exec` of the file fail with
  `ETXTBSY` (the shell's exit code 126) until the other test's child
  execs; the helper writes the file from a child process, so no
  descriptor open for writing is left when it returns. Likewise, the
  `IN_CLOSE_WRITE` of a file the test wrote comes when the last copy of
  its descriptor closes, late: a file an inotify watch of the code under
  test sees (MiSTer's `CORENAME`, `Volume.dat`) is written with
  `write_by_child` too, or the test waits for the event.
* A port that must refuse connections is `test_support::refused_port()`,
  held for the test: a port freed after a bind can be given to the
  server of a parallel test, which then answers.
* A wait of the code under test made of timed steps (the MiSTer
  launcher's start timeouts) takes the step's wait as a parameter
  (`wait_restart_with`, `Launcher::launch_target_with`): the test counts
  the steps and plays the other side (Main reading the FIFO, restarting)
  at a given step, instead of racing a short timeout with sleeps.
* A check of a duration or of an algorithm's cost bounds it by the wall
  time the test measured around the operation, or counts the work (the
  subtitle parser's linearity test counts the bytes its searches read),
  rather than by a fixed time limit that a loaded machine or qemu
  exceeds.
* New process-wide state gets the same treatment: `assert_held` in its
  writers, `assert_read` in its readers when tests depend on its value,
  and a snapshot in `src/core/test_lock.rs`.

## Tests that skip

A test that cannot run on the machine (a tool, a device, a font missing)
calls `crate::test_support::skip(requirement, reason)` and returns. The
note goes straight to the stderr descriptor, which the test harness does
not capture, so every run shows `SKIPPED <test> [requirement]: reason`.
`MISTERSTATION_TESTS_REQUIRE` (comma-separated requirements, or `all`)
turns those skips into failures: the verification list sets
`dbus,7z,cjk` (packages `dbus-daemon`, `7zip`, `fonts-droid-fallback`),
`just verify-features` sets `all`.

| Requirement | Tests | Needs |
|---|---|---|
| `dbus` | the D-Bus and Bluetooth tests on a private bus | `dbus-daemon` |
| `7z` | the hasher's `.7z` test | `7z` and `7zr` |
| `cjk` | the CJK labels of the on-screen keyboard | `DroidSansFallbackFull.ttf` |
| `gl` | GL, GL screen effects, GL 1.4 / GLES 1.0 backends | an offscreen SDL display and GL context (Mesa, Xvfb) |
| `vulkan` | the Vulkan backend | a Vulkan loader and device (lavapipe) |
| `glslc` | the committed SPIR-V matches the shaders | `glslc` |
| `libvlc` | the libVLC player | libVLC and its plugins |
| `sdl-audio` | SDL audio | SDL's dummy audio driver |

The private `dbus-daemon` of the D-Bus tests gets 30 s to open its socket
(a deadline, not a number of polls: under load it can take seconds); an
installed daemon that never listens fails the test and is killed, it is
not a skip. Tests that need a file only the developer has (a real Linux
release: `MISTER_LINUX_RELEASE`; Downloader's checkout:
`DOWNLOADER_MISTER_DIR`) stay opt-in.

In test builds the log's console lines (`lvlN:` messages printed before
the log file is open, errors, everything with `--debug`) go through
`eprint!`, which the harness captures and shows with a failing test's
output only: written straight to the descriptor they made ~420 KB of
stderr per `cargo test` run, in which failures drowned.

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
* `write_by_child(path, contents, mode)`: a file written by a child
  process, for a script or fake tool the test runs, or a file an inotify
  watch sees (see "Tests and global state").
* `refused_port()`: a local TCP port bound without `listen`, refusing
  connections while the returned socket lives.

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
