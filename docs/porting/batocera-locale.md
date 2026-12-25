---
type: Porting Notes
title: "Batocera UI translation, right-to-left layout and language switching"
description: "Where MiSTerStation's translations come from, how to review or add some, and how it lays out Arabic and Hebrew and changes language without a restart."
tags: [batocera, locale, translation, gettext, rtl, bidi, fonts]
status: draft
sources:
  - { id: resources, resource: "/porting/core-resources.md", title: "Core resources porting notes (fonts)" }
  - { id: bato-locale, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/LocaleES.cpp", title: "Batocera LocaleES.cpp" }
  - { id: bato-font, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/resources/Font.cpp", title: "Batocera Font.cpp (processRTLText)" }
  - { id: unicode-bidi, resource: "https://crates.io/crates/unicode-bidi/0.3.18", title: "unicode-bidi 0.3.18" }
  - { id: bato-menu, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp", title: "Batocera GuiMenu.cpp (LANGUAGE picker)" }
  - { id: bato-screensaver, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiGeneralScreensaverOptions.cpp", title: "Batocera GuiGeneralScreensaverOptions.cpp (option values)" }
  - { id: bato-keyboard, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/guis/GuiTextEditPopupKeyboard.cpp", title: "Batocera GuiTextEditPopupKeyboard.cpp" }
  - { id: bato-locale-dir, resource: "https://github.com/batocera-linux/batocera-emulationstation/tree/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/locale/lang", title: "Batocera's gettext catalogs" }
  - { id: bato-43-locale-dir, resource: "https://github.com/batocera-linux/batocera-emulationstation/tree/2c29a330e487210a7d51ad2650bb7b280ea44c86/locale/lang", title: "Batocera 43.1's gettext catalogs" }
  - { id: bato-menu-features, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp", title: "Batocera GuiMenu.cpp (addFeatureItem, addFeatures: game_options translations)" }
  - { id: bato-es-system, resource: "https://github.com/batocera-linux/batocera.linux/tree/3f82d70ed39011cbd642c75fae1cc42a3d56cbfe/package/batocera/emulationstation/batocera-es-system/locales", title: "batocera.linux's feature catalogs (batocera-es-system, LGPL-3.0)" }
  - { id: bato-time, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/utils/TimeUtil.cpp", title: "Batocera TimeUtil.cpp" }
  - { id: bato-menu-component, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/MenuComponent.cpp", title: "Batocera MenuComponent.cpp" }
  - { id: bato-help, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/HelpComponent.cpp", title: "Batocera HelpComponent.cpp" }
---

# Batocera UI translation, right-to-left layout and language switching

MiSTerStation speaks the languages Batocera's EmulationStation does, 35
catalogs in all. **Catalogs are keyed on ES's English strings**, so that the
English UI is ES's text, byte for byte. The bundled fallback fonts that
translated menus need on MiSTer Linux are in the
[core resources notes](core-resources.md)[^resources].

## Module mapping

| Batocera | Rust |
|---|---|
| `EsLocale`, `_()`, `pgettext`, `ngettext`[^bato-locale] | `core::locale`: `tr`, `tr_ctx`, `ngettext`, `Catalog`, `PluralExpr` |
| `N_()` | `locale::n_` (marks messages kept in tables) |
| `Utils::String::format(_("%s ..."))` | `locale::fmt(tr("{} ..."), &[&value])` |
| `EsLocale::isRTL()` | `locale::is_rtl()` |
| `Font::processRTLText` (FriBidi)[^bato-font] | `core::resources::rtl::visual` (shaping and `unicode-bidi`[^unicode-bidi]) |
| `Utils::Time::getSystemDateFormat` | `locale::date_format` |
| `locale/lang/<lang>/.../emulationstation2.po` | `resources/locale/<lang>/misterstation.po` (generated) |
| `pgettext("game_options", ...)` | `locale::tr_game_option` |
| LANGUAGE (REGION), `reloadGuiMenu`[^bato-menu] | `gui_menu::add_language_row`, `reopen_main_menu` |

## Catalogs

* **Format**: gettext `.po`, read by our own parser. Fuzzy and untranslated
  entries are left out. The `Plural-Forms` expression is evaluated, so any
  language's rule works; Batocera compares it with 19 known texts.
* **Place**: `:/locale/fr_FR/misterstation.po`, then `fr`, through the
  resource lookup. A user can put a catalog in
  `~/.emulationstation/resources/locale/` (on a MiSTer,
  `/media/fat/misterstation/.emulationstation/resources/locale/`), where it
  hides the shipped one. Catalogs are plain files, not in the program: a
  program replaced alone shows its new messages in English.
* **Contexts**: a translation with a context also serves its plain message
  when there is no other (Batocera's rule).
* **Plurals**: a missing form falls back to English. `ngettext_above_one`
  keeps ES's English rule, plural above one ("0 GAME SKIPPED").
* **Templates**: values are placed with `{}`, or `{0}`, `{1}` when a
  language needs another order.
* **Memory**: a catalog is read once and kept for the life of the program;
  `tr` returns a reference into it and allocates nothing.

## What goes through the catalog

* Menu labels, titles, buttons, messages, help prompts, and the labels of
  tables (input names, metadata, filters, sorts).
* **Option values** that ES shows as their identifier (`disabled`,
  `on exit`, `Kiosk`...) are translated on the screen and stored unchanged
  in `es_settings.cfg`[^bato-screensaver].
* **Whole messages, never pieces**: `COULD NOT ENABLE {}` and `COULD NOT
  DISABLE {}` are two messages, because a verb put in a hole cannot be
  translated in every language.
* Two words of `MiSTer.ini` that Batocera translates in another sense (INPUT,
  FULL) have the context `mister.ini`.
* The Wi-Fi countries, sorted again by their translated name; Batocera shows
  its English list.
* The word keys of the on-screen keyboard (RESET, CANCEL)[^bato-keyboard],
  whose layout follows the language.
* A theme's `translate()`.

Not translated: names of games, systems, themes and files, log messages, the
command line's help, technical names (SSH, HDMI...), the errors of the
system's own programs, and the list of languages, each in its own name. The
message box recognizes the translated YES, OK and NO for its icon and its
`B` button.

## Where the translations come from

`scripts/gen-locale.py <batocera checkout> <batocera 43.1 checkout>` reads
the messages of the sources (about 2,660), writes the template
`resources/locale/misterstation.pot` and one catalog per language. A message
must be a literal in the call to be found. For each one it looks in
Batocera's catalogs, at the commit the port follows[^bato-locale-dir] and at
version 43.1[^bato-43-locale-dir], for:

1. the same text, then the same with Batocera's placeholders, then the same
   ignoring case;
2. the text without its punctuation (`Rating: `);
3. the entry of `scripts/locale-map.tsv`, messages that Batocera reworded in
   the same place (`UI SETTINGS`, `USER INTERFACE SETTINGS`);
4. else `scripts/locale-extra/<language>.po`, or the message stays in
   English. Nothing is guessed.

When both checkouts match as closely, 43.1 wins, so the UI reads as
the current Batocera does. Translations whose placeholders differ are left
out.

The translators' work is under Batocera's MIT license:
`LICENSES/batocera-locale.txt` lists them, and each catalog names them.

### MiSTerStation's name

The UI says MiSTerStation where ES and Batocera say EmulationStation, in
every language (`QUIT MISTERSTATION`). The generator looks such a message up
under EmulationStation's name and puts ours in the translation. It stops on
a translation that names neither ("the emulator", "ES", a transliteration),
unless the extra file replaces it with an entry marked `# replaces
Batocera's translation`.

### Translations Batocera lacks

The messages that only MiSTerStation has (MiSTer's system screens,
controller mappings, the web API...) are translated in
`scripts/locale-extra/<language>.po`, for ten languages: French, German,
Spanish, Italian, Portuguese of Brazil and Portugal, Japanese, Korean,
Simplified Chinese and Russian. These files are merged into the catalogs, and
Batocera's translation wins when both exist.

* **To review**: a machine translation has the comment `# machine
  translation, to review` above it. The fuzzy flag is not used, because it
  would hide the translation. To approve one, correct it if needed, delete
  the comment, run the generator and commit both files.
* **To add**: `gen-locale.py ... --missing <language>` prints what is not
  translated yet as a `.po` to fill, each message with its source line;
  `--report` lists it per language.
* **Checks**: the generator stops when a value or a plural form is missing.
* **Glyphs**: use only characters of the bundled fonts, or regenerate their
  subsets.
* **Style**: Batocera's terms, its capitals, and rows no longer than 1.5
  times the English.

### Coverage

| Languages | Messages translated, of about 2,660 |
|---|---|
| French | all but a few that Batocera also shows in English |
| the nine other completed languages | about 2,040 |
| the 25 others | 195 to 1,205, Batocera's |

The rest shows in English. A test fails when a message of the sources has no
French translation.

## Feature catalogs

The labels of `es_features.cfg` are translated in
Batocera[^bato-menu-features] from another catalog, of the batocera.linux
project[^bato-es-system].

* **Not shipped**: it is LGPL-3.0, and `es_features.cfg` is not shipped
  either. A user who installs that file can install its catalogs, as
  `~/.emulationstation/resources/locale/fr/es-features.po`.
  `gen-locale.py --features <batocera.linux checkout> <dir>` writes them.
* **Lookup**: Batocera's paths, on a Batocera installation or elsewhere,
  then Batocera's order between the UI's and the features' translations.
* **Read only when needed**: when an options menu shows its first label in
  another language than English. The French one, 337 KB, takes 9 to 11 ms on
  a PC (100 to 150 ms estimated on a DE10-Nano) and 630 KB of memory.
* Batocera also lets any UI string fall back on it; here only the option
  labels do, so that it stays unread until then.

## Changing the language

LANGUAGE (REGION) saves `system.language`, loads the catalog, reloads the
views and builds the main menu again. Batocera on Linux asks for a restart,
since its library reads the language at start. On a Batocera installation the
language is `batocera.conf`'s ([installation](batocera-installation.md)). A
short form such as `fr` selects its entry and is kept until another is
chosen.

## Dates

* The default format of game dates is the language's (`%d.%m.%Y` in German),
  from a table: Batocera asks the system's locale[^bato-time], and MiSTer
  Linux has none. English keeps ES's `%m/%d/%Y`.
* The metadata editor keeps `%m/%d/%Y`: its fields are edited by position.

## Right-to-left layout

Only with an Arabic or Hebrew UI:

* **Text**: each line is put in display order, with Arabic letters shaped
  first. A line without such letters is untouched, so Latin names keep their
  order. Sizes and line breaks are measured before, as in Batocera.
* **Menus**[^bato-menu-component]: rows are mirrored, labels aligned right,
  arrows turned; the help bar reads from right to left[^bato-help]. ES's
  switches are not mirrored: they contain the words ON and OFF.
* In another language, the Arabic and Hebrew entries of the LANGUAGE list
  are put in order too.
* Hebrew is in ES's menu font; Arabic comes from the bundled `arabic.ttf`.

## Costs

| Item | In English | In another language |
|---|---|---|
| `tr` | an atomic load and a branch | one hash per text built, never per frame |
| Catalog | not read | 130 to 195 KB for a completed language: 80 to 160 ms and about 250 KB of memory estimated on a DE10-Nano, once |
| Text order | an atomic load per text | a scan per text in Arabic or Hebrew |
| Wi-Fi countries | none | 249 lookups and a sort when the rows are built |

## Deliberate differences

* English is ES's, not Batocera's.
* Fuzzy entries are not used (Batocera's Windows build uses them, its Linux
  one does not).
* The language changes without a restart.
* Dates come from a table, not from the system.
* The feature catalogs are not shipped.

[^resources]: Core resources porting notes (fonts)
[^bato-locale]: Batocera LocaleES.cpp
[^bato-font]: Batocera Font.cpp (processRTLText)
[^unicode-bidi]: unicode-bidi 0.3.18
[^bato-menu]: Batocera GuiMenu.cpp (LANGUAGE picker)
[^bato-screensaver]: Batocera GuiGeneralScreensaverOptions.cpp (option values)
[^bato-keyboard]: Batocera GuiTextEditPopupKeyboard.cpp
[^bato-locale-dir]: Batocera's gettext catalogs
[^bato-43-locale-dir]: Batocera 43.1's gettext catalogs
[^bato-menu-features]: Batocera GuiMenu.cpp (addFeatureItem, addFeatures: game_options translations)
[^bato-es-system]: batocera.linux's feature catalogs (batocera-es-system, LGPL-3.0)
[^bato-time]: Batocera TimeUtil.cpp
[^bato-menu-component]: Batocera MenuComponent.cpp
[^bato-help]: Batocera HelpComponent.cpp
