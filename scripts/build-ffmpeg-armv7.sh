#!/bin/sh
# Builds the static FFmpeg of the DE10-Nano target
# (armv7-unknown-linux-musleabihf): scripts/build-ffmpeg.sh for that target.
#
# Usage: scripts/build-ffmpeg-armv7.sh [prefix]
#   prefix defaults to target/ffmpeg/armv7-unknown-linux-musleabihf, where
#   build.rs finds it; see scripts/build-ffmpeg.sh.
set -eu
exec "$(dirname "$0")/build-ffmpeg.sh" armv7-unknown-linux-musleabihf "$@"
