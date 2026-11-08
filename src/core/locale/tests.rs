use super::*;

const FR: &str = r#"# French translation
msgid ""
msgstr ""
"Project-Id-Version: test\n"
"Plural-Forms: nplurals=2; plural=(n > 1);\n"

msgid "UI SETTINGS"
msgstr "PARAMÈTRES DE L'INTERFACE"

#. a comment
#: es-app/src/guis/GuiMenu.cpp
msgid ""
"ARE YOU SURE "
"YOU WANT\n"
"TO QUIT?"
msgstr ""
"VOULEZ-VOUS "
"VRAIMENT\n"
"QUITTER ?"

#, fuzzy
msgid "SCRAPE"
msgstr "SCRAPER"

msgid "UNTRANSLATED"
msgstr ""

msgctxt "game"
msgid "OPTIONS"
msgstr "OPTIONS DU JEU"

msgid "BACK"
msgstr "RETOUR"

msgctxt "menu"
msgid "BACK"
msgstr "PRÉCÉDENT"

msgid "{} GAME"
msgid_plural "{} GAMES"
msgstr[0] "{} JEU"
msgstr[1] "{} JEUX"

msgid "QUOTE \"{}\"\tTAB \\"
msgstr "CITATION « {} »\tTAB \\"

#~ msgid "OLD"
#~ msgstr "VIEUX"
"#;

const RU_HEADER: &str = r#"msgid ""
msgstr ""
"Plural-Forms: nplurals=3; plural=(n%10==1 && n%100!=11 ? 0 : n%10>=2 && "
"n%10<=4 && (n%100<10 || n%100>=20) ? 1 : 2);\n"

msgid "{} FILE"
msgid_plural "{} FILES"
msgstr[0] "{} ФАЙЛ"
msgstr[1] "{} ФАЙЛА"
msgstr[2] "{} ФАЙЛОВ"
"#;

fn fr() -> &'static Catalog {
    Box::leak(Box::new(Catalog::parse("fr_FR", FR)))
}

#[test]
fn english_returns_the_msgid_without_a_catalog() {
    set_catalog(None);
    assert_eq!(tr("UI SETTINGS"), "UI SETTINGS");
    assert_eq!(tr_ctx("menu", "BACK"), "BACK");
    assert_eq!(ngettext("{} GAME", "{} GAMES", 1), "{} GAME");
    assert_eq!(ngettext("{} GAME", "{} GAMES", 0), "{} GAMES");
    assert_eq!(ngettext("{} GAME", "{} GAMES", 2), "{} GAMES");
    assert!(!is_rtl());
    assert_eq!(current_language(), None);
    assert_eq!(date_format(), "%m/%d/%Y");
}

#[test]
fn parses_entries_continuations_and_escapes() {
    let c = fr();
    assert_eq!(c.get("UI SETTINGS"), Some("PARAMÈTRES DE L'INTERFACE"));
    assert_eq!(
        c.get("ARE YOU SURE YOU WANT\nTO QUIT?"),
        Some("VOULEZ-VOUS VRAIMENT\nQUITTER ?")
    );
    assert_eq!(
        c.get("QUOTE \"{}\"\tTAB \\"),
        Some("CITATION « {} »\tTAB \\")
    );
    // fuzzy, untranslated and obsolete entries are left out
    assert_eq!(c.get("SCRAPE"), None);
    assert_eq!(c.get("UNTRANSLATED"), None);
    assert_eq!(c.get("OLD"), None);
    assert_eq!(c.get(""), None);
}

#[test]
fn translates_through_the_current_catalog() {
    set_catalog(Some(fr()));
    assert_eq!(tr("UI SETTINGS"), "PARAMÈTRES DE L'INTERFACE");
    assert_eq!(tr("NOT IN THE CATALOG"), "NOT IN THE CATALOG");
    assert_eq!(current_language(), Some("fr_FR"));
    assert_eq!(date_format(), "%d/%m/%Y");
    assert!(!is_rtl());
    set_catalog(None);
    assert_eq!(tr("UI SETTINGS"), "UI SETTINGS");
}

#[test]
fn contexts_fall_back_to_the_plain_msgid() {
    set_catalog(Some(fr()));
    assert_eq!(tr_ctx("menu", "BACK"), "PRÉCÉDENT");
    assert_eq!(tr_ctx("other", "BACK"), "RETOUR");
    assert_eq!(tr("BACK"), "RETOUR");
    assert_eq!(tr_ctx("game", "OPTIONS"), "OPTIONS DU JEU");
    // Batocera: a translation with a context also answers its msgid
    // when no entry without a context does
    assert_eq!(tr("OPTIONS"), "OPTIONS DU JEU");
    set_catalog(None);
}

#[test]
fn plurals_follow_the_language_rule() {
    set_catalog(Some(fr()));
    // French: n > 1
    assert_eq!(ngettext("{} GAME", "{} GAMES", 0), "{} JEU");
    assert_eq!(ngettext("{} GAME", "{} GAMES", 1), "{} JEU");
    assert_eq!(ngettext("{} GAME", "{} GAMES", 2), "{} JEUX");
    assert_eq!(ngettext("{} SAVE", "{} SAVES", 2), "{} SAVES");

    let ru: &'static Catalog = Box::leak(Box::new(Catalog::parse("ru_RU", RU_HEADER)));
    set_catalog(Some(ru));
    let form = |n| ngettext("{} FILE", "{} FILES", n);
    assert_eq!(form(1), "{} ФАЙЛ");
    assert_eq!(form(21), "{} ФАЙЛ");
    assert_eq!(form(3), "{} ФАЙЛА");
    assert_eq!(form(5), "{} ФАЙЛОВ");
    assert_eq!(form(11), "{} ФАЙЛОВ");
    assert_eq!(form(12), "{} ФАЙЛОВ");
    assert_eq!(form(22), "{} ФАЙЛА");
    set_catalog(None);
}

#[test]
fn plural_expressions() {
    let e = |s: &str, n| PluralExpr::parse(s).unwrap().eval(n);
    assert_eq!(e("n != 1", 1), 0);
    assert_eq!(e("(n != 1)", 2), 1);
    assert_eq!(e("0", 7), 0);
    assert_eq!(e("n>1", 1), 0);
    // Arabic
    let ar = "n==0 ? 0 : n==1 ? 1 : n==2 ? 2 : n%100>=3 && n%100<=10 ? 3 : n%100>=11 ? 4 : 5";
    let forms: Vec<u64> = [0, 1, 2, 3, 10, 11, 99, 100, 102, 103]
        .iter()
        .map(|&n| e(ar, n))
        .collect();
    assert_eq!(forms, [0, 1, 2, 3, 3, 4, 4, 5, 5, 3]);
    // Czech, Slovenian, precedence and unary not
    assert_eq!(e("(n==1) ? 0 : (n>=2 && n<=4) ? 1 : 2", 3), 1);
    assert_eq!(
        e(
            "n%100==1 ? 0 : n%100==2 ? 1 : n%100==3 || n%100==4 ? 2 : 3",
            104
        ),
        2
    );
    assert_eq!(e("!(n == 1)", 1), 0);
    assert_eq!(e("1 + 2 * 3 - 4 / 2", 0), 5);
    assert_eq!(e("n % 0", 5), 0);
    assert_eq!(PluralExpr::parse("n +"), None);
    assert_eq!(PluralExpr::parse("(n"), None);
    assert_eq!(PluralExpr::parse("x"), None);
}

#[test]
fn a_missing_plural_form_falls_back_to_english() {
    let c: &'static Catalog = Box::leak(Box::new(Catalog::parse(
        "xx",
        "msgid \"\"\nmsgstr \"\"\n\"Plural-Forms: nplurals=3; plural=n%3;\\n\"\n\n\
         msgid \"{} A\"\nmsgid_plural \"{} AS\"\nmsgstr[0] \"{} X\"\nmsgstr[1] \"{} Y\"\n",
    )));
    // an entry with an empty form is incomplete and left out
    set_catalog(Some(c));
    assert_eq!(ngettext("{} A", "{} AS", 2), "{} AS");
    set_catalog(None);
}

#[test]
fn rtl_languages() {
    assert!(is_rtl_language("ar_YE"));
    assert!(is_rtl_language("he_IL"));
    assert!(!is_rtl_language("fr_FR"));
    let ar: &'static Catalog = Box::leak(Box::new(Catalog::parse("ar_YE", "")));
    set_catalog(Some(ar));
    assert!(is_rtl());
    set_catalog(None);
    assert!(!is_rtl());
}

#[test]
fn templates() {
    assert_eq!(fmt("{} GAMES", &[&3]), "3 GAMES");
    assert_eq!(fmt("{} OF {}", &[&1, &"TWO"]), "1 OF TWO");
    assert_eq!(fmt("{1} / {0}", &[&"a", &"b"]), "b / a");
    assert_eq!(fmt("{{}} {}", &[&5]), "{} 5");
    assert_eq!(fmt("{} {}", &[&5]), "5 {}");
    assert_eq!(fmt("{x} {", &[&5]), "{x} {");
    assert_eq!(fmt("NO ARGS", &[]), "NO ARGS");
    assert_eq!(fmt("é{}è", &[&"à"]), "éàè");
}

#[test]
fn date_formats() {
    assert_eq!(date_format_for("en_US"), "%m/%d/%Y");
    assert_eq!(date_format_for("en_GB"), "%d/%m/%Y");
    assert_eq!(date_format_for("de_DE"), "%d.%m.%Y");
    assert_eq!(date_format_for("ja_JP"), "%Y年%m月%d日");
    assert_eq!(date_format_for("fr"), "%d/%m/%Y");
    assert_eq!(date_format_for("xx_XX"), "%m/%d/%Y");
}

#[test]
fn set_language_loads_the_bundled_catalog_once() {
    let _lock = crate::core::test_lock::lock();
    assert!(!set_language("en_US"));
    assert_eq!(tr("UI SETTINGS"), "UI SETTINGS");
    // no catalog for an unknown language: English
    assert!(!set_language("xx_XX"));
    assert_eq!(current_language(), None);
    set_language("en_US");
}

#[test]
fn the_bundled_catalogs_load_through_the_language_setting() {
    let _lock = crate::core::test_lock::lock();
    assert!(set_language("de_DE"));
    assert_eq!(current_language(), Some("de_DE"));
    assert_eq!(tr("back"), "ZURÜCK");
    assert_eq!(tr("UI SETTINGS"), "BENUTZEROBERFLÄCHE EINSTELLUNGEN");
    assert_eq!(
        fmt(
            ngettext("{} GAME AVAILABLE", "{} GAMES AVAILABLE", 3),
            &[&3]
        ),
        "3 SPIELE"
    );
    assert_eq!(date_format(), "%d.%m.%Y");
    assert!(!is_rtl());
    // the short form of a language finds its catalog too
    assert!(set_language("he_IL"));
    assert!(is_rtl());
    assert!(!set_language("en_US"));
    assert_eq!(tr("back"), "back");
    assert!(!is_rtl());
}

/// The arguments a template uses, as [`fmt`] numbers them: each `{}` the
/// next one, `{N}` the N-th; `{{` and `}}` are braces.
fn arguments(template: &str) -> Vec<usize> {
    let mut used = Vec::new();
    let mut next = 0;
    let mut rest = template;
    while let Some(i) = rest.find(['{', '}']) {
        let tail = &rest[i..];
        if tail.starts_with("{{") || tail.starts_with("}}") {
            rest = &tail[2..];
            continue;
        }
        if let Some(end) = tail.strip_prefix('{').and_then(|t| t.find('}')) {
            let inner = &tail[1..=end];
            if inner.is_empty() {
                used.push(next);
                next += 1;
            } else if let Ok(n) = inner.parse() {
                used.push(n);
            }
            rest = &tail[end + 2..];
            continue;
        }
        rest = &tail[1..];
    }
    used.sort_unstable();
    used
}

#[test]
fn arguments_follow_fmt_numbering() {
    assert_eq!(arguments("no value"), Vec::<usize>::new());
    assert_eq!(arguments("GAME {} OF {} - {}"), [0, 1, 2]);
    assert_eq!(arguments("{1} / {0}"), [0, 1]);
    assert_eq!(arguments("{{literal}} {}"), [0]);
    // fmt fills the same values
    assert_eq!(fmt("{1} / {0}", &[&"a", &"b"]), "b / a");
}

#[test]
fn every_bundled_catalog_is_complete_and_consistent() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("resources/locale");
    let mut languages = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path().join(CATALOG_FILE);
        if !path.exists() {
            continue;
        }
        languages += 1;
        let text = std::fs::read_to_string(&path).unwrap();
        let c = Catalog::parse("xx", &text);
        assert!(c.len() > 50, "{}: {} messages", path.display(), c.len());
        assert!(c.rule.is_some(), "{}: no plural rule", path.display());
        // every value of a template is in its translation
        for (id, s) in &c.singular {
            if !arguments(id).is_empty() && !c.plural.contains_key(id) {
                assert_eq!(arguments(id), arguments(s), "{}: {id:?}", path.display());
            }
        }
        // a plural form may leave the number out ("one game")
        for (id, &(start, count)) in &c.plural {
            for form in &c.forms[start as usize..(start + count) as usize] {
                assert!(
                    arguments(form).iter().all(|a| arguments(id).contains(a)),
                    "{}: {id:?}",
                    path.display()
                );
            }
        }
    }
    assert_eq!(languages, 35);
}

/// `scripts/locale-extra/<language>.po` (the translations Batocera lacks,
/// hand-maintained, and the ones replacing Batocera's that name
/// EmulationStation another way): every entry keeps the values of its
/// message, has the language's plural forms, and is in the bundled catalog
/// (the generator ran since it changed); ten languages are complete.
#[test]
fn extra_translations_are_consistent_and_merged() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut languages = Vec::new();
    for entry in std::fs::read_dir(root.join("scripts/locale-extra")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("po") {
            continue;
        }
        let lang = path.file_stem().unwrap().to_str().unwrap().to_owned();
        let extra = Catalog::parse(&lang, &std::fs::read_to_string(&path).unwrap());
        let bundled_path = root.join("resources/locale").join(&lang).join(CATALOG_FILE);
        let bundled = Catalog::parse(&lang, &std::fs::read_to_string(&bundled_path).unwrap());
        assert!(extra.rule.is_some(), "{lang}: no Plural-Forms");
        if COMPLETE.contains(&lang.as_str()) {
            assert!(extra.len() > 100, "{lang}: {} messages", extra.len());
        }
        for (id, s) in &extra.singular {
            if extra.plural.contains_key(id) {
                continue;
            }
            assert_eq!(arguments(id), arguments(s), "{lang}: {id:?} -> {s:?}");
            assert!(
                bundled.get(id).is_some(),
                "{lang}: {id:?} is not in the catalog: run scripts/gen-locale.py"
            );
        }
        for (id, &(start, count)) in &extra.plural {
            let Some(&(_, bundled_count)) = bundled.plural.get(id) else {
                panic!("{lang}: {id:?} is not in the catalog: run scripts/gen-locale.py");
            };
            assert_eq!(count, bundled_count, "{lang}: {id:?} plural forms");
            for form in &extra.forms[start as usize..(start + count) as usize] {
                assert_eq!(arguments(id), arguments(form), "{lang}: {id:?} -> {form:?}");
            }
        }
        languages.push(lang);
    }
    languages.sort();
    assert_eq!(
        languages,
        [
            "ar", "ca", "cs_CZ", "de", "es", "fr", "he", "hu", "it", "ja_JP", "ko", "pt_BR",
            "pt_PT", "ro_RO", "ru_RU", "sv_SE", "vi_VN", "zh_CN"
        ]
    );
}

/// The languages `scripts/locale-extra/` completes.
const COMPLETE: [&str; 10] = [
    "de", "es", "fr", "it", "ja_JP", "ko", "pt_BR", "pt_PT", "ru_RU", "zh_CN",
];

/// Every bundled translation names MiSTerStation where its message does,
/// and none names EmulationStation but the RetroPie wiki's title (a
/// document ES's events are described in).
#[test]
fn bundled_translations_name_misterstation() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("resources/locale");
    let mut named = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path().join(CATALOG_FILE);
        if !path.exists() {
            continue;
        }
        let c = Catalog::parse("xx", &std::fs::read_to_string(&path).unwrap());
        let translations = c
            .singular
            .iter()
            .map(|(&id, &s)| (id, s))
            .chain(c.context.iter().map(|(&(_, id), &s)| (id, s)));
        for (id, s) in translations {
            let s = s.to_lowercase();
            if id.to_lowercase().contains("misterstation") {
                assert!(
                    s.contains("misterstation"),
                    "{}: {id:?} -> {s:?}",
                    path.display()
                );
                named += 1;
            }
            let wiki = s.matches("retropie/emulationstation").count();
            assert_eq!(
                s.matches("emulationstation").count(),
                wiki,
                "{}: {id:?} -> {s:?}",
                path.display()
            );
        }
    }
    assert!(named > 100, "{named}");
}

/// The UI catalog of the feature catalog tests.
const FEATURES_UI: &str = r#"msgid ""
msgstr ""
"Plural-Forms: nplurals=2; plural=(n > 1);\n"

msgctxt "game_options"
msgid "SMOOTH GAMES"
msgstr "UI-CTX"

msgid "VIDEO"
msgstr "UI-VIDEO"

msgid "RATIO"
msgstr "UI-RATIO"

msgctxt "other"
msgid "AUDIO"
msgstr "UI-DERIVED-AUDIO"

msgctxt "other"
msgid "DELAY"
msgstr "UI-DERIVED-DELAY"
"#;

/// Batocera's feature catalog of the tests (`es-features.po`).
const FEATURES_PO: &str = r#"msgid ""
msgstr ""
"Plural-Forms: nplurals=2; plural=(n > 1);\n"

#. TRANSLATION: shared
msgctxt "game_options"
msgid "SMOOTH GAMES"
msgstr "FEATURES-SMOOTH"

msgctxt "game_options"
msgid "SHADERS"
msgstr "FEATURES-SHADERS"

msgctxt "game_options"
msgid "VIDEO"
msgstr "FEATURES-VIDEO"

msgid "AUDIO"
msgstr "FEATURES-AUDIO"

msgctxt "x"
msgid "RATIO"
msgstr "FEATURES-RATIO"

msgctxt "game_options"
msgid "Smooth the picture."
msgstr ""

#, fuzzy
msgctxt "game_options"
msgid "FUZZY"
msgstr "FEATURES-FUZZY"
"#;

#[test]
fn feature_labels_use_batoceras_feature_catalog() {
    let _lock = crate::core::test_lock::lock();
    let previous_home = file_system_util::get_home_path();
    let home = tempfile::tempdir().unwrap();
    file_system_util::set_home_path(home.path().to_str().unwrap());
    // Batocera's short-language folder
    let dir = home.path().join(".emulationstation/resources/locale/xa");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(FEATURES_CATALOG_FILE), FEATURES_PO).unwrap();

    // English: untranslated, nothing looked for
    set_catalog(None);
    assert_eq!(tr_game_option("SMOOTH GAMES"), "SMOOTH GAMES");

    let ui: &'static Catalog = Box::leak(Box::new(Catalog::parse("xa_XA", FEATURES_UI)));
    set_catalog(Some(ui));
    let loaded = |language: &str| FEATURES.lock().unwrap().iter().any(|(l, _)| l == language);
    // the plain UI strings never load the feature catalog, nor an empty label
    assert_eq!(tr("VIDEO"), "UI-VIDEO");
    assert_eq!(tr_game_option(""), "");
    assert!(!loaded("xa_XA"));

    // the UI catalog's game_options context first
    assert_eq!(tr_game_option("SMOOTH GAMES"), "UI-CTX");
    assert!(!loaded("xa_XA"));
    // then the feature catalog's (it beats the UI catalog's plain msgid)
    assert_eq!(tr_game_option("SHADERS"), "FEATURES-SHADERS");
    assert!(loaded("xa_XA"));
    assert_eq!(tr_game_option("VIDEO"), "FEATURES-VIDEO");
    // then the UI catalog's plain msgid, before the feature catalog's
    // translations in another context
    assert_eq!(tr_game_option("RATIO"), "UI-RATIO");
    // then the feature catalog's plain msgid, before the UI catalog's
    // translations in another context
    assert_eq!(tr_game_option("AUDIO"), "FEATURES-AUDIO");
    assert_eq!(tr_game_option("DELAY"), "UI-DERIVED-DELAY");
    // untranslated and fuzzy entries are left out
    assert_eq!(tr_game_option("Smooth the picture."), "Smooth the picture.");
    assert_eq!(tr_game_option("FUZZY"), "FUZZY");
    assert_eq!(tr_game_option("UNKNOWN"), "UNKNOWN");

    // a language without a feature catalog: the UI catalog only, looked
    // for once
    let other: &'static Catalog = Box::leak(Box::new(Catalog::parse("xb_XB", FEATURES_UI)));
    set_catalog(Some(other));
    assert_eq!(tr_game_option("SHADERS"), "SHADERS");
    assert_eq!(tr_game_option("AUDIO"), "UI-DERIVED-AUDIO");
    assert!(loaded("xb_XB"));

    set_catalog(None);
    file_system_util::set_home_path(&previous_home);
}

#[test]
fn feature_catalog_paths_follow_batocera() {
    let _lock = crate::core::test_lock::lock();
    let previous_home = file_system_util::get_home_path();
    let home = tempfile::tempdir().unwrap();
    file_system_util::set_home_path(home.path().to_str().unwrap());
    let resources = home.path().join(".emulationstation/resources");
    let path = |rel: &str| {
        let p = resources.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, "").unwrap();
        // the existence checks are cached
        file_system_util::reset_exists_cache();
        p.to_str().unwrap().to_owned()
    };
    assert_eq!(features_catalog_path("xc_XC"), None);
    let es_features = path("es_features.locale/xc/es-features.po");
    assert_eq!(features_catalog_path("xc_XC").as_ref(), Some(&es_features));
    let lang = path("locale/lang/xc/LC_MESSAGES/es-features.po");
    assert_eq!(features_catalog_path("xc_XC").as_ref(), Some(&lang));
    let short = path("locale/xc/es-features.po");
    assert_eq!(features_catalog_path("xc_XC").as_ref(), Some(&short));
    let full = path("locale/xc_XC/LC_MESSAGES/es-features.po");
    assert_eq!(features_catalog_path("xc_XC").as_ref(), Some(&full));
    file_system_util::set_home_path(&previous_home);
}
