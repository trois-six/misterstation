//! The automatic check for updates on MiSTer (feature Y12): what
//! `app::update_check` runs on its thread in MiSTer mode.
//!
//! * the databases of `downloader.ini` and the Linux release, by
//!   [`super::run_check`] (CHECK FOR UPDATES' check, read-only, its
//!   wait for the clock included, without a progress card);
//! * MiSTerStation's release (`update_check::release`).
//!
//! No network address: nothing is asked ([`Outcome::Offline`]). The
//! report is kept for the UPDATES menu ([`take_report`]), which then shows
//! it as after CHECK FOR UPDATES.

use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, PoisonError};

use super::check::{CheckReport, DbState};
use super::fetch::Fetcher;
use super::{Setup, UpdateError, importer};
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
    /// MiSTerStation's release: the later version, if any.
    pub release: &'a dyn Fn() -> Result<Option<String>, String>,
}

/// The check on the real system (`update_check`'s MiSTer plan).
pub fn check(cancel: &AtomicBool) -> Outcome {
    check_with(
        &Parts {
            setup: Setup::system(),
            fetcher: None,
            connected: &crate::core::components::system_status::ip_address_connected,
            release: &|| release::check(&release::fetch, &release::url(), PROGRAM_VERSION),
        },
        cancel,
    )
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
        Ok(Some(version)) => found.insert(0, release::notice_text(&version)),
        Ok(None) => {}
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
            Ok(None)
        };
        let parts = Parts {
            setup: setup(t.path(), "[distribution_mister]\n"),
            fetcher: None,
            connected: &|| false,
            release: &release,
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
        let release = || Ok(Some("0.9.0".to_owned()));
        let parts = Parts {
            setup: s.clone(),
            fetcher: Some(&fetcher),
            connected: &|| true,
            release: &release,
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
            release: &|| Ok(None),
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
        };
        let Outcome::Failed(why) = check_with(&parts, &AtomicBool::new(false)) else {
            panic!("not a failure");
        };
        assert!(why.contains("missing") && why.contains("HTTP 404"), "{why}");
        // no downloader.ini: a failure too
        let parts = Parts {
            setup: Setup::for_roots(Roots::under(&t.path().join("empty"))),
            release: &|| Ok(None),
            ..parts
        };
        assert!(matches!(
            check_with(&parts, &AtomicBool::new(false)),
            Outcome::Failed(_)
        ));
        let _ = take_report();
    }

    #[test]
    fn many_databases_are_counted() {
        assert_eq!(databases_text(&["jtcores"]), "JTCORES");
        assert_eq!(databases_text(&["a", "b"]), "A, B");
        assert_eq!(databases_text(&["a", "b", "c"]), "3 DATABASES");
    }
}
