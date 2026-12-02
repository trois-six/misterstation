#!/bin/sh
# Checks that tests/fixtures/mister/compositor_model.txt (the reference
# values of the menu core's C model the compositor ABI tests read) still
# matches misterstation-menu's model: regenerates it with
# tests/fixtures/mister/compositor_model_gen.c built against that
# repository's model/mst_ref.c and compares. Since ABI 1.5 the fixture
# also holds whole frames of the background layer, nearest and bilinear
# (`src` and `frame` lines, the model's mst_ref_config and
# mst_ref_compose): the generator needs a model of 1.5 or later (its
# layers' `bilinear`). Since ABI 1.6 it holds the sprite layer too: the
# packed sprites (`spr` lines), the DDR they read (`mem` lines: the
# sources, the palettes, a UI picture, video planes), and whole frames of
# the four layers with their state word (`frame`, `state`): every sprite
# format, nearest and bilinear, the span walker, both layer orders, the
# rules (state bits 13 and 14); the generator needs a model of 1.6
# (`mst_sprite_pack`).
#
# The minor version word of the packed descriptors (`desc` lines, second
# word: 0x0001mmmm) is allowed to differ: MiSTerStation writes ABI 1.0 on
# purpose (src/app/mister/compositor/abi.rs) and the core accepts any 1.x.
# Any other difference fails: regenerate the fixture (and adapt the port)
# when the model changed on purpose.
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
# comments out, the descriptors' minor version masked
normalize() {
  grep -v '^#' "$1" | awk '$1 == "desc" { $4 = substr($4, 1, 4) "xxxx" } { print }'
}
normalize tests/fixtures/mister/compositor_model.txt >"$tmp/old.norm"
normalize "$tmp/new.txt" >"$tmp/new.norm"
if ! diff -u "$tmp/old.norm" "$tmp/new.norm" >"$tmp/diff"; then
  echo "$0: tests/fixtures/mister/compositor_model.txt differs from $menu's model:" >&2
  head -40 "$tmp/diff" >&2
  exit 1
fi
echo "compositor ABI fixture matches $menu ($(git -C "$menu" rev-parse --short HEAD 2>/dev/null || echo 'not a git checkout'))"
