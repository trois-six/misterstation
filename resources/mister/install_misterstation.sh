#!/bin/bash
# Installs or updates MiSTerStation from Main's Scripts menu, without SSH
# nor a network.
#
#   1. Copy the release's misterstation-mister-<version>.tar.gz, as it is,
#      to the root of the SD card or of a USB drive.
#   2. Copy this file to the Scripts folder of the SD card.
#   3. On the MiSTer: main menu > Scripts > install_misterstation.
#
# The newest archive found is checked, unpacked in a folder of its own on
# the SD card, installed by its install.sh (which keeps the settings, the
# games and an edited es_systems.cfg), then the folder is removed. The
# archive stays. A folder unpacked on a computer works too.

# (the variable is for the tests)
MEDIA="${MST_MEDIA:-/media}"
WORK="$MEDIA/fat/.misterstation-install"

fail() {
	echo
	echo "MiSTerStation was not installed: $*"
	exit 1
}

# The newest archive, or folder already unpacked.
source=
for f in "$MEDIA"/fat/misterstation-mister-* "$MEDIA"/usb*/misterstation-mister-*; do
	case "$f" in
		*.tar.gz) [ -f "$f" ] || continue ;;
		*) [ -f "$f/install.sh" ] || continue ;;
	esac
	if [ -z "$source" ] || [ "$f" -nt "$source" ]; then
		source=$f
	fi
done
[ -n "$source" ] || fail "no misterstation-mister-<version>.tar.gz at the
root of the SD card or of a USB drive."
echo "Found $source"

if [ -f "$source" ]; then
	trap 'rm -rf "$WORK"' EXIT
	rm -rf "$WORK"
	mkdir -p "$WORK" || fail "cannot write on the SD card."
	echo "Unpacking..."
	tar -xzf "$source" -C "$WORK" --no-same-owner ||
		fail "the archive is damaged, or the SD card is full. Copy it again."
	folder=$(find "$WORK" -mindepth 1 -maxdepth 1 -type d | head -n 1)
else
	folder=$source
fi
[ -f "$folder/install.sh" ] || fail "$source is not a MiSTerStation release."
if [ -f "$folder/SHA256SUMS" ]; then
	(cd "$folder" && sha256sum -c SHA256SUMS >/dev/null 2>&1) ||
		fail "a file of the release is damaged. Copy the archive again."
fi

options=
if ! grep -qs "misterstation.sh --boot" "$MEDIA/fat/linux/user-startup.sh"; then
	echo
	echo "Start MiSTerStation when the MiSTer is turned on?"
	echo "ENTER (or the pad's A button): yes. Any other key, or 20 seconds: no."
	# (the end of the input, or no answer in time, is a no)
	if IFS= read -rsn1 -t 20 key && [ -z "$key" ]; then
		options=--autostart
	fi
fi
echo
bash "$folder/install.sh" $options || fail "see the message above."
sync
