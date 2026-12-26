#!/bin/sh
# Builds the test binaries for the Raspberry Pi target
# (aarch64-unknown-linux-gnu, glibc $GLIBC, default 2.17 as in
# scripts/build-aarch64.sh) and runs them under qemu-aarch64 (through
# binfmt_misc), with the aarch64 glibc of $QEMU_LD_PREFIX (default
# /usr/aarch64-linux-gnu).
#
# Usage: scripts/test-aarch64.sh [extra cargo arguments]
#   e.g. `--features music,ffmpeg,pdf`: the release features but `gles`, whose
#   SDL2 is not loadable under qemu-user (with `ffmpeg`, the static FFmpeg
#   of scripts/build-aarch64.sh is linked, built first when missing and
#   FFMPEG_DIR is not set).
#
# Requires the Debian packages qemu-user, qemu-user-binfmt and
# libc6-arm64-cross (the aarch64 glibc and its loader), plus cargo-zigbuild
# and zig (python-zig).
set -eu
cd "$(dirname "$0")/.."
target=aarch64-unknown-linux-gnu
glibc=${GLIBC:-2.17}
QEMU_LD_PREFIX=${QEMU_LD_PREFIX:-/usr/aarch64-linux-gnu}
export QEMU_LD_PREFIX
if [ ! -e "$QEMU_LD_PREFIX/lib/ld-linux-aarch64.so.1" ]; then
  echo "$0: no aarch64 glibc in $QEMU_LD_PREFIX: install the Debian package libc6-arm64-cross" >&2
  exit 1
fi
case " $* " in
  *ffmpeg*)
    ffmpeg=target/ffmpeg/$target
    if [ -z "${FFMPEG_DIR:-}" ] && [ "$(cat "$ffmpeg/zig-target" 2>/dev/null)" != "aarch64-linux-gnu.$glibc" ]; then
      GLIBC=$glibc ZIG=${CARGO_ZIGBUILD_ZIG_PATH:-python-zig} scripts/build-ffmpeg.sh "$target" "$ffmpeg"
    fi
    ;;
esac
list=$(mktemp)
json=$(mktemp)
trap 'rm -f "$list" "$json"' EXIT
CARGO_ZIGBUILD_ZIG_PATH=${CARGO_ZIGBUILD_ZIG_PATH:-python-zig} \
  cargo zigbuild --tests --target "$target.$glibc" --no-default-features --message-format=json "$@" >"$json" ||
  build_failed=1
# The compiler's messages are in the JSON stream: show them, then list the
# test binaries. A failed build fails the script (a pipe into python would
# have returned python's status).
python3 -c '
import json, sys
for line in sys.stdin:
    try:
        m = json.loads(line)
    except ValueError:
        continue
    if m.get("reason") == "compiler-message" and m["message"].get("level") == "error":
        sys.stderr.write(m["message"]["rendered"])
    if m.get("reason") == "compiler-artifact" and m.get("executable") and m["profile"]["test"]:
        print(m["executable"])
' <"$json" >"$list"
if [ -n "${build_failed:-}" ]; then
  echo "$0: the test build failed" >&2
  exit 1
fi
if [ ! -s "$list" ]; then
  echo "$0: no test binary was built" >&2
  exit 1
fi
status=0
while read -r test; do
  scripts/run-emulated-tests.py "$test" </dev/null || status=1
done <"$list"
exit $status
