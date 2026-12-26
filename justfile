# MiSTerStation: verification, CI and release packaging (just 1.40 or
# newer; Debian package `just`). `just` lists the recipes. The GitHub
# workflows (.github/workflows/) call these same recipes, so a local run
# and a CI run check the same things. See docs/development.md ("Checks"
# and "Continuous integration").

set shell := ["bash", "-euo", "pipefail", "-c"]

# A fixed commit id: a new commit alone recompiles nothing (build.rs).
# `just release` and the release workflow set the real one (short HEAD).
export MISTERSTATION_GIT_SHA := env("MISTERSTATION_GIT_SHA", "verify")
export CARGO_INCREMENTAL := env("CARGO_INCREMENTAL", "0")
export CARGO_ZIGBUILD_ZIG_PATH := env("CARGO_ZIGBUILD_ZIG_PATH", "python-zig")

# The shipped feature sets: DE10-Nano, Raspberry Pi (PDF manuals: PC and
# Pi only, for their size), and the Pi tests under qemu (gles left
# out: its SDL2 cannot be loaded there).
mister_features := "mister-linux-update,music,ffmpeg"
pi_features := "gles,music,ffmpeg,pdf"
pi_test_features := "music,ffmpeg,pdf"

# The DE10-Nano set on the host, without FFmpeg (needs no FFmpeg build).
mister_host_features := "mister-linux-update,music"

# Every optional feature but cec-rpi (the Pi firmware's libraries) and
# sdl-bundled (SDL built from source); the tests run with the ones that
# work on a PC (GL and Vulkan through Mesa, offscreen).
all_features := "sdl,gl,vulkan,gl14,gles1,cec,vlc,omxplayer,pdf,perf-stats,ffmpeg,mister-linux-update"
all_test_features := "sdl,gl,vulkan,cec,vlc,pdf,ffmpeg,mister-linux-update"

# What the verification environment must provide: a test that would skip
# for lack of one of these fails instead (MISTERSTATION_TESTS_REQUIRE,
# docs/development.md, "Tests that skip").
required := "dbus,7z,cjk"

# Cargo.toml's rust-version.
msrv := `sed -n 's/^rust-version = "\(.*\)"/\1/p' Cargo.toml`

# The menu core repository (ABI fixture check).
menu_repo := env("MISTERSTATION_MENU_REPO", "../misterstation-menu")

armv7 := "armv7-unknown-linux-musleabihf"
aarch64 := "aarch64-unknown-linux-gnu"

# `cargo zigbuild` builds only; its clippy is `cargo-zigbuild clippy`.
zigbuild := 'command -v cargo-zigbuild || echo "${CARGO_HOME:-$HOME/.cargo}/bin/cargo-zigbuild"'

[doc("List the recipes")]
default:
    @just --list --unsorted

# --- Light checks ---------------------------------------------------------

# The only check of a change that touches docs/ or markdown files alone.
# Built with rustc alone (std only, ~1 s), not with a build of the crate.
[doc("Documentation conformance (OKF v0.2, links)")]
docs: (_std-test "okf_docs")

# Type-checks the lib, the binary and every test target; nothing is linked
# or run (see docs/development.md, "Continuous integration", for why the
# test suite is not in it).
[doc("Light CI of pull requests: rustfmt, unsafe allow-list, cargo-deny, guard baselines, clippy (default)")]
ci: fmt (_std-test "unsafe_allowlist") deny guard-check clippy-default

# fuzz/ is a workspace of its own
[doc("rustfmt check (the crate and the fuzz targets)")]
fmt:
    cargo fmt --check
    cargo fmt --check --manifest-path fuzz/Cargo.toml

[doc("Clippy of the default build, warnings denied")]
clippy-default:
    cargo clippy --all-targets -- -D warnings

# deny.toml: every feature, the three targets built; a few seconds (the
# advisory database is fetched on each run).
[doc("cargo-deny: licenses, advisories, banned and duplicate crates, sources")]
deny:
    cargo deny --locked check

# A std-only integration test, compiled with rustc alone.
_std-test name:
    mkdir -p target/std-tests
    CARGO_MANIFEST_DIR="$PWD" rustc --edition 2024 --test -o target/std-tests/{{name}} tests/{{name}}.rs
    target/std-tests/{{name}} -q

# Committed, staged, unstaged or untracked changes since `base`.
[doc("Print `docs` when only docs/ and markdown files changed since base, else `code`")]
changes base="origin/main":
    #!/usr/bin/env bash
    set -euo pipefail
    changed=$( { git diff --name-only "{{base}}...HEAD"; git diff --name-only HEAD; git ls-files --others --exclude-standard; } | sort -u)
    if [ -n "$changed" ] && ! grep -v -E '^docs/|\.md$' <<<"$changed" | grep -q .; then
      echo docs
    else
      echo code
    fi

# --- Regression guards (docs/development.md, "Regression guards") ----------

# Ratchets (tools/guard/guard.py, baselines in tools/guard/baselines/): a
# measure may only improve. The cheap ones are in `ci` (cargo-deny, the
# unsafe allow-list, the baselines' format); the heavy ones here, run
# locally before a push and by the release workflow: clippy pedantic
# counts, dead code, per-frame allocations, the idle process, qemu-arm
# instruction counts, the coverage floor with flaky reruns, a short run of
# every fuzz target. `just guard --skip insn,coverage` leaves some out.
[doc("The heavy regression guards, summed up (before a push; release workflow)")]
guard *args:
    tools/guard/guard.py all {{args}}

# e.g. `just guard-one insn --only spans`, `just guard-one dead-code --update`
[doc("One regression guard; --update writes its baseline (tools/guard/guard.py list)")]
guard-one name *args:
    tools/guard/guard.py {{name}} {{args}}

[doc("The regression guards' baseline files are well formed (cheap, in ci)")]
guard-check:
    tools/guard/guard.py check

# The corpus grows in target/fuzz/corpus/<target>; a crash is saved in
# target/fuzz/artifacts/<target>/. Targets: gamelist, es_systems,
# es_settings, es_input, theme, expand_command, launch_command, sevenz.
[doc("Fuzz one target for SECONDS (cargo-fuzz, nightly; 0: until stopped)")]
fuzz target seconds="60":
    scripts/fuzz.sh {{target}} {{seconds}}

# --- The verification list (CLAUDE.md) -------------------------------------

[doc("What a change needs: `docs` when only documentation changed since base, else `verify`")]
check base="origin/main":
    #!/usr/bin/env bash
    set -euo pipefail
    if [ "$(just changes {{base}})" = docs ]; then just docs; else just verify; fi

# scripts/verify.sh: one target directory per group, logs in
# target/verify/, a summary at the end. The ARM groups also build the
# release binaries (build-mister, build-pi).
[doc("The whole verification list: host, DE10-Nano and Pi groups in parallel, ABI fixture")]
verify:
    scripts/verify.sh

[doc("Host group: rustfmt, clippy of the host builds, the test suite, the shipped Python tools' tests")]
verify-host: fmt clippy-host test-host test-tools

# Default, no default features, the DE10-Nano features (FFmpeg aside).
# Also what `cargo build` and `cargo build --no-default-features` check
# (warnings included); the test build links the default binary.
[doc("Clippy of the three host builds, warnings denied")]
clippy-host: clippy-default
    cargo clippy --all-targets --no-default-features -- -D warnings
    cargo clippy --all-targets --no-default-features --features {{mister_host_features}} -- -D warnings

# The ES reference comparison is strict and required (`just es-reference`
# builds it); a test skipping for lack of a `required` tool fails.
[doc("The test suite, strict ES reference comparison, no tool-related skip")]
test-host:
    ES_REFERENCE_STRICT=1 ES_REFERENCE_REQUIRED=1 MISTERSTATION_TESTS_REQUIRE={{required}} cargo test

# The PC tools shipped in the MiSTer release: the video conversion tool
# (tools/convert-videos: unittest, clips made with ffmpeg's testsrc and
# sine in target/convert-videos-tests; ffmpeg is required here, as the
# `required` tools are for cargo test), the offline update folder's
# (tools/offline-update: no network, the updater's fixture server folder
# in target/offline-update-tests) and the release tarballs' third-party
# notices generator (tools/third-party-notices): fails when a crate of a
# release binary has no licence text (`cargo fetch` of the ARM targets'
# crates first, nothing downloaded when they are there).
[doc("Tests of the shipped Python tools and the notices generator (python3, ffmpeg, cargo)")]
test-tools:
    MISTERSTATION_TESTS_REQUIRE=ffmpeg python3 -m unittest discover -s tools/convert-videos -t tools/convert-videos
    python3 -m unittest discover -s tools/offline-update -t tools/offline-update
    python3 -m unittest discover -s tools/third-party-notices -t tools/third-party-notices
    python3 -m unittest discover -s tools/downloader-db -t tools/downloader-db

# The test suite includes the Linux image extractor's fixture test
# (tests/mister_linux_7z.rs), which needs `mister-linux-update`.
[doc("DE10-Nano group: armv7 clippy and the tests under qemu-arm, shipped features")]
verify-armv7: _ffmpeg-armv7
    "$({{zigbuild}})" clippy --all-targets --target {{armv7}} --no-default-features --features {{mister_features}} -- -D warnings
    scripts/test-arm.sh --features {{mister_features}}

[doc("Raspberry Pi group: aarch64 clippy (shipped features) and the tests under qemu-aarch64")]
verify-aarch64: _ffmpeg-aarch64
    FFMPEG_DIR="${FFMPEG_DIR:-$PWD/target/ffmpeg/{{aarch64}}}" "$({{zigbuild}})" clippy --all-targets --target {{aarch64}}.2.17 --no-default-features --features {{pi_features}} -- -D warnings
    scripts/test-aarch64.sh --features {{pi_test_features}}

[doc("Compositor ABI fixture vs the menu core's C model (MISTERSTATION_MENU_REPO)")]
abi-fixture repo=menu_repo:
    scripts/check-compositor-fixture.sh {{repo}}

[doc("Build the reference ES and its harness (idempotent)")]
es-reference:
    scripts/build-es-reference.sh

# --- Before a release -------------------------------------------------------

# GL and Vulkan run offscreen: on a headless machine run it under a
# display (`xvfb-run -a just verify-features`). Nothing may skip.
[doc("Every optional feature: clippy, then the library tests")]
verify-features:
    cargo clippy --all-targets --features {{all_features}} -- -D warnings
    MISTERSTATION_TESTS_REQUIRE=all cargo test --lib --features {{all_test_features}}

# The toolchain is installed by rustup when missing.
[doc("Check every target with Cargo.toml's rust-version")]
msrv:
    rustup toolchain install --profile minimal --no-self-update {{msrv}}
    CARGO_TARGET_DIR=target/msrv cargo +{{msrv}} check --all-targets

# Embeds MISTERSTATION_GIT_SHA (`verify` unless set: `just release` and
# the release workflow set the commit).
[doc("The DE10-Nano release binary (static FFmpeg built on the first run)")]
build-mister: _ffmpeg-armv7
    cargo zigbuild --release --target {{armv7}} --no-default-features --features {{mister_features}}

[doc("The Raspberry Pi release binary (scripts/build-aarch64.sh)")]
build-pi:
    scripts/build-aarch64.sh

[doc("Package the DE10-Nano release tarball in dist/ (menu core when rbf is given)")]
package-mister rbf="" version=`git describe --tags --always --dirty` binary=(env("CARGO_TARGET_DIR", "target") / armv7 / "release/misterstation"):
    scripts/package-release.sh mister "{{binary}}" dist/misterstation-mister-{{version}}.tar.gz {{rbf}}

[doc("Package the Raspberry Pi release tarball in dist/")]
package-pi version=`git describe --tags --always --dirty` binary=(env("CARGO_TARGET_DIR", "target") / aarch64 / "release/misterstation"):
    scripts/package-release.sh pi "{{binary}}" dist/misterstation-pi-{{version}}.tar.gz

# Both binaries link FFmpeg statically under the LGPL 2.1: its exact
# source goes with each release (LICENSES/FFmpeg.txt).
[doc("Copy the pinned FFmpeg source tarball (and its .sha256) to dist/, a release asset")]
ffmpeg-source:
    scripts/build-ffmpeg.sh --source dist

# The MiSTer systems catalogue as a release asset (UPDATES > SYSTEMS
# CATALOGUE finds it in the latest release): its tests first (the check
# MiSTerStation runs before installing it), then the file and its .sha256.
# A catalogue-only update: raise catalogue-revision, run this, add the two
# files to the latest release (docs/development.md, "Release packaging").
[doc("The MiSTer systems catalogue release asset and its .sha256 in dist/, after its tests")]
mister-catalogue out="dist":
    cargo test --lib -- mister::catalogue::tests
    scripts/mister-catalogue.sh {{out}}

# What Downloader and Update_All install from: the database of the MiSTer
# tarball already in dist/, its assets and the .ini users copy to the card.
[doc("The Downloader database of the packaged MiSTer release, in dist/")]
downloader-db version=`git describe --tags --always --dirty`:
    tools/downloader-db/downloader_db.py dist/misterstation-mister-{{version}}.tar.gz {{version}} dist

# What the release workflow runs, in one go (no draft release), the
# binaries embedding the real commit.
[doc("Locally, the whole release: verify, optional features, MSRV, binaries, tarballs")]
release rbf="":
    #!/usr/bin/env bash
    set -euo pipefail
    export MISTERSTATION_GIT_SHA=$(git rev-parse --short=7 HEAD)
    just verify
    just verify-features
    just msrv
    # the binaries the verification's ARM groups built (scripts/verify.sh)
    version=$(git describe --tags --always --dirty)
    just package-mister "{{rbf}}" "$version" target/verify-armv7/{{armv7}}/release/misterstation
    just package-pi "$version" target/verify-aarch64/{{aarch64}}/release/misterstation
    just downloader-db "$version"
    just ffmpeg-source
    # the catalogue's tests ran in `just verify`
    scripts/mister-catalogue.sh dist
    # the installer run from Main's Scripts menu (docs/install-mister.md)
    cp resources/mister/install_misterstation.sh dist/

_ffmpeg-armv7:
    [ -n "${FFMPEG_DIR:-}" ] || [ -f target/ffmpeg/{{armv7}}/lib/libavcodec.a ] || ZIG="$CARGO_ZIGBUILD_ZIG_PATH" scripts/build-ffmpeg-armv7.sh

_ffmpeg-aarch64:
    [ -n "${FFMPEG_DIR:-}" ] || [ "$(cat target/ffmpeg/{{aarch64}}/zig-target 2>/dev/null)" = aarch64-linux-gnu.2.17 ] || GLIBC=2.17 ZIG="$CARGO_ZIGBUILD_ZIG_PATH" scripts/build-ffmpeg.sh {{aarch64}}
