---
type: Porting Notes
title: Lists, grids, menus and editors
description: How ES's IList, ComponentList, ComponentGrid, MenuComponent, ScrollableContainer, OptionListComponent, TextEditComponent, DateTimeComponent and DateTimeEditComponent map to MiSTerStation's Rust modules, with the API, the quirks kept and the deviations.
tags: [porting, es-core, components, lists, menus]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-12-10T22:00:00Z }
sources:
  - { id: es-ilist, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/IList.h, title: IList.h }
  - { id: es-list, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/ComponentList.cpp, title: ComponentList.cpp }
  - { id: es-grid, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/ComponentGrid.cpp, title: ComponentGrid.cpp }
  - { id: es-menu, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/MenuComponent.cpp, title: MenuComponent.cpp }
  - { id: es-scroll, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/ScrollableContainer.cpp, title: ScrollableContainer.cpp }
  - { id: es-option, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/OptionListComponent.h, title: OptionListComponent.h }
  - { id: es-textedit, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/TextEditComponent.cpp, title: TextEditComponent.cpp }
  - { id: es-datetime, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/DateTimeComponent.cpp, title: DateTimeComponent.cpp }
  - { id: es-datetime-edit, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/DateTimeEditComponent.cpp, title: DateTimeEditComponent.cpp }
  - { id: batocera-menus, resource: /porting/batocera-menus.md, title: Settings-menu framework and file browser porting notes }
---

# Lists, grids, menus and editors: porting notes

Part of the line-by-line port described in [the architecture](../ARCHITECTURE.md),
building on [the base components](core-components-base.md). Every
function of each ES file is ported in ES's order with ES's comments; quirks
are kept and marked `// ES quirk:` in the code.

## Module mapping

| ES | Rust |
|---|---|
| `components/IList.h` | `core::components::i_list` (`IList<E, U>`, trait `IListComponent`, `Entry`, `CursorState`, `ListLoopType`, `ScrollTier`, `ScrollTierList`, `LIST_SCROLL_STYLE_QUICK`, `LIST_SCROLL_STYLE_SLOW`) |
| `components/ComponentList` | `core::components::component_list` (`ComponentList`, `ComponentListRow`, `ComponentListElement`, `InputHandler`, `CursorChangedCallback`, `notify_parent_size_changed`) |
| `components/ComponentGrid` | `core::components::component_grid` (`ComponentGrid`, `grid_flags`) |
| `components/MenuComponent` | `core::components::menu_component` (`MenuComponent`, `make_button_grid`, `make_arrow`, `title_vert_padding`) |
| `components/ScrollableContainer` | `core::components::scrollable_container::ScrollableContainer` |
| `components/OptionListComponent.h` | `core::components::option_list_component` (`OptionListComponent<T>`, private `OptionListPopup`) |
| `components/TextEditComponent` | `core::components::text_edit_component::TextEditComponent` |
| `components/DateTimeComponent` | `core::components::date_time_component::DateTimeComponent` |
| `components/DateTimeEditComponent` | `core::components::date_time_edit_component` (`DateTimeEditComponent`, `DisplayMode`) |

`HelpComponent` and `BusyComponent` now lay out with `ComponentGrid`; the
temporary `CellGrid` is gone.

Batocera's settings-menu framework (group headers, unselectable rows, row
user data, description rows, tabs, scrollbar, subtitle) extends
`ComponentList` and `MenuComponent` and adds `menu_theme`,
`scrollbar_component`, `component_tab` and `multi_line_menu_entry`: see
[its notes](batocera-menus.md)[^batocera-menus]. A list or menu
built the ES way is unchanged by it.

## IList: the generic list

ES's class template `IList<EntryData, UserData> : GuiComponent` with the
virtual hooks `onCursorChanged` / `onScroll` is split in two[^es-ilist]:

* `IList<E, U>`: the data members. Fields ES declares `protected` are
  `pub` (`entries`, `cursor`, `viewport_top`, `scroll_tier`,
  `scroll_velocity`, the two accumulators, `title_overlay_opacity`,
  `gradient`, `title_overlay_font`, `tier_list`, `loop_type`; ES's
  `mTitleOverlayColor` is set but never read, and is left out). `IList::new(&LIST_SCROLL_STYLE_SLOW,
  ListLoopType::NeverLoop)`; `IList::default()` is ES's default
  (quick tiers, pause at end). ES's unused `mEntry` member is dropped.
* trait `IListComponent` (associated types `EntryData`, `UserData`): the
  concrete list implements `ilist()` / `ilist_mut()` and overrides
  `on_cursor_changed(CursorState)` / `on_scroll(i32)`; everything else is
  provided: `is_scrolling`, `get_scrolling_velocity`,
  `stop_scrolling(focus_lost)`, `clear`, `get_selected_name`,
  `get_selected`, `set_cursor_index` (the iterator overload),
  `set_cursor(&U)` / `remove(&U)` (need `U: PartialEq`),
  `set_viewport_top`, `get_viewport_top`, `add`, `size`, and the
  protected `remove_at`, `list_input`, `list_update`,
  `list_render_title_overlay`, `scroll`. Calling them on the concrete
  type dispatches the hooks back to it, like ES's virtual calls.

How `TextListComponent<T>` and `ImageGridComponent<T>` plug in: a struct
with its own `GuiComponentBase` and an `IList<TextListData, T>` (or
`IList<ImageGridData, T>`) field, `impl IListComponent` (with `UserData =
T`, e.g. a `FileDataRef` newtype whose `PartialEq` is pointer identity,
which is what ES's `FileData*` comparison is), and `impl GuiComponent`
calling `self.list_update(dt)` from `update`, `self.list_input(v)` from
`input`, `self.list_render_title_overlay(&trans)` from `render`. The scroll
sound is their `on_scroll`. `CursorChangedCallback` (`Rc<dyn
Fn(CursorState)>`) is the shared callback type.

Per frame `list_update` is O(1) in the number of entries. The title
overlay keeps its text cache until the two letters change and recolors it
when the opacity changes (ES rebuilds it every frame).

## ComponentList

* `ComponentList::new()` returns `Rc<RefCell<ComponentList>>` (ES only
  ever `make_shared`s it): the list keeps a weak reference to itself to
  stand for its row elements' `mParent` (see below)[^es-list].
* `ComponentListRow` is `Clone` (ES copies rows in `addRow` and GUIs reuse
  one row object); `input_handler: Option<InputHandler>` with `InputHandler
  = Rc<dyn Fn(&InputConfig, Input) -> bool>`;
  `make_accept_input_handler(impl Fn())`; `add_element(cmp, resize_width,
  invert_when_selected)`.
* `add_row(&row, set_cursor_here)`, `move_cursor`, `get_cursor_id`,
  `get_total_row_height`, `get_row_height(i)`,
  `set_cursor_changed_callback(Option<CursorChangedCallback>)`,
  `get_cursor_changed_callback`.
* Rendering keeps ES's draw order: rows (cursor-row elements without
  `invert_when_selected` skipped), the inverted selector bar
  (`ONE_MINUS_DST_COLOR, ZERO` white, then `ONE, ONE` `0x777777`), the two
  2px `0x878787` side bars, the skipped elements, the separators. ES's
  `drawAfterCursor` vector is replaced by a second pass over the cursor
  row (no per-frame allocation, same order).

### `mParent->onSizeChanged()`

`OptionListComponent::onSelectedChanged` and
`DateTimeEditComponent::updateTextCache` call their parent's
`onSizeChanged` ("no on child size changed callback" hack). Components
have no parent pointer here, so `ComponentList::add_row` records each
element's list in a thread-local map, and
`component_list::notify_parent_size_changed(id)` queues the list's
`on_size_changed` with `window::defer`: the caller is always mid-method
(borrowed) and the relayout reads its size, so it can't run inline. It
runs right after the current event, before the next frame, so nothing
visible changes. Only `ComponentList` parents are tracked: ES never puts
these two components anywhere else.

## ComponentGrid

`set_entry(comp, pos, can_focus, resize)` with ES's defaults and
`set_entry_ex(..., size, border, update_type)`; `remove_entry`,
`reset_cursor`, `cursor_valid`, `get_col_width`, `get_row_height`,
`set_col_width_perc` / `set_row_height_perc(i, perc, update)`,
`move_cursor`, `set_cursor_to`, `get_selected_component`, plus read
accessors `grid_size`, `cursor`, `lines`[^es-grid]. Shared-pointer
comparisons use the allocation address so they work on borrowed cells.

## MenuComponent, OptionListComponent, editors

* `MenuComponent::new(title)` / `new_ex(title, font)`; `add_row`,
  `add_with_label(label, comp, set_cursor_here, invert_when_selected)`,
  `add_button(name, help, impl Fn())`, `set_title`, `set_cursor_to_list`,
  `set_cursor_to_buttons`, accessors (`list`, `get_button_grid`,
  `buttons`, `title`, `grid`, `background`)[^es-menu].
* `OptionListComponent::<T>::new(name, multi_select)` returns the shared
  handle (the popup keeps a weak reference to it; ES passes `this`);
  `add`, `get_selected`, `get_selected_objects`, `select_all`,
  `select_none`. The popup's row handlers capture the entry index (ES
  captures a reference to the entry) and close with
  `window::remove_gui(popup_id)` (`delete this`)[^es-option].
* `TextEditComponent::new()`, `set_cursor(pos)` (`NPOS` = end),
  `is_editing`, `get_font`; text input on/off goes through
  `input_manager::start_text_input` / `stop_text_input`[^es-textedit].
* `DateTimeComponent` wraps a `TextComponent` (`Deref`/`DerefMut`, like
  the inherited members), installs its display string with
  `TextComponent::set_text_provider` and forwards `TextComponent`'s
  `GuiComponent` overrides; `new`, `new_ex`, `with_text`, `set_format`,
  `set_display_relative`, `get_dateformat`, `get_dateformat_tip`[^es-datetime].
* `DateTimeEditComponent::new(DisplayMode)`, `set_display_mode`,
  `set_color`, `set_font`, `set_uppercase`[^es-datetime-edit].

## Deliberate differences

| Item | ES | Rust | Why |
|---|---|---|---|
| Title overlay text | rebuilt every frame | cached until the letters change | no per-frame allocation |
| `IList::listUpdate` while a direction is held | steps the cursor on its own | the same, and an update without a step says so to the renderer (`renderer::hold_motion`, 2026-12-10) | MiSTer's menu core: a full-screen motion's half-size frames go on through the pause between two steps instead of ending there (the 1080p repaint and the next step's 1080p first frame were the costliest frames of a hold, see the [backend notes](backend-native.md), "Half-size motion frames"); nothing else changes, nothing is drawn differently at rest |
| `mParent->onSizeChanged()` | immediate, any parent | deferred to after the event, `ComponentList` parents only | no parent pointer; caller is borrowed |
| `TextEditComponent` cursor position | measured every frame while editing | cached until text/cursor/size change | no per-frame wrap allocation |
| `DateTimeEditComponent::render` | recolors the cache every frame | only when the color changed | same output |
| `ComponentGrid::setCursorTo` unknown component | `assert(false)` | `debug_assert!` | same as ES release builds |
| `ComponentList::render` | draws every row and separator, clipped | skips those entirely outside the visible area (1 px margin past the clip) | same pixels; long lists (file browser) stay cheap |
| `ComponentList::onSizeChanged` | sums the rows above each row (quadratic) | running offset | same layout, linear |
| `ComponentList::render` row walks | three passes over every row per frame (rows, separators, `getTotalRowHeight` for the scrollbar) | one: the render pass also records the first and last row whose separator is drawn (with the first one's top) and the total height; the separator pass walks only those rows, the scrollbar takes the total | same additions in the same order, so the same positions (a test compares the commands with ES's pass at every camera position); a third of the per-row work in long lists: estimated 30,000 instructions (50 µs on the DE10-Nano) per frame for a 1,000-row file browser; the menus of the profiling scenarios are short, where it does not show (about 2,900 instructions of the list's own per frame, before and after) |

## ES bugs fixed

| ES | Symptom | Fix |
|---|---|---|
| `IList::listRenderTitleOverlay` (`IList.h`) | `substr(0, 2)` cuts bytes: a name starting with a 3- or 4-byte UTF-8 character (CJK, symbols), or an ASCII letter followed by one, shows the garbage decoded from a cut character[^es-ilist] | the cut is moved to the end of the cut character; ASCII and 2-byte starts show the same two bytes as ES |
| `ComponentList` rows without elements | `elements.back()` on an empty vector (undefined behavior) | skipped |
| `OptionListComponent` left/right with no entries | `std::out_of_range` (crash) | input ignored |
| `OptionListComponent::getSelected` with no entry selected (e.g. a setting whose value is not one of the options) | assertion, then `std::out_of_range` (crash) | the first entry is returned and shown, as `getSelectedId` already defaults to it (Batocera selects it); left / right then move from it as in ES |
| `DateTimeEditComponent::getDisplayString`, `DISP_DATE` | an unset date (`not-a-date-time`, time 0) shows time 0's local date (01/01/1970) | shown empty, the component keeps the size of that date (layout unchanged); a date read back as time 0 also shows empty, which includes 1970-01-01 in time zones east of UTC (negative times are clamped to 0) |
| `TextEditComponent::setCursor` past the end / inside a character | stored as is: a later insert throws (crash) or breaks UTF-8 | clamped to the end / the character start |
| `ScrollableContainer::mAtEnd`, `TextEditComponent::mCursorRepeatTimer` | uninitialized (undefined behavior) | `false` / `0` |
| `ImageGridComponent::calcGridDimension` | a gridtile size of 0 gives infinite columns (`(int)INFINITY` is undefined, the extra tiles then overflow); a tiny size or a huge `autoLayout` gives millions of tiles, each themed: the frontend hangs, then runs out of memory | each dimension is clamped to `MAX_GRID_DIMENSION` (64, tiles of 30 pixels on a 1920 pixel screen) before the extra tiles, with an error logged |

## ES quirks kept

* `IList::remove(it)` calls `onCursorChanged` before erasing the entry.
* `IList::listUpdate`'s scroll cursor accumulator carries over between
  tiers; the title overlay only fades in at the last tier.
* `ComponentGrid::setEntry` adds the cell before `cursorValid()`, so a
  focusable cell placed where the cursor already is gets no
  `onFocusGained`.
* `ComponentGrid::moveCursor` spreads along the perpendicular axis (+ then
  -) before stepping further in the direction.
* `ComponentList::render` ignores `isVisible()`; `ComponentList::onCursorChanged`
  unfocuses every row's last element.
* `MenuComponent::updateSize` adds rows while `height + rowHeight <
  maxHeight` (strict) and drops the `+ 2` once capped.
* `ScrollableContainer`: content narrower than the box gives a negative x
  scroll and sets `mAtEnd`; `widthMod` is computed and unused (not
  kept)[^es-scroll].
* `TextEditComponent::render` uses `getTransform() * parentTrans`;
  `textInput` rebuilds the text and cursor even when not editing.
* `DateTimeEditComponent`: `render` ignores visibility and children;
  only the date fields can be edited.
* `DateTimeComponent::setText` is overwritten by the date string on the
  next text change.

## Follow-ups

None open: the `CellGrid` and `DateTimeComponent` rows are gone from the
[follow-ups](follow-ups.md).

## Verification

Characterization tests cover: IList tier timing (quick and slow tables),
frame-time capping, pause-at-end vs never/always loop, cursor change
states, title overlay fade timing and rendering, remove/set cursor;
ComponentList element sizing, cursor/selector/camera math, input routing
(handler, rightmost element, up/down/shoulders), selector draw commands
and blend factors, deferred parent relayout; ComponentGrid automatic
sizes, spanning cells, navigation with non-focusable cells, update types,
remove, help prompts, border and `DebugGrid` lines; MenuComponent sizing
and cap, button grid, cursor and help prompts; ScrollableContainer
auto-scroll timing, clamping and clipping; OptionListComponent single and
multi select, popup selection, toggles, select all/none and parent
relayout; TextEditComponent UTF-8 editing, keyboard and pad input, cursor
repeat timing, scrolling, multiline and rendering; DateTimeComponent
formats, relative strings and theming; DateTimeEditComponent display
modes, cursor boxes, edit increments with wrapping and day clamping,
cancel, relative refresh and rendering. `cargo build`, `cargo build
--no-default-features`, `cargo test`, `cargo clippy --all-targets -- -D
warnings`, `cargo fmt --check`, the ARMv7 `cargo zigbuild` and
`scripts/test-arm.sh` pass.

[^es-ilist]: IList.h
[^es-list]: ComponentList.cpp
[^es-grid]: ComponentGrid.cpp
[^es-menu]: MenuComponent.cpp
[^es-scroll]: ScrollableContainer.cpp
[^es-option]: OptionListComponent.h
[^es-textedit]: TextEditComponent.cpp
[^es-datetime]: DateTimeComponent.cpp
[^es-datetime-edit]: DateTimeEditComponent.cpp
[^batocera-menus]: Settings-menu framework and file browser porting notes
