---
type: Porting Notes
title: "Porting notes: Degauss's small features (hold shortcuts, X/Y swap, artwork aspect, logos folder, folder rotation, text scroll speed, ScreenScraper regions)"
description: How MiSTerStation re-implements the small features of the Degauss MiSTer frontend from its documented behaviour (one-second hold shortcuts on A, B, X and Y, the X/Y swap, the 4:3 and 16:9 artwork aspect correction of non-square framebuffers, the logos folder of system and category images, the per-folder screen rotation and its 15-second preview, the text scroll speed) and checks its ScreenScraper scraping without a preferred region, with the settings, the costs, the deviations and the tests.
tags: [porting, degauss, input, settings, images, themes, rotation, scrapers, mister]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-12-17T22:00:00Z }
sources:
  - { id: degauss, resource: "https://github.com/giancarloerra/Degauss/blob/v1.3.4/README.md", title: "Degauss README v1.3.4: Options (Navigation, Shortcuts, Appearance, Display), Folder Options, System and category images, Scraping with ScreenScraper (PolyForm Noncommercial: behaviour only)" }
  - { id: es-image, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/ImageComponent.cpp", title: "EmulationStation ImageComponent::resize" }
  - { id: es-textlist, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/components/TextListComponent.h", title: "EmulationStation TextListComponent::update (the marquee)" }
  - { id: es-ss, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/scrapers/ScreenScraper.cpp", title: "EmulationStation ScreenScraperRequest::processGame (region fallbacks)" }
  - { id: es-renderer, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/renderers/Renderer.cpp", title: "EmulationStation Renderer::createWindow and init (ScreenRotate)" }
  - { id: crt, resource: /porting/mister-crt.md, title: "Porting notes: MiSTer display rows and CRT output" }
---

# Scope

The owner's decision of 2026-12-15/16 ("everything Degauss has"): the
small features of Degauss[^degauss] MiSTerStation lacked, re-implemented
from its README (its code is not used), on top of the 1:1 ES core and
Batocera's features. None changes what ES or Batocera does by default:
every one is off, NONE or NORMAL until the user chooses otherwise.

| Feature | Setting (default) | Code |
|---|---|---|
| Hold shortcuts | `HoldShortcutA`, `B`, `X`, `Y` (`""`, NONE) | `src/app/views/hold_shortcuts.rs`, `view_controller.rs` |
| X/Y swap | `InvertXYButtons` (off) | `src/core/input_config.rs` (`button_x`, `button_y`, `help_icon_name`) |
| Artwork aspect | `ArtworkAspectRatio` (`""`, FRAMEBUFFER) | `src/core/components/image_component.rs` (`artwork_width_factor`) |
| Logos folder | the folder itself | `src/app/user_logos.rs` |
| Folder rotation | `<system>.folder["<path>"].uirotation` (unset, global) | see "Per-folder rotation" |
| Text scroll speed | `TextScrollSpeed` (`normal`) | `src/core/components/text_component.rs` (`marquee_speed_factor`) |
| ScreenScraper regions | (none) | `src/app/scrapers/screen_scraper_extensions.rs` |

# Hold shortcuts

Degauss's Options → Shortcuts[^degauss]: a one-second hold of A, B, X or Y
runs a command while browsing; a short press keeps the button's action;
a hold runs once and not the short action; where the command is not
available the press is immediate; the hold rows name the buttons before
the swaps. UI SETTINGS → HOLD SHORTCUTS has one list per button (HOLD A,
HOLD B, HOLD X, HOLD Y), NONE by default.

| Degauss | MiSTerStation (`value`) | Game list | System view |
|---|---|---|---|
| Cycle View | CHANGE GAMELIST VIEW STYLE (`view`) | the theme's next GAMELIST VIEW STYLE, saved, views reloaded | - |
| Random Game | RANDOM GAME (`random`) | Batocera's long Y: a random entry | X: a random system |
| Random Favourite | RANDOM FAVORITE (`randomfavorite`) | a random favorite shown in its list (the `favorites` collection's, else every game system's) | same |
| Add/Remove Favourite | ADD/REMOVE FAVORITE (`favorite`) | Batocera's long X on a game | - |
| Game Information | GAME OPTIONS (`gameoptions`) | Batocera's game menu (long A) on a game | - |
| Search This Folder | SEARCH (`search`) | Y's FILTER GAMES BY TEXT | Y's search of every game |
| Jump to Letter | NEXT LETTER (`letter`) | QUICK JUMP LETTER's R2 | - |
| Actions | OPTIONS (`options`) | SELECT's game list options (not in kid mode) | SELECT's quick access menu |
| Menu | MAIN MENU (`menu`) | START (not with DISABLE START MENU IN KID MODE) | same |
| Start Attract Mode | START SCREENSAVER (`screensaver`) | the screensaver | same |

How it works (`hold_shortcuts::step`, `advance`):

* the view controller looks at a press after its own keys (START, L3,
  R3, the right stick, the UI mode passphrase) and before the view;
* a press of a button with a shortcut available where the user is
  (`GuiComponent::hold_shortcut(value, false)`) is held back; its release
  gives the view the press then the release, so the view does what a
  plain press does (the game lists' MultiStateInput sees a short press);
  another press of the same device gives the held press first;
* the press arms the main loop's wake-up after one second
  (`power_saver::wake_in`), and the controller's update counts the frame
  times while it is held: at one second the shortcut runs once
  (`hold_shortcut(value, true)`), and the release is then nothing;
* a GUI pushed over the controller (`top_window(false)`) or the
  screensaver forgets the held press.

Deviations and choices:

* Degauss's Game Information opens a read-only page of the metadata;
  MiSTerStation has no such page, Batocera's game menu (its header and
  options) is the closest.
* Degauss's Jump to Letter is approximated by QUICK JUMP LETTER's next
  letter.
* A shortcut on A, X or Y replaces Batocera's 500 ms long press of that
  button in the game lists where it is available (the press is held
  back, so the view never sees the button held); with NONE, Batocera's
  long presses are unchanged.
* The help bar does not show the holds (Degauss shows them in its
  Shortcuts page only).

Cost: with every shortcut at NONE, a press of a face button reads four
cached settings; nothing runs while idle (no timer, no thread: the main
loop wakes once, one second after a held press).

# X/Y swap

Degauss's Options → Navigation → Swap X and Y[^degauss], next to Swap A
and B: off by default, `InvertXYButtons` next to Batocera's
`InvertButtons` (CONTROLLER SETTINGS' OTHER SETTINGS, and SYSTEM
SETTINGS on a Batocera installation: SWITCH X & Y BUTTONS IN
MISTERSTATION / EMULATIONSTATION).

* Every screen checks the X and Y actions through
  `input_config::button_x()` / `button_y()` (`"x"` / `"y"`, swapped when
  on), as Batocera's `BUTTON_OK` / `BUTTON_BACK` follow `InvertButtons`;
  `MultiStateInput` resolves `"x"` and `"y"` the same way.
* The help prompts keep naming the actions (`"x"`, `"y"`), so their
  click actions are unchanged; the help bar draws the icon of the button
  answering each (`help_icon_name`), and the swap is part of the bar's
  layout key.
* The mappings written for the cores and emulators (`es_input.cfg`,
  Main's maps, SDL mappings) read the configuration's names directly:
  launched games are unchanged, as in Degauss.
* As in Degauss (the owner's decision of 2026-12-17), the on-screen
  keyboards do not follow the swap: the text input keyboard
  (`gui_text_edit_popup_keyboard`: X accepts, Y shifts) and Batocera's
  key picker (`gui_keyboard_layout`: X adds a key to the combination, Y
  resets) read the `"x"` and `"y"` buttons themselves, and their help
  prompts show those buttons (`input_config::unswapped_prompt`, the
  inverse of `help_icon_name`). They keep following `InvertButtons` for
  A and B.

Cost: one cached settings read per X or Y check.

# Artwork aspect correction

Degauss's Appearance → Artwork Scale Factor[^degauss]: FRAMEBUFFER (the
default: square pixels), 4:3 or 16:9; game artwork is corrected for the
display's shape, logos and the screensaver are not. UI SETTINGS → ARTWORK
ASPECT RATIO (`ArtworkAspectRatio`: `""`, `4:3`, `16:9`); a change
rebuilds the views.

* `artwork_width_factor()`: for a `num:den` display and a `w`x`h`
  framebuffer, a framebuffer pixel is `(num * h) / (den * w)` wide on the
  display; artwork's width in pixels is multiplied by the inverse. A
  framebuffer of the display's shape (compared in integers: every 16:9
  HDMI mode with 16:9, 320x240 with 4:3) gets no factor, so those outputs
  stay pixel for pixel what ES draws; FRAMEBUFFER never computes one.
* `ImageComponent::resize`[^es-image] sizes an image marked as artwork
  (`set_artwork`) from its texture's size with that width; the texture is
  still rasterized at the file's shape (ES quirk kept: a raster sets the
  source size of the shared texture, which would otherwise compound).
* Artwork: the game lists' `md_image`, `md_thumbnail`, `md_marquee`
  (detailed, video, grid and Batocera's carousel views), the image grid's
  tiles, Batocera's media images (`md_fanart`, `md_boxart`...) and its
  folder previews. Not artwork: system logos, theme images and extras,
  the background, badges (`md_flag`, the toggles), the screensaver,
  videos.

Cost: none at FRAMEBUFFER (one cached settings read when an artwork image
is sized, not per frame).

# Logos folder

Degauss reads system and category images named after them from its
`logos` folder[^degauss]. MiSTerStation's `logos` folder is in the
configuration folder (`user_logos::folder()`):

| Mode | Folder |
|---|---|
| MiSTer | `/media/fat/misterstation/.emulationstation/logos` |
| ES replacement | `~/.emulationstation/logos` |
| Batocera installation | `/userdata/system/configs/emulationstation/logos` |

* `<system name>.png` (or `.jpg`, `.jpeg`; the name without case)
  replaces that system's logo in the system carousel (the theme's logo
  properties kept, or in place of the text when the theme has no logo),
  and the logo of its game lists' header when the theme shows one there.
* Groups, automatic collections (`all`, `favorites`, `recent`) and custom
  collections are carousel entries named like systems: their pictures
  are Degauss's category images.
* The folder is listed once (one `opendir`, failing at once when it is
  absent) at the first logo made, and again when the views reload (theme
  change, F5); the pictures load like the theme's logos, when shown.

Not reproduced: Degauss's Change Image (a picture of the folder chosen
from a list and copied), and its random system logo for a category
without picture.

# Per-folder rotation

Degauss's Folder Options[^degauss]: inside a game folder, a Screen
Rotation (Use Global, Off, 90° Clockwise, 90° Counterclockwise) turns the
whole interface while that folder is open; the global default is Display
→ Screen Rotation; a folder's choice is its own (no inheritance); it
applies on re-entry and after a game; it changes neither the video
timings nor the games.

* GAMELIST OPTIONS → VIEW OPTIONS → FOLDER SCREEN ROTATION, shown in the
  full UI mode when the list is inside a folder: USE GLOBAL (the default),
  OFF, 90° CLOCKWISE, 90° COUNTERCLOCKWISE; a new choice is previewed
  when the menu closes (`src/app/guis/gui_gamelist_options.rs`, below).
* Stored as Batocera stores a folder's options, in the system
  configuration (`es_settings.cfg`, `batocera.conf` on a Batocera
  installation): `<system>.folder["<folder path>"].uirotation`, ES's
  quarter turns clockwise (`0`, `1`, `3`); absent for USE GLOBAL
  (`src/app/views/folder_rotation.rs`).
* The global rotation is ES's `ScreenRotate` (`--screenrotate`); on
  MiSTer, SYSTEM SETTINGS → DISPLAY → SCREEN ROTATION sets it (AUTO by
  default: Main_MiSTer's `osd_rotate`, see the
  [display and CRT notes](mister-crt.md)[^crt]); on a Batocera
  installation `display.rotate` stays Batocera's (applied by the system
  at boot).
* Degauss's preview (`src/app/guis/gui_rotation_preview.rs`): a new
  choice is not saved when the menu closes; the folder shows it at once
  (an override in memory for that folder, `folder_rotation::preview`:
  nothing written even when another menu saves the configuration), and
  once the display is opened again turned and the views rebuilt, a
  question asks KEEP THIS SCREEN ROTATION? with a countdown from 15
  seconds. KEEP (A, focused) saves the choice; REVERT, back or the end
  of the countdown drop it and turn the screen back to the folder's
  saved choice. A choice that does not turn the screen (OFF with the
  global rotation at 0) is saved at once, without a question. The
  countdown runs on the question's frame updates, the main loop's wait
  ending at the next second (`power_saver::wake_in`): no timer and no
  thread, and nothing at all while no preview is pending (one cell read
  per main loop step). MiSTer's SCREEN ROTATION row is previewed the same
  way.
* Entering or leaving a folder (`move_to_folder`, `go_back_folder`),
  showing a list (`go_to_game_list`) or the system view
  (`go_to_system_view`) asks for the rotation the open folder wants when
  the screen is not turned so (`folder_rotation::apply_for`: one
  configuration lookup).
* The main loop takes the request between two frames (`platform_step`):
  the display is opened again turned, as when the screen is regained
  after a game (`PlatformState::set_rotation`, `recreate`), and the views
  are rebuilt for the new size (`reload_all(true)`), the folder kept open
  (opened again when the cursor was on its `..` entry). A quarter turn
  swaps the screen size of the window unless `ScreenWidth` and
  `ScreenHeight` are set; back to the configuration's own rotation its
  own sizes return (ES quirk kept for `--screenrotate`: the screen keeps
  the window's size, which the user sets with `--screensize`).
* The rotation stays through a game (the reopening after the game uses
  the turned configuration).

Not reproduced (open questions for the owner): Degauss's Folder Position
and Game Name Display per folder (Batocera's per-system SHOW FOLDERS
FIRST and SHOW FILENAMES INSTEAD exist). On MiSTer's menu core the
hardware layers are composed unturned: a turned interface is drawn by
the CPU like the official menu core's (not measured on the board).

Cost: one configuration lookup per folder change and one cell read per
frame; a turn costs what the return from a game costs (the display opened
again, the themes and views rebuilt).

# Text scroll speed

Degauss's Appearance → Text Scroll Speed[^degauss] (1 to 5, 3 keeps the
pace; vertical scrolling and list moves unchanged), as UI SETTINGS → TEXT
SCROLL SPEED: SLOW, NORMAL (the default), FAST (`TextScrollSpeed`).

* The horizontal marquees scale their speed (pixels per second) by 0.5,
  1 or 2 (`marquee_speed_factor`): the text list's selected row[^es-textlist],
  Batocera's `autoScroll` texts and the menus' scrolling descriptions
  (`MultiLineMenuEntry`). The wait before scrolling and the gap between
  the copies stay; NORMAL multiplies by exactly 1, so the marquees compute
  ES's values bit for bit.
* Vertical scrolls (descriptions, Batocera's vertical marquee) keep their
  pace, as in Degauss.

Cost: one cached settings read per marquee update, only while a text
overflows.

# ScreenScraper without a preferred region

Degauss: "if no region is selected, scraping uses the normal order of
available regional titles and artwork"[^degauss]. MiSTerStation never
reads the account's region (`ssuserInfos.php`'s `<favregion>`): its
regions are the ROM's tags, the UI language's and PREFERRED REGION
(`ScraperRegion`, media only). An account without a preferred region
therefore changes nothing, which a unit test with recorded answers checks
(an `ssuser` with an empty `favregion`, `ScraperRegion` empty).

ES bug fixed[^es-ss]: a game ScreenScraper names, dates or illustrates only
in regions outside the fallback lists (`br`, `kr`, `asi`, `au`...) got an
empty name, which replaced its name in the gamelist, and no date or media.
The first name, date and media of each type given are now taken after the
lists (`find_child_by_attribute_list_or_first`, `find_media`). No
differential test covers ScreenScraper's answers (the reference build is
never connected to it), so no reference classification was needed.

# Costs

| Feature | Unused | Used |
|---|---|---|
| Hold shortcuts | 4 cached settings reads per face button press | one main loop wake-up per held press |
| X/Y swap | 1 cached settings read per X/Y check | same |
| Artwork aspect | none (FRAMEBUFFER) | a multiplication per artwork resize |
| Logos folder | one failed `opendir` per view reload | one listing per view reload, pictures loaded as logos |
| Text scroll speed | 1 cached read per overflowing marquee update | same |
| Folder rotation | 1 configuration lookup per folder change, 2 cell reads per frame | a reopening of the display and a views rebuild per turn; the preview's question updated once a second for 15 seconds |

All estimated from the code (no board measurement): none adds a thread,
a timer, a poll, a per-frame allocation or a file read while idle.

# Tests

* `hold_shortcuts::tests`: values, NONE, short press, hold, unavailable
  shortcut, flush by another press, buttons named before the swaps;
  `view_controller::tests::a_held_face_button_runs_its_shortcut`.
* `input_config::tests::x_and_y_follow_invert_xy_buttons`,
  `input_config::tests::unswapped_prompts_show_the_button_itself`,
  `gui_controllers_settings::tests::the_x_y_swap_row_follows_the_confirm_swap`,
  `gui_text_edit_popup_keyboard::tests::x_and_y_ignore_the_x_y_swap`,
  `gui_keyboard_layout::tests::x_and_y_ignore_the_x_y_swap`.
* `image_component::tests::artwork_keeps_its_shape_on_the_display`.
* `user_logos::tests`, `system_view::tests::a_user_logo_replaces_the_system_logo`.
* `text_component::tests::horizontal_marquee_follows_the_text_scroll_speed`.
* `folder_rotation::tests` (the preview kept, reverted, saved at once),
  `gui_gamelist_options::tests::folder_screen_rotation_row` and
  `a_folder_rotation_that_does_not_turn_is_saved_at_once`,
  `gui_rotation_preview::tests` (A, B, REVERT, the countdown and its
  time out, a screen that did not turn),
  `es_main::tests::folder_rotation_turns_the_configuration`.
* `screen_scraper_extensions::tests::no_preferred_region_takes_the_regions_given`.

[^degauss]: Degauss README v1.3.4
[^es-image]: EmulationStation ImageComponent::resize
[^es-textlist]: EmulationStation TextListComponent::update
[^es-ss]: EmulationStation ScreenScraperRequest::processGame
[^es-renderer]: EmulationStation Renderer::createWindow and init
[^crt]: Porting notes: MiSTer display rows and CRT output
