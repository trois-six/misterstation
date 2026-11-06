#!/bin/sh
# Runs the reference EmulationStation headless under Xvfb on a copy of the
# fixture home (tools/es-reference/fixtures/home + the pinned carbon theme),
# takes a screenshot of the X screen, then asks ES to quit (SIGTERM, which
# SDL turns into SDL_QUIT) and checks that it exits with status 0.
#
#   tools/es-reference/run-es-headless.sh [OUT.png] [SECONDS] [-- ES ARGS...]
#
# Environment: ES_REFERENCE_DIR (default target/es-reference),
# ES_RESOLUTION (default "1280 720"), ES_KEYS (xdotool key names sent one by
# one, 0.5 s apart, before the screenshot, e.g. "Right Return"), ES_GL_DUMP
# (a directory: ES runs with tools/es-reference/gl-draw-dump.c preloaded,
# which leaves there the draw calls of the last frame, frame.txt, and the
# RGBA textures uploaded).
# Needs xvfb, x11-apps (xwd), imagemagick (convert) and xdotool, plus a C
# compiler for ES_GL_DUMP.
set -eu
cd "$(dirname "$0")/../.."
root_dir=$(pwd)
out_dir=${ES_REFERENCE_DIR:-$root_dir/target/es-reference}
es=$out_dir/src/emulationstation
shot=${1:-$out_dir/screenshot.png}
seconds=${2:-5}
[ $# -ge 2 ] && shift 2 || shift $#
[ "${1:-}" = "--" ] && shift
resolution=${ES_RESOLUTION:-1280 720}

if [ ! -x "$es" ]; then
  echo "missing $es: run scripts/build-es-reference.sh" >&2
  exit 1
fi

preload=
if [ -n "${ES_GL_DUMP:-}" ]; then
  mkdir -p "$ES_GL_DUMP"
  ES_GL_DUMP=$(cd "$ES_GL_DUMP" && pwd)
  export ES_GL_DUMP
  preload=$out_dir/gl-draw-dump.so
  if [ ! "$preload" -nt tools/es-reference/gl-draw-dump.c ]; then
    cc -O1 -shared -fPIC -o "$preload" tools/es-reference/gl-draw-dump.c -ldl
  fi
fi

home=$(mktemp -d)
trap 'rm -rf "$home"' EXIT
cp -R tools/es-reference/fixtures/home/. "$home/"
if [ -d "$out_dir/themes/carbon" ]; then
  mkdir -p "$home/.emulationstation/themes"
  ln -s "$out_dir/themes/carbon" "$home/.emulationstation/themes/carbon"
fi

# Keep ES off the desktop session: X11 only (SDL would pick Wayland when
# WAYLAND_DISPLAY is set and render outside Xvfb), no sound, and Mesa's
# llvmpipe rasterizer so screenshots do not depend on the host GPU.
unset WAYLAND_DISPLAY EGL_PLATFORM
export SDL_VIDEODRIVER=x11 SDL_VIDEO_DRIVER=x11
export SDL_AUDIODRIVER=dummy SDL_AUDIO_DRIVER=dummy
export LIBGL_ALWAYS_SOFTWARE=1

# The inner script runs with DISPLAY set by xvfb-run.
# shellcheck disable=SC2016
inner='
es=$1 home=$2 shot=$3 seconds=$4 keys=$5 w=$6 h=$7 preload=$8
shift 8
LD_PRELOAD=$preload "$es" --home "$home" --windowed --resolution "$w" "$h" --no-splash "$@" &
pid=$!
sleep "$seconds"
if ! kill -0 "$pid" 2>/dev/null; then
  wait "$pid" || true
  echo "emulationstation exited early" >&2
  exit 1
fi
for k in $keys; do
  xdotool key "$k"
  sleep 0.5
done
# let transitions (fades, slides) finish
sleep "${ES_SETTLE:-2}"
xwd -root -silent | convert xwd:- "png:$shot"
kill -TERM "$pid"
wait "$pid"
'
# shellcheck disable=SC2086
set +e
xvfb-run -a -s "-screen 0 ${resolution% *}x${resolution#* }x24" \
  sh -c "$inner" sh "$es" "$home" "$shot" "$seconds" "${ES_KEYS:-}" $resolution "$preload" "$@"
status=$?
set -e
if [ -f "$home/.emulationstation/es_log.txt" ]; then
  cp "$home/.emulationstation/es_log.txt" "$out_dir/es_log.txt"
fi
if [ $status -ne 0 ]; then
  echo "emulationstation failed (status $status), log: $out_dir/es_log.txt" >&2
  exit $status
fi
echo "screenshot: $shot (log: $out_dir/es_log.txt)"
