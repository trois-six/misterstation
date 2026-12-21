#!/bin/bash
# Installs MiSTerStation on a MiSTer (run it on the MiSTer, over SSH, from
# the directory holding the release files):
#
#   misterstation              the armv7-unknown-linux-musleabihf binary
#   resources/                 MiSTerStation resources
#   mister/es_systems.cfg      systems for MiSTer cores
#   mister/misterstation.sh    launcher
#   misterstation-menu.rbf     MiSTerStation's menu core (optional; built
#                              from the misterstation-menu repository)
#   tools/convert_videos.py    the video conversion tool, run on a computer
#                              over the SD card (docs/video-conversion.md)
#   tools/prepare_offline_update.py  fills an offline update folder on a
#                              computer (docs/MISTER.md, "Offline updates")
#   LICENSE, LICENSES/, THIRD-PARTY-NOTICES*  the licences, installed in
#                              licenses/ next to MiSTerStation
#
# Options:
#   --autostart   start MiSTerStation at boot (user-startup.sh)
#
# MiSTer.ini is never modified; problems are reported.

set -e

SRC="$(cd "$(dirname "$0")" && pwd)"
[ -f "$SRC/misterstation" ] || SRC="$(dirname "$SRC")"
MS_DIR=/media/fat/misterstation
ES_HOME="$MS_DIR/.emulationstation"
SCRIPT=/media/fat/Scripts/misterstation.sh
STARTUP=/media/fat/linux/user-startup.sh
INI=/media/fat/MiSTer.ini

autostart=0
for arg in "$@"; do
	case "$arg" in
		--autostart) autostart=1 ;;
		*) echo "unknown option $arg"; exit 1 ;;
	esac
done

if [ ! -d /media/fat ] || [ ! -e /media/fat/MiSTer ]; then
	echo "This does not look like a MiSTer (/media/fat/MiSTer missing)."
	exit 1
fi

mkdir -p "$MS_DIR" "$ES_HOME" /media/fat/Scripts
install -m 0755 "$SRC/misterstation" "$MS_DIR/misterstation"
[ -d "$SRC/resources" ] && cp -r "$SRC/resources" "$MS_DIR/"
# The licences travel with what they cover (the fonts, FreeType, FFmpeg,
# the crates): next to MiSTerStation, in licenses/.
mkdir -p "$MS_DIR/licenses"
for f in LICENSE THIRD-PARTY-NOTICES.txt THIRD-PARTY-NOTICES-rust-std.html; do
	[ -f "$SRC/$f" ] && install -m 0644 "$SRC/$f" "$MS_DIR/licenses/$f"
done
[ -d "$SRC/LICENSES" ] && cp -r "$SRC/LICENSES" "$MS_DIR/licenses/"
# Run on a computer, not on the MiSTer: installed where the card shows it.
if [ -f "$SRC/tools/convert_videos.py" ]; then
	mkdir -p "$MS_DIR/tools"
	install -m 0755 "$SRC/tools/convert_videos.py" "$MS_DIR/tools/convert_videos.py"
fi
if [ -f "$SRC/tools/prepare_offline_update.py" ]; then
	mkdir -p "$MS_DIR/tools"
	install -m 0755 "$SRC/tools/prepare_offline_update.py" "$MS_DIR/tools/prepare_offline_update.py"
fi
# The menu core, loaded by MiSTerStation itself (never as menu.rbf); a
# release without it keeps the one installed.
if [ -f "$SRC/misterstation-menu.rbf" ]; then
	install -m 0644 "$SRC/misterstation-menu.rbf" "$MS_DIR/misterstation-menu.rbf"
	echo "Installed the menu core ($MS_DIR/misterstation-menu.rbf)."
fi

# Keep an es_systems.cfg the user edited. One still as a release installed
# it (its SHA-256 recorded in es_systems.cfg.installed.sha256) is replaced;
# without a record it counts as edited.
sha256_of() {
	sha256sum "$1" | cut -d' ' -f1
}
ES_CFG="$ES_HOME/es_systems.cfg"
ES_SUM="$ES_HOME/es_systems.cfg.installed.sha256"
if [ -f "$ES_CFG" ] && ! { [ -f "$ES_SUM" ] &&
	[ "$(sha256_of "$ES_CFG")" = "$(cut -d' ' -f1 "$ES_SUM")" ]; }; then
	cp "$SRC/mister/es_systems.cfg" "$ES_CFG.new"
	echo "Kept $ES_CFG; the new one is es_systems.cfg.new."
else
	cp "$SRC/mister/es_systems.cfg" "$ES_CFG"
	rm -f "$ES_CFG.new"
	echo "$(sha256_of "$ES_CFG")  es_systems.cfg" >"$ES_SUM"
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
	shipped=$(catalogue_revision "$SRC/mister/es_systems.cfg")
	installed=$(catalogue_revision "$CATALOGUE")
	if [ -n "$shipped" ] && [ "$shipped" -gt "${installed:-0}" ]; then
		cp "$SRC/mister/es_systems.cfg" "$CATALOGUE.new"
		mv -f "$CATALOGUE" "$ES_HOME/mister-catalogue/es_systems.cfg.previous"
		mv -f "$CATALOGUE.new" "$CATALOGUE"
		echo "Installed the release's systems catalogue (revision $shipped) in place of revision ${installed:-unknown}."
	fi
fi

install -m 0755 "$SRC/mister/misterstation.sh" "$SCRIPT"
echo "Installed. Start it from the Scripts menu (misterstation)."

if [ "$autostart" = 1 ]; then
	line="[ -x $SCRIPT ] && $SCRIPT --boot &"
	if [ ! -f "$STARTUP" ]; then
		printf '#!/bin/sh\n' >"$STARTUP"
		chmod +x "$STARTUP"
	fi
	grep -qF "$SCRIPT --boot" "$STARTUP" || echo "$line" >>"$STARTUP"
	echo "MiSTerStation will start at boot ($STARTUP)."
fi

# MiSTer.ini checks (Main reads the [MiSTer] section; later sections may
# override it for some cores, which does not matter for the menu core).
ini_value() {
	[ -f "$INI" ] || return
	sed -n "s/^[[:space:]]*$1[[:space:]]*=[[:space:]]*\([^;[:space:]]*\).*/\1/Ip" "$INI" | head -n 1
}
fbt=$(ini_value fb_terminal)
if [ "$fbt" = "0" ]; then
	echo "WARNING: fb_terminal=0 in $INI: the Linux framebuffer cannot be"
	echo "         shown. Set fb_terminal=1."
fi
if [ "$(ini_value vga_scaler)" != "1" ]; then
	echo "Note: with the analog VGA output, set vga_scaler=1 in $INI"
	echo "      (otherwise Main shows a warning there instead of the fb),"
	echo "      or turn on SYSTEM SETTINGS > DISPLAY > CRT OUTPUT for a CRT."
fi
if [ -n "$(ini_value bootcore)" ]; then
	echo "Note: bootcore is set in $INI; it loads a core at boot before"
	echo "      MiSTerStation can show up."
fi
exit 0
