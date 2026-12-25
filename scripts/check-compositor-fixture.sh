#!/bin/sh
# Checks that tests/fixtures/mister/compositor_model.txt (the reference
# values of the menu core's C model the compositor ABI tests read) still
# matches misterstation-menu's model: regenerates it with
# tests/fixtures/mister/compositor_model_gen.c built against that
# repository's model/mst_ref.c and compares: scaling steps, blending,
# bilinear samples, colour matrices, packed descriptors, and whole frames
# of the layers with their state word. Any difference fails: regenerate the
# fixture (and adapt the port) when the model changed on purpose.
#
# Usage: scripts/check-compositor-fixture.sh [menu repository]
#   default: ../misterstation-menu next to this repository. Needs a C
#   compiler (cc).
set -eu
cd "$(dirname "$0")/.."
menu=${1:-../misterstation-menu}
if [ ! -f "$menu/model/mst_ref.c" ]; then
  echo "$0: no menu core model in $menu (model/mst_ref.c)" >&2
  exit 1
fi
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
${CC:-cc} -std=c99 -O1 -o "$tmp/gen" tests/fixtures/mister/compositor_model_gen.c \
  "$menu/model/mst_ref.c" -I"$menu/model"
"$tmp/gen" >"$tmp/new.txt"
# the fixture without its header comment
grep -v '^#' tests/fixtures/mister/compositor_model.txt >"$tmp/old.txt"
if ! diff -u "$tmp/old.txt" "$tmp/new.txt" >"$tmp/diff"; then
  echo "$0: tests/fixtures/mister/compositor_model.txt differs from $menu's model:" >&2
  head -40 "$tmp/diff" >&2
  exit 1
fi
echo "compositor ABI fixture matches $menu ($(git -C "$menu" rev-parse --short HEAD 2>/dev/null || echo 'not a git checkout'))"
