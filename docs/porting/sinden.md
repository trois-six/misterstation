---
type: Porting Notes
title: "Sinden light gun driver"
description: "How MiSTerStation runs the sinden-driver program as a child process while a Sinden is plugged (or follows the system's service): the supervisor thread and how it fits the event loop, the process lifecycle, the control API (status, configuration), the log, joystick mode only, the program found or installed, the Sinden without its driver (air-gapped: disabled, one warning, a download tried once per plug), the costs, the tests and what needs the board."
tags: [porting, sinden, light-gun, mister, process, control-api]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-27T12:00:00Z }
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
| `src/core/gun_manager.rs`, `src/core/input_manager/sysfs.rs` | recognise a Sinden by its USB identifiers, one gun per Sinden, in every build; the gun manager calls `sinden::sync` with the Sindens' USB devices at each scan and lists only the Sindens `sinden::serves` ("The Sinden without its driver") |
| `src/app/guis/gui_controllers_settings.rs` | SINDEN GUN SETTINGS through `get_config` / `set_config`, AIMED-AWAY DELAY (`AimedAwayDelay`, driver 0.2.3 or later) |
| `src/app/mister/system/update/sinden_driver.rs` | the MiSTer updater's step installing and updating the program ([updater notes](mister-system-update.md), "The Sinden driver"), and downloading a missing one when a Sinden is plugged (`install_on_plug`) |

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
  failures in a row the thread ends (`Phase::Failed`, logged: `gave up
  after N failures`, the Sinden disabled) and the driver is tried again
  only when a new Sinden is plugged. A system's
  service that goes away is waited for the same way, then the program
  started if it does not answer again.
* **The program**: `$MISTERSTATION_SINDEN_DRIVER`, else the setting
  `SindenDriverPath` (development), else
  `/media/fat/misterstation/sinden-driver` on a MiSTer (next to
  MiSTerStation, `resources/mister/install.sh`'s folder; installed by
  the updater), else `sinden-driver` in `PATH`. Missing (or not
  runnable): the Sinden is disabled, see "The Sinden without its driver"
  below (the program is looked for again only when a new Sinden is
  plugged or an update installed it, `sinden::restart`).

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
restart. It posts to the UI thread only when which guns are usable changes (the driver given up, its program missing, a gun's driver stopped or started again: the gun manager scans again), never per frame or per status. No thread, descriptor or
allocation while no Sinden is plugged.

## The Sinden without its driver (air-gapped)

The driver's program is not part of the release: the updater downloads
it from sinden-ui's releases, and the camera's kernel modules come from a
Downloader database. An air-gapped MiSTer may never get either. **The
owner's decision of 2026-11-27**: when the driver cannot run, **a
plugged Sinden is simply disabled, and that is all**. MiSTerStation then
behaves exactly as with no Sinden plugged: no error popup, no restart
loop, one log line saying why. The refinement of the same day: **before
disabling, MiSTerStation tries to download the program once** (below).
This is the air-gapped rule of `CLAUDE.md` applied to the Sinden: nothing
needs the network to start, configure or play, and a network feature
fails fast and quietly.

### One source of truth

`core::sinden::serves(usb)` is true only while the driver runs, or is
starting, for the Sinden at that USB device: `Phase::Starting`, or
`Phase::Running` with no `stopped` state reported for that device. It is
false in `Idle`, `Installing` (the download), `NotInstalled` and `Failed`,
and for a gun whose own driver stopped (its camera cannot be opened, its
serial port failed: the status's `state: stopped` and `error`). The
gun manager asks it at each scan (`gun_manager::scan`, after
`sinden::sync`) and **does not list a Sinden it does not serve**, the same
as a Sinden not plugged (the scan keeps the USB device of each Sinden
MiSTerStation supervises; the Sindens of a Batocera installation, driven
by Batocera's own service, are never filtered). Everything that follows
from a gun being listed is gated by that one place:

| Behaviour | Gated how |
|---|---|
| the border (`render_borders`, the renderer's and the compositor's `FrameBorder`, the full-size border around half-size frames) | `has_sinden()` reads the listed guns |
| the crosshair, the pointer, the trigger and d-pad navigation | the gun is not in `guns` |
| NAVIGATE THE MENUS WITH A LIGHT GUN | shown only with `gun_count() > 0` |
| SINDEN GUN SETTINGS and AIMED-AWAY DELAY | the entry is shown only with `has_sinden()`: **hidden**, as with no Sinden (the evidence: the entry's condition in `gui_controllers_settings.rs`; the former SINDEN DRIVER: NOT INSTALLED row could then never be seen and is removed) |
| the gun toasts ("connected", "disconnected", "CALIBRATING GUN") | none for a gun never listed; a gun unlisted because its driver stopped goes without a "disconnected" toast (it was not unplugged) |
| the light gun launch (`launcher`, `light_gun`: the maps, the OSD combo fill, the MGL setname, the Sinden core) | `main_guns()` is read from the listed guns: a launch is one without a Sinden |
| the controller activity bar, the light gun game prompts (`file_data`) | `gun_count()` |
| the Sinden's joystick left to the gun manager (`input_manager`) | unchanged: it is closed and never a pad, so it shows nothing |

Kept working, because they are how an online user gets the driver:

* the databases' offers (`sinden_cores::on_sinden_added`, and the kernel
  modules' `offer_for_sinden`): the first only writes `downloader.ini`,
  and runs for each *new Sinden plugged* (`sinden::sync` says so) even
  when it is not listed, so an air-gapped user without the driver still
  sees it once (harmless: it only edits the file);
* the updater's driver step, and `ever_seen` (the configuration's folder
  is made at the first plug, before anything is checked);
* the camera's kernel modules loader (`kernel_modules`), unchanged: it
  looks at USB uevents and the modules, not at the driver. Its toasts
  still show for a missing database or modules; whether it should follow
  the same try-then-disable path is left to the owner.

### The states and their log lines

One warning per plug, in the log's own words, no popup (a toast only for
a success). `<path>` is where the program was looked for.

| State | When | Phase | Log (a warning unless said) |
|---|---|---|---|
| no program | the program is not at `<path>` (MiSTer: `/media/fat/misterstation/sinden-driver`) and no system service answers | `NotInstalled` (`Installing` first on a MiSTer) | `Sinden driver: program not found at <path>, the Sinden is disabled` |
| no program in `PATH` | elsewhere, none of the `PATH` folders has it | `NotInstalled` | `Sinden driver: no sinden-driver program found in PATH, the Sinden is disabled` |
| not runnable | the program is there, not executable or `exec` fails (`EACCES`, `ENOEXEC`) | `NotInstalled` | `Sinden driver: cannot run <path>: ..., the Sinden is disabled` |
| downloading | the MiSTer's program is missing, the first time this plug | `Installing` | `Sinden driver: program not found at <path>, downloading it` (info) |
| download failed | the download ended with an error | `NotInstalled` | `Sinden driver: program not found at <path> and its download failed: <why>, the Sinden is disabled` |
| downloaded | the download succeeded | `Starting`, then `Running` | `Sinden driver: <version> downloaded` (info), and the toast SINDEN LIGHTGUN: DRIVER INSTALLED |
| given up | the driver stopped by itself six times in a row (a broken program) | `Failed` | `Sinden driver: gave up after N failures in a row, the Sinden is disabled until it is plugged again` |
| a gun's driver stopped | the running driver reports `state: stopped` for a gun still plugged (its camera cannot be opened, a bad device) | `Running` | `Sinden gun N: its driver stopped (<the driver's error>), the Sinden is disabled` |

The camera failure **cannot be told apart by MiSTerStation** from any
other reason the driver stops a gun: the status carries a free-text
`error` (`serial port closed (gun unplugged?)` is the one the sources
show), not a code, and the driver's repository is private.
MiSTerStation disables on the `stopped` state and relays the driver's own
words (its stderr records, re-logged under `sinden_driver`, say more). A
gun stopped because it was unplugged (its sysfs device gone) logs
nothing. Whether a driver without a camera exits instead (then it is
"given up", after the restarts' 31 s) is not observable here: it needs
the board (below).

### No polling, no timer

* A missing program is checked **once per gun plug**: `sync` runs from the
  gun manager's existing scan; with the program missing it costs two
  `stat`s (the program, the system's socket) and starts no thread
  (`unrunnable`). A scan that does not bring a new Sinden does nothing
  (`State::attempted`), whatever the state: a scan after a game, a
  joystick hotplug, a `/dev/input` event.
* A driver given up stays so until the Sinden is plugged again or the
  driver is installed (`restart`).
* The supervisor thread tells the UI thread by posted functions, only
  when a state changes; nothing wakes it while disabled (it has ended).
* The download runs on the shared background worker
  (`gui_loading::run_in_background`), never on the UI thread, and never
  delays the start of MiSTerStation or of the UI. It occupies that worker
  for as long as it takes; the jobs queued behind it wait.

### The download (try first, then disable)

By the owner's refinement of 2026-11-27, **when a Sinden is plugged and
the program is missing (or does not run), MiSTerStation tries to install it
at once**, once per plug, and disables the Sinden if that fails. On a
MiSTer `es_main` sets the installer (`core::sinden::set_installer`, MiSTer
mode only) to `update::sinden_driver::install_on_plug`: the updater's
driver step (`driver.lock` of sinden-ui, SHA-256, the 32 MiB bound,
`--version`, the atomic rename; [updater notes](mister-system-update.md)).
During the download, and if it fails, the Sinden is disabled as above.
With no network it fails fast (no address or no route ends at once;
otherwise the 15 s connect timeout); the clock is not waited for (a TLS
failure with a clock at 1970 ends the same way). It handles only the
MiSTer's own program path: a program set with
`MISTERSTATION_SINDEN_DRIVER` or `SindenDriverPath` is never written.
Tried **once per plug** (a rescan does not retry, a replug or the next
start does); a download that ends after the unplug is dropped. On success
the driver starts and the Sinden becomes active **without restarting
MiSTerStation** (`installed` starts the supervisor and asks the gun
manager to scan). The "a gun being plugged never downloads anything" rule
of the databases ([cores](mister-system-update.md), [kernel
modules](mister-kernel-modules.md)) is unchanged except for this one
program: the offers of the cores and the kernel modules databases still
only write `downloader.ini`.

The toast: the kernel modules' loader shows a toast for the comparable
background events (CAMERA DRIVER LOADED, and its failures); the driver's
success gets one (DRIVER INSTALLED), its failure none, by the owner's "no
error popups".

### When the driver appears later

* installed by the updater (START UPDATE: `core::sinden::restart`) or by
  the plug's download: the driver starts and the Sinden is listed at once,
  **no restart of MiSTerStation**;
* copied to the SD card by hand: nothing watches for it (no polling): it
  is seen at the next plug (replug the gun) or the next start.

### A pad-less user with only a Sinden and no driver

Nothing waits for a gun: no screen or dialog is gated on gun input (the
only prompts a gun raises, the databases' offers, are ordinary message
boxes any input device answers and, offline, only write `downloader.ini`),
and plugging or unplugging the gun changes nothing. With the Sinden
disabled it is not an input device for MiSTerStation (its joystick is
closed, the gun not listed): the user is in ES's own position with no
device at all. A first run still shows ES's "hold a button on your
device" screen (`GuiDetectDevice`), which any keyboard or pad answers;
nothing is trapped, since a keyboard or pad plugged in later is seen by
the joystick hotplug scan and works at once. The gun's mouse node, if it
reports one, still reaches SDL as a mouse (the firmware's uncalibrated
position, its trigger a click): MiSTerStation does not rely on it. Such a
user can therefore do nothing with the gun alone, which is the owner's
rule ("simply disabled"). Online, the plug's download needs no input:
it installs the driver by itself and the gun then navigates the menus
without another device (the first-run screen, if shown, is then left
by the gun's trigger as by any button).

### Costs while disabled

None: no thread (it never started, or it ended), no descriptor, no timer,
no process, no allocation beyond the `State` (a few words and paths); one
`stat` of the program and one of the system's socket per gun plug; a scan
per hotplug as before. While downloading: the background worker (one HTTPS
read of `driver.lock`, then about 1 MB) once per plug, nothing if the
program is there.

### Tests

`core::sinden::tests`: a missing program disables the Sinden with one
warning (and none for the scans that follow, one more per new plug), no
program in `PATH`, a program that cannot run, a driver that kept failing
(given up, not tried again, tried for a new plug), a gun whose driver
stopped disabled alone and served again (the camera case, with the fake
driver's `fake_state` carrying an `error`), the program appearing later
(`restart`), the download (started once, not again by the scans, the
driver started at its end, the toast; a failure disabled with one
warning, no toast, a replug tries again; a download ending after the
unplug changes nothing; an installer declining a program), and a system
service serving a Sinden without a program. `gun_manager::tests::sinden`:
the disabled Sinden is not a gun (no border, no `main_guns`, no toast), the
offer is still made, the gun is listed when the program arrives and
unlisted quietly (listed again) when its driver stops. `update::sinden_driver`:
a missing program installed from a local sinden-ui fixture (`file://`
sources), a bad hash and no network leaving nothing, only the MiSTer's
program handled.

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
  without the program (nothing downloaded), no SINDEN GUN SETTINGS and no gun;
* [ ] the program installed by START UPDATE from sinden-ui's release;
* [ ] the disabled Sinden, below.

For the integrator, with the program renamed away
(`mv /media/fat/misterstation/sinden-driver /media/fat/misterstation/sinden-driver.off`)
and a gun plugged, with and without the network:

1. offline: the log has one `program not found at ..., downloading it`,
   then one `... and its download failed: ..., the Sinden is disabled`
   within a few seconds; no popup, no border, no crosshair, no SINDEN GUN
   SETTINGS, no NAVIGATE THE MENUS WITH A LIGHT GUN row; a light gun game
   launches as one without a Sinden; the menus answer at once; `top`
   shows no `sinden` thread, no `sinden-driver` process; a joystick
   hotplug or a game does not add a line; unplug and replug: one more;
2. online: the program is downloaded, the toast DRIVER INSTALLED shows,
   the driver starts (`pgrep sinden-driver`), the border appears, SINDEN
   GUN SETTINGS is there, without restarting MiSTerStation;
3. with the program present: nothing downloaded, the driver runs as in
   the checks above;
4. the camera's modules absent (no `/sys/module/uvcvideo`) with the
   driver present: note the driver's behaviour (the gun's `stopped` state
   and error, or an exit and the restarts) and the log lines.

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
