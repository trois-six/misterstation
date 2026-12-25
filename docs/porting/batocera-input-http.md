---
type: Porting Notes
title: "Batocera input helpers and HTTP: long press, on-screen keyboard, HTTP options, web images"
description: "The long-press helper, the on-screen keyboard with its layouts and password entry, the HTTP request options and the web image component, taken from Batocera."
tags: [batocera, input, keyboard, password, http, download, images]
status: draft
sources:
  - { id: bat-msi, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/MultiStateInput.cpp, title: "Batocera MultiStateInput.cpp" }
  - { id: bat-osk, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/guis/GuiTextEditPopupKeyboard.cpp, title: "Batocera GuiTextEditPopupKeyboard.cpp" }
  - { id: bat-button, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/ButtonComponent.cpp, title: "Batocera ButtonComponent.cpp" }
  - { id: bat-hangul, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/utils/StringUtil.cpp, title: "Batocera StringUtil.cpp (Korean input)" }
  - { id: bat-http, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/HttpReq.cpp, title: "Batocera HttpReq.cpp" }
  - { id: bat-webimage, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/WebImageComponent.cpp, title: "Batocera WebImageComponent.cpp" }
  - { id: bat-settings, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiSettings.cpp, title: "Batocera GuiSettings.cpp (password rows)" }
  - { id: bat-scraper-start, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiScraperStart.cpp, title: "Batocera GuiScraperStart.cpp (accounts page)" }
  - { id: bat-tts, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/ComponentList.cpp, title: "Batocera ComponentList.cpp (screen reader of menu rows)" }
  - { id: font, resource: /porting/core-resources.md, title: "Porting notes: core resources (fonts and fallback fonts)" }
---

# Batocera input helpers and HTTP

Four building blocks that ES does not have, re-implemented from Batocera's
behavior. Each is free until it is used.

| Feature | Batocera | Rust |
|---|---|---|
| Long press | `MultiStateInput.cpp`[^bat-msi] | `src/core/multi_state_input.rs` |
| On-screen keyboard | `GuiTextEditPopupKeyboard.cpp`[^bat-osk] | `src/core/guis/gui_text_edit_popup_keyboard.rs`, its tables in `layouts.rs`; `gui_text_edit_popup.rs` chooses the popup |
| HTTP options | `HttpReq.cpp`[^bat-http] | `src/core/http_req.rs` |
| Web image | `WebImageComponent.cpp`[^bat-webimage] | `src/core/components/web_image_component.rs` |

## Long press

`MultiStateInput::new(button)` watches one input name; `"OK"` and `"BACK"`
stand for the confirm and cancel buttons, which follow `InvertButtons`. A
release before 500 ms is a short press; at 500 ms of hold it is a long press,
and the release is then ignored. Any other input disarms the button.
`is_held()`, an addition, lets a view keep its updates coming while the button
is held: with ES's power saver a long press could otherwise wait for the next
wake-up.

## On-screen keyboard

### Which popup opens

Callers build `GuiTextEditPopup`, which holds Batocera's keyboard while
`UseOSK` (ON-SCREEN KEYBOARD, on by default) is on, and ES's popup otherwise.
The keyboard ignores ES's text for the accept button: its OK key is an icon.

### Layout and behavior

* It takes 78 % x 60 % of the screen, or the whole screen at 480 pixels or
  less in either direction: a title, the text field, then 13 x 5 keys.
* The layout follows the language. Batocera has US, French (AZERTY) and Korean;
  the others are [added](#added-layouts). Each has four layers: plain, SHIFT,
  ALT GR, and both.
* Special keys: DEL, OK (a newline icon on the other layers of a multi-line
  text), ALT GR, SHIFT, SPACE, RESET and CANCEL.
* With a pad: L deletes, R types a space, Y toggles SHIFT, X accepts an empty
  text, START accepts, B cancels.
* Moving past an edge wraps to the other side of the row; down from the last
  row goes to the text field, up from there to the keys.
* The keys have Batocera's button look[^bat-button], in a component of their
  own: ES's `ButtonComponent` keeps ES's.
* Korean characters typed one after the other compose into syllables. Batocera
  does it in its `TextEditComponent`[^bat-hangul]; here the keyboard does, and
  ES's component is unchanged.
* The keys' icons are in the bundled icon font.

### Added layouts

They use the same grid, layers and pad buttons; only the tables differ.

| Language | Layout | ALT GR layers |
|---|---|---|
| `de` | German QWERTZ | the German symbols, accented letters, quotes |
| `es` | Spanish (Spain) | the Spanish symbols, accented letters, quotes |
| `it` | Italian | the Italian symbols, accented letters, quotes |
| `pt` | Portuguese (Portugal) | the Portuguese symbols, accented letters, quotes |
| `pt_BR` | Brazilian (ABNT2) | the ABNT2 symbols, accented letters, quotes |
| `ja` | hiragana, katakana on SHIFT, in gojūon order | digits, Latin letters, punctuation, ASCII symbols |

* Latin layouts put the national keyboard's characters at their places. There
  are no dead keys: an accent key types the accent alone, and the accented
  letters are on ALT GR, as on Batocera's layouts. Portugal and Brazil have
  each a table because their punctuation differs.
* Japanese: rows of two groups, so that a gamepad reaches any kana in a few
  moves. The mark key `゛゜` changes the kana before the cursor, as on Japanese
  phones (`か` → `が` → `か`, `は` → `ば` → `ぱ`, `つ` → `っ` → `づ`).
* The kana, and Korean, exist only in the CJK fallback font
  `/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf`[^font]. Without
  it, as on MiSTer's Linux, their keys show the missing-glyph box.

### Password entry

Batocera masks a password in its menu row[^bat-settings] but shows it in clear
in the editor. Here the editor masks it too, in both popups
(`GuiTextEditPopup::with_password(true)`):

* Each character is drawn as a dot. The one just typed shows in clear for 1 s,
  so that a user with a pad can check it. The value stored is unchanged.
* It is used for the accounts' passwords, secrets and API keys, the web API
  token, the Wi-Fi keys and the passwords of the MiSTer's system pages. User
  names, network names and Bluetooth PIN codes, which are compared with what
  the other device shows, are not masked.
* The screen reader says "password" for a masked row, where Batocera reads the
  stars one by one[^bat-tts]. It still says the keys as the cursor reaches
  them, which is how a blind user types.
* The SCRAPER menu has IGDB's client id and secret as Batocera's ACCOUNTS
  page[^bat-scraper-start], and rows for the user's own HfsDB account, where
  Batocera builds a developer login in.

### Cost

About 55 keys built when a text is edited, dropped when it is closed. The
tables are static, about 2 KiB per layout.

## HTTP request options

`HttpReq::new` keeps ES's behavior exactly: any status is a success, there is
no user agent, and the connection timeout is 300 s. `HttpReq::with_options`
adds Batocera's options:

| Option | Behavior |
|---|---|
| `output_filename` | the body goes to `<file>.tmp` through a 64 KiB buffer, is synced, then renamed on a 2xx answer; on any failure the `.tmp` is removed and the existing file is untouched |
| `data_to_post` | a POST with this body, form-encoded unless a header says otherwise |
| `custom_headers` | `"Name: value"` lines |
| `user_agent` | Batocera's Firefox user agent by default |
| `connect_timeout` | 10 s |
| `max_content_size` | added: the largest body kept in memory, 32 MiB |
| `max_file_size` | added: the largest body written to a file, 4 GiB - 1 (1 GiB for the scrapers' videos and documents, 32 MiB for a cached web image) |
| `create_parent_directories` | added: creates the file's folders on the request's thread |

* Statuses, as in Batocera: 2xx is a success, 400 to 500 `HttpError(code)` with
  the server's page as the message, anything else an `IoError`. A disk full or
  read-only has its own message.
* `HttpReq::with_options_then` gives a successful body to a function on the
  request's thread. The scrapers resize and write their images there, so the UI
  thread never waits for the card.
* Cost: a request has its thread, as with ES's, and one buffer. A download
  keeps the memory flat whatever its size.

## Web image component

`WebImageComponent` shows a local path as `ImageComponent` does. It downloads
an `http(s)` URL the first time it is drawn on the screen, with the busy
animation meanwhile.

Deliberate difference: the download stays in memory. Batocera keeps every image
in `~/.emulationstation/tmp/<host>/<path>` for ever; here that cache is used
only when the caller gives a lifetime (`with_cache_lifetime`).

## Batocera bugs fixed

| Bug | Fix |
|---|---|
| The Escape that ends the text's editing also closed the popup, on its release | only the press closes it |
| A newline typed `\r\n` | `\n`, as ES |
| A password cleared in a menu row still showed the mask | the row is empty |
| A download removed the existing file before it started | the file is replaced by a complete download only |
| Response headers were compared with their case (HTTP/2 sends lower case) | compared without it |
| `Retry-After` as a date was read as 0 s, and a large one overflowed | the time left until the date; 64 bits |
| A `..` in an image's URL escaped the cache folder | such a URL is not cached |
| A body written to a file had no limit: an endless answer filled the SD card | it stops at `max_file_size` |

## Deliberate differences

* TLS certificates are verified, as in ES; Batocera turns that off.
* There is no cookie jar: Batocera reads and writes one at every request, and
  no feature needs it.
* The response headers are those of the final response, without those of the
  redirects.
* A file that cannot be created fails at the first `status()`, not when the
  request is made: the UI thread does no file I/O.
* The keyboard opens without Batocera's zoom and fade, about 20 full redraws
  with the software renderer.

[^bat-msi]: Batocera MultiStateInput.cpp
[^bat-osk]: Batocera GuiTextEditPopupKeyboard.cpp
[^bat-http]: Batocera HttpReq.cpp
[^bat-webimage]: Batocera WebImageComponent.cpp
[^bat-button]: Batocera ButtonComponent.cpp
[^bat-hangul]: Batocera StringUtil.cpp (Korean input)
[^font]: Porting notes: core resources (fonts and fallback fonts)
[^bat-settings]: Batocera GuiSettings.cpp (password rows)
[^bat-tts]: Batocera ComponentList.cpp (screen reader of menu rows)
[^bat-scraper-start]: Batocera GuiScraperStart.cpp (accounts page)
