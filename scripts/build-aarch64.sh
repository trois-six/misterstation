#!/bin/sh
# Builds the release binary for Raspberry Pi 3/4/5 (64-bit Raspberry Pi OS)
# and Batocera on Pi: aarch64-unknown-linux-gnu, OpenGL ES 2.0 through the
# board's system libSDL2, background music decoders, the FFmpeg video
# player with a static FFmpeg, and PDF manuals (hayro, pure Rust).
#
# * glibc: the binary is linked against glibc $GLIBC (default 2.17, the
#   oldest Rust supports on aarch64) with zig's glibc stubs, so it runs on
#   any newer one (Raspberry Pi OS Bookworm: 2.36, Batocera 43: 2.40).
# * SDL2: linked dynamically (libSDL2-2.0.so.0, SDL >= 2.26) against the
#   stub of scripts/build-sdl2-stub.sh, rebuilt on every run (a second): no
#   copy of the board's library is needed.
# * FFmpeg: scripts/build-ffmpeg.sh's static build in
#   target/ffmpeg/aarch64-unknown-linux-gnu, built on the first run (a few
#   minutes, needs network once for the tarball) and kept there.
#
# Usage: scripts/build-aarch64.sh [extra cargo arguments]
#   The binary is target/aarch64-unknown-linux-gnu/release/misterstation.
#   It needs only the board's libSDL2, glibc and libgcc_s at run time.
#
# Requirements: cargo-zigbuild and python-zig (CARGO_ZIGBUILD_ZIG_PATH /
# ZIG to override), the Rust target aarch64-unknown-linux-gnu, plus what
# scripts/build-ffmpeg.sh needs (curl, make, llvm-nm).
set -eu
cd "$(dirname "$0")/.."
root=$(pwd)
target=aarch64-unknown-linux-gnu
glibc=${GLIBC:-2.17}
zig=${ZIG:-${CARGO_ZIGBUILD_ZIG_PATH:-python-zig}}

ffmpeg=$root/target/ffmpeg/$target
if [ "$(cat "$ffmpeg/zig-target" 2>/dev/null)" != "aarch64-linux-gnu.$glibc" ]; then
  GLIBC=$glibc ZIG=$zig scripts/build-ffmpeg.sh "$target" "$ffmpeg"
fi
ZIG=$zig scripts/build-sdl2-stub.sh "$target"

FFMPEG_DIR=$ffmpeg \
  CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-L native=$root/target/sdl2-stub/$target" \
  CARGO_ZIGBUILD_ZIG_PATH=$zig \
  cargo zigbuild --release --target "$target.$glibc" \
  --no-default-features --features gles,music,ffmpeg,pdf "$@"
echo "Built ${CARGO_TARGET_DIR:-target}/$target/release/misterstation"
