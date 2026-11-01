#!/bin/sh
# Runs MiSTerStation in a window on a throw-away demo home: two systems
# (NES, SNES) with fake ROMs and a gamelist, and the carbon theme when
# scripts/build-es-reference.sh has fetched it. Games "launch" `true`.
# Your own ~/.emulationstation is not touched.
#
#   scripts/run-demo.sh [misterstation options]
#   MISTERSTATION_BIN=target/debug/misterstation scripts/run-demo.sh
set -eu
cd "$(dirname "$0")/.."
root_dir=$(pwd)
bin=${MISTERSTATION_BIN:-$root_dir/target/release/misterstation}
theme=${ES_REFERENCE_DIR:-$root_dir/target/es-reference}/themes/carbon

if [ ! -x "$bin" ]; then
  echo "missing $bin: run cargo build --release" >&2
  exit 1
fi

home=$(mktemp -d)
trap 'rm -rf "$home"' EXIT
cp -R tools/es-reference/fixtures/home/. "$home/"
if [ -d "$theme" ]; then
  mkdir -p "$home/.emulationstation/themes"
  ln -s "$theme" "$home/.emulationstation/themes/carbon"
else
  echo "no carbon theme in $theme: run scripts/build-es-reference.sh for it" >&2
fi

"$bin" --home "$home" --windowed --resolution 1280 720 "$@"
