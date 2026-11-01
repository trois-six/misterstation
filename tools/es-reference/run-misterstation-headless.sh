#!/bin/sh
# Runs MiSTerStation headless under Xvfb on the reference fixture home (two
# systems, fake ROMs, carbon theme), optionally sends keys with xdotool,
# takes a screenshot and stops it. Mirrors run-es-headless.sh so both
# screenshots can be compared.
#
#   tools/es-reference/run-misterstation-headless.sh [shot.png] [seconds] [-- args]
#   ES_KEYS="Right Return" ...   keys sent before the screenshot
set -eu
cd "$(dirname "$0")/../.."
root_dir=$(pwd)
out_dir=${ES_REFERENCE_DIR:-$root_dir/target/es-reference}
bin=${MISTERSTATION_BIN:-$root_dir/target/release/misterstation}
shot=${1:-$out_dir/misterstation-screenshot.png}
seconds=${2:-5}
[ $# -ge 2 ] && shift 2 || shift $#
[ "${1:-}" = "--" ] && shift
resolution=${ES_RESOLUTION:-1280 720}

if [ ! -x "$bin" ]; then
  echo "missing $bin: run cargo build --release" >&2
  exit 1
fi

home=$(mktemp -d)
runtime=$(mktemp -d)
trap 'rm -rf "$home" "$runtime"' EXIT
cp -R tools/es-reference/fixtures/home/. "$home/"
if [ -d "$out_dir/themes/carbon" ]; then
  mkdir -p "$home/.emulationstation/themes"
  ln -s "$out_dir/themes/carbon" "$home/.emulationstation/themes/carbon"
fi

# Keep the window off the user's Wayland session; Xvfb has no X input
# method, which minifb's XOpenIM needs unless disabled.
unset WAYLAND_DISPLAY
export XDG_RUNTIME_DIR=$runtime XMODIFIERS=@im=none
export SDL_VIDEODRIVER=x11 SDL_AUDIODRIVER=dummy LIBGL_ALWAYS_SOFTWARE=1

inner='
bin=$1 home=$2 shot=$3 seconds=$4 keys=$5 w=$6 h=$7
shift 7
"$bin" --home "$home" --windowed --resolution "$w" "$h" --no-splash "$@" &
pid=$!
sleep "$seconds"
if ! kill -0 "$pid" 2>/dev/null; then
  wait "$pid" || true
  echo "misterstation exited early" >&2
  exit 1
fi
for k in $keys; do
  xdotool key "$k"
  sleep 0.7
done
# let transitions (fades, slides) finish
sleep "${ES_SETTLE:-2}"
xwd -root -silent | convert xwd:- "png:$shot"
kill -TERM "$pid"
wait "$pid" || true
'
xvfb-run -a -s "-screen 0 ${resolution% *}x${resolution#* }x24" \
  sh -c "$inner" sh "$bin" "$home" "$shot" "$seconds" "${ES_KEYS:-}" $resolution "$@"
if [ -f "$home/.emulationstation/es_log.txt" ]; then
  cp "$home/.emulationstation/es_log.txt" "$out_dir/misterstation_log.txt"
fi
echo "screenshot: $shot (log: $out_dir/misterstation_log.txt)"
