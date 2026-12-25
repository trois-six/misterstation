#!/bin/sh
# Builds the reference EmulationStation (RetroPie fork, the commit
# MiSTerStation ports) and the differential-test harness compiled from its
# sources. See docs/es-reference.md.
#
#   target/es-reference/src                    pinned ES checkout (+ pugixml)
#   target/es-reference/src/emulationstation   the ES binary (ES's CMake puts
#                                              executables in the source tree)
#   target/es-reference/build                  ES CMake build tree
#   target/es-reference/harness-build/es-harness  the harness binary
#   target/es-reference/themes/carbon          pinned RetroPie carbon theme
#   target/es-reference/freetype               FreeType ES and the harness
#                                              link (see below)
#   target/es-reference/freeimage3             FreeImage 3, when the system
#                                              has none (see below)
#
# Idempotent: an existing checkout at the right commit is reused and CMake
# rebuilds only what changed. Environment:
#   ES_REFERENCE_DIR   output root (default: target/es-reference)
#   ES_REFERENCE_REPO  ES repository URL or local path (default: GitHub)
#   ES_REFERENCE_JOBS  parallel build jobs (default: nproc)
#   ES_REFERENCE_SKIP_ES=1     build only the harness
#   ES_REFERENCE_SKIP_THEME=1  do not fetch the carbon theme
#   ES_REFERENCE_SYSTEM_FREETYPE=1  link the system FreeType instead of the
#                              one MiSTerStation bundles
#
# FreeType: by default ES and the harness are linked against the FreeType
# sources MiSTerStation itself compiles (third_party/freetype/freetype2:
# FreeType 2.13.2 with backported security fixes), built statically under
# target/es-reference/freetype. Glyph bitmaps and metrics then come from
# the same FreeType on both sides, so text comparisons (and later golden
# screenshots) test the port, not the distribution's FreeType version.
#
# FreeImage: ES is written for FreeImage 3, and does not compile with
# FreeImage 4, which has replaced it in Debian. Without a system
# FreeImage 3 (`pkg-config freeimage`), the last Debian packages of it are
# fetched from snapshot.debian.org (amd64, checksums below) and unpacked
# under target/es-reference/freeimage3, nothing installed; without a network,
# put both .deb files there first. The programs find it by their rpath.
#
# Debian packages: git cmake pkg-config g++ libsdl2-dev libfreeimage-dev
# libfreetype-dev libcurl4-openssl-dev rapidjson-dev libasound2-dev
# libgl1-mesa-dev libvlc-dev (plus xvfb to run ES headless).
set -eu
cd "$(dirname "$0")/.."
root_dir=$(pwd)

es_commit=3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7
pugixml_commit=ee86beb30e4973f5feffe3ce63bfa4fbadf72f38 # v1.15, ES's submodule
carbon_commit=b09973e0b0c589cb11fe772c169a6ff5d588b390

out=${ES_REFERENCE_DIR:-$root_dir/target/es-reference}
repo=${ES_REFERENCE_REPO:-https://github.com/RetroPie/EmulationStation}
jobs=${ES_REFERENCE_JOBS:-$(nproc)}
src=$out/src
patches=$root_dir/tools/es-reference/patches

mkdir -p "$out"

# Fetches one commit of a repository into a directory (shallow when the
# server allows it).
fetch_commit() { # dir url commit
  if [ ! -d "$1/.git" ]; then
    git init -q "$1"
    git -C "$1" remote add origin "$2"
  fi
  if [ "$(git -C "$1" rev-parse -q --verify HEAD 2>/dev/null || true)" != "$3" ]; then
    git -C "$1" fetch -q --depth 1 origin "$3" || git -C "$1" fetch -q origin
    git -C "$1" -c advice.detachedHead=false checkout -q -f "$3"
  fi
}

# Removes a CMake build tree made from another source folder or at another
# place (this repository moved, or its bundled FreeType did): CMake refuses
# to reuse it.
drop_stale_tree() { # source build
  [ -f "$2/CMakeCache.txt" ] || return 0
  grep -qxF "CMAKE_HOME_DIRECTORY:INTERNAL=$1" "$2/CMakeCache.txt" &&
    grep -qxF "CMAKE_CACHEFILE_DIR:INTERNAL=$2" "$2/CMakeCache.txt" ||
    rm -rf "$2"
}

# 1. Sources at the pinned commits, with the build patches applied once.
stamp=$src/.misterstation-patched
patch_id=$es_commit
for p in "$patches"/*.patch; do
  [ -e "$p" ] && patch_id="$patch_id $(basename "$p"):$(cksum <"$p" | cut -d' ' -f1)"
done
if [ ! -f "$stamp" ] || [ "$(cat "$stamp")" != "$patch_id" ]; then
  fetch_commit "$src" "$repo" "$es_commit"
  git -C "$src" reset -q --hard "$es_commit"
  git -C "$src" clean -q -fd -e external/pugixml
  # The submodule is fetched by commit, whatever .gitmodules says.
  fetch_commit "$src/external/pugixml" https://github.com/zeux/pugixml "$pugixml_commit"
  for p in "$patches"/*.patch; do
    [ -e "$p" ] || continue
    echo "applying $(basename "$p")"
    git -C "$src" apply "$p"
  done
  echo "$patch_id" >"$stamp"
fi

# Common CMake configuration: Release, desktop OpenGL 2.1 renderer (the
# Renderer_GL21 of RetroPie's desktop builds, which MiSTerStation's `gl`
# feature ports), ES's bundled pugixml (never a system one), no CEC, RPI or
# OMX. CMAKE_POLICY_VERSION_MINIMUM lets CMake >= 4 configure the old
# cmake_minimum_required() calls of nanosvg and es-core/es-app.
# -ffp-contract=off: no fused multiply-adds, which GCC makes on ARM (not
# on x86-64 without FMA, where the option changes nothing): their single
# rounding moved nanosvg's edges, and 3 carbon SVGs differed from
# MiSTerStation's (Rust does not fuse) by 17-55 pixels on aarch64.
set -- -DCMAKE_BUILD_TYPE=Release -DGL=ON -DUSE_GL21=ON \
  -DCMAKE_DISABLE_FIND_PACKAGE_pugixml=ON -DCMAKE_POLICY_VERSION_MINIMUM=3.5 \
  -DCMAKE_C_FLAGS=-ffp-contract=off -DCMAKE_CXX_FLAGS=-ffp-contract=off

# 2. The carbon theme (RetroPie's default) for runtime checks.
if [ "${ES_REFERENCE_SKIP_THEME:-0}" != 1 ]; then
  fetch_commit "$out/themes/carbon" https://github.com/RetroPie/es-theme-carbon "$carbon_commit"
  echo "fetched $out/themes/carbon"
fi

# 3. FreeType, from the sources MiSTerStation compiles.
if [ "${ES_REFERENCE_SYSTEM_FREETYPE:-0}" != 1 ]; then
  ft_src=$root_dir/third_party/freetype/freetype2
  ft=$out/freetype
  drop_stale_tree "$ft_src" "$out/freetype-build"
  if ! { cmake -S "$ft_src" -B "$out/freetype-build" -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_INSTALL_PREFIX="$ft" -DCMAKE_POSITION_INDEPENDENT_CODE=ON \
    -DBUILD_SHARED_LIBS=OFF -DFT_DISABLE_ZLIB=ON -DFT_DISABLE_BZIP2=ON \
    -DFT_DISABLE_PNG=ON -DFT_DISABLE_HARFBUZZ=ON -DFT_DISABLE_BROTLI=ON \
    -DCMAKE_POLICY_VERSION_MINIMUM=3.5 &&
    cmake --build "$out/freetype-build" -j "$jobs" &&
    cmake --install "$out/freetype-build"; } >"$out/freetype.log" 2>&1; then
    tail -n 80 "$out/freetype.log"
    exit 1
  fi
  echo "built FreeType from $ft_src"
  set -- "$@" -DFREETYPE_LIBRARY="$ft/lib/libfreetype.a" \
    -DFREETYPE_LIBRARY_RELEASE="$ft/lib/libfreetype.a" \
    -DFREETYPE_INCLUDE_DIR_ft2build="$ft/include/freetype2" \
    -DFREETYPE_INCLUDE_DIR_freetype2="$ft/include/freetype2"
else
  # forget a previously configured bundled FreeType
  set -- "$@" -UFREETYPE_LIBRARY -UFREETYPE_LIBRARY_RELEASE \
    -UFREETYPE_INCLUDE_DIR_ft2build -UFREETYPE_INCLUDE_DIR_freetype2
fi

# 4. FreeImage 3: the system's, else Debian's last packages. The header
# tells the version where the package has no freeimage.pc (Ubuntu's).
fi_version=3.18.0+ds2-11+b5
fetch_deb() { # dir file sha1 (the name of the archive's file) sha256
  if ! echo "$4  $1/$2" | sha256sum -c --status 2>/dev/null; then
    curl -fsSL -m 120 -o "$1/$2.part" "https://snapshot.debian.org/file/$3"
    if ! echo "$4  $1/$2.part" | sha256sum -c --status; then
      echo "$0: $2 from snapshot.debian.org does not have the expected checksum" >&2
      exit 1
    fi
    mv "$1/$2.part" "$1/$2"
  fi
  dpkg-deb -x "$1/$2" "$1/root"
}
fi_system=$(pkg-config --modversion freeimage 2>/dev/null ||
  printf '#include <FreeImage.h>\nFREEIMAGE_MAJOR_VERSION.\n' | cc -E -P - 2>/dev/null | tail -n 1)
case "$fi_system" in
  3.* | "3 .")
    # forget previously configured private ones
    set -- "$@" -UFreeImage_INCLUDE_DIR -UFreeImage_LIBRARY_REL -UCMAKE_BUILD_RPATH
    ;;
  *)
    multiarch=x86_64-linux-gnu
    if [ "$(dpkg --print-architecture)" != amd64 ]; then
      echo "$0: no FreeImage 3 on this system (libfreeimage-dev 3.x), and only amd64 has a private one" >&2
      exit 1
    fi
    fi=$out/freeimage3
    mkdir -p "$fi"
    fetch_deb "$fi" "libfreeimage3_${fi_version}_amd64.deb" \
      2cad5f18fbed5e9e7061106c417729ebeae0bd74 \
      c636fa6c7ed48e53c8c65a8c7541e10b4b743568eea5570786c96c801b2a42de
    fetch_deb "$fi" "libfreeimage-dev_${fi_version}_amd64.deb" \
      0ac4dab4991b9d53029aa5e633773c4e3a2cc683 \
      40f5e8de0b64c3bc0b91a27ee18aede6176ad5820eb943d584017059f7310c2c
    fi_lib=$fi/root/usr/lib/$multiarch
    set -- "$@" -DFreeImage_INCLUDE_DIR="$fi/root/usr/include" \
      -DFreeImage_LIBRARY_REL="$fi_lib/libfreeimage.so" -DCMAKE_BUILD_RPATH="$fi_lib"
    echo "using FreeImage $fi_version from $fi"
    ;;
esac

# 5. EmulationStation itself.
if [ "${ES_REFERENCE_SKIP_ES:-0}" != 1 ]; then
  drop_stale_tree "$src" "$out/build"
  if ! { cmake -S "$src" -B "$out/build" "$@" &&
    cmake --build "$out/build" --target emulationstation -j "$jobs"; } >"$out/build.log" 2>&1; then
    tail -n 80 "$out/build.log"
    exit 1
  fi
  echo "built $src/emulationstation"
fi

# 6. The differential harness (ES sources + tools/es-reference/harness).
drop_stale_tree "$root_dir/tools/es-reference/harness" "$out/harness-build"
if ! { cmake -S "$root_dir/tools/es-reference/harness" -B "$out/harness-build" \
  -DES_SOURCE_DIR="$src" "$@" &&
  cmake --build "$out/harness-build" --target es-harness -j "$jobs"; } >"$out/harness-build.log" 2>&1; then
  tail -n 80 "$out/harness-build.log"
  exit 1
fi
echo "built $out/harness-build/es-harness"
