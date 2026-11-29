#!/bin/sh
# Builds a minimal static FFmpeg (libavformat, libavcodec, libswscale,
# libswresample, libavutil) for one of the ARM targets, with zig cc as the
# C compiler, so that `cargo zigbuild --target <target> --features ffmpeg`
# can link the FFmpeg video backend statically:
#
# * armv7-unknown-linux-musleabihf: the DE10-Nano (Cortex-A9 with NEON);
# * aarch64-unknown-linux-gnu: Raspberry Pi 3/4/5 and Batocera on Pi
#   (generic ARMv8-A, glibc $GLIBC, default 2.17: the version
#   scripts/build-aarch64.sh links the binary against).
#
# Only what scraped video snaps use is enabled: the mp4/mov, matroska/webm,
# avi, flv, mpeg-ps/ts and ogg demuxers, the h264, hevc, mpeg4 (xvid/divx),
# msmpeg4, mpeg1/2, vp8, vp9 and theora video decoders and the aac, mp3,
# mp2, ac3, vorbis, opus and pcm audio decoders, plus the file protocol.
# Both targets get the same FFmpeg and the same configure flags, except the
# architecture ones.
#
# Usage: scripts/build-ffmpeg.sh <target> [prefix]
#   prefix defaults to target/ffmpeg/<target>; the build writes the
#   libraries and headers there, and pkgconfig files in prefix/lib/pkgconfig.
#   build.rs finds that default prefix by itself; point the Rust build at
#   another one with FFMPEG_DIR=<prefix>. prefix/zig-target records the
#   zig target (with its glibc version) the libraries were built for. The
#   source tree is deleted once installed; the tarball stays in
#   target/ffmpeg/.
#
# Requirements: curl, make, a POSIX shell, python-zig (or ZIG=<zig binary>)
# and llvm-nm. No network access is needed when the tarball is already in
# target/ffmpeg/.
#
# Usage: scripts/build-ffmpeg.sh --source [dir]
#   only fetches the source tarball into target/ffmpeg/ (unless it is
#   there), checks its SHA-256 and, when dir is given, copies it there
#   with a <tarball>.sha256 file: the release workflow attaches it to the
#   release (the LGPL's corresponding source, see LICENSES/FFmpeg.txt).
#   Prints the tarball's path.
set -eu

FFMPEG_VERSION=9.0.3
FFMPEG_SHA256=ca9648b3add91f598ae8fecdddc18d8e58adc210efff22fd14a3ed39664aa7da

if [ $# -lt 1 ]; then
  echo "usage: $0 <armv7-unknown-linux-musleabihf|aarch64-unknown-linux-gnu> [prefix]" >&2
  echo "       $0 --source [dir]" >&2
  exit 2
fi
target=$1

# The pinned source tarball in $work, downloaded once, checked every time.
fetch_source() {
  mkdir -p "$work"
  tarball=$work/ffmpeg-$FFMPEG_VERSION.tar.xz
  if [ ! -f "$tarball" ]; then
    curl -sSfL -o "$tarball.part" "https://ffmpeg.org/releases/ffmpeg-$FFMPEG_VERSION.tar.xz"
    mv "$tarball.part" "$tarball"
  fi
  echo "$FFMPEG_SHA256  $tarball" | sha256sum -c - >&2
}

if [ "$target" = --source ]; then
  cd "$(dirname "$0")/.."
  work=$(pwd)/target/ffmpeg
  fetch_source
  if [ -n "${2:-}" ]; then
    mkdir -p "$2"
    cp "$tarball" "$2/"
    (cd "$2" && sha256sum "ffmpeg-$FFMPEG_VERSION.tar.xz" >"ffmpeg-$FFMPEG_VERSION.tar.xz.sha256")
  fi
  echo "$tarball"
  exit 0
fi

# zig's driver takes the subcommand first: the wrappers below make it look
# like plain cc / ar / ranlib commands to configure. The CPU is set in the
# wrapper and not with configure's --cpu: zig reads FFmpeg's
# `-mcpu=cortex-a9` as "cortex minus a9".
case $target in
  armv7-unknown-linux-musleabihf)
    zig_target=arm-linux-musleabihf
    zig_cpu=cortex_a9+neon
    arch=arm
    arch_flags="--enable-neon --enable-vfp --disable-thumb"
    ;;
  aarch64-unknown-linux-gnu)
    # Generic ARMv8-A (NEON is part of it): the Raspberry Pi SoCs have no
    # crypto extensions, which LLVM's cortex_a53/a72/a76 CPUs assume.
    zig_target=aarch64-linux-gnu.${GLIBC:-2.17}
    zig_cpu=generic
    arch=aarch64
    arch_flags="--enable-neon"
    ;;
  *)
    echo "$0: unsupported target $target" >&2
    exit 2
    ;;
esac

cd "$(dirname "$0")/.."
root=$(pwd)
prefix=${2:-$root/target/ffmpeg/$target}
work=$root/target/ffmpeg
zig=${ZIG:-python-zig}
nm=${NM:-llvm-nm}
jobs=${JOBS:-$(nproc 2>/dev/null || echo 4)}

mkdir -p "$prefix"
fetch_source

build=$work/build-$target
src=$build/ffmpeg-$FFMPEG_VERSION
rm -rf "$build"
mkdir -p "$build"
tar -C "$build" -xJf "$tarball"

bin=$build/bin
mkdir -p "$bin"
cat >"$bin/zcc" <<EOF
#!/bin/sh
exec $zig cc -target $zig_target -mcpu=$zig_cpu "\$@"
EOF
cat >"$bin/zar" <<EOF
#!/bin/sh
exec $zig ar "\$@"
EOF
cat >"$bin/zranlib" <<EOF
#!/bin/sh
exec $zig ranlib "\$@"
EOF
chmod +x "$bin/zcc" "$bin/zar" "$bin/zranlib"

cd "$src"
# shellcheck disable=SC2086 # $arch_flags is a list of flags
./configure \
  --prefix="$prefix" \
  --enable-cross-compile \
  --arch="$arch" \
  --target-os=linux \
  --cc="$bin/zcc" \
  --as="$bin/zcc" \
  --ld="$bin/zcc" \
  --ar="$bin/zar" \
  --ranlib="$bin/zranlib" \
  --nm="$nm" \
  --pkg-config=false \
  --enable-static \
  --disable-shared \
  --enable-pic \
  $arch_flags \
  --disable-runtime-cpudetect \
  --disable-autodetect \
  --disable-iconv \
  --disable-programs \
  --disable-doc \
  --disable-debug \
  --disable-network \
  --disable-avdevice \
  --disable-avfilter \
  --disable-everything \
  --enable-avformat \
  --enable-avcodec \
  --enable-swscale \
  --enable-swresample \
  --enable-protocol=file \
  --enable-demuxer=mov,matroska,avi,flv,mpegps,mpegts,mpegvideo,ogg,h264,hevc,m4v \
  --enable-decoder=h264,hevc,mpeg4,msmpeg4v1,msmpeg4v2,msmpeg4v3,mpeg1video,mpeg2video,vp8,vp9,theora \
  --enable-decoder=aac,aac_latm,mp3,mp3float,mp2,mp2float,ac3,vorbis,opus,pcm_s16le,pcm_s16be,pcm_u8,adpcm_ima_wav,adpcm_ms \
  --enable-parser=h264,hevc,mpeg4video,mpegvideo,vp8,vp9,aac,aac_latm,mpegaudio,ac3,vorbis,opus \
  --enable-bsf=h264_mp4toannexb,hevc_mp4toannexb,vp9_superframe_split \
  --extra-cflags="-O2"
# glibc before 2.32 still exports sysctl(2), so configure finds it with
# zig's old glibc stubs, but zig ships no <sys/sysctl.h> (removed from
# glibc 2.32); FFmpeg calls sysctl on the BSDs only: turn it off.
case $zig_target in
  *-gnu*) sed -i 's/^#define HAVE_SYSCTL 1$/#define HAVE_SYSCTL 0/' config.h ;;
esac
make -j"$jobs"
make install
echo "$zig_target" >"$prefix/zig-target"
cd "$root"
rm -rf "$build"
echo "FFmpeg $FFMPEG_VERSION for $target installed in $prefix"
