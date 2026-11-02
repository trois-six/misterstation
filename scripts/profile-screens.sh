#!/bin/sh
# Per-screen measurement harness (wave 6): runs scripted scenarios on
# MiSTerStation and on the reference ES (target/es-reference) headless under
# Xvfb and collects frames, CPU, allocations, pixels drawn, RSS, file system
# syscalls, heap profiles and instruction counts.
#
#   scripts/profile-screens.sh [--tool stats|strace|heaptrack|callgrind|all]
#                              [--app ms|es|both] [--label NAME] SCENARIO|all...
#   scripts/profile-screens.sh summary LABEL
#   scripts/profile-screens.sh diff BEFORE AFTER [--app ms]
#   scripts/profile-screens.sh list
#
# Builds MiSTerStation first (`--profile profiling --features
# perf-stats,mister-system`, plus $MS_FEATURES, into $CARGO_TARGET_DIR)
# unless MS_BIN names a binary. mister-system is part of the DE10-Nano
# build; outside MiSTer mode its code is not reached.
# GL variant: MS_FEATURES=sdl,gl CARGO_TARGET_DIR=target/profile-gl \
#   scripts/profile-screens.sh --ms-name msgl --ms-args '--video sdl --renderer gl' ...
# Results: target/profile/LABEL/ (summary.md, summary.json, per-run folders).
# See docs/research/performance-baseline.md.
set -eu
cd "$(dirname "$0")/.."
case "${1:-}" in
summary | diff | list | homes | -h | --help)
  exec python3 tools/profile/profile_screens.py "$@"
  ;;
esac
target=${CARGO_TARGET_DIR:-target}
if [ -z "${MS_BIN:-}" ]; then
  CARGO_INCREMENTAL=0 cargo build --profile profiling \
    --features "perf-stats,mister-system${MS_FEATURES:+,$MS_FEATURES}"
fi
exec python3 tools/profile/profile_screens.py run \
  --ms-bin "${MS_BIN:-$target/profiling/misterstation}" "$@"
