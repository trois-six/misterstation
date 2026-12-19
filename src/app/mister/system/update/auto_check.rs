//! The automatic check for updates on MiSTer (feature Y12): what
//! `app::update_check` runs on its thread in MiSTer mode.
//!
//! * the databases of `downloader.ini` and the Linux release, by
//!   [`super::run_check`] (CHECK FOR UPDATES' check, read-only, its
//!   wait for the clock included, without a progress card);
//! * MiSTerStation's release (`update_check::release`);
//! * a newer systems catalogue (`mister::catalogue`), from the same
//!   answer: the release's assets name the catalogues it carries
//!   (`mister-catalogue-<revision>.cfg` with its `.sha256`,
//!   [`systems_catalogue::latest_asset`]), so no other request is made
//!   and nothing is downloaded: SYSTEMS CATALOGUE installs it when the
//!   user asks. Told only when the release is not newer than this
//!   MiSTerStation (a newer one is told instead: the catalogue's
//!   `min-misterstation` and `catalogue-format`, inside the file, may
//!   need it, and a catalogue added to a release never needs a newer
//!   MiSTerStation than that release), and when the systems load a
//!   catalogue (its revision known: not `es_systems_custom.cfg` nor a
//!   file of the user's without one) older than it ([`catalogue_text`]).
//!   The catalogue in use is read (the start of one or two files) only
//!   when the release has a catalogue.
//!
//! No network address: nothing is asked ([`Outcome::Offline`]). The
//! report is kept for the UPDATES menu ([`take_report`]), which then shows
//! it as after CHECK FOR UPDATES.

use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, PoisonError};

use super::check::{CheckReport, DbState};
use super::fetch::Fetcher;
use super::{Setup, UpdateError, importer, systems_catalogue};
use crate::app::update_check::{Outcome, PROGRAM_VERSION, release};
use crate::core::locale::{self, tr};

/// The last automatic check's report, until the UPDATES menu takes it.
static REPORT: Mutex<Option<CheckReport>> = Mutex::new(None);

/// The last automatic check's report, once: the UPDATES menu shows it.
pub fn take_report() -> Option<CheckReport> {
    REPORT.lock().unwrap_or_else(PoisonError::into_inner).take()
}

/// Leaves `report` as an automatic check does: a check run in a child
/// process (`update_check::process`), the tests.
pub(crate) fn keep_report(report: Option<CheckReport>) {
    *REPORT.lock().unwrap_or_else(PoisonError::into_inner) = report;
}

/// `report` as lines, for a check run in a child process
/// (`update_check::process`): `start`, then `db <id> uptodate`,
/// `db <id> available <files>` or `db <id> failed <error>` per database,
/// and `linux <current> <available>`, tab-separated, each text escaped.
pub(crate) fn report_lines(report: &CheckReport) -> Vec<String> {
    use crate::app::update_check::process::escape;
    let mut lines = vec!["start".to_owned()];
    lines.extend(report.dbs.iter().map(|(id, state)| match state {
        DbState::UpToDate => format!("db\t{}\tuptodate", escape(id)),
        DbState::UpdateAvailable { changed_files } => {
            format!("db\t{}\tavailable\t{changed_files}", escape(id))
        }
        DbState::Failed(e) => format!("db\t{}\tfailed\t{}", escape(id), escape(e)),
    }));
    if let Some((current, available)) = &report.linux {
        lines.push(format!("linux\t{}\t{}", escape(current), escape(available)));
    }
    lines
}

/// The report of [`report_lines`]' `lines` (`None` without its `start`;
/// lines it does not know are skipped).
pub(crate) fn report_from_lines(lines: &[String]) -> Option<CheckReport> {
    use crate::app::update_check::process::unescape;
    let (first, rest) = lines.split_first()?;
    if first != "start" {
        return None;
    }
    let mut report = CheckReport::default();
    for line in rest {
        let fields: Vec<&str> = line.split('\t').collect();
        match fields.as_slice() {
            ["db", id, "uptodate"] => report.dbs.push((unescape(id), DbState::UpToDate)),
            ["db", id, "available", n] => {
                if let Ok(changed_files) = n.parse() {
                    report
                        .dbs
                        .push((unescape(id), DbState::UpdateAvailable { changed_files }));
                }
            }
            ["db", id, "failed", e] => report
                .dbs
                .push((unescape(id), DbState::Failed(unescape(e)))),
            ["linux", current, available] => {
                report.linux = Some((unescape(current), unescape(available)));
            }
            _ => {}
        }
    }
    Some(report)
}

/// Everything [`check_with`] needs (the tests' fakes).
pub struct Parts<'a> {
    pub setup: Setup,
    /// `None`: HTTP(S) with `downloader.ini`'s timeout and proxy.
    pub fetcher: Option<&'a dyn Fetcher>,
    /// Whether the machine has a network address.
    pub connected: &'a dyn Fn() -> bool,
    /// MiSTerStation's release: the later version, if any, and the
    /// release's description (its assets).
    pub release: &'a dyn Fn() -> Result<(Option<String>, Vec<u8>), String>,
    /// The revision of the catalogue the systems load (`None`: not a
    /// catalogue).
    pub catalogue: &'a dyn Fn() -> Option<u32>,
}

/// The check on the real system (`update_check`'s MiSTer plan).
pub fn check(cancel: &AtomicBool) -> Outcome {
    check_with(
        &Parts {
            setup: Setup::system(),
            fetcher: None,
            connected: &crate::core::components::system_status::ip_address_connected,
            release: &|| release::check_answer(&release::fetch, &release::url(), PROGRAM_VERSION),
            catalogue: &catalogue_in_use,
        },
        cancel,
    )
}

/// The revision of the catalogue the systems load on the real system
/// (`catalogue::choose`, as SYSTEMS CATALOGUE reads it; the home is the
/// parent's: the launcher sets `HOME` to it). `None` for
/// `es_systems_custom.cfg`, which wins over every catalogue.
fn catalogue_in_use() -> Option<u32> {
    use crate::app::mister::catalogue::{self, Source};
    let user_es = crate::core::paths::user_es();
    let es_path = crate::app::system_data::SystemData::get_config_path(false);
    let choice = catalogue::choose(
        std::path::Path::new(&user_es),
        &es_path,
        PROGRAM_VERSION,
        true,
    );
    if choice.source == Source::Custom {
        None
    } else {
        choice.revision
    }
}

/// The notice's text for a newer catalogue in the release's description
/// `body`: its revision when it is newer than `in_use`'s (asked only when
/// the release has one), `None` otherwise.
fn catalogue_text(body: &[u8], in_use: &dyn Fn() -> Option<u32>) -> Option<String> {
    let asset = systems_catalogue::latest_asset(body).ok().flatten()?;
    let current = in_use()?;
    (asset.revision > current).then(|| {
        log::info!(
            "Update check: systems catalogue revision {} in MiSTerStation {} (revision {current} in use)",
            asset.revision,
            asset.tag
        );
        locale::fmt(tr("SYSTEMS CATALOGUE REVISION {}"), &[&asset.revision])
    })
}

/// What an update of these databases is called in the notice: their ids
/// (two at most), else their number.
fn databases_text(ids: &[&str]) -> String {
    if ids.len() <= 2 {
        ids.iter()
            .map(|id| id.to_uppercase())
            .collect::<Vec<_>>()
            .join(", ")
    } else {
        locale::fmt(tr("{} DATABASES"), &[&ids.len()])
    }
}

/// The check (see the module documentation): what is available, in the
/// notice's order (MiSTerStation, the databases, Linux).
pub fn check_with(p: &Parts, cancel: &AtomicBool) -> Outcome {
    if !(p.connected)() {
        return Outcome::Offline;
    }
    let mut found = Vec::new();
    let mut failures = Vec::new();
    match super::run_check(&p.setup, p.fetcher, &importer::NoProgress, cancel) {
        Ok(report) => {
            let ids: Vec<&str> = report
                .dbs
                .iter()
                .filter(|(_, s)| matches!(s, DbState::UpdateAvailable { .. }))
                .map(|(id, _)| id.as_str())
                .collect();
            if !ids.is_empty() {
                found.push(databases_text(&ids));
            }
            if let Some((_, version)) = &report.linux {
                found.push(format!("LINUX {version}"));
            }
            failures.extend(report.dbs.iter().filter_map(|(id, s)| match s {
                DbState::Failed(e) => Some(format!("{id}: {e}")),
                _ => None,
            }));
            *REPORT.lock().unwrap_or_else(PoisonError::into_inner) = Some(report);
        }
        // the release could not be asked either (TLS checks the clock)
        Err(e @ UpdateError::Clock(_)) => return Outcome::Failed(e.to_string()),
        Err(e) => failures.push(e.to_string()),
    }
    match (p.release)() {
        Ok((Some(version), _)) => found.insert(0, release::notice_text(&version)),
        Ok((None, body)) => {
            if let Some(text) = catalogue_text(&body, p.catalogue) {
                found.insert(0, text);
            }
        }
        Err(e) => failures.push(e),
    }
    if !found.is_empty() {
        Outcome::Available(found.join(", "))
    } else if failures.is_empty() {
        Outcome::UpToDate
    } else {
        Outcome::Failed(failures.join("; "))
    }
}

#[cfg(test)]
mod tests {
    use super::super::fetch::NetFetcher;
    use super::super::tests::{FixtureServer, STEPS, run_ours};
    use super::*;
    use crate::app::mister::system::Roots;

    /// A card under `t` with `ini` as `downloader.ini`.
    fn setup(t: &std::path::Path, ini: &str) -> Setup {
        let roots = Roots::under(t);
        std::fs::create_dir_all(&roots.media_fat).unwrap();
        std::fs::create_dir_all(roots.root.join("tmp")).unwrap();
        std::fs::write(roots.media_fat.join("downloader.ini"), ini).unwrap();
        let mut setup = Setup::for_roots(roots);
        setup.skip_free_space_checks = true;
        setup
    }

    #[test]
    fn no_address_asks_nothing() {
        let t = tempfile::tempdir().unwrap();
        let asked = std::cell::Cell::new(false);
        let release = || {
            asked.set(true);
            Ok((None, Vec::new()))
        };
        let parts = Parts {
            setup: setup(t.path(), "[distribution_mister]\n"),
            fetcher: None,
            connected: &|| false,
            release: &release,
            catalogue: &|| None,
        };
        assert_eq!(
            check_with(&parts, &AtomicBool::new(false)),
            Outcome::Offline
        );
        assert!(!asked.get());
    }

    #[test]
    fn databases_linux_and_misterstation_are_reported() {
        // the report is process-wide (the UPDATES menu's tests read it)
        let _lock = crate::core::test_lock::lock();
        let server = FixtureServer::start();
        let fetcher = NetFetcher::new(180, &server.proxy()).unwrap();
        let t = tempfile::tempdir().unwrap();
        let s = setup(t.path(), STEPS[0]);
        // the card's paths are the fixture's (Roots::under maps them)
        let card = s.roots.media_fat.clone();
        let _ = take_report();
        let release = || Ok((Some("0.9.0".to_owned()), Vec::new()));
        let parts = Parts {
            setup: s.clone(),
            fetcher: Some(&fetcher),
            connected: &|| true,
            release: &release,
            catalogue: &|| None,
        };
        let Outcome::Available(text) = check_with(&parts, &AtomicBool::new(false)) else {
            panic!("no update found");
        };
        assert!(text.starts_with("MISTERSTATION 0.9.0, "), "{text}");
        assert!(text.ends_with(", LINUX 261011"), "{text}");
        let report = take_report().expect("the report is kept");
        assert_eq!(report.status(), "UPDATE_AVAILABLE");
        assert_eq!(take_report(), None, "taken once");

        // installed, Linux too: up to date, nothing to say
        run_ours(&card, STEPS[0], &server);
        std::fs::write(t.path().join("MiSTer.version"), "261011").unwrap();
        let parts = Parts {
            release: &|| Ok((None, Vec::new())),
            ..parts
        };
        assert_eq!(
            check_with(&parts, &AtomicBool::new(false)),
            Outcome::UpToDate
        );
    }

    #[test]
    fn failures_are_silent_results() {
        // the report is process-wide (the UPDATES menu's tests read it)
        let _lock = crate::core::test_lock::lock();
        let server = FixtureServer::start();
        let fetcher = NetFetcher::new(180, &server.proxy()).unwrap();
        let t = tempfile::tempdir().unwrap();
        let release = || Err("HTTP 404".to_owned());
        let parts = Parts {
            setup: setup(
                t.path(),
                "[missing]\ndb_url = http://fixture.mister.test/nope/db.json\n",
            ),
            fetcher: Some(&fetcher),
            connected: &|| true,
            release: &release,
            catalogue: &|| None,
        };
        let Outcome::Failed(why) = check_with(&parts, &AtomicBool::new(false)) else {
            panic!("not a failure");
        };
        assert!(why.contains("missing") && why.contains("HTTP 404"), "{why}");
        // no downloader.ini: a failure too
        let parts = Parts {
            setup: Setup::for_roots(Roots::under(&t.path().join("empty"))),
            release: &|| Ok((None, Vec::new())),
            ..parts
        };
        assert!(matches!(
            check_with(&parts, &AtomicBool::new(false)),
            Outcome::Failed(_)
        ));
        let _ = take_report();
    }

    /// A release description with catalogue assets of `revisions`.
    fn described(tag: &str, revisions: &[u32]) -> Vec<u8> {
        let assets: Vec<String> = revisions
            .iter()
            .flat_map(|r| {
                let name = format!("mister-catalogue-{r}.cfg");
                [name.clone(), format!("{name}.sha256")]
            })
            .map(|n| format!(r#"{{"name":"{n}","browser_download_url":"https://x.invalid/{n}"}}"#))
            .collect();
        format!(r#"{{"tag_name":"{tag}","assets":[{}]}}"#, assets.join(",")).into_bytes()
    }

    #[test]
    fn a_newer_catalogue_is_told_from_the_release_s_assets() {
        let count = std::cell::Cell::new(0);
        let asked = &count;
        let in_use = |r: Option<u32>| {
            move || {
                asked.set(asked.get() + 1);
                r
            }
        };
        let body = described("v0.2.0", &[2, 3]);
        // the highest revision with its checksum, newer than the one in use
        assert_eq!(
            catalogue_text(&body, &in_use(Some(1))).as_deref(),
            Some("SYSTEMS CATALOGUE REVISION 3")
        );
        assert_eq!(catalogue_text(&body, &in_use(Some(3))), None);
        // es_systems_custom.cfg, a file of the user's: not told
        assert_eq!(catalogue_text(&body, &in_use(None)), None);
        assert_eq!(asked.get(), 3);
        // a release without a catalogue (or not a description): the
        // catalogue in use is not even read
        assert_eq!(
            catalogue_text(&described("v0.2.0", &[]), &in_use(Some(1))),
            None
        );
        assert_eq!(catalogue_text(b"{", &in_use(Some(1))), None);
        assert_eq!(asked.get(), 3);
        // a file without its .sha256 does not count
        let one = br#"{"tag_name":"v0.2.0","assets":[{"name":"mister-catalogue-9.cfg","browser_download_url":"u"}]}"#;
        assert_eq!(catalogue_text(one, &in_use(Some(1))), None);
    }

    #[test]
    fn the_catalogue_is_told_only_without_a_newer_release() {
        // the report is process-wide (the UPDATES menu's tests read it)
        let _lock = crate::core::test_lock::lock();
        let server = FixtureServer::start();
        let fetcher = NetFetcher::new(180, &server.proxy()).unwrap();
        let t = tempfile::tempdir().unwrap();
        // a database that fails: the release decides
        let setup = setup(
            t.path(),
            "[missing]\ndb_url = http://fixture.mister.test/nope/db.json\n",
        );
        let release = || Ok((None, described("v0.2.0", &[4])));
        let parts = Parts {
            setup,
            fetcher: Some(&fetcher),
            connected: &|| true,
            release: &release,
            catalogue: &|| Some(1),
        };
        assert_eq!(
            check_with(&parts, &AtomicBool::new(false)),
            Outcome::Available("SYSTEMS CATALOGUE REVISION 4".to_owned())
        );
        let newer = || Ok((Some("0.3.0".to_owned()), described("v0.3.0", &[4])));
        let parts = Parts {
            release: &newer,
            ..parts
        };
        assert_eq!(
            check_with(&parts, &AtomicBool::new(false)),
            Outcome::Available("MISTERSTATION 0.3.0".to_owned())
        );
        let _ = take_report();
    }

    #[test]
    fn many_databases_are_counted() {
        assert_eq!(databases_text(&["jtcores"]), "JTCORES");
        assert_eq!(databases_text(&["a", "b"]), "A, B");
        assert_eq!(databases_text(&["a", "b", "c"]), "3 DATABASES");
    }
}
