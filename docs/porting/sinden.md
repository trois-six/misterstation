---
type: Porting Notes
title: "Sinden light gun driver"
description: "How MiSTerStation runs the driver program a Sinden light gun needs: when it starts and stops, its configuration, how a missing program is fetched, and what happens without it."
tags: [porting, sinden, light-gun, mister, process, control-api]
status: draft
sources:
  - { id: service, resource: https://github.com/trois-six/sinden-ui/blob/master/README.md, title: "sinden-ui README (the driver's service and its configuration)" }
  - { id: releasing, resource: https://github.com/trois-six/sinden-ui/blob/master/driver.lock, title: "sinden-ui driver.lock (the driver's released binaries)" }
  - { id: camera, resource: https://github.com/trois-six/sinden-ui/releases/tag/driver-v0.4.1, title: "sinden-driver 0.4.1 (the camera captured over usbfs, two cameras on one bus)" }
  - { id: main-input, resource: https://github.com/MiSTer-devel/Main_MiSTer/blob/master/input.cpp, title: "Main_MiSTer input.cpp (Sinden USB identifiers)" }
  - { id: batocera-input, resource: batocera-input.md, title: "Batocera input porting notes (gun manager, Sinden border)" }
---

# Sinden light gun driver

A Sinden light gun is a USB device with a serial port (`ttyACM*`), HID
interfaces (mouse, keyboard, joystick) and a camera in its barrel. The gun
only knows where it aims when a driver on the computer finds the screen's
white border in the camera's frames and sends it the aimed position; the
gun then reports that position through its HID interfaces. Batocera runs
Sinden's own driver, a Mono program. MiSTerStation runs the `sinden-driver`
program, so a MiSTer needs neither Mono nor scripts.

The driver is a separate child process because its source is not public:
its binaries are published on `trois-six/sinden-ui`[^releasing]. This way
every build of MiSTerStation supports the Sinden, anyone can build it, and
it costs nothing without a gun.

# Module map

| File | Role |
|---|---|
| `src/core/sinden.rs` | the UI thread's side: told of the Sindens plugged by the gun manager's scan, it finds the program, starts and stops the supervisor, gives the guns' status and configuration |
| `src/core/sinden/supervisor.rs` | the supervisor thread: runs the driver, waits for its socket, follows its status, stops and restarts it |
| `src/core/sinden/protocol.rs` | the JSON lines of the driver's control API, and its log lines |
| `src/core/sinden/fake.rs` | a fake driver, for the tests |
| `src/core/gun_manager.rs`, `src/core/input_manager/sysfs.rs` | recognize a Sinden and make it a gun |
| `src/app/guis/gui_controllers_settings.rs` | SINDEN GUN SETTINGS |
| `src/app/mister/system/sinden_provision.rs`, `update/sinden_driver.rs` | [the fetch](#the-fetch) of a missing program; its installation and [updates](mister-system-update.md#the-sinden-driver) |

# Detection

The gun manager's scan (at the start, on return from a game, when a device
is plugged) recognizes a Sinden by its USB vendor 16c0 or 16d0 and product
0f01, 0f02, 0f38 or 0f39, as Main_MiSTer does[^main-input], or by the name
`Unknown SindenLightgun*`, as Batocera does. Each Sinden becomes one gun,
with the white border[^batocera-input].

On a Batocera installation none of this applies: Batocera's rules merge a
Sinden's devices into one virtual gun and its own service drives it, so
this driver never starts there.

# Joystick mode only

A Sinden can act as a mouse and keyboard or as a joystick. MiSTerStation
uses the joystick mode only: Main_MiSTer cannot use a Sinden in the other
one ([MiSTer notes](mister.md)), and the gun manager's button roles assume
it. The driver is started with `--set Joystick=1`, which wins over the
user's file for both players.

The button roles are those of Main_MiSTer's menu (rear left Back, front
right Start). The driver's own button table stays Sinden's default: a
layout is set in MiSTerStation's mapping, and the `Button*` and
`JoystickModeButton*` keys are never written.

# Configuration

`~/.emulationstation/sinden/sinden.config` has the format of Sinden's
`LightgunMono.exe.config`, so an existing file can be copied as it is. The
driver reads every key of it[^service], the `...P2` keys for the second gun,
and creates the file when it is missing. MiSTerStation never writes it:
SINDEN GUN SETTINGS (camera, recoil, offsets, aimed-away delay) asks the
driver, which keeps the rest of the file.

The driver numbers its guns itself. The order chosen in LIGHTGUNS does not
reach it, so its `...P2` settings follow its own numbering.

# The process

The program is `$MISTERSTATION_SINDEN_DRIVER`, else the setting
`SindenDriverPath`, else `/media/fat/misterstation/sinden-driver` on a
MiSTer, else `sinden-driver` in `PATH`. With a first Sinden plugged, the
supervisor thread runs:

```text
sinden-driver service run --config ~/.emulationstation/sinden/sinden.config \
  --socket <private dir>/sinden-driver.sock --set Joystick=1 --exit-on-stdin-eof
```

* **A system's service first**: if `/run/sinden-driver/control.sock` answers
  (a Linux desktop with the sinden-ui package), it is followed and nothing
  is started: two drivers would fight over the gun's serial port. That
  service keeps its own configuration; a gun it runs in another mode is
  logged.
* **Never left behind**: MiSTerStation holds the driver's standard input
  open, and its end, even by a crash, stops the driver. No game inherits
  it.
* **The socket** is in a folder only MiSTerStation can read:
  `$XDG_RUNTIME_DIR/misterstation`, else `/run/misterstation`, else
  `/tmp/misterstation`. It is waited for with `inotify`, 10 s at most.
* **Status**: a subscription gives an event for each change of a gun
  (player, state, error, mode, USB device, camera, firmware)[^service].
* **Log**: the driver's records are written in MiSTerStation's log, under
  `sinden_driver`.
* **Games**: the driver keeps running during a game, which needs it, and
  follows the guns plugged and unplugged by itself.
* **Stop**: when the last Sinden is unplugged or MiSTerStation exits,
  `SIGTERM`, then `SIGKILL` after 3 s.
* **Restart**: a driver that ends by itself is started again after 1, 2, 4,
  8 then 16 s. After several failures in a row the Sinden is disabled until
  it is plugged again.

The UI thread never waits for the driver: it reads a copy of the status.
The supervisor sleeps in `poll` and has a thread of its own, because the gun
manager's reader thread stops at each launch while the driver and its log
must go on.

# The camera

The driver captures the camera itself, over usbfs (`/dev/bus/usb/BBB/DDD`),
because the stock MiSTer kernel has no video capture (no V4L2, no
`uvcvideo`). Kernel modules built for each stock kernel were tried
instead: they had to be downloaded and loaded for the exact kernel in use.
Over usbfs any kernel works. Where `uvcvideo` is present, the driver
detaches it from the gun's camera and attaches it again at its
exit[^camera]. Two guns on the same bus need driver 0.4.1 or later; 0.4.0
stops the second one with `not enough USB bandwidth`.

# The Sinden without its driver

An air-gapped MiSTer may never get the program. **Without its driver a
plugged Sinden is disabled**: MiSTerStation behaves as if no Sinden were
plugged, with one warning in the log and no popup.

One function decides, `core::sinden::serves`: true while the driver runs, or
is starting, for that gun. The gun manager does not list a Sinden that is
not served, and everything else follows from the list: the white border and
the UI shrunk inside it, the crosshair and menu navigation, the menu rows
(SINDEN GUN SETTINGS, NAVIGATE THE MENUS WITH A LIGHT GUN), the toasts, the
maps and the Sinden core of a light gun launch.

Two things still work, since they are how a user gets the driver and the
cores: the offer of the Sinden cores' database, and the updater's step.

## The fetch

On a MiSTer, a Sinden plugged while the program is missing starts one
attempt to download it (`sinden_provision`), with the
[updater's step](mister-system-update.md#the-sinden-driver): SHA-256, trial
run, atomic rename. A program chosen by the user (variable or setting) is
never replaced.

* **Once per plug.** Later scans do not try again; plugging the gun again
  or restarting does.
* **No network address**: it fails at once. **An address but no clock yet**
  (the MiSTer has no RTC, and MiSTerStation starts before the network time
  arrives): it waits up to 90 s, so a gun plugged at power-on is not lost.
* It has a thread of its own, which exists only for the attempt. The shared
  background worker is not used: loading screens wait for it.
* **Success**: a toast (DRIVER INSTALLED) and the Sinden works at once,
  without a restart. **Failure**: one warning.

A program copied to the card by hand is seen at the next plug or start:
nothing watches for it.

## States

| State | Log |
|---|---|
| No program | `Sinden driver: program not found at <path>, the Sinden is disabled` |
| None in `PATH` (not on a MiSTer) | `Sinden driver: no sinden-driver program found in PATH, the Sinden is disabled` |
| It cannot run | `Sinden driver: cannot run <path>: ..., the Sinden is disabled` |
| Being fetched | `Sinden driver: program not found at <path>, downloading it` |
| Not fetched | `Sinden driver: program not found at <path> and its download failed: <why>, the Sinden is disabled` |
| Fetched | `Sinden: ready (driver downloaded: <bool>)` |
| Given up | `Sinden driver: gave up after N failures in a row, the Sinden is disabled until it is plugged again` |
| One gun stopped, the driver running | `Sinden gun N: its driver stopped (<the driver's error>), the Sinden is disabled` |

The last one covers a camera that cannot be opened, a failed serial port and
any other error: the driver gives a text, not a code, which is written as it
is.

# Costs

| Item | Cost |
|---|---|
| No Sinden plugged | one small sysfs read per input device udev does not mark as a gun, at each scan; no thread, descriptor or process |
| Sinden disabled | the same, plus two `stat`s per plug |
| Fetch | one short thread, one HTTPS read of `driver.lock` and about 1 MB for the program |
| Sinden plugged, in MiSTerStation | one thread (128 KiB of stack), four descriptors, a wake per log line and per change of status, never per frame |
| Sinden plugged, the driver | 12.3 MB of resident memory with two guns (driver 0.2.0) |
| Each frame decoded | 11.7 ms of a DE10-Nano core (MJPEG at 320x240 and the search for the border) |
| Two guns aimed away | 4 to 6 % of a core |

A gun is taken as aimed away after 5 s of frames that give no position
(AIMED-AWAY DELAY in SINDEN GUN SETTINGS, NEVER to 30 s, needs driver 0.2.3
or later). The driver then decodes one frame each quarter of a second until
the trigger, a button or a position brings the full rate back. This is what
keeps a gun lying on a table cheap: without it, one gun takes 35 % of a
core.

[^service]: sinden-ui README (the driver's service and its configuration)
[^releasing]: sinden-ui driver.lock (the driver's released binaries)
[^camera]: sinden-driver 0.4.1 (the camera captured over usbfs, two cameras on one bus)
[^main-input]: Main_MiSTer input.cpp (Sinden USB identifiers)
[^batocera-input]: Batocera input porting notes (gun manager, Sinden border)
