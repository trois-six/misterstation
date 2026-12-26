---
type: Guide
title: Development
description: The development packages, feature flags, checks and their continuous integration, regression guards, release packaging, Raspberry Pi builds, performance measurements, test rules and contribution conventions of MiSTerStation.
tags: [misterstation, development, testing, conventions]
status: stable
sources:
  - { id: architecture, resource: /ARCHITECTURE.md, title: "Architecture and porting rules" }
  - { id: okf, resource: "https://github.com/GoogleCloudPlatform/knowledge-catalog/blob/a1a9aa5d954a24e75389cf54f73d9aefd8b824cb/okf/SPEC.md", title: "Open Knowledge Format v0.2" }
  - { id: conventional-commits, resource: "https://www.conventionalcommits.org/en/v1.0.0/", title: "Conventional Commits 1.0.0" }
  - { id: batocera-es, resource: "https://github.com/batocera-linux/batocera-emulationstation/commit/3370b74cf5f1ad36e9f9f707cd5b4c4999b9681c", title: "batocera-emulationstation at 3370b74c" }
---

# Development

> Part of the [MiSTerStation documentation](index.md).
> See also: [Architecture](ARCHITECTURE.md) · [Porting notes](porting/) · [Quickstart](quickstart.md)

# Environment

Debian packages:

```sh
sudo apt install just pkg-config cmake libsdl2-dev 7zip \
  qemu-user qemu-user-binfmt libc6-arm64-cross curl make llvm \
  libvlc-dev \
  libavcodec-dev libavformat-dev libavutil-dev libswscale-dev libswresample-dev \
  libcec-dev dbus-daemon glslc spirv-tools vulkan-validationlayers \
  libfreeimage-dev libfreetype-dev libcurl4-openssl-dev rapidjson-dev \
  libasound2-dev libgl1-mesa-dev fonts-droid-fallback xvfb ffmpeg
```

Then:

* Rust 1.93 or newer (`rust-version` in `Cargo.toml`), with `rustup target
  add armv7-unknown-linux-musleabihf aarch64-unknown-linux-gnu`;
* `cargo install cargo-zigbuild`, and zig from `pip install ziglang`,
  which provides `python-zig`.

## The Sinden light gun driver

MiSTerStation runs `sinden-driver` as a child process while a Sinden is
plugged ([Sinden notes](porting/sinden.md)). The driver's source is
private, but nothing here depends on it: every build has the Sinden
support, and the tests use a fake driver (`core::sinden::fake`).

To run with a real driver, put `sinden-driver` in `PATH`, or name it with
`MISTERSTATION_SINDEN_DRIVER` or the setting `SindenDriverPath`. On a
MiSTer the [updater](porting/mister-system-update.md) installs it;
`MISTERSTATION_SINDEN_DRIVER_LOCK` and
`MISTERSTATION_SINDEN_DRIVER_RELEASES` point the updater at a local copy
(a path or a `file://` URL).

## Bundled C sources

This C code is compiled from sources in the repository or in a crate,
never taken from the system:

* **FreeType** 2.13.2, in `third_party/freetype/`. Text layout depends on
  its exact glyph sizes, so the version is fixed and the fixes of its
  CVEs are applied as patches. The [reference ES](es-reference.md) is
  built with the same copy. The
  [README](../third_party/freetype/README.md) tells how to update it.
* **ring**'s C and assembly, for TLS.
* The **FFmpeg** shim (`src/core/video/ffmpeg_shim.c`, feature `ffmpeg`).
  FFmpeg itself comes from `scripts/build-ffmpeg.sh` or from the system.

# Feature flags

| Flag | Effect |
|---|---|
| `desktop` (default) | development window, software renderer |
| `music` (default) | MP3, Ogg Vorbis and FLAC music, in pure Rust; without it only WAV plays |
| `pdf` (default) | PDF manuals and magazines, in pure Rust; not in the DE10-Nano's build. Its fonts and color profiles have their own licenses (`LICENSES/hayro.txt`) |
| `sdl` | SDL2 window, input and audio, with the system's libSDL2 |
| `sdl-bundled` | SDL2 built from source and linked statically |
| `gl`, `gles` | OpenGL 2.1, OpenGL ES 2.0 renderer |
| `gl14`, `gles1` | OpenGL 1.4, OpenGL ES 1.0 renderer |
| `vulkan` | Vulkan renderer |
| `ffmpeg`, `vlc`, `omxplayer` | video players: FFmpeg, libVLC, the omxplayer program |
| `cec` | HDMI-CEC remotes, with the system's libCEC. libCEC is under the GPL, so a binary with `cec` is distributed under the GPL as a whole; no release has it |
| `cec-rpi` | `cec` and ES's steps for the old Raspberry Pi firmware |
| `mister-system` | the MiSTer system menus: network, Bluetooth, `MiSTer.ini`, information |
| `mister-linux-update` | `mister-system`, and the update of the Linux image and bootloader |
| `perf-stats` | [measurements](#measuring-performance) only |

The builds that are released:

| Build | Features |
|---|---|
| PC (`cargo build`) | the defaults, plus `sdl`, `gl`... as needed |
| DE10-Nano (`just build-mister`) | `--no-default-features --features mister-linux-update,music,ffmpeg` |
| Raspberry Pi, also on Batocera (`just build-pi`) | `--no-default-features --features gles,music,ffmpeg,pdf` |

## Where the licences come from

* `LICENSE`: MiSTerStation's own code (MIT).
* `LICENSES/`: what is in the repository or compiled from bundled sources:
  the ported code, fonts and data, FreeType, FFmpeg, musl, hayro's data.
  Each file names what it covers.
* The crates: `deny.toml` allows permissive licenses only (`just deny`).
  Their texts are collected for each release, see
  [Release packaging](#release-packaging).
* The menu core of the MiSTer tarball: GPL 2 or later, as the MiSTer menu
  it is a fork of (`LICENSES/menu-core.txt`).

# Checks

The checks are recipes of the `justfile` (`just` 1.40 or newer lists
them). The GitHub workflows run the same recipes.

| Recipe | What it runs |
|---|---|
| `just docs` | the documentation test, in about a second |
| `just ci` | the light checks of pull requests: rustfmt, unsafe allow-list, cargo-deny, guard baselines, clippy of the default build |
| `just check` | `docs` when only documentation changed since `origin/main`, else `verify` |
| `just verify` | the verification list, below |
| `just verify-host`, `verify-armv7`, `verify-aarch64` | one group of the list |
| `just es-reference` | builds the reference ES, once |
| `just test-tools` | the tests of the Python tools: video conversion, offline update, third-party notices, Downloader database |
| `just abi-fixture` | the descriptor format against the menu core's model |
| `just verify-features` | every optional feature: clippy and the library tests |
| `just msrv` | the build with the oldest supported Rust |
| `just deny` | licenses, advisories, banned and duplicate crates |
| `just guard`, `just guard-one NAME` | the [regression guards](#regression-guards) |
| `just fuzz TARGET [SECONDS]` | one [fuzz target](#fuzzing) |
| `just build-mister`, `just build-pi` | the release binaries |
| `just package-mister [RBF]`, `just package-pi`, `just ffmpeg-source`, `just mister-catalogue`, `just downloader-db` | the [release files](#release-packaging), in `dist/` |
| `just release [RBF]` | the whole release, as the release workflow does |

Every change passes `just verify`. It runs three groups in parallel:

* **host**: rustfmt; clippy of the default build, of a build without
  features and of the DE10-Nano's features; `cargo test`, with the
  [comparison to ES](es-reference.md) required and strict; `test-tools`;
* **armv7**: clippy, the tests under qemu-arm (`scripts/test-arm.sh`) and
  the release build for the DE10-Nano. These tests catch what differs on
  32 bits, with musl and on ARM;
* **aarch64**: the same for the Raspberry Pi (`scripts/test-aarch64.sh`,
  without `gles`, because qemu cannot load libSDL2).

Under qemu, a test that starts many processes can wait forever: qemu may
fork while another thread holds one of its own locks. Both ARM scripts run
the tests through `scripts/run-emulated-tests.py`, which kills a test
binary that prints nothing for five minutes and runs only its unfinished
tests again, at most four times. A test that fails is not run again, and a
deadlock of MiSTerStation's own comes back at each run and fails.

Every clippy run denies warnings. Each group has its own target directory,
because cargo locks it during a build; the logs are
`target/verify/<group>.log`. The first run builds FFmpeg for both ARM
targets. The ABI fixture is checked too when the menu core's repository is
at `../misterstation-menu` (or `MISTERSTATION_MENU_REPO`), else a
`SKIPPED` line says so.

A change to `docs/` or a markdown file only needs `just docs`.

The binary holds the commit it is built from, so each commit would
recompile everything. `MISTERSTATION_GIT_SHA` in the environment fixes it.
The justfile sets it to `verify`, and `just release` to the real commit.

## Continuous integration

The workflows run on GitHub's hosted runners, free for a public repository.
Pushes are checked locally with `just verify`, and **nothing runs on a push
to main**.

| Workflow | Trigger | Jobs | Runner minutes |
|---|---|---|---|
| `ci.yml` | pull request, or by hand | `just ci`; `just docs` alone when only documentation changed | 6, or 2 |
| `release.yml` | `v*` tag, or by hand | the verification list, optional features, oldest Rust, menu core, regression guards, packaging | about 325 |

* `just ci` must stay under 5 minutes. The test suite does not fit in it.
* The dependency cache is only saved by runs on main. Run `ci.yml` by hand
  on main after a change of `Cargo.lock` or of the toolchain; GitHub also
  drops a cache unused for 7 days.
* The guards run on four machines at once, one group each (the matrix of
  the `guard` job): the longest group decides how long a release takes. Its files go to a draft release, which
  is published by hand after a test on a board.
* The menu core comes from the latest release of misterstation-menu, or
  from the `menu_tag` input. If that repository is private, the secret
  `MENU_REPO_TOKEN` must give read access to it. A `v*` tag fails without
  the menu core.
* The `guard_skip` input leaves guards out of a run by hand (for example
  `insn,coverage`).

## Regression guards

Each guard measures something, compares it with a recorded baseline, and
fails when it got worse. Run `just guard` before a push, after `just
verify`.

| Guard | What it checks |
|---|---|
| `clippy-pedantic` | the number of warnings of each pedantic lint |
| `dead-code` | the items of the [dead code probe](#dead-code-probe): no new one |
| `alloc` | tests that must allocate nothing per frame, and the memory of the update check; no baseline |
| `idle` | the idle program on the test home: threads and open files exactly; wake-ups, CPU time and memory within 25 % |
| `insn` | ARMv7 instructions of one frame of each bench, under qemu-arm, within 1 % |
| `coverage` | lines, functions and regions covered by the tests; a failed test is run 3 more times, and one that then passes is reported as unstable |
| `fuzz` | 20 seconds of each fuzz target: no crash |
| `flaky` | the reruns of `coverage` alone; only with `just guard-one flaky` |

Cheap ones are in `just ci`: `just deny`, the unsafe allow-list
(`tests/unsafe_allowlist.rs`, the exact number of `unsafe` in each file) and
the format of the baselines (`just guard-check`).

With warm builds `just guard` takes about 15 minutes, and an hour the first
time. The guards run one after the other, because parallel builds need too
much memory. `just guard --skip insn,coverage` leaves some out. A guard is
skipped only when a tool is missing; `GUARD_REQUIRE=all` makes this a
failure.

**Tools**: Python 3.11, `rsync`, `xvfb`, the qemu and zig of the ARM builds,
`cargo install cargo-deny cargo-fuzz cargo-llvm-cov`, a nightly toolchain
for the fuzzing, and the pinned toolchain:

```sh
rustup toolchain install $(cat tools/guard/toolchain) --profile minimal \
  -c clippy,llvm-tools -t armv7-unknown-linux-musleabihf
```

The toolchain is pinned because lints, dead code analysis and generated
code change with the compiler. A baseline taken with another toolchain is
refused. To move to a newer one, change `tools/guard/toolchain` and refresh
every baseline in the same commit.

### Baselines

They are in `tools/guard/baselines/<guard>.json`, with the commit and the
toolchain they were taken with; `tools/guard/guard.py list` shows them.

* `just guard-one NAME --update [--note TEXT]` measures and writes one.
  Do it in the change that improves the value, so that the gain cannot be
  lost later.
* A worse baseline needs `--force`, and its reason in the commit message:
  for example a bench that now measures more.
* `insn` and `idle` depend on the machine and on the version of qemu. Take
  them on the machine that runs `just guard`.
* A new bench goes in `BENCHES` and a new allocation test in `ALLOC_TESTS`
  (`tools/guard/guard.py`); a new fuzz target in `fuzz/Cargo.toml` and
  `FUZZ_TARGETS`.

### Fuzzing

`fuzz/` is a separate cargo-fuzz crate. Its targets read what users write:

| Target | Input | What must hold |
|---|---|---|
| `gamelist` | a `gamelist.xml` | no panic |
| `es_systems`, `es_settings`, `es_input` | ES's configuration files | no panic; no command of `es_input.cfg` runs |
| `theme` | a theme file, in both dialects | no panic |
| `expand_command` | a launch command and a value | no panic; a command without `%` is not changed |
| `launch_command` | commands and hostile file names, run by four shells | a file name never runs anything; the program gets exactly the intended arguments, or the game is refused |
| `sevenz` | a `.7z` disc archive | no panic, less than 512 MB of memory |

```sh
just fuzz theme 600        # ten minutes
just fuzz launch_command 0 # until stopped
```

Everything is in `target/fuzz/`; a crash is saved in
`artifacts/<target>/`. Replay it with `cargo +nightly fuzz run --fuzz-dir
fuzz --target-dir target/fuzz/build TARGET FILE`, fix it, and add its input
as a unit test of the parser.

# Release packaging

`just package-mister [misterstation-menu.rbf]` and `just package-pi` write
the tarballs with `scripts/package-release.sh`. They are reproducible, and
each comes with its `.sha256`.

| Tarball | Content |
|---|---|
| MiSTer | `misterstation`, `resources/`, `mister/` (systems and launcher), `install.sh`, `tools/convert_videos.py`, the menu core when given |
| Raspberry Pi | `misterstation`, `resources/` |

Both hold `LICENSE`, `LICENSES/` and the notices of everything in the
binary (`THIRD-PARTY-NOTICES.txt` and the Rust library's), which
`tools/third-party-notices` writes without a network. Packaging fails
rather than ship an incomplete notice:

| Failure | What to do |
|---|---|
| a crate has no license file | add where its text comes from to `TEXT_SOURCES` in the generator |
| hayro has a new version | check the data it embeds, update `LICENSES/hayro.txt` |
| FreeType changed | update `LICENSES/FreeType.txt`: version, commit, patches, year |
| FFmpeg has a new series | collect its notices again in `LICENSES/FFmpeg.txt` |
| FFmpeg is built with GPL or non-free parts, or a feature has no notices (`cec`, `sdl-bundled`) | not allowed in a release |

`just test-tools` finds these problems before a release.

* **FFmpeg** is linked statically under the LGPL 2.1. `just ffmpeg-source`
  puts its exact source in `dist/`, and it is published with the tarballs.
* **The menu core** is a separate program under the GPL. A tarball that
  holds it also holds its license and the address of its source; give the
  tag or commit in `MENU_SOURCE`, or packaging fails.
* **`install_misterstation.sh`** is published as a file of its own: users
  run it from the MiSTer's Scripts menu
  ([installation guide](install-mister.md)).
* **The Downloader database**, for Update All and Downloader:
  `just downloader-db` (`tools/downloader-db`) writes
  `misterstation.json.zip`, the `downloader_misterstation.ini` that users
  copy to their card, and the `downloader-*` files the repository does not
  hold. All are release assets; the other files are fetched from the
  repository at the release's tag. Each file has its own entry: Downloader
  replaces it by a rename, which works while MiSTerStation runs, where a
  file of an archive is written over. Downloader runs nothing, so the
  launcher runs `mister/setup.sh`, which puts a new release's systems in
  place as `install.sh` does.

**The systems catalogue** of the MiSTer can be updated without a new
MiSTerStation ([how users get it](MISTER.md#systems-catalogue-updates)):

1. Change `resources/mister/es_systems.cfg` and add one to
   `catalogue-revision`. Raise `min-misterstation` when the file needs a
   newer program, and `catalogue-format` only when an older program would
   misread it.
2. Commit, then run `just mister-catalogue`. It tests the catalogue and
   writes `mister-catalogue-<revision>.cfg` and its `.sha256` in `dist/`.
3. Add both files to the latest published release with `gh release
   upload`. MiSTerStation takes the highest revision that has a `.sha256`;
   older files can stay.

# Raspberry Pi build (aarch64)

`scripts/build-aarch64.sh` builds for a Raspberry Pi 3, 4 or 5 with a
64-bit system, Raspberry Pi OS or Batocera. The result is one file,
`target/aarch64-unknown-linux-gnu/release/misterstation`, about 15 MiB.

* **glibc**: linked against 2.17, so that it runs on any newer system.
  `GLIBC=<version>` changes it.
* **SDL2**: the board's own `libSDL2-2.0.so.0` is loaded, 2.26 or newer. The
  build links with an empty copy made by `scripts/build-sdl2-stub.sh`,
  which also proves that no newer function is used.
* **FFmpeg**: static, because each system ships another version. The script
  builds it once in `target/ffmpeg/`.

## A headless Raspberry Pi test board

`scripts/rpi-sdcard.sh` prepares a Raspberry Pi OS Lite card (Trixie or
later) that needs no screen and no keyboard:

```sh
scripts/rpi-sdcard.sh --device /dev/sdX --image raspios-lite-arm64.img.xz \
    --user NAME --hostname misterpi --ssid SSID
ssh NAME@misterpi.local
```

* It sets the user, SSH with your key only (`--pubkey`), the host name, the
  Wi-Fi, and the time zone, keymap and country (`--timezone`, `--keymap`,
  `--country`; French by default).
* The Wi-Fi uses WPA2 only: the Pi 4's driver fails to join a network that
  offers both WPA2 and WPA3 when it tries WPA3.
* `--hdmi 1920x1080@60` turns the HDMI output on for a television that does
  not announce itself. Without it such a television shows no signal.
* It refuses a disk that is not removable, is larger than 256 GB or is in
  use, and asks before it erases. `--bootfs DIR` configures a card that is
  already written.

# Measuring performance

The budgets and the results are in [Performance](performance.md). This is
how to measure.

`scripts/profile-screens.sh` replays scenarios on a PC, under Xvfb, with
MiSTerStation and the reference ES. It needs `xvfb xdotool x11-apps
imagemagick`, and `strace`, `heaptrack`, `valgrind` or `bubblewrap` for the
tools and scenarios that use them.

```sh
scripts/profile-screens.sh list                        # the scenarios
scripts/profile-screens.sh --app both gamelist-detailed
scripts/profile-screens.sh --app ms --tool strace large-startup
# before and after a change
scripts/profile-screens.sh --label before --tool stats,callgrind idle gamelist-grid
scripts/profile-screens.sh --label after --tool stats,callgrind idle gamelist-grid
scripts/profile-screens.sh diff before after
```

| `--tool` | Gives, for each phase of a scenario |
|---|---|
| `stats` (default) | frames, CPU time, allocations, memory, pixels drawn |
| `strace` | files opened, examined and read, and those read twice |
| `heaptrack` | where memory is allocated |
| `callgrind` | instructions, by function |

The results are in `target/profile/<label>/summary.md`. `PROFILE_RES=WxH`
sets the resolution, `MS_BIN` names a binary already built, `MS_FEATURES`
adds features.

* Prove a gain with counts (instructions, allocations, pixels, system
  calls). Times vary too much from a run to the next.
* Xvfb has no refresh rate, so compare the CPU time of a frame, not the
  frames per second.
* ES draws with a GPU emulated by the CPU: its column shows the files and
  allocations of ES, not a speed to beat.
* On a PC with two kinds of cores, the instruction counter of `stats` is
  not reliable; use `callgrind`.

**On a board**, use a build with the `perf-stats` feature and set these
variables:

| Variable | Effect |
|---|---|
| `MISTERSTATION_PERF_LOG=FILE` | one line per frame: CPU time, allocations, pixels... (a TSV whose first line names the columns) |
| `MISTERSTATION_PERF_TIMERS=1` | adds the time of each kind of drawing |
| `MISTERSTATION_PERF_DUMP=N` | logs the draw commands of every Nth frame |
| `MISTERSTATION_PERF_CENSUS=FILE` | records every frame's commands, for `tools/layer-census/layer_census.py` |

Other `MISTERSTATION_PERF_*` variables force one path of the renderer; they
are described where the code reads them.

A test on the board is needed for a change to a pixel loop: instruction
counts do not see the memory.

# Tests

## Tests and global state

Tests run in parallel, one thread each. Most of ES's global objects belong
to a thread here, so tests do not see each other's. A few belong to the
whole process: the settings, the home and program paths, the power saver,
the quit request, the log, the audio device and volume, the MAME names, the
kind of installation, the event queue and the game drives.

* A test that uses this state first takes the lock: `let _lock =
  crate::core::test_lock::lock();`. The common fixtures do it. It can be
  taken twice.
* In test builds, using this state without the lock panics and names the
  state. An unguarded test therefore always fails, instead of failing at
  random. Release builds have no such check.
* The state is restored when the test's thread ends.
* New state of this kind gets `assert_held` where it is written,
  `assert_read` where it is read, and a copy in `src/core/test_lock.rs`.

Tests must also pass on a loaded machine and under qemu:

* Wait for another thread, a socket or a child process with
  `test_support::wait_until(WAIT, ..)`, never with a number of tries.
* Do not check that something takes less than a fixed time. Count the work,
  or compare with the time measured around it.
* When the code under test waits in steps, make the wait a parameter, so
  that the test plays each step.
* Write a script that the test then runs with
  `test_support::write_by_child`. Child processes of parallel tests can
  inherit the open file, and running it would fail (`ETXTBSY`). The same
  goes for a file that inotify watches, and a file lock must be released
  before the file is closed.
* For a port that refuses connections, use `test_support::refused_port()`:
  a port that was only freed can be taken by another test.
* A refresh event (`power_saver::push_refresh_event`) goes to the test that
  holds the lock, whoever sent it. Loop until your own condition is true.

## Tests that skip

A test that needs something the machine does not have calls
`crate::test_support::skip(requirement, reason)` and returns. The run shows
`SKIPPED <test> [requirement]: reason`. `MISTERSTATION_TESTS_REQUIRE` (a
list, or `all`) turns these skips into failures: `just verify` requires
`dbus,7z,cjk`, and `just verify-features` requires `all`.

| Requirement | Tests | Needs |
|---|---|---|
| `dbus` | D-Bus and Bluetooth, on a private bus | `dbus-daemon` |
| `7z` | 7z archives | `7z` and `7zr` |
| `cjk` | Asian labels of the on-screen keyboard | `DroidSansFallbackFull.ttf` |
| `gl` | the OpenGL renderers | a GL context (Mesa, Xvfb) |
| `vulkan` | the Vulkan renderer | a Vulkan device (lavapipe) |
| `glslc` | the compiled shaders match their sources | `glslc` |
| `libvlc` | the libVLC player | libVLC and its plugins |
| `sdl-audio` | SDL audio | SDL's dummy audio driver |
| `ffmpeg` | the video conversion tool | `ffmpeg` and `ffprobe` |

Two tests read a file that only a developer has, and run when it is named:
`MISTER_LINUX_RELEASE` (a Linux release archive) and
`DOWNLOADER_MISTER_DIR` (a checkout of Downloader).

## Test helpers

`src/test_support.rs` holds what several areas share; the rest is in the
`test_util` module of each area.

* `TempHome::new()`: takes the lock and makes a temporary home.
* `set_gamelist_settings()`: the settings that the game list tests share.
* `fixture_path`, `fixture_string`, `fixture_bytes`: files of
  `tests/fixtures/`.
* `geometry(rotate)`, `small_geometry(rotate)`: screens for the renderer
  tests.
* `pump_until(done)`, `run_posted_until(done)`: run the window, or the
  functions sent to the UI thread, until a condition is true.

Code that only tests use is marked `#[cfg(test)]`, so that the released
binaries do not hold it.

## Dead code probe

The crate is a library, so rustc does not report its unused public items.
`scripts/dead-code-probe.sh` does: it checks a copy of the crate built as a
program, for each released build, and lists what none of them uses.
`--optional` adds the optional features.

* No tag: the item is dead, delete it. But first look for its name in
  `tests/*.rs`, which the probe does not see.
* `[tests]`: only tests use it, mark it `#[cfg(test)]`.
* `[feature]`: move it behind that feature.

Some items stay on purpose: complete lists that mirror an external
interface (SDL keys, pugixml, libCEC, ES's enumerations), and an `is_empty`
that clippy wants beside a `len`.

# Porting rules

What can be observed is the same as in ES, and the bugs of ES are fixed. The
rules, and how ES's C++ maps to Rust, are in
[Architecture](ARCHITECTURE.md)[^architecture]. Each area has its notes in
[`porting/`](porting/).

The changes of batocera-emulationstation were reviewed up to commit
`3370b74c`[^batocera-es]; the features taken from it are in
[Features](features.md).

# Conventions

* Code, comments, documentation and commit messages are in English.
* Commits follow Conventional Commits[^conventional-commits]:
  `<type>(<scope>): <description>`.
* `docs/` follows the Open Knowledge Format[^okf]: each document starts
  with a frontmatter that has a `type`, and links are relative to the file.
  There are no dates and no log, git has the history. `just docs` checks
  this and every link.

[^architecture]: Architecture and porting rules
[^okf]: Open Knowledge Format v0.2
[^conventional-commits]: Conventional Commits 1.0.0
[^batocera-es]: batocera-emulationstation at 3370b74c
