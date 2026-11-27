---
type: Porting Notes
title: Batocera UI translation, right-to-left layout and language switching
description: How MiSTerStation translates its UI through gettext catalogs keyed on ES's English (re-keyed from Batocera's translations and completed with its own translations, under review, for ten languages), lays out Arabic and Hebrew right to left, and switches language from the LANGUAGE picker, with the costs and the differences from Batocera.
tags: [batocera, locale, translation, gettext, rtl, bidi, fonts]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-27T12:30:00Z }
sources:
  - { id: features, resource: /research/batocera/features.md, title: "Inventory of Batocera EmulationStation features" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: bato-locale, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/LocaleES.cpp, title: "Batocera LocaleES.cpp" }
  - { id: bato-locale-dir, resource: https://github.com/batocera-linux/batocera-emulationstation/tree/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/locale/lang, title: "Batocera's gettext catalogs" }
  - { id: bato-43-locale-dir, resource: https://github.com/batocera-linux/batocera-emulationstation/tree/2c29a330e487210a7d51ad2650bb7b280ea44c86/locale/lang, title: "Batocera 43.1's gettext catalogs" }
  - { id: bato-font, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/resources/Font.cpp, title: "Batocera Font.cpp (processRTLText)" }
  - { id: bato-menu, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp, title: "Batocera GuiMenu.cpp (LANGUAGE picker)" }
  - { id: bato-menu-component, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/MenuComponent.cpp, title: "Batocera MenuComponent.cpp" }
  - { id: bato-help, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/HelpComponent.cpp, title: "Batocera HelpComponent.cpp" }
  - { id: bato-time, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/utils/TimeUtil.cpp, title: "Batocera TimeUtil.cpp" }
  - { id: bato-keyboard, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/guis/GuiTextEditPopupKeyboard.cpp, title: "Batocera GuiTextEditPopupKeyboard.cpp" }
  - { id: bato-screensaver, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiGeneralScreensaverOptions.cpp, title: "Batocera GuiGeneralScreensaverOptions.cpp (option values)" }
  - { id: bato-menu-features, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp, title: "Batocera GuiMenu.cpp (addFeatureItem, addFeatures: game_options translations)" }
  - { id: bato-es-system, resource: https://github.com/batocera-linux/batocera.linux/tree/3f82d70ed39011cbd642c75fae1cc42a3d56cbfe/package/batocera/emulationstation/batocera-es-system/locales, title: "batocera.linux's feature catalogs (batocera-es-system, LGPL-3.0)" }
  - { id: unicode-bidi, resource: https://crates.io/crates/unicode-bidi/0.3.18, title: "unicode-bidi 0.3.18" }
  - { id: resources, resource: /porting/core-resources.md, title: "Core resources porting notes (fonts)" }
---

# Batocera UI translation, right-to-left layout and language switching

Features T2 (translation), T3 (right-to-left layout) and the catalog side
of T5 (LANGUAGE picker) of the
[Batocera inventory](../research/batocera/features.md)[^features]; T4's
bundled fallback fonts, which translated menus need on MiSTer Linux, are
in the [core resources notes](core-resources.md)[^resources].
The owner's decision: **catalogs are keyed on ES's English strings**, so
English output stays exactly ES's text[^decisions].

## Module mapping

| Batocera | Rust |
|---|---|
| `EsLocale` (Windows build's internal `.po` parser), `_()`, `pgettext`, `ngettext`, `PluralRule` | `core::locale` (`src/core/locale.rs`): `tr`, `tr_ctx`, `ngettext`, `Catalog`, `PluralExpr` |
| `N_()` (gettext) | `locale::n_` (marks messages kept in tables) |
| `Utils::String::format(_("%s ..."))` | `locale::fmt(tr("{} ..."), &[&value])` |
| `EsLocale::isRTL()` | `locale::is_rtl()` |
| `Font::processRTLText` (FriBidi `fribidi_log2vis`) | `core::resources::rtl::visual` (shaping + `unicode-bidi`) |
| `Utils::Time::getSystemDateFormat` (`nl_langinfo(D_FMT)`) | `locale::date_format` |
| `locale/lang/<lang>/LC_MESSAGES/emulationstation2.po` | `resources/locale/<lang>/misterstation.po` (generated) |
| `GuiMenu` LANGUAGE (REGION) save, `reloadGuiMenu` | `gui_menu::add_batocera_ui_settings`, `reopen_main_menu` |
| `pgettext("game_options", ...)` with `es-features.po` (feature labels) | `locale::tr_game_option` |

## Catalogs (T2)

* **Format**: gettext `.po`, parsed by an internal parser like Batocera's
  Windows build[^bato-locale]: `msgctxt`, `msgid`, `msgid_plural`,
  `msgstr[n]`, continuation lines and escapes; fuzzy, untranslated and
  obsolete entries are left out (as `msgfmt` leaves them out of the `.mo`
  files Batocera's Linux builds load). The `Plural-Forms` expression is
  compiled into a small C-expression evaluator (`n`, integers, `! * / % +
  - < <= > >= == != && || ?:`), so every language's rule works, where
  Batocera matches 19 hard-coded rule texts.
* **Lookup order**: `:/locale/<Language>/misterstation.po`, then the short
  form (`fr_FR` → `fr`), through the resource lookup (home, exe dir, cwd):
  a user can drop a catalog in `~/.emulationstation/resources/locale/`.
  The catalogs are plain files, not embedded in the binary: a binary
  replaced alone keeps showing the new messages in English (the lookup
  falls back to the msgid) until `resources/locale/<language>/` next to
  it is replaced too, and a copy in `~/.emulationstation/resources/`
  shadows the one next to the binary. On the MiSTer, `HOME` is the
  installation folder (`/media/fat/misterstation`), so the two places are
  `/media/fat/misterstation/.emulationstation/resources/locale/` and
  `/media/fat/misterstation/resources/locale/`; `install.sh` and
  `package-release.sh` ship the whole `resources/` folder. Every message
  the sources pass to `tr` has its French translation, checked by the
  test `every_source_message_is_translated_in_french`; the other
  languages have only what Batocera or their extra file translates (the
  messages of the Sinden driver's rows, NAVIGATE THE MENUS WITH A LIGHT
  GUN and AIMED-AWAY DELAY among them, are French only).
* **Contexts**: `tr_ctx(ctx, msgid)` answers the context's translation,
  else the plain one; a translation with a context also answers its plain
  msgid when no entry without context does (Batocera's rule).
* **Plurals**: `ngettext(singular, plural, n)`, keyed on the singular, with
  the language's rule; English's `n != 1` without a catalog.
  `ngettext_above_one` keeps ES's "plural above one" messages ("0 GAME
  SKIPPED", "0 second ago") exact in English. A missing or incomplete
  plural form falls back to English.
* **Templates**: values are placed with `{}` (or `{0}`, `{1}` so a
  translation can reorder them) by `locale::fmt`; Batocera's `%s`, `%d`,
  `%i`, `%1$s` are converted when the catalogs are generated.
* **Storage**: one leaked string buffer per loaded catalog and three hash
  maps of `&'static str`; `tr` returns a `&str` into it without
  allocating. A loaded catalog stays for the process lifetime; going back
  to a language reuses it (at most one catalog per language visited).
* **Thread state**: the current catalog is a process-wide atomic pointer
  (worker threads translate too); in test builds it is thread-local, so
  tests running in parallel keep ES's English.

## Routing the UI strings

* **Mechanical pass**: `scripts/wrap-tr.py` wraps the literals passed to
  the UI's text sinks (GuiSettings rows and titles, MenuComponent,
  OptionListComponent names and entries, message boxes and their buttons,
  ButtonComponent, GuiLoading, toasts, text edit popups, the menus' local
  helpers and the MiSTer system screens' helpers) in `tr()`, by argument
  position; `--report` lists the UI-looking literals left, which were
  reviewed by hand (match arms returning labels, tables, concatenations
  and `format!` templates). `scripts/fix-tr-imports.py` keeps the import
  with the crate imports.
* **Help prompts**: translated where they are drawn
  (`HelpComponent::update_grid`): every prompt's action is UI text, and
  ES's lowercase actions (`select`, `back`) are the catalog keys.
* **Tables**: labels kept in `const`/`static` tables (input names of the
  input configuration, the detailed view's `Rating: `... labels, the
  SYSTEM SETTINGS entries, IGNORE RECENTLY SCRAPED GAMES' choices, the
  view customization values) are marked `n_("...")` and translated with
  `tr` where shown. Sort names are translated where listed.
* **Messages built from pieces**: rewritten as one template per case, the
  English text unchanged ("EDIT THIS GAME'S METADATA", "FINISH EDITING
  '{}' COLLECTION", "{} GAMEPADS DETECTED", "{} GAMES AVAILABLE"); a
  message Batocera only has as a stem keeps ES's punctuation outside the
  translation (`format!("{}: {e}", tr("AN ERROR OCCURRED"))`).
* **MiSTer system screens, content installer, Zaparoo**: every message
  is a complete template, never a verb or a status piece translated
  apart: `COULD NOT {} {}:\n{}` became `COULD NOT ENABLE {}:\n{}` and
  `COULD NOT DISABLE {}:\n{}`, `NOTHING TO {}` became `NOTHING TO MOUNT`
  and `NOTHING TO UNMOUNT`, `WI-FI: {} FAILED ({})` one message per
  command of the Wi-Fi worker (`WI-FI: SCAN FAILED ({})`...), the service
  states one message per combination (`RUNNING, STARTED AT BOOT`...), the
  mapping files' question a plural message (`ngettext_above_one`, ES's
  "S above one" kept in English). Status labels (`NOT CONNECTED`,
  `ADAPTER DISABLED`, `MOUNTED`...), the CIFS settings and MiSTer.ini
  group and choice tables (`n_` marked) go through the catalog. The
  values stay as the system gives them: device names, SSIDs, versions,
  sizes and the backends' error texts (English, like the system's own
  messages); a list of independent states is joined with ", " (`EXFAT,
  20GB FREE OF 64GB, MISTER STORAGE`), and technical names (SSH, FTP,
  WPA2, HDMI, NTSC, RGB, CPU, DNS...) have no catalog entry. The English
  of each rewritten message is unchanged, byte for byte.
* **Option values**: ES's settings shown as their identifiers (POWER
  SAVER MODES' `disabled`/`default`/`enhanced`/`instant`, SAVE METADATA's
  `on exit`/`always`/`never`, TRANSITION STYLE, UI MODE's
  `Full`/`Kiosk`/`Kid`, SCREENSAVER BEHAVIOR, the video screensaver's
  SHOW GAME INFO, resolution and alignment, the slideshow's decoration
  set) are listed with `tr(value)`, the value itself `n_` marked and
  stored unchanged in `es_settings.cfg`, as Batocera lists
  `_(value)`[^bato-screensaver]. The option list uppercases its names, so
  the English display is ES's exact text; the keys are ES's lowercase
  values (Batocera's catalogs have them, or their uppercase form for the
  power saver modes, matched ignoring case).
* **Contexts**: two MiSTer.ini words Batocera translates with another
  meaning are translated in the context `mister.ini` (`tr_ctx`): the
  INPUT options group (Batocera's INPUT is the scraper's text entry
  button) and the FULL HDMI range (Batocera's Full is the UI mode).
* **Comparisons on labels**: GuiMsgBox picks its icon and its "b" button
  from the button names; it now accepts the English and the translated
  "YES", "OK" and "NO". The update screen compares its titles with their
  translation (UPDATES & DOWNLOADS adds the downloads rows; LINUX UPDATE
  is closed once the update starts, `is_titled` comparing uppercased as
  menu titles are shown).
* **On-screen keyboard**: its word keys (RESET, CANCEL) show their
  translation, as in Batocera, which translates the keys of more than one
  character[^bato-keyboard]; the layout tables keep the English names as
  key identifiers and the translation is taken when the keyboard is
  built (a press compares with `tr("RESET")`). Its help prompts (SHIFT,
  SPACE, ALT GR, SHIFTS FOR UPPER, LOWER, AND SPECIAL) are `n_` marked.
  The letters are the language's layout (T5).
* **Countries**: the WI-FI COUNTRY list's names are `n_` marked in
  `countries.rs` and shown with `tr` (Batocera shows its English list);
  with a catalog loaded the list is sorted again by translated name,
  ignoring case and Latin accents (`Égypte` among the E; code point order
  otherwise, which is alphabetical in Cyrillic, Hangul and kana), and
  "N/A" is translated.
* **Not translated**: game, system, theme and file names; log messages;
  the command line help; the LANGUAGE list (native names).
* **Theme expressions**: Batocera themes' `translate()` / plural helpers
  go through the catalog (`Environment::tr`, `tr_plural`).

* **Strings found in English on a French cabinet (2026-11-11)**, now
  extracted with Batocera 43.1's msgids: the game menu's GAME MEDIA
  entries (VIEW GAME MANUAL, VIEW GAME MAGAZINE, VIEW GAME MAP, VIEW
  FULLSCREEN VIDEO, VIEW GAME MEDIA, a table translated where built); the
  theme downloader's tabs (`All`, `Installed`, `Available`); RETROACHIEVEMENT
  SETTINGS (Batocera's title, `RETROACHIEVEMENT UNLOCK SOUND`,
  `View your RetroAchievement stats right from the main menu!`, the
  switch labels and descriptions of its table marked `n_`, `none` and the
  sound names); the game list's X prompt built as Batocera's
  `_("SAVE STATES") + "/" + _("FAVORITE")` (and `save states (hold)`),
  where `savestates/favorite` had no translation; the web API row's
  `Allow public web access API using {}`.
* **Strings Batocera translates and the port showed in English**
  (2026-11-11, found by comparing the code's string literals with
  Batocera's msgids): the game list filters' labels (OTHER FILTERS' GENRE,
  PLAYERS, ALREADY PLAYED... and the filter summary, `n_` marked as
  Batocera's `_()` in `FileFilterIndex`); the metadata editor's labels,
  prompts and file browser titles (`n_` marked in `meta_data.rs`,
  translated where shown, as Batocera's `MetaDataDecl`); the launch error
  messages (THE EMULATOR EXITED UNEXPECTEDLY...); the RetroAchievements
  screen's points and progress (`{} of {} softcore points`, `{}% ({} of
  {})`, `Softcore points`, `Points (hardcore)`, `Rank`); the key mapping
  editor's tabs (`PLAYER 1`.. `PLAYER 4`, Batocera's messages, instead of
  a `PLAYER {}` template no catalog has); the SAVESTATES rows and their
  choices; the relative dates (`{} day ago`...), whose messages were
  passed through a closure the generator did not see; the buttons' help
  texts (`accept`, `go back`, `select all`, `discard changes`...).

## Re-keying Batocera's translations

`scripts/gen-locale.py <batocera checkout> <batocera 43.1 checkout>`
extracts the messages of the sources (`tr`, `tr_ctx`, `n_`, `ngettext`,
help prompt actions, buttons' help texts; 1,916 messages, test modules
left out), writes the template `resources/locale/misterstation.pot`, and
for each of Batocera's 35 languages[^bato-locale-dir] writes the
translated messages only. It reads the catalogs of two Batocera
checkouts, and stops when a checkout is not at its commit:

* `703116c6a`, the commit the port tracks (`target/ref/batocera`);
* `2c29a330`, Batocera 43.1[^bato-43-locale-dir] (`target/ref/batocera-43`),
  the release installed on the owner's cabinet, whose msgids some of the
  port's menus use (the game menu's GAME MEDIA entries, RETROACHIEVEMENT
  SETTINGS, the collection settings' groups...) and which translates
  messages 703116c6a has no translation for (`ENABLE WIFI`, `WIFI SSID`,
  `NO DEVICE FOUND (JAMMASD, IPAC, ...)`...).

For each message, each checkout's catalog is looked in:

1. Batocera's msgid identical to ES's, then identical once Batocera's
   placeholders are written `{}`, then identical ignoring case (ES's
   lowercase help prompts, Batocera's uppercase ones);
2. ES's message with its punctuation removed (`Rating: `, `PLEASE
   WAIT...`): Batocera's translation of the stem, with the punctuation;
3. `scripts/locale-map.tsv`: 39 ES messages Batocera reworded in the same
   place with the same meaning (`UI SETTINGS` → `USER INTERFACE SETTINGS`,
   `SCREENSAVER BEHAVIOR` → `SCREENSAVER TYPE`, `{} GAME AVAILABLE` → `%i
   GAME`, ES's metadata prompts `enter game name` → `this game's name`...);
4. anything else stays untranslated (no guessing) unless
   `scripts/locale-extra/<language>.po` translates it (see below). A
   Batocera translation whose placeholders don't match the message is
   left out too.

**Which checkout wins**: the one whose msgid is the closest to the
message (the same text, then the same ignoring case, then the map, then
the stem), and Batocera 43.1's when both are as close
(`PREFERRED_CHECKOUT` in `scripts/gen-locale.py`; the owner's decision of
2026-11-11, see [decisions](../research/decisions.md) "Batocera 43.1's
wording"): the UI reads as the cabinet's Batocera 43.1 does, in every
language. 703116c6a's translation is kept where 43.1 has none or only a
farther msgid (a reworded one); the input configuration's button names
are 43.1's too. The game list's help prompts use Batocera's msgids (SAVE
STATES, GAME OPTIONS, FAVORITE, SEARCH, RANDOM: SAUVEGARDES/FAVORIS,
RECHERCHER/ALÉATOIRE on the cabinet).

In French, 1,124 messages are Batocera's: 1,103 from 43.1, 21 from
703116c6a. The rule changed 203 French translations (before it, only
the screens ported from 43.1 took its wording): 74 in typography only
(straight apostrophes and `...` where 703116c6a has `’` and `…`), 129 in
wording, for example RESET RAZ (was RÉINITIALISER), LEADERBOARDS TABLEAU
DES SCORES (CLASSEMENTS), START GAME DÉMARRER LE JEU (DÉMARRER LA
PARTIE), SAVESTATES SAUVEGARDES (SAUVEGARDES D'ÉTAT), HAS ACHIEVEMENTS
AVEC SUCCÈS RÉTRO (AVEC DES SUCCÈS), GLOBAL HOTKEYS HOTKEYS GLOBALES
(RACCOURCIS GLOBAUX), FRONTEND MUSIC ACTIVER LES MUSIQUES D'AMBIANCE
(MUSIQUE DU MENU), PAD TO KEYBOARD CONFIGURATION PROFIL PADTOKEY
(CONFIGURATION MANETTE À CLAVIER). 43.1's typo in `Removed '{}' from '{}'` (`{}' supprimé de '{}'`, the
first quote missing) is a Batocera bug fixed: `scripts/locale-extra/fr.po`
replaces it with `'{}' supprimé de '{}'`, 43.1's wording with both quotes. Changed in the other languages: ar 153, ca
77, cs_CZ 7, cy_GB 8, de 15, el 6, en_GB 9, es 13, es_MX 507, eu_ES 647,
fi_FI 5, gl_ES 19, he 5, hu 15, id_ID 12, it 10, ja_JP 13, ko 13, nb_NO 5,
nl 13, nn_NO 1, oc_FR 7, pl 17, pt_BR 15, pt_PT 14, ro_RO 19, ru_RU 9,
sk_SK 12, sv_SE 22, tr 31, uk_UA 9, vi_VN 6, zh_CN 19, zh_TW 7 (1,943 in
all). Mexican Spanish's 43.1 translation of CONTROL MISTERSTATION WITH
FIRST JOYSTICK ONLY names the system "SISTEMA": `scripts/locale-extra/es_MX.po`
(new) replaces it with 43.1's wording naming MiSTerStation.

Each step looks a message naming MiSTerStation up as Batocera's message
naming EmulationStation (see "MiSTerStation's name" below).

Coverage from Batocera: 1,107 to 1,115 of 1,916 messages in the complete
Batocera languages (de, fr, pt_BR, ar...), down to 191 for nn_NO; 249 of
the messages are the WI-FI COUNTRY names and most of the others are
MiSTerStation's own (MiSTer system screens, controller mappings, web API,
Zaparoo, screen reader). Of Batocera 43.1's 1,204 French msgids, 1,026
translate a message of the port; the other 178 are, mostly, features the
port does not have (Kodi, guns and Wiimotes, LED colors, the system
information screen, parts of Batocera's RetroAchievements and scraper
screens), texts the port builds as ES does (the collection folders'
generated description, the splash screen's `Loading system config...`
and `Preloading UI`), messages another form of the same text already
translates (`Manual`, `Fan art`, `Hidden` beside `MANUAL`, `FAN ART`,
`HIDDEN`), or words the port uses as identifiers (`on`, `off`, the color
names). Sizes:
10-93 KB per catalog with Batocera's translations only, 121-160 KB for
the ten completed languages, 3.0 MB for the 35, plus a 77 KB template.
The translators' work is MIT-licensed by Batocera; each catalog names
Batocera's translators (both checkouts') in its header and
`LICENSES/batocera-locale.txt` lists them with the license.

## MiSTerStation's name

The owner's decision (2026-11-08): the UI names MiSTerStation where ES
and Batocera name EmulationStation, in every language[^decisions]. The
messages are MiSTerStation's (`QUIT MISTERSTATION`, `RESTART
MISTERSTATION`, `HIDE MISTERSTATION WHEN RUNNING A GAME`, `SWITCH CONFIRM
& CANCEL BUTTONS IN MISTERSTATION`, `CONTROL MISTERSTATION WITH FIRST
JOYSTICK ONLY`, `MISTERSTATION CONFIGURATION` in the MiSTer controllers
screen, ES CONFIGURATION before), so the generator:

1. looks a message naming MiSTerStation up in Batocera's catalogs as the
   message naming EmulationStation (`QUIT MISTERSTATION` as `QUIT
   EMULATIONSTATION`);
2. writes every Batocera translation with MiSTerStation's name where it
   names EmulationStation, `MISTERSTATION` where the translator wrote it
   in capitals, `MiSTerStation` otherwise (`EmulationStation`,
   `Emulationstation`, the misspelling `EMULATIONSSTATION`), in every
   message (the Japanese description of the button swap names it too);
3. stops on a Batocera translation of a message naming MiSTerStation that
   does not name it, unless the language's extra file replaces it: an
   entry marked `# replaces Batocera's translation` wins over Batocera's
   (with the usual `# machine translation, to review` mark, and a comment
   saying why). The replacements: translations naming EmulationStation
   "ES" (Hungarian, Italian, Japanese, Romanian), with a transliteration
   or a translation of the name (Korean 에뮬레이션스테이션, Swedish
   EMULERINGSSTATIONEN), "the emulator" or "the interface" (Arabic,
   Czech, Hebrew, Vietnamese, Simplified Chinese), no name at all
   (Spanish SALIR, the Japanese and Romanian hide and swap labels), or a
   grammar that fits only EmulationStation's name (Catalan D’, Hungarian
   AZ before a vowel). The Japanese MUSIC VOLUME and FRONTEND MUSIC
   (Batocera's `ES-BGM`) lose the abbreviation the same way;
4. checks the extra translations of a message naming MiSTerStation name
   it too.

Eight languages that had no extra file (`ar`, `ca`, `cs_CZ`, `he`, `hu`,
`ro_RO`, `sv_SE`, `vi_VN`) now have one holding only these replacements
(1 to 4 entries). Every replacement keeps the rest of Batocera's
translation, and uses only characters the language's catalog already
had (no new glyph). A unit test
(`bundled_translations_name_misterstation`) checks that every bundled
translation of a message naming MiSTerStation names it and that none
names EmulationStation, except the RetroPie wiki's title in the
screensaver's note on events ("Retropie/Emulationstation Wiki", a
document, kept).

## Translations Batocera lacks

The owner's decision: an agent translates the messages Batocera does not
translate into the main languages, every translation marked for review.

* **Source**: `scripts/locale-extra/<language>.po`, hand-maintained
  gettext files (one per language, with the catalog's `Plural-Forms`),
  outside `resources/` so they are not installed. `gen-locale.py` merges
  them into `resources/locale/<language>/misterstation.po`; regenerating
  from Batocera never loses them, and **Batocera's translation wins**
  when both exist (an extra entry Batocera now translates is listed as
  unused by `--report`), except for a message with a context
  (`msgctxt`), which takes the extra file's translation of that context
  first: Batocera only has the word with its other meaning.
* **Checks** (the generator stops on an error): every value of the
  message is in the translation (as many `{}`, or all numbered `{0}`..
  `{N-1}` to reorder them), a plural entry has the same `msgid_plural`
  and the language's number of forms, each form with the message's
  values; an entry translated twice is an error.
* **Review marks**: every agent translation is preceded by the translator
  comment `# machine translation, to review`. Fuzzy flags are not used:
  the loader (like `msgfmt`) drops fuzzy entries, and the translations
  must be shown. The bundled catalog keeps no per-message comment (it is
  read on the DE10-Nano); the mark lives in the source file.
* **How a reviewer marks one reviewed**: correct the `msgstr` in
  `scripts/locale-extra/<language>.po` if needed, delete its `# machine
  translation, to review` line (optionally write `# reviewed by
  human:<id>` instead), run `scripts/gen-locale.py <batocera checkout>
  <batocera 43.1 checkout>` and commit both files. `grep -c "machine translation, to review"
  scripts/locale-extra/*.po` counts what is left to review.
* **Adding messages or languages**: `scripts/gen-locale.py <batocera
  checkout> <batocera 43.1 checkout> --missing <language>` prints the messages still untranslated
  in a language as a `.po` skeleton, each with the source line that uses
  it (`#: src/...`); fill it into the extra file. `--report` lists, per
  language with an extra file, what is left untranslated.
* **Extraction**: the generator reads every `.rs` file of `src/` but the
  test files, and cuts the inline test modules (`#[cfg(test)] mod x {
  }`, braces matched) out; a string continued over lines (a backslash
  before the newline) and a call `rustfmt` wrote with a trailing comma
  are found too. Before this, a file declaring `#[cfg(test)] mod tests;`
  near its top lost every message after it (the content installer's),
  and the long multi-line messages of the MiSTer screens were missed;
  the messages found since were translated with the rest. A help prompt
  is found with its button a literal (`("a", "select")`) or the
  installation's confirm or cancel button
  (`input_config::button_ok()`, `button_back()`): since the buttons
  follow the installation, those prompts (back, close, cancel, add star,
  accept result) were no longer extracted, so a regeneration would have
  dropped their translations; the image viewer's zoom prompt was found
  with them. A button's help text (the second argument of `add_button`
  and `ButtonComponent::new`, the prompt shown while the button is
  focused: `accept`, `go back`, `select all`, `discard changes`...) is
  found too (2026-11-11). A message must be written as a literal in the
  call: the relative dates' `{} day ago`... were passed through a closure
  and missed, they are now written in each `ngettext_above_one` call.
* **Style**: ES's uppercase menu labels stay uppercase (Latin and
  Cyrillic), the lowercase help prompts follow each catalog's style
  (Batocera writes them uppercase in the Latin and Cyrillic languages),
  terms are
  Batocera's in the same language (its SETTINGS, CONTROLLER, NETWORK,
  WI-FI, COLLECTION...), product and technical names are kept (MiSTer,
  MAIN_MISTER, MISTER.INI, SSH, FTP, CIFS, RTC, ZAPAROO...), menu rows
  aim at 1.5 times the English at most (a few longer labels remain, as in
  Batocera's catalogs; the menus cut a row's label with "..."), country
  names are the usual short names of the language.
* **Glyphs**: every character of the ten catalogs is in the bundled
  fonts (ES's menu font, `latin-greek-cyrillic.ttf`, `cjk.ttf`,
  `hangul.ttf`), checked against their `cmap` tables: the Japanese and
  Chinese translations use JIS X 0208 and GB2312 level 1 characters
  already in `cjk.ttf`, so the subsets were not regenerated.
* **License**: the translations are MiSTerStation's own work, under the
  project's license; Batocera's stay credited as before.

Coverage, of 1,916 messages (every extra translation to review):

| Language | From Batocera (703116c6a + 43.1) | Extra (to review) | Left in English |
|---|---|---|---|
| French (`fr`) | 1,113 (1,100 + 13) | 792 | 11 |
| German (`de`) | 1,113 (1,100 + 13) | 786 | 17 |
| Spanish (`es`) | 1,107 (1,093 + 14) | 792 | 17 |
| Italian (`it`) | 1,102 (1,091 + 11) | 795 | 19 |
| Portuguese, Brazil (`pt_BR`) | 1,113 (1,100 + 13) | 786 | 17 |
| Portuguese, Portugal (`pt_PT`) | 1,113 (1,100 + 13) | 786 | 17 |
| Japanese (`ja_JP`) | 1,108 (1,095 + 13) | 791 | 17 |
| Korean (`ko`) | 1,102 (1,089 + 13) | 797 | 17 |
| Simplified Chinese (`zh_CN`) | 1,107 (1,094 + 13) | 792 | 17 |
| Russian (`ru_RU`) | 1,104 (1,093 + 11) | 793 | 19 |

Left in English: messages Batocera shows in English too (the key mapping
editor's `HOTKEY + START`.. `HOTKEY + WEST`, the `gamecarousel` view
style, the EJECT DRIVE texts, the `manual input` help text), and, in the
languages other than French, a few messages added since their extra file
was written (`Config`, `Core provided`, `Square pixel`, the log levels).
The 25 other languages keep Batocera's coverage (191 to 1,115 messages),
with MiSTerStation's name in eight of them from their extra file (see
"MiSTerStation's name").
Points the translators flagged for the reviewers: the word used for
"mapping" (each language picked one of its catalog's terms), SAFEGUARDS
(the Linux update's checks), MAIN'S DEFAULT; for the system screens'
templates: the gender of short status labels whose subject the English
leaves out (MOUNTED: a share; NOT SET, NOT FITTED: the clock; NOT
GENERATED YET: the host keys), the counted messages (`{} FILES TO
UPDATE`, `AND {} MORE FILES`: neutral forms such as "FILES TO UPDATE: {}"
in the languages whose nouns follow the number), the option values
(`low`/`high`/`max` agreeing with Batocera's `medium`), BLUETOOTH POWER
FAILED (on or off), the controller mapping introduction (adapted from
Batocera's, whose text names the south button where ES's English names
the east one), and the Japanese, Chinese and Korean templates that
reorder their values (`{0}`, `{1}`).

## Feature catalogs

Batocera translates the labels of `es_features.cfg` (feature names,
descriptions, choices, groups, submenus) with `pgettext("game_options",
...)`[^bato-menu-features]. Their translations are not in Batocera ES's
catalogs but in batocera.linux's `batocera-es-system` package
(`locales/<language>/batocera-es-system.po`, msgctxt `game_options`,
about 3,500 messages per language)[^bato-es-system], which Batocera's Linux build merges
into `emulationstation2.mo` with `msgcat`; its Windows build loads them as
`es-features.po` next to `emulationstation2.po`, the feature file first so
the UI catalog wins on the same key[^bato-locale].

* **Loading** (`locale::tr_game_option`): the option menus
  (`gui_system_options`: ADVANCED SYSTEM OPTIONS, ADVANCED GAME OPTIONS,
  GAME SETTINGS' defaults) translate every label through it, and "Current
  setting" through `tr` (`_()` in Batocera). The feature catalog of the
  UI language is looked for, in Batocera's order, as
  `:/locale/<language>/es-features.po`, `:/locale/<language>/LC_MESSAGES/`,
  `:/locale/lang/<language>/`, `:/locale/lang/<language>/LC_MESSAGES/`,
  the same four with the short language, then
  `:/es_features.locale/<language>/` and `<short language>/` (the
  resource lookup: home, exe dir, cwd), parsed by the same `.po` parser
  and kept, once per language.
* **Lookup order** (Batocera's merged table): the UI catalog in the
  `game_options` context, the feature catalog in that context, the UI
  catalog without context, the feature catalog without context (or a
  translation of the same text in another context), then the UI catalog's
  translations in other contexts.
* **Not bundled**: batocera.linux is LGPL-3.0 (its `COPYING`), like the
  `es_systems.yml` data the project chose not to reuse[^decisions], and
  `es_features.cfg`, which these catalogs translate, is not shipped
  either: a user who installs Batocera's `es_features.cfg` can install
  its catalogs the same way (`~/.emulationstation/resources/locale/fr/es-features.po`).
  `scripts/gen-locale.py --features <batocera.linux checkout> <dir>`
  writes them, from `batocera-es-system.po`, as `<dir>/<language>/es-features.po`
  with the `game_options` translations only (no comments, no untranslated
  or fuzzy entries): 330-390 KB per language (French: 337 KB and 3,491
  messages, from a 529 KB source file), none for `uk_UA` (no
  `game_options` translation).
* **Free when unused**: in English nothing is looked up; in another
  language the catalog is only looked for (at most 10 resource paths, 3
  `stat`s each, once per language) and parsed when an options menu shows
  its first non-empty label; plain UI strings (`tr`) never touch it.
  Measured with the French catalog (337 KB): 9-11 ms of parsing on the
  x86-64 development PC (estimated at 100-150 ms on the DE10-Nano), a
  2.2 MB heap peak during the parse and 630 KB kept for the process
  lifetime, once per language.
* **Deliberate difference**: in Batocera the merged table also lets any
  plain UI string fall back to a feature translation; here only the
  option labels see the feature catalog, so that it stays unloaded until
  an options menu opens (MiSTerStation's UI strings are ES's, which the UI
  catalogs translate).

## Language picker and reload (T5)

LANGUAGE (REGION) saves `system.language` (the `Language` setting), loads
the new catalog, flags the views for a reload (sort names, filters, theme
`lang` filters, help bars) and, once UI SETTINGS has closed, replaces the
main menu by a new one built in the new language (Batocera's
`reloadGuiMenu`)[^bato-menu]. Batocera's Linux build asks for a restart
because libintl reads the language at startup; the internal catalogs
switch at once, as Batocera's Windows build does. The catalog of the
`Language` setting is loaded at startup, after the settings. On a
Batocera installation `system.language` is `batocera.conf`'s key and the
startup language Batocera's (the environment its launcher sets from it,
else that key): see the [installation notes](batocera-installation.md).

UI SETTINGS (T5) and, on a Batocera installation, SYSTEM SETTINGS show
the same row (`gui_menu::add_language_row`, one builder since
2026-11-16: the two copies had drifted, REF-3); each menu passes what
it rebuilds after a change (UI SETTINGS: the main menu at once, SYSTEM
SETTINGS: when it closes). A change is Batocera's
`language_choice->changed()`: the selection differs from the entry the
menu opened with. An alias Batocera accepts (`fr`, `en`, `es`, `ko`)
selects its entry and is kept while that entry stays selected (the UI
SETTINGS copy compared with the raw value: the first close rewrote it
and reloaded every view, Q-11;
`an_alias_language_is_kept_while_its_entry_stays_selected`).

## Localized dates

* The default date format of game dates (`DateTimeComponent` without a
  theme `format`) is the language's: Batocera uses the system locale's
  `D_FMT`[^bato-time]; MiSTer Linux has no locales, so the port keeps the
  C library's `D_FMT` of each language's main locale (`%d.%m.%Y` in
  German, `%Y年%m月%d日` in Japanese...), ES's `%m/%d/%Y` in English.
* The relative dates ("2 days ago", "never", "unknown") are plural-aware
  messages.
* The metadata editor keeps ES's `%m/%d/%Y` (its fields are edited by
  position).

## Right-to-left layout (T3)

Only with an Arabic or Hebrew UI language (`locale::is_rtl`, Batocera's
`isRTL`: the language starts with `ar` or `he`):

* **Text**: `Font::build_text_cache` puts each line in display order
  (`rtl::visual`): Arabic letters shaped into their isolated, initial,
  medial or final presentation forms (and lam-alef ligatures), then the
  Unicode bidirectional algorithm (`unicode-bidi`[^unicode-bidi], FriBidi
  in Batocera[^bato-font]) with the paragraph direction from the first
  strong character, brackets mirrored in right-to-left runs. A line
  without right-to-left characters is untouched, so Latin game names keep
  their order. As in Batocera, sizes and wrapping are measured on the
  logical text.
* **Menus**[^bato-menu-component]: each menu row is mirrored
  (`ComponentListRow::add_element` puts every new element first, as
  Batocera's `addElement`; the row's input and focus go to its leftmost
  element, the value), row labels are right aligned (`Alignment::start()`
  in the menus), left-aligned group headers too, submenu arrows point
  left, the message box text is right aligned, and the help bar lists its
  prompts from right to left, each label before its icon[^bato-help].
  ES's switch images are not mirrored (they contain the words ON and OFF;
  Batocera mirrors its own icon-only images).
* **LANGUAGE list**: in a left-to-right UI the Arabic and Hebrew names are
  put in display order when the list is built (Batocera's forced
  `processRTLText`).
* **Fonts**: Hebrew is in ES's menu font; Arabic presentation forms come
  from the bundled `arabic.ttf` (T4).

## Cost

| Item | Off (English, LTR languages) | On |
|---|---|---|
| `tr`, `tr_ctx`, `ngettext` | one atomic load and a branch, returns its argument | one SipHash of the English string per string built (menu construction, not per frame) |
| Catalog | not read | read and parsed once when selected: a ~30 KB file; estimated (not yet measured on the DE10-Nano) at a few ms on a desktop and 20-40 ms on the DE10-Nano, and about 60 KB of RAM (strings and maps) per language loaded |
| `is_rtl` in `build_text_cache` | one relaxed atomic load | one scan for right-to-left characters per text build; shaping and the bidi pass (a few small vectors) only for lines that have them |
| `unicode-bidi` | linked, never called | see above; adds 44 KB to the ARMv7 binary (measured) |
| Language switch | | one catalog parse (first time), the main menu rebuilt, the views reloaded (as any reload) |
| Completed catalogs (ten languages) | | 121-160 KB (French: 132 KB, 118 KB before Batocera 43.1's and the newly routed messages): estimated at 80-160 ms of parsing on the DE10-Nano and about 250 KB of RAM per language loaded |
| Templates of the system screens, option values | `locale::fmt` instead of `format!`: one string built per message, as before | one lookup more per message or option row, when it is built (never per frame) |
| WI-FI COUNTRY list | the table's order, 249 short strings copied as before | 249 lookups and a sort of 249 names (a folded copy per comparison) when the Wi-Fi rows are built, never per frame |
| Keyboard word keys | | two lookups when the keyboard is built, one or two per key press |
| Feature catalog (`es-features.po`) | not looked for | looked for (up to 10 resource paths) and parsed when an options menu shows its first label in that language, then kept: Batocera's French catalog (337 KB) takes 9-11 ms on a PC (estimated 100-150 ms on the DE10-Nano), 2.2 MB of heap at the peak and 630 KB kept; one or two more lookups per option label, when the menu is built |

No thread, timer or file is opened for translation outside the language
switch, startup and the first options menu shown in a language.

## Deliberate differences

* Catalogs keyed on ES's English, not Batocera's (owner's decision); the
  English UI is ES's text, byte for byte.
* The WI-FI COUNTRY names are translated and sorted in the language;
  Batocera shows its English list.
* Ten languages are completed with MiSTerStation's own translations
  (under review); Batocera leaves its own messages untranslated where its
  translators haven't reached them.
* Generic plural-rule evaluation instead of Batocera's 19 hard-coded
  rules; fuzzy entries are not used (Batocera's Windows parser uses them,
  its Linux `.mo` files don't).
* The language switches without a restart (Batocera Linux restarts).
* Dates: a per-language `D_FMT` table instead of the system locale.
* GuiMsgBox recognizes translated button names for its icon and "b"
  button (Batocera compares translated strings itself).
* Batocera's feature catalogs are not bundled (batocera.linux is
  LGPL-3.0) and only answer the option labels, not every UI string (see
  [Feature catalogs](#feature-catalogs)).

## ES bugs fixed

None in this area.

## Deferred

* The extra translations are machine translations to review (see
  above); the other 25 languages have no extra file yet.
* Texts Batocera translates that the port still builds in English: the
  collection folders' generated description (`This collection is
  empty.`, `This collection contains %i game:%s`, `None`, `Various`:
  ES's text, written into the folder's metadata), the splash screen's
  `Loading system config...` and `Preloading UI`, the file tags' names
  (`SLOW`, `NOT WORKING`...), and the screen reader's switch states;
  listed in [follow-ups](follow-ups.md).
* The system backends' error texts (`{}` values of the MiSTer screens'
  messages: process failures, `wpa_supplicant` replies, file errors) stay
  in English, as the system's own messages do.

## Verification

* `core::locale` tests: `.po` parsing (continuations, escapes, fuzzy and
  obsolete entries), contexts, plural rules (French, Russian, Arabic,
  Czech, Slovenian expressions), templates, date formats, RTL languages,
  the bundled German and Hebrew catalogs loaded through the language
  setting, and every bundled catalog's placeholders and plural rule.
* `core::resources::rtl` tests: Latin text untouched, Hebrew reversal with
  mirrored brackets and numbers, per-line reordering, Arabic contextual
  forms and lam-alef, label alignment.
* `core::locale` tests on the extra translations: every bundled
  catalog's templates keep every value of the English (`{}` counted and
  numbered as `locale::fmt` fills them); every
  `scripts/locale-extra/*.po` entry keeps its values, has the bundled
  catalog's number of plural forms, and is in the bundled catalog (the
  generator ran); the ten languages have an extra file.
* `core::locale` test `every_source_message_is_translated_in_french`:
  every message the sources pass to `tr`, `tr_ctx`, `n_` and `ngettext`
  as a literal (found by a scanner of the Rust sources that skips
  comments, raw strings and inline test modules, checked by its own test
  against the generator's rules) is translated in the bundled French
  catalog, but a listed handful Batocera shows in English too: a message
  added or reworded without running the generator with both Batocera
  checkouts fails it. Batocera's catalogs are not read by the test (the
  checkouts are not part of the repository); `gen-locale.py --report`
  lists, per language, what is left untranslated.
* System screens: the English of each rewritten message is checked
  against the former pieces (the service states, every Wi-Fi command's
  failure, the Samba password rule against the backend's uppercased
  error; the screens' existing tests keep their English messages), and a
  test catalog fills the Wi-Fi templates. `gui_menu` test: in French,
  POWER SAVER MODES and SAVE METADATA list the translated values and
  `es_settings.cfg` gets ES's (`always`). Every character of the ten
  catalogs was checked against the bundled fonts' `cmap` tables again.
* Keyboard test: with a catalog, the RESET and CANCEL keys show their
  translation and still reset and cancel. Countries test: English keeps
  the table's order; translated names are sorted again (`Allemagne`
  after `Algeria`, `Égypte` between `Ecuador` and `Espagne`).
* Headless captures of the main menu and OTHER SETTINGS in German,
  Russian and Japanese show the extra translations fitting their rows.
* `gui_menu` test: choosing a language in UI SETTINGS saves it, loads its
  catalog, reloads the views and rebuilds the main menu in it.
* Feature catalogs: `core::locale` tests of the lookup order (UI catalog
  context, feature catalog context, plain translations, other contexts),
  untranslated and fuzzy entries left out, nothing looked up in English,
  for an empty label or by `tr`, the catalog loaded at the first label
  needing it and once per language, Batocera's ten paths in order; a
  `gui_system_options` test shows the names, choices, descriptions,
  submenu label and title and "Current setting" of ADVANCED SYSTEM
  OPTIONS translated from a feature catalog in the home's resources.
* The English reference tests and the screen comparisons are unchanged
  (no catalog in English: system 2988, game list 3379, menu 6038 differing
  pixels, the same as before). Headless captures of the main menu and UI
  SETTINGS in German, Japanese, Arabic and Hebrew show every translated
  label fitting its row; menu titles longer than the menu are cut with
  "..." as ES cuts long titles (German and Japanese UI SETTINGS).

[^features]: Inventory of Batocera EmulationStation features
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^bato-locale]: Batocera LocaleES.cpp
[^bato-locale-dir]: Batocera's gettext catalogs
[^bato-43-locale-dir]: Batocera 43.1's gettext catalogs
[^bato-font]: Batocera Font.cpp (processRTLText)
[^bato-menu]: Batocera GuiMenu.cpp (LANGUAGE picker)
[^bato-menu-component]: Batocera MenuComponent.cpp
[^bato-help]: Batocera HelpComponent.cpp
[^bato-time]: Batocera TimeUtil.cpp
[^bato-keyboard]: Batocera GuiTextEditPopupKeyboard.cpp
[^bato-menu-features]: Batocera GuiMenu.cpp (addFeatureItem, addFeatures: game_options translations)
[^bato-es-system]: batocera.linux's feature catalogs (batocera-es-system, LGPL-3.0)
[^unicode-bidi]: unicode-bidi 0.3.18
[^resources]: Core resources porting notes (fonts)
