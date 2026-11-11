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
            "ar", "ca", "cs_CZ", "de", "es", "es_MX", "fr", "he", "hu", "it", "ja_JP", "ko",
            "pt_BR", "pt_PT", "ro_RO", "ru_RU", "sv_SE", "vi_VN", "zh_CN"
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
    let home = crate::test_support::TempHome::new();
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
}

#[test]
fn feature_catalog_paths_follow_batocera() {
    let home = crate::test_support::TempHome::new();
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
}

/// The messages French leaves in English: neither Batocera's catalogs
/// (703116c6a, 43.1) nor `scripts/locale-extra/fr.po` translate them
/// (Batocera shows them in English too).
const FRENCH_UNTRANSLATED: &[&str] = &[
    // the key mapping editor's hotkey rows (literals in Batocera)
    "HOTKEY + START",
    "HOTKEY + EAST",
    "HOTKEY + SOUTH",
    "HOTKEY + NORTH",
    "HOTKEY + WEST",
    // a view style's identifier (no translation in Batocera)
    "gamecarousel",
    // the EJECT DRIVE texts (literals in Batocera)
    "ARE YOU SURE YOU WANT TO EJECT THIS DRIVE?\n\nThis will unmount the drive and remove it \
     from the boot configuration.",
    "YES, EJECT",
    "DEVICE EJECTED SAFELY.\nGAME LISTS WILL REFRESH WHEN YOU CLICK OK.",
    "FAILED TO EJECT DEVICE.",
];

/// The messages the sources pass to the catalog, as
/// `scripts/gen-locale.py` extracts them (its rules for help prompts and
/// button help texts aside): the literal first argument of `tr`, `n_`,
/// `ngettext` and `ngettext_above_one`, and the context and message of
/// `tr_ctx`, outside the test files and the inline test modules; each with
/// the file it is in.
fn source_messages() -> Vec<(Option<String>, String, String)> {
    fn walk(dir: &std::path::Path, files: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap();
            if path.is_dir() {
                if !name.starts_with("tests") {
                    walk(&path, files);
                }
            } else if name.ends_with(".rs") && !name.ends_with("tests.rs") {
                files.push(path);
            }
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    walk(&root.join("src"), &mut files);
    let mut messages = Vec::new();
    for path in files {
        let text: Vec<char> = std::fs::read_to_string(&path).unwrap().chars().collect();
        let file = path.strip_prefix(root).unwrap().display().to_string();
        scan_messages(&text, &mut |ctx, id| messages.push((ctx, id, file.clone())));
    }
    messages
}

/// The string literal starting at `text[i]` (`"`): its value and the index
/// after it.
fn rust_literal(text: &[char], mut i: usize) -> (String, usize) {
    let mut out = String::new();
    i += 1;
    while text[i] != '"' {
        if text[i] != '\\' {
            out.push(text[i]);
            i += 1;
            continue;
        }
        i += 1;
        match text[i] {
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'r' => out.push('\r'),
            '0' => out.push('\0'),
            'u' => {
                let end = (i..).find(|&j| text[j] == '}').unwrap();
                let hex: String = text[i + 2..end].iter().collect();
                out.push(char::from_u32(u32::from_str_radix(&hex, 16).unwrap()).unwrap());
                i = end;
            }
            'x' => {
                let hex: String = text[i + 1..i + 3].iter().collect();
                out.push(char::from(u8::from_str_radix(&hex, 16).unwrap()));
                i += 2;
            }
            '\n' => {
                // a continued line: the newline and the next indentation
                // are left out
                while text[i + 1].is_whitespace() {
                    i += 1;
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    (out, i + 1)
}

/// Calls `found(ctx, msgid)` for each message `text` passes to the
/// catalog (see [`source_messages`]), skipping comments, raw strings,
/// character literals and `#[cfg(test)] mod x { }` blocks.
fn scan_messages(text: &[char], found: &mut dyn FnMut(Option<String>, String)) {
    let at = |i: usize, s: &str| {
        s.chars()
            .enumerate()
            .all(|(k, c)| text.get(i + k) == Some(&c))
    };
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    let skip_ws = |mut i: usize| {
        while i < text.len() && text[i].is_whitespace() {
            i += 1;
        }
        i
    };
    // the index after the comment, string or character literal at `i`
    let skip_token = |i: usize| -> Option<usize> {
        if at(i, "//") {
            return Some(
                (i..text.len())
                    .find(|&j| text[j] == '\n')
                    .unwrap_or(text.len()),
            );
        }
        if at(i, "/*") {
            return Some(
                (i + 2..text.len())
                    .find(|&j| at(j, "*/"))
                    .map_or(text.len(), |j| j + 2),
            );
        }
        if text[i] == 'r' && (i == 0 || !ident(text[i - 1])) {
            let hashes = (i + 1..text.len()).take_while(|&j| text[j] == '#').count();
            if text.get(i + 1 + hashes) == Some(&'"') {
                let close: String = std::iter::once('"')
                    .chain("#".repeat(hashes).chars())
                    .collect();
                let end = (i + 2 + hashes..text.len())
                    .find(|&j| at(j, &close))
                    .unwrap();
                return Some(end + close.len());
            }
        }
        if text[i] == '"' {
            return Some(rust_literal(text, i).1);
        }
        if text[i] == '\'' {
            // a character literal, else a lifetime
            if text.get(i + 1) == Some(&'\\') {
                return Some((i + 2..text.len()).find(|&j| text[j] == '\'').unwrap() + 1);
            }
            if text.get(i + 2) == Some(&'\'') {
                return Some(i + 3);
            }
        }
        None
    };
    let mut i = 0;
    while i < text.len() {
        if let Some(next) = skip_token(i) {
            i = next;
            continue;
        }
        if at(i, "#[cfg(test)]") {
            // an inline test module: skipped up to its closing brace
            let mut j = skip_ws(i + "#[cfg(test)]".len());
            if at(j, "pub") {
                j = skip_ws(j + 3);
                if text[j] == '(' {
                    j = skip_ws((j..).find(|&k| text[k] == ')').unwrap() + 1);
                }
            }
            if at(j, "mod") && text[j + 3].is_whitespace() {
                j = skip_ws(j + 3);
                while ident(text[j]) {
                    j += 1;
                }
                j = skip_ws(j);
                if text[j] == '{' {
                    let mut depth = 1;
                    j += 1;
                    while depth > 0 {
                        if let Some(next) = skip_token(j) {
                            j = next;
                            continue;
                        }
                        match text[j] {
                            '{' => depth += 1,
                            '}' => depth -= 1,
                            _ => {}
                        }
                        j += 1;
                    }
                    i = j;
                    continue;
                }
            }
        }
        if !ident(text[i]) || (i > 0 && ident(text[i - 1])) {
            i += 1;
            continue;
        }
        let start = i;
        while i < text.len() && ident(text[i]) {
            i += 1;
        }
        let name: String = text[start..i].iter().collect();
        if !matches!(
            name.as_str(),
            "tr" | "n_" | "tr_ctx" | "ngettext" | "ngettext_above_one"
        ) || text.get(i) != Some(&'(')
        {
            continue;
        }
        let j = skip_ws(i + 1);
        if text.get(j) != Some(&'"') {
            continue;
        }
        let (first, after) = rust_literal(text, j);
        let k = skip_ws(after);
        match name.as_str() {
            "tr" | "n_" => {
                let k = if text[k] == ',' { skip_ws(k + 1) } else { k };
                if text[k] == ')' {
                    found(None, first);
                }
            }
            _ if text[k] == ',' && text[skip_ws(k + 1)] == '"' => {
                if name == "tr_ctx" {
                    found(Some(first), rust_literal(text, skip_ws(k + 1)).0);
                } else {
                    found(None, first);
                }
            }
            _ => {}
        }
    }
}

#[test]
fn source_messages_are_found_as_the_generator_finds_them() {
    let text: Vec<char> = r##"
fn a() {
    tr("ONE"); locale::tr("TWO\n\
        CONTINUED"); n_(
        "THREE",
    );
    tr_ctx("ctx", "FOUR"); ngettext_above_one("{} FIVE", "{} FIVES", n);
    // tr("COMMENT")
    let s = r#"tr("RAW")"#; let c = '"'; let l: &'static str = tr("SIX");
    format!(tr("SEVEN"), x); tr(name); str("NOT"); tr("NOT A MESSAGE" + x);
}
#[cfg(test)]
mod tests;
fn b() { n_("EIGHT \u{e9}"); }
#[cfg(test)]
mod tests {
    fn t() { tr("TEST"); let s = "}"; }
}
fn c() { tr("NINE"); }
"##
    .chars()
    .collect();
    let mut found = Vec::new();
    scan_messages(&text, &mut |ctx, id| found.push((ctx, id)));
    let plain = |s: &str| (None, s.to_owned());
    assert_eq!(
        found,
        [
            plain("ONE"),
            plain("TWO\nCONTINUED"),
            plain("THREE"),
            (Some("ctx".to_owned()), "FOUR".to_owned()),
            plain("{} FIVE"),
            plain("SIX"),
            plain("SEVEN"),
            plain("EIGHT \u{e9}"),
            plain("NINE"),
        ]
    );
}

/// Every message the sources pass to the catalog is translated in French
/// (Batocera's translation, 703116c6a's or 43.1's, else
/// `scripts/locale-extra/fr.po`'s) but [`FRENCH_UNTRANSLATED`]: a message
/// added or reworded without running `scripts/gen-locale.py` with both
/// Batocera checkouts would show in English on a French installation.
#[test]
fn every_source_message_is_translated_in_french() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let path = root.join("resources/locale/fr").join(CATALOG_FILE);
    let fr = Catalog::parse("fr", &std::fs::read_to_string(&path).unwrap());
    let messages = source_messages();
    assert!(messages.len() > 1500, "{} messages", messages.len());
    let mut missing = Vec::new();
    for (ctx, id, file) in &messages {
        let translated = match ctx {
            Some(ctx) => fr.get_ctx(ctx, id).is_some(),
            None => fr.get(id).is_some(),
        };
        if !translated && !FRENCH_UNTRANSLATED.contains(&id.as_str()) {
            missing.push(format!("{file}: {id:?}"));
        }
    }
    missing.dedup();
    assert!(
        missing.is_empty(),
        "not in resources/locale/fr/{CATALOG_FILE}: run scripts/gen-locale.py with \
         Batocera's checkouts (docs/porting/batocera-locale.md), and translate in \
         scripts/locale-extra/fr.po what Batocera does not:\n{}",
        missing.join("\n")
    );
    // the list holds untranslated messages only
    for id in FRENCH_UNTRANSLATED {
        assert!(fr.get(id).is_none(), "{id:?} is translated now");
        assert!(
            messages.iter().any(|(_, m, _)| m == id),
            "{id:?} is no longer used"
        );
    }
}
