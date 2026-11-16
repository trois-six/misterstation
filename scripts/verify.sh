#!/bin/bash
# The verification list of CLAUDE.md (`just verify`): three independent
# groups run in parallel, each with its own target directory so that their
# builds do not wait for each other's cargo lock:
#
#   host     just verify-host                  target/
#   armv7    just verify-armv7 build-mister    target/verify-armv7
#   aarch64  just verify-aarch64 build-pi      target/verify-aarch64
#
# plus the compositor ABI fixture against the menu core repository when it
# is checked out (MISTERSTATION_MENU_REPO, default ../misterstation-menu;
# a visible SKIPPED line otherwise). Each group's output goes to
# target/verify/<group>.log; the summary shows its test results, warnings,
# skips and failures, and the whole log's tail when the group failed.
#
# Usage: scripts/verify.sh [group...]   (default: host armv7 aarch64)
set -uo pipefail
cd "$(dirname "$0")/.."
groups=("$@")
[ ${#groups[@]} -gt 0 ] || groups=(host armv7 aarch64)
logs=target/verify
mkdir -p "$logs"
start=$(date +%s)

declare -A pids
for g in "${groups[@]}"; do
  case $g in
    host) dir=${CARGO_TARGET_DIR:-target} recipes=(verify-host) ;;
    armv7) dir=target/verify-armv7 recipes=(verify-armv7 build-mister) ;;
    aarch64) dir=target/verify-aarch64 recipes=(verify-aarch64 build-pi) ;;
    *) echo "$0: unknown group $g (host, armv7, aarch64)" >&2; exit 2 ;;
  esac
  CARGO_TARGET_DIR=$dir just "${recipes[@]}" >"$logs/$g.log" 2>&1 &
  pids[$g]=$!
done

menu=${MISTERSTATION_MENU_REPO:-../misterstation-menu}
abi=ok
if [ -f "$menu/model/mst_ref.c" ]; then
  just abi-fixture "$menu" >"$logs/abi.log" 2>&1 || abi=failed
  cat "$logs/abi.log"
else
  echo "SKIPPED abi-fixture: no menu core checkout at $menu (MISTERSTATION_MENU_REPO)"
fi

status=0
[ $abi = ok ] || status=1
for g in "${groups[@]}"; do
  if wait "${pids[$g]}"; then result=ok; else result=FAILED; status=1; fi
  echo "== $g: $result ($logs/$g.log)"
  grep -E '^test result|^SKIPPED|^(warning|error)(\[|:)|FAILED|panicked' "$logs/$g.log" | head -60
  if [ $result = FAILED ]; then
    echo "-- last lines of $logs/$g.log:"
    tail -40 "$logs/$g.log"
  fi
done
echo "verify: $([ $status = 0 ] && echo ok || echo FAILED) in $(( ($(date +%s) - start) / 60 )) min"
exit $status
