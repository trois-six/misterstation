---
type: Guide
title: Development — Environment, Checks and Conventions
description: The development packages, feature flags, verification commands, ARM builds (DE10-Nano, Raspberry Pi) and test runs, and contribution conventions of MiSTerStation.
tags: [misterstation, development, testing, conventions]
status: stable
generated: { by: claude-code/claude-opus-5-6, at: 2026-12-25T13:30:00Z }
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
  libasound2-dev libgl1-mesa-dev fonts-droid-fallback xvfb ffmpeg
```

Plus Rust 1.93 or newer (the `rust-version` of `Cargo.toml`: the
oldest release the pinned dependencies build with) with the ARM targets
(`rustup target add armv7-unknown-linux-musleabihf
aarch64-unknown-linux-gnu`), `cargo install cargo-zigbuild` and zig (`pip
install ziglang`, which provides `python-zig`).

## The Sinden light gun driver

The Sinden light gun is driven by the `sinden-driver` **program**, which
MiSTerStation runs as a child process while a Sinden is plugged
([Sinden notes](porting/sinden.md)). MiSTerStation does not link it and
has no private dependency: every build, clippy run and test works
without access to the driver's (private) repository, and every build has
the Sinden support.

* To run with a real driver during development, put `sinden-driver` in
  `PATH`, or name it with `MISTERSTATION_SINDEN_DRIVER=/path/to/it` (or
  the setting `SindenDriverPath`). On a MiSTer it is
  `/media/fat/misterstation/sinden-driver`, which the updater installs
  from sinden-ui's releases ([updater notes](porting/mister-system-update.md),
  "The Sinden driver"); `MISTERSTATION_SINDEN_DRIVER_LOCK` and
  `MISTERSTATION_SINDEN_DRIVER_RELEASES` point the updater at a local
  copy (a path or a `file://` URL), e.g. a release not published yet on
  the public `trois-six/sinden-ui`. The driver needs no kernel module:
  since its 0.4.0 it captures the gun's camera over usbfs, on any kernel
  ([Sinden notes](porting/sinden.md), "No camera modules any more").
* The tests use a fake driver (`core::sinden::fake`: the test binary run
  again, speaking the control API), so no driver is needed to test.

## Bundled C sources

C code compiled into every build from sources in the repository or in a
crate, never from the system:

* **FreeType**, vendored in `third_party/freetype/`: a path dependency
  (`misterstation-freetype-sys`, `freetype_sys` in the code) whose
  `build.rs` compiles `freetype2/` with `cc` into a static library, with
  the Rust declarations of the few functions `resources/font/ft.rs`
  calls. It is the tree the former `freetype-sys-nopng` 0.24.0 crate
  bundled as "2.13.2" (FreeType's git at 37cefe33, 2.13.2 plus 173
  commits), with the same configuration and file list, so glyph bitmaps
  and metrics are unchanged; `scripts/build-es-reference.sh` builds the
  reference ES against the same directory. The fixes of the CVEs that
  reach it are backported as separate patches, already applied
  (`third_party/freetype/patches/`): CVE-2026-23865 (an MVAR, HVAR or
  VVAR item variation store overflowing, upstream
  [fc85a255](https://gitlab.freedesktop.org/freetype/freetype/-/commit/fc85a255849229c024c8e65f536fe1875d84841c))
  and CVE-2026-95512 (CID fonts with overlapping subroutines, upstream
  [f3ca71c9](https://gitlab.freedesktop.org/freetype/freetype/-/commit/f3ca71c9900fe860849b3163a6e2c1e765b291d9));
  CVE-2026-50811 does not affect this FreeType (its bug came with 2.14.0).
  The [vendored FreeType's README](../third_party/freetype/README.md)
  gives the layout, the configuration, the checks made and how to update
  it or add a fix; the licence and the FreeType Project's credit are in
  `LICENSES/FreeType.txt` and the README's credits.
* **ring**'s BoringSSL-derived C and assembly (TLS for the scrapers),
  built by the `ring` crate.
* The FFmpeg shim (`src/core/video/ffmpeg_shim.c`, feature `ffmpeg`),
  built by the root `build.rs`; FFmpeg itself comes from
  `scripts/build-ffmpeg.sh` or the system.

# 2. Feature flags

| Flag | Effect |
|---|---|
| `desktop` (default) | Development window, software renderer |
| `music` (default) | MP3, Ogg Vorbis and FLAC background music decoders (pure Rust); without it only WAV plays |
| `pdf` (default) | PDF manuals and magazines in the image viewer, QUICK ACCESS's VIEW USER MANUAL (hayro, pure Rust, rendered in memory); the PC (default) and Raspberry Pi builds, never the DE10-Nano's (owner's decision). hayro embeds the Foxit standard fonts (BSD-3-Clause, from PDFium), Adobe's CMaps (BSD-3-Clause) and ICC profiles (CC0) inside crates declared MIT / Apache-2.0: their notices are `LICENSES/hayro.txt`, added to those crates' entries of the third-party notices and shipped in the tarballs of builds with `pdf` (checked for the hayro versions it names: an update must check them again) |
| `sdl` | SDL2 window, input and audio, linked to the system libSDL2 |
| `sdl-bundled` | SDL2 built from source and linked statically |
| `gl` / `gles` | OpenGL 2.1 / OpenGL ES 2.0 renderer |
| `cec` | HDMI-CEC remotes through the system libCEC. libCEC is GPL-2.0-or-later: a binary built with `cec` is distributed under the GPL 2.0 or later as a whole (MiSTerStation's MIT code allows it, its source is public); no release tarball enables it, and the notices generator refuses it |
| `cec-rpi` | `cec` plus ES's legacy Raspberry Pi firmware steps (the same GPL consequence) |
| `vlc` / `omxplayer` / `ffmpeg` | Video players: libVLC, omxplayer subprocess, FFmpeg software decoding (static FFmpeg for ARM: `scripts/build-ffmpeg.sh`) |
| `gl14` / `gles1` | Fixed-function OpenGL 1.4 / OpenGL ES 1.0 renderers |
| `vulkan` | Vulkan renderer |
| `mister-system` | Native MiSTer Linux system menus (network, Bluetooth, INI, information...) |
| `mister-linux-update` | `mister-system` plus the Linux image and bootloader update (pure-Rust 7z) |
| `perf-stats` | Measurement harness only: counting allocator and per-frame log (`MISTERSTATION_PERF_LOG`; `MISTERSTATION_PERF_TIMERS` adds the software renderer's timers, `MISTERSTATION_PERF_DUMP=n` logs every n-th frame's draw commands; `MISTERSTATION_PERF_CENSUS=path` records every presented frame's whole display list for the [layer census](research/mister-fpga-layered-composition.md)), see [the performance baseline](research/performance-baseline.md) |

The feature sets of the builds that ship:

| Build | Features |
|---|---|
| PC (`cargo build`, the ES replacement and the development window) | the defaults: `desktop`, `music`, `pdf` (plus `sdl`, `gl`... as the distribution needs) |
| DE10-Nano (`just build-mister`) | `--no-default-features --features mister-linux-update,music,ffmpeg` (no PDF: CBZ and picture manuals) |
| Raspberry Pi, Batocera on Pi (`just build-pi`) | `--no-default-features --features gles,music,ffmpeg,pdf`; its tests under qemu-aarch64 without `gles` |

## Where the licences come from

* `LICENSE`: MiSTerStation's own code (MIT).
* `LICENSES/`: the texts of what is in the repository or linked from
  bundled sources: the ported code (EmulationStation and the data and art
  copied from its `resources/`, pugixml, nanosvg, SDL2, chd-rs), the
  fonts and data in `resources/` (each file names the resources it
  covers), Batocera's data and catalogs, FreeType (the FTL credit, its BDF,
  PCF and zlib parts), FFmpeg (its `LICENSE.md`, the notices of the
  non-LGPL files `scripts/build-ffmpeg.sh` compiles, the LGPL 2.1), musl
  and the data hayro embeds (`pdf` feature: fonts, CMaps, ICC profiles).
* The crates: `deny.toml` allows permissive licences only (`just deny`);
  their texts are collected from the cargo registry for each release
  binary by `tools/third-party-notices/third_party_notices.py`, with the
  Rust standard library's `COPYRIGHT-library.html` from the toolchain
  (below, "Release packaging").
* The menu core (`misterstation-menu.rbf`, MiSTer tarball): GPL-2.0 or
  later, as the MiSTer menu it is a fork of (`LICENSES/menu-core.txt`,
  see "Release packaging").

# 3. Checks

The checks are recipes of the `justfile` at the root (`just` lists them;
Debian package `just`, 1.40 or newer). The GitHub workflows call the same
recipes, so a local run and a CI run check the same things.

| Recipe | What it runs |
|---|---|
| `just docs` | the documentation test (`tests/okf_docs.rs`, built with rustc alone: about a second, no crate build) |
| `just ci` | the light CI of pull requests: rustfmt, the unsafe allow-list, cargo-deny, the guard baselines' format, clippy of the default build |
| `just check` | `docs` when only `docs/` and markdown files changed since `origin/main`, `verify` otherwise |
| `just verify` | the verification list below, as three parallel groups |
| `just verify-host`, `just verify-armv7`, `just verify-aarch64` | one group each |
| `just test-tools` | the tests of the shipped Python tools, `tools/convert-videos` and `tools/offline-update`, and of the third-party notices generator, `tools/third-party-notices` (part of `verify-host`) |
| `just abi-fixture` | the compositor ABI fixture against misterstation-menu's model |
| `just verify-features` | every optional feature: clippy and the library tests (before a release) |
| `just msrv` | `cargo check --all-targets` with Cargo.toml's `rust-version` (before a release) |
| `just build-mister`, `just build-pi` | the release binaries |
| `just package-mister [rbf]`, `just package-pi` | the release tarballs in `dist/` (below) |
| `just ffmpeg-source` | the pinned FFmpeg source tarball and its `.sha256` in `dist/`, a release asset (below) |
| `just release [rbf]` | all of the above, as the release workflow |
| `just deny` | cargo-deny (`deny.toml`): licenses, advisories, banned and duplicate crates, sources |
| `just guard [--skip G,...]` | the heavy regression guards, summed up (below, "Regression guards"); `just guard-one NAME [--update]` one of them |
| `just guard-check` | the guard baselines are well formed |
| `just fuzz TARGET [SECONDS]` | one fuzz target (`fuzz/`, nightly cargo-fuzz) |

Every change passes the verification list (`just verify`):

```sh
# host: just verify-host
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo clippy --all-targets --no-default-features -- -D warnings
cargo clippy --all-targets --no-default-features --features mister-linux-update,music -- -D warnings
ES_REFERENCE_STRICT=1 ES_REFERENCE_REQUIRED=1 MISTERSTATION_TESTS_REQUIRE=dbus,7z,cjk cargo test
MISTERSTATION_TESTS_REQUIRE=ffmpeg python3 -m unittest discover -s tools/convert-videos -t tools/convert-videos
python3 -m unittest discover -s tools/offline-update -t tools/offline-update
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
  --no-default-features --features gles,music,ffmpeg,pdf -- -D warnings
scripts/test-aarch64.sh --features music,ffmpeg,pdf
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
| `ci.yml` | pull request | `changes` (paths filter), `docs` (`just docs`), `light` (`just ci`, the cheap guards included) | code change: 1 + 1 + 4 = **6**; documentation only: **2** |
| `ci.yml` | by hand on main | the same, saving the dependency cache pull requests restore | ~10 (dependencies cold) |
| `release.yml` | `v*` tag, or by hand | `host` (ES reference build, `just verify-host`), `armv7` (`just verify-armv7`, `just build-mister`), `aarch64` (`just verify-aarch64`, `just build-pi`), `features` (`just verify-features` under Xvfb), `msrv`, `menu` (menu core download, `just abi-fixture`), `guard` (`just guard`), `package` (toolchain and crates for the notices, tarballs, FFmpeg source, draft release) | ~55 + 60 + 50 + 35 + 12 + 1 + 110 + 3 = **~326** |

Expected month for misterstation, with 30 pull requests (one run each on
average, a third of them documentation only), 2 manual cache runs and
2-4 releases:

| | Runs | Minutes |
|---|---|---|
| pull requests, code | 20 | 120 |
| pull requests, documentation only | 10 | 20 |
| manual cache runs | 2 | 20 |
| releases | 2-4 | 620-1,240 |
| **misterstation** | | **780-1,400** |
| misterstation-menu (its `docs/ci.md`) | | ~135 |
| **both repositories** | | **~900-1,550** |

That keeps 20-55 % of the quota free for re-runs and extra releases. A
release is the expensive unit (about 325 minutes, a third of it the
regression guards): more than five in a month is what would reach the
quota. A run by hand can leave guards out (`guard_skip` input, e.g.
`insn,coverage`: about 55 minutes less), which the integrator ran
locally anyway.

* **The light CI stays under 5 minutes of wall time, the cheap guards
  included**: `just ci` is rustfmt (the crate and `fuzz/`), the unsafe
  allow-list, cargo-deny (a prebuilt binary installed in a few seconds,
  about 3 s to run with the advisory database fetch), the guard
  baselines' format (Python, under a second) and clippy of every target
  of the default build (type-checked, nothing linked): the guards take
  well under the minute kept for them. Measured on the development PC limited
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
  time about an hour, the `guard` job two), plus every optional feature,
  the MSRV, the heavy regression guards and the packaging; the tarballs are attached to a draft release, published by
  hand after a board test.
* **Docs-only changes** run `just docs` alone (the `changes` job's paths
  filter: everything but `docs/**` and `**/*.md`). A release always runs
  everything: it ships binaries.
* **The menu core** comes from misterstation-menu's latest release (or
  the `menu_tag` input), whose tag the ABI fixture is checked against.
  While that repository is private, the secret `MENU_REPO_TOKEN`, a
  fine-grained token with "Contents: read" on it, is needed; once public,
  the workflow's own token is enough. On a `v*` tag, a menu core that
  cannot be read fails the release; a run by hand goes on without it, with
  a warning.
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

## Regression guards

Ratchets: each guard measures something, compares it with its baseline
and fails when it got worse; when it got better it says so, and the
baseline is lowered (or, for a floor, raised) by hand. The owner's
decision of 2026-11-20: the cheap guards run in the light CI of pull
requests, the heavy ones locally (`just guard`, which the integrator runs
before a push, after `just verify`) and in the release workflow.

| Guard | Where | What it checks | Runtime (dev PC, warm) |
|---|---|---|---|
| `just deny` (`deny.toml`) | `just ci` | cargo-deny on every feature and the three targets: licenses compatible with the MIT binary (permissive only), RustSec advisories (unmaintained and yanked too; `chrono`'s unmaintained notice ignored with its reason), OpenSSL and `native-tls` banned (TLS is rustls and ring), duplicate crates as warnings (the small ones that cannot be unified skipped, so the warnings name the heavy ones), crates.io as the only source | ~2 s (+ the advisory database fetch) |
| unsafe allow-list (`tests/unsafe_allowlist.rs`) | `just ci` | each listed file's `unsafe` count: above fails (new unsafe), below fails until the number is lowered (see CLAUDE.md, "Unsafe code"); it was already a per-file ratchet, so no baseline file | ~1 s |
| `just guard-check` | `just ci` | the baseline files below are well formed | < 1 s |
| `clippy-pedantic` | `just guard` | the warnings of clippy's pedantic group on every target of the default build, counted per lint: a lint's count may not rise, a new lint fails; `doc_markdown` takes the proper names listed in `clippy.toml` (`doc-valid-idents`: MiSTer, Main_MiSTer, RetroPie, FFmpeg...) as words, not as code wanting backticks | 1 min warm, 2.5 min with its build (11,091 warnings, 75 lints on integration/2026-11-21; 9,804 once `clippy.toml` named the proper names, `doc_markdown` down from 1,391 to 107) |
| `dead-code` | `just guard` | the items `scripts/dead-code-probe.sh` reports (below), by file, kind, name and tags (lines left out, so an edit above an item moves nothing): a new dead item fails | 2.5 min (155 items on integration/2026-11-21) |
| `alloc` | `just guard` | the per-frame allocation tests and the check for updates' peak heap (`check_peak_heap_is_bounded`) (`ALLOC_TESTS`, or `GUARD_ALLOC_TESTS`: `animated_frames_allocate_nothing`), feature `perf-stats`, each test run alone (the counting allocator counts every thread): pass or fail, no baseline; skipped while none is in the tree (not a missing tool: `GUARD_REQUIRE` leaves that skip alone) | 5 min with its build, seconds warm (passes on integration/2026-11-21) |
| `idle` | `just guard` | free when unused (CLAUDE.md): the default binary idle on the reference fixture home under Xvfb (whose settings turn the overlays that depend on the machine off: clock, network, battery and the brightness box), measured after 8 s for 5 s: threads and open descriptors (exact), wakeups (context switches) per second, CPU time per second and resident memory (25 %, measured again once before failing; only shown on a CI runner, whose machine is not the baseline's) | 30 s (build warm), 3 min with it; on integration/2026-11-21 3 threads, 7 descriptors, about 540 wakeups per second (the main loop's frames), 18 ms of CPU per second, 31 MB |
| `insn` | `just guard` | ARMv7 instructions of one frame of each bench test under qemu-arm (`BENCHES` in `tools/guard/guard.py`: the run with `BENCH_N=1` minus the run with `BENCH_N=0`; `copy_from`, whose frame is small next to its setup's run-to-run noise, over ten frames: `BENCH_N=10` minus `BENCH_N=0`, divided by ten), counted from qemu's `-d in_asm,exec,nochain` log; the release test binary of `armv7-unknown-linux-musleabihf` with `mister-linux-update,music`; 1 % tolerance and 1,000 instructions of slack (3 % for `video_update/argb`, whose count moves by up to 2 % with the layout of code it does not use: `key_tolerance`, owner's decision of 2026-11-28); a bench the baseline does not have yet (`half/batocera slide` and `half/art-book slide` until the integrator's next `--update`; the two new ones warm up with one pass through their slide, the half-size buffer and the textures' alpha runs built once, `half/carbon slide` keeps its first frame) is reported as new, not as a regression (two builds of the same code differ by up to 0.5 %, two runs of the same binary by up to ~2,000 instructions: `copy_from`'s 7,125 came out 7,270 on the same commit). Its build adds `-C target-feature=+neon` to the target's flags of `.cargo/config.toml`: rustc 1.97 does not enable NEON for the inline assembly of a *test* build from `target-cpu=cortex-a9` alone (the NEON kernels of `software/simd.rs` fail to assemble there; binaries are fine), and the code generated is the same | 13 min with its armv7 release test build on 4 cores, about 3 min for the ten counts; baselines taken on the integrator's machine, e.g. `spans/game list` 11.2 M instructions per frame; a seed taken in a cloud container (qemu 8.2) counted 5 to 10 times fewer, so counts compare only from the same qemu and machine |
| `coverage` | `just guard` | the test suite under cargo-llvm-cov (as `just test-host` runs it: ES reference strict and required, no tool-related skip), line, function and region coverage, each a floor (0.3 % tolerance); a failed test is rerun 3 times (`--reruns`): one that passes is a flake, listed in `target/guard/flaky.txt` and in the summary, one that never passes fails the guard; what earlier runs left is removed first (`cargo llvm-cov clean --workspace`): programs renamed by a dependency change were measured twice | 6.5 min with its instrumented build warm on 4 cores (3,090 tests; lines 90.46 %, functions 90.37 %, regions 90.77 % on integration/2026-11-21) |
| `flaky` | `just guard-one flaky` | the same reruns on a plain `cargo test` (not in `just guard`: `coverage` does it) | the test suite |
| `fuzz` | `just guard` | a 20 s run of each fuzz target (below, `--seconds`), the corpus kept between runs: no crash | 21 s per target, 2.6 min for the first seven (the first build of the targets: 6 min on 4 cores; `sevenz` builds the crate again with its feature) |

The whole `just guard` took 11 min warm on a 4-core development
container (2026-11-21: clippy pedantic 1 s, dead code 98 s, alloc 1 s,
idle 16 s, insn 206 s, coverage 197 s, fuzz 152 s); the first run, with
every build cold, about an hour.

`tools/guard/guard.py` holds them (Python 3.11 or newer, standard library only;
`just guard-one NAME [options]` runs one, `just guard` all of them with
a summary, `just guard --skip insn,coverage` leaves some out, `tools/guard/guard.py list` shows the baselines). Each guard ends with one line
`guard NAME: ok|FAILED|SKIPPED (detail, time)`. A guard skips only for a
missing tool and says which (or, `alloc`, while its test is not in the
tree); `GUARD_REQUIRE=all` (or a list of guards)
makes those skips failures, as the release workflow does. Every build of
a guard has its own target directory under `target/guard/` (the `idle`
binary is the default one of `target/`, the dead code probe's
`target/dead-code-probe`, the coverage build cargo-llvm-cov's
`target/llvm-cov-target`, the fuzz builds `target/fuzz/build`), so a guard
never invalidates the verification's builds; they run one after the
other (parallel builds made the session's memory run out).

**Pinned toolchain.** The measures depend on the compiler: clippy's
lints come and go between releases (the same tree gave hundreds of
pedantic warnings apart on two stable releases), rustc's dead code
analysis changes, and the instructions of a bench are the code generator's.
So every guard but `fuzz` (nightly) builds with the toolchain written in
`tools/guard/toolchain` (`RUSTUP_TOOLCHAIN`), each baseline records the
`rustc -V` it was taken with (`taken.toolchain`), and a guard whose
baseline was taken with another toolchain fails without comparing
("baseline of another toolchain"). Moving to a newer toolchain is one
commit: the new version in `tools/guard/toolchain` and every baseline
refreshed with it (`--update --force`, below). Install it with `rustup
toolchain install $(cat tools/guard/toolchain) --profile minimal -c
clippy,llvm-tools -t armv7-unknown-linux-musleabihf`; the guards skip
(fail under `GUARD_REQUIRE`) without it.

Tools: Python 3, the pinned toolchain (above), `rsync` (dead code probe), `xvfb` (idle), the nightly
toolchain and `cargo install cargo-fuzz` (fuzz), `cargo install
cargo-llvm-cov` with `rustup component add llvm-tools` (coverage),
qemu-user, cargo-zigbuild, zig and the `armv7-unknown-linux-musleabihf`
target (insn), `cargo install cargo-deny` (or a prebuilt binary).

### Baselines

`tools/guard/baselines/<guard>.json`, one file per guard:

```json
{
 "guard": "insn",
 "format": 1,
 "direction": "down",
 "tolerance": 0.01,
 "unit": "ARMv7 instructions per frame",
 "taken": { "commit": "1a2b3c4d", "at": "2026-11-20T22:00:00Z",
            "toolchain": "rustc 1.97.0 (2d8144b78 2026-07-07)", "note": "..." },
 "values": { "spans/game list": 11310000, "static_frame": 493200 }
}
```

`direction` is `down` (lower is better: a key missing from the baseline
counts as 0, so a new lint or dead item fails) or `up` (a floor:
coverage); `tolerance` is relative. `taken` says where the values come
from (`-dirty`: an uncommitted tree) and the toolchain they were measured
with.

* **Refreshing**: `just guard-one NAME --update [--note TEXT]` measures
  and writes the file. It refuses a worse baseline: `--force` writes one
  anyway, an owner's decision said in the commit message (for example a
  bench that measures more work by design, a feature that needs a thread
  while idle). A guard that reports improvements keeps passing; lower
  its baseline in the change that made them (`--update`), so the gain
  cannot be lost later.
* **Seeded from integration/2026-11-21** (e3a73046, the guards' commits
  rebased on it) on 2026-11-21 with rustc 1.97.0, for the guards with a
  baseline (`clippy-pedantic`, `dead-code`, `idle`, `insn`, `coverage`).
  The owner's plan is to take them again from the final state of the
  performance wave: on the merged main, with the pinned toolchain
  installed, run `just guard --update --force --skip fuzz --note "end of
  the performance wave"` (every guard measured and written in one run;
  `just guard-one NAME --update --force` for one), check the values
  (`git diff tools/guard/baselines`) and commit the files in one
  `test(guard): ...` commit. `idle`'s rates are the measuring machine's:
  take that baseline on the machine that runs `just guard` before
  pushes.
* **Adding a measure**: a new bench goes into `BENCHES` (`insn`), a new
  allocation test into `ALLOC_TESTS`, a new fuzz target into
  `fuzz/Cargo.toml` and `FUZZ_TARGETS`; then `--update` (a new key is not
  a regression for `insn`, it is reported until written).

### Fuzzing

`fuzz/` is a cargo-fuzz crate (libFuzzer, nightly) and a workspace of its
own: the root's builds, tests and clippy never build it. Its targets feed
the parsers that read user files, through the files they read, and the
launch command's expansion:

| Target | Input | Invariant |
|---|---|---|
| `gamelist` | a system's `gamelist.xml` (ROM folder with a few games, a subfolder, a hidden file) | the system loads without a panic |
| `es_systems` | `~/.emulationstation/es_systems.cfg` (and its overlays) | read without a panic, no system created |
| `es_settings` | `~/.emulationstation/es_settings.cfg` | loaded, read and saved without a panic |
| `es_input` | the user's `es_input.cfg` | every `<inputConfig>` looked up and loaded without a panic; `<inputAction>` commands never run |
| `theme` | a theme file next to the reference harness's theme fixtures (`<include>` targets) | loaded with the strict parser, `auto` and MiSTer's `auto` without a panic |
| `expand_command` | a template, a NUL, a value | no panic; a template without `%` comes out as written and is never refused (SEC-7 refuses games, never templates); a refused expansion is an empty command; an empty template stays empty; the startup game's expansion of the result at boot (the value as a pad's name) too |
| `launch_command` | generated (`arbitrary`): the shipped placeholder forms with a value, or templates of commands whose name is never a placeholder, made of the accepted grammar's constructs and refused ones, with values made to break out of quotes | through `sh`, `dash`, `bash` and busybox `sh` (`FUZZ_SHELLS`), with an empty environment and `touch` alone in `PATH`: no value runs `touch ran` (a refused game is an empty command); where ES's text is one argument per value (bare `%ROM%`, `%GAMENAME%`, `%SYSTEMNAME%`, `%STATE_FILE%`, `%STATE_ARGS%`) or split at its blanks (raw `%ROM_RAW%`, `%BASENAME%`: ES quirk), a launched game gives the program exactly those arguments (inside the template's quotes ES's backslashes stay: ES quirk, only the first invariant) |
| `sevenz` | a `.7z` disc archive of the PSX system (feature `sevenz` of the fuzz crate: the crate's `mister-linux-update`, which links the 7z reader); seeds made by `7z` when installed | listed and checked by `mister::unpack::classify` without a panic, within a 512 MB RSS limit (the header checks bound what the reader allocates: a 128 MiB dictionary, a 16 MiB header) |

Two entry points exist only in `--cfg fuzzing` builds (cargo-fuzz sets
it; `build.rs` declares it): `file_data::fuzz_expand_launch_command`
(each placeholder given as `launch_command_in` gives it, the SEC-7 grid
test's mapping, the `Expansion` returned) and `input_manager::fuzz_load_input_configs` (the private
`es_input.cfg` lookup); the other targets use the public API.

```sh
just fuzz theme 600        # scripts/fuzz.sh: ten minutes on one target
just fuzz launch_command 0 # until stopped
```

The seeds are the repository's files of each kind (fixtures, shipped
`es_systems.cfg`, the SEC-7 grid's templates), copied to
`target/fuzz/seeds/`; the corpus grows in `target/fuzz/corpus/<target>`;
a crash is saved in `target/fuzz/artifacts/<target>/` and replayed with
`cargo +nightly fuzz run --fuzz-dir fuzz --target-dir target/fuzz/build
TARGET FILE`. The dictionaries are `fuzz/dict/xml.dict` (XML syntax and
the fixtures' tags and attributes) and `fuzz/dict/shell.dict`. A crash
found is fixed like any bug, its input added as a unit test of the
parser.

### In the workflows

* **Pull requests** (`just ci`): cargo-deny (installed prebuilt by
  `taiki-e/install-action`, a few seconds), the unsafe allow-list and the
  baselines' format: well under the minute kept for them (measured on
  2026-11-21 on a 4-core development container: `just deny` 2.4 s with
  the advisory database fetch, the unsafe allow-list 1.2 s with its
  rustc build, `just guard-check` 0.05 s, the fuzz crate's rustfmt check
  under a second; the whole `just ci` 56 s with clippy's build of the
  crate, 5 s warm).
* **Releases** (`release.yml`, job `guard`): `just guard` with
  `GUARD_REQUIRE=all`, the ES reference built from its cache (the
  coverage run is the test suite as `just test-host` runs it). Estimate on
  a 2-vCPU runner, dependencies cached: about 110 billed minutes (tools
  and setup 6, clippy pedantic 3, dead code 10, idle 5, insn 28 (mostly
  its armv7 release build), coverage 25, fuzz 22 (mostly the nightly
  build of the targets), alloc 8, the pinned toolchain 1); a cold
  cache adds up to 40. Its dependency cache (`release-guard`) holds
  several target directories: if the repository's 10 GB of caches
  overflow, GitHub evicts the oldest, and the next release rebuilds
  them. The `guard_skip` input of a run by hand leaves guards out (e.g.
  `insn,coverage`, about 55 minutes).

## Release packaging

`scripts/package-release.sh` writes a reproducible tarball (sorted
members, owner 0, dates from `SOURCE_DATE_EPOCH`, default the last
commit's) with a `SHA256SUMS` inside and `<tarball>.sha256` next to it;
the binary's ELF machine is checked (ARM for MiSTer, AArch64 for the Pi).

* `scripts/package-release.sh mister <binary> <out.tar.gz> [misterstation-menu.rbf]`
  (`just package-mister`): the layout `resources/mister/install.sh`
  expects: `misterstation`, `resources/` (without `resources/mister/`),
  `mister/es_systems.cfg`, `mister/misterstation.sh`, `install.sh`,
  `tools/convert_videos.py` (the video conversion tool users run on
  their computer, [guide](video-conversion.md); `install.sh` copies it
  to `/media/fat/misterstation/tools/`), and the menu core when given (built on the PC from misterstation-menu, no
  Quartus in CI).
* `scripts/package-release.sh pi <binary> <out.tar.gz>` (`just
  package-pi`): `misterstation` and `resources/`.

Both tarballs also hold the licences: `LICENSE`, `LICENSES/` (`musl.txt`
in the DE10-Nano's only, `hayro.txt` only with the `pdf` feature) and the binary's third-party notices,
`THIRD-PARTY-NOTICES.txt` and `THIRD-PARTY-NOTICES-rust-std.html`.
`tools/third-party-notices/third_party_notices.py` writes them for the
tarball's target and feature set (the justfile's `mister_features` /
`pi_features`), offline: `cargo metadata --offline` lists the crates
compiled into the binary (normal dependencies, not procedural macros or
build scripts), whose licence files are read from the cargo registry the
build filled. The notice gives FFmpeg's version, SHA-256, configure
command and relinking steps read from `scripts/build-ffmpeg.sh`, the
FreeType (vendored: version, upstream commit, backported fixes) and its
credit, musl (DE10-Nano), the Rust standard library and every
crate with its licence texts, each text once. Packaging fails when:

* a crate has no licence file: when the crate ships none, add where its
  text comes from to `TEXT_SOURCES` in the generator (another crate of
  the same repository, a file of the crate, or a `LICENSES/` file);
* a crate that embeds data under another licence (`EMBEDDED_NOTICES`:
  hayro's fonts, CMaps and ICC profiles) has another version than the one
  its `LICENSES/` file names: check the data and update the file;
* `LICENSES/FreeType.txt` no longer names the vendored FreeType: its
  version (`third_party/freetype/freetype2`), its upstream commit
  (`[package.metadata.freetype] upstream` of
  `third_party/freetype/Cargo.toml`), the CVE of each patch in
  `third_party/freetype/patches/` and the credit's year (also checked in
  `README.md`); the notice's FreeType section says the same, with the
  MIT licence of the crate's Rust declarations, and the crate is not
  listed with the others;
* `scripts/build-ffmpeg.sh` builds another FFmpeg series than the one
  `LICENSES/FFmpeg.txt` was checked against (a patch release passes): the
  non-LGPL notices of the files it compiles must be collected again;
* FFmpeg is configured with `--enable-gpl`, `--enable-version3` or
  `--enable-nonfree`, or a feature whose notices are not handled (`cec`,
  `cec-rpi`, `sdl-bundled`) is in the tarball's set.

`just test-tools` runs the generator on both release sets (the Pi's with
`pdf` too), so a crate update without a licence text fails before a
release.

FFmpeg is linked statically under the LGPL 2.1: `just ffmpeg-source`
(`scripts/build-ffmpeg.sh --source dist`) copies the exact source tarball
(the pinned SHA-256, from `target/ffmpeg/` or downloaded once) to
`dist/`, and the release workflow attaches it to the release with the
tarballs. The notice points to it and to MiSTerStation's public source
and `scripts/build-ffmpeg.sh` as the means to relink with another
FFmpeg.

The MiSTer systems catalogue is a release asset too:
`scripts/mister-catalogue.sh dist` copies `resources/mister/es_systems.cfg`
to `dist/mister-catalogue-<revision>.cfg` with its `.sha256` (the
revision is its `<systemList catalogue-revision>`), and the release
workflow attaches both to the draft. UPDATES > SYSTEMS CATALOGUE finds
them in the latest release ([MiSTer guide](MISTER.md#systems-catalogue-updates)).
A catalogue-only update, without a MiSTerStation release:

1. Change `resources/mister/es_systems.cfg` and raise
   `catalogue-revision` by one. Raise `min-misterstation` when the
   catalogue needs a newer MiSTerStation (a `<mister>` attribute, a
   platform or a feature an older one lacks: it would load it wrongly);
   `catalogue-format` only when an older MiSTerStation would misread the
   file (they then refuse it).
2. Commit it, then `just mister-catalogue`: the catalogue's tests
   (`mister::catalogue::validate`, the check MiSTerStation runs before
   installing a catalogue), then the two files in `dist/`.
3. Add both files to the latest published release (`gh release upload
   <tag> dist/mister-catalogue-<revision>.cfg
   dist/mister-catalogue-<revision>.cfg.sha256`; GitHub's latest release
   leaves out drafts and pre-releases). Older catalogue assets may stay:
   MiSTerStation takes the highest revision that has its `.sha256`.

The menu core is under the GPL (version 2 or later), a program of its own
beside MiSTerStation. A tarball that holds it also holds its licence,
`LICENSES/menu-core.txt`, and `LICENSES/menu-core-source.txt`: its SHA-256
and the address of the sources it was built from, the tag or commit of
misterstation-menu given in `MENU_SOURCE` (packaging fails without it; the
release workflow gives the menu core's release tag). A tarball without the
menu core holds neither.

`resources/mister/install_misterstation.sh` is an asset of its own: users
run it from Main's Scripts menu to install the tarball they copied to the
card ([installation guide](install-mister.md), `tests/mister_install.rs`).

## Raspberry Pi build (aarch64)

`scripts/build-aarch64.sh` builds the binary for Raspberry Pi 3, 4 and 5
running a 64-bit system, Raspberry Pi OS or Batocera:
`target/aarch64-unknown-linux-gnu/release/misterstation`, built with
`cargo zigbuild --release --target aarch64-unknown-linux-gnu.2.17
--no-default-features --features gles,music,ffmpeg,pdf`.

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
  builds the same FFmpeg 9.0.3, with the same configure flags, as the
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
| `7z` | the hasher's `.7z` test, the MiSTer 7z archive tests (`mister::unpack`) | `7z` and `7zr` |
| `cjk` | the CJK labels of the on-screen keyboard | `DroidSansFallbackFull.ttf` |
| `gl` | GL, GL screen effects, GL 1.4 / GLES 1.0 backends | an offscreen SDL display and GL context (Mesa, Xvfb) |
| `vulkan` | the Vulkan backend | a Vulkan loader and device (lavapipe) |
| `glslc` | the committed SPIR-V matches the shaders | `glslc` |
| `libvlc` | the libVLC player | libVLC and its plugins |
| `sdl-audio` | SDL audio | SDL's dummy audio driver |
| `ffmpeg` | the video conversion tool's conversions (`just test-tools`, which requires it) | `ffmpeg` and `ffprobe` |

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
the Raspberry Pi set (`gles,music,ffmpeg,pdf`) and `--profile test`. It prints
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
