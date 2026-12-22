use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use super::super::fetch::NetFetcher;
use super::super::importer::NoProgress;
use super::super::tests::{FixtureServer, STEPS};
use super::super::{Setup, UpdateError, core_news as news_of, run_core_list, run_update};
use super::*;

/// A card with `ini`, its paths given as on the real system.
fn card(base: &Path, ini: &str) -> Setup {
    let mut setup = Setup::for_roots(Roots::under(base));
    setup.skip_free_space_checks = true;
    std::fs::create_dir_all(&setup.roots.media_fat).unwrap();
    std::fs::create_dir_all(&setup.roots.proc_dir).unwrap();
    set_ini(&setup, ini);
    setup
}

fn set_ini(setup: &Setup, ini: &str) {
    let text = format!(
        "[MiSTer]\nbase_path = /media/fat\nbase_system_path = /media/fat\nstorage_priority = off\n{ini}"
    );
    std::fs::write(&setup.ini, text).unwrap();
}

fn refresh_card(setup: &Setup, server: &FixtureServer, online: bool) -> Result<Refreshed, String> {
    let fetcher = NetFetcher::new(180, &server.proxy()).unwrap();
    let cancel = AtomicBool::new(false);
    run_core_list(setup, Some(&fetcher), online, &NoProgress, &cancel).map_err(|e| match e {
        UpdateError::CoreList(e) => e,
        e => panic!("{e}"),
    })
}

/// `(path, state, change)` of each row.
fn rows(news: &CoreNews) -> Vec<(&str, &OnCard, Option<Change>)> {
    news.rows
        .iter()
        .map(|r| (r.path.as_str(), &r.on_card, r.change))
        .collect()
}

#[test]
fn core_files_are_recognized() {
    assert!(is_core("_Console/NES_20250101.rbf"));
    assert!(is_core("_Arcade/cores/Galaga_20250101.RBF"));
    for path in [
        "menu.rbf",
        "_Console/menu.rbf",
        "_Arcade/Galaga.mra",
        "games/NES/x.rbf",
        "_Console/.rbf",
        "_Console/a\tb.rbf",
        "NES.rbf",
    ] {
        assert!(!is_core(path), "{path}");
    }
    assert_eq!(core_name("_Console/NES_20250101.rbf"), "NES");
    assert_eq!(core_kind("_Arcade/cores/Galaga.rbf"), "Arcade");
    assert_eq!(
        build_date("_Console/NES_20250101.rbf").as_deref(),
        Some("2025-01-01")
    );
    assert_eq!(
        build_date("_Unstable/NES_unstable_20260704_12ab.rbf").as_deref(),
        Some("2026-07-04")
    );
    assert_eq!(build_date("_Other/tool.rbf"), None);
    assert_eq!(
        core_key("_Console/NES_20250101.rbf"),
        core_key("_console/nes_20260101.rbf")
    );
}

#[test]
fn lists_are_read_back_whole_or_not_at_all() {
    let list = CoreList {
        checked: Some(1_766_000_000),
        sources: vec![Source {
            id: "a db".into(),
            signature: "00ff".into(),
        }],
        cores: vec![ListedCore {
            source: 0,
            path: "_Console/A b_20250101.rbf".into(),
            hash: "12".into(),
        }],
    };
    let text = list.to_text();
    assert_eq!(CoreList::parse(&text), Some(list.clone()));
    let unset = CoreList {
        checked: None,
        ..list
    };
    assert_eq!(CoreList::parse(&unset.to_text()), Some(unset));
    // cut anywhere, another format, a source out of range
    for end in 0..text.len() - 1 {
        assert_eq!(CoreList::parse(&text[..end]), None, "{end}");
    }
    assert_eq!(CoreList::parse(&text.replace("list 1", "list 2")), None);
    assert_eq!(CoreList::parse(&text.replace("core=0", "core=1")), None);
}

/// The whole story on the fixture databases: an update, its record, the
/// check, what changed at the next one.
#[test]
fn updates_and_checks_are_told_apart() {
    let server = FixtureServer::start();
    let t = tempfile::tempdir().unwrap();
    let setup = card(t.path(), STEPS[0]);
    let fetcher = NetFetcher::new(180, &server.proxy()).unwrap();
    let update = || {
        run_update(&setup, Some(&fetcher), &NoProgress, &AtomicBool::new(false)).unwrap();
    };
    // nothing known, nothing on the card: no network, no file written
    assert_eq!(
        news_of(&setup, None),
        CoreNews {
            unseen: true,
            ..CoreNews::default()
        }
    );
    assert!(!setup.roots.media_fat.join("misterstation").exists());

    // the first update: every core is new here
    update();
    let news = news_of(&setup, None);
    let mut installed: Vec<_> = news
        .installed
        .iter()
        .map(|c| (c.db.as_str(), c.path.as_str(), c.previous.as_deref()))
        .collect();
    installed.sort_unstable();
    assert_eq!(
        installed,
        [
            (
                "distribution_mister",
                "_Arcade/cores/Galaga_20250101.rbf",
                None
            ),
            ("distribution_mister", "_Console/NES_20250101.rbf", None),
            ("other_db", "_Other/tool.rbf", None),
        ]
    );
    // without a check, the cores of the card still show
    assert_eq!(news.rows.len(), 3);
    assert!(news.rows.iter().all(|r| r.source.is_none()));

    // the first check: nothing to compare with
    let fresh = refresh_card(&setup, &server, true).unwrap();
    assert_eq!(fresh.skipped, []);
    let news = news_of(&setup, None);
    assert_eq!(news.list.as_ref(), Some(&fresh.list), "saved");
    assert_eq!((news.history, news.unseen), (History::None, true));
    assert!(
        rows(&news)
            .iter()
            .all(|(_, s, c)| matches!(s, OnCard::Current(_)) && c.is_none()),
        "{news:?}"
    );
    mark_seen(&setup.roots, &fresh.list);
    assert!(!news_of(&setup, None).unseen);

    // a newer NES is listed: the address changed too, so the database is
    // not compared
    set_ini(&setup, STEPS[1]);
    refresh_card(&setup, &server, true).unwrap();
    let news = news_of(&setup, None);
    assert_eq!((news.history, news.unseen), (History::Compared, true));
    let listed = &news.rows[0];
    assert_eq!(listed.path, "_Console/NES_20250202.rbf");
    assert_eq!(
        listed.on_card,
        OnCard::Older("_Console/NES_20250101.rbf".into())
    );
    assert!(news.rows.iter().all(|r| r.change.is_none()));

    // the update replaces it: recorded before the first ones
    update();
    let news = news_of(&setup, None);
    assert_eq!(news.installed.len(), 4);
    assert_eq!(news.installed[0].path, "_Console/NES_20250202.rbf");
    assert_eq!(
        news.installed[0].previous.as_deref(),
        Some("_Console/NES_20250101.rbf")
    );
    assert!(matches!(news.rows[0].on_card, OnCard::Current(_)));
}

#[test]
fn listings_are_compared_with_the_last_seen() {
    let source = |id: &str, signature: &str| Source {
        id: id.into(),
        signature: signature.into(),
    };
    let core = |source, path: &str, hash: &str| ListedCore {
        source,
        path: path.into(),
        hash: hash.into(),
    };
    let seen = CoreList {
        checked: None,
        sources: vec![source("a", "1"), source("b", "1")],
        cores: vec![
            core(0, "_Console/NES_20250101.rbf", "1"),
            core(0, "_Console/SNES.rbf", "1"),
            core(0, "_Console/Same_20250101.rbf", "1"),
            core(1, "_Other/x.rbf", "1"),
        ],
    };
    let now = CoreList {
        // b's filter changed, c is new: neither is compared
        sources: vec![source("a", "1"), source("b", "2"), source("c", "1")],
        cores: vec![
            core(0, "_Console/NES_20250202.rbf", "2"),
            core(0, "_Console/SNES.rbf", "2"),
            core(0, "_Console/Same_20250101.rbf", "1"),
            core(0, "_Console/New_20250202.rbf", "1"),
            core(1, "_Other/y.rbf", "1"),
            core(2, "_Other/z.rbf", "1"),
        ],
        ..seen.clone()
    };
    let mut found: Vec<_> = changes(&seen, &now).into_iter().collect();
    found.sort_by_key(|(i, _)| *i);
    assert_eq!(
        found,
        [(0, Change::Changed), (1, Change::Changed), (3, Change::New)]
    );
}

/// A database that cannot be read: the others show, nothing is saved.
#[test]
fn a_partial_or_failed_check_is_not_saved() {
    let server = FixtureServer::start();
    let t = tempfile::tempdir().unwrap();
    let missing = "[gone]\ndb_url = http://fixture.mister.test/nope.json\n";
    let setup = card(t.path(), &format!("{}\n{missing}", STEPS[0]));
    let list = setup.roots.media_fat.join(LIST_FILE);
    let fresh = refresh_card(&setup, &server, true).unwrap();
    assert_eq!(fresh.list.cores.len(), 3);
    assert_eq!(fresh.skipped.len(), 1);
    assert_eq!(fresh.skipped[0].0, "gone");
    assert!(!list.exists());
    let news = news_of(&setup, Some(fresh));
    assert_eq!((news.rows.len(), news.skipped.len()), (3, 1));

    // none can be read: the saved list stays
    set_ini(&setup, STEPS[0]);
    let saved = refresh_card(&setup, &server, true).unwrap();
    set_ini(&setup, missing);
    assert!(refresh_card(&setup, &server, true).is_err());
    assert_eq!(news_of(&setup, None).list, Some(saved.list));
}

/// Without a network the databases on it are not even asked; one on the
/// card is read.
#[test]
fn offline_the_network_is_not_tried() {
    let server = FixtureServer::start();
    let t = tempfile::tempdir().unwrap();
    let setup = card(t.path(), STEPS[0]);
    let e = refresh_card(&setup, &server, false).unwrap_err();
    assert!(e.contains(NO_NETWORK), "{e}");
    let local = t.path().join("db.json");
    std::fs::copy(
        super::super::tests::fixture_dir().join("server/other/db.json"),
        &local,
    )
    .unwrap();
    set_ini(
        &setup,
        &format!("[other_db]\ndb_url = {}\n", local.display()),
    );
    let fresh = refresh_card(&setup, &server, false).unwrap();
    assert_eq!(fresh.list.cores[0].path, "_Other/tool.rbf");
}

#[test]
fn a_cancelled_check_changes_nothing() {
    let server = FixtureServer::start();
    let t = tempfile::tempdir().unwrap();
    let setup = card(t.path(), STEPS[0]);
    let fetcher = NetFetcher::new(180, &server.proxy()).unwrap();
    let cancel = AtomicBool::new(false);
    cancel.store(true, Ordering::Relaxed);
    let r = run_core_list(&setup, Some(&fetcher), true, &NoProgress, &cancel);
    assert!(matches!(r, Err(UpdateError::CoreList(e)) if e == CANCELLED));
    assert!(!setup.roots.media_fat.join("misterstation").exists());
}

#[test]
fn a_damaged_history_starts_again() {
    let server = FixtureServer::start();
    let t = tempfile::tempdir().unwrap();
    let setup = card(t.path(), STEPS[0]);
    let fresh = refresh_card(&setup, &server, true).unwrap();
    std::fs::write(setup.roots.media_fat.join(SEEN_FILE), "junk").unwrap();
    let news = news_of(&setup, None);
    assert_eq!((news.history, news.unseen), (History::Damaged, true));
    assert_eq!(news.rows.len(), 3, "the lists stay usable");
    mark_seen(&setup.roots, &fresh.list);
    assert_eq!(news_of(&setup, None).history, History::Compared);
}

#[test]
fn the_record_of_installed_cores_is_bounded() {
    let t = tempfile::tempdir().unwrap();
    let roots = Roots::under(t.path());
    let cores = |n: usize, db: &str| -> Vec<InstalledCore> {
        (0..n)
            .map(|i| InstalledCore {
                at: None,
                db: db.into(),
                path: format!("_Console/C{i}.rbf"),
                previous: (i == 0).then(|| "_Console/C0.rbf".into()),
            })
            .collect()
    };
    record_installed(&roots, None, &[]);
    assert!(!roots.media_fat.join(INSTALLED_FILE).exists());
    record_installed(&roots, None, &cores(MAX_INSTALLED, "old"));
    record_installed(&roots, None, &cores(2, "new"));
    let read = read_installed(&roots);
    assert_eq!(read.len(), MAX_INSTALLED);
    assert_eq!(read[..2], cores(2, "new"));
    assert_eq!(read[2].db, "old");
}
