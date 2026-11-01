#!/bin/sh
# Takes the same screenshot with the reference ES and with MiSTerStation
# (headless, reference fixture home) and compares them.
#
#   scripts/compare-screens.sh NAME [seconds]     (ES_KEYS="..." to navigate)
#
# Writes target/es-reference/screens/NAME-{es,ms,diff}.png and prints the
# number of pixels differing by more than 2% and the PSNR.
set -eu
cd "$(dirname "$0")/.."
name=${1:?usage: compare-screens.sh NAME [seconds]}
seconds=${2:-6}
dir=target/es-reference/screens
mkdir -p "$dir"
tools/es-reference/run-es-headless.sh "$dir/$name-es.png" "$seconds" >/dev/null
tools/es-reference/run-misterstation-headless.sh "$dir/$name-ms.png" "$seconds" >/dev/null
ae=$(compare -metric AE -fuzz 2% -highlight-color red "$dir/$name-es.png" "$dir/$name-ms.png" "$dir/$name-diff.png" 2>&1 || true)
psnr=$(compare -metric PSNR "$dir/$name-es.png" "$dir/$name-ms.png" null: 2>&1 || true)
echo "$name: differing pixels (>2%): $ae, PSNR: $psnr dB, diff: $dir/$name-diff.png"
