#!/bin/bash
# MiSTerStation launcher for MiSTer.
#
# Install as /media/fat/Scripts/misterstation.sh (install.sh does it).
#
#  * From Main's Scripts menu: starts MiSTerStation in the background, or,
#    when it already runs, asks it to take the screen back (SIGUSR1). Main
#    runs scripts on tty2 with the framebuffer shown and waits for a key
#    when the script ends; MiSTerStation dismisses that prompt itself.
#  * At boot, from /media/fat/linux/user-startup.sh:
#        /media/fat/Scripts/misterstation.sh --boot
#    waits for Main_MiSTer and starts MiSTerStation.
#  * --stop stops it (it gives the screen back to Main's menu).
#
# Requirements in /media/fat/MiSTer.ini ([MiSTer] section):
#    fb_terminal=1      (default; F9 shows the Linux framebuffer)
#    vga_scaler=1       only if you use the analog VGA output with a
#                       monitor (for a CRT, SYSTEM SETTINGS > DISPLAY >
#                       CRT OUTPUT writes the [Menu] options instead)
# Optional: log_file_entry=1 (Main writes /tmp/OSD_VISIBLE, FULLPATH, ...).

MS_DIR="${MS_DIR:-/media/fat/misterstation}"
MS_BIN="${MS_BIN:-$MS_DIR/misterstation}"
MS_ARGS="${MS_ARGS:---video fbdev --renderer software}"
PIDFILE=/tmp/misterstation.pid
LOGFILE=/tmp/misterstation.log

# The pid file holds the pid and the binary started (an MS_BIN of another
# name, e.g. a test build, must still be found by --stop).
running_pid() {
	local pid bin
	{ read -r pid; read -r bin; } 2>/dev/null <"$PIDFILE" || [ -n "$pid" ] || return 1
	[ -n "$pid" ] && [ -d "/proc/$pid" ] || return 1
	if [ -n "$bin" ]; then
		[ "$(readlink "/proc/$pid/exe" 2>/dev/null)" = "$bin" ] && echo "$pid"
	else
		[ "$(cat "/proc/$pid/comm" 2>/dev/null)" = "misterstation" ] && echo "$pid"
	fi
}

start() {
	if [ ! -x "$MS_BIN" ]; then
		echo "MiSTerStation is not installed ($MS_BIN missing)."
		return 1
	fi
	# ES keeps its files in ~/.emulationstation: keep them on the SD card.
	# --home too: ES takes the binary's folder as its home before $HOME
	# when that folder holds .emulationstation/es_systems.cfg, so an
	# MS_BIN from another install would otherwise use that install's home.
	export HOME="$MS_DIR"
	cd "$MS_DIR" || return 1
	# setsid: survive the end of this script's session (agetty on tty2) and
	# Main's restarts when cores load.
	setsid "$MS_BIN" --home "$MS_DIR" $MS_ARGS </dev/null >"$LOGFILE" 2>&1 &
	printf '%s\n%s\n' "$!" "$(readlink -f "$MS_BIN")" >"$PIDFILE"
	echo "MiSTerStation started (pid $!)."
}

case "$1" in
	--boot)
		# Main creates /dev/MiSTer_cmd and /tmp/CORENAME once it runs.
		for _ in $(seq 1 60); do
			[ -p /dev/MiSTer_cmd ] && [ -f /tmp/CORENAME ] && break
			sleep 1
		done
		running_pid >/dev/null || start
		;;
	--stop)
		if pid=$(running_pid); then
			kill -TERM "$pid"
			echo "MiSTerStation stopped."
		fi
		rm -f "$PIDFILE"
		;;
	*)
		if pid=$(running_pid); then
			kill -USR1 "$pid"
			echo "MiSTerStation is running: switching to it."
		else
			start
		fi
		;;
esac
exit 0
