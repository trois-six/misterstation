#!/bin/bash
# Installs MiSTerStation on a MiSTer (run it on the MiSTer, over SSH, from
# the directory holding the release files):
#
#   misterstation              the armv7-unknown-linux-musleabihf binary
#   resources/                 MiSTerStation resources
#   mister/es_systems.cfg      systems for MiSTer cores
#   mister/misterstation.sh    launcher
#   mister/setup.sh            puts the systems in place (the launcher too)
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

# The systems: the copy in mister/ is what misterstation.sh compares with
# (an install by Downloader or Update_All only copies files), setup.sh
# keeps an es_systems.cfg the user edited.
mkdir -p "$MS_DIR/mister"
install -m 0644 "$SRC/mister/es_systems.cfg" "$MS_DIR/mister/es_systems.cfg"
install -m 0755 "$SRC/mister/setup.sh" "$MS_DIR/mister/setup.sh"
bash "$MS_DIR/mister/setup.sh" "$MS_DIR"

install -m 0755 "$SRC/mister/misterstation.sh" "$SCRIPT"
echo "Installed. Start it from the Scripts menu (misterstation)."

[ "$autostart" = 0 ] || "$SCRIPT" --autostart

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
