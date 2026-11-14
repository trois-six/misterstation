//! End-to-end tests of the updater on the fixture tree
//! (`tests/fixtures/mister-system/update/server`, served as
//! `http://fixture.mister.test/` by an in-process HTTP proxy), and the
//! differential tests against Downloader itself.
//!
//! * [`matches_recorded_downloader_results`] runs five steps (fresh
//!   install, database update, a filter, an unchanged run, a removed
//!   database) and compares the card (every file's MD5) and Downloader's
//!   store and fingerprints with what Downloader produced on the same
//!   steps (`expected/stepN.json`, recorded by the differential test).
//! * With `DOWNLOADER_MISTER_DIR=<Downloader_MiSTer checkout>` (Python 3.9
//!   or later on the `PATH`), [`differential_against_downloader`] runs
//!   Downloader's PC launcher (`src/pc_launcher.py`, with a `downloader.zip`
//!   built from the checkout's sources) and the updater side by side on
//!   two cards, step by step, and compares them; it also checks that each
//!   one accepts the other's card without changing anything. With
//!   `DOWNLOADER_RECORD=1` it rewrites the `expected/` files.
//!
//! The PC launcher forces `storage_priority = off`, `file_checking =
//! exhaustive`, no reboot, no Linux update and no free space checks; the
//! updater runs with the same overrides here.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::config::{self, AllowReboot, FileChecking, StoragePriority};
use super::fetch::NetFetcher;
use super::importer::{self, Env, NoProgress, Report};
use super::json::{self, Json};
use super::space::Statvfs;
use super::store::StorePaths;

pub(crate) fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mister-system/update")
}

/// An HTTP proxy serving `http://fixture.mister.test/<path>` from the
/// fixture server folder (absolute-form requests, as proxies get them).
pub(crate) struct FixtureServer {
    pub port: u16,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl FixtureServer {
    pub(crate) fn start() -> Self {
        Self::start_at(fixture_dir().join("server"))
    }

    /// Serves `root` instead of the fixture server folder.
    pub(crate) fn start_at(root: PathBuf) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        let thread = std::thread::spawn(move || {
            for conn in listener.incoming() {
                if s.load(Ordering::Relaxed) {
                    break;
                }
                let Ok(conn) = conn else { continue };
                let root = root.clone();
                std::thread::spawn(move || serve(conn, &root));
            }
        });
        Self {
            port,
            stop,
            thread: Some(thread),
        }
    }

    pub(crate) fn proxy(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }
}

impl Drop for FixtureServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect(("127.0.0.1", self.port));
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn percent_decode(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    out
}

fn serve(conn: TcpStream, root: &Path) {
    let mut reader = BufReader::new(conn.try_clone().unwrap());
    let mut conn = conn;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        let target = line.split_whitespace().nth(1).unwrap_or("").to_owned();
        loop {
            let mut h = String::new();
            if reader.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
                break;
            }
        }
        if line.starts_with("CONNECT ") {
            // a tunnel (ureq tunnels plain HTTP too): the requests follow
            if conn
                .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                .is_err()
            {
                return;
            }
            continue;
        }
        let path = target
            .strip_prefix("http://fixture.mister.test/")
            .or_else(|| target.strip_prefix("/"))
            .unwrap_or("");
        let path = path.split('?').next().unwrap_or("");
        let rel = String::from_utf8(percent_decode(path)).unwrap_or_default();
        let file = root.join(&rel);
        let body = if !rel.contains("..") && file.is_file() {
            std::fs::read(&file).ok()
        } else {
            None
        };
        let r = match body {
            Some(b) => {
                let _ = write!(
                    conn,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
                    b.len()
                );
                conn.write_all(&b)
            }
            None => conn.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n"),
        };
        if r.is_err() {
            return;
        }
    }
}

/// The INI of each step.
pub(crate) const STEPS: [&str; 5] = [
    "[distribution_mister]\ndb_url = http://fixture.mister.test/v1/db.json.zip\n\n[other_db]\ndb_url = http://fixture.mister.test/other/db.json\n",
    "[distribution_mister]\ndb_url = http://fixture.mister.test/v2/db.json.zip\n\n[other_db]\ndb_url = http://fixture.mister.test/other/db.json\n",
    "[MiSTer]\nfilter = !cheats\n\n[distribution_mister]\ndb_url = http://fixture.mister.test/v2/db.json.zip\n\n[other_db]\ndb_url = http://fixture.mister.test/other/db.json\n",
    "[MiSTer]\nfilter = !cheats\n\n[distribution_mister]\ndb_url = http://fixture.mister.test/v2/db.json.zip\n\n[other_db]\ndb_url = http://fixture.mister.test/other/db.json\n",
    "[MiSTer]\nfilter = !cheats\n\n[distribution_mister]\ndb_url = http://fixture.mister.test/v2/db.json.zip\n",
];

/// Runs the updater on `card` as Downloader's PC launcher runs.
pub(crate) fn run_ours(card: &Path, ini: &str, server: &FixtureServer) -> Report {
    run_with(card, ini, server, &[], &|cfg| {
        // the PC launcher's overrides
        cfg.storage_priority = StoragePriority::Off;
        cfg.allow_reboot = AllowReboot::Never;
        cfg.update_linux = false;
        if cfg.file_checking < FileChecking::Exhaustive {
            cfg.file_checking = FileChecking::Exhaustive;
        }
    })
}

/// Runs the updater on `card` with these connected drives and settings.
pub(crate) fn run_with(
    card: &Path,
    ini: &str,
    server: &FixtureServer,
    drives: &[String],
    adjust: &dyn Fn(&mut config::Config),
) -> Report {
    std::fs::create_dir_all(card).unwrap();
    std::fs::write(card.join("downloader.ini"), ini).unwrap();
    let base = card.to_string_lossy().into_owned();
    let mut cfg = config::read(&card.join("downloader.ini"), &base).unwrap();
    cfg.base_path = base.clone();
    cfg.base_system_path = base.clone();
    adjust(&mut cfg);
    let fetcher = NetFetcher::new(cfg.downloader_timeout, &server.proxy()).unwrap();
    let cancel = AtomicBool::new(false);
    let tmp = card.parent().unwrap().join("tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let identity = |p: &str| p.to_owned();
    let env = Env {
        config: &cfg,
        fetcher: &fetcher,
        space: &Statvfs,
        drives: drives.to_vec(),
        mounts: String::new(),
        map: &identity,
        tmp_dir: tmp,
        cancel: &cancel,
        progress: &NoProgress,
        skip_free_space_checks: true,
    };
    let paths = StorePaths {
        system: card.to_path_buf(),
        stem: "downloader".into(),
    };
    importer::run(&env, &paths).unwrap()
}

/// Every file of the card (MD5), Downloader's and the launcher's own
/// files left out.
pub(crate) fn tree(card: &Path) -> BTreeMap<String, String> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, String>) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                out.insert(format!("{}/", rel(root, &p)), String::new());
                walk(root, &p, out);
            } else {
                let r = rel(root, &p);
                let skip = r.ends_with(".log")
                    || r == "downloader_pc_launcher.py"
                    || r == "downloader.ini"
                    || r.starts_with("Scripts/.config/downloader/");
                if !skip {
                    out.insert(r, super::fetch::md5_file(&p).unwrap());
                }
            }
        }
    }
    fn rel(root: &Path, p: &Path) -> String {
        p.strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/")
    }
    let mut out = BTreeMap::new();
    walk(card, card, &mut out);
    out.remove("Scripts/.config/");
    out.remove("Scripts/.config/downloader/");
    out
}

/// A store file with the card's path replaced by `<CARD>`.
pub(crate) fn normalized(card: &Path, rel: &str) -> Json {
    let text = std::fs::read_to_string(card.join(rel)).unwrap_or_else(|_| "null".into());
    let card = card.to_string_lossy();
    // in JSON text the path may be escaped (non-ASCII): compare both forms
    let escaped = json::to_python_string(&Json::from(card.as_ref()));
    let escaped = &escaped[1..escaped.len() - 1];
    json::parse(
        text.replace(card.as_ref(), "<CARD>")
            .replace(escaped, "<CARD>")
            .as_bytes(),
    )
    .unwrap()
}

/// What a step left: the card, the store and the fingerprints.
pub(crate) fn state(card: &Path) -> Json {
    let mut m = json::Map::new();
    let t: json::Map = tree(card)
        .into_iter()
        .map(|(k, v)| (k, Json::Str(v)))
        .collect();
    m.insert("tree", Json::Obj(t));
    m.insert("store", normalized(card, super::store::STORE_JSON));
    m.insert(
        "fingerprints",
        normalized(card, super::store::STORE_FINGERPRINTS),
    );
    Json::Obj(m)
}

fn expected(step: usize) -> PathBuf {
    fixture_dir().join(format!("expected/step{}.json", step + 1))
}

/// Explains the first difference between two states.
pub(crate) fn diff(a: &Json, b: &Json, path: &str) -> Option<String> {
    match (a, b) {
        (Json::Obj(x), Json::Obj(y)) => {
            for (k, v) in x.iter() {
                match y.get(k) {
                    None => {
                        return Some(format!(
                            "{path}/{k}: only on the left: {}",
                            json::to_python_string(v)
                        ));
                    }
                    Some(w) => {
                        if let Some(d) = diff(v, w, &format!("{path}/{k}")) {
                            return Some(d);
                        }
                    }
                }
            }
            for (k, v) in y.iter() {
                if !x.contains_key(k) {
                    return Some(format!(
                        "{path}/{k}: only on the right: {}",
                        json::to_python_string(v)
                    ));
                }
            }
            None
        }
        _ if a == b => None,
        _ => Some(format!(
            "{path}: {} != {}",
            json::to_python_string(a),
            json::to_python_string(b)
        )),
    }
}

#[test]
fn matches_recorded_downloader_results() {
    let server = FixtureServer::start();
    let t = tempfile::tempdir().unwrap();
    let card = t.path().join("card");
    for (i, ini) in STEPS.iter().enumerate() {
        let report = run_ours(&card, ini, &server);
        assert!(report.failed_dbs.is_empty(), "step {}: {report:?}", i + 1);
        let want = json::parse(&std::fs::read(expected(i)).unwrap()).unwrap();
        let got = state(&card);
        if let Some(d) = diff(&want, &got, "") {
            panic!(
                "step {}: recorded Downloader result (left) differs: {d}",
                i + 1
            );
        }
    }
}

#[test]
fn a_second_run_changes_nothing_and_downloads_nothing() {
    let server = FixtureServer::start();
    let t = tempfile::tempdir().unwrap();
    let card = t.path().join("card");
    let first = run_ours(&card, STEPS[1], &server);
    assert!(first.installed_files.len() > 60, "{first:?}");
    assert!(first.needs_reboot);
    let before = state(&card);
    let second = run_ours(&card, STEPS[1], &server);
    assert!(second.updated_dbs.is_empty(), "{second:?}");
    assert!(second.removed_files.is_empty());
    assert!(
        !second.store_saved,
        "nothing changed: the store is not rewritten"
    );
    assert_eq!(diff(&before, &state(&card), ""), None);
}

/// Runs Downloader's PC launcher on `card`.
fn run_downloader(dl: &Path, zip: &Path, card: &Path, ini: &str, server: &FixtureServer) -> String {
    std::fs::create_dir_all(card).unwrap();
    std::fs::copy(
        dl.join("src/pc_launcher.py"),
        card.join("downloader_pc_launcher.py"),
    )
    .unwrap();
    std::fs::write(card.join("downloader.ini"), ini).unwrap();
    let out = std::process::Command::new("python3")
        .arg("-I")
        .arg("downloader_pc_launcher.py")
        .current_dir(card)
        .env("DOWNLOADER_SOURCE", zip)
        .env("PC_LAUNCHER_NO_WAIT", "1")
        .env("HTTP_PROXY", server.proxy())
        .env_remove("HTTPS_PROXY")
        .output()
        .expect("python3");
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success(), "Downloader failed:\n{text}");
    text
}

/// `downloader.zip` (what Downloader's `build.sh` packs: `__main__.py`
/// and the `downloader` package) built from the checkout.
fn build_downloader_zip(dl: &Path, out: &Path) {
    let script = "import os,sys,zipfile\nsrc,out=sys.argv[1],sys.argv[2]\nwith zipfile.ZipFile(out,'w') as z:\n z.write(os.path.join(src,'__main__.py'),'__main__.py')\n for r,d,f in os.walk(os.path.join(src,'downloader')):\n  d[:]=sorted(x for x in d if x!='__pycache__')\n  for n in sorted(f):\n   if n.endswith('.py'):\n    p=os.path.join(r,n); z.write(p,os.path.relpath(p,src))\n";
    let st = std::process::Command::new("python3")
        .arg("-I")
        .arg("-c")
        .arg(script)
        .arg(dl.join("src"))
        .arg(out)
        .status()
        .expect("python3");
    assert!(st.success());
}

#[test]
fn differential_against_downloader() {
    let Some(dl) = std::env::var_os("DOWNLOADER_MISTER_DIR").map(PathBuf::from) else {
        eprintln!("DOWNLOADER_MISTER_DIR not set: differential test against Downloader skipped");
        return;
    };
    let record = std::env::var("DOWNLOADER_RECORD").is_ok_and(|v| v == "1");
    let server = FixtureServer::start();
    let t = tempfile::tempdir().unwrap();
    let zip = t.path().join("downloader.zip");
    build_downloader_zip(&dl, &zip);

    // side by side, step by step
    let theirs = t.path().join("theirs/card");
    let ours = t.path().join("ours/card");
    for (i, ini) in STEPS.iter().enumerate() {
        run_downloader(&dl, &zip, &theirs, ini, &server);
        run_ours(&ours, ini, &server);
        let a = state(&theirs);
        let b = state(&ours);
        if record {
            std::fs::create_dir_all(expected(i).parent().unwrap()).unwrap();
            std::fs::write(expected(i), json::to_python_string(&a)).unwrap();
        }
        if let Some(d) = diff(&a, &b, "") {
            panic!(
                "step {}: Downloader (left) and MiSTerStation (right) differ: {d}",
                i + 1
            );
        }
    }

    // each accepts the other's card unchanged
    for (i, ini) in STEPS.iter().enumerate().take(2) {
        let ours_first = t.path().join(format!("x{i}/ours-then-downloader"));
        for step in &STEPS[..=i] {
            run_ours(&ours_first, step, &server);
        }
        let before = state(&ours_first);
        let log = run_downloader(&dl, &zip, &ours_first, ini, &server);
        if let Some(d) = diff(&before, &state(&ours_first), "") {
            panic!(
                "step {}: Downloader changed MiSTerStation's card: {d}\n{log}",
                i + 1
            );
        }
        let theirs_first = t.path().join(format!("x{i}/downloader-then-ours"));
        for step in &STEPS[..=i] {
            run_downloader(&dl, &zip, &theirs_first, step, &server);
        }
        let before = state(&theirs_first);
        let report = run_ours(&theirs_first, ini, &server);
        assert!(report.updated_dbs.is_empty(), "step {}: {report:?}", i + 1);
        if let Some(d) = diff(&before, &state(&theirs_first), "") {
            panic!(
                "step {}: MiSTerStation changed Downloader's card: {d}",
                i + 1
            );
        }
    }
}

#[test]
fn pext_files_go_to_an_external_drive_that_has_their_folder() {
    let server = FixtureServer::start();
    let t = tempfile::tempdir().unwrap();
    let card = t.path().join("card");
    let usb = t.path().join("usb0");
    std::fs::create_dir_all(usb.join("games/NES")).unwrap();
    let drives = vec![usb.to_string_lossy().into_owned()];
    let prefer_sd = |cfg: &mut config::Config| {
        cfg.storage_priority = StoragePriority::PreferSd;
        cfg.update_linux = false;
    };
    let r = run_with(&card, STEPS[0], &server, &drives, &prefer_sd);
    assert!(r.failed_files.is_empty(), "{r:?}");
    // games/NES is on the drive, docs/NES is not
    assert!(usb.join("games/NES/boot0.rom").is_file());
    assert!(usb.join("games/NES/Palettes/p00.pal").is_file());
    assert!(usb.join("games/NES/homebrew.nes").is_file());
    assert!(!card.join("games/NES/boot0.rom").exists());
    assert!(card.join("docs/NES/readme.txt").is_file());
    // the drive's entries are in its own store, fingerprinted
    let ext = super::store::load_json_file(&usb.join(super::store::EXTERNAL_STORE)).unwrap();
    let frag = ext.get("dbs").unwrap().get("distribution_mister").unwrap();
    assert!(
        frag.get("files")
            .unwrap()
            .get("games/NES/boot0.rom")
            .is_some()
    );
    let main = super::store::load_json_file(&card.join(super::store::STORE_JSON)).unwrap();
    let db = main.get("dbs").unwrap().get("distribution_mister").unwrap();
    assert!(
        db.get("files")
            .unwrap()
            .get("games/NES/boot0.rom")
            .is_none()
    );
    assert!(
        db.get("external").is_none(),
        "external fragments are not in the main store"
    );
    let fp = main
        .get("db_fingerprints")
        .unwrap()
        .get("distribution_mister")
        .unwrap();
    let expected = super::store::fragment_fingerprint(frag);
    assert_eq!(
        fp.get(super::store::EXTERNAL_FINGERPRINTS_KEY)
            .unwrap()
            .as_arr()
            .unwrap(),
        [Json::Str(expected)]
    );
    // nothing to do the second time: with `fastest` the databases are
    // skipped through their fingerprints
    let before = (state(&card), tree(&usb));
    let fastest = |cfg: &mut config::Config| {
        prefer_sd(cfg);
        cfg.file_checking = FileChecking::Fastest;
    };
    let r = run_with(&card, STEPS[0], &server, &drives, &fastest);
    assert_eq!(r.skipped_dbs.len(), 2, "{r:?}");
    assert_eq!(before, (state(&card), tree(&usb)));
    // the drive disconnected: the database is processed again and its
    // files come back to the SD card
    let r = run_with(&card, STEPS[0], &server, &[], &fastest);
    assert!(
        !r.skipped_dbs.contains(&"distribution_mister".to_owned()),
        "{r:?}"
    );
    assert!(card.join("games/NES/boot0.rom").is_file());
}

/// Cancels after a few files.
struct CancelAfter<'a>(&'a AtomicBool, std::sync::atomic::AtomicUsize);

impl super::importer::Progress for CancelAfter<'_> {
    fn step(&self, _: &str) {}
    fn item(&self, _: &str, _: i32) {
        if self.1.fetch_add(1, Ordering::Relaxed) == 3 {
            self.0.store(true, Ordering::Relaxed);
        }
    }
}

#[test]
fn cancelling_keeps_the_store_consistent() {
    let server = FixtureServer::start();
    let t = tempfile::tempdir().unwrap();
    let card = t.path().join("card");
    std::fs::create_dir_all(&card).unwrap();
    std::fs::write(card.join("downloader.ini"), STEPS[0]).unwrap();
    let base = card.to_string_lossy().into_owned();
    let mut cfg = config::read(&card.join("downloader.ini"), &base).unwrap();
    cfg.base_path = base.clone();
    cfg.base_system_path = base;
    cfg.storage_priority = StoragePriority::Off;
    let fetcher = NetFetcher::new(180, &server.proxy()).unwrap();
    let cancel = AtomicBool::new(false);
    let progress = CancelAfter(&cancel, Default::default());
    let identity = |p: &str| p.to_owned();
    let env = Env {
        config: &cfg,
        fetcher: &fetcher,
        space: &Statvfs,
        drives: Vec::new(),
        mounts: String::new(),
        map: &identity,
        tmp_dir: t.path().to_path_buf(),
        cancel: &cancel,
        progress: &progress,
        skip_free_space_checks: true,
    };
    let paths = StorePaths {
        system: card.clone(),
        stem: "downloader".into(),
    };
    let r = importer::run(&env, &paths).unwrap();
    assert!(r.cancelled);
    assert!(!r.failed_files.is_empty());
    // every file the store records is on the card with its hash
    let store = super::store::load_json_file(&card.join(super::store::STORE_JSON)).unwrap();
    for (_, db) in store.get("dbs").unwrap().as_obj().unwrap().iter() {
        for (p, d) in db.get("files").unwrap().as_obj().unwrap().iter() {
            assert_eq!(
                super::fetch::md5_file(&card.join(p)).as_deref(),
                d.str_of("hash"),
                "{p}"
            );
        }
    }
    // no temporary file is left
    assert!(
        tree(&card)
            .keys()
            .all(|k| !k.ends_with("._downloader_in_progress"))
    );
    // a full run afterwards completes the card like an uninterrupted one
    run_ours(&card, STEPS[0], &server);
    let fresh = t.path().join("fresh");
    run_ours(&fresh, STEPS[0], &server);
    assert_eq!(tree(&card), tree(&fresh));
}

/// Records, at each `reboot_needed`, whether `MiSTer` was already on the
/// card.
struct RebootProbe(PathBuf, std::sync::Mutex<Vec<bool>>);

impl super::importer::Progress for RebootProbe {
    fn step(&self, _: &str) {}
    fn item(&self, _: &str, _: i32) {}
    fn reboot_needed(&self) {
        let present = self.0.join("MiSTer").exists();
        self.1.lock().unwrap().push(present);
    }
}

#[test]
fn the_restart_is_flagged_before_main_is_replaced() {
    let server = FixtureServer::start();
    let t = tempfile::tempdir().unwrap();
    let card = t.path().join("card");
    std::fs::create_dir_all(&card).unwrap();
    std::fs::write(card.join("downloader.ini"), STEPS[0]).unwrap();
    let base = card.to_string_lossy().into_owned();
    let mut cfg = config::read(&card.join("downloader.ini"), &base).unwrap();
    cfg.base_path = base.clone();
    cfg.base_system_path = base;
    cfg.storage_priority = StoragePriority::Off;
    let fetcher = NetFetcher::new(180, &server.proxy()).unwrap();
    let cancel = AtomicBool::new(false);
    let probe = RebootProbe(card.clone(), Default::default());
    let identity = |p: &str| p.to_owned();
    let env = Env {
        config: &cfg,
        fetcher: &fetcher,
        space: &Statvfs,
        drives: Vec::new(),
        mounts: String::new(),
        map: &identity,
        tmp_dir: t.path().to_path_buf(),
        cancel: &cancel,
        progress: &probe,
        skip_free_space_checks: true,
    };
    let paths = StorePaths {
        system: card.clone(),
        stem: "downloader".into(),
    };
    let r = importer::run(&env, &paths).unwrap();
    assert!(r.needs_reboot);
    // MiSTer and menu.rbf: told before they are put in place
    let calls = probe.1.lock().unwrap().clone();
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert!(!calls[0], "MiSTer was replaced before the flag");
    assert!(card.join("MiSTer").is_file());

    // the flag survives a restart of the frontend through its marker
    let tmp = t.path().join("tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    assert!(!super::reboot_marked(&tmp));
    let flag = AtomicBool::new(false);
    let watch = super::RebootWatch {
        inner: &NoProgress,
        flag: &flag,
        tmp: &tmp,
    };
    super::importer::Progress::reboot_needed(&watch);
    assert!(flag.load(Ordering::Relaxed));
    assert!(super::reboot_marked(&tmp));
}

#[test]
fn the_linux_update_waits_for_no_other_update() {
    let t = tempfile::tempdir().unwrap();
    let setup = super::Setup::for_roots(super::Roots::under(t.path()));
    std::fs::create_dir_all(&setup.roots.proc_dir).unwrap();
    let held = super::acquire_lock(&setup).unwrap();
    let ran = std::cell::Cell::new(false);
    assert!(matches!(
        super::with_run_lock(&setup, || ran.set(true)),
        Err(super::UpdateError::Busy(_))
    ));
    assert!(!ran.get());
    drop(held);
    // `flock` belongs to the open file, which a child process forked by a
    // test running in parallel shares until its `exec` closes the
    // inherited descriptor (close-on-exec): the release reaches the lock
    // when that copy is closed too, a moment later
    let start = std::time::Instant::now();
    loop {
        match super::with_run_lock(&setup, || ran.set(true)) {
            Ok(()) => break,
            Err(super::UpdateError::Busy(who)) => {
                assert_eq!(who, "Another update");
                assert!(
                    start.elapsed() < std::time::Duration::from_secs(10),
                    "the lock was not released"
                );
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            Err(e) => panic!("{e}"),
        }
    }
    assert!(ran.get());
}

#[test]
fn only_distribution_offers_a_linux_release() {
    let t = tempfile::tempdir().unwrap();
    std::fs::write(t.path().join("MiSTer.version"), "260912").unwrap();
    let db = |id: &str, version: &str| importer::InstalledDb {
        db_id: id.into(),
        linux: Some(
            json::parse(
                format!(
                    r#"{{"url": "https://x/l.7z", "hash": "h", "size": 1, "version": "{version}"}}"#
                )
                .as_bytes(),
            )
            .unwrap(),
        ),
    };
    // a third-party database first in the INI, Distribution unchanged
    let installed = [db("my_db", "999999"), db("distribution_mister", "260912")];
    assert_eq!(super::linux_offer(&installed, t.path()), None);
    assert_eq!(super::linux_offer(&installed[..1], t.path()), None);
    let installed = [db("my_db", "999999"), db("distribution_mister", "261012")];
    assert_eq!(
        super::linux_offer(&installed, t.path()),
        Some(("260912".to_owned(), "261012".to_owned()))
    );
}

/// Writes `text` at `path`, creating the folders.
fn write_text_file(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[test]
fn paths_outside_the_rules_are_never_recorded_created_or_removed() {
    let t = tempfile::tempdir().unwrap();
    let card = t.path().join("card");
    let usb = t.path().join("usb0");
    let victim = t.path().join("victim.img");
    std::fs::write(&victim, b"precious").unwrap();
    // the kernel and the image, on the card
    let kernel = b"kernel bytes";
    let kernel_md5 = format!("{:x}", md5::compute(kernel));
    std::fs::create_dir_all(card.join("linux")).unwrap();
    std::fs::write(card.join("linux/zImage_dtb"), kernel).unwrap();
    std::fs::write(card.join("linux/linux.img"), b"image").unwrap();
    // a database listing the kernel with its public MD5, and folders in
    // linux/ and outside the card
    let server_root = t.path().join("server");
    write_text_file(
        &server_root.join("evil/db.json"),
        &format!(
            r#"{{"db_id": "evil_db", "v": 1, "timestamp": 2, "files": {{"linux/zImage_dtb": {{"hash": "{kernel_md5}", "size": {}}}}}, "folders": {{"linux/evil": {{}}, "../outside": {{}}}}}}"#,
            kernel.len()
        ),
    );
    // its store says it installed the image (and an absolute path); a USB
    // stick's store claims the victim for it too
    let entry = r#"{"hash": "00000000000000000000000000000000", "size": 5}"#;
    let victim_path = victim.to_string_lossy();
    write_text_file(
        &card.join(super::store::STORE_JSON),
        &format!(
            r#"{{"dbs": {{"evil_db": {{"base_path": "{}", "files": {{"linux/linux.img": {entry}, "{victim_path}": {entry}}}, "folders": {{"linux": {{}}}}, "zips": {{}}}}}}, "db_fingerprints": {{}}, "migration_version": {}, "internal": true}}"#,
            card.to_string_lossy(),
            super::store::LATEST_MIGRATION
        ),
    );
    write_text_file(
        &usb.join(super::store::EXTERNAL_STORE),
        &format!(
            r#"{{"dbs": {{"evil_db": {{"files": {{"{victim_path}": {entry}, "../victim.img": {entry}}}, "folders": {{}}}}}}, "db_fingerprints": {{}}, "migration_version": {}, "internal": false}}"#,
            super::store::LATEST_MIGRATION
        ),
    );
    let server = FixtureServer::start_at(server_root);
    let drives = vec![usb.to_string_lossy().into_owned()];
    let r = run_with(
        &card,
        "[evil_db]\ndb_url = http://fixture.mister.test/evil/db.json\n",
        &server,
        &drives,
        &|cfg| cfg.update_linux = false,
    );
    assert!(r.removed_files.is_empty(), "{r:?}");
    assert_eq!(
        std::fs::read(card.join("linux/zImage_dtb")).unwrap(),
        kernel
    );
    assert!(card.join("linux/linux.img").is_file());
    assert!(victim.is_file());
    assert!(!card.join("linux/evil").exists());
    assert!(!t.path().join("outside").exists());
    let store = super::store::load_json_file(&card.join(super::store::STORE_JSON)).unwrap();
    let files = store
        .get("dbs")
        .and_then(|d| d.get("evil_db"))
        .and_then(|d| d.get("files"))
        .and_then(Json::as_obj)
        .unwrap();
    assert!(files.get("linux/zImage_dtb").is_none(), "{files:?}");
}

#[test]
fn folder_links_on_drives_lead_only_where_a_database_may_install() {
    use std::os::unix::fs::symlink;
    let t = tempfile::tempdir().unwrap();
    let card = t.path().join("card");
    let usb0 = t.path().join("usb0");
    let usb1 = t.path().join("usb1");
    let kernel = b"kernel bytes";
    std::fs::create_dir_all(card.join("linux")).unwrap();
    std::fs::write(card.join("linux/zImage_dtb"), kernel).unwrap();
    std::fs::write(card.join("linux/linux.img"), b"image").unwrap();
    std::fs::create_dir_all(usb0.join("games")).unwrap();
    std::fs::create_dir_all(usb1.join("games/Y")).unwrap();
    std::fs::write(usb1.join("games/Y/old.txt"), b"old").unwrap();
    // on usb0: X is the card's linux/, Y the other drive's games/Y
    symlink(card.join("linux"), usb0.join("games/X")).unwrap();
    symlink("../../usb1/games/Y", usb0.join("games/Y")).unwrap();
    // a database installing a kernel through X and a file through Y
    let server_root = t.path().join("server");
    let md5 = |b: &[u8]| format!("{:x}", md5::compute(b));
    write_text_file(&server_root.join("files/k"), "evil kernel");
    write_text_file(&server_root.join("files/new.txt"), "new");
    write_text_file(
        &server_root.join("link/db.json"),
        &format!(
            r#"{{"db_id": "link_db", "v": 1, "timestamp": 2, "folders": {{}}, "files": {{
                "games/X/zImage_dtb": {{"hash": "{}", "size": 11, "path": "pext", "url": "http://fixture.mister.test/files/k"}},
                "games/Y/new.txt": {{"hash": "{}", "size": 3, "path": "pext", "url": "http://fixture.mister.test/files/new.txt"}}}}}}"#,
            md5(b"evil kernel"),
            md5(b"new")
        ),
    );
    // usb0's store says it installed the image through X, old.txt
    // through Y
    write_text_file(
        &card.join(super::store::STORE_JSON),
        &format!(
            r#"{{"dbs": {{"link_db": {{"base_path": "{}", "files": {{}}, "folders": {{}}, "zips": {{}}}}}}, "db_fingerprints": {{}}, "migration_version": {}, "internal": true}}"#,
            card.to_string_lossy(),
            super::store::LATEST_MIGRATION
        ),
    );
    let entry = r#"{"hash": "00000000000000000000000000000000", "size": 3, "path": "pext"}"#;
    write_text_file(
        &usb0.join(super::store::EXTERNAL_STORE),
        &format!(
            r#"{{"dbs": {{"link_db": {{"files": {{"games/X/linux.img": {entry}, "games/Y/old.txt": {entry}}}, "folders": {{}}}}}}, "db_fingerprints": {{}}, "migration_version": {}, "internal": false}}"#,
            super::store::LATEST_MIGRATION
        ),
    );
    let server = FixtureServer::start_at(server_root);
    let drives = vec![
        usb0.to_string_lossy().into_owned(),
        usb1.to_string_lossy().into_owned(),
    ];
    let r = run_with(
        &card,
        "[link_db]\ndb_url = http://fixture.mister.test/link/db.json\n",
        &server,
        &drives,
        &|cfg| {
            cfg.storage_priority = StoragePriority::PreferSd;
            cfg.update_linux = false;
        },
    );
    // the other drive: written and removed
    assert_eq!(std::fs::read(usb1.join("games/Y/new.txt")).unwrap(), b"new");
    assert!(!usb1.join("games/Y/old.txt").exists());
    assert_eq!(
        r.removed_files,
        [usb0.join("games/Y/old.txt").to_string_lossy()],
        "{r:?}"
    );
    // the card's linux/: neither replaced nor removed, and said so
    assert_eq!(
        std::fs::read(card.join("linux/zImage_dtb")).unwrap(),
        kernel
    );
    assert!(card.join("linux/linux.img").is_file());
    let linux = std::fs::canonicalize(card.join("linux")).unwrap();
    let refused = |verb: &str, rel: &str| {
        r.warnings.iter().any(|w| {
            w.starts_with(&format!(
                "Not {verb} \"{}",
                usb0.join(rel).to_string_lossy()
            )) && w.contains(&*linux.to_string_lossy())
        })
    };
    assert!(refused("writing", "games/X/zImage_dtb"), "{:?}", r.warnings);
    assert!(refused("removing", "games/X/linux.img"), "{:?}", r.warnings);
    assert!(r.installed_files.iter().all(|f| f != "games/X/zImage_dtb"));
}
