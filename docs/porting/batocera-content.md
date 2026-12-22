---
type: Porting Notes
title: Batocera content installer and theme downloader (features A13, W7)
description: How MiSTerStation adds Batocera's background download and install queue with its progress card and toasts, and its theme downloader (Batocera's public theme list, previews, install, update and remove into ES's theme folder), with atomic replacement, free-space checks, costs and the differences from Batocera.
tags: [batocera, porting, content, themes, downloads, guis]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-12-21T08:21:16Z }
sources:
  - { id: features, resource: /research/batocera/features.md, title: "Inventory of Batocera EmulationStation features" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: notifications, resource: /porting/batocera-notifications.md, title: "Batocera notifications, busy popup, UI-thread queue and splash screens" }
  - { id: menus, resource: /porting/batocera-menus.md, title: "Settings-menu framework and file browser" }
  - { id: b-installer, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/ContentInstaller.cpp, title: "Batocera ContentInstaller.cpp" }
  - { id: b-gui, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiThemeInstaller.cpp, title: "Batocera GuiThemeInstaller.cpp" }
  - { id: b-api, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/ApiSystem.cpp, title: "Batocera ApiSystem.cpp (theme functions)" }
  - { id: b-menu, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp, title: "Batocera GuiMenu.cpp (openUpdatesSettings)" }
  - { id: upstream, resource: /research/batocera/upstream-2026-12.md, title: "Batocera upstream review, December 2026" }
---

# Batocera content installer and theme downloader: porting notes

Features A13 and W7 of the [Batocera inventory](../research/batocera/features.md)[^features],
re-implemented from Batocera's behavior, with Batocera's behavior by
default[^decisions]. Not part of RetroPie ES.

## Module mapping

| Batocera | Rust |
|---|---|
| `ContentInstaller` (`Enqueue`, `IsInQueue`, `isRunning`, `threadUpdate`, `RegisterNotify`) | `app::content_installer` (`enqueue`, `is_in_queue`, `is_running`, `register_notify`) |
| `IContentInstalledNotify` | `ContentInstalledListener` (an `Rc` closure; dropping it unregisters) |
| `BatoceraTheme`, `ApiSystem::getThemesUrl`, `getUpdateUrl`, `getBatoceraThemesList`, `isThemeInstalled`, `installBatoceraTheme`, `uninstallBatoceraTheme`, `getGitRepositoryDefaultBranch`, `downloadGitRepository`, `unzipFile` | `app::content_installer` (`BatoceraTheme`, `get_themes_url`, `get_update_url`, `get_themes_list`, `InstalledThemes`, `install_theme`, `uninstall_theme`), `core::utils::zip` (`Options::INSTALLER`, `Archive::extract_all`) |
| `GuiThemeInstaller`, `GuiBatoceraThemeEntry` | `app::guis::gui_theme_installer` (`open`, `ThemeEntry`, `PreviewBox`) |
| `GuiMenu::openUpdatesSettings` (DOWNLOADS group) | `gui_theme_installer::open_updates_and_downloads`, `add_downloads_rows` |
| `GuiMenu::checkNetwork`, `ApiSystem::getIpAddress() != "NOT CONNECTED"` | `gui_theme_installer::is_connected` -> `system_status::ip_address_connected` (`getifaddrs`, shared with the `cheevos` action; the address `queryIPAddress` picks, upstream 44d7861a[^upstream]) |

## The queue (A13)

* `enqueue(kind, theme)` (UI thread) adds an item unless the same kind
  and name is queued or in progress, and starts the worker thread
  (`content-installer`) when none runs[^b-installer].
* A progress card shows "\u{F019} DOWNLOADING n/m" (`n` the item being
  done, `m` the items queued since the worker started), the step
  ("Downloading NAME", "Extracting NAME", "Removing NAME") and a bar when
  the percent is known[^notifications].
* Each item ends with a toast: "\u{F019} NAME : THEME INSTALLED
  SUCCESSFULLY", "... THEME UNINSTALLED SUCCESSFULLY", or "\u{F019} AN
  ERROR OCCURRED: reason", and with the listeners called on the UI thread
  (`OnContentInstalled`, posted through `window::UiThread`).
* The worker ends as soon as the queue is empty; the card closes with
  it. A panicking item is reported as an error and the queue goes on.
* Content types: theme install and uninstall; on a Batocera installation
  also the bezel project's bezels and the content downloader's packages,
  run through Batocera's scripts (`batocera-es-thebezelproject`,
  `batocera-store`: see [the installation notes](batocera-installation.md),
  "Content downloader and bezel project").

## Themes (W7)

### The list

Batocera's public list: `global.themes.url`, else `global.updates.url`
(default `https://updates.batocera.org`) + `/themes.json`[^b-api]. Each
entry of `data` gives `theme`, `theme_url` (a GitHub repository),
`author`, `last_update`, `up_to_date` (stars), `size` (MB, a number or a
string) and `screenshot` (relative to the list's folder). A theme is
installed when a folder named after the repository (with or without
`-master`) or after the theme exists in one of the theme folders: the
user's and the system's of the directory layout, `~/.emulationstation/themes`
and `/etc/emulationstation/themes`.

### Install and update

0. The repository's name (the URL's last part) must name a folder of the
   theme folder, as for a removal: not empty, no `/`, not starting with
   `.`. A catalog entry whose URL ends in `/..` or `/.` gives "INVALID
   THEME URL" before any request (Batocera checks only that it is not
   empty).
1. The repository's default branch and size come from GitHub's API
   (`api.github.com/repos/<owner>/<repo>`, one request); "master" and the
   list's size otherwise.
2. Free space at the theme folder: twice the size (the zip and its files)
   plus a 32 MiB margin, else "NOT ENOUGH FREE SPACE (n MB NEEDED, m MB
   FREE)" before any download.
3. `<repo>/archive/<branch>.zip` streams to `<themes>/.tmp/<repo>.zip`
   through `HttpReq` (written as `.tmp`, renamed once complete); the bar
   follows the `Content-Length`, else the announced size. When GitHub's
   API did not answer and "master" is a 404, "main" is tried.
4. Free space again for the extracted size (read from the zip's
   directory), then extraction next to the zip: every member streamed
   through one 64 KiB buffer, CRC checked, paths kept below the folder,
   symbolic links skipped. The zip is deleted.
5. The theme folder (`<repo>-<branch>`, else `<repo>`, else the only
   folder of the archive) replaces `<themes>/<repo>`: an existing theme
   is renamed into `.tmp`, the new one renamed in (the old one renamed
   back if that fails), then the old one deleted. `.tmp` is removed.

The theme folder is the user's theme folder of the directory layout
(`~/.emulationstation/themes` by default): ES's theme set layout, one
folder per set. On MiSTer, `HOME` is `/media/fat/misterstation`, so
themes and work files are on the SD card (never `/tmp`, which is RAM).

### Remove

The theme's folder (`<repo>`, `<repo>-master` or the theme's name) is
renamed into `.tmp` (gone from the theme list at once), then deleted.

### The screen

UPDATES & DOWNLOADS (main menu) > DOWNLOADS > THEMES opens THEMES
DOWNLOADER after checking that an interface has an address beyond the
machine (an IPv4, else non-link-local IPv6, address on an Ethernet,
Wi-Fi, USB or peer-to-peer link, as Batocera's `getIpAddress`; "YOU ARE
NOT CONNECTED TO A NETWORK" otherwise)[^b-menu]. The
list downloads behind "PLEASE WAIT"[^b-gui]:

* subtitle "SELECT THEMES TO INSTALL/REMOVE", tabs All, Installed,
  Available; "No items" when a tab is empty;
* each row: an icon (\u{F058} installed, \u{F019} to download, \u{F04B}
  queued, \u{F05E} the theme in use queued), the name (`_` shown as
  spaces), then "\u{f007} author \u{f019} N Mb", "\u{f073} last update"
  and one \u{f006} per `up_to_date` star, "\u{f0AC} repository"; the theme
  in use starts with "\u{f05A} CURRENT THEME", a queued theme says
  "CURRENTLY IN DOWNLOAD QUEUE" and is dimmed; the row is
  `max((text line + 3 small lines) x 1.15, 13.2 % of the screen)` high;
* the preview, at the right of the row: a 16:9 box as high as the row
  (at most 24 % of the menu width), the screenshot at most 85 % of the
  row high, downloaded when first drawn and cached 10 minutes;
* A on a row: a popup titled with the theme and its repository, offering
  INSTALL, or UPDATE and (not for the theme in use) REMOVE. INSTALL and
  UPDATE show "\u{F019} 'NAME' ADDED TO DOWNLOAD QUEUE"; the list is
  rebuilt with the theme queued;
* when an item is done, the installed states are read again and the list
  rebuilt; when the theme in use was updated, every GUI closes and the
  systems and themes are reloaded (`reloadAllGames`).

The screen is ES's menu ([`GuiSettings`](batocera-menus.md) with
tabs)[^menus].

### Menu integration

* Off MiSTer (and in MiSTer mode without the system menus), the main
  menu's UPDATES & DOWNLOADS hook opens Batocera's UPDATES & DOWNLOADS
  with its DOWNLOADS group (THEMES). Batocera always shows this entry (its
  `THEMESDOWNLOADER` capability is always true).
* With the MiSTer system menus, the hook keeps opening the native
  updater's UPDATES & DOWNLOADS; that screen adds the same DOWNLOADS group
  first (`gui_theme_installer::add_downloads_rows`) when opened from the
  main menu, so both the updater and the theme downloader are reachable.

## Cost on the DE10-Nano (estimates)

| Item | When used | When unused |
|---|---|---|
| Queue | one worker thread while items are queued (2 MiB virtual stack, a few KiB resident), plus the transfer's thread; a 64 KiB copy buffer and the inflater's 32 KiB window; one card wake per percent | an empty static queue; no thread, no allocation |
| Download progress | the worker wakes 5 times a second during a download | none |
| Storage | the zip and the extracted theme in `<themes>/.tmp` (10-100 MB for most themes), freed at the end | none |
| Theme list | one request (about 100 KB) on the shared background worker, one directory listing per theme folder, one row per theme (three text caches each) | nothing until THEMES is opened |
| Previews | one transfer and decode per visible row, cached on disk 10 minutes; every row updated each frame while the screen is open | none |
| Menu entry | one more main menu row | none |

## Deliberate differences

| Batocera | Rust | Why |
|---|---|---|
| The worker reads the whole theme list again for each install and removal (one more download) | the queued item carries its theme | lean |
| Two identical GitHub API requests per install | one | lean |
| REMOVE deletes the theme on the UI thread | queued like an install | the screen does not freeze while a large theme is deleted from the SD card |
| `isThemeInstalled`: three `stat`s per theme folder and theme | each theme folder listed once | about 1200 `stat`s fewer for 100 themes on an SD card |
| Download progress polled every 20 ms | every 200 ms | fewer wake-ups, same bar |
| `.tmp` inside the theme folder shown by the theme selector while an install runs | Batocera's theme selector skips hidden folders | see "Changes needed elsewhere" |
| Installer window wider than the menus (`min(1.125 x height, 90 % width)`, 87.5 % high) | ES's menu size | ES's menu look |
| Rows recolored when selected | ES's inverted selection bar over the texts; the preview is not inverted | ES's menu look |
| Rounded preview corners | square | no rounded-image primitive |
| Error when the list cannot be downloaded: an empty list | a message box with the reason | the user knows why |

## Batocera bugs fixed

| Batocera | Symptom | Fix |
|---|---|---|
| `installBatoceraTheme` deletes the installed theme, then renames the new one in | a failed rename loses the theme; the theme in use is missing during the update | the old theme is kept until the new one is in place |
| `installBatoceraTheme` returns success when the archive has no `<repo>-<branch>` or `<repo>` folder | "THEME INSTALLED SUCCESSFULLY" and nothing installed | the archive's only folder, else an error |
| `installBatoceraTheme` does not check the free space | a full SD card (settings and gamelists can no longer be written) | checked before the download and the extraction |
| `unzipFile` writes members where their names say | a crafted archive writes outside the theme folder | paths kept below it, links skipped |
| Downloads of a repository whose default branch is "main" when GitHub's API is rate-limited (60 requests an hour) | HTTP 404 | "main" tried after "master" |

## Changes needed elsewhere

* `src/core/theme_data.rs`, `ThemeData::get_theme_sets`: folders starting
  with `.` are skipped (done), but only ES's two folders are listed:
  Batocera also reads the directory layout's theme folders (`Paths`
  `user_themes`, `themes`), so themes moved by `emulationstation.ini` are
  not found.
* The DOWNLOADS group of UPDATES & DOWNLOADS: done
  (`guis/mister/updates.rs` calls `gui_theme_installer::add_downloads_rows`).

## Verification

Unit tests, with local HTTP servers (no network): the zip reader's
tests moved with it to `core::utils::zip` (stored and deflated members,
sizes, progress, paths kept inside, symbolic links skipped, corrupt
archives and CRC errors refused, see
[core utilities](core-utils.md)); the
list URL defaults and system keys; the theme folders and install folder;
the list's parsing (fields, sizes as strings, screenshot URL, installed
states by repository, `-master` and name, hidden folders and files
ignored, invalid lists); GitHub's API URL and answer; the list download
and its HTTP error; a queued install end to end (files, work folder
removed, toast, listener, queue empty); an update replacing the theme;
a failed download keeping the installed theme (with the "main" retry);
a repository on "main"; an archive without a theme folder; a theme
larger than the free space (no request made); removals (by repository,
`-master` and name; a missing theme is an error); the queue taking each
item once, counting items and ending when empty; dropped listeners. The
screen: UPDATES & DOWNLOADS with THEMES; the network message; the rows
and tabs; "No items"; the list error message; installing (popup, toast,
queued row not selectable, list refreshed when done); the theme in use
(no REMOVE, a removal of another theme, an update reloading the views);
the details text; row and preview sizes; the address test.

[^features]: Inventory of Batocera EmulationStation features
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^notifications]: Batocera notifications, busy popup, UI-thread queue and splash screens
[^menus]: Settings-menu framework and file browser
[^b-installer]: Batocera ContentInstaller.cpp
[^b-gui]: Batocera GuiThemeInstaller.cpp
[^b-api]: Batocera ApiSystem.cpp (theme functions)
[^b-menu]: Batocera GuiMenu.cpp (openUpdatesSettings)
[^upstream]: Batocera upstream review, December 2026
