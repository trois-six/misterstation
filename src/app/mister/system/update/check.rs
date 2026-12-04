//! "Check for updates": Downloader's `--check` (its `docs/check.md`),
//! read-only.
//!
//! Each database is fetched and compared with the store as an update with
//! `file_checking = fastest` would: unchanged transfer, same filter and
//! the external drives still there means up to date, anything else means
//! an update is available. Nothing is written and no file of the card is
//! read besides Downloader's fingerprints and, when they do not settle
//! it, its store.
//!
//! On top of Downloader's answer, each database with an update gets a
//! rough count of the files that would change (entries whose stored hash
//! differs or that the store does not have; the card is not read), and the
//! Linux release is compared with `/MiSTer.version`.

use std::path::Path;

use super::config::FileChecking;
use super::importer::{self, Env};
use super::json::Json;
use super::store::{self, LocalStore, StorePaths};

/// One database's state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DbState {
    UpToDate,
    /// An update is available; about this many files would change.
    UpdateAvailable {
        changed_files: usize,
    },
    Failed(String),
}

/// The result of a check.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CheckReport {
    /// In processing order (Distribution first).
    pub dbs: Vec<(String, DbState)>,
    /// `(current, available)` when a database offers another Linux
    /// release than `/MiSTer.version`.
    pub linux: Option<(String, String)>,
}

impl CheckReport {
    /// Downloader's final status: `UP_TO_DATE`, `UPDATE_AVAILABLE` or
    /// `FAILED`.
    pub fn status(&self) -> &'static str {
        if self
            .dbs
            .iter()
            .any(|(_, s)| matches!(s, DbState::Failed(_)))
        {
            "FAILED"
        } else if self
            .dbs
            .iter()
            .any(|(_, s)| matches!(s, DbState::UpdateAvailable { .. }))
        {
            "UPDATE_AVAILABLE"
        } else {
            "UP_TO_DATE"
        }
    }
}

/// The Linux version installed (`/MiSTer.version`, read whole as
/// Downloader does; `unknown` without the file).
pub fn current_linux_version(root: &Path) -> String {
    std::fs::read_to_string(root.join("MiSTer.version")).unwrap_or_else(|_| "unknown".to_owned())
}

/// Checks every database of `env.config`; `root` is `/`.
pub fn check(env: &Env, paths: &StorePaths, root: &Path) -> CheckReport {
    let checking = FileChecking::Fastest;
    let mut report = CheckReport::default();
    let store_drives: Vec<String> = env
        .drives
        .iter()
        .filter(|d| **d != env.config.base_path && **d != env.config.base_system_path)
        .cloned()
        .collect();
    let configured: Vec<String> = env.config.databases.iter().map(|d| d.id.clone()).collect();
    let fingerprints = store::load_fingerprints(paths);
    let external = store::load_external_fingerprints(&store_drives);
    let mut local: Option<Option<LocalStore>> = None;
    let mut linux_offer: Option<String> = None;
    for section in env.config.sorted_databases() {
        env.progress.step(&section.id);
        let opened = match importer::open_db(env, section) {
            Ok(o) => o,
            Err(e) => {
                report
                    .dbs
                    .push((section.id.clone(), DbState::Failed(e.message)));
                continue;
            }
        };
        if linux_offer.is_none() && super::may_offer_linux(&opened.db.db_id) {
            linux_offer = opened.db.linux_version();
        }
        let mut metadata_required = false;
        if let Some(fp) = fingerprints
            .as_ref()
            .and_then(|m| m.get(&section.id))
            .and_then(Json::as_obj)
        {
            let available = external.get(&section.id).cloned().unwrap_or_default();
            if importer::can_skip_with_externals(
                checking,
                fp,
                &opened.hash,
                opened.size,
                &opened.filter,
                &available,
            ) && importer::not_overwritten_present(fp)
            {
                report.dbs.push((section.id.clone(), DbState::UpToDate));
                continue;
            }
            metadata_required =
                importer::can_skip(checking, fp, &opened.hash, opened.size, &opened.filter);
        }
        let store = local.get_or_insert_with(|| {
            LocalStore::load_hashes(paths, &env.config.base_path, &store_drives, &configured).ok()
        });
        let Some(store) = store.as_ref() else {
            report.dbs.push((
                section.id.clone(),
                DbState::Failed("store_load_failed".to_owned()),
            ));
            continue;
        };
        let db_id = &opened.db.db_id;
        let in_store = store.dbs().contains_key(db_id);
        let up_to_date = in_store
            && store.fingerprint(db_id).is_some_and(|fp| {
                importer::can_skip_after_store_load(
                    env,
                    checking,
                    fp,
                    &store.view(db_id),
                    &opened,
                    metadata_required,
                )
            });
        if up_to_date {
            report.dbs.push((section.id.clone(), DbState::UpToDate));
            continue;
        }
        let changed_files = if in_store {
            let view = store.view(db_id);
            opened
                .db
                .files
                .iter()
                .filter(|(p, d)| {
                    let stored = view.get("files", p).or_else(|| {
                        view.externals()
                            .into_iter()
                            .find_map(|(_, f)| f.get("files").and_then(|m| m.get(p)))
                    });
                    stored.and_then(|s| s.get("hash")) != d.get("hash")
                })
                .count()
        } else {
            opened.db.files.len()
        };
        report.dbs.push((
            section.id.clone(),
            DbState::UpdateAvailable { changed_files },
        ));
    }
    if env.config.update_linux
        && let Some(available) = linux_offer
    {
        let current = current_linux_version(root);
        if current != available {
            report.linux = Some((current, available));
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::super::fetch::NetFetcher;
    use super::super::importer::NoProgress;
    use super::super::space::Statvfs;
    use super::super::tests::{FixtureServer, STEPS, run_ours};
    use super::*;
    use std::sync::atomic::AtomicBool;

    fn check_card(card: &Path, ini: &str, server: &FixtureServer) -> CheckReport {
        std::fs::write(card.join("downloader.ini"), ini).unwrap();
        let base = card.to_string_lossy().into_owned();
        let mut cfg = super::super::config::read(&card.join("downloader.ini"), &base).unwrap();
        cfg.base_path = base.clone();
        cfg.base_system_path = base;
        let fetcher = NetFetcher::new(180, &server.proxy()).unwrap();
        let cancel = AtomicBool::new(false);
        let identity = |p: &str| p.to_owned();
        let env = Env {
            config: &cfg,
            fetcher: &fetcher,
            space: &Statvfs,
            drives: Vec::new(),
            mounts: String::new(),
            map: &identity,
            tmp_dir: card.to_path_buf(),
            cancel: &cancel,
            progress: &NoProgress,
            skip_free_space_checks: true,
        };
        let paths = StorePaths {
            system: card.to_path_buf(),
            stem: "downloader".into(),
        };
        check(&env, &paths, card)
    }

    fn listing(dir: &Path) -> Vec<(String, std::time::SystemTime)> {
        let mut v: Vec<_> = walk(dir);
        v.sort();
        v
    }

    fn walk(dir: &Path) -> Vec<(String, std::time::SystemTime)> {
        let mut out = Vec::new();
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.file_name().is_some_and(|n| n == "downloader.ini") {
                continue;
            }
            let m = e.metadata().unwrap();
            out.push((p.to_string_lossy().into_owned(), m.modified().unwrap()));
            if m.is_dir() {
                out.extend(walk(&p));
            }
        }
        out
    }

    #[test]
    fn reports_updates_without_writing() {
        let server = FixtureServer::start();
        let t = tempfile::tempdir().unwrap();
        let card = t.path().join("card");
        std::fs::create_dir_all(&card).unwrap();
        // empty card: everything is new
        let r = check_card(&card, STEPS[0], &server);
        assert_eq!(r.status(), "UPDATE_AVAILABLE");
        assert!(
            matches!(r.dbs[0].1, DbState::UpdateAvailable { changed_files } if changed_files > 5)
        );
        assert_eq!(r.linux, Some(("unknown".to_owned(), "261011".to_owned())));
        // installed: up to date (fingerprints alone settle it)
        run_ours(&card, STEPS[0], &server);
        let before = listing(&card);
        let r = check_card(&card, STEPS[0], &server);
        assert_eq!(r.status(), "UP_TO_DATE", "{r:?}");
        // a new database version: an update, with its changed files
        let r = check_card(&card, STEPS[1], &server);
        assert_eq!(r.dbs[0].0, "distribution_mister");
        // MiSTer, the NES core and boot0.rom changed
        assert_eq!(
            r.dbs[0].1,
            DbState::UpdateAvailable { changed_files: 3 },
            "{r:?}"
        );
        assert_eq!(r.dbs[1].1, DbState::UpToDate);
        // a database that cannot be fetched
        let r = check_card(
            &card,
            "[missing]\ndb_url = http://fixture.mister.test/nope/db.json\n",
            &server,
        );
        assert_eq!(r.status(), "FAILED");
        assert_eq!(before, listing(&card), "a check writes nothing");
    }
}
