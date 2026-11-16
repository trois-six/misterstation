---
type: Porting Notes
title: "Batocera input helpers and HTTP: long press, on-screen keyboard, HTTP options, web images"
description: "How MiSTerStation re-implements Batocera's long-press helper (A10), on-screen keyboard (P6, with added German, Spanish, Italian, Portuguese and Japanese layouts and a password entry), HTTP request options (A11) and web image component (A12), with their costs, the Batocera bugs fixed and the deliberate differences."
tags: [porting, batocera, input, keyboard, osk, keyboard-layouts, japanese, password, screen-reader, http, scrapers, images]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-16T13:13:00Z }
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
  - { id: bat-settings, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiSettings.cpp, title: "Batocera GuiSettings.cpp (password rows)" }
  - { id: bat-scraper-start, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiScraperStart.cpp, title: "Batocera GuiScraperStart.cpp (accounts page)" }
  - { id: bat-tts, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/ComponentList.cpp, title: "Batocera ComponentList.cpp (screen reader of menu rows)" }
  - { id: es-http, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/HttpReq.cpp, title: "ES HttpReq.cpp" }
  - { id: font, resource: /porting/core-resources.md, title: "Porting notes: core resources (fonts and fallback fonts)" }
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
| P6 on-screen keyboard | `GuiTextEditPopupKeyboard.cpp`[^bat-osk] | `src/core/guis/gui_text_edit_popup_keyboard.rs` (layout tables in `gui_text_edit_popup_keyboard/layouts.rs`, tests in `gui_text_edit_popup_keyboard/tests.rs`) |
| P6 factory | (each caller tests `UseOSK`) | `src/core/guis/gui_text_edit_popup.rs` |
| A11 HTTP options | `HttpReq.cpp`[^bat-http] | `src/core/http_req.rs` (tests in `http_req/tests.rs`) |
| A12 web image | `WebImageComponent.cpp`[^bat-webimage] | `src/core/components/web_image_component.rs` |

## A10: long-press input helper

`MultiStateInput::new(button)` watches one input name (`"OK"` and
`"BACK"` stand for the confirm and cancel buttons,
`input_config::button_ok()` / `button_back()`, which follow
`InvertButtons`). `is_short_pressed(config, input)` is fed every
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
* Test builds build the keyboard too, as the application does. The
  callers' text-entry tests (metadata editor, scraper search, game
  scraper, screensaver options, menu text rows) drive the keyboard: A
  edits the text field, RETURN stops, then START or the OK key accepts.
  ES's popup keeps its own characterization tests, which turn the
  keyboard off on their thread (`set_use_keyboard(false)`, as `UseOSK`
  off does).

### Layout and behavior

* Size 78 % x 60 % of the screen (multi-line: plus three text lines),
  centered; the whole screen when it is 480 pixels or less in either
  direction (Batocera's `fullScreenMenus()` without its override keys).
* Grid of 1 x 6: title (large font, `0x555555FF`), the text field
  (`BORDER_TOP`, four lines high when multi-line), then a 13 x 5 key grid.
  Rows heights: title + `OSK_PADDINGY`, text + 2 `OSK_PADDINGY`, the rest
  for the keys, inset by `OSK_PADDINGX` / `OSK_PADDINGY`.
* Layouts US, French (AZERTY) and Korean (2-set), plus MiSTerStation's
  German, Spanish, Italian, Portuguese (Portugal, Brazil) and Japanese
  (see "Added layouts" below), chosen by the language
  (`system.language`, the `Language` setting: `fr_*` → French, `ko_*` →
  Korean, `de_*` → German, `es_*` → Spanish, `it_*` → Italian, `pt_BR`
  → Brazilian, other `pt_*` → Portuguese, `ja_*` → Japanese, else US),
  each with four layers: plain, SHIFT, ALT GR, ALT GR + SHIFT. Special keys DEL, OK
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

### Added layouts

Batocera has only US, French and Korean; the owner approved more. They
use the same grid, layers, special keys, pad shortcuts and navigation;
only the tables differ (static data in `layouts.rs`).

| Language | Layout | Plain / SHIFT | ALT GR / ALT GR + SHIFT |
|---|---|---|---|
| `de` | German QWERTZ | the German keys: `ß ´` ending the first row, `z` and `y` swapped, `ü +`, `ö ä #`, `<` before `y` | German ALT GR symbols (`¹ ² ³ { [ ] } \ @ € ~ µ`, the `^ °` key), accented letters, `« » „ “ ” –` |
| `es` | Spanish (Spain) | the Spanish keys: `' ¡` / `? ¿`, `` ` + ``, `ñ ´ ç` | Spanish ALT GR symbols (`@ # ~ € ¬ [ ] { }`, the `º ª` key), `á é í ó ú ü à è ò ï` and more, `« » “ ” – … ·` |
| `it` | Italian | the Italian keys: `' ì`, `è +` / `é *`, `ò à ù` / `ç ° §` | Italian ALT GR symbols (`[ ]` / `{ }` on `è +`, `@ #` on `ò à`, the `\` key), `à á è é ì í ò ó ù ú` and more, `€ « » “ ” ñ` |
| `pt` | Portuguese (Portugal) | the Portuguese keys: `' «`, `+ ´`, `ç º ~` | Portuguese ALT GR symbols (`@ £ § € { [ ] } \`), `á à â ã é ê í ó ô õ ú ü` and more, `« » “ ” – …` |
| `pt_BR` | Brazilian (ABNT2) | the ABNT2 keys: `- =`, `@` on SHIFT 2, `´ [`, `ç ~ ]`, `\` before `z`, `;` | ABNT2 ALT GR symbols (`¹ ² ³ £ ¢ ¬ §`, `º ª °`), the `/ ?` key, the Portuguese accented letters, `€ « » “ ” …` |
| `ja` | Japanese kana | hiragana / katakana in gojūon order | digits, Latin letters, `、 。 「 」 ・ 〜 …` / ASCII symbols and upper case |

* Latin layouts: the national keyboard's plain and SHIFT characters at
  their places on the 12 / 12 / 12 / 11 typing keys; the physical key
  left out of the grid goes to ALT GR. The keyboard has no dead keys: a
  dead key of the national layout (`´`, `` ` ``, `^`, `~`, `¨`) types
  the spacing accent, and the accented letters are on ALT GR, grouped by
  vowel as on Batocera's US and French ALT GR layers, with their upper
  case on ALT GR + SHIFT. Every key types on all four layers; no
  character appears twice in a layer.
* Portugal and Brazil differ: the ABNT2 punctuation (`@` on SHIFT 2,
  `- =` on the first row, the `;` and `~` keys, `ç ~ ]` on the home row)
  is not where the Portuguese layout has it, so each has its table.
* Japanese: hiragana on the plain layer, katakana on SHIFT (Y switches
  them; typing katakana keeps SHIFT on, unlike Korean's jamo). Gojūon
  order in rows of two groups (`あ`-`こ`, `さ`-`と`, `な`-`ほ`, `ま`-`ろ`),
  then the `や ゆ よ わ` column and the `゛゜ ー を ん` column, so a gamepad
  reaches any kana in a few moves from its group's first one. 48 keys
  are needed (46 kana, `ー`, the mark key), one more than the other
  layouts have: the ALT GR key is one column wide here.
* The mark key `゛゜` cycles the kana before the cursor, as the `小゛゜`
  key of Japanese phone keyboards: plain, small, voiced (dakuten),
  semi-voiced (handakuten), plain, through the forms that exist (`か` →
  `が` → `か`, `は` → `ば` → `ぱ` → `は`, `つ` → `っ` → `づ` → `つ`, `う` →
  `ぅ` → `ゔ`, `や` → `ゃ`; katakana alike, `ウ` → `ゥ` → `ヴ`). After
  anything else it types nothing. The small `ゕ ゖ` / `ヵ ヶ` are left
  out so that `が げ` take one press. The composition lives in the
  keyboard's `type_text`, beside the Korean one; the label has two
  characters, not three, to fit a key on small screens.
* Glyphs (a test checks them with FreeType): every Latin character of
  every layout is in the bundled `opensans_hebrew_condensed_regular.ttf`.
  The kana, their small and voiced forms and `゛ ゜ ー ・ 、 。 「 」 〜` (as
  Korean's jamo and syllables) exist only in the CJK fallback font
  `/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf`[^font]. On
  a system without it, such as MiSTer's Linux, which ships no fonts
  there, the Japanese and Korean keys show the missing-glyph box.
* Cost: the tables are static, in the binary's read-only data (260
  string slices per layout: about 2 KiB on ARMv7, plus the characters,
  shared between equal strings); the kana cycle is a 29-entry table
  scanned on a mark key press. Nothing runs while no keyboard is open.

### Password entry

The owner's decision[^decisions] (neither ES nor Batocera has one:
Batocera's password rows show `*********`[^bat-settings] and its editors
show the password in clear):

* A caller asks for it with `GuiTextEditPopup::with_password(true)`; it
  works in both popups, since both edit through ES's
  `TextEditComponent`, which gets `set_password`. The value given to the
  callback and stored is unchanged: only what the text field draws is
  masked.
* Each character is drawn as `U+2022` (a bullet, in the bundled Open
  Sans). The character just typed (a key, a physical keyboard's text, a
  composed Korean syllable, a kana changed by the mark key, a space)
  shows in clear for 1000 ms (`PASSWORD_REVEAL_MS`), then becomes a dot;
  typing the next one moves the reveal to it. Deleting, a value set by
  the caller and RESET mask everything at once. The cursor is placed in
  the masked text.
* The reveal counts down in the component's `update` with the frame
  delta; revealing asks the main loop to wake up once after 1000 ms
  (`power_saver::wake_in`), so the dot comes back on an idle screen. No
  timer, no thread.
* Password entries: the menu text rows marked as passwords (Batocera's
  `addInputTextRow` / `addInputTextConfigRow` `password` flag:
  ScreenScraper and HfsDB passwords, IGDB client secret, RetroAchievements
  password and web API key, `password` presets of the custom features,
  the web API token), the Wi-Fi keys (MiSTer network screen: a scanned
  network, a hidden network), the root and Samba passwords (MiSTer
  security page) and the network share password (MiSTer storage page,
  `cifs_mount.ini`). Not masked: Bluetooth PIN codes and passkeys
  (matched against what the other device shows), user names, SSIDs.
* The web API token is a secret (it opens the API to the network): its
  row shows the mask; it is still shown once, in clear, when it is made
  up.
* Batocera's ACCOUNTS page[^bat-scraper-start] also has IGDB's CLIENT ID /
  CLIENT SECRET rows: added to the SCRAPER menu after the ScreenScraper
  rows, followed by MiSTerStation's HFSDB USERNAME / PASSWORD rows (the
  user's own HfsDB account; Batocera builds a developer login in).
* Screen reader: Batocera says a menu row's value as shown[^bat-tts], so
  a password row's mask was read out character by character. A masked
  text (`*********` or only dots) is said as "password" (translated);
  the password itself is never spoken, since rows and fields hold only
  the mask. The keyboard's keys are still said as the cursor reaches
  them (the reader is how a blind user types).
* Batocera bug fixed: a password cleared in the editor showed the mask,
  as if one was still set; the row is now empty, as when the menu opens.
* Cost: one `bool` test per text or cursor change of a text field that
  is not a password; for a password field, the masked copy of the text
  (3 bytes per character) rebuilt with the text cache on each change and
  once when the reveal ends.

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
| `max_file_size` | Addition: the largest body streamed to a file (4 GiB - 1, the largest FAT32 file; the scrapers' videos and documents 1 GiB, a cached web image 32 MiB); a larger `Content-Length` fails before anything is written, a body without length stops at the limit, both with "Response too large" and the `.tmp` removed |
| `create_parent_directories` | Addition: creates the folders of the output file on the request's thread |

Addition: `HttpReq::with_options_then(url, options, handler)` gives a
successful body kept in memory to `handler` on the request's thread,
before the result is posted (and before `wake_ui_when_done` wakes the main
loop; a dropped request wakes nothing); the handler's content, or its
status and message, becomes the request's. Not run once the request is
dropped. The scrapers resize and write their images there, so the UI
thread never waits on the card.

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
| A password cleared in a menu text row's editor showed the mask | The row is empty |
| A file download removed the existing file before starting, so a failed download lost it | The file is replaced only by a complete download |
| Response header names were compared case-sensitively (HTTP/2 sends lowercase) | Compared without case |
| `Retry-After` as an HTTP date was read as 0 s (immediate retry) | The time left until that date |
| `Retry-After` narrowed to `int` and multiplied by 1000 in an `int`: overflow past 2147483 s | The 64-bit number of seconds (`string_util::to_integer_i64`, Batocera's `toInteger` rules: `12s` is 0 s) |
| A `..` in an image URL's path escaped the cache folder | Such URLs are not cached (downloaded to memory) |
| A body streamed to a file had no limit: an endless answer (a broken server, a man in the middle) filled the SD card or `/userdata` | It stops at `max_file_size`, generous for what each caller downloads (2026-11-16 review, SEC-12) |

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
prompts, key looks, Korean composition, and the factory; password
entries: dots, the reveal of a typed, composed or changed character and
its 1000 ms countdown on the frame delta, the main loop's wake-up,
deletion and new values masking at once, the cursor in the masked text,
multi-line wrapping, both popups, the menu rows (mask, cleared value,
keyboard in password mode), the Wi-Fi key entry, and the screen reader
saying "password" for a mask. For every
layout: the special keys identical on the four layers, 12 / 12 / 12 / 11
typing keys (Japanese 12 / 12 / 12 / 12), every cell covered by exactly
one key, no character twice in a layer, every key reachable with the pad
(a breadth-first walk over the moves), every key typing its label on
every layer, every label's glyph in the bundled font (Latin) or the CJK
fallback font (when installed); the national keys at their places; the
Japanese mark key's cycles and kana typing.

[^features]: Inventory of Batocera EmulationStation features
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^bat-msi]: Batocera MultiStateInput.cpp
[^bat-osk]: Batocera GuiTextEditPopupKeyboard.cpp
[^bat-button]: Batocera ButtonComponent.cpp
[^bat-hangul]: Batocera StringUtil.cpp (Korean input)
[^bat-http]: Batocera HttpReq.cpp
[^bat-webimage]: Batocera WebImageComponent.cpp
[^bat-settings]: Batocera GuiSettings.cpp (password rows)
[^bat-scraper-start]: Batocera GuiScraperStart.cpp (accounts page)
[^bat-tts]: Batocera ComponentList.cpp (screen reader of menu rows)
[^font]: Porting notes: core resources (fonts and fallback fonts)
