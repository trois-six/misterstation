---
type: Roadmap
title: Roadmap
description: What is planned next for MiSTerStation, in the user's terms, without dates.
tags: [misterstation, roadmap]
status: stable
sources:
  - id: nds4mister
    resource: https://github.com/SplashDev88/NDS4MiSTer
    title: "NDS4MiSTer: an experimental hybrid Nintendo DS core for MiSTer"
  - id: dreamster
    resource: https://github.com/skmp/DreamSTer
    title: "DreamSTer: a hybrid Dreamcast core for MiSTer"
---

# Roadmap

> Part of the [MiSTerStation documentation](index.md).
> See also: [Features](features.md) · [Known limits](porting/follow-ups.md)

What we would like to do next. The order is not fixed and there are no
dates.

# For every machine

* **Arcade versions grouped.** One entry per arcade game, with its regional
  versions and clones behind it, instead of one line for each.
* **Theme templates.** Pieces of a theme written once and reused, so that a
  theme is shorter to write and to maintain.

# On a MiSTer

* **The FPGA's drawing on an analog CRT.** The menu core that lets the FPGA
  compose the screen works on HDMI only. A CRT gets the software drawing.
* **Hybrid cores.** Some cores run partly on the MiSTer's processor and are
  started by a script, such as NDS4MiSTer[^nds4mister] (Nintendo DS) and
  DreamSTer[^dreamster] (Dreamcast). MiSTerStation would launch them like
  any game, wait for them to end and take the screen back, and they would
  install without a network like everything else.
* **Backup of your data.** Settings, gamelists, saves and save states copied
  to a drive or a network share from the menu.
* **A support file.** One archive with the log, the settings and the system's
  messages, to attach to a bug report.
* **A BIOS check.** Which files a system's core needs, which are missing,
  and a warning before a game that cannot start.

[^nds4mister]: NDS4MiSTer: an experimental hybrid Nintendo DS core for MiSTer
[^dreamster]: DreamSTer: a hybrid Dreamcast core for MiSTer
