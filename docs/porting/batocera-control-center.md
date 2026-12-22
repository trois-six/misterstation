---
type: Porting Notes
title: Batocera control center
description: How MiSTerStation draws Batocera's control center on a Batocera installation, on its own window in front of the game lists and in a second program over a running game, from the system's controlcenter.xml, with its options, theme elements, costs and differences from Batocera.
tags: [batocera, control-center, overlay, wayland, web-api, theme]
status: draft
generated: { by: claude-code/claude-opus-5-6, at: 2026-12-22T21:23:00Z }
sources:
  - { id: upstream, resource: /research/batocera/upstream-2026-12.md, title: "Batocera upstream review, December 2026" }
  - { id: b-app, resource: https://github.com/batocera-linux/batocera-emulationstation/tree/master/es-app/src/controlcenter, title: "Batocera's controlcenter folder (ControlCenterApp, GuiControlCenter, CcShell, CcSpectrum, GuiTextViewer)" }
  - { id: b-themes, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/master/THEMES.md, title: "Batocera THEMES.md" }
  - { id: b-system, resource: https://github.com/batocera-linux/batocera.linux, title: "batocera.linux (controlcenter.xml, batocera-controlcenter, labwc's rules)" }
---

# Batocera control center

The control center is a card that slides down from the top of the screen:
the running game, its save states and achievements, the sound, the
brightness, the performance, the monitor, the outputs, the capture and
the music. Batocera drew it with a GTK program; since upstream b66145a1
and about 20 follow-ups[^upstream] EmulationStation draws it[^b-app].
MiSTerStation does the same, re-implemented from the behavior.

It exists **on a Batocera installation only** (the owner's decision): it
is not compiled with `mister-system`, and `installation::is_batocera`
guards what calls it. MiSTer has no row, option, route or cost.

## Who shows it

Batocera's own script, `batocera-controlcenter`, is the entry point of
the hotkeys and of the menus[^b-system]. There are two ways:

| | When | Who draws |
|---|---|---|
| In front | the frontend shows, on a single screen | the frontend, on its own window |
| Second program | a game runs, or there are several screens | `emulationstation --controlcenter`, a process beside the frontend with a window above the game's |

* HOTKEY + the control center's button in the frontend shows it at once
  when it can, else runs the script.
* The script asks the frontend first: `GET /controlcenter` answers `200`
  `{"msg":"OK"}` and the card shows or hides, or `409`
  `{"msg":"NOT IN FRONT"}` and the script turns to the second program.
* The second program is started hidden at boot
  (`--controlcenter-hidden`) and then waits for signals: `SIGUSR1` shows
  or hides, `SIGUSR2` hides, `SIGTERM` or `SIGINT` ends it.
* Toggles less than a second apart count once: one press can arrive
  through the frontend and through `hotkeygen`.

Without a `controlcenter.xml` made for EmulationStation (Batocera 43.1)
the script and its program stay what they were: the route answers `409`,
the hotkey runs `batocera-controlcenter`, nothing is logged.

| Option | |
|---|---|
| `--controlcenter` | the program is the control center, not the frontend |
| `--controlcenter-hidden` | hidden until `SIGUSR1` |
| `--controlcenter-xml PATH` | another description |
| `--controlcenter-screen NAME` | `primary`, `secondary`, an index or an output |

Before this, MiSTerStation ignored `--controlcenter` as any unknown
argument: a recent Batocera would have started a second whole frontend.

## The window over the game

* **Wayland** (labwc, sway): a window as large as the screen, its
  background transparent, so the game shows around the card. It needs the
  OpenGL renderer (an EGL surface with alpha, the drawing blended with
  premultiplied alpha). `controlcenter.window` is `auto`, `overlay` or
  `card`.
* **X11, `card`, or the software renderer**: a window without a border,
  as wide as the card (at most 4:3 of the screen's height) and 82 % of
  the height, at the top of the screen.
* labwc places the window by a rule on its identifier,
  `es-controlcenter`; with several screens the rule is first set to the
  screen chosen (`batocera-labwc-config --reconfigure --controlcenter`).
* The screen: `--controlcenter-screen`, else `controlcenter.screen`, else
  the second one as `emulationstation-standalone` chooses it.
* The card fits between the bezels (`/var/run/batocera-bezel.json`) when
  they are for this screen.
* The pads are taken (`EVIOCGRAB`) 100 ms after the card shows, once no
  button is held, so the game does not hear them; given back when the
  card hides or another window has the focus.
* `/var/run/batocera-controlcenter.shown` exists while it shows.
* `controlcenter.pause` = 1 sends the game's pause hotkey when the card
  shows over a game and again when it hides.
* What must reach the game (`bcc_close`, quitting it) runs 0.3 s after
  the card hides, when the game has the focus again.
* A change of the theme, of its subsets or of the screen starts the
  program again (same process number); a changed `controlcenter.xml` is
  read again when the card shows.
* Its log is `es_controlcenter.txt`; the frontend's is not touched.

## The description

`/userdata/system/configs/controlcenter/controlcenter.xml`, else
`/usr/share/batocera/controlcenter/controlcenter.xml`, in the format of
Batocera's file (see `control_center/model.rs`): tabs, sliders, switches,
choices, buttons with or without a question, information lines, graphs,
pictures, QR codes, galleries (save states, achievements), the music
player with its bars, documents (pictures, PDF, comics, text). A text may
hold `${command}` or `${es:/route .field}`, which asks the frontend's web
API: the [running game's save states and achievements](batocera-web-api.md)
and the [music sources](batocera-music-sources.md) come through it. The
texts are translated with Batocera's `controlcenter.mo`.

A pad, a keyboard, a mouse or a finger uses it: up and down between the
lines, left and right to change a value, the shoulder buttons between the
tabs, the card thrown up to close it.

## Theme

The card looks like the menus (the `menu` view). A `batocera` theme can
adjust it in the view `controlcenter`[^b-themes]: `container name="card"`
(`size`, fractions of the screen) and `menuBackground name="card"`
(`color`).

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
| draws and wakes at every frame while the card shows | draws when something moves or changes, at least twice per second in the second program, which looks at the pads 60 times per second | CPU |
| the hidden program wakes 4 times per second | it waits for a signal or the next reading of the graphs (30 s), at most 5 s | CPU |
| the levels of the bars through libpulse | through `parec`, of the same package as the `pactl` its scripts use | no library linked |
| the window's identifier set before SDL starts | the program starts itself again once with it in its environment | SDL reads it from the environment, which safe Rust does not change |
| `controlcenter` offered among a theme's game list views | not offered | bug fixed |
| commands' answers applied to buttons of a gallery already replaced (use after free) | answers carry a number, dropped when nothing has it | bug fixed |
| a document's download stopped after 3 s though 30 s were asked | 30 s | bug fixed |
| up does nothing from a tab with nothing to select | reaches the tabs | bug fixed |
| a card asked to close under a dialog or a document stays | they close with it | bug fixed |
| `/controlcenter` answers `200` without a `controlcenter.xml` | `409` | bug fixed |

## Costs

Nothing runs, is read or allocated in the frontend until the card is
opened: one check of the hotkey per pad button (as before). Open, the
commands of the shown tab run at the pace its description asks, on two
threads that end with the card. The second program is a process of its
own that Batocera starts at boot (`bcc.disabled` = 1 prevents it); it
loads no system and no game list.

## To check on a Batocera

Tested here with a recorded renderer and pure helpers only; no window was
opened. To check on a Batocera with the new `controlcenter.xml`, on labwc
and on X11: the transparency, the place on a second screen, the pads
taken and given back, the pause, the restart after a theme change, a
touch screen, the bars, the PDF and comic manuals.

[^upstream]: Batocera upstream review, December 2026
[^b-app]: Batocera's controlcenter folder
[^b-themes]: Batocera THEMES.md
[^b-system]: batocera.linux
