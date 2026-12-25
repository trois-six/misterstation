---
type: Porting Notes
title: Batocera web API and Zaparoo
description: "The HTTP API on port 1234, MiSTerStation's web page and the Zaparoo NFC tags: who can access them, their routes, their cost and the differences from Batocera."
tags: [batocera, web-api, http, services, zaparoo, nfc, mister]
status: draft
sources:
  - { id: notifications, resource: /porting/batocera-notifications.md, title: "Batocera notifications, busy popup, UI-thread queue and splash screens" }
  - { id: bato-http, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/services/HttpServerThread.cpp, title: "Batocera HttpServerThread.cpp" }
  - { id: bato-api, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/services/HttpApi.cpp, title: "Batocera HttpApi.cpp" }
  - { id: bato-page, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/resources/services/index.html, title: "Batocera resources/services/index.html" }
  - { id: bato-menu, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp, title: "Batocera GuiMenu.cpp" }
  - { id: bato-zaparoo, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/ZaparooSupport.cpp, title: "Batocera ZaparooSupport.cpp" }
  - { id: bato-game-options, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiGameOptions.cpp, title: "Batocera GuiGameOptions.cpp" }
  - { id: zaparoo-esapi, resource: https://github.com/ZaparooProject/zaparoo-core/blob/main/pkg/platforms/shared/esapi/esapi.go, title: "Zaparoo Core EmulationStation API client" }
  - { id: zaparoo-api, resource: https://github.com/ZaparooProject/zaparoo-core/blob/main/pkg/api/server.go, title: "Zaparoo Core API server" }
  - { id: degauss-web, resource: https://github.com/giancarloerra/Degauss/blob/v1.3.5/docs/web-access.md, title: "Degauss, Web Access (v1.3.5)" }
---

# Batocera web API and Zaparoo

Batocera runs an HTTP server on port 1234 that lets other programs read the
library, launch games and drive the frontend, without authentication, on
127.0.0.1 or on every interface[^bato-http]. MiSTerStation keeps its routes and
answers, adds a web page of its own, and restricts the access:

* the API is off by default, on this machine only, and opening it to the network
  needs a token;
* requests that quit or delete are allowed by a switch of their own;
* on a Batocera installation it is on by default, and this machine's clients get
  every route, because [Batocera's services](#batoceras-services) rely on it.

## Module mapping

| Batocera | MiSTerStation |
|---|---|
| `HttpServerThread` | `src/app/services/http_server.rs` (the server), `src/app/services/mod.rs` (start, stop, settings) |
| its routes, `HttpApi` | `src/app/services/http_api.rs`, `running_game.rs` |
| RapidJSON `PrettyWriter` | `src/app/services/json.rs` |
| (none) | `src/app/services/http_web.rs`, `http_web/home.rs`: the routes of the web page |
| `resources/services/index.html` | `resources/services/index.html`, `main.css`, `app.js` (rewritten) |
| the menu rows (`GuiMenu`) | `src/app/services/menu.rs` |
| `ZaparooSupport` | `src/app/zaparoo.rs` |

## Settings

| Key | Default | Meaning |
|---|---|---|
| `WebApi` | on on a Batocera installation, off elsewhere | the server runs (Batocera always runs it) |
| `PublicWebAccess` | off | Batocera's key: listen on every interface; ignored while the token has less than 12 characters |
| `WebApiToken` | empty | what network clients must send |
| `WebApiDestructive` | off | allows `/quit`, `/restart`, `/removegames` and the deletion of a collection |

They are in OTHER SETTINGS > TOOLS (SYSTEM SETTINGS > FRONTEND DEVELOPER OPTIONS
on a Batocera installation) and apply when the menu closes, where Batocera asks
for a reboot[^bato-menu]. Turning the public access on without a token makes one
up (80 random bits) and shows it once.

WEB PAGE ADDRESS shows the page's address and its QR code. The token is not in
the code, the page asks for it.

## Access

* **From this machine**: no token, as in Batocera; Zaparoo and local scripts
  rely on it. So on a desktop with several users, any of them can drive the
  frontend.
* **From the network**: `403` unless the public access is on, then `401` without
  the token. It is sent as `Authorization: Bearer <token>`, as `?token=<token>`,
  or as the cookie the page sets. After a `401` the server waits 1 s before it
  serves anyone, so a token can be guessed about once a second.
* **The page** without the token shows a form asking for it. Its cookie lasts as
  long as the browser's session, or 30 days with STAY SIGNED IN FOR 30 DAYS. A
  new token signs every browser out.
* **Other web sites** cannot use the API through the user's browser. A request
  is refused when its `Origin`, `Referer` or `Sec-Fetch-Site` shows another
  site, and a local one when its `Host` is not this machine (DNS rebinding).
  Batocera runs `/emukill` for any page holding `<img
  src="http://localhost:1234/emukill">`.
* **The page's own protections**: a `Content-Security-Policy` that allows
  nothing but this server, `nosniff` on every file.
* **Destructive routes** answer `403` unless allowed. `/quit?confirm=menu`, which
  opens a menu on the screen, and `/emukill`, which ends a game as the user's
  exit key does, are not destructive.

## Routes

Paths, methods, bodies and statuses are Batocera's[^bato-http] unless stated.

| Route | Notes |
|---|---|
| `GET /`, `/index.html`, `/{path}`, `/resources/{path}` | the page and the resources; `..` is refused |
| `GET /caps` | `{"Version": "<version>", "SortName": true, "GameSelectedOnLaunch": true}` |
| `GET /systems`, `/systems/{s}`, `/systems/{s}/logo` | |
| `GET /systems/{s}/games` | sent in parts of 32 KB |
| `GET`, `POST /systems/{s}/games/{id}` | the metadata; `?localpaths=true` gives paths in place of URLs. Media paths cannot be written |
| `GET /systems/{s}/games/{id}/media/{type}` | `404` when missing (Batocera: an empty `200`) or when the file is not a media of that type by its extension |
| `POST /systems/{s}/games/{id}/media/{type}` | written to a `.tmp` then renamed; `Content-Type` required |
| `GET /runningGame` | the game with an `ETag`, or `201` `{"msg":"NO GAME RUNNING"}` |
| `GET /runningGame/savestates`, `POST /runningGame/savestates/load`, `GET /runningGame/achievements`, `/runningGame/achievements/summary` | [below](#the-running-games-save-states-and-achievements) |
| `GET /music`..., `POST /music/`... | the menu music ([music sources](batocera-music-sources.md)); no token nor stream address in the answers |
| `GET /isIdle` | `[ true ]`, or `201` `[ false ]` while a scraper, the hasher or an update runs |
| `GET /reloadgames` | reloads the game lists |
| `GET /romm_sync` | starts a synchronization of the [RomM](batocera-romm.md) library (`?full=1`: all of it); `409` when one runs, `503` without a server |
| `POST /messagebox`, `/notify` | shows the text |
| `POST /launch` | a game's path; `404` when not found (Batocera: `200`) |
| `POST /input` | presses an input of the keyboard configuration |
| `GET /emukill` | ends the game: on a MiSTer loads the menu core; on a Batocera installation runs `batocera-es-swissknife --emukill`; elsewhere sends `SIGTERM` to the game's shell and what descends from it |
| `GET /quit`, `/restart` | destructive |
| `GET /quit?confirm=menu`, `?confirm=switchscreen` | ask on the screen |
| `POST /addgames/{s}` | `<game>` entries added or updated and the gamelist written; `204` when none. A system not loaded (an empty one) is read from `es_systems.cfg` for the request, and `201` says the lists are reloaded |
| `POST /removegames/{s}` | deletes the games and their files; destructive |
| `GET /controlcenter` | the [control center](batocera-control-center.md) |
| `POST /storage/event` | on a Batocera installation only ([storage requests](batocera-installation.md#storage-requests-game-drive-detected-new-drive-detected)); elsewhere `404`, a MiSTer watches its drives itself |

### The running game's save states and achievements

While a game runs, the UI thread waits for it. So `on_game_start` copies what
these routes need, only when the API is on, and the server's thread answers
alone.

* **States**: `[{"id", "title": "SLOT 2", "subtitle": <date>, "image"}]`, the
  newest first, those of another core left out. None in hardcore mode, which
  forbids loading one.
* **Loading one** (`POST` of its `id`): the game is ended as by `/emukill`, then
  launched again from that state. If it takes more than a minute to end, it is
  not launched again.
* **On a MiSTer** the states are those Main_MiSTer keeps for the core, without a
  picture. Loading one reloads the core and types its load shortcut ([save state
  notes](batocera-save-states-viewers.md)), so it takes a few seconds and works
  only for the cores with a known shortcut. The others answer `409`: ending the
  game to start it over would lose the player's progress. A `.mra` has no
  states.
* **Achievements**: the account's progress on this game, the earned ones first,
  and `40% (4 of 10)` as the summary. They need a user name and the [web API
  key](batocera-retroachievements.md). On a MiSTer a core earns achievements
  only with a Main_MiSTer made for it. The site is asked only when a client asks
  here, at most once a minute, and a slow site delays the answer by 3 s at most.
* A client that sends the `ETag` back gets `304` while nothing has changed.

### JSON

* A system has its names, hardware, manufacturer and year, extensions, group,
  the counts of its games, and its `logo`. A game has `id`, `path`, `name`,
  `systemName`, then every metadata with a value; the metadata `id` is written
  `scraperId`[^bato-api].
* A game's `id` is the MD5 of its path, as in Batocera, the same at each start.
* Batocera quirk kept: `visible`, `collection`, `gamesystem` and `groupsystem`
  are the strings `"true"` and `"false"`.
* The output is compact, about a third smaller than Batocera's.

## Batocera's services

What Batocera 43.1 calls on port 1234:

| Caller | Routes |
|---|---|
| `S31emulationstation suspend` | `/quit` |
| `batocera-shutdown` (power button) | `/runningGame`, `/quit?confirm=menu` |
| `batocera-switch-screen-checker` | `/isIdle`, `/quit` |
| `batocera-controlcenter` | `/controlcenter`, `/runningGame`, `/emukill` |
| `batocera-storage-manager` | `/isIdle`, `/reloadgames`, `/notify`, `/storage/event` |
| `batocera-pacman-batoexec` | `/addgames/{s}`, `/removegames/{s}` |
| `batocera-es-web-notifier` | `/runningGame` each second while a client is connected |
| `batocera-backglass-window` | `/systems/{s}` and its games and media |
| the NFC scripts | `/runningGame`, `/launch` |

## The server

* One thread sleeps in `accept` and serves one request per connection: a
  browser's idle connections would otherwise keep the others waiting.
* Limits: 16 KB of headers, received within 10 s, 1 MB of text, 8 MB for a
  gamelist, 1 GB for a media, which must come at 64 KB/s at least. A slow client
  holds the thread for a bounded time.
* What needs the library runs on the UI thread (`http_api::on_ui`, through
  `UiThread::post`[^notifications]), and the server waits for it up to 10 s. A
  function given up on never runs, so a `503` is never followed by the action.
  While a game runs these routes answer `503` at once. Batocera reads the library
  from its HTTP threads while the UI changes it, which is a data race.

## The web page

A page of our own, about 50 KB without any library, in English as
Batocera's[^bato-page]: the systems and the games with search, filters and
several views, the game's information and media, collections, the [personal
home](degauss-navigation-features.md), the scraper, a remote control, and, while
a game runs, its save states and achievements. Its scope follows Degauss's Web
Access[^degauss-web], of which only the public documentation was used.

* It works on a phone and with a keyboard.
* The library's texts are inserted as text, never as HTML, and nothing is asked
  of another server; so the pictures of achievements and of the network music are
  not shown.
* It asks again only what the screen shows (every 4 to 5 s) and only while it is
  seen. When MiSTerStation stops answering it says so and waits for its return;
  no action is sent twice.

Left out on purpose:

* the settings, themes, controllers, scripts and updates: they would open the
  machine's configuration to the network;
* HTTPS: every browser would warn about its certificate;
* uploading ROMs.

### Its routes

Those that change something are `POST`, with bodies of 16 KB at most (512 KB for
the home).

| Route | Notes |
|---|---|
| `GET /web/state` | version, game running, what the UI mode allows, the scraper's progress |
| `GET /web/games` | a page of a list (60 rows, 200 at most) with its total, letters and parent folders. `system`, `folder`, `search`, `genre`, `developer`, `publisher`, `lang`, `region`, `year` (`1991`, `1990s`), `players` (`2`, `2+`), `favorites=1`, `played`, `hidden=1`, `sort` (`name`, `lastplayed`, `playcount`, `rating`, `releasedate`), `order=desc`, `offset`, `limit` |
| `GET /web/random` | one game of the same query |
| `GET /web/facets` | the values of each filter, with their number of games |
| `GET`, `POST /web/collections`; `POST /web/collections/entry`, `/delete` | the custom collections and the favorites |
| `GET`, `POST /web/home` | the personal home with a `revision`; `409` when it changed meanwhile |
| `GET`, `POST /web/cores` | a game's core version on a MiSTer |
| `POST /web/scraper`, `/web/scraper/stop` | |
| `POST /web/screensaver`, `/web/logout` | |

Kiosk and Kid modes hold for these routes: a hidden game is not listed, and what
the mode takes off the menus answers `403`. Batocera's routes answer the same in
every mode. Folders and games are named by their ids, never by a path.

## Zaparoo

Zaparoo Core launches games from NFC tags. When it answers on
`127.0.0.1:7497`, the game menu offers WRITE AN NFC TAG FOR THIS
GAME[^bato-zaparoo][^bato-game-options]: the game's path is sent to it
(`readers.write`), and the write waits up to 60 s for a tag.

Launching from a tag is Zaparoo's work:

* On a MiSTer it loads the core itself through `/dev/MiSTer_cmd`, as
  MiSTerStation does, which then sees a core started from outside.
* On a PC or a Raspberry Pi it uses the web API[^zaparoo-esapi] (`/launch`,
  `/runningGame`, `/emukill`, `/notify`). Turning the web API on is all it needs.

On a Batocera installation without Zaparoo, the same entry uses Batocera's own
NFC service, when it runs with a reader (`batocera-nfc --write`, 30 s).

## Batocera bugs fixed

* `/resources/../` read any file of the machine, and a media path set by
  `/addgames` could name any file: only media of the right type are sent.
* The web page built HTML from the names and descriptions of the games.
* The path of a game went unquoted to the shell (`batocera-nfc`) and unescaped
  into Zaparoo's request.
* Posting unchanged metadata answered `404`; a `Content-Type` with parameters
  gave a wrong file extension; a system's JSON had `theme` twice; the answer of
  `/addgames` for a system not loaded said "OK".
* `/quit?confirm=menu` opened the menu from the HTTP thread.
* Zaparoo: an error of the write was shown as a success; the health check only
  knew the old answer of Zaparoo[^zaparoo-api]; the entry was shown for folders.

## Cost

| State | Cost |
|---|---|
| Off | one setting read at startup |
| On, idle | one thread asleep in `accept` (8 to 16 KB resident) and one socket; no wake-up |
| A game launched while on | a few KB copied, freed when it ends |
| A list of 5,000 games | about 160 parts of 32 KB, never the whole in memory |
| The web page's lists | steps of 4 ms at most on the UI thread; nothing kept between requests |
| Zaparoo | nothing at startup; one local connection when a game menu opens |
| Size | 110 KB of the DE10-Nano's binary |

[^bato-http]: Batocera HttpServerThread.cpp
[^bato-menu]: Batocera GuiMenu.cpp
[^bato-api]: Batocera HttpApi.cpp
[^notifications]: Batocera notifications, busy popup, UI-thread queue and splash screens
[^bato-page]: Batocera resources/services/index.html
[^degauss-web]: Degauss, Web Access (v1.3.5)
[^bato-zaparoo]: Batocera ZaparooSupport.cpp
[^bato-game-options]: Batocera GuiGameOptions.cpp
[^zaparoo-esapi]: Zaparoo Core EmulationStation API client
[^zaparoo-api]: Zaparoo Core API server
