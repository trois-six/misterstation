#!/bin/sh
# Packages a release tarball (reproducible: sorted members, fixed owner,
# dates from SOURCE_DATE_EPOCH, default the last commit's), with a
# SHA256SUMS file inside and <tarball>.sha256 next to it.
#
#   scripts/package-release.sh mister <binary> <out.tar.gz> [misterstation-menu.rbf]
#     The DE10-Nano release, laid out as resources/mister/install.sh
#     expects: misterstation (the armv7-unknown-linux-musleabihf binary),
#     resources/ (without resources/mister/), mister/es_systems.cfg,
#     mister/misterstation.sh, mister/setup.sh, install.sh, tools/convert_videos.py (the
#     video conversion tool users run on their computer, see
#     docs/video-conversion.md), tools/prepare_offline_update.py (the
#     offline update folder's tool, docs/MISTER.md "Offline updates") and,
#     when given, the menu core
#     misterstation-menu.rbf (built from the misterstation-menu
#     repository; install.sh keeps the installed one when it is absent).
#     The menu core is under the GPL: with it, MENU_SOURCE must name the
#     tag or commit of misterstation-menu it was built from; it goes into
#     LICENSES/menu-core-source.txt, beside its licence (menu-core.txt).
#
#   scripts/package-release.sh pi <binary> <out.tar.gz>
#     The Raspberry Pi / Batocera on Pi release: misterstation (the
#     aarch64-unknown-linux-gnu binary of scripts/build-aarch64.sh) and
#     resources/ (without resources/mister/).
#
# Both also hold the licences: LICENSE, LICENSES/ (ported code, fonts,
# data, FFmpeg, FreeType, musl for the DE10-Nano, the menu core with it,
# hayro's embedded data with the pdf feature) and the third-party notices of the binary,
# THIRD-PARTY-NOTICES.txt and THIRD-PARTY-NOTICES-rust-std.html, generated
# by tools/third-party-notices/third_party_notices.py for the tarball's
# target and features (the justfile's mister_features / pi_features):
# offline, from the crates the build put in the cargo registry; packaging
# fails when a crate's licence text cannot be found. Needs python3 and
# cargo.
#
# The tarball holds one top-level folder named after it (out.tar.gz ->
# out/). The binary's architecture is checked (ARM for mister, AArch64
# for pi), so a host binary is never shipped by mistake.
set -eu
cd "$(dirname "$0")/.."
usage() {
  echo "usage: $0 mister <binary> <out.tar.gz> [misterstation-menu.rbf]" >&2
  echo "       $0 pi <binary> <out.tar.gz>" >&2
  exit 2
}
[ $# -ge 3 ] || usage
kind=$1
binary=$2
out=$3
rbf=${4:-}
case $kind in
  mister) machine=40 target=armv7-unknown-linux-musleabihf ;;  # EM_ARM
  pi) machine=183 target=aarch64-unknown-linux-gnu ;;          # EM_AARCH64
  *) usage ;;
esac
# the shipped feature set, as the justfile builds it
features=$(sed -n "s/^${kind}_features := \"\(.*\)\"\$/\1/p" justfile)
if [ -z "$features" ]; then
  echo "$0: no ${kind}_features in the justfile" >&2
  exit 1
fi
[ "$kind" = mister ] || [ -z "$rbf" ] || usage
case $out in
  *.tar.gz) ;;
  *) echo "$0: the output must end in .tar.gz: $out" >&2; exit 2 ;;
esac
if [ ! -f "$binary" ]; then
  echo "$0: no binary at $binary" >&2
  exit 1
fi
# ELF e_machine, little-endian 16 bits at offset 18
magic=$(od -An -tx1 -N4 "$binary" | tr -d ' \n')
found=$(od -An -tu2 -j18 -N2 "$binary" | tr -d ' \n')
if [ "$magic" != 7f454c46 ] || [ "$found" != "$machine" ]; then
  echo "$0: $binary is not a $kind binary (ELF machine $found, expected $machine)" >&2
  exit 1
fi
if [ -n "$rbf" ] && [ ! -s "$rbf" ]; then
  echo "$0: no menu core at $rbf" >&2
  exit 1
fi
if [ -n "$rbf" ] && [ -z "${MENU_SOURCE:-}" ]; then
  echo "$0: MENU_SOURCE must name the tag or commit of misterstation-menu $rbf was built from" >&2
  exit 1
fi

name=$(basename "$out" .tar.gz)
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
dir=$stage/$name
mkdir -p "$dir"
install -m 0755 "$binary" "$dir/misterstation"
# resources/ as the binary reads it; resources/mister/ is the installer's
cp -R resources "$dir/resources"
rm -rf "$dir/resources/mister"
# licences: the repository's, then the binary's third-party notices
install -m 0644 LICENSE "$dir/LICENSE"
cp -R LICENSES "$dir/LICENSES"
# musl is linked into the DE10-Nano binary only (the Pi's uses glibc)
[ "$kind" = mister ] || rm "$dir/LICENSES/musl.txt"
# the menu core's licence and the source it was built from: only with it
if [ -n "$rbf" ]; then
  {
    echo "misterstation-menu.rbf"
    echo "sha256: $(sha256sum "$rbf" | cut -d' ' -f1)"
    echo "source: https://github.com/trois-six/misterstation-menu/tree/$MENU_SOURCE"
  } >"$dir/LICENSES/menu-core-source.txt"
else
  rm "$dir/LICENSES/menu-core.txt"
fi
# hayro's embedded data: only with the pdf feature
case ",$features," in
  *,pdf,*) ;;
  *) rm "$dir/LICENSES/hayro.txt" ;;
esac
python3 tools/third-party-notices/third_party_notices.py --target "$target" \
  --features "$features" --release "$name" --out-dir "$dir"
if [ "$kind" = mister ]; then
  mkdir -p "$dir/mister"
  install -m 0644 resources/mister/es_systems.cfg "$dir/mister/es_systems.cfg"
  install -m 0755 resources/mister/misterstation.sh "$dir/mister/misterstation.sh"
  install -m 0755 resources/mister/setup.sh "$dir/mister/setup.sh"
  install -m 0755 resources/mister/install.sh "$dir/install.sh"
  mkdir -p "$dir/tools"
  install -m 0755 tools/convert-videos/convert_videos.py "$dir/tools/convert_videos.py"
  install -m 0755 tools/offline-update/prepare_offline_update.py "$dir/tools/prepare_offline_update.py"
  if [ -n "$rbf" ]; then
    install -m 0644 "$rbf" "$dir/misterstation-menu.rbf"
  fi
fi
(cd "$dir" && find . -type f ! -name SHA256SUMS | LC_ALL=C sort | sed 's|^\./||' |
  while read -r f; do sha256sum "$f"; done >SHA256SUMS)

epoch=${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct 2>/dev/null || echo 0)}
mkdir -p "$(dirname "$out")"
tar -C "$stage" --sort=name --owner=0 --group=0 --numeric-owner \
  --mtime="@$epoch" --mode='u+rw,go+r,go-w' -cf - "$name" | gzip -9n >"$out"
(cd "$(dirname "$out")" && sha256sum "$(basename "$out")" >"$(basename "$out").sha256")
echo "$out: $(du -h "$out" | cut -f1), $(find "$dir" -type f | wc -l) files$([ -n "$rbf" ] && echo ', with the menu core')"
