---
type: Porting Notes
title: "Sinden light gun driver"
description: "How MiSTerStation runs the sinden-driver program as a child process while a Sinden is plugged (or follows the system's service): the supervisor thread and how it fits the event loop, the process lifecycle, the control API (status, configuration), the log, joystick mode only, the program found or installed, the costs, the tests and what needs the board."
tags: [porting, sinden, light-gun, mister, process, control-api]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-26T23:59:00Z }
sources:
  - { id: spec, resource: ../research/sinden/overview.md, title: "Sinden Lightgun driver specification" }
  - { id: spec-serial, resource: ../research/sinden/01-serial-protocol.md, title: "Sinden specification, part 01: serial protocol" }
  - { id: spec-config, resource: ../research/sinden/05-configuration.md, title: "Sinden specification, part 05: configuration" }
  - { id: service, resource: https://github.com/trois-six/sinden-driver/blob/master/docs/service.md, title: "sinden-driver (private): service and control API (docs/service.md)" }
  - { id: releasing, resource: https://github.com/trois-six/sinden-driver/blob/master/docs/releasing.md, title: "sinden-driver (private): releasing, driver.lock (docs/releasing.md)" }
  - { id: main-input, resource: https://github.com/MiSTer-devel/Main_MiSTer/blob/master/input.cpp, title: "Main_MiSTer input.cpp (Sinden USB identifiers)" }
  - { id: batocera-input, resource: batocera-input.md, title: "Batocera input porting notes (gun manager, Sinden border)" }
  - { id: decisions, resource: ../research/decisions.md, title: "Decisions (the Sinden light gun driver, 2026-11-26)" }
---

# Sinden light gun driver

A Sinden light gun is a USB device with a serial port (`ttyACM*`), HID
interfaces (mouse, keyboard, joystick) and a camera in its barrel. The gun
only knows where it aims when a driver on the computer finds the screen's
white border in the camera's frames and sends it the aimed position;
the gun then reports that position through its HID interfaces. Batocera
runs Sinden's own driver (a Mono program); MiSTerStation runs the
`sinden-driver` program, so a MiSTer needs neither Mono nor Main_MiSTer's
scripts.

Not part of ES. The driver is the owner's private repository
`sinden-driver`, written from the specification in
`docs/research/sinden/`[^spec]; its binaries are published on
`trois-six/sinden-ui`, public since 2026-11-26[^releasing]. Until
2026-11-26 MiSTerStation linked it as a crate (feature `sinden`, a
placeholder package and a path override); **the owner's decision of 2026-11-26**[^decisions] is to run
its program as a child process instead, so contributors need no private
access and no build flag, and every build has the Sinden support (it
costs nothing without a gun).

## Provenance and the handshake

The specification was derived from analysis of the official Sinden
driver, for interoperability with the user's own hardware. It describes
behavior, protocols and formats, and the driver was written from it
alone. The gun only answers a driver that knows two constant ASCII
strings of the handshake[^spec-serial]: the driver's program carries
them; MiSTerStation never names them.

## Joystick mode only

MiSTerStation supports the Sinden's **joystick mode only** (the owner's
decisions of 2026-11-26[^decisions]):

* the driver is started with `--set Joystick=1`: the mode is forced for
  both players over the user's file, and the driver refuses a
  `set_config` of `Joystick` or `JoystickP2`. Main_MiSTer cannot use a
  Sinden in mouse and keyboard mode ([MiSTer notes](mister.md), "The
  Sinden's mode"), and the gun manager's button roles assume the
  joystick mode;
* the joystick mode's button roles are Main_MiSTer's menu map's (rear
  left back, front right Start; [input notes](batocera-input.md), "A raw
  Sinden's nodes");
* custom `JoystickModeButton*` keys are not supported: the driver's
  button table stays Sinden's default and MiSTerStation never writes a
  `Button*` or `JoystickModeButton*` key (SINDEN GUN SETTINGS write the
  camera, recoil and offset keys only, a test checks it); a button layout
  is set in MiSTerStation's own mapping.

A system's service (below) keeps its own configuration: a gun it
reports in another mode is logged (`Sinden gun 1: mouse mode,
MiSTerStation supports the joystick mode only ...`); the gun manager
still reads the gun's mouse node for the pointer.

## Configuration file

`~/.emulationstation/sinden/sinden.config` (`core::sinden::config_path`,
the driver's `--config`), in the format of Sinden's
`LightgunMono.exe.config`, so the user's existing file can be copied as
is; every key of part 05 is read by the driver[^spec-config], `...P2`
keys for the second gun. The driver creates it, empty, when it is
missing. MiSTerStation never writes it itself: SINDEN GUN SETTINGS
change it through the driver's `set_config` ([input
notes](batocera-input.md), "CONTROLLER SETTINGS"), which keeps the
rest of the file (comments, order, other keys). Its folder existing
marks a Sinden seen (`core::sinden::ever_seen`, for the updater).

## What is in MiSTerStation

| File | Role |
|---|---|
| `src/core/sinden.rs` | the UI thread's side: `sync` from the gun manager's scan, the supervisor started and stopped, the program found, the plan (paths, `--set`), the guns' status (`guns`, `phase`), `get_config` and `set_config`, `restart` after an update |
| `src/core/sinden/supervisor.rs` | the supervisor thread: the system's service probed, the child run, its socket waited for, the subscription, the stop, the restart |
| `src/core/sinden/protocol.rs` | the control API's JSON lines (requests, status, configuration) and the driver's log lines |
| `src/core/sinden/fake.rs` | tests: a fake driver (the test binary run again) |
| `src/core/gun_manager.rs`, `src/core/input_manager/sysfs.rs` | recognise a Sinden by its USB identifiers, one gun per Sinden, in every build; the gun manager calls `sinden::sync` with the Sindens' USB devices at each scan |
| `src/app/guis/gui_controllers_settings.rs` | SINDEN GUN SETTINGS through `get_config` / `set_config`, the NOT INSTALLED row, AIMED-AWAY DELAY (`AimedAwayDelay`, driver 0.2.3 or later) |
| `src/app/mister/system/update/sinden_driver.rs` | the MiSTer updater's step installing and updating the program ([updater notes](mister-system-update.md), "The Sinden driver") |

### Detection (unchanged)

The gun manager's scan (start, return from a game, joystick hotplug, the
evdev source's `/dev/input` watch) already lists `/sys/class/input`. For
each event node udev does not mark a gun it also reads its input
device's `device/uevent` (`sysfs::gun_node`, the table of
`input_manager::light_guns`); a Sinden is vendor 16c0 or 16d0 with
product 0f01, 0f02, 0f38 or 0f39, as Main_MiSTer recognises
it[^main-input], or a device named `Unknown SindenLightgun*`, as
Batocera's rule does. The gun's USB device is found by walking up its
sysfs path to the directory holding `idVendor` (`sysfs::usb_device`).
Each Sinden becomes one gun of the gun manager, with the
border[^batocera-input]. On a Batocera installation no id is read: its
udev rules merge a Sinden's raw nodes into one virtual gun and its own
Sinden service drives the gun, so this driver never starts there.

### The process and its lifecycle

* **Start**: `sinden::sync(present)` with a first Sinden (none running)
  starts the supervisor thread `sinden` (128 KiB stack). It first asks
  `/run/sinden-driver/control.sock` for `version` (500 ms at most): when
  the system's service answers (a Linux desktop with the sinden-ui
  package), it is followed, nothing is spawned (two drivers would fight
  over the gun's serial port). Else the program runs:

  ```text
  sinden-driver service run --config ~/.emulationstation/sinden/sinden.config \
    --socket <private dir>/sinden-driver.sock --set Joystick=1 --exit-on-stdin-eof
  ```

  standard input a pipe MiSTerStation keeps open (its end, MiSTerStation
  gone even by a crash or an `exec`, stops the driver: every MiSTerStation
  descriptor is close-on-exec, so a game launched never holds it),
  standard output null, standard error a pipe.
* **The socket**: in a private folder MiSTerStation makes (mode 0700,
  its own, not a link; else the next): `$XDG_RUNTIME_DIR/misterstation`,
  `/run/misterstation` when `/run` is a tmpfs (MiSTer Linux), else
  `/tmp/misterstation`; the driver makes the socket mode 0600. A stale
  socket is removed before the start. The thread waits for it with an
  `inotify` watch of the folder set before the spawn (`IN_CREATE`,
  `IN_ATTRIB`, `IN_MOVED_TO`), 10 s at most; a socket bound but not yet
  listening is tried again every 20 ms until then.
* **Status**: one connection `subscribe`s (its answer, then one event
  per change: `gun_added`, `state`, `gun_removed`, each with the gun's
  whole status[^service]); the guns' status (player, state, error, mode,
  USB device, port, camera, firmware) is kept for the UI thread
  (`sinden::guns`), the mode and the errors logged when they change.
  Requests (`get_config`, `set_config`) go on connections of their own,
  3 s at most each.
* **The log**: each line of the child's standard error
  (`LEVEL target: message`) is logged again under its own target, which
  `core::log` writes for `sinden_driver` (its records: the gun found, its
  firmware and camera, the errors ending a gun's driver) at the reporting
  level (a gun's error in its status is not logged again: the driver's
  record says it); a line of another form (a panic) as a warning; another target's
  record is dropped, as before.
* **Exit**: MiSTerStation's exit stops the driver the same way and waits
  for it (`sinden::shutdown`, after the input manager's end, before the
  log closes), which logs `Sinden driver: stopped`.
* **Stop**: when the last Sinden goes (`sync([])`), the thread is told
  through its `eventfd` (the UI thread does not wait for it; a new start
  joins it first, so two drivers never run at once): `SIGTERM` and the
  end of its standard input, its log read until it closes, `SIGKILL`
  past 3 s, then reaped (`waitpid`), no zombie. A system's service is
  left running.
* **During a game** nothing changes: the driver follows the guns itself
  (hotplug), is not stopped by `gun_manager::deinit`, and the thread
  keeps reading its log (a full pipe would block the driver's logging).
  While a game runs no scan runs: a gun unplugged then stops the driver
  at the next scan, after the game.
* **Restart**: a driver that ends by itself (its log closes, its socket
  never appears, its subscription closes) is reaped and started again
  after 1, 2, 4, 8 then 16 s; a run of 60 s resets the count; after 5
  failures in a row the thread ends (`Phase::Failed`, logged) and the
  driver is tried again only when a new Sinden is plugged. A system's
  service that goes away is waited for the same way, then the program
  started if it does not answer again.
* **The program**: `$MISTERSTATION_SINDEN_DRIVER`, else the setting
  `SindenDriverPath` (development), else
  `/media/fat/misterstation/sinden-driver` on a MiSTer (next to
  MiSTerStation, `resources/mister/install.sh`'s folder; installed by
  the updater), else `sinden-driver` in `PATH`. Missing (or not
  runnable): one log line (`Sinden driver: cannot run ...: the Sinden
  only works as a pointer`), the thread ends (`Phase::NotInstalled`), the
  gun stays a pointer in the menus (the gun manager), SINDEN GUN
  SETTINGS show SINDEN DRIVER: NOT INSTALLED, and the program is looked
  for again only when a new Sinden is plugged or an update installed it
  (`sinden::restart`).

### How it fits the event loop

The UI thread never waits on the driver: `sync` signals or starts the
thread, `guns` and `phase` read a mutex-guarded copy of the status, and
only SINDEN GUN SETTINGS make requests (`get_config` when the menu opens,
one local request; `set_config` on a short-lived thread). The thread
follows the gun manager's reader thread's design (`poll(2)` on its
descriptors and a stop `eventfd`), but is a thread of its own: the
reader thread is stopped at a game launch and restarted at each gun
change, while the driver must run through games and its log must be
read all along. It waits in `poll` on its stop event, the child's
standard error, then the socket's `inotify` watch until the driver
listens, then the subscription: no timer while things run, a timeout
only as the deadline of a step (the socket, a stop) or the wait before a
restart. It posts nothing to the UI thread. No thread, descriptor or
allocation while no Sinden is plugged.

## Costs

| Item | Cost |
|---|---|
| No Sinden plugged | nothing at run time (no thread, no descriptor, no process); one small `device/uevent` read per event node udev does not mark a gun, per scan, as before |
| Binary | `core::sinden` and its JSON lines: a few tens of KB of MiSTerStation's code (the driver's code and its JPEG decoder left MiSTerStation's binary) |
| Sinden plugged, MiSTerStation's side | one thread (128 KiB of stack, mostly untouched), four descriptors (its `eventfd`, the child's two pipes, the `inotify` watch until the socket appears, then the subscription), a few KB; a wake per log line and per status change (changes only, never per frame) |
| Sinden plugged, the driver's process | measured on the DE10-Nano (2026-11-26, driver 0.2.0, two guns plugged, nobody holding them): `VmRSS` 12.3 MB, the cameras' V4L2 `mmap` buffers included (the estimate before the board, 2.5 to 3 MB for one gun, left them out) |
| CPU per processed frame | 11.7 ms (the MJPEG decode of 320x240 and the border search; measured 2026-11-25 with the driver in MiSTerStation's process, the same code) |
| Guns plugged, aimed away | **5.6 % of one core** for two guns (measured 2026-11-26, driver 0.2.0 as a child process); 2.4 % for one gun in MiSTerStation's process before (2026-11-25): 3.8 frames decoded a second per gun while it gives no position, the driver's idle mode |
| MiSTerStation's process | RSS 36 MB with the two guns plugged (2026-11-26) |

### While the gun is aimed away

The driver takes a gun for aimed away after `AimedAwayDelay` seconds of
processed frames that gave no position (no border, or the aim off the
screen): 5 s by default, `0` never, measured with the frames' times since
driver 0.2.3 (150 processed frames before). MiSTerStation's AIMED-AWAY
DELAY row in SINDEN GUN SETTINGS sets it (NEVER, 2, 5, 10, 20, 30 s; a
MiSTerStation addition, not Batocera's; an older driver gets nothing and
the row says NEEDS DRIVER 0.2.3, see the [input
notes](batocera-input.md)). While the trigger
and the buttons are idle, one frame is decoded each quarter second; a
trigger press, a button change, a calibration or the first frame giving
a position brings the full rate back at once. A gun lying on a table
sees the room and may "find" a border out of the noise and aim off the
screen: it is counted as aimed away all the same. Measured on the
DE10-Nano on 2026-11-25: 35 % of a core before that mode, 2.4 % with it.
The driver reports it (`state`: `aimed_away`).

## Tests

* `core::sinden` with the fake driver (`core::sinden::fake`: the test
  binary run again with only `fake_driver_process` selected, its command
  line in an environment variable, a scenario file next to its
  `--config`): the driver started at the first Sinden, its socket in the
  private folder, the status and each gun's USB device, the joystick
  mode forced over the file, no second start for a second gun, a state
  event, stopped and reaped at the last gun (no process left); a driver
  stopping by itself restarted (the first one reaped); a driver failing
  at once given up after the restarts and tried again for a new Sinden
  only; a missing program (and none in `PATH`) reported once, nothing
  else started; a driver ignoring `SIGTERM` killed past the bound and
  reaped; the driver stopping at the end of its standard input; the
  system's service used (nothing spawned, the configuration its own, left
  running at the stop); `get_config` and `set_config` (a change applied,
  the mode refused); the driver's log in MiSTerStation's (its records,
  another form as a warning, another target dropped, MiSTerStation's
  lines). Pure parts: the program found (environment, setting, MiSTer,
  `PATH`, a file that cannot run), the command line, the socket's
  folders and the private folder (mode, a link refused), the JSON lines
  (requests, status events, answers, the bounded line splitter, log
  records).
* Gun manager: a Sinden found by its USB identifiers, the fake driver
  started, its status naming the gun's USB device in joystick mode, the
  gun in `main_guns`, stopped at the unplug; another device of the same
  vendor is not a gun and starts nothing.
* `core::log`: the Sinden driver's records are written, another
  dependency's are not.
* SINDEN GUN SETTINGS and the updater: see the
  [input notes](batocera-input.md) and the
  [updater notes](mister-system-update.md).
* The driver itself: its own repository's tests (protocol on
  pseudo-terminals with a simulated gun, the image pipeline, the aim, the
  camera decoding, the service and its control API), also under qemu-arm.

## What needs the board

Checked on the DE10-Nano on 2026-11-26 with the released driver 0.2.0
and two guns plugged (nobody holding them):

* [x] the driver spawned with the command line above; the socket's
  folder `/run/misterstation` (MiSTer Linux's `/run` is a tmpfs) mode
  0700, the socket 0600;
* [x] both guns in joystick mode (`--set Joystick=1`); a `set_config` of
  `Joystick` 0 refused by the driver;
* [x] `kill -9` of the driver: restarted after 1 s;
* [x] one gun's USB device unbound: the driver kept; both: the driver
  stopped (exit status 0), its socket removed, no zombie; bound again:
  started again, the joystick axes' filter cleared;
* [x] MiSTerStation stopped (`--stop`): the driver gone;
* [x] the costs above.

Still to check, with a gun in hand:

* [ ] navigating the menus (the gun manager's crosshair, the trigger,
  the d-pad, Start, Select), calibration, recoil;
* [ ] a light gun game: the driver keeps running and the gun keeps aiming
  during the game, the Sinden cores' maps' button codes (trigger
  `0x120`, d-pad `0x126` to `0x129`) core by core
  ([MiSTer notes](mister.md));
* [ ] SINDEN GUN SETTINGS: a camera row changed reaches `sinden.config`
  and the gun keeps aiming after the driver restarted its thread;
  without the program, NOT INSTALLED and the gun still a pointer;
* [ ] the program installed by START UPDATE from sinden-ui's release.

## Open questions

* `get_config` with `--set`: the values reported are taken to be the
  forced ones (`Joystick` 1).

[^spec]: Sinden Lightgun driver specification
[^spec-serial]: Sinden specification, part 01: serial protocol
[^spec-config]: Sinden specification, part 05: configuration
[^service]: sinden-driver (private): service and control API (docs/service.md)
[^releasing]: sinden-driver (private): releasing, driver.lock (docs/releasing.md)
[^main-input]: Main_MiSTer input.cpp (Sinden USB identifiers)
[^batocera-input]: Batocera input porting notes (gun manager, Sinden border)
[^decisions]: Decisions (the Sinden light gun driver, 2026-11-26)
