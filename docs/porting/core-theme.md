---
type: Porting Notes
title: ThemeData (theme loading and lookup)
description: "How a theme's XML files are read into views, elements and properties, and what is shared between systems to load them fast."
tags: [porting, es-core, theme, xml]
status: draft
sources:
  - { id: es-theme-data, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/ThemeData.cpp, title: ThemeData.cpp }
  - { id: es-theme-data-h, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/ThemeData.h, title: ThemeData.h }
  - { id: es-themes-md, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/THEMES.md, title: THEMES.md }
  - { id: es-resource-manager, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/resources/ResourceManager.cpp, title: ResourceManager.cpp }
  - { id: es-system-data, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/SystemData.cpp, title: SystemData.cpp }
  - { id: pugixml, resource: https://github.com/zeux/pugixml/blob/ee86beb30e4973f5feffe3ce63bfa4fbadf72f38/src/pugixml.cpp, title: pugixml.cpp (v1.15, ES's submodule) }
---

# ThemeData

`core::theme_data` reads a theme's XML files and answers the views'
questions: which elements a view has, and their properties[^es-theme-data].
ES's format is described in its own THEMES.md[^es-themes-md].

# Two formats

RetroPie themes and Batocera themes share their file names and most of their
syntax, but not all their rules. Each theme is read in one of two dialects:

* `retropie`: ES's parser, function by function. This page is about it.
* `batocera`: Batocera's format, described in
  [the dialect's notes](batocera-theme.md) and
  [the format reference](batocera-theme-format.md).

The dialect is chosen for each theme. The theme is read as ES would; if a
construct shows that it was written for Batocera (a `formatVersion` of 7 or
more, an attribute only Batocera has, an ES error on something Batocera
accepts), it is read again in the other dialect. On a MiSTer, constructs that
ES silently ignores count too, so that a theme made for both behaves as on
Batocera. Any other theme keeps ES's result, errors included.

# How it is stored

* Property names and element types are fixed strings; a view's elements are
  a short list in ES's `orderedKeys` order.
* `loadFile` returns an error instead of throwing. Asking for a property that
  is missing ends the program, as ES's exception would: callers ask `has`
  first.
* XML goes through the [pugixml port](core-utils.md#xml), so what ES accepts
  loads, and the errors carry the same texts[^pugixml].
* `makeExtras` creates components through functions that the image and text
  components register (`register_extra_factory`), so the theme code does not
  depend on them.

# Loading fast

ES reads the same files again for each system. With 30 systems and RetroPie
carbon it makes 2,805 `stat` calls on theme files; here 156. A loading pass
(`FileCacheScope`: the start, or a theme reload) shares between its threads:

* the parsed files: `carbon.xml`, included by each system through another
  path, is parsed once, and threads that want the same file wait for it;
* the list of installed themes;
* the answers about files and links, asked under one spelling of each path.

A file changed during a pass is seen by the next one, and everything is freed
when the pass ends. Outside a pass each call reads the disk, as in ES.

**Identical elements are stored once.** Most elements of a theme are the same
for every system. At the end of `loadFile`, property lists that are equal bit
for bit share their memory, and so do a Batocera theme's storyboards and
bindings. A list changed later is copied first. Batocera's carbon takes
178 KB per system instead of 744, RetroPie's 19 instead of 55, for about 5 ms
more per system on the DE10-Nano with the former.

# ES bugs fixed

| ES | Problem | Fix |
|---|---|---|
| `parseIncludes` | a theme that includes itself crashes | an error past 100 nested includes |
| `parseIncludes` | files that each include the next one twice take forever | an error past 2,000 includes |
| `resolvePlaceholders`, `parseVariables` | variables that double each other fill the memory | limited to 64 KiB, logged |
| `makeExtras` | `extra="true"` on an element that is neither an image nor a text crashes | skipped, logged |
| rectangles | a value without 2 or 4 numbers is uninitialized | zeros |
| `parseIncludes` | an error names the previous includes as its parents | names only its own |

# Quirks kept

* The first definition of a variable wins, and the system's variables
  (`system.name`, `system.theme`, `system.fullName`) come first.
* Using a variable before its definition defines it as empty, for good.
* A `${` without `}` is kept as text.
* Errors about colors do not say from which file; a pair's error says
  `invalid normalized pair` even for a resolution pair.
* A `formatVersion` that is not a number is 0; an empty one is a missing one.
* `<resolution>` needs a space between its numbers, otherwise it is ignored. A
  single length is divided by the height only.
* Features are read after the views, includes after the variables.
* An element defined again with another type keeps its properties and its
  place.
* A theme folder named `my.theme` is called `my`; the user's themes hide the
  system's of the same name.

[^es-theme-data]: ThemeData.cpp
[^es-themes-md]: THEMES.md
[^pugixml]: pugixml.cpp (v1.15, ES's submodule)
