#!/bin/sh
# Runs the reference EmulationStation or MiSTerStation on a GPU without any
# display: SDL's offscreen video driver renders through EGL on the device
# ES_GPU names (EGL_EXT_platform_device, see `eglinfo -B`, "Device
# platform"), into a pbuffer nobody shows, so the desktop session is left
# alone. tools/es-reference/gpu-offscreen.c (preloaded) keeps the last frame
# presented and injects the keys, since there is no X server for xwd and
# xdotool. Same fixture home, keys and timing as run-es-headless.sh and
# run-misterstation-headless.sh.
#
#   tools/es-reference/run-gpu-offscreen.sh es|ms OUT.png [SECONDS] [-- ARGS...]
#
# Environment: ES_GPU (EGL device index, default 0), ES_REFERENCE_DIR,
# ES_RESOLUTION, ES_KEYS (SDL key names: Return, Down, F5...), ES_SETTLE,
# ES_GL_DUMP (es only, as in run-es-headless.sh), MISTERSTATION_BIN (a build
# with the `gl` feature), MS_RENDERER (ms only: gl, the default, or
# software), ES_SPLASH=1 (keep the loading screen: no --no-splash),
# ES_EXTRA_SETTINGS (lines appended to the home's es_settings.cfg, e.g.
# '<string name="PowerSaverMode" value="default" />'). The GL vendor,
# renderer and version used are printed.
# Needs a C compiler, libsdl2-dev (headers), imagemagick (convert), and
# read-write access to the GPU's render node (/dev/dri/renderD*).
set -eu
cd "$(dirname "$0")/../.."
root_dir=$(pwd)
out_dir=${ES_REFERENCE_DIR:-$root_dir/target/es-reference}
which=${1:?usage: run-gpu-offscreen.sh es|ms OUT.png [SECONDS] [-- ARGS...]}
shot=${2:?usage: run-gpu-offscreen.sh es|ms OUT.png [SECONDS] [-- ARGS...]}
seconds=${3:-5}
if [ $# -ge 3 ]; then shift 3; else shift $#; fi
[ "${1:-}" = "--" ] && shift
resolution=${ES_RESOLUTION:-1280 720}
w=${resolution% *}
h=${resolution#* }

preload=$out_dir/gpu-offscreen.so
mkdir -p "$out_dir"
if [ ! "$preload" -nt tools/es-reference/gpu-offscreen.c ]; then
  # shellcheck disable=SC2046
  cc -O1 -shared -fPIC $(pkg-config --cflags sdl2) -o "$preload" \
    tools/es-reference/gpu-offscreen.c -ldl -lpthread
fi

case $which in
  es)
    bin=$out_dir/src/emulationstation
    if [ -n "${ES_GL_DUMP:-}" ]; then
      mkdir -p "$ES_GL_DUMP"
      ES_GL_DUMP=$(cd "$ES_GL_DUMP" && pwd)
      export ES_GL_DUMP
      if [ ! "$out_dir/gl-draw-dump.so" -nt tools/es-reference/gl-draw-dump.c ]; then
        cc -O1 -shared -fPIC -o "$out_dir/gl-draw-dump.so" tools/es-reference/gl-draw-dump.c -ldl
      fi
      preload="$out_dir/gl-draw-dump.so $preload"
    fi
    log_name=es_log.txt
    ;;
  ms)
    bin=${MISTERSTATION_BIN:-$root_dir/target/release/misterstation}
    set -- --video sdl --renderer "${MS_RENDERER:-gl}" "$@"
    log_name=misterstation_log.txt
    ;;
  *)
    echo "usage: run-gpu-offscreen.sh es|ms OUT.png [SECONDS] [-- ARGS...]" >&2
    exit 2
    ;;
esac
if [ ! -x "$bin" ]; then
  echo "missing $bin" >&2
  exit 1
fi

home=$(mktemp -d)
run=$(mktemp -d)
pid=
cleanup() {
  [ -n "$pid" ] && kill -KILL "$pid" 2>/dev/null
  rm -rf "$home" "$run"
}
trap cleanup EXIT
cp -R tools/es-reference/fixtures/home/. "$home/"
if [ -d "$out_dir/themes/carbon" ]; then
  mkdir -p "$home/.emulationstation/themes"
  ln -s "$out_dir/themes/carbon" "$home/.emulationstation/themes/carbon"
fi
if [ -n "${ES_EXTRA_SETTINGS:-}" ]; then
  printf '%s\n' "$ES_EXTRA_SETTINGS" >>"$home/.emulationstation/es_settings.cfg"
fi
splash=--no-splash
[ "${ES_SPLASH:-0}" = 1 ] && splash=
mkfifo "$run/commands"
: >"$run/done"

# No display server at all: nothing can reach the desktop session.
unset DISPLAY WAYLAND_DISPLAY EGL_PLATFORM LIBGL_ALWAYS_SOFTWARE
export SDL_VIDEODRIVER=offscreen SDL_VIDEO_DRIVER=offscreen
export SDL_AUDIODRIVER=dummy SDL_AUDIO_DRIVER=dummy
export SDL_HINT_EGL_DEVICE="${ES_GPU:-0}"
export XDG_RUNTIME_DIR="$run" XMODIFIERS=@im=none

# shellcheck disable=SC2086 # $splash: no word or one
GPU_OFFSCREEN_FIFO=$run/commands GPU_OFFSCREEN_LOG=$run/done \
  GPU_OFFSCREEN_INFO=$run/gl-info LD_PRELOAD=$preload \
  "$bin" --home "$home" --windowed --resolution "$w" "$h" $splash "$@" &
pid=$!

# runs a command in the program and waits until it is done
send() {
  printf '%s\n' "$1" >&3
  i=0
  while ! grep -qxF -e "done $1" -e "failed $1" "$run/done"; do
    i=$((i + 1))
    if [ $i -gt 100 ]; then
      echo "no answer to \"$1\"" >&2
      return 1
    fi
    sleep 0.1
  done
  ! grep -qxF "failed $1" "$run/done"
}

sleep "$seconds"
if ! kill -0 "$pid" 2>/dev/null; then
  wait "$pid" || true
  pid=
  echo "$which exited early" >&2
  exit 1
fi
exec 3>"$run/commands"
for k in ${ES_KEYS:-}; do
  send "key $k"
  sleep 0.5
done
# let transitions (fades, slides) finish
sleep "${ES_SETTLE:-2}"
send "shot $run/shot.ppm"
exec 3>&-
convert "$run/shot.ppm" "png:$shot"
kill -TERM "$pid"
status=0
wait "$pid" || status=$?
pid=
if [ -f "$home/.emulationstation/es_log.txt" ]; then
  cp "$home/.emulationstation/es_log.txt" "$out_dir/$log_name"
fi
echo "GL: $(cat "$run/gl-info" 2>/dev/null || echo "none (software)")"
if [ "$which" = es ] && [ $status -ne 0 ]; then
  echo "emulationstation failed (status $status), log: $out_dir/$log_name" >&2
  exit $status
fi
echo "screenshot: $shot (log: $out_dir/$log_name)"
