use super::*;
use crate::app::meta_data::GameMetadata;

const XML: &str = "\u{FEFF}<?xml version=\"1.0\" encoding=\"UTF-8\"?>
<genres>
  <genre><id>10</id><nom_fr>Action</nom_fr><nom_en>Action</nom_en><nom_es>Acción</nom_es></genre>
  <genre><id>2917</id><nom_fr>Casse briques</nom_fr><nom_en>Breakout games</nom_en>
    <altname>Ball &amp; Paddle / Breakout</altname><parent>10</parent></genre>
  <genre><id>8</id><nom_fr>Jeu de rôles</nom_fr><nom_en>Role playing games</nom_en>
    <nom_pt>Jogos de RPG</nom_pt><altname>Role Playing</altname></genre>
  <genre><id>20688</id><nom_en>Action RPG</nom_en><nom_pt>Jogos de RPG</nom_pt><parent>8</parent></genre>
  <genre><id>7</id><nom_en>Platform</nom_en><nom_fr>Plateforme</nom_fr></genre>
  <genre><id>0</id><nom_en>No id: skipped</nom_en></genre>
  <genre><nom_en>No id either</nom_en></genre>
  <genre><id>99</id><nom_en>Orphan</nom_en><parent>12345</parent></genre>
</genres>";

fn genres() -> Genres {
    Genres::load_string(XML)
}

fn bundled() -> Genres {
    Genres::load_file(concat!(env!("CARGO_MANIFEST_DIR"), "/resources/genres.xml"))
}

fn game(genre: &str) -> MetaDataList {
    let mut md = MetaDataList::new(GameMetadata);
    md.set(GENRE_KEY, genre);
    md
}

#[test]
fn tree() {
    let g = genres();
    let ids: Vec<i32> = g.get_game_genres().iter().map(|g| g.id).collect();
    assert_eq!(ids, [10, 2917, 8, 20688, 7, 99]);

    let action = g.get_game_genre("10").unwrap();
    let children: Vec<i32> = g.children_of(action).map(|c| c.id).collect();
    assert_eq!(children, [2917]);
    assert!(g.parent_of(action).is_none());

    let breakout = g.get_game_genre(" 2917\r\n").unwrap();
    assert!(breakout.has_parent());
    assert_eq!(g.parent_of(breakout).unwrap().id, 10);
    assert_eq!(breakout.alt_names, ["Ball & Paddle / Breakout"]);

    // a missing parent leaves the genre without one
    let orphan = g.get_game_genre("99").unwrap();
    assert_eq!(orphan.parent_id, 12345);
    assert!(!orphan.has_parent());

    assert!(g.genre_exists(10));
    assert!(!g.genre_exists(0));
    assert!(!g.genre_exists(-10));
    assert!(!g.genre_exists(12345));
    assert!(g.get_game_genre("abc").is_none());
}

#[test]
fn localized_names() {
    let g = genres();
    let action = g.get_game_genre("10").unwrap();
    assert_eq!(action.localized_name_in(GenreLocale::Es), "Acción");
    // no German name: English
    assert_eq!(action.localized_name_in(GenreLocale::De), "Action");

    assert_eq!(GenreLocale::from_language("fr_FR"), GenreLocale::Fr);
    assert_eq!(GenreLocale::from_language("PT_BR"), GenreLocale::Pt);
    assert_eq!(GenreLocale::from_language("br_XX"), GenreLocale::Pt);
    assert_eq!(GenreLocale::from_language("de_DE"), GenreLocale::De);
    assert_eq!(GenreLocale::from_language("es_ES"), GenreLocale::Es);
    assert_eq!(GenreLocale::from_language("ja_JP"), GenreLocale::Ja);
    assert_eq!(GenreLocale::from_language("fr"), GenreLocale::Fr);
    // Batocera quirk: no `_`, no lower-casing
    assert_eq!(GenreLocale::from_language("FR"), GenreLocale::En);
    assert_eq!(GenreLocale::from_language(""), GenreLocale::En);
    assert_eq!(GenreLocale::from_language("it_IT"), GenreLocale::En);

    assert_eq!(
        g.genre_string_from_ids_in(&["2917", "nope", "7", "424242"], GenreLocale::Fr),
        "Action / Casse briques, Plateforme"
    );
    assert_eq!(
        g.genre_string_from_ids_in(&["2917", "7"], GenreLocale::En),
        "Action / Breakout games, Platform"
    );
    assert_eq!(g.genre_string_from_ids_in(&[], GenreLocale::En), "");
}

#[test]
fn names_index() {
    let g = genres();
    let id = |name: &str| g.from_genre_name(name).map(|g| g.id);
    // any language, case-insensitive (Unicode)
    assert_eq!(id("action"), Some(10));
    assert_eq!(id("ACCIÓN"), Some(10));
    assert_eq!(id("acción"), Some(10));
    assert_eq!(id("JEU DE RÔLES"), Some(8));
    assert_eq!(id("jeu de rôles"), Some(8));
    // parent paths and alternative names
    assert_eq!(id("Action / Breakout Games"), Some(2917));
    assert_eq!(id("ACTION / CASSE BRIQUES"), Some(2917));
    assert_eq!(id("ball & paddle / breakout"), Some(2917));
    assert_eq!(id("role playing"), Some(8));
    // pass 2: a sub-genre's own name, never overwriting a top-level one
    assert_eq!(id("breakout games"), Some(2917));
    assert_eq!(id("jogos de rpg"), Some(8));
    assert_eq!(id("Action RPG"), Some(20688));
    // Batocera bug fixed: the matching part's genre is returned
    assert_eq!(id("Nope / Platform"), Some(7));
    assert_eq!(id("Nope/ Breakout games /Action"), Some(2917));
    // Batocera quirk: names without `/` are also tried trimmed
    assert_eq!(id("  platform\t"), Some(7));
    assert_eq!(id("unknown"), None);
    assert_eq!(id(""), None);
}

#[test]
fn convert_genre_text_to_ids() {
    let g = genres();
    let ids = |genre: &str| {
        let mut md = game(genre);
        g.convert_genre_to_genre_ids(&mut md);
        md.get(GENRE_IDS_KEY).to_owned()
    };
    assert_eq!(ids("Action"), "10");
    assert_eq!(ids("Action / Breakout games"), "2917");
    // comma lists, ascending ids, duplicates once
    assert_eq!(ids("Platform, Action, platform"), "7,10");
    // the last known `/` piece of a part
    assert_eq!(ids("Platform / Nope"), "7");
    assert_eq!(ids("Action / Platform, Nope / Role playing games"), "7,8");
    assert_eq!(ids("Nope, Role Playing"), "8");
    // nothing known: the ids are left as they were
    assert_eq!(ids("unknown"), "");
    let mut md = game("Nope / Never");
    md.set(GENRE_IDS_KEY, "123");
    g.convert_genre_to_genre_ids(&mut md);
    assert_eq!(md.get(GENRE_IDS_KEY), "123");
    // an empty genre changes nothing
    let mut md = game("");
    md.set(GENRE_IDS_KEY, "5");
    g.convert_genre_to_genre_ids(&mut md);
    assert_eq!(md.get(GENRE_IDS_KEY), "5");
}

#[test]
fn filters() {
    let g = genres();
    let mut md = game("");
    md.set(GENRE_IDS_KEY, "2917,,7,555, 8");
    assert_eq!(g.get_genre_filters_names(&md), ["10", "2917", "7", "8"]);
    assert!(g.genre_exists_in(&md, 10));
    assert!(g.genre_exists_in(&md, 2917));
    assert!(!g.genre_exists_in(&md, 555));
    assert!(!g.genre_exists_in(&md, 20688));
    assert!(g.get_genre_filters_names(&game("Action")).is_empty());
}

#[test]
fn filter_ids_derived_from_the_text() {
    let g = genres();
    // the ids Batocera's gamelist loading would store, computed without
    // writing them
    let md = game("Platform, Action / Breakout games");
    assert_eq!(g.game_genre_ids(&md), [7, 2917]);
    assert_eq!(g.genre_filter_ids(&md), [7, 10, 2917]);
    assert_eq!(md.get(GENRE_IDS_KEY), "");
    // the same ids as convertGenreToGenreIds
    let mut converted = md.clone();
    g.convert_genre_to_genre_ids(&mut converted);
    assert_eq!(converted.get(GENRE_IDS_KEY), "7,2917");
    // stored ids win; unknown ids and genres give no key
    let mut md = game("Platform");
    md.set(GENRE_IDS_KEY, "20688,555");
    assert_eq!(g.genre_filter_ids(&md), [8, 20688]);
    assert!(g.genre_filter_ids(&game("Nope")).is_empty());
    assert!(g.genre_filter_ids(&game("")).is_empty());
}

#[test]
fn invalid_files() {
    assert!(Genres::load_string("<nope/>").get_game_genres().is_empty());
    assert!(Genres::load_string("<genres").get_game_genres().is_empty());
    assert!(
        Genres::load_file("/nonexistent/genres.xml")
            .get_game_genres()
            .is_empty()
    );
}

#[test]
fn bundled_file() {
    let g = bundled();
    assert_eq!(g.get_game_genres().len(), 149);
    let id = |name: &str| g.from_genre_name(name).map(|g| g.id);
    assert_eq!(id("Action"), Some(10));
    assert_eq!(id("Action / Breakout games"), Some(2917));
    assert_eq!(id("Rollenspiele"), Some(8));
    assert_eq!(id("Role-Playing Game"), Some(8));
    assert!(id("Shoot'em Up").is_some());
    let lightgun = g.get_game_genre(&GENRE_LIGHTGUN.to_string()).unwrap();
    assert_eq!(lightgun.nom_en, "Lightgun Shooter");
    assert_eq!(
        g.get_game_genre(&GENRE_ADULT.to_string()).unwrap().nom_en,
        "Adult"
    );
    // every sub-genre's parent is a top-level genre of the file, except
    // two whose parent is missing from the file (Pachinko, 2844)
    let mut orphans = Vec::new();
    for genre in g.get_game_genres() {
        if genre.parent_id != 0 {
            let Some(parent) = g.parent_of(genre) else {
                orphans.push(genre.id);
                continue;
            };
            assert_eq!(parent.parent_id, 0, "{}", genre.nom_en);
            assert!(g.children_of(parent).any(|c| c.id == genre.id));
        }
    }
    assert_eq!(orphans, [2965, 2844]);
}

#[test]
fn global_instance() {
    let _lock = crate::core::test_lock::lock();
    init();
    assert!(get_game_genres().len() >= 149);
    assert!(genre_exists(10));
    assert_eq!(from_genre_name("platform").map(|g| g.id), Some(7));
    assert_eq!(parent_of(get_game_genre("2917").unwrap()).unwrap().id, 10);
    let mut md = game("Platform");
    convert_genre_to_genre_ids(&mut md);
    assert_eq!(md.get(GENRE_IDS_KEY), "7");
    assert_eq!(get_genre_filters_names(&md), ["7"]);
    assert!(genre_exists_in(&md, 7));
    assert_eq!(genre_string_from_ids(&["7"], false), "Platform");
    assert!(!genre_string_from_ids(&["7"], true).is_empty());
}

#[test]
fn display_genre_is_batocera_s_get_genre() {
    let _lock = crate::core::test_lock::lock();
    init();
    // the genres of the free-text genre, in the UI language
    assert_eq!(
        display_genre(&game("Platform")),
        genre_string_from_ids(&["7"], true)
    );
    // an unknown text: the ids read, else the text itself
    assert_eq!(display_genre(&game("Zorglub")), "Zorglub");
    let mut md = game("Zorglub");
    md.set(GENRE_IDS_KEY, "7");
    assert_eq!(display_genre(&md), genre_string_from_ids(&["7"], true));
    assert_eq!(display_genre(&game("")), "");
}

#[test]
fn integers() {
    assert_eq!(to_integer(""), 0);
    assert_eq!(to_integer("  42"), 42);
    assert_eq!(to_integer("-7"), -7);
    assert_eq!(to_integer("+7"), 7);
    assert_eq!(to_integer("12.5"), 12);
    assert_eq!(to_integer("12 abc"), 12);
    assert_eq!(to_integer("12\r\n"), 12);
    assert_eq!(to_integer("12a"), 0);
    assert_eq!(to_integer("a12"), 0);
}

#[test]
fn upper_case() {
    assert_eq!(to_upper("Jeu de rôles"), "JEU DE RÔLES");
    assert_eq!(to_upper("straße"), "STRAßE");
    assert_eq!(to_upper("ロールプレイング"), "ロールプレイング");
}
