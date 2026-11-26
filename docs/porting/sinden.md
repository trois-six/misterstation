---
type: Porting Notes
title: "Native Sinden light gun driver"
description: "How MiSTerStation drives a Sinden light gun itself (feature sinden) through the private sinden-driver crate: what stays in MiSTerStation (detection in the gun manager, in every build, the drivers' lifecycle, the configuration under the ES folder, joystick mode on a MiSTer), the dependency, the handshake, the costs and what needs the board."
tags: [porting, sinden, light-gun, mister, v4l2, serial, camera]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-26T12:00:00Z }
sources:
  - { id: spec, resource: ../research/sinden/overview.md, title: "Sinden Lightgun driver specification" }
  - { id: spec-serial, resource: ../research/sinden/01-serial-protocol.md, title: "Sinden specification, part 01: serial protocol" }
  - { id: spec-config, resource: ../research/sinden/05-configuration.md, title: "Sinden specification, part 05: configuration" }
  - { id: crate, resource: https://github.com/trois-six/sinden-driver, title: "sinden-driver (private): the driver crate, its README and its specification (docs/)" }
  - { id: main-input, resource: https://github.com/MiSTer-devel/Main_MiSTer/blob/master/input.cpp, title: "Main_MiSTer input.cpp (Sinden USB identifiers)" }
  - { id: batocera-input, resource: batocera-input.md, title: "Batocera input porting notes (gun manager, Sinden border)" }
---

# Native Sinden light gun driver

A Sinden light gun is a USB device with a serial port (`ttyACM*`), HID
interfaces (mouse, keyboard, joystick) and a camera in its barrel. The gun
only knows where it aims when a driver on the computer finds the screen's
white border in the camera's frames and sends it the aimed position;
the gun then reports that position through its HID interfaces. Batocera
runs Sinden's own driver (a Mono program); MiSTerStation drives the gun
itself, in Rust, so it works on MiSTer without Mono and without
Main_MiSTer's scripts.

Not part of ES. The driver is the `sinden-driver` crate[^crate], a
private repository of the owner, written from the specification in
`docs/research/sinden/`[^spec] (whose maintained copy now lives in the
crate's `docs/`). The code started here (`src/core/sinden/`,
`src/core/sys/v4l2.rs`) and moved there; the crate also builds a
command-line driver for other systems. Its use and build are in its
README.

## Provenance and the handshake

The specification was derived from analysis of the official Sinden
driver, for interoperability with the user's own hardware. It describes
behavior, protocols and formats, and the driver was written from it
alone. The crate was public (MIT, on crates.io) from 2026-11-23 to
2026-11-25; at the request of Sinden's maker, whose living it is, it is
private again and deleted from crates.io.

The gun only answers a driver that knows two constant ASCII strings of
the handshake[^spec-serial]. The private crate carries them
(`Keys::SINDEN`): there is no key file, nothing to provide, and
MiSTerStation never names them.

## Configuration file

`~/.emulationstation/sinden/sinden.config` (`core::sinden::config_path`),
in the format of Sinden's `LightgunMono.exe.config`, so the user's
existing file can be copied as is; every key of part 05 is
read[^spec-config], `...P2` keys for the second gun. The driver's
command-line arguments are keys of the same file: `ResourceMode` (`max`,
`medium`, `low`; default `medium`), `Joystick` (0/1) and `Smooth` (0/1).
The file is read when a gun appears.

On a MiSTer the guns are driven in **joystick mode** unless the file sets
`Joystick` (`core::sinden::load_config`: the crate's `Config::set`, over
the file's keys): Main_MiSTer's input maps for a Sinden, which a Sinden
launch writes ([MiSTer notes](mister.md), "Sinden cores: the gun set
up"), and MrLightgun's MiSTer guide assume it. The user's `Joystick`
(even `0`) is kept, and `JoystickP2` still applies to the second gun.
Elsewhere the file, or Sinden's default (mouse mode), decides; the
driver never starts on a Batocera installation.

The mode each gun's driver was started in is kept with it
(`core::sinden::mode`, by the gun's USB device, from the configuration
read when the gun appeared) and configures the gun's inputs, so the user
never maps it:

* MiSTerStation's own: the gun manager reads a raw Sinden from its mouse
  and its joystick nodes, the joystick mode's buttons with the mouse
  mode's roles, and its joystick is never a pad (the
  [input notes](batocera-input.md), "A raw Sinden's two modes"); this
  part needs no mode, so it works the same with another driver.
* Main_MiSTer's, at a light gun launch: `gun_manager::main_guns` gives
  each Sinden its mode (joystick mode when the native driver does not
  drive it: another driver, MrLightgun's, sets it on a MiSTer), and the
  maps are written for the joystick mode only; a gun in mouse and keyboard
  mode gets no map and a warning in the log, since Main_MiSTer gives it
  no player ([MiSTer notes](mister.md), "Sinden cores: the gun set up").

## What stays in MiSTerStation

| File | Role |
|---|---|
| `src/core/sinden.rs` | the integration: the configuration path under the ES folder, the crate's `Service` created at the first Sinden (thread-local, like ES's singletons), `sync` from the gun manager's scan |
| `src/core/gun_manager.rs`, `src/core/input_manager/sysfs.rs` | recognise a Sinden by its USB identifiers and keep one gun per Sinden in every build (the Sinden cores need it without the driver, see the [input notes](batocera-input.md)); with the feature, the gun manager calls `sinden::sync` with the Sindens' USB devices |
| `Cargo.toml` | `sinden = ["dep:sinden-driver"]`: the crate without its command-line driver (`default-features = false`), through the placeholder package of `placeholder/sinden-driver` |

### Lifecycle (free when unused)

* The gun manager's scan (start, return from a game, joystick hotplug,
  the evdev source's `/dev/input` watch) already lists
  `/sys/class/input`. For each event node udev does not mark a gun it
  also reads its input device's `device/uevent` (`sysfs::gun_node`, the
  table of `input_manager::light_guns`); a Sinden is vendor 16c0 or 16d0
  with product 0f01, 0f02, 0f38 or 0f39, as Main_MiSTer recognises
  it[^main-input], or a device named `Unknown SindenLightgun*`, as
  Batocera's rule does. The gun's USB device is found by walking up its
  sysfs path to the directory holding `idVendor` (`sysfs::usb_device`).
  Each Sinden becomes one gun of the gun manager (udev's `ID_INPUT_GUN`
  node when udev marks one, else every node whose `uevent` has absolute X
  and Y: its mouse and its joystick), with the border[^batocera-input]; the
  native driver gets the Sindens only, never another gun.
  This detection is the gun manager's, in every build; the feature only
  adds the driver. On a Batocera installation no id is read: its udev
  rules merge a Sinden's raw nodes into one virtual gun, and its own
  Sinden service drives the gun, so the native driver never starts
  there.
* `sinden::sync(present)` creates the crate's `Service` at the first
  Sinden, which stops the drivers of the guns gone (stop event, then
  join) and starts one thread per new gun (two at most, player 1 and 2:
  the lowest free number). The configuration is read only then.
* No Sinden plugged: no service, no thread, no descriptor, no
  allocation, nothing read beyond the one `device/uevent` file per event node
  udev does not mark a gun at a scan (none on a Batocera installation).
* The drivers are not stopped by `gun_manager::deinit` (game launch): the
  games need the gun. A driver that fails (handshake refused, no camera)
  logs why and ends; it is started again only when its gun is plugged
  again. While a game runs no scan runs: a gun unplugged then is seen by
  its thread (serial hang-up), a gun plugged then is driven after the
  game.

### The dependency

* `sinden-driver` is a private repository of the owner, and `sinden` is
  **not** a default feature and not part of `mister-system`: the default
  build, clippy, the test suite and `just ci` compile without it and need
  no access to it. `Cargo.toml` depends on `placeholder/sinden-driver`, a
  package that stands in for the crate (same name, version, dependencies
  and features, no code) because cargo resolves an optional dependency
  even with its feature off; a build with the feature replaces it with a
  checkout of the private crate through cargo's path override
  (`scripts/sinden-driver.sh`, `just verify-sinden`, `just verify-armv7`,
  `just build-mister`). Why, and the trade-offs: "Private dependencies"
  in the [development guide](../development.md) (the
  `SINDEN_DRIVER_TOKEN` secret of the release workflow).
* The crate's own unsafe code (the raw `ioctl` and the capture buffers'
  mappings) is counted by its own allow-list test. Here, nothing changed
  in `tests/unsafe_allowlist.rs`: the driver never added unsafe code to
  MiSTerStation (it used `core::sys::ioctl` and `core::sys::mmap`, whose
  helpers other modules still use).
* The crate's dependencies are already in MiSTerStation's tree (rustix,
  libc, bytemuck, ring, zune-jpeg, log): the feature adds the driver's
  code only.

## Costs

Measured on the DE10-Nano (2026-11-25, a gun lying on its side, not aimed
at the screen, the menu core, 1080p; the thread's `utime + stime` over 40
s):

| Item | Cost |
|---|---|
| No Sinden plugged | nothing at run time; one small `device/uevent` read per event node udev does not mark a gun, per scan (none on a Batocera installation) |
| Binary (feature `sinden`) | the driver's code (tens of KB); its dependencies are already linked |
| Memory per gun at 320x240 | about 1.2 MB (RGB frame, mask, labels, statistics, mmap buffers) plus a 256 KB thread stack |
| CPU per processed frame | 11.7 ms (the MJPEG decode of 320x240 and the border search, the camera's syscalls included) |
| Gun plugged, aimed away, before | **35 % of one core** (camera at 60 frames a second, the medium mode decoding 30 of them: 567 ticks in 40.3 s; the process was at 19 % in the system view's idle, 0.8 % without the gun) |
| Gun plugged, aimed away, after | **2.4 % of one core** (98 ticks: 3.8 frames decoded a second, the rest of the camera's 60 dequeued and given back; the process at 3.9 % in the idle) |

The medium mode (default) decodes every other frame, the low mode none
while the trigger is up: neither is enough for a gun plugged and not
used, which is the frontend's usual case: the camera runs at 60 frames a
second whatever the mode, the medium mode still decodes 30 of them, and
while no border is found the driver also cycles the camera's exposure.
A gun lying on a table sees the room: the noise passes the white test
somewhere often enough that the driver finds "a border" and aims
*off the screen* (the board's gun, lying against a sofa, gave 145
off-screen positions in 5 s and no "no border" frame), so only counting
the frames without a border would not have caught it.

### While the gun is aimed away

The driver takes a gun for aimed away after 150 processed frames in a
row that gave no position (no border, or the aim off the screen): 5 s in
the medium mode with a camera at 60 frames a second, 10 s at 30. While
the trigger and the buttons are idle (and no calibration runs, and the
mode is not low), one frame is decoded each quarter second, and the
exposure search steps every 4 decoded frames (a second) instead of every
30. A trigger press, a button change, a calibration or the first frame
that gives a position brings the full rate back at once (for the next 30
processed frames at least after an activity). A gun raised to the screen
is found within a quarter of a second, a trigger press within a frame.
This is in the crate (`Session::is_idle`, `AutoExposure::IDLE_MISSES`,
sinden-driver's `docs/architecture.md` § 2.1), from its 0.1.2; 0.1.1
always decoded at the mode's rate.

The driver's messages reach the log: `core::log` let through the records
of the crate's own target (`sinden_driver`: the gun found, its firmware
and camera, the errors that end a driver thread, and, with `--debug`, the
frame counts every 5 s and the changes to and from "aimed away"), which
it dropped with the other dependencies' before.

## Tests

* `core::sinden`: the configuration under the ES folder; joystick mode
  by default on a MiSTer only, the user's `Joystick` and `JoystickP2`
  kept; nothing created while no Sinden is plugged; drivers follow the guns present
  (two at most, the free player); each gun's mode the one its driver
  started in (per player, a file changed later applying to the guns
  started after it); a real driver thread stops at once with its gun.
* Gun manager (with the feature): a Sinden found by its USB identifiers
  (named by its first node with X and Y), its driver started and stopped
  with it, its driver's mode in `main_guns`; another device of the same
  vendor is not a gun (the gun manager's fake sysfs tree). Without the feature, the detection's
  own tests (one gun per Sinden, udev's node first, nothing on
  Batocera) are in the [input notes](batocera-input.md).
* `core::log`: the Sinden driver's records are written, another
  dependency's are not. `system_conf::is`. Gun manager: the border is a
  frame (to the renderer) exactly when its rectangles are one (thin and
  medium sizes, full width), and those rectangles are the frame
  (`the_border_is_a_frame_without_an_outer_border`).
* The driver itself: the crate's tests (protocol on pseudo-terminals with
  a simulated gun, the image pipeline on synthetic frames, the aim, the
  camera decoding, the service, the command-line driver), also under
  qemu-arm.

## What needs the board

* The whole chain with a real gun: handshake, positions in a MiSTer core and in the menu (the gun manager's
  crosshair), calibration, recoil.
* Joystick mode set by the driver (no `Joystick` key in the file) giving
  the button codes the Sinden cores' maps use (trigger `0x120`, d-pad
  `0x126` to `0x129`), core by core ([MiSTer notes](mister.md)); the log
  line `Sinden gun 1: Joystick mode` at the plug.
* V4L2 on the MiSTer kernel (the time32 `v4l2_buffer` layout on ARMv7),
  the camera pairing with two guns.
* Both modes in the menus (the gun is read from its mouse and joystick
  nodes, so the node order no longer matters), and a Sinden in mouse and
  keyboard mode at a light gun launch: the steps in the
  [input notes](batocera-input.md) and the [MiSTer notes](mister.md),
  "To check on hardware".
* The costs above, measured.

[^spec]: Sinden Lightgun driver specification
[^spec-serial]: Sinden specification, part 01: serial protocol
[^spec-config]: Sinden specification, part 05: configuration
[^crate]: sinden-driver (private): the driver crate, its README and its specification (docs/)
[^main-input]: Main_MiSTer input.cpp (Sinden USB identifiers)
[^batocera-input]: Batocera input porting notes (gun manager, Sinden border)
