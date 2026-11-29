---
type: Porting Notes
title: "Sinden light gun driver"
description: "How MiSTerStation runs the sinden-driver program as a child process while a Sinden is plugged (or follows the system's service): the supervisor thread and how it fits the event loop, the process lifecycle, the control API (status, configuration), the log, joystick mode only, the program found or installed, the Sinden without its driver or camera modules (air-gapped: disabled, one warning, a fetch tried once per plug), the costs, the tests and what needs the board."
tags: [porting, sinden, light-gun, mister, process, control-api]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-29T18:00:00Z }
sources:
  - { id: service, resource: https://github.com/trois-six/sinden-ui/blob/master/README.md, title: "sinden-ui README (the driver's service and its configuration)" }
  - { id: releasing, resource: https://github.com/trois-six/sinden-ui/blob/master/driver.lock, title: "sinden-ui driver.lock (the driver's released binaries)" }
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

Not part of ES. The driver's source is not public; its binaries are
published on `trois-six/sinden-ui`, public since 2026-11-26[^releasing]. Until
2026-11-26 MiSTerStation linked it as a crate (feature `sinden`, a
placeholder package and a path override); **the owner's decision of 2026-11-26**[^decisions] is to run
its program as a child process instead, so contributors need no private
access and no build flag, and every build has the Sinden support (it
costs nothing without a gun).

## The handshake

The gun only answers a driver that knows its handshake: the driver's
program carries it; MiSTerStation never names it.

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
is; every key of Sinden's file is read by the driver[^service], `...P2`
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
| `src/core/gun_manager.rs`, `src/core/input_manager/sysfs.rs` | recognise a Sinden by its USB identifiers, one gun per Sinden, in every build; the gun manager calls `sinden::sync` with the Sindens' USB devices at each scan and lists only the Sindens `sinden::serves` ("The Sinden without its driver or camera modules") |
| `src/app/guis/gui_controllers_settings.rs` | SINDEN GUN SETTINGS through `get_config` / `set_config`, AIMED-AWAY DELAY (`AimedAwayDelay`, driver 0.2.3 or later) |
| `src/app/mister/system/update/sinden_driver.rs` | the MiSTer updater's step installing and updating the program ([updater notes](mister-system-update.md), "The Sinden driver"), and and the job fetching a missing program and camera modules when a Sinden is plugged (`sinden_provision`) |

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
  runnable): the Sinden is disabled, see "The Sinden without its driver or camera modules"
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

## The Sinden without its driver or camera modules (air-gapped)

Neither the driver's program nor the camera's kernel modules are part of
the release: the program comes from sinden-ui's releases, the modules from
the `misterstation-kernel-modules` database. An air-gapped MiSTer may
never get either. **The owner's decision of 2026-11-27**: **no internet
means no modules and no driver, so no Sinden support**. When the driver
cannot run, or the camera's modules for the running kernel are not there,
a plugged Sinden is simply disabled, and that is all: MiSTerStation
behaves exactly as with no Sinden plugged, with no error popup, no restart
loop and one log line saying why. The refinement of the same day:
**before disabling, MiSTerStation tries to fetch what is missing, once per
plug** (below). The modules follow the same rules as the driver. This is
the air-gapped rule of `CLAUDE.md` applied to the Sinden: nothing needs
the network to start, configure or play, and a network feature fails fast
and quietly.

### One source of truth

`core::sinden::serves(usb)` is true only while the driver runs, or is
starting, for the Sinden at that USB device: `Phase::Starting`, or
`Phase::Running` with no `stopped` state reported for that device. The
driver only starts once **both** the program and the camera's modules are
there (`core::sinden`'s `start_supervisor`: the program found, and on a
MiSTer `Provision::camera_ready`, one `stat` of `/sys/module/uvcvideo`,
built in or loaded; a system's service has its own camera and needs
neither), so "served" requires both. `serves` is false in `Idle`,
`Installing` (the job below), `NotInstalled` and `Failed`, and for a gun
whose own driver stopped (its camera cannot be opened, its serial port
failed: the status's `state: stopped` and `error`). The gun manager asks it
at each scan (`gun_manager::scan`, after `sinden::sync`) and **does not
list a Sinden it does not serve**, the same as a Sinden not plugged (the
scan keeps the USB device of each Sinden MiSTerStation supervises; the
Sindens of a Batocera installation, driven by Batocera's own service, are
never filtered). Everything that follows from a gun being listed is gated
by that one place:

| Behaviour | Gated how |
|---|---|
| the border (`render_borders`, the renderer's and the compositor's `FrameBorder`, the full-size border around half-size frames) and the UI shrunk inside it (`border_margin`, the renderer's screen margin) | `has_sinden()` reads the listed guns |
| the crosshair, the pointer, the trigger and d-pad navigation | the gun is not in `guns` |
| NAVIGATE THE MENUS WITH A LIGHT GUN | shown only with `gun_count() > 0` |
| SINDEN GUN SETTINGS and AIMED-AWAY DELAY | the entry is shown only with `has_sinden()`: **hidden**, as with no Sinden (the evidence: the entry's condition in `gui_controllers_settings.rs`; the former SINDEN DRIVER: NOT INSTALLED row could then never be seen and is removed) |
| the gun toasts ("connected", "disconnected", "CALIBRATING GUN") | none for a gun never listed; a gun unlisted because its driver stopped goes without a "disconnected" toast (it was not unplugged) |
| the light gun launch (`launcher`, `light_gun`: the maps, the OSD combo fill, the MGL setname, the Sinden core) | `main_guns()` is read from the listed guns: a launch is one without a Sinden |
| the controller activity bar, the light gun game prompts (`file_data`) | `gun_count()` |
| the camera's modules loaded | only once the driver's program is there (`sinden_provision`) |
| the Sinden's joystick left to the gun manager (`input_manager`) | unchanged: it is closed and never a pad, so it shows nothing |

Kept working, because they are how an online user gets the driver, the
cores and the modules' updates:

* the databases' offers (`sinden_cores::on_sinden_added`, and the kernel
  modules' `offer_for_sinden`): they only write `downloader.ini`, and run
  for each *new Sinden plugged* (`sinden::sync` says so) even when it is
  not listed, so an air-gapped user without the driver still sees them
  once (harmless);
* the updater's driver step, and `ever_seen` (the configuration's folder
  is made at the first plug, before anything is checked).

### The states and their log lines

One warning per plug, in the log's own words, no popup (a toast only for
a success). `<path>` is where the program was looked for.

| State | When | Phase | Log (a warning unless said) |
|---|---|---|---|
| no program | the program is not at `<path>` (MiSTer: `/media/fat/misterstation/sinden-driver`) and no system service answers | `NotInstalled` (`Installing` first on a MiSTer) | `Sinden driver: program not found at <path>, the Sinden is disabled` |
| no program in `PATH` | elsewhere, none of the `PATH` folders has it | `NotInstalled` | `Sinden driver: no sinden-driver program found in PATH, the Sinden is disabled` |
| not runnable | the program is there, not executable or `exec` fails (`EACCES`, `ENOEXEC`) | `NotInstalled` | `Sinden driver: cannot run <path>: ..., the Sinden is disabled` |
| fetching | the program or the camera's modules are missing, the first time this plug (MiSTer) | `Installing` | `Sinden driver: program not found at <path>, downloading it` or `Sinden: the camera's modules are not loaded, getting them` (info) |
| driver not had | the download of the program failed (then no module is downloaded or loaded) | `NotInstalled` | `Sinden driver: program not found at <path> and its download failed: <why>, the Sinden is disabled` |
| no camera modules | none for the running kernel and their download failed (no network address, a clock that never came, no route, a failed check, none in the database for this kernel) | `NotInstalled` | `Sinden: no camera modules for kernel <release>, and their download failed: <why>, the Sinden is disabled` (or `..., and the database has none for it, ...`) |
| modules not loaded | installed, but a check failed or the kernel refused one | `NotInstalled` | `Sinden: camera modules not loaded: <the check or the errno>, the Sinden is disabled` |
| ready | the job succeeded | `Starting`, then `Running` | `Sinden: ready (driver downloaded: <bool>, camera modules loaded: <bool>)` (info); toasts SINDEN LIGHTGUN: DRIVER INSTALLED (a driver downloaded) and CAMERA DRIVER LOADED (modules loaded) |
| given up | the driver stopped by itself six times in a row (a broken program) | `Failed` | `Sinden driver: gave up after N failures in a row, the Sinden is disabled until it is plugged again` |
| a gun's driver stopped | the running driver reports `state: stopped` for a gun still plugged (its camera cannot be opened, a bad device) | `Running` | `Sinden gun N: its driver stopped (<the driver's error>), the Sinden is disabled` |

The camera failure of a *running* driver **cannot be told apart by
MiSTerStation** from any other reason the driver stops a gun: the status
carries a free-text `error` (`serial port closed (gun unplugged?)` is the
one the sources show), not a code, and the driver's repository is private.
MiSTerStation disables on the `stopped` state and relays the driver's own
words (its stderr records, re-logged under `sinden_driver`, say more). A
gun stopped because it was unplugged (its sysfs device gone) logs
nothing. The missing modules, by contrast, are caught before the driver
starts (the table's "no camera modules"). Whether a driver without a
camera exits instead (then it is "given up", after the restarts' 31 s) is
not observable here: it needs the board (below).

### No polling, no timer

* What is missing is looked for **once per gun plug**: `sync` runs from the
  gun manager's existing scan; with the program missing it costs two
  `stat`s (the program, the system's socket), with the camera's modules
  missing one more (`/sys/module/uvcvideo`), and starts no thread
  (`unrunnable`, `camera_missing`). A scan that does not bring a new
  Sinden does nothing (`State::attempted`), whatever the state: a scan
  after a game, a joystick hotplug, a `/dev/input` event.
* A driver given up stays so until the Sinden is plugged again or the
  driver is installed (`restart`); so does a Sinden whose modules could not
  be had.
* The supervisor thread tells the UI thread by posted functions, only
  when a state changes; nothing wakes it while disabled (it has ended).
* The job runs on **a thread of its own**, `sinden-provision`
  (`sinden_provision::start`), never on the UI thread and **not on the
  shared background worker** (`gui_loading::run_in_background`: a single,
  serial worker that loading screens the user waits on queue behind, and
  that a 90 s clock wait plus the downloads would hold). It is spawned
  when a plug needs a fetch (512 KB of stack) and ends with the job, so
  no thread exists while idle. At most one runs: a plug while one runs
  does not start a second but takes its result (its one attempt, as the
  plug's rule says); the old plug's own wait is dropped by the generation
  check. The result is posted to the UI thread as before. At exit
  `sinden_provision::cancel` ends its waits and transfers (the clock wait,
  the importer's and the driver step's cancel flags) and joins it for up to
  two seconds. A test queues a loading-screen-style job on the shared
  worker during a slow provisioning and checks it runs without waiting.

### The job (try first, then disable)

By the owner's refinement of 2026-11-27, **when a Sinden is plugged and
the program or the camera's modules are missing, MiSTerStation tries to
get them at once**, once per plug, and disables the Sinden if it cannot.
On a MiSTer `es_main` sets `core::sinden::set_provision` to
`sinden_provision::PROVISION` (MiSTer mode only). One job, **driver first,
modules second, sequentially, one attempt for both**:

1. the driver's program, when missing or not runnable and it is the
   MiSTer's own (`/media/fat/misterstation/sinden-driver`; a program set
   with `MISTERSTATION_SINDEN_DRIVER` or `SindenDriverPath` is never
   written): the updater's driver step (`driver.lock` of sinden-ui,
   SHA-256, the 32 MiB bound, `--version`, the atomic rename;
   [updater notes](mister-system-update.md)). **If that fails, nothing
   else is done**: no module is downloaded or loaded, no module toast;
2. then the modules, unless the kernel drives UVC cameras (built in, or
   already loaded): those installed for the running kernel are checked
   and loaded (**only now that the driver is there**); when none are
   installed, the modules database is installed on its own by the
   updater's run over that one database (`update::run_database`: the
   run lock, the importer's MD5 and size checks and atomic
   installs; see the [kernel modules notes](mister-kernel-modules.md),
   "The modules fetched on a plug"), whether or not `downloader.ini` lists
   it (the file is untouched; the offer is unchanged), then checked as
   any installed modules (manifest, sizes, SHA-256, vermagic, owners) and
   loaded.

The UI thread then starts the driver (or disables the Sinden with one
warning). The modules loaded are recorded with `kernel_modules`, which
unloads them at the last Sinden's unplug. With no network it fails fast, and a MiSTer powered on with the gun
plugged does not lose its Sinden to the clock: it has no RTC, and
MiSTerStation scans before NTP has set the clock even when the network is
fine. So, **in the background job only** (never the UI thread), for an
HTTPS source whose clock is not usable yet:

* **no network address at all** (offline: `system_status::
  ip_address_connected`, a netlink listing, no file): fails at once, with
  one warning (`... the clock is not set and there is no network
  address`);
* **an address but the clock not usable**: waits for it with the updater's
  own bounded wait (`clock::wait_until_usable`: a `timerfd` that wakes
  when the clock is set, `CLOCK_TIMEOUT` of 90 s, cancelled at
  MiSTerStation's exit by `sinden_provision::cancel`), then fetches; a
  timeout is the failure of any download (`... their download failed: The
  clock is not set (no network time yet)`), one warning and the Sinden
  disabled;
* **an address gained later**: a network that comes up after the plug is
  not watched; the next plug or start tries again. A plug whose network
  is there but whose clock never comes costs its thread up to 90 s,
  once, and nothing else waits for it.

Otherwise `downloader.ini`'s timeout (15 s to connect) and its proxy
apply. Tried **once per plug** (a rescan does not retry, a replug
or the next start does); a job that ends after the unplug is dropped.
On success the Sinden becomes active **without restarting MiSTerStation**
(`installed` starts the supervisor and asks the gun manager to scan). The
"a gun being plugged never downloads anything" rule of the databases
([cores](mister-system-update.md), [kernel
modules](mister-kernel-modules.md)) is unchanged except for these two
items: the offers of the cores and kernel modules databases still only
write `downloader.ini`.

The toasts: the kernel modules' loader showed one for the comparable
events (CAMERA DRIVER LOADED, still shown when the job loads the modules)
and the driver's success gets one (DRIVER INSTALLED); failures show none,
by the owner's "no error popups", which also removes the earlier module
failure toasts.

### When the driver or the modules appear later

* installed by the updater (START UPDATE: `core::sinden::restart`) or by
  the plug's job: the driver starts and the Sinden is listed at once, **no
  restart of MiSTerStation**. (An update that installs the *modules*
  only, with the program there, is seen at the next plug: `restart` only
  runs after a driver install.)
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
rule ("simply disabled"). Online, the plug's job needs no input: it
installs the driver and the modules by itself and the gun then navigates
the menus without another device (the first-run screen, if shown, is then
left by the gun's trigger as by any button).

### Costs while disabled

None: no thread (it never started, or it ended), no descriptor, no timer,
no process, no module loaded, no allocation beyond the `State` (a few
words and paths); one `stat` of the program, one of the system's socket
and one of `/sys/module/uvcvideo` per gun plug; a scan per hotplug as
before. While fetching: **one short-lived thread per fetching plug**
(`sinden-provision`, 512 KB of stack, ending with the job; none while
idle), once per plug (one HTTPS read of `driver.lock` and about 1 MB for
the driver; one of the modules' database and about 2 MB for its three
kernels), nothing if both are there.

### Tests

`core::sinden::tests`: a missing program disables the Sinden with one
warning (and none for the scans that follow, one more per new plug), no
program in `PATH`, a program that cannot run, a driver that kept failing
(given up, not tried again, tried for a new plug), a gun whose driver
stopped disabled alone and served again (with the fake driver's
`fake_state` carrying an `error`), the program appearing later
(`restart`), the job (started once, not again by the scans, the driver
started at its end, the toasts; a failure disabled with one warning, no
toast, a replug tries again; ending after the unplug changes nothing; a
hook declining a program), the camera's modules alone missing (once per
plug, the driver not started before them, one warning and no popup when
they cannot be had, a replug tries again), both there (nothing fetched),
and a system service serving a Sinden without a program or modules.
`sinden_provision::tests` (the job itself, with local copies of
sinden-ui and of the modules database): both there (loaded in order,
nothing downloaded), a kernel with UVC, the modules downloaded and
loaded, the driver and the modules in one job, the modules' download
failing (no network, a wrong MD5: nothing loaded), the driver
undownloadable (no network, a wrong SHA-256: no module downloaded or
loaded), a program of the user's own never downloaded.
`gun_manager::tests::sinden`: the disabled Sinden is not a gun (no border,
no `main_guns`, no toast), the offer is still made, the gun is listed when
the program arrives and unlisted quietly (listed again) when its driver
stops. `update::sinden_driver`: a missing program installed from a local
sinden-ui fixture (`file://` sources), a bad hash and no network leaving
nothing.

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

Checked with the guns in hand by the owner on the DE10-Nano
(2026-11-26 and 2026-11-27, two guns):

* [x] navigating the menus (the gun manager's crosshair, the trigger,
  the d-pad, Start, Select) and the OSD combo;
* [x] a light gun game: Time Crisis on the PSX core, launched by
  MiSTerStation, played for about 8 minutes; the driver follows a gun
  unplugged and plugged back during the game;
* [x] SINDEN GUN SETTINGS: the camera rows, and AIMED-AWAY DELAY (10 s
  chosen in the menu reached `sinden.config` and the running driver);
* [x] the driver as a child process, its download when it is missing and
  the disabled Sinden without it.

Still to check, with a gun in hand:

* [ ] calibration, recoil (the RECOIL row);
* [ ] the other Sinden cores' maps' button codes (trigger `0x120`, d-pad
  `0x126` to `0x129`) core by core ([MiSTer notes](mister.md));
* [ ] the program installed by START UPDATE from sinden-ui's release;
* [ ] the integrator's scenarios below not covered above (the camera
  modules missing, the cold boot waiting for the clock).

For the integrator, a gun plugged, MiSTerStation running, with and
without the network (the commands run over ssh by the integrator):

1. **driver renamed away** (`mv /media/fat/misterstation/sinden-driver
   /media/fat/misterstation/sinden-driver.off`), modules there, offline:
   one `program not found at ..., downloading it`, then one `... and its
   download failed: ..., the Sinden is disabled` within a few seconds; no
   module loaded (`lsmod`), no module toast, no popup, no border, no
   crosshair, no SINDEN GUN SETTINGS, no NAVIGATE THE MENUS WITH A LIGHT
   GUN row; a light gun game launches as one without a Sinden; the menus
   answer at once; `top` shows no `sinden` thread, no `sinden-driver`
   process; a joystick hotplug or a game does not add a line; unplug and
   replug: one more;
2. **driver renamed away**, online: the program is downloaded, the modules
   loaded (CAMERA DRIVER LOADED if they were not), the toast DRIVER
   INSTALLED, the driver starts (`pgrep sinden-driver`), the border and
   SINDEN GUN SETTINGS appear, without restarting MiSTerStation;
3. **modules removed** (`mv /media/fat/linux_modules
   /media/fat/linux_modules.off`, `rmmod` them if loaded; driver
   present), offline: one `Sinden: the camera's modules are not loaded,
   getting them`, then one `Sinden: no camera modules for kernel
   6.18.38-MiSTer, and their download failed: ..., the Sinden is
   disabled`; no driver process started, no popup; the same, online: the
   modules downloaded under `/media/fat/linux_modules`, loaded, the
   driver started, `downloader.ini` untouched;
4. **cold boot, gun plugged, network up, nothing set** (no RTC: the clock
   at 1970 when the scan runs): the job waits for the clock (NTP), then
   fetches and the Sinden comes up by itself; with the cable pulled
   instead: an immediate `... the clock is not set and there is no network
   address`, no 90 s wait (`top`);
5. **both removed**, offline: only the driver line (`... download failed`),
   no module line, no module loaded or downloaded;
6. **both present**: nothing downloaded, the modules loaded
   (CAMERA DRIVER LOADED), then the driver started, as before;
7. the modules absent with the driver present and the kernel's UVC
   somehow loaded (`/sys/module/uvcvideo`): the driver runs; note how it
   behaves when its camera cannot be opened (the gun's `stopped` state and
   error, or an exit and the restarts) and the log lines.

### The UI inside the border on the board

Batocera's UI shrunk inside the border (I13, see the
[Batocera input notes](batocera-input.md#the-ui-inside-the-border)[^batocera-input]),
with a Sinden plugged on the MiSTer, MiSTerStation running at 1080p
(the menu core), `--debug`:

1. **Medium border (the default)**: the white border is 39 pixels wide on
   the four sides; the whole UI (system view, game list, the main menu,
   a message box, the help bar, the clock) is inside it, scaled (the
   carousel, the texts and the background a little smaller, nothing cut
   at the edges); the camera's capture (the driver's debug image or
   `sinden-driver --status`) still finds the border; the crosshair goes
   to the screen's edges, over the border.
2. **Shots**: aim at a menu row near each corner of the main menu and
   fire: the row under the crosshair is selected and confirmed (a switch
   toggles); aim at a help prompt: its action runs; aim at the border:
   the selected row is confirmed (`gun_menu_shot`). In the system view,
   aim at a carousel logo away from the center: the view goes to it.
   Drag the volume slider of SOUND SETTINGS with the trigger held: the
   knob stays under the crosshair.
3. **Sizes and ratio**: CONTROLLER SETTINGS > SINDEN GUN SETTINGS, BORDER
   SIZE THIN (20 pixels) and BIG (20 black + 39 white), BORDER RATIO 4:3
   (the UI squeezed into the 4:3 frame's inside, black bars on the
   sides): the UI follows at once, the shots still hit what is aimed at.
4. **Modes**: BORDER MODE HIDDEN and IN GAME ONLY: no border and the UI on
   the whole screen, as without a gun; NORMAL again: shrunk again. Unplug
   the gun: the UI goes back to the whole screen in the next frame;
   replug: shrunk again.
5. **Screensaver**: let it start (dim, black, slideshow, video): no
   border and the screensaver on the whole screen; a shot or a button
   ends it and the UI is shrunk again.
6. **Motion**: hold Right in the system view: the half-size frames keep
   the border sharp at the full size (the core's background) and the UI
   inside it; `perf-stats` shows the frame rate (30 fps before this
   change with the border drawn over the whole UI) and the pixel loops;
   note both, and the idle CPU of the system view, in the
   [native backend notes](backend-native.md).
7. **Menu with a blurred background** (a theme with a `fadeShader`, or
   carbon's `menuShader`): the blurred frozen screen behind the menu is
   the shrunk UI at its place (not shrunk a second time), the border
   around it.
8. A video in a game list (the FPGA's video layer): the video is inside
   its frame, shrunk with the UI.

## Open questions

* `get_config` with `--set`: the values reported are taken to be the
  forced ones (`Joystick` 1).

[^service]: sinden-ui README (the driver's service and its configuration)
[^releasing]: sinden-ui driver.lock (the driver's released binaries)
[^main-input]: Main_MiSTer input.cpp (Sinden USB identifiers)
[^batocera-input]: Batocera input porting notes (gun manager, Sinden border)
[^decisions]: Decisions (the Sinden light gun driver, 2026-11-26)
