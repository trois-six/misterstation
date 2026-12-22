use super::*;
use crate::app::guis::gui_settings::test_util::Env;
use crate::app::guis::mister::system_screen::test_util::*;

fn row_of(source: Option<&str>, path: &str, on_card: OnCard, change: Option<Change>) -> CoreRow {
    CoreRow {
        source: source.map(Into::into),
        path: path.into(),
        on_card,
        change,
    }
}

fn rows() -> Vec<CoreRow> {
    let current = |p: &str| OnCard::Current(p.into());
    vec![
        row_of(
            Some("distribution_mister"),
            "_Console/NES_20261203.rbf",
            OnCard::Older("_Console/NES_20250101.rbf".into()),
            Some(Change::Changed),
        ),
        row_of(
            Some("jtcores"),
            "_Console/Atari_20261220.rbf",
            OnCard::No,
            Some(Change::New),
        ),
        row_of(
            Some("distribution_mister"),
            "_Arcade/cores/Galaga_20250101.rbf",
            current("_Arcade/cores/Galaga_20250101.rbf"),
            None,
        ),
        row_of(None, "_Other/mine.rbf", current("_Other/mine.rbf"), None),
    ]
}

/// The cores of a list: its rows after SORT BY and DATABASE.
fn cores(gui: &crate::core::gui_component::ComponentRef) -> Vec<Vec<String>> {
    let mut texts = row_texts(gui);
    texts.retain(|t| !["SORT BY", "DATABASE"].contains(&t[0].as_str()));
    texts
}

fn show(news: CoreNews) -> crate::core::gui_component::ComponentRef {
    let mut s = GuiSettings::new("CORE UPDATES");
    let backend: Arc<dyn UpdatesBackend> = Arc::new(updates::SystemUpdates::default());
    let screen = Loaded::open_with(
        "UNUSED",
        CoreNews::default(),
        CoreNews::default,
        |_, _, _| {},
    );
    build(&mut s, &backend, news, &screen);
    crate::core::window::push_gui(crate::core::gui_component::make(s));
    wait_for_menu("CORE UPDATES")
}

#[test]
fn a_first_visit_without_a_network_says_what_it_can() {
    let _env = Env::new();
    let gui = show(CoreNews::default());
    assert_eq!(value(&gui, "REFRESH"), "NEVER");
    assert_eq!(
        row(&gui, "NEW OR CHANGED LISTINGS")[1..],
        ["REFRESH READS THE CORES THE DATABASES LIST", "0"]
    );
    assert_eq!(value(&gui, "ALL CORES"), "0");
}

#[test]
fn the_lists_tell_the_builds_apart() {
    let env = Env::new();
    let gui = show(CoreNews {
        installed: vec![InstalledCore {
            at: Some(1_766_400_000),
            db: "jtcores".into(),
            path: "_Arcade/cores/jtx.rbf".into(),
            previous: None,
        }],
        skipped: vec![("gone".into(), "timeout".into())],
        history: History::Compared,
        rows: rows(),
        ..CoreNews::default()
    });
    assert_eq!(row(&gui, "GONE COULD NOT BE READ")[1], "TIMEOUT");

    select(&env, &gui, "INSTALLED BY THE UPDATES");
    let list = wait_for_menu("INSTALLED BY THE UPDATES");
    assert_eq!(
        row(&list, "JTX")[1],
        "ARCADE, JTCORES, INSTALLED ON 2025-12-22, NEW ON THIS MISTER"
    );
    back(&env);

    // latest build first, then by name, then one database only
    select(&env, &gui, "NEW OR CHANGED LISTINGS");
    let list = wait_for_menu("NEW OR CHANGED LISTINGS");
    let atari = [
        "ATARI",
        "CONSOLE, JTCORES, NEW LISTING, NOT INSTALLED",
        "2026-12-20",
    ];
    let nes = [
        "NES",
        "CONSOLE, DISTRIBUTION_MISTER, CHANGED LISTING, INSTALLED: BUILD OF 2025-01-01",
        "2026-12-03",
    ];
    assert_eq!(cores(&list), [atari, nes]);
    select(&env, &list, "SORT BY");
    assert_eq!(value(&list, "SORT BY"), "NAME");
    select(&env, &list, "DATABASE");
    let pick = wait_for_menu("DATABASE");
    select(&env, &pick, "DISTRIBUTION_MISTER");
    assert_eq!(cores(&list), [nes]);
    assert_eq!(value(&list, "SORT BY"), "NAME");
    back(&env);

    assert_eq!(value(&gui, "UPDATES AVAILABLE"), "1");
    // every core, by Main's folders
    select(&env, &gui, "ALL CORES");
    let kinds = wait_for_menu("ALL CORES");
    assert_eq!(labels(&kinds), ["ARCADE", "CONSOLE", "OTHER"]);
    select(&env, &kinds, "OTHER");
    let list = wait_for_menu("OTHER");
    assert_eq!(
        cores(&list)[0][1],
        "OTHER, IN NO DATABASE OF DOWNLOADER.INI, INSTALLED"
    );
}
