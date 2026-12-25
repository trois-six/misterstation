---
type: Porting Notes
title: Batocera control center
description: "The card that slides over the frontend or a running game on a Batocera installation: who shows it, its window, its description file and its theme."
tags: [batocera, control-center, wayland, x11, hotkeys, theme]
status: draft
sources:
  - { id: b-app, resource: https://github.com/batocera-linux/batocera-emulationstation/tree/master/es-app/src/controlcenter, title: "Batocera's controlcenter folder (ControlCenterApp, GuiControlCenter, CcShell, CcSpectrum, GuiTextViewer)" }
  - { id: b-themes, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/master/THEMES.md, title: "Batocera THEMES.md" }
  - { id: b-system, resource: https://github.com/batocera-linux/batocera.linux, title: "batocera.linux (controlcenter.xml, batocera-controlcenter, labwc's rules)" }
---

# Batocera control center

The control center is a card that slides down from the top of the screen: the
running game, its save states and achievements, the sound, the brightness, the
performance, the monitor, the outputs, the capture and the music. Recent versions
of Batocera's EmulationStation draw it[^b-app], where Batocera 43.1 has a GTK
program. MiSTerStation does the same, re-implemented from the behavior.

It exists **on a Batocera installation only**: what it controls belongs to
Batocera. A MiSTer build does not contain it.

## Who shows it

Batocera's script `batocera-controlcenter` is the entry point of the hotkeys and
of the menus[^b-system]. The card is drawn in one of two ways:

| | When | Who draws |
|---|---|---|
| In front | the frontend shows, on a single screen | the frontend, on its own window |
| Second program | a game runs, or there are several screens | `emulationstation --controlcenter`, a process beside the frontend with a window above the game's |

* HOTKEY + the control center's button in the frontend shows it at once when it
  can, else runs the script.
* The script asks the frontend first: `GET /controlcenter` answers `200`
  `{"msg":"OK"}` and the card shows or hides, or `409` `{"msg":"NOT IN FRONT"}`
  and the script turns to the second program.
* The second program is started hidden at boot, then waits for signals: `SIGUSR1`
  shows or hides, `SIGUSR2` hides, `SIGTERM` or `SIGINT` ends it.
* Toggles less than a second apart count once: one press can arrive through the
  frontend and through `hotkeygen`.

Batocera 43.1 has no `controlcenter.xml` made for EmulationStation. There the
route answers `409`, the hotkey runs the script, and the GTK program shows as
before.

| Option | |
|---|---|
| `--controlcenter` | the program is the control center, not the frontend |
| `--controlcenter-hidden` | hidden until `SIGUSR1` |
| `--controlcenter-xml PATH` | another description |
| `--controlcenter-screen NAME` | `primary`, `secondary`, an index or an output |

## The window over the game

* **Wayland** (labwc, sway): a window as large as the screen with a transparent
  background, so the game shows around the card. It needs the OpenGL renderer.
  `controlcenter.window` is `auto`, `overlay` or `card`.
* **X11, `card`, or the software renderer**: a window without a border at the top
  of the screen, as wide as the card and 82 % of the height.
* labwc places the window by a rule on its identifier, `es-controlcenter`; with
  several screens the rule is first set to the screen chosen.
* The screen is `--controlcenter-screen`, else `controlcenter.screen`, else the
  second one.
* The card fits between the bezels (`/var/run/batocera-bezel.json`).
* The pads are taken (`EVIOCGRAB`) 100 ms after the card shows, once no button is
  held, so that the game does not hear them, and given back when the card hides
  or loses the focus.
* `/var/run/batocera-controlcenter.shown` exists while it shows.
* `controlcenter.pause` = 1 sends the game's pause hotkey when the card shows and
  hides.
* What must reach the game (`bcc_close`, quitting it) runs 0.3 s after the card
  hides, when the game has the focus again.
* A change of the theme or of the screen starts the program again, in the same
  process; a changed `controlcenter.xml` is read when the card shows.
* Its log is `es_controlcenter.txt`.

## The description

`/userdata/system/configs/controlcenter/controlcenter.xml`, else
`/usr/share/batocera/controlcenter/controlcenter.xml`, in Batocera's format (see
`control_center/model.rs`): tabs, sliders, switches, choices, buttons,
information lines, graphs, pictures, QR codes, galleries (save states,
achievements), the music player, documents (pictures, PDF, comics, text). A text
may hold `${command}`, or `${es:/route .field}`, which asks the frontend's [web
API](batocera-web-api.md) for the running game and the [music
sources](batocera-music-sources.md). The texts are translated with Batocera's
`controlcenter.mo`.

A pad, a keyboard, a mouse or a finger uses it: up and down between the lines,
left and right to change a value, the shoulder buttons between the tabs, the card
thrown up to close it.

## Theme

The card looks like the menus (the `menu` view). A `batocera` theme can adjust it
in the view `controlcenter`[^b-themes]: `container name="card"` (`size`, fractions
of the screen) and `menuBackground name="card"` (`color`).

## Files

| File | Role |
|---|---|
| `app/control_center/mod.rs` | the card in the frontend, the options |
| `app/control_center/process.rs` | the second program (feature `sdl`) |
| `core/backend/sdl/overlay.rs` | its window |
| `app/control_center/model.rs` | the description, the values, the conditions |
| `app/control_center/shell.rs` | the commands, off the UI thread |
| `app/control_center/card.rs`, `card/` | the card: input, layout, drawing, lists |
| `app/control_center/history.rs` | the graphs kept between two cards |
| `app/control_center/spectrum.rs` | the levels of the music heard |
| `app/control_center/text_viewer.rs` | the text documents |
| `app/control_center/catalog.rs` | Batocera's translations |

## Differences from Batocera

| Batocera | MiSTerStation | Why |
|---|---|---|
| draws at every frame while the card shows | draws when something moves or changes; the second program draws at least twice per second and reads the pads 60 times per second | CPU |
| the hidden program wakes 4 times per second | it waits for a signal, 5 s at most | CPU |
| the levels of the bars through libpulse | through `parec`, of the same package as the `pactl` its scripts use | no library linked |
| the window's identifier set before SDL starts | the program starts itself again once with it in its environment | SDL reads it there, and safe Rust does not change the environment |

Batocera bugs fixed: `controlcenter` was offered among a theme's game list views; a
command's answer was applied to a gallery button already deleted; a document's
download stopped after 3 s though 30 s were asked; up did nothing from a tab with
nothing to select; a card asked to close under a dialog stayed; `/controlcenter`
answered `200` without a `controlcenter.xml`.

## Costs

Nothing is read or allocated in the frontend until the card opens: one check of the
hotkey per pad button. Open, the commands of the tab shown run at the pace its
description asks, on two threads that end with the card. The second program loads
no system and no game list; `bcc.disabled` = 1 keeps Batocera from starting it.

[^b-app]: Batocera's controlcenter folder (ControlCenterApp, GuiControlCenter, CcShell, CcSpectrum, GuiTextViewer)
[^b-system]: batocera.linux (controlcenter.xml, batocera-controlcenter, labwc's rules)
[^b-themes]: Batocera THEMES.md
