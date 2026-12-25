---
type: Porting Notes
title: Gamelist components (TextListComponent, RatingComponent, GridTileComponent, ImageGridComponent)
description: "The components game lists are made of (text list, rating stars, image grid and its tiles): how they are ported, the ES bugs fixed and the quirks kept."
tags: [porting, es-app, es-core, components, textlist, rating, imagegrid, gridtile]
status: draft
sources:
  - { id: es-textlist, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/components/TextListComponent.h, title: TextListComponent.h }
  - { id: es-rating, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/components/RatingComponent.cpp, title: RatingComponent.cpp }
  - { id: es-gridtile, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/components/GridTileComponent.cpp, title: GridTileComponent.cpp }
  - { id: es-imagegrid, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/components/ImageGridComponent.h, title: ImageGridComponent.h }
---

# Game list components

The text list, the rating stars and the grid that game lists are made of,
ported function by function on top of
[the base components](core-components-base.md) and
[the lists](core-components-lists.md) (`IList`). None is an extra that a
theme can create by itself, so nothing is registered in `ThemeData`.

| ES | Rust |
|---|---|
| `TextListComponent.h`[^es-textlist] | `src/app/components/text_list_component.rs` |
| `RatingComponent`[^es-rating] | `src/app/components/rating_component.rs` |
| `GridTileComponent`[^es-gridtile] | `src/core/components/grid_tile_component.rs` |
| `ImageGridComponent.h`[^es-imagegrid] | `src/core/components/image_grid_component.rs` |

## Design

* The lists embed an `IList` and give access to it through
  `IListComponent`.
* **Cursor callbacks run while the list is borrowed**: a view's callback
  must not borrow the view. It sets a shared flag, or uses
  `window::defer`.
* **Animations write into shared cells.** The zoom of a tile and the
  camera of the grid raise a flag, and the component resizes right after
  its animations advanced: that is when ES's callbacks run.
* The grid owns its tiles by value and reuses them while it scrolls.
  `ImageGridObject::is_folder` replaces ES's `getType() == 2`.
* Ratings are read with C's `strtof` and written as C++ streams do (`0.7`,
  `1`, `0`).

## Differences from ES

Same pixels, less work per frame: ES measures the names and the alphabet,
sets row colors and icon sizes, and rebuilds each tile's background at
every frame; here only when they change.

## ES bugs fixed

| Where | In ES | Here |
|---|---|---|
| grid tile background | the theme's `backgroundCenterColor` is never drawn[^es-gridtile] | drawn, in the nine-patch ([base components](core-components-base.md)) |
| text list and grid, hidden while scrolling | the list keeps its speed: hold down, press A, and it scrolls by itself after the game[^es-textlist][^es-imagegrid] | `on_hide` stops it |
| text list with `UseFullscreenPaging` | a page from the first or last row moves the view outside the list: no row is drawn, or blank ones | kept inside the list |
| `mViewportHeight`, `mSelected` | read before they are set | 0, `false` |
| grid with a dimension of zero | divides by zero | 0 |
| tiles built after the first drawing (a theme without a default `gridtile`) | they stay empty[^es-imagegrid] | loaded at the next frame |
| rating that is not a number, or too large | ES crashes | 0 with a log line, or the nearest valid value |

## ES quirks kept

* Text list:
  * `render` ignores `isVisible()`;
  * a negative position set through `setViewportTop` draws no row;
  * the selector's height uses the line spacing from before the theme's own;
  * `horizontalMargin` and `selectorOffsetY` follow the parent's size,
    `selectorHeight` the screen's;
  * a page is the number of rows of the last drawing;
  * upper case is ASCII only.
* Rating: opacity does not reach the stars; A on a value above 1 goes back
  to 0.
* Grid tile: it has its own visibility; `applyTheme` always reads the
  `default` and `selected` tiles of the view; the selected tile starts from
  the default one's values.
* Grid:
  * the selected tile is drawn on top, outside the clip;
  * a theme applied for its size only resets the z-index and visibility;
  * tiles are always themed with the view `grid`;
  * `scrollLoop` is read only with `centerSelection`, and an entry shown
    twice is selected twice;
  * tiles change at the end of the 250 ms camera move;
  * at the fastest scroll, all tiles show the default picture.

[^es-textlist]: TextListComponent.h
[^es-rating]: RatingComponent.cpp
[^es-gridtile]: GridTileComponent.cpp
[^es-imagegrid]: ImageGridComponent.h
