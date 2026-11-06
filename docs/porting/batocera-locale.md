---
type: Porting Notes
title: Batocera UI translation, right-to-left layout and language switching
description: How MiSTerStation translates its UI through gettext catalogs keyed on ES's English (re-keyed from Batocera's translations and completed with its own translations, under review, for ten languages), lays out Arabic and Hebrew right to left, and switches language from the LANGUAGE picker, with the costs and the differences from Batocera.
tags: [batocera, locale, translation, gettext, rtl, bidi, fonts]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-06T06:17:51Z }
sources:
  - { id: features, resource: /research/batocera/features.md, title: "Inventory of Batocera EmulationStation features" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: bato-locale, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/LocaleES.cpp, title: "Batocera LocaleES.cpp" }
  - { id: bato-locale-dir, resource: https://github.com/batocera-linux/batocera-emulationstation/tree/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/locale/lang, title: "Batocera's gettext catalogs" }
  - { id: bato-font, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/resources/Font.cpp, title: "Batocera Font.cpp (processRTLText)" }
  - { id: bato-menu, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp, title: "Batocera GuiMenu.cpp (LANGUAGE picker)" }
  - { id: bato-menu-component, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/MenuComponent.cpp, title: "Batocera MenuComponent.cpp" }
  - { id: bato-help, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/HelpComponent.cpp, title: "Batocera HelpComponent.cpp" }
  - { id: bato-time, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/utils/TimeUtil.cpp, title: "Batocera TimeUtil.cpp" }
  - { id: bato-keyboard, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/guis/GuiTextEditPopupKeyboard.cpp, title: "Batocera GuiTextEditPopupKeyboard.cpp" }
  - { id: unicode-bidi, resource: https://crates.io/crates/unicode-bidi/0.3.18, title: "unicode-bidi 0.3.18" }
  - { id: resources, resource: /porting/core-resources.md, title: "Core resources porting notes (fonts)" }
---

# Batocera UI translation, right-to-left layout and language switching

Features T2 (translation), T3 (right-to-left layout) and the catalog side
of T5 (LANGUAGE picker) of the
[Batocera inventory](/research/batocera/features.md)[^features]; T4's
bundled fallback fonts, which translated menus need on MiSTer Linux, are
in the [core resources notes](/porting/core-resources.md)[^resources].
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
* **Comparisons on labels**: GuiMsgBox picks its icon and its "b" button
  from the button names; it now accepts the English and the translated
  "YES", "OK" and "NO".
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

## Re-keying Batocera's translations

`scripts/gen-locale.py <batocera checkout>` extracts the messages of the
sources (`tr`, `tr_ctx`, `n_`, `ngettext`, help prompt actions; 746
messages), writes the template `resources/locale/misterstation.pot`, and
for each of Batocera's 35 languages[^bato-locale-dir] writes the
translated messages only:

1. Batocera's msgid identical to ES's, then identical once Batocera's
   placeholders are written `{}`, then identical ignoring case (ES's
   lowercase help prompts, Batocera's uppercase ones);
2. ES's message with its punctuation removed (`Rating: `, `PLEASE
   WAIT...`): Batocera's translation of the stem, with the punctuation;
3. `scripts/locale-map.tsv`: 24 ES messages Batocera reworded in the same
   place with the same meaning (`UI SETTINGS` → `USER INTERFACE SETTINGS`,
   `SCREENSAVER BEHAVIOR` → `SCREENSAVER TYPE`, `{} GAME AVAILABLE` → `%i
   GAME`...);
4. anything else stays untranslated (no guessing) unless
   `scripts/locale-extra/<language>.po` translates it (see below). A
   Batocera translation whose placeholders don't match the message is
   left out too.

Coverage from Batocera: 497 of 1,016 messages in the complete Batocera
languages (de, fr, pt_BR, ar...), down to 117 for nn_NO; 249 of the
messages are the WI-FI COUNTRY names and most of the others are
MiSTerStation's own (MiSTer system screens, controller mappings, web API,
Zaparoo, screen reader). Sizes: 6-40 KB per catalog with Batocera's
translations only, 58-77 KB for the ten completed languages, 1.4 MB for
the 35, plus a 38 KB template. The
translators' work is MIT-licensed by Batocera; each catalog names
Batocera's translators in its header and `LICENSES/batocera-locale.txt`
lists them with the license.

## Translations Batocera lacks

The owner's decision: an agent translates the messages Batocera does not
translate into the main languages, every translation marked for review.

* **Source**: `scripts/locale-extra/<language>.po`, hand-maintained
  gettext files (one per language, with the catalog's `Plural-Forms`),
  outside `resources/` so they are not installed. `gen-locale.py` merges
  them into `resources/locale/<language>/misterstation.po`; regenerating
  from Batocera never loses them, and **Batocera's translation wins**
  when both exist (an extra entry Batocera now translates is listed as
  unused by `--report`).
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
  human:<id>` instead), run `scripts/gen-locale.py <batocera checkout>`
  and commit both files. `grep -c "machine translation, to review"
  scripts/locale-extra/*.po` counts what is left to review.
* **Adding messages or languages**: `scripts/gen-locale.py <batocera
  checkout> --missing <language>` prints the messages still untranslated
  in a language as a `.po` skeleton, each with the source line that uses
  it (`#: src/...`); fill it into the extra file. `--report` lists, per
  language with an extra file, what is left untranslated.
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

Coverage, of 1,016 messages (all complete, every extra translation to
review):

| Language | From Batocera | Extra (to review) |
|---|---|---|
| French (`fr`) | 497 | 519 |
| German (`de`) | 497 | 519 |
| Spanish (`es`) | 492 | 524 |
| Italian (`it`) | 490 | 526 |
| Portuguese, Brazil (`pt_BR`) | 497 | 519 |
| Portuguese, Portugal (`pt_PT`) | 497 | 519 |
| Japanese (`ja_JP`) | 497 | 519 |
| Korean (`ko`) | 490 | 526 |
| Simplified Chinese (`zh_CN`) | 493 | 523 |
| Russian (`ru_RU`) | 490 | 526 |

The 25 other languages keep Batocera's coverage (117 to 497 messages).
Points the translators flagged for the reviewers: the word used for
"mapping" (each language picked one of its catalog's terms), SAFEGUARDS
(the Linux update's checks), MAIN'S DEFAULT, and the labels that an
English template wraps (`COULD NOT {}` in the MiSTer screens, see
Deferred), translated as infinitives or noun phrases.

## Language picker and reload (T5)

LANGUAGE (REGION) saves `system.language` (the `Language` setting), loads
the new catalog, flags the views for a reload (sort names, filters, theme
`lang` filters, help bars) and, once UI SETTINGS has closed, replaces the
main menu by a new one built in the new language (Batocera's
`reloadGuiMenu`)[^bato-menu]. Batocera's Linux build asks for a restart
because libintl reads the language at startup; the internal catalogs
switch at once, as Batocera's Windows build does. The catalog of the
`Language` setting is loaded at startup, after the settings.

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
| Completed catalogs (ten languages) | | about twice the size of Batocera's part (58-77 KB): parse time and RAM about doubled, estimated at 40-80 ms on the DE10-Nano and about 120 KB of RAM per language loaded |
| WI-FI COUNTRY list | the table's order, 249 short strings copied as before | 249 lookups and a sort of 249 names (a folded copy per comparison) when the Wi-Fi rows are built, never per frame |
| Keyboard word keys | | two lookups when the keyboard is built, one or two per key press |

No thread, timer or file is opened for translation outside the language
switch and startup.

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

## ES bugs fixed

None in this area.

## Deferred

* The extra translations are machine translations to review (see
  above); the other 25 languages have no extra file yet.
* Messages still built in English from pieces, so no catalog entry
  reaches them: in the MiSTer system screens, `format!` messages and
  status labels (`COULD NOT {} ...`, `STARTING {}...`, `{} ENABLED`,
  `NOTHING TO {}`, `CONNECTED TO {}`, `WRONG KEY FOR {}`, `NOT
  CONNECTED`, `ADAPTER DISABLED`... in `services.rs`, `security.rs`,
  `storage.rs`, `updates.rs`, `date_time.rs`, `ini_settings.rs`,
  `bluetooth.rs`, `controllers.rs`, `network.rs` of
  `src/app/guis/mister/`, and a few in `content_installer.rs` and
  `zaparoo.rs`), and ES's option values listed as identifiers (power
  saver modes, SAVE METADATA's `on exit` / `always` / `never`, transition
  styles...). They need rewriting into one template per case, as done for
  the rest of the UI, before they can be translated.
* Batocera's `es_features` catalogs (emulator option names) are not
  loaded: the feature names come from `es_features.cfg` as text.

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
* Keyboard test: with a catalog, the RESET and CANCEL keys show their
  translation and still reset and cancel. Countries test: English keeps
  the table's order; translated names are sorted again (`Allemagne`
  after `Algeria`, `Égypte` between `Ecuador` and `Espagne`).
* Headless captures of the main menu and OTHER SETTINGS in German,
  Russian and Japanese show the extra translations fitting their rows.
* `gui_menu` test: choosing a language in UI SETTINGS saves it, loads its
  catalog, reloads the views and rebuilds the main menu in it.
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
[^bato-font]: Batocera Font.cpp (processRTLText)
[^bato-menu]: Batocera GuiMenu.cpp (LANGUAGE picker)
[^bato-menu-component]: Batocera MenuComponent.cpp
[^bato-help]: Batocera HelpComponent.cpp
[^bato-time]: Batocera TimeUtil.cpp
[^bato-keyboard]: Batocera GuiTextEditPopupKeyboard.cpp
[^unicode-bidi]: unicode-bidi 0.3.18
[^resources]: Core resources porting notes (fonts)
