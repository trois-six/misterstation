#!/bin/sh
# Builds the test binaries for the DE10-Nano target and runs them under
# qemu-arm (through binfmt_misc). Requires the Debian packages qemu-user and
# qemu-user-binfmt, plus cargo-zigbuild and zig (python-zig).
set -eu
cd "$(dirname "$0")/.."
target=armv7-unknown-linux-musleabihf
list=$(mktemp)
trap 'rm -f "$list"' EXIT
CARGO_ZIGBUILD_ZIG_PATH=${CARGO_ZIGBUILD_ZIG_PATH:-python-zig} \
  cargo zigbuild --tests --target "$target" --no-default-features --message-format=json "$@" |
  python3 -c '
import json, sys
for line in sys.stdin:
    try:
        m = json.loads(line)
    except ValueError:
        continue
    if m.get("reason") == "compiler-artifact" and m.get("executable") and m["profile"]["test"]:
        print(m["executable"])
' >"$list"
status=0
while read -r test; do
  "$test" || status=1
done <"$list"
exit $status
