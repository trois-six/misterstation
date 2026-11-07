#!/bin/sh
# Takes the same screenshot with the reference ES and with MiSTerStation
# (headless, reference fixture home) and compares them.
#
#   scripts/compare-screens.sh NAME [seconds]     (ES_KEYS="..." to navigate)
#   ES_GPU=N scripts/compare-screens.sh NAME ...  (both on EGL device N)
#
# By default both run under Xvfb with Mesa's llvmpipe and MiSTerStation
# draws with its software renderer. With ES_GPU set, both run on SDL's
# offscreen driver on that EGL device (tools/es-reference/run-gpu-offscreen.sh:
# a real GPU, no display server), MiSTerStation with MS_RENDERER (gl by
# default, or software; MISTERSTATION_BIN needs the `gl` feature).
#
# Writes target/es-reference/screens/NAME-{es,ms,diff}.png and prints the
# number of pixels differing by more than 2% and the PSNR.
set -eu
cd "$(dirname "$0")/.."
name=${1:?usage: compare-screens.sh NAME [seconds]}
seconds=${2:-6}
dir=target/es-reference/screens
mkdir -p "$dir"
if [ -n "${ES_GPU:-}" ]; then
  tools/es-reference/run-gpu-offscreen.sh es "$dir/$name-es.png" "$seconds" | grep '^GL:' | sed 's/^/ES /'
  tools/es-reference/run-gpu-offscreen.sh ms "$dir/$name-ms.png" "$seconds" | grep '^GL:' | sed 's/^/MiSTerStation /'
else
  tools/es-reference/run-es-headless.sh "$dir/$name-es.png" "$seconds" >/dev/null
  tools/es-reference/run-misterstation-headless.sh "$dir/$name-ms.png" "$seconds" >/dev/null
fi
ae=$(compare -metric AE -fuzz 2% -highlight-color red "$dir/$name-es.png" "$dir/$name-ms.png" "$dir/$name-diff.png" 2>&1 || true)
psnr=$(compare -metric PSNR "$dir/$name-es.png" "$dir/$name-ms.png" null: 2>&1 || true)
echo "$name: differing pixels (>2%): $ae, PSNR: $psnr dB, diff: $dir/$name-diff.png"
