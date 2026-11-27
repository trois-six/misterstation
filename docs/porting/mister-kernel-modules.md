---
type: Porting Notes
title: "Kernel modules for a Sinden lightgun on a stock MiSTer kernel"
description: How the V4L2/UVC kernel modules a Sinden lightgun needs reach a stock MiSTer Linux kernel without changing it (built for every kernel by a public repository, installed by Downloader from its database like every other MiSTer file, loaded by MiSTerStation only while a Sinden is plugged), with the security model, the costs and what needs the board.
tags: [porting, mister, system, kernel, modules, sinden, lightgun, uvc, v4l2, downloader, security]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-27T12:00:00Z }
sources:
  - { id: repo, resource: "https://github.com/trois-six/misterstation-kernel-modules", title: "misterstation-kernel-modules (the build recipe, its workflow and the Downloader database)" }
  - { id: cores, resource: "https://github.com/trois-six/misterstation-sinden-cores", title: "misterstation-sinden-cores (the Sinden cores' Downloader database)" }
  - { id: kernel, resource: "https://github.com/MiSTer-devel/Linux-Kernel_MiSTer/tree/MiSTer-v6.18", title: "Linux-Kernel_MiSTer, branch MiSTer-v6.18" }
  - { id: pr117, resource: "https://github.com/MiSTer-devel/Linux-Kernel_MiSTer/pull/117", title: "Linux-Kernel_MiSTer PR 117: V4L2 USB video devices support" }
  - { id: dl-dbs, resource: "https://github.com/MiSTer-devel/Downloader_MiSTer/blob/5d0771359ae396aaea64453e6791ac87781d78f4/docs/custom-databases.md", title: "Downloader_MiSTer custom databases" }
  - { id: update, resource: /porting/mister-system-update.md, title: "Porting notes: native MiSTer updater" }
  - { id: guns, resource: /porting/batocera-input.md, title: "Batocera input (light guns)" }
---

# Scope

A Sinden lightgun is a USB video class camera (`16d0:1097`, `16d0:1098`)
that its driver reads through V4L2. The stock MiSTer kernel has no media
support (`# CONFIG_MEDIA_SUPPORT is not set`)[^kernel], and replacing the
kernel would lose the users' updates of it. Instead, the V4L2/UVC drivers
are built as **out-of-tree modules for each stock kernel**, exactly
matching it, and:

* **built and published** by the public repository
  `trois-six/misterstation-kernel-modules`[^repo] (GPL-2.0, the
  corresponding source lives there): the recipe (scripts, patches, the
  kernel-to-commit mapping) and an active GitHub Actions workflow;
* **installed and updated by Downloader**, through the same system as
  the other MiSTer files: a Downloader database the user enables (MiSTer's
  `downloader`/`update_all`, or MiSTerStation's native
  updater[^update]), exactly like the Sinden cores' database[^cores].
  **Nothing is ever downloaded because a gun is plugged** (the one
  exception, the Sinden driver's program, is not a kernel module: see the
  [Sinden notes](sinden.md), "The Sinden without its driver");
* **loaded by MiSTerStation** (`src/app/mister/system/kernel_modules.rs`,
  feature `mister-system`) only while a Sinden is plugged, from what is
  installed, and unloaded when the last one leaves.

Not an ES or Batocera feature: nothing here changes ES's behavior.

The camera's modules are **not** part of the Sinden's try-then-disable
path: when the driver cannot run (its program missing, given up), the
modules are still loaded while the Sinden is plugged and the toasts below
still show, as before the owner's decision of 2026-11-27 ([Sinden
notes](sinden.md), "The Sinden without its driver"); a gun whose camera
cannot be opened by a running driver is disabled by the driver's status.

# The database

```ini
[misterstation_kernel_modules]
db_url = 'https://raw.githubusercontent.com/trois-six/misterstation-kernel-modules/db/db.json.zip'
```

* Files: `linux_modules/<kernel release>/<id>/` (`<id>`: the first 16
  hex digits of the SHA-256 of the kernel's `/proc/version` without its
  newline), holding the `.ko` files and `manifest.json` (`format` 1:
  `id`, `kernel_release`, `proc_version`, `vermagic`, the informational
  `zimage_sha256`, `linux_release`, `source_commit`, `source`, `recipe`,
  then `modules` in load order, each `file`, `size`, `sha256`). One
  folder per kernel build: two builds with one version number never mix,
  and the loader finds its folder by path, without listing anything.
* `linux_modules/` rather than `linux/modules/`: Downloader (and
  MiSTerStation's updater, which validates databases the same way)
  refuses any database file under `linux/`, `screenshots/`,
  `savestates/` and `downloader/`[^dl-dbs]. The database is validated by
  Downloader's own code in the workflow (`scripts/check-db.py`, as the
  Sinden cores' database is) and installed by Downloader into a scratch
  directory before it is published.
* The 3 newest kernels are listed, so the running kernel's modules stay
  installed while a Linux update waits for its reboot; Downloader
  removes the folders of older ones.
* Tags `essential`, `linuxmodules`, `sinden`, `lightgun`: a positive
  download filter (`filter = arcade`) keeps them.

## The workflow

In the public repository (`.github/workflows/build.yml`, its README
describes it): daily, on a push of the recipe, and by hand. It reads the
`linux` entry of Distribution_MiSTer's database; when that Linux release
was not built with the current recipe (the git tree of `recipe/`), it
downloads it (MD5 checked), reads its kernel, records the Linux release
on an existing build of the same kernel or builds the modules
(`recipe/build.sh --abi-check`: the image's own config plus the media
options, `find-commit.sh` or `commits.json` for the source commit, every
module checked as the kernel's loader does: vermagic equal to the stock
kernel's, every undefined symbol exported by the stock kernel) and
publishes a release with the modules, the manifest and the corresponding
source. Every run then regenerates the database from the index of the
newest builds and publishes it (the `db` branch) when it changed; the
releases of dropped builds are deleted. A failed build, a patch that no
longer applies to a new kernel, or a database that does not validate
opens an issue, closed by the next successful run.

What the build does and its two patches (videobuf2 without dma-buf, the
two-camera payload cap of PR 117[^pr117]) are described in the public
repository's README; the first build (linux_release 260912, kernel
`6.18.38-MiSTer`, commit `6a581bac4`) gave 8 modules, about 0.6 MB, whose
469 symbol references resolve against the stock image's 9723 exports.

Minutes: public repositories run GitHub-hosted Actions for free; the
daily check takes under a minute, a build about 20 minutes, a few times a
year. Nothing runs in MiSTerStation's own CI.

# Security model

Kernel modules run with the kernel's privileges, and MiSTerStation loads
them as root. The trust chain is Downloader's, the same as for every file
MiSTer installs (Main_MiSTer, the cores, the Linux image itself):

* the database comes over HTTPS from the repository's `db` branch, which
  only its workflow writes; each file is downloaded over HTTPS from the
  repository's releases and checked by Downloader (or MiSTerStation's
  updater) against the database's MD5 and size;
* the modules are built in the open by that workflow from public
  sources, and every release carries its build's corresponding source
  and recipe.

## Why no signature

The Ed25519 signature of the earlier design (a signing key held as a
secret of the kernel-modules workflow, its public key built into
MiSTerStation, checked before each load) is **dropped**: taken threat by
threat, it closes nothing that is open.

| Threat | With a pinned key | Without |
|---|---|---|
| The repository or its workflow is taken over (a push to `main`, a changed workflow) | the signature is made by that same workflow from its own secret, so the attacker signs too | same reach; the released source and recipe of every build are what makes this auditable, not a key |
| The network (database or release asset) | nothing: the key would catch it only after TLS already did | HTTPS, plus Downloader's MD5 and size from a database fetched over HTTPS |
| The SD card is written (another machine, a script, a core, a USB drive plugged in) | the modules would be refused, but the attacker who can write `linux_modules/` can write `linux/zImage_dtb` (the kernel itself), `MiSTer` (Main) and `linux/user-startup.sh`, each run as root by the next boot with no signature anywhere | the checks below: the manifest must name the running kernel and every module must match it byte for byte |
| A file half-written or damaged on the card | refused | refused (size and SHA-256 against the manifest) |

The last line is the whole argument: the Linux image and Main_MiSTer
reach the card through the same Downloader chain and are run by the
system with no signature, so a signature on the modules alone would
raise the cost of an attack by nothing while adding a key to hold, to
rotate and to lose. It would make sense only together with a signed boot
chain for the kernel and Main, which is not MiSTer's design and is not
ours to add. **Decision: not implemented**; the `db` branch's MD5 chain
and the checks below are what the loader relies on.

What the signature also checked is kept as consistency checks, made
before anything is loaded:

* **exact kernel**: the manifest's `kernel_release` equals `uname -r`,
  its `proc_version` equals `/proc/version` (compiler, build number and
  time stamp: unique to one build) and its `id` is that text's hash; its
  `vermagic` starts with the release;
* **every module**: size and SHA-256 equal the manifest's (a damaged or
  half-written card copy is refused, not loaded), and its own `vermagic`
  (read from its `.modinfo`) equals the manifest's: a module of another
  kernel is refused before the kernel sees it (no taint, no partial
  load);
* **no time-of-check gap**: the bytes checked are the bytes loaded,
  `init_module` from memory (rustix's safe wrapper, no `unsafe`) rather
  than `finit_module` on the file, which would read it again after the
  checks;
* **bounded**: the manifest is read up to 64 KB, each module up to its
  manifest size (at most 4 MB), at most 32 modules, file names
  `[A-Za-z0-9_-]+.ko`, the release a plain folder name;
* **only files of that folder**: the three folders down to the kernel's
  (`linux_modules`, the release, the id) must be folders and none a
  symbolic link, and each file is opened with `O_NOFOLLOW` and must be a
  regular file. With the file names above, nothing outside
  `<media_fat>/linux_modules/<release>/<id>/` can be read, whatever the
  manifest says and whatever was put in the folder;
* **owner and mode**: every one of them must be owned by root (what
  `/media/fat` is mounted with and what Downloader runs as) or by the
  user running MiSTerStation, and must not be writable by group or
  others. That last bit is only checked where the file system's modes
  mean something, which `/media/fat` tells us: exFAT gives every file the
  mount's mode, so when the mount point itself is writable by everyone
  the bits carry no information and only the owner is checked (on an ext4
  USB drive, where they do carry information, they are enforced).

What remains trusted: the public repository and its workflow (the
owner should keep workflow changes to themselves), GitHub, and the stock
kernel's own loader (`CONFIG_MODULE_SIG` is off in the stock kernel).

# The client

`src/app/mister/system/kernel_modules.rs`, started with the frontend in
MiSTer mode (`es_main.rs`, next to the game drives):

1. **Detection.** A `NETLINK_KOBJECT_UEVENT` socket watched by the main
   loop's wait (`wait_fds`); its filter looks for `usb_device` uevents
   (`add`, `remove`) whose `PRODUCT=` is a Sinden's. At start, and on
   each such uevent, the Sindens are counted from
   `/sys/bus/usb/devices/*/idVendor`/`idProduct`.
2. **A Sinden and no UVC driver** (no `/sys/module/uvcvideo`, which a
   kernel with UVC built in also has): a worker thread (512 KB stack)
   reads `/media/fat/linux_modules/<uname -r>/<id>/`, makes the checks
   above and loads the modules in the manifest's order. A module already
   loaded (`EEXIST`, e.g. by hand) is used and never unloaded by us; a
   module the kernel refuses unloads those loaded before it.
3. **The last Sinden unplugged**: the modules loaded here are unloaded in
   reverse order with `delete_module(O_NONBLOCK)`; one still in use
   stops the unloading (the rest stays, unloaded at the next unplug).
4. **The first Sinden ever seen**: the kernel modules database, when
   `downloader.ini` does not list it and the kernel has no UVC driver of
   its own, is offered; YES adds it as OPTIONAL DATABASES does (under the
   updater's run lock), and START UPDATE (or Downloader, Update_All)
   installs it. The question is asked once
   (`MiSTerStationSindenDatabasesOffered` in `es_settings.cfg`); the
   database stays in UPDATES > OPTIONAL DATABASES. The Sinden cores
   database is not part of this question: it has its own offer, made
   once when the gun manager first finds the gun
   (`guis::mister::sinden_cores`, `SindenCoresOffered`, see the
   [updater notes](mister-system-update.md)), so no database is offered
   twice.
5. **Messages** (toasts, `tr()`), one per plug (replugging retries):

| Case | Message |
|---|---|
| loaded | SINDEN LIGHTGUN: CAMERA DRIVER LOADED |
| no `linux_modules/` (database not installed) | ... ITS CAMERA DRIVER IS NOT INSTALLED. ADD ITS DATABASE IN UPDATES > OPTIONAL DATABASES, THEN START UPDATE (not shown when the offer is made instead) |
| no folder for this kernel (a kernel newer than the last build: the workflow builds it within a day, the next update installs it; or not a stock kernel) | ... NO CAMERA DRIVER FOR THIS LINUX KERNEL YET. IT COMES WITH A LATER UPDATE (`<release>`) |
| a check fails | ... THE INSTALLED CAMERA DRIVER DOES NOT MATCH THIS KERNEL, NOTHING WAS LOADED |
| the kernel refuses a module, a file cannot be read | ... CANNOT LOAD THE CAMERA DRIVER |

The log has the detail (which file, which vermagic, the errno).

## Cost

* No Sinden: one netlink socket (one fd in the main loop's `poll`, no
  thread, no timer); its filter runs on uevents only (a handful per USB
  device plugged or unplugged); at start, one listing of
  `/sys/bus/usb/devices` with two small sysfs reads per USB device. No
  file of the modules or of `downloader.ini` read, no module loaded, no
  polling.
* A Sinden plugged on a kernel without UVC: one short-lived worker
  thread reading about 0.6 MB from the card (held while checked and
  loaded, then freed), the first time also `downloader.ini`; about
  0.6 MB of kernel memory while loaded. The database itself costs about
  0.6 MB per kernel on the card (3 kernels at most).
* To measure on the DE10-Nano (estimates until then): the start-up sysfs
  scan (under 1 ms expected), the read and SHA-256 of 0.6 MB (a few ms
  on a Cortex-A9 after the card read), the load time.

## Tests

`src/app/mister/system/kernel_modules/tests.rs`: the kernel id
(including 260912's kernel) and folder, manifest parsing and every
refusal (format, missing id, unsafe file names, sizes, hashes,
duplicates), the exact kernel match (release, rebuilt kernel, id,
vermagic), the `.modinfo` vermagic reader, module checks (size, hash,
vermagic of another kernel), a link in the kernel's folder or in its
path, a module file writable by other users (and the same file accepted
once the mount point itself is writable by everyone, as on exFAT), a
module that is not a regular file, the owners a module may have, a kernel
with UVC, "not installed" against
"no modules for this kernel", loading in order, a folder holding another
kernel's manifest, a damaged, missing or longer module, a refused module
unloading the others, a module already loaded, unloading order and a
module in use, the uevent filter, the sysfs count, the messages, the job
decisions (first gun, rescan, last gun, failure once per plug, the offer
once), the databases offered from `downloader.ini`, and the offer taking
the place of the "not installed" toast. `update/catalog.rs` checks the
two catalog entries.

# What needs the board

* With 260912's Linux and the database enabled: START UPDATE installs
  `linux_modules/6.18.38-MiSTer/3a53fb98bca8210a/`; plug a Sinden, see
  "CAMERA DRIVER LOADED", `/dev/video0`, `v4l2-ctl --list-formats-ext`,
  the driver tracking at the expected frame rate; two guns on one
  controller (the payload cap); unplug and see the modules unloaded
  (`lsmod`); replug.
* The first-Sinden question on a card without the databases, YES, then
  START UPDATE.
* The costs above.
* Not done: a qemu boot test (no emulated board runs the socfpga kernel
  as configured).

[^repo]: misterstation-kernel-modules (the build recipe, its workflow and the Downloader database)
[^cores]: misterstation-sinden-cores (the Sinden cores' Downloader database)
[^kernel]: Linux-Kernel_MiSTer, branch MiSTer-v6.18
[^pr117]: Linux-Kernel_MiSTer PR 117: V4L2 USB video devices support
[^dl-dbs]: Downloader_MiSTer custom databases
[^update]: Porting notes: native MiSTer updater
