---
type: Porting Notes
title: Batocera web API and Zaparoo
description: How MiSTerStation adds Batocera's web services (HTTP API on port 1234, web page, public access switch) behind the owner's access rules, with a std-only one-thread server, our own web page (library, collections, personal home, scraper, remote control) compared with Degauss's, and Batocera's Zaparoo NFC tag writing, with their costs and the differences from Batocera.
tags: [batocera, web-api, http, services, zaparoo, nfc, mister]
status: draft
generated: { by: claude-code/claude-opus-5-6, at: 2026-12-25T12:00:00Z }
sources:
  - { id: features, resource: /research/batocera/features.md, title: "Inventory of Batocera EmulationStation features" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: notifications, resource: /porting/batocera-notifications.md, title: "Batocera notifications, busy popup, UI-thread queue and splash screens" }
  - { id: bato-http, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/services/HttpServerThread.cpp, title: "Batocera HttpServerThread.cpp" }
  - { id: bato-api, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/services/HttpApi.cpp, title: "Batocera HttpApi.cpp" }
  - { id: bato-page, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/resources/services/index.html, title: "Batocera resources/services/index.html" }
  - { id: bato-menu, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp, title: "Batocera GuiMenu.cpp" }
  - { id: bato-zaparoo, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/ZaparooSupport.cpp, title: "Batocera ZaparooSupport.cpp" }
  - { id: bato-game-options, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiGameOptions.cpp, title: "Batocera GuiGameOptions.cpp" }
  - { id: zaparoo-esapi, resource: https://github.com/ZaparooProject/zaparoo-core/blob/main/pkg/platforms/shared/esapi/esapi.go, title: "Zaparoo Core EmulationStation API client" }
  - { id: zaparoo-api, resource: https://github.com/ZaparooProject/zaparoo-core/blob/main/pkg/api/server.go, title: "Zaparoo Core API server" }
  - { id: upstream, resource: /research/batocera/upstream-2026-12.md, title: "Batocera upstream review, December 2026" }
  - { id: degauss-web, resource: https://github.com/giancarloerra/Degauss/blob/v1.3.5/docs/web-access.md, title: "Degauss, Web Access (v1.3.5)" }
---

# Batocera web API and Zaparoo

Features W1-W6 and M25 of the inventory[^features]. Batocera starts an
HTTP server on port 1234 at every boot, with a listener and two pool
threads, unauthenticated, on 127.0.0.1 or, with `PublicWebAccess`, on
every interface[^bato-http]. MiSTerStation keeps its routes and answers
and follows the owner's decisions[^decisions]: off by default, local
only by default, a token to open it to the network, destructive
requests as a separate opt-in. On a Batocera installation (decision of
2026-11-11) it is on by default, on 127.0.0.1, and clients of this
machine get every route as from Batocera's ES, the destructive ones
included: Batocera's own services rely on it (see "Batocera's services"
below).

## Batocera's services

What Batocera 43.1 calls on `localhost:1234` / `127.0.0.1:1234` (found
on the owner's cabinet, `/usr/bin` and `/etc/init.d`):

| Caller | Routes | Purpose |
|---|---|---|
| `/etc/init.d/S31emulationstation suspend` | `GET /quit` | quit the frontend, the launcher then waits for `resume` |
| `batocera-shutdown` (power button, fake suspend) | `GET /runningGame` (`201`: no game), `GET /quit?confirm=menu` | the QUIT menu when no game runs |
| `batocera-switch-screen-checker` (screen hotplug) | `GET /isIdle` (waits for the server), `GET /quit` | restart on the other screen |
| control center (`batocera-controlcenter`, `controlcenter.xml`) | `GET /controlcenter`, `GET /runningGame` (and its media URLs), `GET /emukill` | game tab, marquee, manual, "Kill it!" |
| `batocera-storage-manager` | `GET /isIdle`, `GET /reloadgames`, `POST /notify`, `POST /storage/event` | drives merged or ejected |
| `batocera-pacman-batoexec` | `POST /addgames/{s}`, `POST /removegames/{s}` | packages adding or removing games |
| `batocera-es-web-notifier` | `GET /runningGame` every second while a websocket client is connected | the running game to web clients |
| `batocera-backglass-window` | `GET /systems/{s}`, `/systems/{s}/games`, `/systems/{s}/games/{id}` and media | backglass |
| NFC scripts (`on-nfc-connect`), `batocera-test` | `GET /runningGame`, `POST /launch` | launch from a tag |

All are served (`/storage/event` on a Batocera installation only, see
the [installation notes](batocera-installation.md), "Storage
requests"). Batocera 43.1's `isAllowed` serves every
route to `127.0.0.1` and, with `PublicWebAccess`, to anyone, without a
token; it listens on `127.0.0.1:1234` unless `PublicWebAccess` is on
(`0.0.0.0`), from `main` after the systems are loaded and the views
preloaded[^bato-http], where `services::start` runs too.

## Module mapping

| Batocera | MiSTerStation |
|---|---|
| `HttpServerThread` (cpp-httplib) | `src/app/services/http_server.rs` (server and minimal client), `src/app/services/mod.rs` (start, stop, settings, running game) |
| `HttpServerThread::run` routes, `HttpApi` | `src/app/services/http_api.rs` |
| RapidJSON `PrettyWriter` | `src/app/services/json.rs` (compact writer); reading through `scrapers::rapid_json` |
| (none) | `src/app/services/http_web.rs`, `http_web/home.rs`: the routes of our web page |
| `resources/services/index.html`, `main.css` | `resources/services/index.html`, `main.css`, `app.js` (rewritten; without them a built-in page titled `MiSTerStation services`, Batocera's names EmulationStation) |
| ENABLE PUBLIC WEB API ACCESS (`GuiMenu`) | `src/app/services/menu.rs`, through `menu_stubs::web_api_rows`; WEB PAGE ADDRESS (added) with `src/app/guis/gui_qr_code.rs` |
| `ZaparooSupport`, the game menu's ZAPAROO group | `src/app/zaparoo.rs` |

## Settings

| Key | Default | Meaning |
|---|---|---|
| `WebApi` | on on a Batocera installation, off elsewhere | The server runs (added; Batocera always runs it) |
| `PublicWebAccess` | off | Batocera's key: listen on `0.0.0.0` instead of `127.0.0.1`; ignored (with a log) while `WebApiToken` is empty or shorter than 12 characters |
| `WebApiToken` | empty | What network clients must send |
| `WebApiDestructive` | off | `/quit`, `/restart`, `/removegames` allowed |

The keys are read with `settings::get_*_or` and written only when they
differ from their default (`WebApi`'s is the installation's,
`settings::added_default`): `es_settings.cfg` holds them only when
changed, and on a Batocera installation a user who turns the API off has
`WebApi` `false` saved.

OTHER SETTINGS > TOOLS shows ENABLE WEB API, ENABLE PUBLIC WEB API ACCESS
(Batocera's label and description, "Allow public web access API using
http://<host name>:1234"[^bato-menu]), WEB API TOKEN and ALLOW
DESTRUCTIVE WEB API REQUESTS (WEB API TOKEN is masked in its row and typed in a password entry; it is shown once in clear when it is made up). Turning public access on without a token,
or with one shorter than 12 characters (guessed online), makes one up (16 characters without `l`, `o`, `0`, `1`, in groups of
four: 80 bits from `ring`'s system random) and shows it in a message
box. Batocera asks for a reboot; here the menu applies the change when
it closes (`services::apply_settings`: the server is started, stopped or
restarted).

WEB PAGE ADDRESS (added) shows the page's address and its QR code (the
code of the [RomM](batocera-romm.md) pairing). The token is not in the
code: the page asks for it. While the page is not open to the network,
the row says what to turn on.

## Access

* Requests from a loopback address are served without a token
  (Batocera's rule; Zaparoo and local scripts rely on it).
* Requests from the network: refused (`403`) unless public access is on;
  then they need the token as `Authorization: Bearer <token>`, a
  `token=<token>` query parameter (the answer then sets an `HttpOnly`,
  `SameSite=Strict` cookie, so the web page opened as
  `http://host:1234/?token=...` works without code of its own), or that
  cookie. Otherwise `401`, after which the server waits 1 s before
  serving anyone (one thread: about one guess a second). Tokens are
  compared in constant time.
* A browser opening the page without the token (`GET /` or `/index.html`
  accepting `text/html`) gets the same `401` with a form asking for it.
  The page takes the token out of the address. `POST /web/logout` forgets
  the cookie, which lasts as long as the browser's session, or 30 days
  (`stay=1`, sent with the token) when STAY SIGNED IN FOR 30 DAYS is ticked
  in the form. It is unticked by default; the page opened by the QR code
  has the session's cookie. A new token signs every browser out.
* The page is sent with a `Content-Security-Policy` (nothing but this
  server, never in another site's frame), and every file with
  `X-Content-Type-Options: nosniff`; an SVG opened alone runs no script.
* Clients on this machine are trusted, as in Batocera: on a multi-user
  desktop any local user drives the frontend (a documented limit).
* A browser request carrying an `Origin` that is not the server (another
  site's page posting to `localhost:1234`) is refused, and so is a local
  request whose `Host` is not `localhost`, a loopback address or the
  machine's host name (DNS rebinding). Other clients (Zaparoo, scripts)
  send no `Origin` and name `localhost` or `127.0.0.1`.
* Without an `Origin` (a browser loading `<img
  src="http://localhost:1234/emukill">` from any page, which fires the GET
  routes with side effects: `/emukill`, `/reloadgames`, `/quit?confirm=...`,
  and on a Batocera installation `/quit` and `/restart`), a request is
  refused (`403`) when `Sec-Fetch-Site` is `cross-site` or `same-site`,
  or its `Referer` names another server. A page of the server, a bookmark
  or a typed address send `same-origin` or `none`; scripts send neither
  header. Security fix, not in Batocera (whose answer to such an `<img>`
  is to run the route).
* On a Batocera installation, clients of this machine get the
  destructive routes without the opt-in (`ApiConfig::local_destructive`),
  as from Batocera's ES; network clients still need it.
* Destructive routes answer `403` unless `WebApiDestructive` is on; the
  text names the menu holding ALLOW DESTRUCTIVE WEB API REQUESTS: SYSTEM
  SETTINGS > FRONTEND DEVELOPER OPTIONS on a Batocera installation (its
  menu has no OTHER SETTINGS), OTHER SETTINGS elsewhere.
  `/quit?confirm=menu` opens the QUIT menu on screen, so it is not
  destructive.
  `/emukill` ends a game like the user's own exit key and is allowed
  (Zaparoo needs it).

## Routes

Same paths, methods, bodies and status codes as Batocera[^bato-http]
unless stated.

| Route | Where it runs | Notes |
|---|---|---|
| `GET /` | server thread | `302` to `/index.html` |
| `GET /index.html`, `/favicon.png`, `/{path}`, `/resources/{path}` | server thread, file streamed | `..`, empty and `.` segments refused (Batocera read any file through `/resources/../`); `/favicon.png` is `:/window_icon_256.png`, MiSTerStation's icon |
| `GET /caps` | server thread | `{"Version": "<version>", "SortName": true, "GameSelectedOnLaunch": true}` (the sort name exists here; `/launch` fires `game-selected`, upstream c0b74d4c[^upstream]) |
| `GET /systems`, `/systems/{s}` | UI thread | see JSON below |
| `GET /systems/{s}/logo` | UI thread finds the theme's `system` `logo` image, server thread sends it | |
| `GET /systems/{s}/games` | UI thread, in parts | chunked answer, about 32 KB per part |
| `GET /systems/{s}/games/{id}` (`?localpaths=true`) | UI thread | |
| `POST /systems/{s}/games/{id}` | UI thread | metadata as JSON strings; `scraperId` is the `id` key; media paths are not taken |
| `GET /systems/{s}/games/{id}/media/{type}` | UI thread finds the path, server thread sends the file | `404` when missing (Batocera answered an empty `200`) or when the file is not a media of that type by its extension (video: mp4, m4v, avi, mkv, webm, mov, mpg, mpeg, ogv, wmv, flv; manual, magazine, map: pdf, cbz and images; others: jpg, jpeg, png, gif, webp, svg, bmp) |
| `POST /systems/{s}/games/{id}/media/{type}` | UI thread chooses the file (`Scraper::getSaveAsPath`), server thread streams the body to `<file>.tmp` and renames it, UI thread records it | `Content-Type` required; Batocera's extension rules (video: mp4, avi, mkv, webm; manual, magazine: pdf, cbz; map: images, pdf, cbz; others: jpg, png, gif) |
| `GET /runningGame` | server thread | the game JSON with its `ETag`, or `201` `{"msg":"NO GAME RUNNING"}` |
| `GET /runningGame/savestates` | server thread, `ETag` | the running game's states, see [below](#the-running-games-save-states-and-achievements); `[]` without a game or states |
| `POST /runningGame/savestates/load` | server thread | text body: a state's `id`; the game is ended and launched again from it: `200` `{"msg":"OK"}`, `404` `{"msg":"NO SUCH STATE"}`, `409` on a MiSTer core that cannot |
| `GET /runningGame/achievements`, `/runningGame/achievements/summary` | server thread, `ETag` | the account's progress on the running game: a JSON array, and `40% (4 of 10)` in plain text; `[]` and an empty text without any |
| `GET /music`, `/music/queue`, `/music/sources`, `/music/playlists`; `POST /music/toggle`, `/next`, `/previous`, `/skipto`, `/source`, `/playlist`, `/volume`, `/ingamevolume`, `/ingames` | UI thread; `/music/playlists` asks the service from the server thread; server thread during a game | the menu music and its sources, `ETag` on `/music` and `/music/queue`; no token nor stream address in the answers; `GET /music/cover` is a `404`; see the [music sources](batocera-music-sources.md) |
| `GET /isIdle` | UI thread (scraper, hasher, MiSTer updater) | `[ true ]` `200` or `[ false ]` `201` |
| `GET /reloadgames` | posted | `GuiMenu::updateGameLists(false)`: every game reloaded with Batocera's pre-gamelists hook, the gamelist settings kept |
| `GET /romm_sync` | the request's thread | starts a synchronization of the [RomM](batocera-romm.md) library (`?full=1`: all of it): 200, 409 when one runs, 503 when no server is paired. It says nothing of the server |
| `POST /messagebox`, `/notify` | posted / `UiThread::display_notification_message` | |
| `POST /launch` | UI thread finds the game (full path or path, game systems only), the launch is deferred until after the answer and fires `game-selected` first (system, path, name, as the game list does: upstream c0b74d4c[^upstream]) | `404` when not found (Batocera answered `200`); a trailing newline is ignored; the games of a system that is also a group are found (upstream d1483762), by the web page's search too |
| `POST /input` | UI thread | a press and release of the keyboard configuration's input |
| `GET /emukill` | server thread | MiSTer: `load_core menu.rbf` unless `/tmp/CORENAME` is `MENU`; on a Batocera installation Batocera's `batocera-es-swissknife --emukill` (the emulator asked to exit through `hotkeygen`, so it saves, then killed after 5 s), answered once it is done, and when it finds no `emulatorlauncher` (exit code 21) the game's processes are ended as elsewhere: `SIGTERM` to the game's shell and the processes descending from it, while a game runs |
| `GET /quit`, `/restart` | posted | `quitES(QUIT)`, `quitES(REBOOT)`; destructive |
| `GET /quit?confirm=switchscreen` | posted | Batocera's build only (`#if BATOCERA`), served everywhere: "DO YOU WANT TO SWITCH THE SCREEN ?", YES quits; not destructive (asked on screen) |
| `GET /quit?confirm=menu` | posted | the main menu's QUIT menu (`gui_menu::open_quit_menu`, Batocera's `openQuitMenu_static`, which it ran on the HTTP thread) |
| `POST /addgames/{s}` | UI thread | `<game>` entries of a partial gamelist: existing games updated, new files (existing on disk, valid extension) added with their folders, the gamelist written, the list told; `204` when none. A system that is not loaded (an empty one, say) is loaded from `es_systems.cfg` for the request, as Batocera's `loadSystem(name, false)` (`SystemData::load_system_named`, the start-up parsing): named without case, the `es_systems_*.cfg` overlays applied, its folder scanned and gamelist read, no theme loaded; the games written, it answers `201` "201 Game added. System not updated" and the game lists are reloaded (`GuiMenu::updateGameLists(false)`, posted). `404` when no file names the system, or it has no path or extension |
| `POST /removegames/{s}` | UI thread | the game menu's DELETE GAME for each entry, recovery entry removed; destructive |
| `POST /storage/event` | posted (`guis::storage_requests::on_event`, Batocera's `Window::processStorageRequest`) | on a Batocera installation only, from `batocera-storage-manager`: `REQUEST_MERGE` / `REQUEST_FORMAT` lines queued as Batocera's GAME DRIVE DETECTED / NEW DRIVE DETECTED boxes, whose answers run the script ([installation notes](batocera-installation.md), "Storage requests"); `200` "OK", `400` "400 bad request - body is missing", both in plain text as Batocera's; a trailing newline is ignored. Elsewhere `404`: on MiSTer the mount table and the block uevents are watched natively and the same boxes shown ([game drives](mister-game-drives.md)) |

Batocera's server has no route reporting the storage requests' state
(its `isProcessing` is private to `Window::processStorageRequest`, and
`/isIdle` looks at the running game, scraper, content installer, hasher
and updater only); none is added.

### The running game's save states and achievements

Upstream 292e9dcf, fbea5d9e, e90d184e, 95ece2a6 and 35402df4[^upstream]
(`services::running_game`; `/music*` of the same commits is in the
[music sources](batocera-music-sources.md), `/controlcenter` in the
[control center](batocera-control-center.md)).

* **While a game runs the UI thread waits for it** and the library is
  its own. `on_game_start` therefore copies what the routes need (the
  save-state layouts, emulator and core, the account and the game's
  `cheevosId`), only while the API is served; nothing is listed or asked
  of the network then.
* **States**: `[{"id": <slot>, "title": "SLOT 2" or "AUTO SAVE",
  "subtitle": <local date>, "image": <screenshot's path>}]`, the newest
  first, the folders listed at each request (a state saved a moment ago
  is there). States of another emulator or core than the one running are
  left out (35402df4). None while hardcore achievements are on, which
  forbid loading a state.
* **Loading one**: the state is noted, the game ended as `/emukill`
  does, and `launch_game`, once the game has ended and its states were
  renumbered, launches it again from the state with the same date, else
  the same file, else the same slot. Not in Batocera: a game that takes
  more than a minute to end is not launched again (a request that ended
  nothing must not restart the game hours later).
* **On a MiSTer** the states are those Main_MiSTer keeps for the core
  (no screenshot: `image` is empty). Loading one loads the menu core,
  then the game's core again, whose load-state shortcut is typed once it
  runs, as from the save-state manager
  ([notes](batocera-save-states-viewers.md)): several seconds, and only
  for the cores with a known shortcut (`launcher::state_load_keys`).
  With another core the states are listed and loading answers `409`
  `{"msg":"THIS CORE CANNOT LOAD A STATE ON LAUNCH"}`: ending the game to
  start it from its beginning would lose the player's progress. A game
  loaded directly (`.mra`) has no states.
* **Achievements**: `[{"id", "title", "subtitle": "5 Points - <what to
  do>", "image": <badge's URL, locked or not>}]`, the earned ones first;
  in hardcore mode a softcore unlock is not one. The summary ends with
  ` - HARDCORE MODE` there. RetroAchievements must be on for the game,
  with a user name and the [web API key](batocera-retroachievements.md).
  On a MiSTer this is the account's progress on the site: a core earns
  achievements only with a Main_MiSTer supporting them, and hardcore
  mode forbids the states only with such a Main.
* The site is asked at most once a minute and **only when a client asks**
  for one of these routes, on a short-lived thread the request waits for
  3 s at most: a slow site never blocks `/emukill`, and the answer comes
  with the next request. Without a network address nothing is asked; a
  failed request keeps the last list.
* **`ETag`**: a client sending it back in `If-None-Match` gets `304`
  without a body while the content is the same.
* Access: the rules of every route ([Access](#access)). Loading a state
  is not one of the destructive requests: it ends a game, as `/emukill`
  does.

### JSON

* System: `name`, `fullname`, `hardwareType`, `manufacturer`,
  `releaseYear` (when known), `theme`, `extensions`, `visible`, `group`
  (when set), `collection`, `gamesystem`, `groupsystem`, `totalGames`,
  `visibleGames`, `favoriteGames`, `playedGames`, `hiddenGames`,
  `mostPlayedGame`, `logo` (API URL, or the theme path with
  `localpaths=true`). The system data come from
  `get_system_metadata_or_default`[^bato-api].
* Game: `id`, `path`, `name`, `systemName`, then every metadata key with
  a non-empty value (ES's keys, then Batocera's), `id` written as
  `scraperId`; media keys as `/systems/{s}/games/{id}/media/{key}` unless
  `localpaths=true`.
* Batocera quirk kept: `visible`, `collection`, `gamesystem` and
  `groupsystem` are the strings `"true"` / `"false"` (pages compare
  strings).
* Output is compact rather than pretty-printed (about a third smaller).
* Game ids are Batocera's, the MD5 of the path in hex, stable across
  restarts. A lookup hashes the system's paths until it finds the game
  (16-byte comparisons, no string per game).

## The server

* One thread, `es-webapi`, started by `services::start` (`WebApi` on) or
  the menu, ended by `services::stop`. It blocks in `accept`; each
  connection carries one request (`Connection: close`: one thread cannot
  hold browsers' idle keep-alive connections without starving others).
* Limits: 16 KB request head (`431`), bodies only with
  `Content-Length` (`411` for chunked uploads), `Expect: 100-continue`
  answered when the body is read, 1 MB text bodies, 8 MB partial
  gamelists, 1 GB media streamed to disk (`413` above), 5 s read and
  10 s write timeouts, the whole head within 10 s (`408`) and a body
  at 64 KB/s at least (plus 10 s), so a client trickling bytes
  (slowloris) holds the thread a bounded time, a refused body up to
  1 MB drained so the client reads the answer.
* `stop` sets a flag, `shutdown(2)`s the listening socket through a
  descriptor of its own (`dup`: the thread may have closed its own
  already, and its number may be another socket's) to wake `accept`,
  and the connection being served, and joins the thread.
* UI thread calls (`http_api::on_ui`) post a function with
  `UiThread::post`[^notifications] and wait up to 10 s, in 100 ms steps that check the
  stop flag. A function given up on before it started never runs (an
  atomic state `pending` / `taken` / `cancelled`), so a `503` is never
  followed by the action. While a game runs (`services::on_game_start` /
  `on_game_end`) they answer `503` with `Retry-After: 5` at once: the UI
  thread waits for the game. Batocera reads the library from its HTTP
  threads while the UI thread changes it (a data race).

## The web page

Our own design and code (`index.html`, `main.css`, `app.js`: about 50 KB,
no library, English as Batocera's page[^bato-page], whose systems, games,
Play, Reload, Exit and Stop are kept). It offers what Degauss's Web
Access offers[^degauss-web], re-implemented from its public documentation
only (Degauss is under the PolyForm Noncommercial license: none of its
code, texts, images or design was used or looked at).

* Texts of the library go in as text, never as HTML, and the page asks
  nothing of another server (both checked by a test). The badges of
  RetroAchievements and the covers of the network music, on other
  servers, are not shown.
* Usable on a phone and with a keyboard: every action is a button, a
  link or a field; the arrows move in the lists, and drive the TV in
  Remote.
* It asks again only what changes on the screen shown (the running game
  and the music every 5 s, the scraper every 4 s), and only while the
  page is seen. When MiSTerStation stops answering it says so and looks
  every 5 s for its return; no action is ever sent twice.
* While a game runs, the library waits (`503`), and Playing shows the
  game, its save states and achievements.

### Its routes

Added, not Batocera's; under the access rules of every route. Those that
change something are `POST`, with bodies of 16 KB at most (512 KB for the
home; `413` above).

| Route | Notes |
|---|---|
| `GET /web/state` | version, game running, what the UI mode allows, the scraper's progress |
| `GET /web/games` | a list in pages (60 rows, 200 at most) with its total, its letters and the folders above. `system`, `folder` (an id), `search`, `genre`, `developer`, `publisher`, `lang`, `region`, `year` (`1991`, `1990s`), `players` (`2`, `2+`), `favorites=1`, `played=yes` or `no`, `hidden=1`, `sort` (`name`, `lastplayed`, `playcount`, `rating`, `releasedate`), `order=desc`, `offset`, `limit` |
| `GET /web/random` | one game of the same query |
| `GET /web/facets` | the values of each filter, with their number of games |
| `GET`, `POST /web/collections`; `POST /web/collections/entry`, `/delete` | the custom collections; a game added or taken out (`favorites` too); deleting one is destructive |
| `GET`, `POST /web/home` | the [personal home](degauss-navigation-features.md), whole, with a `revision`: `409` when it changed since it was read |
| `GET`, `POST /web/cores` | a game's core version on a MiSTer |
| `POST /web/scraper`, `/web/scraper/stop` | the scraper of the TV's settings, on systems or one game |
| `POST /web/screensaver`, `/web/logout` | |

* Kiosk and Kid modes hold for these routes: a hidden game is not
  listed, and what the mode takes off the menus answers `403` (favorites
  stay in Kiosk, as on the TV). Batocera's routes keep their answers in
  every mode.
* Folders and games are named by their ids, never by a path; the name of
  a collection or folder is cleaned as the menus do.

### Compared with Degauss

| Degauss's web feature | Here |
|---|---|
| Systems, folders, zip contents, breadcrumbs, artwork | added (systems and artwork existed) |
| Five views of the lists | added, kept by the browser; the TV's are not changed |
| Search, filters, order, pages, letters | added |
| Random game or favorite, within the filters | added |
| Game information, description | added |
| Last played, favorites | added; one list of favorites, no favorites folders (ours are ES's) |
| Collections | added: custom collections. Saving a search as a collection stays on the TV (dynamic collections) |
| Personal home: folders, order, hiding, three levels | added |
| Artwork upload, checked, 16 MB | the route existed, for more media (video, manual); the page added. The server checks the type and stops at 1 GB, the page at 16 MB for pictures; a picture is not decoded before it is saved |
| Scraper: start, missing only, progress, stop | added. Choosing among matches, sources and accounts stays on the TV |
| Core choice per game | added: the version of a game's core. The system's stays on the TV |
| Remote control, attract mode | the route existed; the page and the screensaver added |
| Launch | existed. Beyond Degauss, the page works while a game runs: stop it, load a save state, achievements |
| Reconnection, no command sent twice, edit conflicts | added |
| Kiosk restrictions | added for the new routes |
| QR code, sign in, sign out | added |
| CRT image effect | added, a choice of the browser |
| Session of 30 days | added: a box to tick when signing in, off by default |
| HTTPS | left out: owner's decision (a certificate every browser warns about) |
| Settings, themes and their editor, layouts, controllers, INI profile, scripts, core updates and catalogue | left out: owner's decision, they open the machine's settings to the network. On the TV |
| Pictures for systems and folders | left out: they come from the theme |
| Artwork pack matching | left out: on the TV |
| Discover with AI | left out: paid services outside, no counterpart here |
| Versioned API with OpenAPI, events | left out: Batocera's API is the one clients know |

Degauss does not upload, rename or delete ROMs from its page; neither
does ours (Batocera's `/removegames` stays destructive).

## Zaparoo (W6)

What Batocera offers[^bato-zaparoo][^bato-game-options]: when Zaparoo
Core answers on `http://127.0.0.1:7497/health`, the game menu has a
ZAPAROO group with WRITE AN NFC TAG FOR THIS GAME. The explanation box
("IN ORDER TO WRITE THE LAUNCH COMMAND FOR ...", WRITE / CANCEL) leads
to a busy popup ("PLACE A TAG ON THE WRITER...") while the game's full
path is sent with the JSON-RPC method `readers.write` to `/api/v0.1`,
then "THE TAG WAS WRITTEN SUCCESSFULLY" or "AN ERROR OCCURRED". The write
runs on the shared `GuiLoading` worker, with a 60 s timeout (Zaparoo
answers once the tag is written or its reader gives up).

Launching from a tag is Zaparoo Core's own work:

* On MiSTer, Zaparoo uses its MiSTer platform: an MGL and `load_core`
  through `/dev/MiSTer_cmd`, the path MiSTerStation's launches take, so
  the paths written on tags (the ROM's full path) launch the same core
  and slot. MiSTerStation sees the core start like one loaded from
  Main's menu (`FbOwner::poll` reports `CoreRunning`).
* On a PC or a Raspberry Pi, Zaparoo's EmulationStation platforms drive
  the frontend through Batocera's web API on `localhost:1234`[^zaparoo-esapi]:
  `POST /launch` (text body), `GET /runningGame` (`201` with
  `NO GAME RUNNING`, else the game with `id`, `path`, `name`,
  `systemName`...), `GET /emukill`, `POST /notify`. MiSTerStation
  answers them the same way, without a token for local clients: turning
  the web API on is all Zaparoo needs.

Batocera bugs fixed: the path was put in the JSON-RPC request unescaped;
a JSON-RPC error was reported as a success; the health check accepted
only the old plain `OK` (current Zaparoo answers
`{"status":"ok","state":"ready"}`[^zaparoo-api]); the entry was shown for
folders; the result boxes had no icon (Batocera passes its information
and error icons).

### Batocera's own NFC service

Without Zaparoo, Batocera's game menu offers the same entry under an NFC
group when its own service runs[^bato-game-options]: `batocera-nfc`
installed (`isScriptingSupported(NFC)`) and its reader ready
(`/var/run/batocera-nfc.running`, which the `simple_nfc` service of
BATOCERA SERVICES creates while a PN532 reader is open). The write is
`batocera-nfc --write <path>` (the path quoted for the shell, Batocera
put it in double quotes), which waits up to 30 s for a tag; the
service's `on-nfc-connect` scripts launch the game when the tag is read
(through `/launch`). On a Batocera installation only
(`zaparoo::tag_writer`); two `stat`s when the game menu opens.

## Batocera bugs fixed

* NFC tag writing (`ApiSystem::nfc_write`): the game's path went into
  `batocera-nfc --write "<path>"` between double quotes, so `$()`,
  backquotes or a `"` in a file name ran or broke the command; it is
  quoted for the shell (`api_system::shell_quote`).
* `/resources/../anything` read any file (path traversal).
* `/systems/{s}/games/{id}/media/{type}` sent any file a media path
  named (a gamelist posted to `/addgames` could name `/etc/shadow` or
  `batocera.conf`): only files with a media extension of that type are
  sent.
* Any token was accepted, and wrong ones could be tried as fast as the
  server answered (public access): 12 characters at least, 1 s wait
  after a `401`.
* Posting unchanged metadata answered `404 game not found`.
* A media `Content-Type` with parameters (`image/png; charset=...`) made
  the extension `.png; charset=...`.
* `theme` was written twice in a system's JSON.
* The web page built HTML from game names and descriptions (HTML
  injection).
* The library was read from the HTTP threads while the UI thread
  changed it.
* `/addgames` on a system that was not loaded answered "OK" with its
  `201` (the answer text was replaced after being set); it answers
  "201 Game added. System not updated".
* `/quit?confirm=menu` opened the QUIT menu from the HTTP thread; it is
  posted to the UI thread.
* Zaparoo: see above.
* `/emukill` (port's first version, quality review L8): `SIGTERM` went
  to every process descending from MiSTerStation, the hasher's `7zr`,
  installer and update scripts included. The game command now runs
  through `platform::run_game_command` (the `system()` semantics: same
  wait status, `SIGINT` and `SIGQUIT` ignored by the frontend while it
  runs), which records the game's shell; `/emukill` signals that shell
  and its descendants only. The game keeps the terminal's process group
  (a new group would stop a launcher reading the terminal, RetroPie's
  `runcommand` menu). A process the game detached from its shell
  (reparented to init) is not reached, as before.

## Cost

| State | Cost |
|---|---|
| `WebApi` off (default) | `services::start` reads one setting; nothing else exists. `on_game_start` / `on_game_end`: one atomic load each |
| On, idle | one thread blocked in `accept` (stack reserved, a few KB touched), one socket, the UI thread's queue (`ui_thread`, also used by other features). No timer, no polling |
| On a Batocera installation (on at boot) | the idle cost above from the start, estimated (to measure on the cabinet, a Pi 4): Rust's default 2 MB thread stack reserved as virtual memory with 8 to 16 KB resident (the pages `accept` and the thread start touch), one kernel task (8 KB kernel stack on 32-bit ARM, 16 KB on arm64), one listening socket; zero CPU and zero wake-ups while no client connects. Batocera's own server costs more: a listener and two pool threads. Each Batocera service call is one connection served in well under a millisecond, except `/emukill` (the script) |
| A game launched while on | the running game's JSON and the copy above (a few KB, freed when it ends) |
| `/runningGame/savestates` | the layouts' folders listed and one `stat` per state of the system or core, on the server thread, per request |
| Per request | one request head buffer (at most 16 KB), the answer; library routes: one posted function (or one per 32 KB part of a game list) |
| Game list of 5000 games | about 160 parts of 32 KB; never the whole document in memory (Batocera builds it in one string) |
| The web page's lists | the games looked at on the UI thread in steps of 4 ms at most, sorted on the server's thread; nothing kept between two requests |
| The web page open | the requests above; hidden or closed, none |
| `/addgames` on a system not loaded | `es_systems.cfg` and its overlays parsed once (the start-up parsing, `SystemData::load_system_named`), the folder scanned, the gamelist read; no theme loaded (Batocera's `withTheme` off; the port's first version parsed the system's theme, tens of ms of SD card reads with a full theme, for a system destroyed at the end of the request) |
| Zaparoo, not running | nothing at startup; one refused connection to 127.0.0.1 when the game menu opens (tens of microseconds) |
| Zaparoo, running | one `/health` exchange when the game menu opens (at most 100 ms), none once it answered |
| Binary (armv7 release, DE10-Nano build) | +110 KB (10 209 408 to 10 320 240 bytes, stripped; text +109.6 KB), measured on 2026-11-02. The UI-thread wait is type-erased (one copy of the channel code): the first version, generic, cost +185 KB |

Estimates to confirm on the DE10-Nano: a game id lookup hashes about one
path per microsecond, so 5000 games take about 5 ms on the UI thread in
the worst case; a 32 KB part of the game list about 1 to 2 ms.

## Integration (files owned by others)

All done: `es_main.rs` calls `services::start()` before the main loop and
`services::stop()` right after it; `FileData::launch_game` calls
`services::on_game_start`, `services::on_game_end` and, last,
`services::restart_game`;
`gui_game_options.rs` adds `zaparoo::add_game_menu_entries` after the
GAME group. `gui_menu::open_quit_menu` is public for `/quit?confirm=menu`.

## Verification

Unit tests, all on 127.0.0.1 with ephemeral ports (no external network):

* `services::running_game::tests`: a MiSTer core's states (one saved
  while the game runs), a launch from one, a core that cannot load one, a
  restart given up on, the state found after a renumbering, the progress
  asked once a minute, hardcore mode, the site down.
* `services::http_server::tests`: head parsing (`400`, `411`, `431`),
  percent decoding, loopback detection, bodies, refused bodies drained,
  chunked answers and their interruption, files, `100-continue`,
  stopping with a stalled client, answer parsing.
* `services::http_api::tests`: access rules (token by header, cookie,
  query), origins and hosts, every route through the server with the
  test thread as UI thread (library JSON, parts of a 400-game list,
  running game and `503`s, launch, notify, message box, input, reload,
  destructive opt-in, quit, the QUIT menu and reboot, metadata and media
  writes, add games (also to a system loaded from `es_systems.cfg` and
  its overlay for the request) and remove games, files and path
  traversal, storage events on a Batocera installation only), and a UI
  function given
  up on never running.
* `services::http_web::tests`: lists, folders, paging, filters, orders,
  letters, random, the UI modes, collections, the personal home (a
  conflict, invalid ones), the scraper, the destructive opt-in, size
  limits, ids that are paths, other sites. The page itself was driven in
  a headless browser against fake answers, not on a MiSTer.
* `services::tests`: settings, start and stop by the settings, free when
  off, the menu rows and the token made up.
* `zaparoo::tests`: health answers, probing a fake Zaparoo, escaping,
  writes (success, JSON-RPC error, unreachable), the game menu entry.

[^features]: Inventory of Batocera EmulationStation features
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^notifications]: Batocera notifications, busy popup, UI-thread queue and splash screens
[^bato-http]: Batocera HttpServerThread.cpp
[^bato-api]: Batocera HttpApi.cpp
[^bato-page]: Batocera resources/services/index.html
[^bato-menu]: Batocera GuiMenu.cpp
[^bato-zaparoo]: Batocera ZaparooSupport.cpp
[^bato-game-options]: Batocera GuiGameOptions.cpp
[^zaparoo-esapi]: Zaparoo Core EmulationStation API client
[^zaparoo-api]: Zaparoo Core API server
[^upstream]: Batocera upstream review, December 2026
[^degauss-web]: Degauss, Web Access (v1.3.5)
