#!/bin/bash
# Puts the release's systems in place, once per release:
#
#     setup.sh MISTERSTATION_FOLDER
#
# MISTERSTATION_FOLDER/mister/es_systems.cfg is the release's. install.sh
# runs this, and misterstation.sh before it starts MiSTerStation: Downloader
# and Update_All only copy files. Nothing happens for an es_systems.cfg
# already handled (its SHA-256 is in mister/es_systems.cfg.done).
set -e

MS_DIR=${1:?usage: setup.sh MISTERSTATION_FOLDER}
NEW="$MS_DIR/mister/es_systems.cfg"
DONE="$NEW.done"
ES_HOME="$MS_DIR/.emulationstation"

sha256_of() {
	sha256sum "$1" | cut -d' ' -f1
}
# (through a rename: a power cut leaves the old file or the new one)
put() {
	cp "$NEW" "$1.tmp"
	mv -f "$1.tmp" "$1"
}

[ -f "$NEW" ] || exit 0
sum=$(sha256_of "$NEW")
[ "$sum" != "$(cat "$DONE" 2>/dev/null)" ] || exit 0
mkdir -p "$ES_HOME"

# Keep an es_systems.cfg the user edited. One still as a release installed
# it (its SHA-256 recorded in es_systems.cfg.installed.sha256) is replaced;
# without a record it counts as edited.
ES_CFG="$ES_HOME/es_systems.cfg"
ES_SUM="$ES_HOME/es_systems.cfg.installed.sha256"
current=
[ ! -f "$ES_CFG" ] || current=$(sha256_of "$ES_CFG")
if [ -n "$current" ] && [ "$current" != "$sum" ] &&
	[ "$current" != "$(cut -d' ' -f1 "$ES_SUM" 2>/dev/null)" ]; then
	put "$ES_CFG.new"
	echo "Kept $ES_CFG; the new one is es_systems.cfg.new."
else
	put "$ES_CFG"
	rm -f "$ES_CFG.new"
	echo "$sum  es_systems.cfg" >"$ES_SUM"
fi

# A systems catalogue installed from UPDATES > SYSTEMS CATALOGUE is loaded
# instead of es_systems.cfg while it is newer: the release's replaces it
# when the release's catalogue-revision is newer (the installed one kept as
# the previous one); one as new or newer stays.
catalogue_revision() {
	head -c 65536 "$1" 2>/dev/null | grep -m1 -o '<systemList [^>]*>' |
		sed -n 's/.* catalogue-revision="\([0-9]*\)".*/\1/p'
}
CATALOGUE="$ES_HOME/mister-catalogue/es_systems.cfg"
if [ -f "$CATALOGUE" ]; then
	shipped=$(catalogue_revision "$NEW")
	installed=$(catalogue_revision "$CATALOGUE")
	if [ -n "$shipped" ] && [ "$shipped" -gt "${installed:-0}" ]; then
		cp "$NEW" "$CATALOGUE.new"
		mv -f "$CATALOGUE" "$CATALOGUE.previous"
		mv -f "$CATALOGUE.new" "$CATALOGUE"
		echo "Installed the release's systems catalogue (revision $shipped) in place of revision ${installed:-unknown}."
	fi
fi

echo "$sum" >"$DONE"
