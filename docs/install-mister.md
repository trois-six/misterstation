---
type: Guide
title: Installing MiSTerStation on a MiSTer
description: Step by step, how to install a MiSTerStation release on a MiSTer from its SD card without SSH, a network or a compiler, then update it, start it with the MiSTer, stop it and remove it.
tags: [misterstation, install, update, mister, guide]
status: draft
sources:
  - { id: installer, resource: "https://github.com/trois-six/misterstation/blob/main/resources/mister/install_misterstation.sh", title: "install_misterstation.sh and install.sh" }
  - { id: dropin, resource: "https://github.com/MiSTer-devel/Downloader_MiSTer/blob/main/docs/drop-in-databases.md", title: "Downloader's drop-in databases" }
  - { id: mister, resource: /MISTER.md, title: "MiSTerStation on MiSTer FPGA" }
---

# Installing MiSTerStation on a MiSTer

> Part of the [MiSTerStation documentation](index.md).
> See also: [MiSTerStation on MiSTer FPGA](MISTER.md) · [Features](features.md)

You need a MiSTer that already works: its cores and games are in place.
No network and no SSH are needed. MiSTerStation is a program beside
Main_MiSTer: the official menu and `MiSTer.ini` are not changed.

# Install

1. From the [latest release](https://github.com/trois-six/misterstation/releases/latest),
   download `misterstation-mister-<version>.tar.gz` and
   `install_misterstation.sh`.
2. Copy both to the MiSTer's SD card, in a card reader or over the
   network:
   * the `.tar.gz`, without unpacking it, to the root of the card (or of
     a USB drive plugged in the MiSTer);
   * `install_misterstation.sh` to the `Scripts` folder.
3. On the MiSTer, open the main menu, then **Scripts**, and choose
   `install_misterstation`. It checks the files, installs them and asks
   whether MiSTerStation starts with the MiSTer: **A** (or Enter) for yes,
   **B** or nothing for no.
4. Choose `misterstation` in **Scripts** to start it.

The archive can be deleted afterwards[^installer].

## With Update All or Downloader

On a MiSTer with a network, Update All and Downloader can install
MiSTerStation and keep it up to date[^dropin]:

1. From the [latest release](https://github.com/trois-six/misterstation/releases/latest),
   copy `downloader_misterstation.ini` to the root of the SD card, beside
   `downloader.ini`.
2. Run `update_all` or `downloader` in **Scripts**.
3. Choose `misterstation` in **Scripts** to start it. The first start asks
   whether it starts with the MiSTer.

If the screen stays on the MiSTer's own menu, look at `fb_terminal` in
`MiSTer.ini`: it must be 1, its value when the line is absent. A CRT needs
one more setting, see
[the analog output](MISTER.md#the-analog-output-crt-output)[^mister].

# First steps

* The games are read from the MiSTer's own folders (`/media/fat/games`,
  `_Arcade`): the systems that have some are listed.
* **Start** opens the main menu. SYSTEM SETTINGS has the network, the
  controllers, the display and the updates.
* The menu button of the MiSTer shows Main's menu. `misterstation` in
  **Scripts** comes back.
* Themes: main menu, UPDATES & DOWNLOADS where a network is available, or
  a theme's folder copied to
  `/media/fat/misterstation/.emulationstation/themes/`.

# Update

MiSTerStation says when a newer release exists (it only looks, and only
with a network). To install it, stop MiSTerStation, copy the new archive
to the card and run `install_misterstation` again. The settings, favorites,
game lists and themes are kept; an `es_systems.cfg` you edited too, the new one
being put beside it as `es_systems.cfg.new`[^installer].

With `downloader_misterstation.ini` on the card, Update All, Downloader and
MiSTerStation's own UPDATES install the new release. It runs from the next
start of MiSTerStation.

# Stop, or start with the MiSTer

* QUIT in the main menu gives the screen back to the MiSTer's menu.
* To start it with the MiSTer later on, run `install_misterstation` again
  and answer yes, or run
  `/media/fat/Scripts/misterstation.sh --autostart` over SSH. To stop starting it, remove the line that names
  `misterstation.sh` from `/media/fat/linux/user-startup.sh`.

# Remove

Delete `downloader_misterstation.ini` from the root of the card first if it
is there, or the next update installs MiSTerStation again. Then delete
`/media/fat/misterstation` (with its settings, themes and game
lists), `misterstation.sh` and `install_misterstation.sh` in
`/media/fat/Scripts`, and its line in `/media/fat/linux/user-startup.sh`.
The games and what MiSTerStation wrote beside them (`gamelist.xml` and
artwork) stay.

# If something goes wrong

`/tmp/misterstation.log`, lost when the MiSTer is turned off, and
`/media/fat/misterstation/.emulationstation/es_log.txt` say what happened.
Over SSH, `/media/fat/misterstation/misterstation --check-install` checks
the installation ([details](MISTER.md#checking-an-installation-over-ssh)).

[^dropin]: Downloader's drop-in databases
[^installer]: install_misterstation.sh and install.sh
[^mister]: MiSTerStation on MiSTer FPGA
