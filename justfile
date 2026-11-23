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

# The shipped feature sets: DE10-Nano, Raspberry Pi, and the Pi tests
# under qemu (gles left out: its SDL2 cannot be loaded there).
mister_features := "mister-linux-update,music,ffmpeg"
pi_features := "gles,music,ffmpeg"
pi_test_features := "music,ffmpeg"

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
# unsafe allow-list, the baselines' format); the heavy ones here, run by the
# integrator before a push and by the release workflow: clippy pedantic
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
# es_settings, es_input, theme, expand_command, launch_command.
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

[doc("Host group: rustfmt, clippy of the host builds, the test suite")]
verify-host: fmt clippy-host test-host sinden-check

# Default, no default features, the DE10-Nano features (FFmpeg aside).
# Also what `cargo build` and `cargo build --no-default-features` used to
# check (warnings included); the test build links the default binary.
[doc("Clippy of the three host builds, warnings denied")]
clippy-host: clippy-default
    cargo clippy --all-targets --no-default-features -- -D warnings
    cargo clippy --all-targets --no-default-features --features {{mister_host_features}} -- -D warnings

# The ES reference comparison is strict and required (`just es-reference`
# builds it); a test skipping for lack of a `required` tool fails.
[doc("The test suite, strict ES reference comparison, no tool-related skip")]
test-host:
    ES_REFERENCE_STRICT=1 ES_REFERENCE_REQUIRED=1 MISTERSTATION_TESTS_REQUIRE={{required}} cargo test

# The Sinden light gun driver is a private crate (feature `sinden`, not a
# default feature, see docs/development.md, "Private dependencies"):
# scripts/sinden-driver.sh finds a checkout (SINDEN_DRIVER_PATH,
# ./sinden-driver, ../sinden-driver) and prints cargo's path override for
# it. The recipes that can do without it (this one, `verify-armv7`,
# `build-mister`) leave the feature out when there is none, with a visible
# line; `sinden` is out of `all_features` for the same reason.
#
# A visible SKIPPED line without a checkout, like scripts/verify.sh's for
# the menu core repository.
[doc("`verify-sinden` when the private sinden-driver crate is checked out, else a SKIPPED line")]
sinden-check:
    #!/usr/bin/env bash
    set -euo pipefail
    if [ -n "$(scripts/sinden-driver.sh --path --optional)" ]; then
      just verify-sinden
    else
      echo 'SKIPPED verify-sinden: no sinden-driver checkout (SINDEN_DRIVER_PATH; docs/development.md, "Private dependencies")'
    fi

# Needs the private crate (scripts/sinden-driver.sh says what is missing
# when it is not there). The tests are the Sinden ones alone: the rest of
# the suite does not change with the feature.
[doc("The `sinden` feature: clippy of the host and DE10-Nano sets, the Sinden tests")]
verify-sinden:
    #!/usr/bin/env bash
    set -euo pipefail
    # the override after the subcommand: see scripts/sinden-driver.sh
    cfg=$(scripts/sinden-driver.sh --config)
    cargo clippy "$cfg" --all-targets --features sinden-fake-sysfs -- -D warnings
    cargo clippy "$cfg" --all-targets --no-default-features --features {{mister_host_features}},sinden -- -D warnings
    cargo test "$cfg" --lib --features sinden-fake-sysfs sinden

# The test suite includes the Linux image extractor's fixture test
# (tests/mister_linux_7z.rs), which needs `mister-linux-update`.
[doc("DE10-Nano group: armv7 clippy and the tests under qemu-arm, shipped features")]
verify-armv7: _ffmpeg-armv7
    #!/usr/bin/env bash
    set -euo pipefail
    # the Sinden driver is cross-compiled for the board when its private
    # crate is there; its own tests are the crate's, not run under qemu here
    mapfile -t cfg < <(scripts/sinden-driver.sh --config --optional)
    features={{mister_features}}
    if [ ${#cfg[@]} -gt 0 ]; then features=$features,sinden; else echo "SKIPPED sinden: no sinden-driver checkout"; fi
    "$({{zigbuild}})" clippy "${cfg[@]}" --all-targets --target {{armv7}} --no-default-features --features "$features" -- -D warnings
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
    #!/usr/bin/env bash
    set -euo pipefail
    # `sinden` only when the private crate is there: the binary then
    # drives a Sinden light gun itself (docs/porting/sinden.md)
    mapfile -t cfg < <(scripts/sinden-driver.sh --config --optional)
    features={{mister_features}}
    if [ ${#cfg[@]} -gt 0 ]; then
      features=$features,sinden
    else
      echo "warning: no sinden-driver checkout: the binary ships without the Sinden light gun driver"
    fi
    cargo zigbuild "${cfg[@]}" --release --target {{armv7}} --no-default-features --features "$features"

[doc("The Raspberry Pi release binary (scripts/build-aarch64.sh)")]
build-pi:
    scripts/build-aarch64.sh

[doc("Package the DE10-Nano release tarball in dist/ (menu core when rbf is given)")]
package-mister rbf="" version=`git describe --tags --always --dirty` binary=(env("CARGO_TARGET_DIR", "target") / armv7 / "release/misterstation"):
    scripts/package-release.sh mister "{{binary}}" dist/misterstation-mister-{{version}}.tar.gz {{rbf}}

[doc("Package the Raspberry Pi release tarball in dist/")]
package-pi version=`git describe --tags --always --dirty` binary=(env("CARGO_TARGET_DIR", "target") / aarch64 / "release/misterstation"):
    scripts/package-release.sh pi "{{binary}}" dist/misterstation-pi-{{version}}.tar.gz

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

_ffmpeg-armv7:
    [ -n "${FFMPEG_DIR:-}" ] || [ -f target/ffmpeg/{{armv7}}/lib/libavcodec.a ] || ZIG="$CARGO_ZIGBUILD_ZIG_PATH" scripts/build-ffmpeg-armv7.sh

_ffmpeg-aarch64:
    [ -n "${FFMPEG_DIR:-}" ] || [ "$(cat target/ffmpeg/{{aarch64}}/zig-target 2>/dev/null)" = aarch64-linux-gnu.2.17 ] || GLIBC=2.17 ZIG="$CARGO_ZIGBUILD_ZIG_PATH" scripts/build-ffmpeg.sh {{aarch64}}
