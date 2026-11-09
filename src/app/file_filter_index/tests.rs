//! Characterization tests of `FileFilterIndex` and `CollectionFilter`.
//! (ES's index on gamelists is also tested in `system_data/tests.rs`.)

use super::*;
use crate::app::file_data::FileDataRef;
use crate::app::guis::test_util::{Fixture, child};
use crate::app::system_data::SystemDataRef;

/// Re-indexes `game` after setting `key` to `value`.
fn set(game: &FileDataRef, key: &str, value: &str) {
    let system = game.get_system();
    system.get_index().borrow_mut().remove_from_index(game);
    game.metadata.borrow_mut().set(key, value);
    system.get_index().borrow_mut().add_to_index(game);
}

/// The names of the games of `system` the index shows, with their score.
fn shown(system: &SystemDataRef) -> Vec<(String, i32)> {
    let idx = system.get_index().borrow();
    let mut out: Vec<(String, i32)> = system
        .get_root_folder()
        .get_children()
        .iter()
        .map(|f| (f.get_name(), idx.show_file_score(f)))
        .filter(|(_, score)| *score != 0)
        .collect();
    out.sort();
    out
}

fn names(system: &SystemDataRef) -> Vec<String> {
    shown(system).into_iter().map(|(n, _)| n).collect()
}

#[test]
fn declarations() {
    let idx = FileFilterIndex::new();
    let labels: Vec<_> = idx
        .get_filter_data_decls()
        .iter()
        .map(|d| d.menu_label)
        .collect();
    assert_eq!(
        labels,
        [
            "FAVORITES",
            "GENRE",
            "PLAYERS",
            "PUBLISHER / DEVELOPER",
            "RATING",
            "KIDGAME",
            "HIDDEN"
        ]
    );
    assert!(!idx.is_filtered());

    // Batocera's menu: every type once, in Batocera's order
    let all = idx.get_all_filter_data_decls();
    assert_eq!(all.len(), TYPE_COUNT - 1);
    for t in ES_TYPES.into_iter().chain(BATOCERA_TYPES) {
        assert_eq!(all.iter().filter(|d| d.r#type == t).count(), 1, "{t:?}");
    }
    let labels: Vec<_> = all.iter().map(|d| d.menu_label).collect();
    assert_eq!(labels[..4], ["GENRE", "FAMILY", "PLAYERS", "TAG"]);
    assert_eq!(labels.last(), Some(&"PUBLISHER / DEVELOPER"));
}

#[test]
fn set_filter_keeps_known_keys_only() {
    let mut idx = FileFilterIndex::new();
    idx.state_mut(GenreFilter).all_keys.insert("RPG".into(), 2);
    idx.set_filter(GenreFilter, &["RPG".to_owned(), "SHMUP".to_owned()]);
    assert!(idx.is_filtered());
    assert_eq!(idx.current_filtered_keys(GenreFilter), ["RPG"]);
    assert_eq!(idx.get_filter(GenreFilter), Some(&["RPG".to_owned()][..]));
    assert!(idx.is_key_being_filtered_by("RPG", GenreFilter));
    assert!(!idx.is_key_being_filtered_by("RPG", PlayerFilter));
    assert_eq!(idx.get_filter(PlayerFilter), Option::None);

    // unknown values still turn the filter on
    idx.set_filter(PlayerFilter, &["9".to_owned()]);
    assert!(idx.is_filtered_by(PlayerFilter));
    assert!(idx.current_filtered_keys(PlayerFilter).is_empty());

    idx.set_filter(PlayerFilter, &[]);
    assert!(!idx.is_filtered_by(PlayerFilter));

    // the keys Batocera always offers are known before any indexing
    idx.set_filter(HasMediaFilter, &["video".to_owned(), "nothing".to_owned()]);
    assert_eq!(idx.current_filtered_keys(HasMediaFilter), ["video"]);
    idx.set_filter(PlayedFilter, &["TRUE".to_owned()]);
    assert_eq!(idx.current_filtered_keys(PlayedFilter), ["TRUE"]);

    idx.set_filter(None, &[]);
    assert!(!idx.is_filtered());
}

#[test]
fn import_and_reset_index() {
    let mut a = FileFilterIndex::new();
    let mut b = FileFilterIndex::new();
    a.manage_index_entry(GenreFilter, "RPG", false, false);
    b.manage_index_entry(GenreFilter, "RPG", false, false);
    b.manage_index_entry(GenreFilter, "RPG", false, false);
    b.manage_index_entry(KidgameFilter, "TRUE", false, false);
    b.manage_index_entry(FamilyFilter, "MARIO", false, false);
    a.import_index(&b);
    assert_eq!(a.all_index_keys(GenreFilter)["RPG"], 3);
    assert_eq!(a.all_index_keys(KidgameFilter)["TRUE"], 1);
    assert_eq!(a.all_index_keys(FamilyFilter)["MARIO"], 1);

    a.set_filter(GenreFilter, &["RPG".to_owned()]);
    a.text = TextFilter {
        text: "x".into(),
        ..TextFilter::default()
    };
    a.extended = true;
    a.reset_index();
    // ES bug fixed: filters and indexes cleared (Batocera: the text too)
    assert!(!a.is_filtered());
    assert!(!a.is_extended_indexed());
    assert!(a.all_index_keys(GenreFilter).is_empty());
    assert!(a.all_index_keys(KidgameFilter).is_empty());
    assert!(a.all_index_keys(FamilyFilter).is_empty());
    a.import_index(&b);

    a.manage_index_entry(KidgameFilter, "TRUE", true, false);
    assert!(!a.all_index_keys(KidgameFilter).contains_key("TRUE"));
    // removing a missing entry only logs
    a.manage_index_entry(KidgameFilter, "TRUE", true, false);
    a.manage_index_entry(KidgameFilter, UNKNOWN_LABEL, false, false);
    assert!(a.all_index_keys(KidgameFilter).is_empty());
    // unless forced (languages and regions)
    a.manage_index_entry(LangFilter, UNKNOWN_LABEL, false, true);
    assert_eq!(a.all_index_keys(LangFilter)[UNKNOWN_LABEL], 1);
}

#[test]
fn jaro_winkler() {
    let close = |a: f32, b: f32| (a - b).abs() < 1e-3;
    assert!(close(jw_distance("MARTHA", "MARHTA", true), 0.961));
    assert!(close(jw_distance("DIXON", "DICKSONX", true), 0.813));
    assert!(close(jw_distance("martha", "MARHTA", false), 0.961));
    assert_eq!(jw_distance("martha", "MARTHA", false), 1.0);
    assert!(jw_distance("martha", "MARTHA", true) < 0.5);
    assert_eq!(jw_distance("", "a", false), 0.0);
    assert_eq!(jw_distance("a", "b", false), 0.0);
    // Batocera quirk: the transpositions are halved with an integer
    // division (3 / 2 = 1)
    assert!(close(jw_distance("abc", "bca", true), 0.0));
    assert!(close(
        jw_distance("abcd", "badc", true),
        (1.0 + 1.0 + 0.5) / 3.0
    ));
}

#[test]
fn simplified_words() {
    assert_eq!(
        simplify("The Legend of Zelda: A Link to the Past"),
        ["legend", "zelda", "link", "past"]
    );
    assert_eq!(
        simplify("Super Mario Bros. - Lost Levels"),
        ["super", "mario", "bros", "lost", "levels"]
    );
    assert_eq!(simplify("ÉTÉ-Été"), ["été-été"]);
    assert!(simplify("").is_empty());
}

fn games(fx: &Fixture) -> SystemDataRef {
    fx.system(
        "nes",
        &[],
        &[
            "Super Mario Bros.nes",
            "Super Mario Bros 3.nes",
            "Mario Kart.nes",
            "The Legend of Zelda.nes",
            "Zelda II.nes",
            "Pokémon.nes",
            "中国象棋.nes",
        ],
    )
}

#[test]
fn text_filter() {
    let fx = Fixture::new();
    let system = games(&fx);
    let idx = || system.get_index().borrow_mut();

    idx().set_text_filter("mario", false);
    assert!(idx().is_filtered());
    assert_eq!(idx().get_text_filter(), "mario");
    assert!(!idx().has_relevancy());
    assert_eq!(
        shown(&system),
        [
            ("Mario Kart".to_owned(), 1),
            ("Super Mario Bros".to_owned(), 1),
            ("Super Mario Bros 3".to_owned(), 1)
        ]
    );

    // a,b: either
    idx().set_text_filter("kart, zelda ,", false);
    assert_eq!(
        names(&system),
        ["Mario Kart", "The Legend of Zelda", "Zelda II"]
    );

    // ASCII case-insensitive only
    idx().set_text_filter("POKéMON", false);
    assert_eq!(names(&system), ["Pokémon"]);
    idx().set_text_filter("pokemon", false);
    assert!(names(&system).is_empty());

    // pinyin initials only with a Chinese UI language
    idx().set_text_filter("zgxq", false);
    assert!(names(&system).is_empty());
    settings::set_string("Language", "zh_CN");
    idx().set_text_filter("zgxq", false);
    assert_eq!(shown(&system), [("中国象棋".to_owned(), 2)]);
    idx().set_text_filter("zz,zg", false);
    assert_eq!(shown(&system), [("中国象棋".to_owned(), 2)]);
    settings::set_string("Language", "en_US");

    // with another filter: both must match
    let kart = child(system.get_root_folder(), "Mario Kart");
    set(&kart, "genre", "Racing");
    idx().ensure_extended_index(system.get_root_folder());
    idx().set_text_filter("mario", false);
    // genre 28, "Race, Driving" ("Racing" is one of its names)
    idx().set_filter(GenreFilter, &["28".to_owned()]);
    assert_eq!(shown(&system), [("Mario Kart".to_owned(), 1)]);
    assert_eq!(
        idx().get_display_label(true),
        "SEARCH : mario, GENRE : Race, Driving"
    );
    assert_eq!(idx().get_display_label(false), "GENRE : Race, Driving");

    // folders show when a child does; clearing removes the text
    idx().clear_all_filters();
    assert!(!idx().is_filtered());
    assert_eq!(idx().get_text_filter(), "");
}

#[test]
fn relevance_search() {
    let fx = Fixture::new();
    let system = games(&fx);
    let idx = || system.get_index().borrow_mut();

    idx().set_text_filter("super mario bros", true);
    assert!(idx().has_relevancy());
    let scores = shown(&system);
    // exact name (case-insensitive) 1, prefix 2; "Mario Kart" shares one
    // word of three and is not similar enough
    assert_eq!(
        scores,
        [
            ("Super Mario Bros".to_owned(), 1),
            ("Super Mario Bros 3".to_owned(), 2)
        ]
    );

    // one word: substring 3
    idx().set_text_filter("zelda", true);
    assert_eq!(
        shown(&system),
        [
            ("The Legend of Zelda".to_owned(), 3),
            ("Zelda II".to_owned(), 2)
        ]
    );

    // several words: by common words, then by similarity
    idx().set_text_filter("legend zelda", true);
    // "the" and "of" dropped: common 2, at start 2, continuous 2:
    // 1000 - (4 + 6 + 2)
    assert_eq!(shown(&system), [("The Legend of Zelda".to_owned(), 988)]);
    idx().set_text_filter("mario bros 3", true);
    // filters [mario, bros] ("3" is too short); "Super Mario Bros (3)":
    // common 2, at start 0, continuous 2: 1000 - (0 + 6 + 2); "Mario
    // Kart": one common word of two, by similarity
    let dist = jw_distance("mario bros 3", "Mario Kart", false);
    assert!(f64::from(dist) > 0.66);
    assert_eq!(
        shown(&system),
        [
            ("Mario Kart".to_owned(), (1500.0 - 500.0 * dist) as i32),
            ("Super Mario Bros".to_owned(), 992),
            ("Super Mario Bros 3".to_owned(), 992)
        ]
    );
    // one common word of two: Jaro-Winkler above 0.66
    idx().set_text_filter("zelda adventure", true);
    let scores = shown(&system);
    let zelda = scores.iter().find(|(n, _)| n == "Zelda II");
    let dist = jw_distance("zelda adventure", "Zelda II", false);
    if f64::from(dist) > 0.66 {
        assert_eq!(zelda.unwrap().1, (1500.0 - 500.0 * dist) as i32);
    } else {
        assert!(zelda.is_none());
    }
}

#[test]
fn players_by_range() {
    let fx = Fixture::new();
    let system = games(&fx);
    let root = system.get_root_folder();
    set(&child(root, "Mario Kart"), "players", "1-4");
    set(&child(root, "Zelda II"), "players", "2+");
    set(&child(root, "Pokémon"), "players", "3");
    set(&child(root, "Super Mario Bros"), "players", "x");
    let idx = || system.get_index().borrow_mut();
    // ES's index: the values as written
    assert_eq!(
        idx()
            .counted()
            .all_index_keys(PlayerFilter)
            .keys()
            .collect::<Vec<_>>(),
        ["1", "1-4", "2+", "3", "x"]
    );

    idx().set_filter(PlayerFilter, &["3".to_owned()]);
    // 1-4, 2+ (2 to 99999) and 3 (1 to 3)
    assert_eq!(names(&system), ["Mario Kart", "Pokémon", "Zelda II"]);
    idx().set_filter(PlayerFilter, &["1-4".to_owned()]);
    // ES's exact match
    assert_eq!(names(&system), ["Mario Kart"]);
    idx().set_filter(PlayerFilter, &["1".to_owned()]);
    // "1" is 1 player (the default), "3" is 1 to 3, "x" is nothing
    assert_eq!(
        names(&system),
        [
            "Mario Kart",
            "Pokémon",
            "Super Mario Bros 3",
            "The Legend of Zelda",
            "中国象棋"
        ]
    );
}

#[test]
fn genre_filter_uses_batocera_genres() {
    let fx = Fixture::new();
    let system = games(&fx);
    let root = system.get_root_folder();
    let game = |name| child(root, name);
    // 7: Platform; "Shooter / Vertical": 2889 under 2646 (Shooter);
    // "Action/Adventure": 3566 under 10 (Action); "Arcade / Platform":
    // the last known part (7)
    set(&game("Super Mario Bros"), "genre", "Platform");
    set(&game("Super Mario Bros 3"), "genre", "plateforme");
    set(&game("Zelda II"), "genre", "Shooter / Vertical");
    set(&game("The Legend of Zelda"), "genre", "Action / Adventure");
    set(&game("Mario Kart"), "genre", "Arcade / Platform");
    set(&game("Pokémon"), "genre", "Monster Collecting");
    for f in root.get_children().iter() {
        f.metadata.borrow_mut().reset_changed_flag();
    }

    // indexed when a menu asks, not at load
    assert!(
        system
            .get_index()
            .borrow_mut()
            .counted()
            .all_index_keys(GenreFilter)
            .is_empty()
    );
    system.get_index().borrow_mut().ensure_extended_index(root);
    let keys = || -> Vec<(String, i32)> {
        let idx = system.get_index().borrow();
        let mut keys: Vec<_> = idx
            .all_index_keys(GenreFilter)
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .collect();
        keys.sort_by_key(|(k, _)| k.parse::<i32>().unwrap());
        keys
    };
    // a sub-genre under its parent too; no key for an unknown genre or a
    // game without genre (Batocera has no UNKNOWN genre)
    assert_eq!(
        keys(),
        [
            ("7".to_owned(), 3),
            ("10".to_owned(), 1),
            ("2646".to_owned(), 1),
            ("2889".to_owned(), 1),
            ("3566".to_owned(), 1),
        ]
    );
    // the gamelists are unchanged: the ids are not stored
    for f in root.get_children().iter() {
        let md = f.metadata.borrow();
        assert!(!md.was_changed(), "{}", f.get_name());
        assert_eq!(md.get_opt("genres"), Option::None);
    }

    let filter = |keys: &[&str]| {
        let keys: Vec<String> = keys.iter().map(|k| (*k).to_owned()).collect();
        system
            .get_index()
            .borrow_mut()
            .set_filter(GenreFilter, &keys);
        names(&system)
    };
    assert_eq!(
        filter(&["7"]),
        ["Mario Kart", "Super Mario Bros", "Super Mario Bros 3"]
    );
    // a parent genre shows its sub-genres' games
    assert_eq!(filter(&["2646"]), ["Zelda II"]);
    assert_eq!(filter(&["2889", "10"]), ["The Legend of Zelda", "Zelda II"]);
    assert_eq!(
        system.get_index().borrow().get_display_label(false),
        "GENRE : Vertical, Action"
    );

    // the in-memory ids (metadata editor, scrapers) win over the text
    let pokemon = game("Pokémon");
    set(&pokemon, "genres", "2889");
    assert_eq!(filter(&["2646"]), ["Pokémon", "Zelda II"]);
    assert_eq!(keys()[2], ("2646".to_owned(), 2));
    // removing a game takes its keys out
    system.get_index().borrow_mut().remove_from_index(&pokemon);
    system
        .get_index()
        .borrow_mut()
        .remove_from_index(&game("Zelda II"));
    assert!(!keys().iter().any(|(k, _)| k == "2646" || k == "2889"));
}

#[test]
fn batocera_dimensions_are_indexed_lazily() {
    let fx = Fixture::new();
    let system = games(&fx);
    let root = system.get_root_folder();
    let kart = child(root, "Mario Kart");
    let zelda = child(root, "Zelda II");
    set(&kart, "family", "Mario");
    set(&kart, "releasedate", "19920827T000000");
    set(&kart, "lang", "en,fr");
    set(&kart, "region", "eu");
    set(&kart, "tags", "beta, demo");
    set(&kart, "playcount", "2");
    set(&zelda, "releasedate", "garbage");
    set(&zelda, "lang", "ja");

    // nothing indexed for Batocera's types at load
    assert!(!system.get_index().borrow().is_extended_indexed());
    assert!(
        system
            .get_index()
            .borrow_mut()
            .counted()
            .all_index_keys(FamilyFilter)
            .is_empty()
    );

    system.get_index().borrow_mut().ensure_extended_index(root);
    let idx = || system.get_index().borrow_mut();
    assert!(idx().is_extended_indexed());
    let keys = |t| -> Vec<(String, i32)> {
        idx()
            .counted()
            .all_index_keys(t)
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .collect()
    };
    assert_eq!(keys(FamilyFilter), [("MARIO".to_owned(), 1)]);
    assert_eq!(keys(YearFilter), [("1992".to_owned(), 1)]);
    assert_eq!(
        keys(LangFilter),
        [
            ("EN".to_owned(), 1),
            ("FR".to_owned(), 1),
            ("JA".to_owned(), 1),
            (UNKNOWN_LABEL.to_owned(), 5)
        ]
    );
    assert_eq!(
        keys(TagFilter),
        [("BETA".to_owned(), 1), ("DEMO".to_owned(), 1)]
    );
    assert_eq!(
        keys(PlayedFilter),
        [("FALSE".to_owned(), 1), ("TRUE".to_owned(), 1)]
    );
    assert_eq!(keys(HasMediaFilter).len(), MEDIA_KEYS.len());
    // ES's index untouched
    assert!(
        idx()
            .counted()
            .all_index_keys(FamilyFilter)
            .contains_key("MARIO")
    );

    // kept up to date afterwards
    set(&zelda, "family", "Zelda");
    assert_eq!(idx().counted().all_index_keys(FamilyFilter)["ZELDA"], 1);
    set(&zelda, "family", "");
    assert!(
        !idx()
            .counted()
            .all_index_keys(FamilyFilter)
            .contains_key("ZELDA")
    );

    idx().set_filter(LangFilter, &["FR".to_owned()]);
    assert_eq!(names(&system), ["Mario Kart"]);
    idx().set_filter(LangFilter, &[UNKNOWN_LABEL.to_owned()]);
    assert_eq!(names(&system).len(), 5);
    idx().reset_filters();
    idx().set_filter(TagFilter, &["DEMO".to_owned()]);
    assert_eq!(names(&system), ["Mario Kart"]);
    idx().reset_filters();
    idx().set_filter(YearFilter, &["1992".to_owned()]);
    idx().set_filter(PlayedFilter, &["TRUE".to_owned()]);
    assert_eq!(names(&system), ["Mario Kart"]);
    idx().set_filter(PlayedFilter, &["FALSE".to_owned()]);
    assert!(names(&system).is_empty());
    assert_eq!(
        idx().get_display_label(false),
        "YEAR : 1992, ALREADY PLAYED : FALSE"
    );
    idx().reset_filters();

    // traits: achievements from the cheevos id, others from the provider
    set(&zelda, "cheevosId", "12");
    idx().set_filter(CheevosFilter, &["TRUE".to_owned()]);
    assert_eq!(names(&system), ["Zelda II"]);
    idx().reset_filters();
    idx().set_filter(VerticalFilter, &["TRUE".to_owned()]);
    assert!(names(&system).is_empty());
    set_game_trait_provider(Some(|game, t| {
        t == GameTrait::Vertical && game.metadata.borrow().get("name") == "Mario Kart"
    }));
    assert_eq!(names(&system), ["Mario Kart"]);
    set_game_trait_provider(Option::None);
}

#[test]
fn media_filters() {
    let fx = Fixture::new();
    let system = games(&fx);
    let root = system.get_root_folder();
    let image = format!("{}/kart.png", fx.roms);
    std::fs::write(&image, "").unwrap();
    let video = format!("{}/zelda.mp4", fx.roms);
    std::fs::write(&video, "").unwrap();
    set(&child(root, "Mario Kart"), "image", &image);
    set(&child(root, "Zelda II"), "video", &video);
    set(&child(root, "Pokémon"), "image", "/nonexistent/x.png");
    let idx = || system.get_index().borrow_mut();

    idx().set_filter(HasMediaFilter, &["image".to_owned()]);
    assert_eq!(names(&system), ["Mario Kart"]);
    idx().set_filter(HasMediaFilter, &["image".to_owned(), "video".to_owned()]);
    assert_eq!(names(&system), ["Mario Kart", "Zelda II"]);
    idx().reset_filters();
    idx().set_filter(MissingMediaFilter, &["image".to_owned()]);
    assert_eq!(names(&system).len(), 6);
    assert!(!names(&system).contains(&"Mario Kart".to_owned()));

    // old dynamic collections: TRUE / FALSE, any media
    idx().reset_filters();
    idx().state_mut(HasMediaFilter).filtered_by = true;
    idx().state_mut(HasMediaFilter).filtered_keys = vec!["TRUE".to_owned()];
    assert_eq!(names(&system), ["Mario Kart", "Zelda II"]);
    assert!(is_image("/a/B.JPEG"));
    assert!(!is_image("/a/b.mp4"));
}

#[test]
fn copy_from_another_index() {
    let fx = Fixture::new();
    let system = games(&fx);
    let mut idx = FileFilterIndex::new();
    {
        let mut source = system.get_index().borrow_mut();
        set_genre_and_filter(&mut source);
    }
    idx.copy_from(&system.get_index().borrow());
    assert_eq!(idx.get_text_filter(), "ma");
    assert!(idx.is_filtered_by(PlayerFilter));
    assert_eq!(idx.current_filtered_keys(PlayerFilter), ["1"]);
    assert_eq!(idx, *system.get_index().borrow());
}

fn set_genre_and_filter(idx: &mut FileFilterIndex) {
    idx.set_text_filter("ma", false);
    idx.set_filter(PlayerFilter, &["1".to_owned()]);
}

#[test]
fn dynamic_collections() {
    let fx = Fixture::new();
    let nes = games(&fx);
    let snes = fx.system("snes", &[], &["Super Metroid.nes", "Super Mario World.nes"]);
    std::fs::create_dir_all(crate::app::collection_system_manager::get_collections_folder())
        .unwrap();
    let all = |filter: &CollectionFilter| -> Vec<(String, i32)> {
        let mut out = Vec::new();
        for system in [&nes, &snes] {
            for game in system.get_root_folder().get_children().iter() {
                let score = filter.show_file(game);
                if score != 0 {
                    out.push((game.get_name(), score));
                }
            }
        }
        out.sort();
        out
    };

    // an empty filter shows every game
    let mut filter = CollectionFilter::new();
    assert!(filter.create("everything"));
    assert!(!filter.is_filtered());
    assert_eq!(all(&filter).len(), 9);
    assert_eq!(
        std::fs::read_to_string(CollectionFilter::path_for("everything")).unwrap(),
        "<?xml version=\"1.0\"?>\n<filter name=\"everything\" />\n"
    );

    // Batocera bug fixed: systems only shows the games of those systems
    filter.set_system_selected("snes", true);
    assert!(filter.is_filtered());
    assert!(filter.is_system_selected("snes"));
    assert!(!filter.is_system_selected("nes"));
    assert_eq!(
        all(&filter),
        [
            ("Super Mario World".to_owned(), 1),
            ("Super Metroid".to_owned(), 1)
        ]
    );

    // text and filters, saved and loaded
    filter.set_system_selected("nes", true);
    filter.index_mut().set_text_filter("mario", false);
    filter.index_mut().state_mut(PlayedFilter).filtered_by = true;
    filter.index_mut().state_mut(PlayedFilter).filtered_keys = vec!["FALSE".to_owned()];
    // genres by id (7: Platform; an unknown id is not written)
    filter.index_mut().state_mut(GenreFilter).filtered_keys =
        vec!["7".to_owned(), "999999".to_owned()];
    assert!(filter.save());
    let path = CollectionFilter::path_for("everything");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "<?xml version=\"1.0\"?>\n<filter name=\"everything\">\n\t<system>nes</system>\n\
         \t<system>snes</system>\n\t<text>mario</text>\n\t<genre>PLATFORM</genre>\n\
         \t<played>FALSE</played>\n</filter>\n"
    );

    let mut loaded = CollectionFilter::new();
    loaded.set_system_selected("gb", true);
    assert!(loaded.load(&path));
    assert_eq!(loaded.get_name(), "everything");
    assert_eq!(loaded.get_path(), path);
    // Batocera bug fixed: "gb" from before is gone
    assert_eq!(
        loaded.selected_systems().collect::<Vec<_>>(),
        ["nes", "snes"]
    );
    assert_eq!(loaded.index().get_text_filter(), "mario");
    assert!(loaded.index().is_filtered_by(GenreFilter));
    assert_eq!(loaded.index().current_filtered_keys(GenreFilter), ["7"]);
    assert!(loaded.index().is_filtered_by(PlayedFilter));
    assert!(!loaded.index().is_filtered_by(PlayerFilter));

    let root = nes.get_root_folder();
    set(&child(root, "Mario Kart"), "genre", "Platform");
    set(
        &child(snes.get_root_folder(), "Super Mario World"),
        "genre",
        "Platform",
    );
    set(
        &child(snes.get_root_folder(), "Super Mario World"),
        "playcount",
        "1",
    );
    assert_eq!(all(&loaded), [("Mario Kart".to_owned(), 1)]);

    // missing file: false, silently; invalid file: false
    assert!(!loaded.load("/nonexistent/x.xcc"));
    let bad = format!("{}/bad.xcc", fx.roms);
    std::fs::write(&bad, "<other/>").unwrap();
    assert!(!loaded.load(&bad));
    std::fs::write(
        &bad,
        "<filter><players>2</players><players>2</players></filter>",
    )
    .unwrap();
    assert!(loaded.load(&bad));
    // the name defaults to the file's
    assert_eq!(loaded.get_name(), "bad");
    assert_eq!(loaded.index().current_filtered_keys(PlayerFilter), ["2"]);
    assert_eq!(loaded.selected_systems().count(), 0);
    loaded.reset_system_filter();

    // from a system's current filters (Batocera bug fixed: they are kept)
    nes.get_index().borrow_mut().set_text_filter("zelda", false);
    nes.get_index()
        .borrow_mut()
        .set_filter(PlayerFilter, &["1".to_owned()]);
    let mut from = CollectionFilter::new();
    assert!(from.create_from_system("zeldas", &nes));
    assert_eq!(from.selected_systems().collect::<Vec<_>>(), ["nes"]);
    assert_eq!(from.index().get_text_filter(), "zelda");
    assert_eq!(from.index().current_filtered_keys(PlayerFilter), ["1"]);
    assert_eq!(
        all(&from),
        [
            ("The Legend of Zelda".to_owned(), 1),
            ("Zelda II".to_owned(), 1)
        ]
    );
    let mut reloaded = CollectionFilter::new();
    assert!(reloaded.load(&CollectionFilter::path_for("zeldas")));
    assert_eq!(all(&reloaded), all(&from));
}

/// ES's `getIndexableKey` for its types, step by step (`toUpper`, `trim`,
/// the secondary keys, the final `trim`): the reference the copy-free
/// version is checked against.
fn es_indexable_key(game: &FileData, t: FilterIndexType, secondary: bool) -> String {
    let md = game.metadata.borrow();
    let mut key = String::new();
    match t {
        GenreFilter => {
            key = string_util::trim(&string_util::to_upper(md.get("genre")));
            if secondary && !key.is_empty() {
                let new_key = key.split('/').next().unwrap_or("");
                key = if !new_key.is_empty() && new_key != key {
                    new_key.to_owned()
                } else {
                    String::new()
                };
            }
        }
        PlayerFilter if !secondary => key = md.get("players").to_owned(),
        PubdevFilter => {
            key = string_util::trim(&string_util::to_upper(md.get("publisher")));
            key = if (secondary && !key.is_empty()) || (!secondary && key.is_empty()) {
                string_util::to_upper(md.get("developer"))
            } else {
                string_util::to_upper(md.get("publisher"))
            };
        }
        RatingsFilter if !secondary => {
            let rating = md.get("rating");
            if !rating.is_empty()
                && let (value, 1..) = crate::app::meta_data::strtod(rating)
            {
                key = ((value * 5.0 + 0.5) as i32).max(0).to_string() + " STARS";
            }
        }
        FavoritesFilter | HiddenFilter | KidgameFilter => {
            if game.get_type() != FileType::Game {
                return "FALSE".to_owned();
            }
            let k = match t {
                FavoritesFilter => "favorite",
                HiddenFilter => "hidden",
                _ => "kidgame",
            };
            key = string_util::to_upper(md.get(k));
        }
        _ => {}
    }
    key = string_util::trim(&key);
    if key.is_empty() || (t == RatingsFilter && key == "0 STARS") {
        key = UNKNOWN_LABEL.to_owned();
    }
    key
}

#[test]
fn indexable_keys_match_es_steps() {
    let fx = Fixture::new();
    let system = games(&fx);
    let game = child(system.get_root_folder(), "Mario Kart");
    let idx = FileFilterIndex::new();
    let values = [
        "",
        " ",
        "\t",
        "Action",
        " action ",
        "Action/Platform",
        "action / platform ",
        "/x",
        "x/",
        " / ",
        "true",
        "TRUE",
        " False ",
        "yes",
        "Ünïcode é",
        "1-4",
        "2+",
        "0",
        "0.05",
        "0.1",
        "0.5",
        "0.95",
        "1",
        "1.4",
        "-1",
        "abc",
        " 0.7x",
        "1e1",
    ];
    for key in [
        "genre",
        "players",
        "publisher",
        "developer",
        "rating",
        "favorite",
        "hidden",
        "kidgame",
    ] {
        for value in values {
            for other in ["", "Nintendo", " sega "] {
                {
                    let mut md = game.metadata.borrow_mut();
                    for k in [
                        "genre",
                        "players",
                        "publisher",
                        "developer",
                        "rating",
                        "favorite",
                        "hidden",
                        "kidgame",
                    ] {
                        md.set(k, other);
                    }
                    md.set(key, value);
                }
                for t in ES_TYPES {
                    for secondary in [false, true] {
                        assert_eq!(
                            idx.get_indexable_key(&game, t, secondary),
                            es_indexable_key(&game, t, secondary),
                            "{key}={value:?} others={other:?} {t:?} {secondary}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn deferred_counts_are_es_counts() {
    let fx = Fixture::new();
    let system = games(&fx);
    let root = system.get_root_folder().clone();
    // a loaded system counts its games when first read
    assert!(system.get_index().borrow().is_indexing_deferred());
    // edits meanwhile (the metadata editor's remove, change, add) and a
    // game deleted
    set(&child(&root, "Zelda II"), "players", "4");
    set(&child(&root, "Mario Kart"), "favorite", "true");
    child(&root, "Pokémon").destroy();
    assert!(system.get_index().borrow().is_indexing_deferred());

    // ES's counts: every game left, counted eagerly
    let mut eager = FileFilterIndex::new();
    for game in root.get_files_recursive(FileType::Game.mask(), false) {
        eager.add_to_index(&game);
    }
    let mut idx = system.get_index().borrow_mut();
    // an import counts a deferred source
    let mut imported = FileFilterIndex::new();
    imported.import_index(&idx);
    idx.ensure_indexed();
    assert!(!idx.is_indexing_deferred());
    for t in ES_TYPES.into_iter().chain(BATOCERA_TYPES) {
        assert_eq!(idx.all_index_keys(t), eager.all_index_keys(t), "{t:?}");
        assert_eq!(imported.all_index_keys(t), eager.all_index_keys(t), "{t:?}");
    }
    // counted from now on
    drop(idx);
    set(&child(&root, "Zelda II"), "players", "1");
    assert!(
        system
            .get_index()
            .borrow_mut()
            .counted()
            .all_index_keys(PlayerFilter)
            .contains_key("1")
    );
}
