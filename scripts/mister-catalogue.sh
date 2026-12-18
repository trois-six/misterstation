#!/usr/bin/env bash
# Writes the MiSTer systems catalogue published with MiSTerStation's
# releases (UPDATES > SYSTEMS CATALOGUE, docs/MISTER.md "Systems catalogue
# updates"):
#
#     scripts/mister-catalogue.sh OUT_DIR
#
# OUT_DIR/mister-catalogue-<revision>.cfg is resources/mister/es_systems.cfg
# as it is (its <systemList> carries catalogue-format, catalogue-revision
# and min-misterstation), OUT_DIR/mister-catalogue-<revision>.cfg.sha256
# its SHA-256 (sha256sum's line), which MiSTerStation requires.
#
# Only the attributes are checked here: `just mister-catalogue` first runs
# the catalogue's tests (mister::catalogue::validate on the file, the
# check MiSTerStation runs before installing it). Nothing is published:
# the release workflow attaches the files to a release's draft; a
# catalogue-only update adds them to the latest release (docs/development.md,
# "Release packaging").
set -euo pipefail

out=${1:?usage: scripts/mister-catalogue.sh OUT_DIR}
src="$(cd "$(dirname "$0")/.." && pwd)/resources/mister/es_systems.cfg"

# the root tag (the comment before it names <systemList> without a space)
tag=$(grep -m1 -o '<systemList [^>]*>' "$src") || {
	echo "$src: no <systemList ...> tag with the catalogue attributes" >&2
	exit 1
}
attr() { sed -n "s/.* $1=\"\([^\"]*\)\".*/\1/p" <<<"$tag"; }
format=$(attr catalogue-format)
revision=$(attr catalogue-revision)
min=$(attr min-misterstation)
[[ $format =~ ^[1-9][0-9]*$ ]] || { echo "catalogue-format \"$format\" is not a positive number" >&2; exit 1; }
[[ $revision =~ ^[1-9][0-9]*$ ]] || { echo "catalogue-revision \"$revision\" is not a positive number" >&2; exit 1; }
[[ $min =~ ^v?[0-9]+(\.[0-9]+)* ]] || { echo "min-misterstation \"$min\" is not a version" >&2; exit 1; }

name="mister-catalogue-$revision.cfg"
mkdir -p "$out"
install -m 0644 "$src" "$out/$name"
(cd "$out" && sha256sum "$name" >"$name.sha256")
echo "$out/$name: format $format, revision $revision, MiSTerStation $min or later"
