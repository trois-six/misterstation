#!/bin/sh
# Builds a minimal static FFmpeg (libavformat, libavcodec, libswscale,
# libswresample, libavutil) for the DE10-Nano target
# (armv7-unknown-linux-musleabihf, Cortex-A9 with NEON), with zig cc as the
# C compiler, so that `cargo zigbuild --target armv7-unknown-linux-musleabihf
# --features ffmpeg` can link the FFmpeg video backend statically.
#
# Only what scraped video snaps use is enabled: the mp4/mov, matroska/webm,
# avi, flv, mpeg-ps/ts and ogg demuxers, the h264, hevc, mpeg4 (xvid/divx),
# msmpeg4, mpeg1/2, vp8, vp9 and theora video decoders and the aac, mp3,
# mp2, ac3, vorbis, opus and pcm audio decoders, plus the file protocol.
#
# Usage: scripts/build-ffmpeg-armv7.sh [prefix]
#   prefix defaults to target/ffmpeg/armv7-unknown-linux-musleabihf; the
#   build writes the libraries and headers there, and pkgconfig files in
#   prefix/lib/pkgconfig. Point the Rust build at it with
#   FFMPEG_DIR=<prefix> (see build.rs).
#
# Requirements: curl, make, a POSIX shell, python-zig (or ZIG=<zig binary>)
# and llvm-nm. No network access is needed when the tarball is already in
# target/ffmpeg/.
set -eu

FFMPEG_VERSION=9.0.2
FFMPEG_SHA256=8c3850283eb25fa026482078a04051e0be17347b09ef81a0849bec15a96e002e

cd "$(dirname "$0")/.."
root=$(pwd)
prefix=${1:-$root/target/ffmpeg/armv7-unknown-linux-musleabihf}
work=$root/target/ffmpeg
zig=${ZIG:-python-zig}
nm=${NM:-llvm-nm}
jobs=${JOBS:-$(nproc 2>/dev/null || echo 4)}

mkdir -p "$work" "$prefix"
tarball=$work/ffmpeg-$FFMPEG_VERSION.tar.xz
if [ ! -f "$tarball" ]; then
  curl -sSfL -o "$tarball.part" "https://ffmpeg.org/releases/ffmpeg-$FFMPEG_VERSION.tar.xz"
  mv "$tarball.part" "$tarball"
fi
echo "$FFMPEG_SHA256  $tarball" | sha256sum -c -

src=$work/ffmpeg-$FFMPEG_VERSION
rm -rf "$src"
tar -C "$work" -xJf "$tarball"

# zig's driver takes the subcommand first: wrap it so configure sees plain
# cc / ar / ranlib commands. The CPU is set here and not with configure's
# --cpu: zig reads FFmpeg's `-mcpu=cortex-a9` as "cortex minus a9".
bin=$work/bin
mkdir -p "$bin"
cat >"$bin/zcc" <<EOF
#!/bin/sh
exec $zig cc -target arm-linux-musleabihf -mcpu=cortex_a9+neon "\$@"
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
./configure \
  --prefix="$prefix" \
  --enable-cross-compile \
  --arch=arm \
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
  --enable-neon \
  --enable-vfp \
  --disable-thumb \
  --disable-runtime-cpudetect \
  --disable-autodetect \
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
make -j"$jobs"
make install
echo "FFmpeg $FFMPEG_VERSION installed in $prefix"
