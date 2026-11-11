---
type: Porting Notes
title: Settings-menu framework and file browser (Batocera features A4, A9, P9, P10)
description: How Batocera's settings-menu framework (group headers, description rows, submenu and text rows, setting-bound helpers, tabs, scrollbar, multi-line entries) and its gamepad file browser are re-implemented on top of ES's menus, what each costs on the DE10-Nano and how ES's menus keep their look.
tags: [batocera, porting, menus, components, guis, file-browser]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-11T23:30:00Z }
sources:
  - { id: features, resource: /research/batocera/features.md, title: "Inventory of Batocera EmulationStation features" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: theme-format, resource: /research/batocera/theme-format.md, title: "Batocera theme format specification" }
  - { id: b-settings, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiSettings.cpp, title: "Batocera GuiSettings.cpp" }
  - { id: b-browser, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiFileBrowser.cpp, title: "Batocera GuiFileBrowser.cpp" }
  - { id: b-menu, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/MenuComponent.cpp, title: "Batocera MenuComponent.cpp" }
  - { id: b-list, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/ComponentList.cpp, title: "Batocera ComponentList.cpp" }
  - { id: b-tab, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/ComponentTab.cpp, title: "Batocera ComponentTab.cpp" }
  - { id: b-scrollbar, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/ScrollbarComponent.cpp, title: "Batocera ScrollbarComponent.cpp" }
  - { id: b-multiline, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/MultiLineMenuEntry.cpp, title: "Batocera MultiLineMenuEntry.cpp" }
  - { id: b-theme, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/ThemeData.cpp, title: "Batocera ThemeData.cpp (ThemeMenu)" }
  - { id: es-settings, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/guis/GuiSettings.cpp, title: "RetroPie ES GuiSettings.cpp" }
  - { id: b43-optionlist, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/components/OptionListComponent.h, title: "Batocera 43.1 OptionListComponent.h (addGroup)" }
  - { id: b43-gameoptions, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiGameOptions.cpp, title: "Batocera 43.1 GuiGameOptions.cpp" }
---

# Settings-menu framework and file browser: porting notes

Wave 0 infrastructure from the Batocera inventory[^features]: the
framework every new menu is built with (A4), its multi-line entries (P9),
tabs and scrollbar (P10), and the gamepad file and folder picker (A9).
Re-implemented from Batocera's behavior[^b-settings], with Batocera's
behavior by default[^decisions]. ES's menus use none of it and keep their
exact grid, sizes, colors, input and rendering; the main menu screen
comparison stays at its recorded baseline.

## Module mapping

| Batocera | Rust |
|---|---|
| `ThemeData::ThemeMenu`, `getMenuTheme` (the values the framework reads) | `core::components::menu_theme` (`MenuTheme`, `MenuGroup`, `MenuScrollbar`, `menu_theme`, `set_menu_theme`, `apply_color_opacity`) |
| `components/ScrollbarComponent` | `core::components::scrollbar_component::ScrollbarComponent` |
| `components/ComponentTab` | `core::components::component_tab` (`ComponentTab`, `ComponentTabItem`, `TabLabel`) |
| `components/MultiLineMenuEntry` | `core::components::multi_line_menu_entry::MultiLineMenuEntry` |
| `ComponentList` additions | `core::components::component_list` (`UpdateType`, `GroupHeaderComponent`, row fields `selectable`, `group`, `focus_all_elements`) |
| `MenuComponent` additions | `core::components::menu_component` (`new_tabbed`, `add_with_description`, `add_entry`, `add_group`, `set_subtitle`, ...) |
| `GuiSettings` additions | `app::guis::gui_settings` (`add_switch`, `add_option_list`, `add_slider`, `add_input_text_row`, `add_input_text_config_row`, `add_file_browser`, `add_sub_menu`, ...) |
| `guis/GuiFileBrowser` | `app::guis::gui_file_browser` (`GuiFileBrowser`, `FileTypes`, `get_directory_files`) |

## Menu theme defaults

Batocera reads the menu look from the theme's `menu` view, with defaults
equal to RetroPie's hard-coded constants[^b-theme][^theme-format].
`menu_theme()` returns those defaults with a RetroPie theme, and the
values of a `batocera` theme's `menu` view otherwise (bridged from
`theme_data::menu`, rebuilt on theme changes; `set_menu_theme` forces a
look, e.g. in tests): see "Menu theming" in the [rendering
notes](batocera-theme-rendering.md). Fonts the theme does not
set are `None` until asked for (ES's default font at Batocera's sizes),
so ES's menus pay nothing. The texts of ES's menus come from
`menu_theme::{menu_text, menu_small_text, font_medium}` (ES's
`TextComponent(text, Font::get(FONT_SIZE_MEDIUM or SMALL), 0x777777FF)`,
the menu theme's `Text` or `TextSmall` font and color). Two Batocera
defaults decide what shows by default:

* group headers are hidden unless the theme styles them (`menugroup` or
  `menutextsmall`), or `add_group(label, force_visible = true)`;
* the scrollbar is off unless the theme gives `scrollbarColor` (1 = auto,
  the text color at alpha `0x50`).

So with RetroPie themes (carbon included) neither appears, as in
Batocera running a RetroPie theme.

## ComponentList

* Rows: `selectable` (default true) and `group`. The cursor skips
  unselectable rows in the direction of the move (Batocera's
  `onBeforeScroll`, here an override of `IListComponent::scroll`; a list of
  selectable rows scrolls exactly as ES's); a list starting with a header
  puts the cursor on the first selectable row. Unselectable rows are laid
  out without the 10 px side padding.
* `add_group(label, force_visible)`: a `GroupHeaderComponent`, the label in
  the group font (small) and color, line spacing 2, inset 10 px, over the
  group background (`0x00000010`). Below a header, the separator uses the
  group separator color 2 px higher when it differs from the text one
  (default: ES's line).
* `add_row_ex(row, set_cursor_here, update_size, user_data)`,
  `get_selected_user_data`, `remove_row(user_data)`,
  `remove_last_row_if_group`, `clear_rows`, `set_cursor_to_row(index,
  force)`, `set_update_type(Always | WhenSelected | Never)` (default:
  ES's selected row), `set_read_only`.
* `make_accept_input_handler_ex(func, on_button_release)`.
* `focus_all_elements` rows tell every element when they are selected or
  not (Batocera); ES's rows only tell the rightmost one.
* The scrollbar is built only when the menu theme has one.

## Option list groups

`OptionListComponent::add_group(name)` (Batocera's `addGroup`[^b43-optionlist]):
the next entry added is preceded in the popup by a group header, shown
like every group header only when the menu theme styles groups. The
groups are not entries (`get_selected_objects`, the count of a
multi-select list). Used by Batocera 43.1's collection settings; ES's
lists have none. Cost: an empty string per entry (no allocation).

## Game menu titles and messages

Batocera's game menu (all platforms, a Batocera feature)[^b43-gameoptions]:

* The title, the NETPLAY and FIND SIMILAR GAMES... subtitles and the
  similar games search use the game's name (`game->getName()`): a
  collection's entry is named as its game, without the system name the
  collection's list shows ("1942", not "1942 [NES]").
* ADD TO / REMOVE FROM: Batocera's `_("ADD TO %s")` and
  `_("REMOVE FROM %s")` are the msgids `ADD TO {}` and `REMOVE FROM {}`
  (the catalogs' placeholder form), each in its own `tr` so that the
  catalog generator extracts them; the argument is the translated
  FAVORITES, or a custom collection's name in upper case.
* The built-in view styles of GAMELIST VIEW STYLE are shown through
  Batocera's msgids (`automatic`, `basic`, `detailed`, `video`, `grid`,
  `gamecarousel`); a theme's own view keeps its display name. Batocera
  bug fixed: its game list options leave `video` and `gamecarousel`
  untranslated, its main menu translates them.
* The sorts of SORT GAMES BY are extracted (ES's English, mapped to
  Batocera's `FILENAME, ...` messages by `scripts/locale-map.tsv` for the
  name sorts).

## MultiLineMenuEntry

The uppercase label on one line (cut with "..."), the description under
it in the small font at 75 % of the text color[^b-multiline]. The label's
cell is 90 % of a label line high, the description's 110 % of its height,
and the entry is a label line plus the description high. A single-line
description shows its first line, cut with "..."; while its row is
selected and it is wider than the row, it scrolls like Batocera's
`TextComponent` marquee (1 s wait, 0.247 x the width of the alphabet per
second, then wraps around with a gap of 1.5 s of scrolling). A multi-line
description wraps to the row width and the row grows; it wraps at that
width in whole pixels, as Batocera's `TextComponent::buildTextCache`
(`int sx`): a word ending in the last fraction of a pixel goes to the next
line (the KEYBOARD VARIANT description next to "‹ AUCUN ›" ran into the
value on the owner's cabinet). The row's height is still computed with
the fractional width, as Batocera's `onTextChanged`. The width is the
row's (less 20 px of padding) less the option list's: the value's text,
24 px and its two arrows, each resized to the font's letter height from
the arrow SVG's own aspect ratio (Batocera's `getPhysicalSize`, see the
[theme rendering notes](batocera-theme-rendering.md)); with ES's
whole-pixel SVG size the arrows were a third of a pixel narrower each, and
with the NeoGeo theme's menu font the description still kept "pour" on
its first line (third cabinet test).

## Tabs and the scrollbar

* `MenuComponent::new_tabbed` builds a 1x4 grid (title, tabs, list,
  buttons); the tab row is a hairline until the first `add_tab`, then two
  title letters high, with a separator under it[^b-menu]. LEFT/RIGHT
  switch tabs unless the buttons have the focus; a released hat goes on to
  the list. `set_on_tab_index_changed` runs its callback right after the
  event (`window::defer`): it typically rebuilds the menu, which is
  borrowed while the tabs handle the input.
* Tabs are labels with `0.015 x screen width` padding on each side,
  separated by vertical lines; the selected one is in the title color with
  a `0.0025 x screen width` bar under it (cleared, then added, as
  Batocera's two blended rectangles)[^b-tab]. The row scrolls to keep the
  selected tab visible.
* Scrollbar: `0.0025 x screen width` wide inside the right edge (or
  `left`, `outer`), thumb `page x height / (content + 1)`, at least
  `1 %` of the screen width; shown when the list scrolls or its cursor
  moves, for 1.5 s, then faded out in 0.35 s[^b-scrollbar].

## GuiSettings helpers

| Batocera | Rust | Notes |
|---|---|---|
| `GuiSettings(title, tabbedUI)` | `new_tabbed(title)` | |
| `GuiSettings(title, customButton, func)` | `new_with_button(title, button, func)` | `"-----"`: no buttons |
| `addSwitch(title, description, id, storeInSettings, onChanged)` | `add_switch(title, description, id, store_in_settings, on_changed)` | saved on close; `on_changed` if the value changed |
| `addOptionList(title, description, values, id, storeInSettings, onChanged)` | `add_option_list(title, description, &[(name, value)], id, store_in_settings, on_changed)` | first entry when the value matches none |
| (written by hand in each Batocera menu) | `add_slider(title, description, id, Int / Float, min, max, step, suffix, on_changed)` | |
| `addInputTextRow`, `addInputTextConfigRow` | `add_input_text_row(title, value, password, editor, on_save)`, `add_input_text_config_row(title, id, password, store_in_settings, editor)` | password shown as `*********`; the popup (or a custom editor) starts from the stored value |
| `addFileBrowser(title, id, type, storeInSettings)` | `add_file_browser(title, id, FileTypes, store_in_settings)` | opens `GuiFileBrowser` in the value's folder |
| `addSubMenu`, `addEntry`, `addGroup`, `removeLastRowIfGroup`, `addWithDescription`, `addWithLabel(…, func)` | same names | |
| `close`, `onFinalize`, `setSave`, `setCloseButton`, `get/setVariable`, `setTitle`, `setSubTitle`, `clear`, `clearSaveFuncs`, `updateSize`, `addTab`, `setOnTabIndexChanged`, `getTabIndex` | same names | |

With `store_in_settings = false` the value is a system-level key
(`system_conf`, feature A1: `"1"` / `"0"` for switches, `""` and `auto`
not stored), which Batocera keeps in `batocera.conf` and MiSTerStation in
`es_settings.cfg`. The slider (not a Batocera helper) stores a setting.
Batocera's `checkNetwork` (system integration) and mouse handling are not
ported.

## GuiFileBrowser

Lists one folder: `..`, the subfolders, then the files of the requested
kinds, each group sorted ignoring case, hidden entries left out; the
subtitle shows the folder[^b-browser]. A opens a folder or picks a file;
START picks the selection (or, picking a folder, the folder shown on
`..`); Y parent folder; X and RESET pick an empty path; SELECT the
screenshots folder; LEFT/RIGHT the buttons; B closes. Picking stores the
folder in `LastFileBrowserFolder` and writes the settings; a browser
without a valid start folder opens there, else in the screenshots folder.
The menu is 87.5 % of the screen high, centered. `LastFileBrowserFolder`
is read without being added to the settings and is not saved while
empty, so `es_settings.cfg` stays ES's until a file is picked.

## Cost on the DE10-Nano (estimates)

| Item | When used | When unused |
|---|---|---|
| Menu theme | one small struct per process, built on the first menu | nothing loaded (no font, no file) |
| Group header, description row, tab | one or two text caches each, built when the menu opens | not built |
| Description marquee | one extra text cache while a too-wide description is selected; a row-sized redraw per frame while it scrolls (a few thousand pixels, well under 1 ms) | no cache, no update work |
| Scrollbar | one rectangle per frame while shown; 1.85 s of fading per move | not allocated (no theme color) |
| Tabs callback | one deferred closure per tab change | none |
| File browser | one `readdir` per folder shown, one `stat` per symbolic link, one row per entry laid out once; only the visible rows are drawn | nothing until opened |
| ComponentList culling (all lists) | rows and separators entirely outside the visible area are skipped | ES's lists draw identical pixels with fewer commands |

## Deliberate differences

| Item | Batocera | Rust | Why |
|---|---|---|---|
| ES's menus | Batocera restyles every menu (selector color, borders, wrap-around between the list and the buttons, `pageup`/`pagedown`) | unchanged ES look and input | ES's menus keep their look |
| Selected row | recolored text on a flat selector bar | ES's inverted selector bar | same look as ES's menus |
| `UPDATE_ALWAYS` set by single-line description rows | every row updated each frame | only the selected row (the only one that scrolls) | lean, same output |
| `addEntry(..., doUpdateSize = false)` | each row still laid out (quadratic) | laid out once by the next size | lean, same output |
| Subtitle | measured at 88 % of the screen width, cut in a cell sized for that | laid out at the menu width | the whole path stays readable |
| Tab label of the selected tab | drawn twice (text color, then title color) | drawn once in the title color | no overdraw |
| Scrollbar corners | rounded (radius `corner x thickness`, a fraction of a pixel by default) | square | no rounded-rectangle primitive; invisible at the defaults |
| File browser icons | FontAwesome glyphs before each name | folders end with `/`, files have no prefix | the icon font comes with feature A5 |
| Screenshots folder | `Paths::getScreenShotPath()` (empty off Batocera: an empty browser) | `screenshots` of the directory layout (A3), else the home folder | no dead end |
| Folder of the root (`/media`) | `getParent` gives `""`, an empty listing | `/` | no dead end |
| Text editors | `UseOSK` picks the on-screen keyboard | the text popup; the keyboard factory (P6) plugs in there | wave 0d |
| Menu icons (`iconName`), mouse, TTS | | not ported here | theme wave (M1), later waves |
| Opening animations (`animateTo`) | with every theme | ES's menus (main menu, game list and game options, quick access) with a `batocera` theme; Batocera's own screens (navigation bar, keyboard, save-state picker, image viewer) with every theme | see "Menu behaviors" in the [rendering notes](batocera-theme-rendering.md) |
| Layout with a `batocera` theme | screen-relative paddings, grid lines, full-screen menus, title image | the same (`MenuComponent::set_title_image`, `menu_position`); RetroPie themes keep ES's | see "Menu theming" in the [rendering notes](batocera-theme-rendering.md) |

## Batocera bugs fixed

| Batocera | Symptom | Fix |
|---|---|---|
| `ComponentList::clear`, `removeLastRowIfGroup`, `remove` | the row components stay children of the list (a file browser keeps every folder it showed) | released with their rows |
| `addInputTextConfigRow`, `addFileBrowser` | the new value is set but written to `es_settings.cfg` only if another row has a save function | the row has one |
| `GuiFileBrowser` extensions | compared with their case: `IMAGE.JPG` is not listed | compared ignoring case |
| `GuiFileBrowser` SELECT | reloads the folder on press and on release | on press only |
| `GuiFileBrowser` RESET button | help text "back" | "reset" |
| `ComponentTab::getHelpPrompts` | "up/down" for tabs moved with left/right | "left/right" |
| `ComponentList` constructor | `mUpdateType` uninitialized | ES's selected row |
| `GuiSettings` close-everything button | Batocera's destructor does not save: changes are lost | ES's destructor saves (kept) |

## Verification

Unit tests cover: the menu theme defaults and replacement; the scrollbar
(built only with a color, alignments, show and fade timing, thumb size and
position); group headers (hidden by default, forced, unpadded), cursor
skipping, initial cursor, user data, row removal and clearing (children
released), deferred layout, culling, `focus_all_elements`, update types,
read-only mode and the themed scrollbar of `ComponentList`; multi-line
entries (heights, cells, first line, wrapping, marquee timing and
clipping); tabs (layout, input, values, camera, draw commands); the
menu's description rows, entries, user data, max height, subtitle on and
off, tabbed grid, deferred tab callback, buttons taking LEFT/RIGHT, ES
menus without tabs; the settings helpers (switch, option list with
fallback, int slider, text rows with masking, custom editor and popup,
submenus, entries, hidden groups, file rows, close button, finalize
order, `setSave(false)`, custom and no buttons, tabs); the file browser
(listing per type, sort, hidden entries, symbolic links, navigation, Y,
A, X, B, START for files and folders, last folder, SELECT, buttons,
help prompts).

[^features]: Inventory of Batocera EmulationStation features
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^theme-format]: Batocera theme format specification
[^b-settings]: Batocera GuiSettings.cpp
[^b-browser]: Batocera GuiFileBrowser.cpp
[^b-menu]: Batocera MenuComponent.cpp
[^b-tab]: Batocera ComponentTab.cpp
[^b-scrollbar]: Batocera ScrollbarComponent.cpp
[^b-multiline]: Batocera MultiLineMenuEntry.cpp
[^b-theme]: Batocera ThemeData.cpp (ThemeMenu)
[^b43-optionlist]: Batocera 43.1 OptionListComponent.h (addGroup)
[^b43-gameoptions]: Batocera 43.1 GuiGameOptions.cpp
