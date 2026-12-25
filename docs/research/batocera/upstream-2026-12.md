---
type: Reference
title: "Batocera upstream review, December 2026"
description: "The 234 commits Batocera's EmulationStation gained after 703116c6 (to 2026-12-21), classified, with each missing or partial change's status after the first wave (the small ones done, the larger ones left to later waves), what turned out not to apply and the open questions."
tags: [research, batocera, upstream, review]
status: draft
generated: { by: claude-code/claude-opus-5-6, at: 2026-12-25T09:29:21Z }
sources:
  - { id: batocera-es, resource: https://github.com/batocera-linux/batocera-emulationstation/compare/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52...master, title: "batocera-emulationstation, 703116c6 to master (2026-12-21)" }
  - { id: features, resource: /research/batocera/features.md, title: "Inventory of Batocera EmulationStation features" }
---

# Batocera upstream review, December 2026

MiSTerStation's Batocera reference is batocera-emulationstation
`703116c6` (2026-10-28). On 2026-12-21 upstream `master` was 234 commits
ahead[^batocera-es]. This page records the review of those commits, what
the first wave did with them and what is left. Each change is described
in the porting notes it touched (search them for "upstream" and the
commit). The feature inventory is in [features](features.md)[^features].

## Counts

* 234 commits; 127 are merges or "update po" commits; 107 real ones.
* (a) 19 and (b) 28 add or extend features (17 of the (b) ones follow up
  the control center); (c) 31 fix bugs, 9 of them only refresh data
  files; (d) 29 do not apply.
* Six (c) fixes were already in MiSTerStation: the copy to a free slot
  when only an auto save exists (2434f705, ceaebdfd); a broken
  `es_systems_*.cfg` no longer stopping the others (61077be0); the
  untranslated "up/down" help prompt (db846c47); waking the loop in power
  saver standby (e72516f4) and the web API's quit menu on the UI thread
  (0f19f796); OpenFIRE guns (0cf9e569); CHD hashing for RetroAchievements
  (97d14eb0).
* (d), 29 commits: 10 performance or internals (stb in place of
  FreeImage, glyphs on demand, texture and SVG mutexes, DOM parsing,
  culling: MiSTerStation's own renderer and loaders differ), 9 build or
  CI, 8 Windows or RetroBat only, 1 Android, 1 translation.
* Batocera 44 "Malachite" shipped on 2026-11-17; its changelog and 45's
  list no frontend change the commits do not have.

## Missing or partial changes, and their status

Where: **B** both modes, **ES** ES-replacement mode, **ES-B**
ES-replacement on a Batocera installation (Batocera's scripts or
daemons). Status after the first wave (2026-12-21): **done**, **does
not apply** (why in the next section) or **later wave**.

| Commit(s) | What it does | Size | Where | Status |
|---|---|---|---|---|
| b66145a1 and about 20 follow-ups (292e9dcf, fbea5d9e, c59a023c, e90d184e, c52184b5...) | Control center drawn inside ES (`--controlcenter*`, a `controlcenter` theme element, `/controlcenter`): performance, save states, achievements, monitor, music, equaliser tabs | L | ES-B | done ([control center](../../porting/batocera-control-center.md)), on a Batocera installation only; to check on one |
| 292e9dcf, fbea5d9e, 95ece2a6, e90d184e | Web API routes `/runningGame/savestates[/load]`, `/runningGame/achievements[/summary]`, `/music*`, ETags on polled routes | M | B | done ([web API](../../porting/batocera-web-api.md)); `/music*` with the [music sources](../../porting/batocera-music-sources.md) |
| 7d539f95, cdf3b9ad, 83a6bdfd, 906f42aa, bcf3fd52 | RomM: pairing, catalogue, downloads, collections, play time, save sync, `remote` binding, DOWNLOADED filter | L | B (save sync ES-B) | done, see [RomM](../../porting/batocera-romm.md); not the standalone emulators' save formats (`sigil`), nor the PS3 and Switch add-ons |
| 3370b74c (2026-12-21, after the review) | RomM's `GET /api/roms/media` (after 5.5.2): the sizes of the media, none asked for that the server lost | S | B | done ([RomM](../../porting/batocera-romm.md), "Which media"); the request was there but matched no path; the server's choice of source is followed too |
| d1483762 (after the review) | `POST /launch` finds the games of a system that is also a group | S | B | done ([web API](../../porting/batocera-web-api.md)); the web page's search had the same gap |
| 9e8b4269 (2026-12-20, after the review) | RomM games of several discs: a playlist that is not on the device no longer read, media of the cache kept over the gamelist's | S | B | does not apply in general (the server's games are added after the gamelist); done for PARSE GAMESLISTS ONLY ([RomM](../../porting/batocera-romm.md), "Games of several discs") |
| 95ece2a6, 5891c154, 39ae0fd5 | Music sources (Radio, Plex, Jellyfin, Audius), MUSIC SOURCE, pairing, `audio.stream_in_games`, the cover toast | L | ES-B, native on MiSTer | done ([music sources](../../porting/batocera-music-sources.md)), without the cover in the toast |
| 03b7455a, dcb152c7, df9d7ea1, 3f364cd4, cc7327e3, c61a936c | imagegrid groups (`groupBy`..., `<groupTemplate>`), `lastPlayedDateTime`, collections' manufacturer and hardware type | L | B | done ([rendering notes](../../porting/batocera-theme-rendering.md), "Grid groups"), in the system view's grid too, with cc7327e3's help prompt ([views](../../porting/batocera-views.md), "The system view as a grid or a text list") |
| a6988509 | LIGHTGUNS submenu: per-player gun order, `ID_INPUT_GUN_COLOR` | M | B | done ([input](../../porting/batocera-input.md)), the order given to Main_MiSTer too |
| ed5d79e4 | Sinden ENABLE RECOIL, RECOIL STRENGTH, RAPID FIRE DELAY | S-M | B | done ([input](../../porting/batocera-input.md)) |
| aa9c7d8b | TRACKBALLS AND SPINNERS (`batocera-trackballs-spinners`) | S | ES-B | done |
| 898d007d | LED battery mode, levels, colour presets (with LED MODE and the handhelds' LEDs) | M | ES-B | done, in SYSTEM SETTINGS ([installation notes](../../porting/batocera-installation.md)) |
| c3743ce9 | BATTERY CHARGING (`batocera-battery-charge`) | S | ES-B | done |
| 93fd6a49 | GRAPHICS CARD developer option (`display.gpu`) | S | ES-B | done |
| 4048e8dd | Custom feature `requires="battery"` (and the control center's slider labels) | S | B | done, the slider labels with the [control center](../../porting/batocera-control-center.md) |
| 7f5010e5 | Brightness box, SHOW OVERLAY WHEN BRIGHTNESS CHANGES, the volume box's icon | S-M | ES | done, the control center's part [with it](../../porting/batocera-control-center.md) |
| 9f961039 | Alt+Return toggles the full screen; F9 toggles the frame rate | S | ES | done |
| 8b294705 | The screen reader says switch, slider and option list changes | S | B | done |
| 07e76e75 | Keypad Enter acts as Return unless mapped | S | B | done |
| 44d7861a | `{global:ip}` refreshed on network changes, IPv4 first | S | B | done |
| 2a275584 | No UNLOCK USER INTERFACE MODE under `--force-kiosk` / `--force-kid` | S | B | done |
| c0b74d4c | `game-selected` fired by `/launch`; `/caps` `GameSelectedOnLaunch` | S | B | done |
| 50d04b87 | Leaving the screensaver fires `system-selected` for the carousel's system | S | B | done |
| 48b823f4 | The gamelist written after a single-game scrape | S | B | done |
| 842be0bf | The netplay password masked in the launch log | S | ES | done |
| 96f54613 | Message box buttons that do not fit are stacked | S | B | done |
| d82d8b98 | Decoration sets of the selected system; spacer only with a preview | S | ES-B | done |
| 2d9ba704, ea3601b7 | gamesdb: a name equal to an id takes only that id's flags | S | B | done |
| 1917f6e6, 039a13ec | ArcadeDB: 400 is no match; HTTPS; gzip bodies sent unasked inflated | S | B | done (HTTPS was already in) |
| e0048caf, 8daf3899 | Manual scrape: "Requests limit exceeded" past a 2 s wait, every engine; "FAILED engine : error" | S | B | done (the busy list format does not apply) |
| 35402df4 | Running game's states: cache reset, other emulator's states skipped | S | ES | does not apply (cache) / done (states) |
| 7772b79f, fe03d096, b7f505c5, 22ceb2b2, 4e55f1f8, d9649ec3; 2f0705c2, 580d8758, e9dc3ceb | `gamesdb.xml` flags; `arcaderoms.xml` MAME 0.280 | S | B | done |
| 28f84f44 | 48 kHz output, 1024-frame chunks under PipeWire | S | ES-B | does not apply |
| 8ce4efd7 (unsure) | The default "cartridge" image flashing while a video's image loads | S | B | does not apply |
| c690c327 (unsure) | Wi-Fi list reloaded after connecting a new network | S | ES-B | done, with the saved networks submenu ([installation notes](../../porting/batocera-installation.md)) |

## What did not apply, and why

* **35402df4**: MiSTerStation lists a states folder from the disk each
  time (`file_system_util::get_directory_files` has no cache), so there
  is no cache to reset; the screenshot pattern was already skipped when
  empty. Skipping another emulator's states concerns
  `restartRunningGameAtState` and `/runningGame/savestates`: done with
  the web API routes.
* **28f84f44**: Batocera opens SDL_mixer at 48 kHz (44.1 kHz on the
  Pi 4) and with 1024-frame chunks under PipeWire so that a video
  preview's own audio stream does not change the PipeWire quantum under
  the music. MiSTerStation mixes the videos' sound into its single
  output stream (`video::audio_out`), so no second stream ever starts;
  and Batocera keeps 44.1 kHz on the Pi 4, the Batocera board
  MiSTerStation runs on. MiSTer audio is not concerned.
* **8ce4efd7**: Batocera's video component turned its static image's
  fading off, so `ImageComponent` kept drawing the previous texture
  (the default cartridge) while the game's image loaded. MiSTerStation's
  video component leaves its static image's fading on: nothing is drawn
  until the new image is loaded, no flash.
* **c690c327**, on a MiSTer: the Wi-Fi screen rebuilds itself from
  `wpa_supplicant`'s events, so its list follows a new connection
  already. On a Batocera installation it came with the submenu it fixes
  (`openWifiNetworks`), ported since.
* **8daf3899's message format**: Batocera's manual search lists each
  engine in its busy text and shows a failed one as `engine : error`;
  MiSTerStation's busy text says WORKING... and leaves an engine that
  fails among several out (logged), so only the error itself ("Requests
  limit exceeded", in the message box of an engine searched alone)
  applies.
* **039a13ec's gzip**: done, though not checked against the live
  service: ArcadeDB could not be reached from the development machine (a
  filtering DNS). Batocera's request sends no `Accept-Encoding` either
  (`acceptCompressed` off) and its commit inflates the bodies "libcurl
  did not decode (server ignoring Accept-Encoding)", which is the
  condition for doing it; the `flate2` crate was already linked.

## Choices made

* **Alt+Return** reopens the SDL window in the other mode and rebuilds
  the views when the screen size changed, where Batocera changes the
  window's mode in place and relies on its resizable window's
  `SDL_WINDOWEVENT_RESIZED` handling (not ported) to lay the views out
  again: the same result. Only the SDL driver; nothing on MiSTer.
* **Brightness box**: event-driven (the backlight device's uevents),
  where Batocera reads the backlight every 40 ms; nothing opened without
  a backlight or with the option off. It shares one uevent socket with
  the battery indicator and the controllers' batteries (the idle guard
  had counted one more descriptor on a laptop with both).
* **`{global:ip}`**: the network change reports are opened the first
  time a theme binds the value, and the views bind their extras again
  only when the address changed.
* **Manual 429**: the manual flag reaches every engine
  (`ScraperSearchParams::is_manual_scrape`, set by the SCRAPE screen),
  which wires the formerly test-only `with_retry_on_429` (removed); the
  429 handling is shared by ES's and Batocera's request types
  (`scraper::OverQuota`). With a `Retry-After`, the request is now
  retried as without one (up to 4 times), as upstream.
* **Single-game scrape**: the gamelist is written at once, as upstream;
  the recovery journal is no longer written for it.
* **arcaderoms.xml**: Batocera's MAME 0.280 file starts with a UTF-8 BOM;
  the flat reader skips it (as pugixml does) so the file keeps the fast
  path. The table holds about 15 % more sets (61,114).

## Open questions

* The control center on MiSTer: decided by the owner on 2026-12-22, it is
  on a Batocera installation only.
* RomM save sync uses libretro save layouts and is Batocera-only
  upstream: answered by the owner, a Batocera installation only, not
  shown on a MiSTer.
* 2c8be47e (stb in place of FreeImage) also changes the scraper's image
  resizing (`Scraper.cpp`): whether the saved media's format or size
  changed was not checked.
* Batocera's saved Wi-Fi networks submenu, ported, is to be tried on a
  Batocera newer than 43.1.
* ArcadeDB's gzip answers: to check against the live service from a
  network that reaches it.

[^batocera-es]: batocera-emulationstation, 703116c6 to master (2026-12-21)
[^features]: Inventory of Batocera EmulationStation features
