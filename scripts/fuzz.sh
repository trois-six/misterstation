#!/bin/sh
# Runs one fuzz target of fuzz/ (cargo-fuzz, nightly) for a number of
# seconds: `just fuzz TARGET SECONDS`; `just guard` runs every target
# briefly (tools/guard/guard.py fuzz).
#
# The corpus grows in target/fuzz/corpus/<target> from run to run; the
# seeds are the repository's own files of that kind (fixtures, shipped
# configuration, the SEC-7 review grid), copied to target/fuzz/seeds. A
# crash is saved to target/fuzz/artifacts/<target>/ and fails the run;
# replay it with `cargo +nightly fuzz run --fuzz-dir fuzz
# --target-dir target/fuzz/build <target> <file>`.
#
# Needs: the nightly toolchain and cargo-fuzz (`rustup toolchain install
# nightly`, `cargo install cargo-fuzz`).
#
# Usage: scripts/fuzz.sh TARGET [SECONDS]   (default 60; 0: until stopped)
set -eu
cd "$(dirname "$0")/.."
target=${1:?usage: $0 TARGET [SECONDS]}
seconds=${2:-60}
root=$(pwd)
out=$root/target/fuzz
seeds=$out/seeds/$target
corpus=$out/corpus/$target
artifacts=$out/artifacts/$target
work=$out/work/$target-$$
mkdir -p "$seeds" "$corpus" "$artifacts" "$work"
trap 'rm -rf "$work"' EXIT
trap 'exit 130' INT HUP TERM

seed() {
  for f in "$@"; do
    [ -f "$f" ] && cp "$f" "$seeds/$(echo "$f" | tr / _)"
  done
  return 0
}
dict=
features=
rss=2048
case $target in
gamelist)
  seed tools/es-reference/fixtures/home/roms/*/gamelist.xml
  dict=fuzz/dict/xml.dict
  ;;
es_systems)
  seed resources/mister/es_systems.cfg tools/es-reference/fixtures/home/.emulationstation/es_systems.cfg
  dict=fuzz/dict/xml.dict
  ;;
es_settings)
  seed tools/es-reference/fixtures/home/.emulationstation/es_settings.cfg
  dict=fuzz/dict/xml.dict
  ;;
es_input)
  seed tests/fixtures/mister-system/input/es_input.cfg tools/es-reference/fixtures/home/.emulationstation/es_input.cfg
  dict=fuzz/dict/xml.dict
  ;;
theme)
  seed tools/es-reference/fixtures/themes/*.xml
  dict=fuzz/dict/xml.dict
  ;;
expand_command)
  # the review grid's cases: the template, a NUL, the first value
  python3 -I - src/app/file_data/sec7_grid.txt "$seeds" <<'EOF'
import os, sys
def unescape(s):
    out, it = [], iter(s)
    for c in it:
        if c != "\\":
            out.append(c)
            continue
        n = next(it, None)
        out.append({"n": "\n", "t": "\t", "r": "\r", None: "\\"}.get(n, n))
    return "".join(out)
for i, line in enumerate(open(sys.argv[1], encoding="utf-8")):
    line = line.rstrip("\n")
    if not line or line.startswith("#"):
        continue
    fields = line.split("\t")
    value = fields[1].split("=", 1)[1] if len(fields) > 1 else ""
    with open(os.path.join(sys.argv[2], f"grid-{i:04}"), "wb") as f:
        f.write(unescape(fields[0]).encode() + b"\0" + unescape(value).encode())
EOF
  dict=fuzz/dict/shell.dict
  ;;
launch_command) ;;
sevenz)
  # seeds: a small disc archived by 7z (when installed), with encoded
  # (compressed) headers, plain ones and stored data
  if command -v 7z >/dev/null; then
    mkdir -p "$work/disc"
    printf 'FILE "Game.bin" BINARY\n  TRACK 01 MODE2/2352\n' >"$work/disc/Game.cue"
    head -c 4096 /dev/zero >"$work/disc/Game.bin"
    for opts in "" "-mhc=off" "-mx0" "-m0=LZMA"; do
      name=$(echo "seed$opts" | tr -d =-)
      [ -f "$seeds/$name.7z" ] ||
        (cd "$work/disc" && 7z a -bd -y $opts "$seeds/$name.7z" Game.cue Game.bin >/dev/null)
    done
  fi
  # the 7z reader needs its feature; a dictionary up to 128 MiB and a
  # 16 MiB header are accepted
  features="--features sevenz"
  rss=512
  ;;
*)
  echo "$0: unknown target $target (fuzz/Cargo.toml)" >&2
  exit 2
  ;;
esac

set -- -max_total_time="$seconds" -timeout=20 -rss_limit_mb="$rss" -print_final_stats=1 \
  -artifact_prefix="$artifacts/"
[ -n "$dict" ] && set -- "$@" -dict="$root/$dict"
echo "fuzz $target: ${seconds}s (corpus $corpus)" >&2
# shellcheck disable=SC2086 # $features: no option or one word pair
MISTERSTATION_FUZZ_DIR=$work cargo +nightly fuzz run --fuzz-dir fuzz --target-dir "$out/build" \
  $features "$target" "$corpus" "$seeds" -- "$@"
