---
type: Porting Notes
title: "Batocera input helpers and HTTP: long press, on-screen keyboard, HTTP options, web images"
description: "How MiSTerStation re-implements Batocera's long-press helper (A10), on-screen keyboard (P6), HTTP request options (A11) and web image component (A12), with their costs, the Batocera bugs fixed and the deliberate differences."
tags: [porting, batocera, input, keyboard, osk, http, scrapers, images]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-01T21:00:00Z }
sources:
  - { id: features, resource: /research/batocera/features.md, title: "Inventory of Batocera EmulationStation features" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: bat-msi, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/MultiStateInput.cpp, title: "Batocera MultiStateInput.cpp" }
  - { id: bat-osk, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/guis/GuiTextEditPopupKeyboard.cpp, title: "Batocera GuiTextEditPopupKeyboard.cpp" }
  - { id: bat-button, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/ButtonComponent.cpp, title: "Batocera ButtonComponent.cpp" }
  - { id: bat-hangul, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/utils/StringUtil.cpp, title: "Batocera StringUtil.cpp (Korean input)" }
  - { id: bat-http, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/HttpReq.cpp, title: "Batocera HttpReq.cpp" }
  - { id: bat-scraper, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/scrapers/Scraper.cpp, title: "Batocera Scraper.cpp (Retry-After)" }
  - { id: bat-webimage, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/WebImageComponent.cpp, title: "Batocera WebImageComponent.cpp" }
  - { id: es-popup, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/guis/GuiTextEditPopup.cpp, title: "ES GuiTextEditPopup.cpp" }
  - { id: es-http, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/HttpReq.cpp, title: "ES HttpReq.cpp" }
---

# Batocera input helpers and HTTP: porting notes

Wave 0 infrastructure for the Batocera features[^features]: items A10,
P6, A11 and A12. Each is re-implemented from Batocera's behavior (no code
copied), with Batocera's behavior by default and no switch back to ES's,
as decided[^decisions]; everything is free until used.

## Files

| Feature | Batocera | Rust |
|---|---|---|
| A10 long press | `MultiStateInput.cpp`[^bat-msi] | `src/core/multi_state_input.rs` |
| P6 on-screen keyboard | `GuiTextEditPopupKeyboard.cpp`[^bat-osk] | `src/core/guis/gui_text_edit_popup_keyboard.rs` (tests in `gui_text_edit_popup_keyboard/tests.rs`) |
| P6 factory | (each caller tests `UseOSK`) | `src/core/guis/gui_text_edit_popup.rs` |
| A11 HTTP options | `HttpReq.cpp`[^bat-http] | `src/core/http_req.rs` (tests in `http_req/tests.rs`) |
| A12 web image | `WebImageComponent.cpp`[^bat-webimage] | `src/core/components/web_image_component.rs` |

## A10: long-press input helper

`MultiStateInput::new(button)` watches one input name (`"OK"` and
`"BACK"` stand for the confirm and cancel buttons, `"a"` and `"b"` until
feature I1 adds the swap). `is_short_pressed(config, input)` is fed every
input event and is true on the release of a press shorter than 500 ms;
`is_long_pressed(delta_time)` is fed the frame time and is true once when
the hold reaches 500 ms, after which the release is ignored. Any other
input disarms the button.

* Cost: two fields per watched button; `is_long_pressed` is one `bool`
  test while the button is up.
* Addition: `is_held()`, so a view can keep update ticks coming (power
  saver) only while a watched button is held. Batocera has no equivalent:
  in ES's power saver a long press could otherwise wait for the next
  wake-up.

## P6: on-screen keyboard

### Factory

Callers keep building `GuiTextEditPopup::new` / `new_ex`: the type is now
a wrapper holding either Batocera's keyboard or ES's popup
(`EsTextEditPopup`, the unchanged ES port). It delegates the component
(same id, base, children, input, help), so `window::remove_gui(id)` from
either popup removes the wrapper, and callers downcasting to
`GuiTextEditPopup` and reading `text()` / `is_multi_line()` keep working.

* The keyboard is built while Batocera's `UseOSK` setting is on, its
  default (Batocera's ON-SCREEN KEYBOARD option; read once per popup).
  With it off, ES's popup is built, as Batocera's callers do. ES's
  `acceptBtnText` is ignored by the keyboard: its OK key is an icon, as in
  Batocera.
* Test builds start with ES's popup (`set_use_keyboard`, thread-local):
  the ES characterization tests of the callers (metadata editor,
  collection options, screensaver options, scraper search) drive ES's
  layout. Migrating them to the keyboard and dropping the test default is
  a follow-up.

### Layout and behavior

* Size 78 % x 60 % of the screen (multi-line: plus three text lines),
  centered; the whole screen when it is 480 pixels or less in either
  direction (Batocera's `fullScreenMenus()` without its override keys).
* Grid of 1 x 6: title (large font, `0x555555FF`), the text field
  (`BORDER_TOP`, four lines high when multi-line), then a 13 x 5 key grid.
  Rows heights: title + `OSK_PADDINGY`, text + 2 `OSK_PADDINGY`, the rest
  for the keys, inset by `OSK_PADDINGX` / `OSK_PADDINGY`.
* Layouts US, French (AZERTY) and Korean (2-set), chosen by the language
  (`system.language`, the `Language` setting: `fr_*` → French, `ko_*` →
  Korean, else US), each with
  four layers: plain, SHIFT, ALT GR, ALT GR + SHIFT. Special keys DEL, OK
  (spanning two rows; a newline icon on the other layers in multi-line),
  ALT GR (two columns), SHIFT (two columns), SPACE (seven columns), RESET
  and CANCEL. Empty ALT GR keys type nothing.
* Keys: Batocera's `ButtonComponent` as the keyboard sets it up[^bat-button]
  (labels not upper-cased, a padding of `0.0052083 * width / 4`, a
  translucent `0x60606025` cell unless focused, a red box while SHIFT or
  ALT GR is on), with Batocera's default menu colors. It is a private
  component of the keyboard: ES's `ButtonComponent` keeps ES's look.
* Pad: L deletes, R types a space, Y toggles SHIFT, X accepts an empty
  text, START accepts, B (and the Escape key) cancels. Typing a Korean
  jamo from the SHIFT layer releases SHIFT.
* Navigation: ES's grid moves, plus Batocera's unhandled-input callback:
  down from the last row goes to the text field, up from the text field to
  the keyboard, left / right past an edge wraps to the other side of the
  same row. Batocera places the cursor on the exact cell, even inside a
  wide key (which decides where the next move goes); ES's grid only moves
  there, so the cell is reached by a move from a neighbor that is itself
  reached exactly.
* Korean: jamo typed after a Korean character compose into syllables
  (2-set rules: initial + vowel, finals, double finals and vowels, a final
  moving to the next syllable before a vowel). Batocera does this in its
  `TextEditComponent`[^bat-hangul]; here the keyboard types into the field
  itself, so the composition lives in the keyboard module and ES's
  `TextEditComponent` is unchanged.
* The keyboard types through `get_value` / `set_value` / `set_cursor`,
  with the effect of Batocera's `startEditing(); textInput(); stopEditing()`
  (ES's `TextEditComponent` keeps `startEditing` private).

### Cost

Built when opened: about 55 keys (a nine-patch and one text cache each),
dropped on close. A layer change rebuilds the visible labels' text caches
on the next frame, as Batocera's `setText`. Nothing exists while no text
is edited.

## A11: HTTP request options

`HttpReq::with_options(url, HttpReqOptions)` (and `HttpReq::to_file`)
add Batocera's request options; `HttpReq::new` keeps ES's behavior exactly
(any status is a success, no user agent, 300 s connect timeout), which
the RetroPie scrapers and the reference tests rely on.

| Option | Behavior |
|---|---|
| `output_filename` | The body streams to `<file>.tmp` through a 64 KiB buffer, is synced, then renamed to `<file>` on a 2xx answer; on any failure (HTTP error, network error, disk full, cancel) the `.tmp` is removed and the existing file is untouched |
| `data_to_post` | A POST with this body, `Content-Type: application/x-www-form-urlencoded` unless a custom header sets one (curl's default) |
| `custom_headers` | `"Name: value"` lines (lines without a colon are skipped) |
| `user_agent` | Batocera's Firefox user agent by default; empty sends none |
| `connect_timeout` | 10 s |
| `max_content_size` | Addition: the largest in-memory body (32 MiB); larger fails with "Response too large" |
| `create_parent_directories` | Addition: creates the folders of the output file on the request's thread |

Statuses with options (Batocera's): 2xx is `Success`; 400 to 500 is
`HttpError(code)` with the server's page as the error message (its
`<body>` as text when HTML, else the raw content, else "HTTP status N");
501-503 and anything else are `IoError`. Writing the file fails with
`FilestreamError` ("File stream error (disk full ?)"), an unwritable
target with "IO Error (disk is Readonly ?)". Errors are logged, as
Batocera does.

Also: `get_response_headers` / `get_response_header` (names compared
without case), `get_retry_after`, `get_percent` / `get_position` (file
downloads), `get_url`, `get_file_path`, and `wait()` (blocks on the result
channel, for worker threads).

### Cost

Unused, nothing: no thread, buffer or header copy. A request costs its
thread (as ES's port), a 16 KiB (memory) or 64 KiB (file) buffer, and
for options only the response headers. A file download keeps RAM flat
whatever its size; one `fsync` before the rename.

## A12: web image component

`WebImageComponent` shows a local path as an `ImageComponent` does, and
downloads an `http(s)` URL the first time it is drawn on screen
(Batocera's visibility test with half-size margins), with BusyComponent's
animation over it, then shows it. `set_on_image_loaded` is called once the
image is shown (deferred to after the frame, since the parent is being
rendered).

* Lean redesign[^features]: `WebImageComponent::new()` keeps the download
  in memory (decoded with `set_image_data`). Batocera keeps every image in
  `~/.emulationstation/tmp/<host>/<path>[-<CRC32 of the query>]` for ever
  by default; here that cache is used only with
  `with_cache_lifetime(seconds)` (negative: for ever), checked with one
  `stat` (`ctime`, as Batocera), downloaded through `HttpReq::to_file`.
* Cost: nothing until a URL is set and drawn; then one request, one
  decode, and the busy animation while downloading. Off screen, nothing.

## Batocera bugs fixed

| Bug | Fix |
|---|---|
| The Escape key closed the keyboard on its release too, so the Escape that stops editing the text closed the popup | Only the press closes it |
| The keyboard grid spans two columns of a one-column grid | One column |
| A multi-line newline typed `\r\n` | `\n`, as ES's own multi-line editing |
| A file download removed the existing file before starting, so a failed download lost it | The file is replaced only by a complete download |
| Response header names were compared case-sensitively (HTTP/2 sends lowercase) | Compared without case |
| `Retry-After` as an HTTP date was read as 0 s (immediate retry) | The time left until that date |
| A `..` in an image URL's path escaped the cache folder | Such URLs are not cached (downloaded to memory) |

## Deliberate differences

* TLS certificates are verified (Batocera disables `CURLOPT_SSL_VERIFYPEER`;
  ES verifies).
* No cookie jar: Batocera's `useCookieManager` reads and writes
  `~/.emulationstation/tmp/cookies.txt` on every request; no feature needs
  it.
* Response headers are those of the final response (Batocera also keeps
  those of the redirects).
* A file download's body is not kept in memory: `get_content` is empty,
  read the file (Batocera reads the `.tmp` back).
* A file that cannot be created fails at the first `status()` rather than
  in the constructor: the file is opened on the request's thread, so the
  UI thread does no file I/O.
* The keyboard opens without Batocera's 350 ms zoom and fade (about 20
  full redraws of the popup on the software renderer); ES's menus open
  without animation too.
* The web image's busy animation is the spinner alone, centered as
  BusyComponent lays it out with an empty text; the visibility test
  ignores clip rectangles; the parent grid is not re-laid out on resize
  (Batocera calls its parent's `onSizeChanged`).
* The special keys use Batocera's icon-font code points (`U+F177` DEL,
  `U+F058` OK, `U+F149` newline, `U+F176` SHIFT, `U+F141` ALT GR): they
  need the bundled icon font (feature T4) to show.

## Verification

Unit tests in each module: the press / hold / disarm rules; requests
with headers, POST bodies, status codes, `Retry-After`, bounded bodies,
streamed downloads replacing the target only on success, cancellation; the
web image's lazy download, memory mode, cache reuse and expiry; the
keyboard's layouts, spans, sizes on 720p and small screens, typing on
every layer, wrapping, closing, RESET / CANCEL, multi-line newlines, help
prompts, key looks, Korean composition, and the factory.

[^features]: Inventory of Batocera EmulationStation features
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^bat-msi]: Batocera MultiStateInput.cpp
[^bat-osk]: Batocera GuiTextEditPopupKeyboard.cpp
[^bat-button]: Batocera ButtonComponent.cpp
[^bat-hangul]: Batocera StringUtil.cpp (Korean input)
[^bat-http]: Batocera HttpReq.cpp
[^bat-webimage]: Batocera WebImageComponent.cpp
