#!/bin/sh
# Builds the reference EmulationStation and its harness if needed, then runs
# the differential tests (tests/es_reference_*.rs) in "must not skip" mode,
# and checks that the reference ES starts and quits cleanly headless.
# See docs/es-reference.md.
#
#   scripts/test-es-reference.sh [cargo test arguments...]
#
# Environment: ES_REFERENCE_SEED, ES_REFERENCE_ITERATIONS (randomized
# corpora), ES_REFERENCE_STRICT=1 (fail on the known divergences too),
# ES_REFERENCE_VERBOSE=1, ES_REFERENCE_SKIP_RUN=1 (skip the headless run).
set -eu
cd "$(dirname "$0")/.."

scripts/build-es-reference.sh

if [ "${ES_REFERENCE_SKIP_RUN:-0}" != 1 ]; then
  tools/es-reference/run-es-headless.sh "${ES_REFERENCE_DIR:-target/es-reference}/screenshot.png" 5
fi

tests=$(for f in tests/es_reference_*.rs; do printf -- '--test %s ' "$(basename "$f" .rs)"; done)
# shellcheck disable=SC2086
ES_REFERENCE_REQUIRED=1 cargo test --no-fail-fast $tests "$@" -- --nocapture
