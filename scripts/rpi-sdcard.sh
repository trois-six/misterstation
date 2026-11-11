#!/usr/bin/env bash
# Prepares a Raspberry Pi OS (Trixie or later, cloud-init) SD card that
# needs nothing after its first boot: the user and its password, the Wi-Fi
# network joined in WPA2-PSK only (no WPA3/SAE, which the Pi 4's Wi-Fi
# fails to join on WPA2/WPA3 transition networks), SSH enabled with key
# authentication only, the host name announced over mDNS (<host>.local).
#
# Usage:
#   scripts/rpi-sdcard.sh --device /dev/sdX --image raspios-lite.img.xz \
#       --user NAME --ssid SSID [options]
#   scripts/rpi-sdcard.sh --bootfs /media/.../bootfs --user NAME --ssid SSID
#
# Options:
#   --device DEV     the SD card (whole disk); written with --image, then
#                    its boot partition is configured
#   --image FILE     Raspberry Pi OS image (.img or .img.xz) to write first
#   --bootfs DIR     configure an already mounted boot partition instead
#   --user NAME      the account to create (replaces the default "pi")
#   --hostname NAME  default: raspberrypi
#   --ssid SSID      the Wi-Fi network
#   --country CC     Wi-Fi regulatory country, default: FR
#   --timezone TZ    default: Europe/Paris
#   --keymap LAYOUT  console keyboard layout, default: fr
#   --pubkey FILE    SSH public key, default: ~/.ssh/id_ed25519.pub
#   --hdmi MODE      force the first HDMI output on in MODE (WxH or
#                    WxH@Hz, e.g. 1920x1080@60), for a TV that never
#                    signals hotplug: the boot messages show, then the
#                    kernel finds the output disconnected and the TV
#                    reports no signal
#
# The password is asked twice and stored only as a SHA-512 crypt hash. The
# Wi-Fi key is taken from this PC's NetworkManager profile of the same
# name when there is one, otherwise asked.
set -euo pipefail

die() { echo "error: $*" >&2; exit 1; }

DEVICE='' IMAGE='' BOOTFS='' USERNAME='' HOST=raspberrypi SSID='' COUNTRY=FR
TZONE=Europe/Paris KEYMAP=fr PUBKEY="$HOME/.ssh/id_ed25519.pub" HDMI=''
while [ $# -gt 0 ]; do
  case "$1" in
    --device) DEVICE=$2; shift 2 ;;
    --image) IMAGE=$2; shift 2 ;;
    --bootfs) BOOTFS=$2; shift 2 ;;
    --user) USERNAME=$2; shift 2 ;;
    --hostname) HOST=$2; shift 2 ;;
    --ssid) SSID=$2; shift 2 ;;
    --country) COUNTRY=$2; shift 2 ;;
    --timezone) TZONE=$2; shift 2 ;;
    --keymap) KEYMAP=$2; shift 2 ;;
    --pubkey) PUBKEY=$2; shift 2 ;;
    --hdmi) HDMI=$2; shift 2 ;;
    -h|--help) sed -n '2,/^set -euo/p' "$0" | sed '$d; s/^# \{0,1\}//'; exit 0 ;;
    *) die "unknown option $1 (see --help)" ;;
  esac
done

[ -n "$USERNAME" ] || die "--user is required"
[ -n "$SSID" ] || die "--ssid is required"
[[ "$USERNAME" =~ ^[a-z_][a-z0-9_-]{0,31}$ ]] || die "invalid user name: $USERNAME"
[[ "$HOST" =~ ^[A-Za-z0-9]([A-Za-z0-9-]{0,61}[A-Za-z0-9])?$ ]] || die "invalid host name: $HOST"
[[ "$COUNTRY" =~ ^[A-Z]{2}$ ]] || die "invalid country code: $COUNTRY"
[ -f "/usr/share/zoneinfo/$TZONE" ] || die "unknown time zone: $TZONE"
[[ "$KEYMAP" =~ ^[a-z_-]+$ ]] || die "invalid keymap: $KEYMAP"
[ -r "$PUBKEY" ] || die "no public key at $PUBKEY"
[ -z "$HDMI" ] || [[ "$HDMI" =~ ^[0-9]{3,4}x[0-9]{3,4}(@[0-9]{2,3})?$ ]] || die "invalid HDMI mode: $HDMI"
KEY=$(head -n1 "$PUBKEY")
[[ "$KEY" =~ ^(ssh-|ecdsa-|sk-) ]] || die "$PUBKEY is not an SSH public key"
if [ -n "$BOOTFS" ]; then
  [ -z "$DEVICE$IMAGE" ] || die "--bootfs excludes --device and --image"
  [ -f "$BOOTFS/cmdline.txt" ] || die "$BOOTFS is not a Raspberry Pi boot partition"
else
  [ -n "$DEVICE" ] || die "--device or --bootfs is required"
  [ -b "$DEVICE" ] || die "$DEVICE is not a block device"
  [ -z "$IMAGE" ] || [ -r "$IMAGE" ] || die "cannot read $IMAGE"
fi
for tool in openssl lsblk; do command -v $tool >/dev/null || die "$tool is missing"; done

# Strings go into YAML double-quoted scalars.
yq() { local s=${1//\\/\\\\}; s=${s//\"/\\\"}; printf '"%s"' "$s"; }

# Password, hashed here: the clear text never reaches the card.
while :; do
  IFS= read -rsp "Password for $USERNAME: " PASS1; echo
  IFS= read -rsp "Again: " PASS2; echo
  [ "$PASS1" = "$PASS2" ] && [ -n "$PASS1" ] && break
  echo "The passwords differ or are empty, again."
done
HASH=$(printf '%s' "$PASS1" | openssl passwd -6 -stdin)
unset PASS1 PASS2

# A WPA passphrase: 8 to 63 printable ASCII characters (spaces included).
valid_psk() { [ ${#1} -ge 8 ] && [ ${#1} -le 63 ] && LC_ALL=C grep -qx '[ -~]*' <<<"$1"; }
PSK=
if command -v nmcli >/dev/null; then
  # --escape no: terse output would escape ':' and '\'.
  PSK=$(nmcli -s -e no -g 802-11-wireless-security.psk connection show "$SSID" 2>/dev/null || true)
  if valid_psk "$PSK"; then
    echo "Wi-Fi key of \"$SSID\" taken from this PC's NetworkManager profile."
  else
    PSK=
  fi
fi
until valid_psk "$PSK"; do
  IFS= read -rsp "Wi-Fi key of \"$SSID\" (8 to 63 characters): " PSK; echo
done

MNT=
cleanup() {
  if [ -n "$MNT" ]; then
    sudo umount "$MNT" 2>/dev/null || true
    rmdir "$MNT" 2>/dev/null || true
  fi
}
trap cleanup EXIT

if [ -z "$BOOTFS" ]; then
  lsblk -o NAME,SIZE,RM,TRAN,MODEL,MOUNTPOINTS "$DEVICE"
  case "$DEVICE:$(lsblk -dno TRAN "$DEVICE")" in /dev/mmcblk*|*:usb|*:mmc) ;; *)
    [ "$(lsblk -dno RM "$DEVICE")" = 1 ] || die "$DEVICE is neither removable nor on USB/MMC" ;;
  esac
  if lsblk -no MOUNTPOINTS "$DEVICE" | grep -qxE '/|/boot|/boot/efi|/home|/usr|/var'; then
    die "$DEVICE holds a system mount point"
  fi
  [ "$(lsblk -bdno SIZE "$DEVICE")" -le $((256 * 1024 ** 3)) ] || die "$DEVICE is larger than 256 GB"
  if [ -n "$IMAGE" ]; then
    read -rp "Everything on $DEVICE will be erased. Type the device name to go on: " ANSWER
    [ "$ANSWER" = "$DEVICE" ] || die "aborted"
  fi
  for part in $(lsblk -lnpo NAME "$DEVICE" | tail -n +2); do
    sudo umount "$part" 2>/dev/null || true
  done
  if [ -n "$IMAGE" ]; then
    case "$IMAGE" in
      *.xz) xz -dc "$IMAGE" ;;
      *) cat "$IMAGE" ;;
    esac | sudo dd of="$DEVICE" bs=4M conv=fsync iflag=fullblock status=progress
    sudo blockdev --rereadpt "$DEVICE" || sudo partprobe "$DEVICE" || true
    sudo udevadm settle || true
  fi
  case "$DEVICE" in *[0-9]) PART1=${DEVICE}p1 ;; *) PART1=${DEVICE}1 ;; esac
  for _ in 1 2 3 4 5 6 7 8 9 10; do [ -b "$PART1" ] && break; sleep 1; done
  [ -b "$PART1" ] || die "no partition $PART1"
  sudo umount "$PART1" 2>/dev/null || true
  MNT=$(mktemp -d)
  sudo mount -o "uid=$(id -u),gid=$(id -g),umask=022" "$PART1" "$MNT"
  BOOTFS=$MNT
fi

[ -f "$BOOTFS/cmdline.txt" ] || die "$BOOTFS is not a Raspberry Pi boot partition"
[ -f "$BOOTFS/meta-data" ] || die "this image has no cloud-init seed (Raspberry Pi OS Trixie or later is needed)"

cat >"$BOOTFS/user-data" <<EOF
#cloud-config
# Written by scripts/rpi-sdcard.sh.
hostname: $(yq "$HOST")
manage_etc_hosts: true
timezone: $(yq "$TZONE")
keyboard:
  model: pc105
  layout: $(yq "$KEYMAP")
users:
  - name: $(yq "$USERNAME")
    groups: users,adm,dialout,audio,netdev,video,plugdev,cdrom,games,input,gpio,spi,i2c,render,sudo
    shell: /bin/bash
    lock_passwd: false
    passwd: $(yq "$HASH")
    ssh_authorized_keys:
      - $(yq "$KEY")
    sudo: ALL=(ALL) NOPASSWD:ALL
enable_ssh: true
ssh_pwauth: false
runcmd:
  - [raspi-config, nonint, do_wifi_country, $(yq "$COUNTRY")]
EOF

# WPA2-PSK only: "key-management: psk" becomes NetworkManager's
# key-mgmt=wpa-psk, so wpa_supplicant never offers SAE (WPA3), which the
# Pi 4's brcmfmac fails on WPA2/WPA3 transition networks
# (brcmf_cfg80211_external_auth: auth_status iovar failed). This holds
# whatever the kernel, unlike brcmfmac.feature_disable, whose bits move
# between kernel series (SAE_EXT is bit 22 in 6.12, bit 25 in 6.18).
cat >"$BOOTFS/network-config" <<EOF
# Written by scripts/rpi-sdcard.sh.
network:
  version: 2
  wifis:
    renderer: NetworkManager
    wlan0:
      dhcp4: true
      optional: true
      regulatory-domain: $(yq "$COUNTRY")
      access-points:
        $(yq "$SSID"):
          auth:
            key-management: psk
            password: $(yq "$PSK")
EOF
unset PSK

# The regulatory domain from the first boot on, as Raspberry Pi Imager does.
CMDLINE=$(tr -d '\n' <"$BOOTFS/cmdline.txt" | sed 's/ cfg80211.ieee80211_regdom=[A-Z]*//; s/ video=HDMI-A-1:[^ ]*//')
CMDLINE="$CMDLINE cfg80211.ieee80211_regdom=$COUNTRY"
# The kernel's "D" suffix enables the output whatever its hotplug line
# says; the TV's EDID is still read once it is on.
[ -z "$HDMI" ] || CMDLINE="$CMDLINE video=HDMI-A-1:${HDMI}D"
printf '%s\n' "$CMDLINE" >"$BOOTFS/cmdline.txt"

sync
echo "Done. After the first boot (about two minutes, it reboots once):"
echo "  ssh $USERNAME@$HOST.local"
