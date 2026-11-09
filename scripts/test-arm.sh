#!/bin/sh
# Builds the test binaries for the DE10-Nano target and runs them under
# qemu-arm (through binfmt_misc). Requires the Debian packages qemu-user and
# qemu-user-binfmt, plus cargo-zigbuild and zig (python-zig).
set -eu
cd "$(dirname "$0")/.."
target=armv7-unknown-linux-musleabihf
list=$(mktemp)
json=$(mktemp)
trap 'rm -f "$list" "$json"' EXIT
CARGO_ZIGBUILD_ZIG_PATH=${CARGO_ZIGBUILD_ZIG_PATH:-python-zig} \
  cargo zigbuild --tests --target "$target" --no-default-features --message-format=json "$@" >"$json" ||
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
  "$test" || status=1
done <"$list"
exit $status
