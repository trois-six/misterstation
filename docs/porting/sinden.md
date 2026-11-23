---
type: Porting Notes
title: "Native Sinden light gun driver"
description: "How MiSTerStation drives a Sinden light gun itself (feature sinden) through the private sinden-driver crate: what stays in MiSTerStation (detection in the gun manager, in every build, the drivers' lifecycle, the key file and configuration under the ES folder, the message), the dependency and its pin, the key file, the costs and what needs the board."
tags: [porting, sinden, light-gun, mister, v4l2, serial, camera]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-23T16:30:00Z }
sources:
  - { id: spec, resource: ../research/sinden/overview.md, title: "Sinden Lightgun driver specification" }
  - { id: spec-serial, resource: ../research/sinden/01-serial-protocol.md, title: "Sinden specification, part 01: serial protocol" }
  - { id: spec-config, resource: ../research/sinden/05-configuration.md, title: "Sinden specification, part 05: configuration" }
  - { id: crate, resource: https://github.com/trois-six/sinden-driver, title: "sinden-driver (private): the driver crate, its README and docs/design.md" }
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
crate's `docs/spec/`). The code started here (`src/core/sinden/`,
`src/core/sys/v4l2.rs`) and moved there with its history; the crate also
builds a command-line driver that stands in for Sinden's own on other
systems. Its design, costs, choices where the specification is
ambiguous, tests and what needs a real gun are in its `docs/design.md`
and README.

## Provenance and the key file

The specification was derived from analysis of the official Sinden
driver, for interoperability with the user's own hardware. It describes
behavior, protocols and formats, and the driver was written from it
alone; sinden-driver is MIT, as MiSTerStation.

The gun only answers a driver that knows two constant ASCII strings of
the handshake, `K1` (73 characters) and `K2` (70 characters)[^spec-serial].
They are **not** in this repository nor in the crate (code, tests,
documentation, history). The user provides them in a key file:

* path: `~/.emulationstation/sinden/sinden.keys`
  (`core::sinden::key_file_path`);
* format: text, one `K1=` line and one `K2=` line; empty lines and lines
  starting with `#` are ignored; the value is everything after the first
  `=` to the end of the line (a final `\r` removed, nothing trimmed),
  printable ASCII, exactly 73 and 70 characters:

```text
# Sinden handshake strings
K1=<the 73 characters>
K2=<the 70 characters>
```

The file holds the user's keys: when its mode lets other users read it,
the reason is logged once a run (`chmod 600`), without ever naming the
values.

Without a valid file, the gun is still a plain gun for the gun manager
(its HID interfaces, its border), but no driver starts: the reason
(file missing with its path, a line that is neither `K1=` nor `K2=`, a
missing or duplicated key, a wrong length, a non-ASCII character) is
logged as an error and shown once per run as a toast. The values are
never logged. The tests use made-up keys.

## Configuration file

`~/.emulationstation/sinden/sinden.config` (`core::sinden::config_path`),
in the format of Sinden's `LightgunMono.exe.config`, so the user's
existing file can be copied as is; every key of part 05 is
read[^spec-config], `...P2` keys for the second gun. The driver's
command-line arguments are keys of the same file: `ResourceMode` (`max`,
`medium`, `low`; default `medium`), `Joystick` (0/1) and `Smooth` (0/1).
The file is read when a gun appears.

## What stays in MiSTerStation

| File | Role |
|---|---|
| `src/core/sinden.rs` | the integration: the key file and configuration paths under the ES folder, the crate's `Service` created at the first Sinden (thread-local, like ES's singletons), `sync` from the gun manager's scan, the key file's message once a run |
| `src/core/gun_manager.rs`, `src/core/input_manager/sysfs.rs` | recognise a Sinden by its USB identifiers and keep one gun per Sinden in every build (the Sinden cores need it without the driver, see the [input notes](batocera-input.md)); with the feature, the gun manager calls `sinden::sync` with the Sindens' USB devices |
| `Cargo.toml` | `sinden = ["dep:sinden-driver"]`: the crate without its command-line driver (`default-features = false`), through the placeholder package of `placeholder/sinden-driver` |

### Lifecycle (free when unused)

* The gun manager's scan (start, return from a game, joystick hotplug,
  the evdev source's `/dev/input` watch) already lists
  `/sys/class/input`. For each event node udev does not mark a gun it
  also reads `device/id/vendor` (and `device/id/product` only for vendors
  16c0 and 16d0; `sysfs::gun_node`); a Sinden is vendor 16c0 or 16d0 with
  product 0f01, 0f02, 0f38 or 0f39, as Main_MiSTer recognises
  it[^main-input]. The gun's USB device is found by walking up its sysfs
  path to the directory holding `idVendor` (`sysfs::usb_device`). One
  event node per gun becomes a gun of the gun manager (udev's
  `ID_INPUT_GUN` node when udev marks one, else the first node whose
  `capabilities/abs` has X and Y), with the border[^batocera-input].
  This detection is the gun manager's, in every build; the feature only
  adds the driver. On a Batocera installation no id is read: its udev
  rules merge a Sinden's raw nodes into one virtual gun, and its own
  Sinden service drives the gun, so the native driver never starts
  there.
* `sinden::sync(present)` creates the crate's `Service` at the first
  Sinden, which stops the drivers of the guns gone (stop event, then
  join) and starts one thread per new gun (two at most, player 1 and 2:
  the lowest free number). The key file and the configuration are read
  only then.
* No Sinden plugged: no service, no thread, no descriptor, no
  allocation, nothing read beyond the one `id/vendor` file per event node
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
  (`scripts/sinden-driver.sh`, `just verify-sinden`,
  `just build-mister`). Why, and the trade-offs: "Private dependencies"
  in the [development guide](../development.md) (the
  `SINDEN_DRIVER_TOKEN` secret for CI, to be created by the owner).
* The crate's own unsafe code (the raw `ioctl` and the capture buffers'
  mappings) is counted by its own allow-list test. Here, nothing changed
  in `tests/unsafe_allowlist.rs`: the driver never added unsafe code to
  MiSTerStation (it used `core::sys::ioctl` and `core::sys::mmap`, whose
  helpers other modules still use).
* The crate's dependencies are already in MiSTerStation's tree (rustix,
  libc, bytemuck, ring, zune-jpeg, log): the feature adds the driver's
  code only.

## Costs

Estimated, to be measured on the DE10-Nano (the crate's design notes
detail them):

| Item | Cost |
|---|---|
| No Sinden plugged | nothing at run time; one small `id/vendor` read per event node udev does not mark a gun, per scan (none on a Batocera installation) |
| Binary (feature `sinden`) | the driver's code (tens of KB); its dependencies are already linked |
| Memory per gun at 320x240 | about 1.2 MB (RGB frame, mask, labels, statistics, mmap buffers) plus a 256 KB thread stack |
| CPU per processed frame | dominated by the MJPEG decode of 320x240; medium mode (default) decodes every other frame, low mode none while the trigger is up |

## Tests

* `core::sinden`: the files under the ES folder; nothing created while
  no Sinden is plugged; without a key file nothing starts and the message
  is given once; drivers follow the guns present (two at most, the free
  player); a real driver thread stops at once with its gun; a key file
  other users can read is warned about once and the keys never reach the
  log.
* Gun manager (with the feature): a Sinden found by its USB identifiers
  (one node: the first with X and Y), its driver started and stopped
  with it; without the key file the gun is a plain gun and the toast
  names the file; another device of the same vendor is not a gun (the
  gun manager's fake sysfs tree). Without the feature, the detection's
  own tests (one gun per Sinden, udev's node first, nothing on
  Batocera) are in the [input notes](batocera-input.md).
* The driver itself: the crate's tests (protocol on pseudo-terminals with
  a simulated gun, the image pipeline on synthetic frames, the aim, the
  camera decoding, the service, the command-line driver), also under
  qemu-arm.

## What needs the board

* The whole chain with a real gun: handshake with the user's key file,
  positions in a MiSTer core and in the menu (the gun manager's
  crosshair), calibration, recoil.
* V4L2 on the MiSTer kernel (the time32 `v4l2_buffer` layout on ARMv7),
  the camera pairing with two guns.
* Which HID node the gun manager should follow (mouse or joystick mode)
  when no udev rule marks one: the first with X and Y today, the one also
  reporting `BTN_LEFT` if the joystick node comes first (see the
  [input notes](batocera-input.md), "To check on hardware").
* The costs above, measured.

[^spec]: Sinden Lightgun driver specification
[^spec-serial]: Sinden specification, part 01: serial protocol
[^spec-config]: Sinden specification, part 05: configuration
[^crate]: sinden-driver (private): the driver crate, its README and docs/design.md
[^main-input]: Main_MiSTer input.cpp (Sinden USB identifiers)
[^batocera-input]: Batocera input porting notes (gun manager, Sinden border)
