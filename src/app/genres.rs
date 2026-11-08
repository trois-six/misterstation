//! Genre ids and the localized, hierarchical genre tree (Batocera's
//! `Genres`, `es-app/src/Genres.{h,cpp}`, re-implemented from its
//! behavior).
//!
//! `resources/genres.xml` (from Batocera, MIT, see
//! `LICENSES/batocera-data.txt`) lists ScreenScraper's genres: an id, an
//! optional parent id (one level of sub-genres), names in six languages
//! and alternative names. Free-text `genre` metadata is mapped to genre
//! ids (the in-memory `genres` metadata, comma separated, never saved);
//! filters, automatic per-genre collections and the metadata editor's
//! GENRES row work on the ids.
//!
//! # Cost
//!
//! Nothing is loaded until a function of this module is called: the file
//! (40 KB, 149 genres) is parsed once, on first use, into ~150 small
//! records and a name index of ~1,000 entries (~60 KB resident, a few
//! milliseconds on the DE10-Nano). A lookup is one hash-map probe on an
//! upper-cased copy of the name.
//!
//! # Differences from Batocera
//!
//! * Batocera parses the file at startup on its thread pool; here it is
//!   parsed on first use (lazy-once, thread-safe).
//! * Batocera bug fixed: `fromGenreName` returned the genre of a failed
//!   lookup (dereferencing the end iterator, undefined behavior) when a
//!   `/`-separated part matched; the matching part's genre is returned.
//! * Upper-casing (Batocera's Unicode-aware `toUpper`) maps every
//!   character with a single-character upper case (Rust's Unicode
//!   tables); characters whose upper case is several characters (`ß`)
//!   are kept, as Batocera's table does.

use std::collections::{BTreeSet, HashMap};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicI8, Ordering};

use crate::app::file_tag;
use crate::app::meta_data::MetaDataList;
use crate::core::resources::resource_manager;
use crate::core::system_conf;
use crate::core::utils::file_system_util;
use crate::core::utils::pugixml::XmlDocument;

/// `GENRE_LIGHTGUN`: the "Lightgun Shooter" genre (it gets no per-genre
/// collection: the light-gun collection covers it).
pub const GENRE_LIGHTGUN: i32 = 32;
/// `GENRE_WHEEL`. Batocera's constant; genre 33 of `genres.xml` is
/// "Board game" and Batocera no longer uses it (the wheel games come from
/// `gamesdb.xml`, see `core::mame_names`).
pub const GENRE_WHEEL: i32 = 33;
/// `GENRE_TRACKBALL` (unused like [`GENRE_WHEEL`]; 34 is "Compilation").
pub const GENRE_TRACKBALL: i32 = 34;
/// `GENRE_SPINNER` (unused like [`GENRE_WHEEL`]; no genre 35).
pub const GENRE_SPINNER: i32 = 35;
/// `GENRE_ADULT`: the "Adult" genre (ScreenScraper results of this genre
/// are not kid games).
pub const GENRE_ADULT: i32 = 413;

/// The metadata key of the genre ids (Batocera's `MetaDataId::GenreIds`).
pub const GENRE_IDS_KEY: &str = "genres";
/// The metadata key of the free-text genre (`MetaDataId::Genre`).
pub const GENRE_KEY: &str = "genre";

/// The language of [`GameGenre::get_localized_name`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i8)]
pub enum GenreLocale {
    En = 0,
    Fr = 1,
    Pt = 2,
    De = 3,
    Es = 4,
    Ja = 5,
}

impl GenreLocale {
    /// The locale of a `system.language` value (`fr_FR`, `pt_BR`...):
    /// the part before `_`, lower-cased; English for anything else.
    ///
    /// Batocera quirk: a value without `_` is compared as is (`fr` is
    /// French, `FR` is English).
    pub fn from_language(language: &str) -> Self {
        let lang = match language.find('_') {
            Some(divider) => language[..divider].to_ascii_lowercase(),
            None => language.to_owned(),
        };
        match lang.as_str() {
            "fr" => Self::Fr,
            "pt" | "br" => Self::Pt,
            "de" => Self::De,
            "es" => Self::Es,
            "ja" => Self::Ja,
            _ => Self::En,
        }
    }

    fn from_i8(value: i8) -> Self {
        match value {
            1 => Self::Fr,
            2 => Self::Pt,
            3 => Self::De,
            4 => Self::Es,
            5 => Self::Ja,
            _ => Self::En,
        }
    }
}

/// The locale of the localized names, read from `system.language` on the
/// first call (-1 until then).
///
/// Batocera quirk: read once per run; a language change applies after a
/// restart, like the rest of Batocera's translations.
static LOCALE: AtomicI8 = AtomicI8::new(-1);

fn current_locale() -> GenreLocale {
    let locale = LOCALE.load(Ordering::Relaxed);
    if locale >= 0 {
        return GenreLocale::from_i8(locale);
    }
    let locale = GenreLocale::from_language(&system_conf::get("system.language"));
    LOCALE.store(locale as i8, Ordering::Relaxed);
    locale
}

/// `struct GameGenre`: one genre of `genres.xml`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameGenre {
    pub id: i32,
    /// The parent genre's id, 0 for a top-level genre.
    pub parent_id: i32,
    pub nom_en: String,
    pub nom_fr: String,
    pub nom_de: String,
    pub nom_es: String,
    pub nom_pt: String,
    pub nom_ja: String,
    pub alt_names: Vec<String>,
    /// `parent`: index of the parent in [`Genres::get_game_genres`].
    parent: Option<usize>,
    /// `children`: indexes of the sub-genres (filled for top-level genres
    /// only).
    children: Vec<usize>,
}

impl GameGenre {
    /// `getLocalizedName()`: the name in the language of
    /// `system.language`, English when the genre has none in it.
    pub fn get_localized_name(&self) -> &str {
        self.localized_name_in(current_locale())
    }

    /// [`GameGenre::get_localized_name`] for a given locale.
    pub fn localized_name_in(&self, locale: GenreLocale) -> &str {
        let name = match locale {
            GenreLocale::Fr => &self.nom_fr,
            GenreLocale::Pt => &self.nom_pt,
            GenreLocale::De => &self.nom_de,
            GenreLocale::Es => &self.nom_es,
            GenreLocale::Ja => &self.nom_ja,
            GenreLocale::En => &self.nom_en,
        };
        if name.is_empty() { &self.nom_en } else { name }
    }

    /// Whether this is a sub-genre (has a parent genre).
    pub fn has_parent(&self) -> bool {
        self.parent.is_some()
    }

    /// The names indexed for this genre, in Batocera's order.
    fn names(&self) -> [&String; 6] {
        [
            &self.nom_en,
            &self.nom_fr,
            &self.nom_de,
            &self.nom_es,
            &self.nom_pt,
            &self.nom_ja,
        ]
    }
}

/// `class Genres`: the genres of `genres.xml` and the name index.
#[derive(Debug, Default)]
pub struct Genres {
    /// `mGameGenres`, in file order.
    game_genres: Vec<GameGenre>,
    /// `mGenres`: id to index in `game_genres` (the last genre of an id
    /// wins).
    by_id: HashMap<i32, usize>,
    /// `mAllGenresNames`: upper-cased names (and `PARENT / CHILD` paths)
    /// to genre id.
    all_names: HashMap<String, i32>,
}

/// The genres of the bundled (or user) `genres.xml`, loaded on first use.
static GENRES: OnceLock<Genres> = OnceLock::new();

/// `Genres::init()`: the process-wide genres, parsed from
/// `:/genres.xml` on the first call.
pub fn get() -> &'static Genres {
    GENRES.get_or_init(|| {
        let xmlpath = resource_manager::get_resource_path(":/genres.xml");
        if !file_system_util::exists(&xmlpath) {
            return Genres::default();
        }
        Genres::load_file(&xmlpath)
    })
}

/// `Genres::init()`: loads the genres now (nothing if already loaded).
pub fn init() {
    get();
}

/// `getGameGenres()`.
pub fn get_game_genres() -> &'static [GameGenre] {
    get().get_game_genres()
}

/// `genreExists(id)`.
pub fn genre_exists(id: i32) -> bool {
    get().genre_exists(id)
}

/// `genreExists(file, id)`.
pub fn genre_exists_in(metadata: &MetaDataList, id: i32) -> bool {
    get().genre_exists_in(metadata, id)
}

/// `fromGenreName(name)`.
pub fn from_genre_name(name: &str) -> Option<&'static GameGenre> {
    get().from_genre_name(name)
}

/// `getGameGenre(id)`.
pub fn get_game_genre(id: &str) -> Option<&'static GameGenre> {
    get().get_game_genre(id)
}

/// `genreStringFromIds(ids, localized)`.
pub fn genre_string_from_ids(ids: &[&str], localized: bool) -> String {
    get().genre_string_from_ids(ids, localized)
}

/// Batocera's `FileData::getGenre()`: the game's genres in the UI language
/// (`genreStringFromIds` of the ids its gamelist loading stores with
/// `convertGenreToGenreIds`: those of the free-text genre, else the
/// `genres` read), the free-text genre when none is known. A game without
/// any genre answers at once, without loading the genres.
pub fn display_genre(metadata: &MetaDataList) -> String {
    let text = metadata.get(GENRE_KEY);
    let stored = metadata.get(GENRE_IDS_KEY);
    if text.is_empty() && stored.is_empty() {
        return String::new();
    }
    let genres = get();
    let mut ids: Vec<String> = if text.is_empty() {
        Vec::new()
    } else {
        genres
            .genre_ids_of_text(&to_upper(text))
            .iter()
            .map(i32::to_string)
            .collect()
    };
    if ids.is_empty() {
        ids = stored
            .split(',')
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
    }
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    let genre = genres.genre_string_from_ids(&ids, true);
    if genre.is_empty() {
        text.to_owned()
    } else {
        genre
    }
}

/// `getGenreFiltersNames(game)`.
pub fn get_genre_filters_names(metadata: &MetaDataList) -> Vec<String> {
    get().get_genre_filters_names(metadata)
}

/// `convertGenreToGenreIds(metadata)`.
pub fn convert_genre_to_genre_ids(metadata: &mut MetaDataList) {
    get().convert_genre_to_genre_ids(metadata);
}

/// The genre filter keys of a game, as ids (see
/// [`Genres::genre_filter_ids`]). A game without any genre answers at
/// once, without loading the genres.
pub fn genre_filter_ids(metadata: &MetaDataList) -> Vec<i32> {
    if metadata.get(GENRE_IDS_KEY).is_empty() && metadata.get(GENRE_KEY).is_empty() {
        return Vec::new();
    }
    get().genre_filter_ids(metadata)
}

/// The parent genre of `genre` (a genre of [`get`]).
pub fn parent_of(genre: &GameGenre) -> Option<&'static GameGenre> {
    get().parent_of(genre)
}

impl Genres {
    /// Parses a genres file (`Genres::init` on a given path), logging like
    /// Batocera when it is invalid.
    pub fn load_file(xmlpath: &str) -> Self {
        log::info!("Parsing XML file \"{xmlpath}\"...");

        let mut doc = XmlDocument::new();
        let result = doc.load_file(xmlpath);
        if !result.ok() {
            log::error!(
                "Error parsing XML file \"{xmlpath}\"!\n\t{}",
                result.description()
            );
            return Self::default();
        }
        Self::from_document(&doc, xmlpath)
    }

    /// Parses the text of a genres file.
    pub fn load_string(xml: &str) -> Self {
        let mut doc = XmlDocument::new();
        if !doc.load_string(xml).ok() {
            return Self::default();
        }
        Self::from_document(&doc, "")
    }

    fn from_document(doc: &XmlDocument, xmlpath: &str) -> Self {
        let Some(root) = doc.child("genres") else {
            log::error!("Could not find <genres> node in \"{xmlpath}\"!");
            return Self::default();
        };

        let mut genres: Vec<GameGenre> = Vec::new();
        for genre in root.children_named("genre") {
            let mut g = GameGenre::default();
            for node in genre.children() {
                let value = node.text().get();
                match node.name() {
                    "id" => g.id = to_integer(value),
                    "parent" => g.parent_id = to_integer(value),
                    "nom_fr" => g.nom_fr = value.to_owned(),
                    "nom_de" => g.nom_de = value.to_owned(),
                    "nom_en" => g.nom_en = value.to_owned(),
                    "nom_es" => g.nom_es = value.to_owned(),
                    "nom_pt" => g.nom_pt = value.to_owned(),
                    "nom_ja" => g.nom_ja = value.to_owned(),
                    "altname" => g.alt_names.push(value.to_owned()),
                    _ => {}
                }
            }
            if g.id == 0 {
                continue;
            }
            genres.push(g);
        }

        // Link the tree: a top-level genre gets every genre naming it as
        // parent, a sub-genre the first genre of its parent id.
        for i in 0..genres.len() {
            if genres[i].parent_id == 0 {
                let id = genres[i].id;
                genres[i].children = (0..genres.len())
                    .filter(|&c| genres[c].parent_id == id)
                    .collect();
            } else {
                let parent_id = genres[i].parent_id;
                genres[i].parent = genres.iter().position(|p| p.id == parent_id);
            }
        }

        let mut by_id = HashMap::with_capacity(genres.len());
        for (i, genre) in genres.iter().enumerate() {
            by_id.insert(genre.id, i);
        }

        let mut all_names: HashMap<String, i32> = HashMap::new();

        // Pass 1 : create genre mapping indexes
        for genre in &genres {
            if let Some(parent) = genre.parent {
                let parent = &genres[parent];
                for (parent_name, name) in parent.names().into_iter().zip(genre.names()) {
                    if !name.is_empty() {
                        all_names.insert(
                            format!("{} / {}", to_upper(parent_name), to_upper(name)),
                            genre.id,
                        );
                    }
                }
            } else {
                // Batocera's order for top-level genres: French first.
                let [en, fr, de, es, pt, ja] = genre.names();
                for name in [fr, de, en, es, pt, ja] {
                    if !name.is_empty() {
                        all_names.insert(to_upper(name), genre.id);
                    }
                }
            }
            for alt_name in &genre.alt_names {
                all_names.insert(to_upper(alt_name), genre.id);
            }
        }

        // Pass-2 : add subgenre without parent label, but never overwrite
        for genre in genres.iter().filter(|g| g.parent.is_some()) {
            let [en, fr, de, es, pt, ja] = genre.names();
            for name in [fr, de, en, es, pt, ja] {
                if !name.is_empty() {
                    all_names.entry(to_upper(name)).or_insert(genre.id);
                }
            }
        }

        Self {
            game_genres: genres,
            by_id,
            all_names,
        }
    }

    /// `getGameGenres()`: every genre, in file order.
    pub fn get_game_genres(&self) -> &[GameGenre] {
        &self.game_genres
    }

    /// The parent genre of `genre`.
    pub fn parent_of(&self, genre: &GameGenre) -> Option<&GameGenre> {
        genre.parent.map(|p| &self.game_genres[p])
    }

    /// The sub-genres of a top-level `genre`.
    pub fn children_of<'a>(&'a self, genre: &'a GameGenre) -> impl Iterator<Item = &'a GameGenre> {
        genre.children.iter().map(|&c| &self.game_genres[c])
    }

    fn by_id(&self, id: i32) -> Option<&GameGenre> {
        self.by_id.get(&id).map(|&i| &self.game_genres[i])
    }

    fn by_name(&self, upper_name: &str) -> Option<&GameGenre> {
        self.all_names
            .get(upper_name)
            .and_then(|&id| self.by_id(id))
    }

    /// `genreExists(id)`.
    pub fn genre_exists(&self, id: i32) -> bool {
        id > 0 && self.by_id.contains_key(&id)
    }

    /// `getGenreFiltersNames(game)`: the ids of the game's genres for the
    /// filters, each sub-genre preceded by its parent.
    pub fn get_genre_filters_names(&self, metadata: &MetaDataList) -> Vec<String> {
        let mut ret = Vec::new();

        for id in metadata
            .get(GENRE_IDS_KEY)
            .split(',')
            .filter(|s| !s.is_empty())
        {
            if let Some(g) = self.by_id(to_integer(id)) {
                if let Some(parent) = self.parent_of(g) {
                    ret.push(parent.id.to_string());
                }
                ret.push(g.id.to_string());
            }
        }

        ret
    }

    /// The ids of the game's genres: its `genres` ids, else the ids of its
    /// free-text `genre` (what Batocera's gamelist loading stores with
    /// `convertGenreToGenreIds`, computed here without writing the
    /// metadata, so gamelists and the game's changed flag are untouched).
    pub fn game_genre_ids(&self, metadata: &MetaDataList) -> Vec<i32> {
        let ids = metadata.get(GENRE_IDS_KEY);
        if !ids.is_empty() {
            return ids
                .split(',')
                .filter(|s| !s.is_empty())
                .map(to_integer)
                .collect();
        }
        let genre = metadata.get(GENRE_KEY);
        if genre.is_empty() {
            return Vec::new();
        }
        self.genre_ids_of_text(&to_upper(genre))
            .into_iter()
            .collect()
    }

    /// Batocera's `getGenreFiltersNames(game)` on [`Self::game_genre_ids`]:
    /// the known genres of the game, each sub-genre preceded by its parent
    /// (the keys of the genre filter). Empty for a game whose genre names
    /// no genre of the table.
    pub fn genre_filter_ids(&self, metadata: &MetaDataList) -> Vec<i32> {
        let mut ret = Vec::new();
        for id in self.game_genre_ids(metadata) {
            if let Some(g) = self.by_id(id) {
                if let Some(parent) = self.parent_of(g) {
                    ret.push(parent.id);
                }
                ret.push(g.id);
            }
        }
        ret
    }

    /// `genreStringFromIds(ids, localized)`: the genres of `ids`, a
    /// sub-genre as `Parent / Child`, joined with `", "`; unknown ids are
    /// skipped.
    pub fn genre_string_from_ids(&self, ids: &[&str], localized: bool) -> String {
        let locale = if localized {
            current_locale()
        } else {
            GenreLocale::En
        };
        self.genre_string_from_ids_in(ids, locale)
    }

    /// [`Genres::genre_string_from_ids`] in a given locale.
    pub fn genre_string_from_ids_in(&self, ids: &[&str], locale: GenreLocale) -> String {
        let ret: Vec<String> = ids
            .iter()
            .filter_map(|id| self.by_id(to_integer(id)))
            .map(|g| match self.parent_of(g) {
                Some(parent) => format!(
                    "{} / {}",
                    parent.localized_name_in(locale),
                    g.localized_name_in(locale)
                ),
                None => g.localized_name_in(locale).to_owned(),
            })
            .collect();
        file_tag::join(ret.iter().map(String::as_str), ", ")
    }

    /// `getGameGenre(id)`.
    pub fn get_game_genre(&self, id: &str) -> Option<&GameGenre> {
        self.by_id(to_integer(id))
    }

    /// `fromGenreName(name)`: the genre of a name in any language (or an
    /// alternative name, or a `Parent / Child` path), case-insensitive;
    /// otherwise the first `/`-separated part naming a genre.
    ///
    /// Batocera quirk: the parts are tried for names without `/` too (the
    /// whole name, trimmed).
    pub fn from_genre_name(&self, name: &str) -> Option<&GameGenre> {
        let upper = to_upper(name);
        if let Some(g) = self.by_name(&upper) {
            return Some(g);
        }

        for subgenre in split_any(&upper, '/') {
            // Batocera bug fixed: Batocera returned the genre of the failed
            // whole-name lookup here (undefined behavior).
            if let Some(g) = self.by_name(trim(subgenre)) {
                return Some(g);
            }
        }

        None
    }

    /// `genreExists(file, id)`: whether the game's genres (or their
    /// parents) include `id`.
    pub fn genre_exists_in(&self, metadata: &MetaDataList, id: i32) -> bool {
        let id_to_find = id.to_string();
        self.get_genre_filters_names(metadata).contains(&id_to_find)
    }

    /// `convertGenreToGenreIds(file)`: sets the `genres` ids (ascending,
    /// comma separated) from the free-text `genre`: the whole text, else
    /// each `,`-separated part, else the last `/`-separated piece of that
    /// part naming a genre. Unknown genres leave `genres` as it was.
    pub fn convert_genre_to_genre_ids(&self, metadata: &mut MetaDataList) {
        let genre = to_upper(metadata.get(GENRE_KEY));
        if genre.is_empty() {
            return;
        }

        let ids = self.genre_ids_of_text(&genre);
        if ids.is_empty() {
            log::debug!("UNKNOWN GENRE : {genre}");
            return;
        }

        let list: Vec<String> = ids.iter().map(i32::to_string).collect();
        metadata.set(GENRE_IDS_KEY, list.join(","));
    }

    /// The ids `convertGenreToGenreIds` finds in an upper-cased genre text
    /// (see [`Self::convert_genre_to_genre_ids`]), ascending.
    fn genre_ids_of_text(&self, genre: &str) -> BTreeSet<i32> {
        let mut ids: BTreeSet<i32> = BTreeSet::new();

        if let Some(&id) = self.all_names.get(genre) {
            ids.insert(id);
        } else if genre.contains([',', '/']) {
            for subgenre in split_any(genre, ',') {
                if let Some(&id) = self.all_names.get(trim(subgenre)) {
                    ids.insert(id);
                    continue;
                }
                // Batocera quirk: its `genre.find("/") >= 0` is always
                // true, so a part without `/` is tried again (in vain).
                if let Some(id) = split_any(subgenre, '/')
                    .rev()
                    .find_map(|item| self.all_names.get(trim(item)).copied())
                {
                    ids.insert(id);
                }
            }
        }

        ids
    }
}

/// Batocera's Unicode-aware `toUpper` (see the module documentation).
fn to_upper(s: &str) -> String {
    s.chars()
        .map(|c| {
            let mut upper = c.to_uppercase();
            match (upper.next(), upper.next()) {
                (Some(u), None) => u,
                _ => c,
            }
        })
        .collect()
}

/// Batocera's `trim`: spaces, tabs and line breaks.
fn trim(s: &str) -> &str {
    s.trim_matches([' ', '\t', '\r', '\n'])
}

/// Batocera's `splitAny(s, separator, removeEmptyEntries = true)` for one
/// separator character.
fn split_any(s: &str, separator: char) -> impl DoubleEndedIterator<Item = &str> {
    s.split(separator).filter(|t| !t.is_empty())
}

/// Batocera's `Utils::String::toInteger`: leading spaces and sign, then
/// digits up to the end, `.`, a space or a line break; 0 if anything else
/// comes first.
fn to_integer(s: &str) -> i32 {
    let s = s.trim_start_matches(' ');
    let (neg, digits) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let mut value: i64 = 0;
    for b in digits.bytes() {
        if matches!(b, b'.' | b' ' | b'\r' | b'\n') {
            break;
        }
        if !b.is_ascii_digit() {
            return 0;
        }
        value = value.wrapping_mul(10).wrapping_add(i64::from(b - b'0'));
    }
    (if neg { value.wrapping_neg() } else { value }) as i32
}

#[cfg(test)]
mod tests;
