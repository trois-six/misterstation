---
type: Porting Notes
title: Lists, grids, menus and editors
description: "The components that hold others: lists, grids, menus, option lists, scrolling texts, and the text and date editors."
tags: [porting, es-core, components, lists, menus]
status: draft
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
---

# Lists, grids, menus and editors

These components hold other [components](core-components-base.md) and handle
moving among them.

| ES | Rust (`core::components::`) |
|---|---|
| `IList` | `i_list` |
| `ComponentList` | `component_list` |
| `ComponentGrid` | `component_grid` |
| `MenuComponent` | `menu_component` |
| `ScrollableContainer` | `scrollable_container` |
| `OptionListComponent` | `option_list_component` |
| `TextEditComponent` | `text_edit_component` |
| `DateTimeComponent`, `DateTimeEditComponent` | `date_time_component`, `date_time_edit_component` |

Batocera's menus add groups, tabs, descriptions and a scrollbar to
`ComponentList` and `MenuComponent`: see
[the menu framework](batocera-menus.md). A menu built the ES way is not
changed by them.

# How ES's classes are split

* **`IList`** is a template with virtual methods[^es-ilist]. Here
  `IList<E, U>` holds the data and the trait `IListComponent` the behavior: a
  list implements `on_cursor_changed` and `on_scroll`, and gets the rest. Its
  cost per frame does not depend on the number of entries.
* **A component does not know its parent.** ES's option lists and date
  editors call their parent's `onSizeChanged` when their text changes. Here
  `ComponentList` records the elements of its rows, and
  `notify_parent_size_changed` asks for the new layout, done after the
  current event and before the next frame.
* **`DateTimeComponent`** wraps a text component and gives it its text.
* An option list's popup refers to its owner weakly, and closes with
  `window::remove_gui`.

# Deliberate differences

| Item | ES | Here, and why |
|---|---|---|
| rows out of sight[^es-list] | drawn, then clipped | skipped: a file browser can have a thousand |
| heights of the rows | added up again for each row, and three times per frame | one pass, same positions |
| first letters shown while scrolling, cursor of a text, color of a date | computed at each frame | when they change |
| holding a direction | | the renderer is told that a motion goes on between two steps (`renderer::hold_motion`), so that it does not redraw a full frame in between ([motion frames](software-renderer-motion.md#when-a-motion-starts-and-ends)) |

# ES bugs fixed

| ES | Problem | Fix |
|---|---|---|
| `IList`, first letters of a name[^es-ilist] | cut in the middle of a character (Chinese, Japanese, symbols) | cut after it |
| `ComponentList` | a row without elements is undefined behavior | skipped |
| `OptionListComponent`[^es-option] | crashes without entries, or when the setting's value is not one of the options | ignored; the first entry is shown |
| `DateTimeEditComponent`[^es-datetime-edit] | a date never set shows as 01/01/1970 | shown empty. East of UTC the real 1 January 1970 is empty too |
| `TextEditComponent::setCursor`[^es-textedit] | a place outside the text or inside a character breaks it | moved to the nearest place |
| `ScrollableContainer::mAtEnd`, a repeat timer | uninitialized | false, 0 |
| `ImageGridComponent` | a tile of size 0 or a huge `autoLayout` hangs the program | at most 64 tiles each way |

# Quirks kept

* `remove` calls `onCursorChanged` before the entry is gone.
* The time accumulated between two scroll steps carries over when the speed
  changes; the first letters appear at the highest speed only.
* A grid cell added where the cursor already is does not get the
  focus[^es-grid]. Moving in a grid looks sideways before going further.
* A list is drawn even when it is hidden.
* A menu adds rows while they fit strictly, and loses 2 pixels once it is
  full[^es-menu].
* Content narrower than its scrolling box moves sideways[^es-scroll].
* Typing in a text field that is not being edited still updates it.
* Only the date part of a date and time can be edited. A text set on a date
  component is replaced by the date at the next change[^es-datetime].

[^es-ilist]: IList.h
[^es-list]: ComponentList.cpp
[^es-option]: OptionListComponent.h
[^es-datetime-edit]: DateTimeEditComponent.cpp
[^es-textedit]: TextEditComponent.cpp
[^es-grid]: ComponentGrid.cpp
[^es-menu]: MenuComponent.cpp
[^es-scroll]: ScrollableContainer.cpp
[^es-datetime]: DateTimeComponent.cpp
