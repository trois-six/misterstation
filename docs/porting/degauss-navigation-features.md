---
type: Porting Notes
title: "Porting notes: Degauss's navigation features (personal folders, folder artwork and options, controller tester, nearby artwork, duplicate presses, startup prompt)"
description: How MiSTerStation re-implements the navigation features of the Degauss MiSTer frontend from its documented behaviour (the artwork a folder takes from its single game, the per-folder FOLDER POSITION and GAME NAME DISPLAY, the personal folders and the edited order of the system view, the controller tester, the artwork of the neighbours prepared at rest, the 40 ms duplicate press filter and the three-second prompt before the startup game), with the settings, the costs, the deviations and the tests.
tags: [porting, degauss, input, settings, gamelist, collections, images, controllers]
status: draft
generated: { by: claude-code/claude-opus-5-6, at: 2026-12-24T14:36:50Z }
sources:
  - { id: degauss, resource: "https://github.com/giancarloerra/Degauss/blob/v1.3.4/README.md", title: "Degauss README v1.3.4: Personal Home, Folder Options, Folder artwork, Controllers, Start Last Game on Boot (PolyForm Noncommercial: behaviour only)" }
  - { id: degauss-releases, resource: "https://github.com/giancarloerra/Degauss/releases", title: "Degauss release notes: duplicate presses, image preparation" }
  - { id: startup, resource: /research/startup-large-library.md, title: "Start-up with a large library" }
---

# Scope

The owner's decision of 2026-12-14 ("everything Degauss has"): the
navigation features of Degauss[^degauss] MiSTerStation lacked,
re-implemented from its README and release notes (its code is not used).
None changes what ES or Batocera does by default: every one is off, or a
screen the user opens.

| Feature | Setting (default) | Code |
|---|---|---|
| Folder artwork from a single game | `FolderArtworkFromGame` (off) | `FileData::folder_artwork_game` |
| Folder position | `<system>.folder["<path>"].uifolders` (unset, global) | `src/app/views/folder_options.rs` |
| Game name display | `GameNameDisplay` (`""`, full), `<system>.folder["<path>"].uinames` (unset, global) | `src/app/views/gamelist/name_tags.rs`, `folder_options.rs` |
| Personal folders | `PersonalHome` (off), `personal_home.xml` | `src/app/personal_home.rs`, `src/app/guis/gui_edit_home.rs` |
| Controller tester | (a screen) | `src/app/guis/gui_controller_tester.rs` |
| Nearby artwork | `PreloadNeighbourArtwork` (on) | `src/app/views/artwork_prefetch.rs` |
| Duplicate presses | `DebouncePresses` (off) | `src/core/backend/debounce.rs` |
| Startup prompt | `StartupGamePrompt` (off) | `src/app/guis/gui_startup_game.rs` |

# Folder artwork from a single game

GAMELIST OPTIONS → FOLDER ARTWORK FROM A SINGLE GAME. A folder without an
image of its own shows the picture of its games when there is only one:

* one game with a picture, whatever the games without one beside it;
* or several games that all have the same picture.

Two different pictures, no picture, or several games sharing one beside a
game without any: the folder is shown as before. Hidden games and folders
do not count; sub-folders do. The folder's own image always wins.

The folder keeps its name, description and count, and inherits neither the
video nor the marquee. Where Batocera's preview draws a grid of
thumbnails for a folder without an image, the single picture is shown
instead.

It is answered from the loaded lists: the walk reads the games' metadata
in memory and ends at the second picture. No file is looked up (a local
image found only by `LocalArt` is not seen) and nothing is written: the
lists ask `get_shown_image_path` and `get_shown_thumbnail_path`, while
`get_image_path`, which DELETE GAME, the scrapers and the gamelist use, is
unchanged. Off: one settings read per folder shown.

# Options of a folder

GAMELIST OPTIONS → VIEW OPTIONS has, next to FOLDER SCREEN ROTATION (see
the [small features](degauss-small-features.md)), two choices for the
folder the list shows, the system's own at its top. Both are USE GLOBAL by
default and are not inherited by the sub-folders.

* **FOLDER POSITION**: BEFORE GAMES, AFTER GAMES or SORTED WITH GAMES; the
  global choice is Batocera's SHOW FOLDERS FIRST. The row shows only where
  folders are listed (SHOW FOLDERS, Batocera's `FolderViewMode`, is
  `never` by default). SORTED WITH GAMES is not in Degauss: it is ES's
  own order, which a folder could otherwise not return to.
* **GAME NAME DISPLAY**: the full name, without the `(...)` tags, without
  the `[...]` tags, without both, or keeping only the tags naming a
  region, a disc, or either. The global choice is in GAMELIST OPTIONS.

The names are shortened when the list is filled (`GameNameFormatter`):
files, metadata, sorts, filters and the info panel keep the full name. A
name made only of tags is shown whole. ES's ` [SYSTEM]` suffix in
collections is not a tag. Regions are the words of the No-Intro, Redump
and TOSEC names and the upper-case codes of GoodTools; a disc is `Disc`,
`Disk`, `CD`, `Side`, `Tape` or `Part` with a number or a letter.

A folder's picture is changed as before: the metadata editor's IMAGE on the
folder.

Cost: one configuration lookup for each when a list is made; no work per
name with the full names.

The cursor stack is now set before the list is filled when the cursor is
moved into another folder (`ISimpleGameListView::enter`): the names, the
`..` entry and the path shown are those of the folder entered.

# Personal folders

GAME COLLECTION SETTINGS → PERSONAL HOME. ES's home is the system view, so
that is where Degauss's Personal Home goes:

* **Personal folders** are rows of the system view. They hold shortcuts to
  games, systems, collections and folders of a library, and sub-folders,
  up to three levels.
* **ADD TO A PERSONAL FOLDER** (GAMELIST OPTIONS) adds the selected game or
  folder, the folder open or the system, to an existing folder or a new
  one. It appears at once.
* **EDIT HOME** lists the rows of the system view, hidden ones included.
  Left and right move the selected row; A moves, hides or shows it, and for
  a personal folder opens, renames or removes it. Inside a folder the
  entries are moved, sent to another folder, renamed (folders) or removed.
  Nothing changes until SAVE. Hiding every system is refused.
* A shortcut to a system or a folder opens that list; Back at its top
  returns to the entry it was opened from. Showing the system view in
  between ends that.
* A target that no longer exists stays saved and is shown as NOT
  AVAILABLE. Removing a folder removes only the organisation.

The organisation is one file, `personal_home.xml` in the configuration
folder, written atomically; an unreadable one is kept aside:

```xml
<personalHome>
	<rows>
		<row system="Weekend" />
		<row system="nes" hidden="true" />
	</rows>
	<folder name="Weekend">
		<game system="nes" path="/media/fat/games/NES/A.nes" name="A" />
		<library system="nes" path="/media/fat/games/NES/RPG" name="RPG" />
		<folder name="Shelf"><system system="snes" name="Super Nintendo" /></folder>
	</folder>
</personalHome>
```

`personal_home::apply` runs at the end of `update_systems_list`: each
personal folder is a collection-like system whose list keeps the user's
order (no sort, folders kept, no favorites on top), then the systems take
the order of `<rows>`; a system missing from it stays after the one it
follows. Games are collection entries, refreshed and removed with their
source. The `logos` folder gives a personal folder or sub-folder a picture
by its name, as for a system.

Deviations from Degauss:

* a shortcut is always in a folder: the system view only shows systems;
* cores and scripts cannot be added: they are not entries of a game list;
* SAVE and an addition list the systems again; SAVE returns to the first
  screen.

Hiding a row differs from Batocera's SYSTEMS DISPLAYED (`HiddenSystems`),
which may also stop the system from loading its games.

Cost: off, one settings read each time the system list is made. On, one
small file read at start and one lookup by path per shortcut.

# Controller tester

CONTROLLER SETTINGS → TEST CONTROLLERS shows every connected controller
with its buttons held (number and mapped name), D-pad and axes (raw, in
percent), and the last action understood from any of them. Nothing pressed
there navigates; the list follows the controller used and a keyboard's
arrows scroll it.

To leave, hold the back button or START for two seconds on any controller,
any button on a controller that is not configured, or press Escape. The
hold must start on the screen: a stuck button does not close it. START is
not in Degauss: it lets a user whose back button is the broken one leave.
All the controllers are on one screen instead of one screen each.

`FirstJoystickOnly` is suspended while it is open. An axis moving under the
dead zone gives no input to the interface; the screen reads it from the
input manager (`read_axes`) at each update, and draws only what changed.

# Nearby artwork

UI SETTINGS → PREPARE NEARBY ARTWORK. After 250 ms at rest, the artwork of
the two next entries in the direction of the last move, the previous one
and a third next one is decoded by the texture loader's thread, one image
at a time, 250 ms apart.

Compared first with what exists[^startup]: the start-up loader pool loads
the systems, not the games' images; the deferred images only cover what
the page shows; `preloadExtraNeighbours` is the system view's. Nothing
prepared the next game's picture: with a RetroPie theme it is decoded on
the main thread at the step, with a Batocera theme it appears once the
loader has read it. So the option brings something, but costs reads and
memory for games that may never be selected. It is on by default, unlike
Degauss's: the owner's decision of 2026-12-24, after the measurement
below.

At most 16 textures are kept, and none is asked for once the textures take
half of `MaxVRAM`. No thread or timer of its own; nothing while the list
moves; what is ready stays ready while a button is held.

Measured on the DE10-Nano (2026-12-23, 200 games with a 640x480 PNG of
620 KB each, one step every 3 s, the page cache emptied first): the same
one file read per step on as off, decoded before the step instead of after
it (about 0.2 s each); no more CPU time over 12 steps; three files more
where the list stops, and about 10 MB more memory. Off, the picture shows
about 0.2 s after the step.

# Duplicate presses

IGNORE DUPLICATE PRESSES[^degauss-releases], next to the X/Y swap (OTHER
SETTINGS, or Batocera's user interface options): a press
within 40 ms of the last press of the same button of the same device is
dropped, with its release. It is filtered where the events are read, by
the kernel's time of each event, so that a slow frame never merges two
deliberate presses. Buttons, keys and digital D-pads are filtered, analog
axes are not.

Deviation: when the button bounces as it is pressed and is then held, the
hold is the dropped press and does not repeat; pressing again works.

# Prompt before the startup game

ASK BEFORE THE STARTUP GAME, shown under STOP LAUNCHING THIS GAME AT
STARTUP when there is a startup game. Batocera launches it before the
interface shows; with the option, the interface starts, says which game is
about to start, and launches it after three seconds from its game list
(with its present core and options, not the command saved with it).
CANCEL, or back, leaves the interface. A game no list holds is not
launched, and the log says so.

# Tests

Unit tests in each file above: the artwork rules, the folder choices and
the names, the file, the order, opening and returning, the editor, the
tester's state and its exits, the preparation's pace and bounds, the filter
by kernel time, the countdown.

To check on the board: the filter with a worn pad, the tester with pads
behind Main_MiSTer's grab, the return to a personal folder after a core,
and what the preparation gains with converted artwork.

[^degauss]: Degauss README v1.3.4
[^degauss-releases]: Degauss release notes
[^startup]: Start-up with a large library
