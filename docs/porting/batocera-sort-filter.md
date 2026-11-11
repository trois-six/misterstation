---
type: Porting Notes
title: "Batocera sorting, filters, search and dynamic collections (F1, F2, F3, F6, F8, F9, C5)"
description: "How Batocera's sorts, per-system sort, Unicode case-insensitive compare, text filter, relevance search, extra filter dimensions and dynamic-collection filters are re-implemented in file_sorts, file_filter_index and string_util, what Batocera does by default, the lean designs, the costs on the DE10-Nano, the Batocera bugs fixed and the differences from ES."
tags: [porting, batocera, sorting, filters, search, collections, unicode]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-11T16:30:00Z }
sources:
  - { id: features, resource: /research/batocera/features.md, title: "Inventory of Batocera EmulationStation features" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: b-sorts, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/FileSorts.cpp, title: "Batocera FileSorts.cpp" }
  - { id: b-filter, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/FileFilterIndex.cpp, title: "Batocera FileFilterIndex.cpp" }
  - { id: b-string, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/utils/StringUtil.cpp, title: "Batocera StringUtil.cpp" }
  - { id: b-han, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/utils/han.h, title: "Batocera han.h (pinyin initials)" }
  - { id: b-filedata, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/FileData.cpp, title: "Batocera FileData.cpp" }
  - { id: b-system, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/SystemData.cpp, title: "Batocera SystemData.cpp" }
  - { id: b-csm, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/CollectionSystemManager.cpp, title: "Batocera CollectionSystemManager.cpp" }
  - { id: es-sorts, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/FileSorts.cpp, title: "RetroPie FileSorts.cpp" }
  - { id: es-filter, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/FileFilterIndex.cpp, title: "RetroPie FileFilterIndex.cpp" }
---

# Batocera sorting, filters, search and dynamic collections

Wave 1e of the Batocera inventory[^features]: new sorts (F1), the sort
remembered per system (F2), the Unicode case-insensitive compare (F3), the
text filter (F6), the relevance search of FIND SIMILAR GAMES (F8), the new
filter dimensions (F9) and the evaluation of dynamic collections (C5; its
editor comes with the wave-2 menus). Re-implemented from Batocera's
behavior[^b-sorts][^b-filter][^b-string], Batocera's behavior by
default[^decisions].

## Files

| File | Content |
|---|---|
| `src/app/file_sorts.rs` | ES's `FileSorts` with Batocera's comparators, sort table, ids, icons, per-system sort, relevance order |
| `src/app/file_filter_index.rs` | ES's `FileFilterIndex` with Batocera's dimensions, text filter, relevance score; `CollectionFilter` |
| `src/app/file_filter_index/tests.rs` | its tests |
| `src/core/utils/string_util.rs` | Batocera's case-insensitive compare, search, `toInteger`, `split`, `trim` |
| `src/core/utils/string_util/unicode_case.rs` | Batocera's case table (640 non-ASCII pairs) |
| `src/core/utils/string_util/pinyin.rs`, `pinyin_index.bin` | pinyin initials of the CJK ideographs, generated |
| `scripts/gen-pinyin-initials.py` | generates them from Batocera's `han.h`[^b-han] |

## What Batocera does by default

Checked against Batocera's sources, since the inventory's wording
("search folding (accents, CJK)") was looser than the code:

* **Sorting is Unicode case-insensitive, by default and always.** Names,
  genres, developers, publishers and systems compare with
  `compareIgnoreCase`[^b-sorts]: code points upper-cased through a table
  of 666 letters (ASCII, Latin-1, Latin Extended-A/B, IPA, Greek, Coptic,
  Cyrillic, Armenian, Georgian, Latin Extended Additional, Greek
  Extended, circled and fullwidth letters)[^b-string]. There is no
  setting. Accents are **not** folded: `É` sorts with `É`/`é`, after `Z`.
* **The text search is ASCII case-insensitive only.** `containsIgnoreCase`
  compares bytes with C's `toupper`: `pokemon` does not find `Pokémon`,
  `POKéMON` does, `POKÉMON` does not. The relevance search uses the
  Unicode compare for its exact-name and prefix steps only.
* **CJK**: with a Chinese UI language (`zh_CN`, `zh_TW`) a name also
  matches when each letter typed is a pinyin initial of the matching
  character (`zgxq` finds `中国象棋`)[^b-han]. Nothing else is done for
  CJK, Hangul or accents in search.

The port does exactly this; the inventory's "UnicodeSort" setting does not
exist (Batocera's behavior, no switch). ES's `toUpper` / `toLower` stay
ASCII only, so ES's rendering (`forceUppercase`, menu titles) is
unchanged.

## Sorts (F1) and the sort per system (F2)

`ALL_SORT_TYPES` is Batocera's table: ES's 20 sorts with ES's
descriptions (ids 0-19), then file creation date, game time, system +
release year, release year + system, ascending and descending (ids 20-27),
each with Batocera's icon glyph (`"\u{F15D} "`...). `SORT_TYPES` stays
ES's 20 (the reference ES knows those; the differential test iterates
them); `get_sort_types()`, `get_sort_type(id)` give all 28.

| Comparator | Batocera's behavior |
|---|---|
| name | sort name, else name; `IgnoreLeadingArticles`: the first word is dropped when it is an article; Unicode case-insensitive |
| genre, developer, publisher, system | Unicode case-insensitive |
| file creation date | `st_ctime` of the file (folders: the directory) |
| game time | `gametime` of games; folders never ordered (like times played) |
| system + release year | system (equality exact, order case-insensitive), then the first 4 bytes of `releasedate`, then the name |
| release year + system | year, then system, then name |
| rating, times played, last played, players, release date | ES's |

The sort remembered per system is Batocera's `<system>.sort` integer
setting (`get_system_sort_id`, `set_system_sort_id`,
`get_system_sort_type`): always on in Batocera, so no
`RememberSortPerSystem` switch. The default (0) is not stored, so systems
never sorted otherwise add nothing to `es_settings.cfg`, which ES reads
unchanged (unknown keys are kept).

Leading articles: Batocera reads a translated `"A,AN,THE"`; the port reads
ES's `LeadingArticles` setting (same default `a,an,the`, entries
trimmed) so `es_settings.cfg` keeps its meaning.

## Unicode compare (F3)

`string_util` adds `upper_code_point` / `lower_code_point`, makes
`to_upper` / `to_lower` Batocera's `toUpper` / `toLower` (ES's were
ASCII only, an ES bug fixed, see the [core utilities notes](core-utils.md)),
`compare_ignore_case` (no
allocation), `starts_with_ignore_case`, `contains_ignore_case` (ASCII),
`contains_ignore_case_pinyin`, `to_integer`, `split_entries`,
`trim_whitespace`. The case table keeps Batocera's few mappings that
differ from today's Unicode (U+0258 to U+018E, Georgian Mkhedruli to
Asomtavruli, Greek iota-subscript letters to their title case).

Comparing two `to_upper` strings bytewise gives exactly
`compareIgnoreCase`'s order (UTF-8 preserves code point order), which is
what the sort keys rely on.

## Filters (F9)

ES's dimensions (players, publisher / developer, rating, favorites,
hidden, kid game) keep ES's keys, counts and menu
(`get_filter_data_decls()`), indexed at load as in ES; the features
decision keeps them, hidden included[^features]. The genre dimension
uses Batocera's normalized genres (see "Genres" below). Players also match
Batocera's ranges: a game for `1-4` players shows under 1, 2, 3 and 4, a
single number `n` counts as `1-n`, `n+` as `n` or more (after ES's exact
match).

Batocera's dimensions, in `get_all_filter_data_decls()` (Batocera's menu
order, ES's HIDDEN at Batocera's unused id 8, ES's labels for ES's
types):

| Dimension | Key | Values offered |
|---|---|---|
| family, year, language, region, tag | `family`, first 4 bytes of `releasedate` when they start with 1 or 2, `lang`, `region` (comma lists), `tags` | from the games |
| already played | `playcount` non-zero (Batocera's `toInteger`) | TRUE, FALSE |
| has achievements, vertical, light gun, wheel, trackball, spinner | a `GameTrait` | TRUE, FALSE |
| having / missing media | the 15 media paths (`image` ... `mix`) exist / are empty or missing | the 15 names |

**Lazy index.** Nothing is computed for Batocera's dimensions at load:
`ensure_extended_index(root)` builds them in one pass the first time a
menu or editor needs their keys, then `add_to_index` /
`remove_from_index` keep them up to date until `reset_index`. Their fixed
keys (TRUE/FALSE, media names) are accepted by `set_filter` before that.

**Genres.** Owner's decision: Batocera's normalized genres by default,
gamelists unchanged[^decisions]. Batocera computes each game's genre ids
(`MetaDataId::GenreIds`, never saved) from its free-text genre while the
gamelists load, and its genre filter works on those ids[^b-filter]:

* keys: `Genres::getGenreFiltersNames`, the game's ids with each
  sub-genre preceded by its parent (`genres::genre_filter_ids`). A game
  is listed under its genres and their parent genres; a filter on a
  parent genre shows the games of its sub-genres;
* a game whose genre text names no genre of `genres.xml` (or that has no
  genre) has no key: it is never offered and never matches a genre
  filter (Batocera has no UNKNOWN genre; ES offered any upper-cased genre
  text, and the first part of `A/B`);
* the ids come from the in-memory `genres` metadata when the metadata
  editor or a scraper set them, else from the genre text, converted on
  the fly (`Genres::game_genre_ids`: the same ids as
  `convertGenreToGenreIds`) without writing anything: gamelists and the
  games' changed flags are untouched, so no `<genres>` element is ever
  written (Batocera does not save them either);
* menu: one row per id, labeled with the localized genre name
  (`Parent / Child` for a sub-genre), ordered by label, a sub-genre
  indented under its parent; the summary (`get_display_label`) names a
  genre by its localized name;
* dynamic collections (`.xcc`): `<genre>` holds the genre's localized
  name upper-cased, as Batocera writes it; on load any language's name
  (or `Parent / Child` path, or alternative name) maps back to the id,
  an unknown name is dropped. `.xcc` files written before (ES's
  upper-cased genre texts) load through the same name lookup.

Lean: the genres are indexed with Batocera's other dimensions, when a
menu or editor first needs their keys (Batocera: at load for every game,
which also loads the genre table at start); a genre filter evaluates a
game's ids on the fly (one upper-cased copy and a hash probe or two per
game, about ES's own cost for its genre key), and a game without genre
answers without loading the genre table.

**Game traits.** Achievements, vertical, light gun, wheel, trackball and
spinner come from other modules (RetroAchievements, the arcade and
controller tables): `set_game_trait_provider(fn)` installs the function
answering them. Without one, a game has achievements when its `cheevosId`
is positive, and no other trait.

**Media.** Existence goes through `file_system_util::exists`, whose
answers ES already caches for the process lifetime, so re-applying a
media filter costs a hash lookup per path, not a `stat`.

## Text filter (F6) and relevance search (F8)

`set_text_filter(text, use_relevancy)` parses the text once (comma
alternatives, words, the UI language); Batocera re-split it and read the
language setting for every game. `show_file_score(game)` is Batocera's
`showFile`: 0 when filtered out, else a relevance, lower first:

| Mode | Score |
|---|---|
| no text | 1 |
| text | 1 substring (any `,` alternative), 2 pinyin initials |
| relevance | 1 same name, 2 prefix, 3 substring (one-word text); several words: `1000 - (2 x words at start + 3 x longest run + common words)` when two words or the only word are shared, else `1500 - 500 x Jaro-Winkler` when the similarity is above 0.66 |

`show_file` stays a `bool` (`score != 0`) for ES's callers.
`file_sorts::sort_by_relevance(files, scores, sort)` orders a relevance
result like Batocera (score, then the sort's comparator ascending), with
keys computed once. Batocera's Jaro-Winkler quirks are kept (transpositions
halved by an integer division, prefix bonus up to 4 bytes).

`get_display_label(include_text)` gives Batocera's summary
(`SEARCH : x, GENRE : ACTION`) for the wave-2 summary row and bindings.

## Dynamic collections (C5 evaluation)

`CollectionFilter` reads and writes Batocera's
`<collections>/<name>.xcc` (`<filter name="...">` with `<system>`,
`<text>`, `<genre>`, `<family>`, `<players>`, `<pubDev>`, `<ratings>`,
`<year>`, `<favorites>`, `<kidGame>`, `<played>`, `<lang>`, `<region>`,
`<cheevos>`, `<vertical>`, `<lightgun>`, `<wheel>`, `<trackball>`,
`<spinner>`, `<hasMedia>`, `<missingMedia>`, `<tag>`), and
`show_file(game)` scores a game. `create`, `create_from_system`, `load`,
`save`, `set_system_selected`, `selected_systems` serve the collection
manager and the wave-2 editor.

Lean: Batocera evaluates the filter over the "all games" collection
(building it if needed); `selected_systems()` lets the caller go over the
selected systems' games directly, or every system's.

Genres: stored by name and mapped to Batocera's genre ids (see "Genres"
under Filters).

## Batocera bugs fixed

| Where | Batocera | Here |
|---|---|---|
| `CollectionFilter::showFile` | a collection limited to systems without other filters showed nothing (the base `showFile` asked the overridden `isFiltered()`, then found no filter) | every game of those systems |
| `CollectionFilter::createFromSystem` | `importIndex` copied the keys offered, not the active filters: only the text and the system were kept | the active filters are copied |
| `CollectionFilter::load` | systems accumulated across reloads | replaced |
| `tolowerUnicode` | binary search over an unsorted table: many upper-case letters never lowered | exact inverse of the upper-case table |
| `toUpper` / `toLower` | 3-byte letters rewritten with `+=`, `ı` written as an overlong sequence: invalid UTF-8 | proper re-encoding |
| `proper` | upper-cases the first byte, splitting a first character that is not ASCII | the first character |
| `startsWithIgnoreCase` | reads past both ends when they end together | equal strings start with each other |
| `getSortName` | falls back to the virtual `getName()`: collection entries sorted on the name with parenthesis removed and ` [SYSTEM]` appended, against ES's comment | the metadata name, as in ES |
| sort id | `> size()` let the id 28 through to a throwing `at()` | any unknown id is 0 |
| `toInteger` | `-value` on the most negative `int64_t` (`"-9223372036854775808"`): undefined behavior (a panic in a Rust debug build) | wraps |

## Quirks kept

* System + release year: systems are equal only when identical but ordered
  case-insensitively, so `nes` and `NES` compare as equal.
* Search: an empty `,` alternative (`"a, "`) matches every non-empty name
  (`std::search` of an empty string).
* Jaro-Winkler as above; the relevance of a folder is 1.

## Differences from ES

Results compared with ES by `tests/es_reference_gamelist.rs` (ES's 20
sorts on random trees) stay identical: the random names, genres and
developers only differ from ES's order for lower-case non-ASCII letters
and for articles ES removed in the middle of a name, which the generated
data does not produce. Behavior that differs from ES by Batocera's
design:

* names, genres, developers, publishers and systems sort
  case-insensitively for non-ASCII letters too (`été` with `Été`, ES put
  every lower-case accented letter after the upper-case ones);
* `IgnoreLeadingArticles` drops the first word only (ES: "An American
  Tail" sorted as "AMERICTAIL");
* ES's comparators keep ES's number parsing (`atoi` / `atof`) where
  Batocera's `toInteger` / `toFloat` read `1-4` players as 0 and `1e-1`
  as 0: Batocera's parsing would only sort malformed values differently,
  and the metadata accessors are ES's;
* the genre filter offers Batocera's genres (localized names, sub-genres
  under their parents), not ES's upper-cased genre texts: a genre text
  naming no known genre cannot be filtered on (owner's decision).

## Cost on the DE10-Nano (estimates)

| Feature | Cost when used | When unused |
|---|---|---|
| Unicode sort keys | one folded copy per file per sort, as ES's upper-cased copy; ASCII names take the ASCII path | nothing new |
| File creation date sort | one `stat` per file per sort (Batocera: two per comparison, ~2 n log2 n: ~20 000 instead of ~570 000 for 20 000 games) | nothing |
| System / year sorts | two small strings per file per sort | nothing |
| Per-system sort | one setting lookup when a list is built, one write when changed | no key stored |
| Case table, pinyin table | 5.1 KB and 21.5 KB of read-only data in the binary, paged in when touched | not touched |
| Text filter | parsed once per change; per game a substring search (+ pinyin with a Chinese UI) | no state |
| Relevance search | per game: one lower-cased copy and word split, a Jaro-Winkler on two short buffers when needed; ~50-100 ms for 20 000 games, once | no state |
| Batocera's dimensions | one pass over the system's games when first needed, then ~10 map updates per edited game | nothing at load (Batocera indexes them for every game at boot) |
| Genre filter (Batocera's genres) | the genre table (38 KB parsed once, ~60 KB resident) when a game with a genre is first indexed or filtered; per game an upper-cased copy of its genre and one or two hash probes per indexing or evaluation | nothing at load: ES's per-game genre key at load is gone, the genre table is not loaded |
| Media filters | a cached `exists` per path and game | nothing |
| Dynamic collections | one parse of a small XML file, one pass over the selected systems' games | no `.xcc`, nothing |

## Integration (other modules)

Done: the per-system sort and the relevance order (`file_data.rs`),
Batocera's sorts in the list options (`gui_gamelist_options.rs`),
Batocera's filter menu (`gui_gamelist_filter.rs`), `.xcc` collections
(`collection_system_manager.rs`), and the game trait provider
(`es_main.rs`).

The genre filter uses Batocera's genre ids (`genres::genre_filter_ids`,
shared with the per-genre collections; see "Genres" under Filters).

## Tests

`cargo test --lib file_sorts file_filter_index string_util`: keys against
comparators for every sort type with Unicode and article cases, the
system / year keys, the creation date read once, the per-system setting,
the relevance order; the case table (sorted, inverse, same order as the
folded strings), search and pinyin, `toInteger` and `split`; the filter
declarations, known keys, import / reset, Jaro-Winkler reference values,
text, comma and pinyin filters, relevance scores, player ranges, the lazy
Batocera index, media filters, `copyFrom`, and `.xcc` save / load /
evaluation with the Batocera bugs fixed; the genre filter on Batocera's
genres (lazy keys, parents of sub-genres, unknown genres without key,
stored ids first, gamelists unchanged, localized summary, `.xcc` genres
by name). `genres` tests the ids derived from the genre text, and
`gui_gamelist_filter` the genre rows (labels, order, indentation).

[^features]: Inventory of Batocera EmulationStation features
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^b-sorts]: Batocera FileSorts.cpp
[^b-filter]: Batocera FileFilterIndex.cpp
[^b-string]: Batocera StringUtil.cpp
[^b-han]: Batocera han.h (pinyin initials)
