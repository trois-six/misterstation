use super::*;
use crate::app::mister::system::update::fetch::tests::MemFetcher;

const NES: &str = r#"<system>
	<name>nes</name>
	<fullname>Nintendo Entertainment System</fullname>
	<path>/media/fat/games/NES</path>
	<extension>.nes .NES</extension>
	<command>mister</command>
	<platform>nes</platform>
	<theme>nes</theme>
	<mister rbf="_Console/NES" folder="NES">
		<slot ext=".nes" type="f" index="1" delay="2"/>
	</mister>
</system>
"#;

/// A catalogue of revision `revision` needing MiSTerStation `min`, with
/// NES and the systems named `more` (SNES-like).
fn catalogue_text(revision: u32, min: &str, more: &[&str]) -> String {
    let mut systems = NES.to_owned();
    for name in more {
        systems.push_str(
            &NES.replace("<name>nes</name>", &format!("<name>{name}</name>"))
                .replace("games/NES", &format!("games/{name}"))
                .replace(r#"folder="NES""#, &format!(r#"folder="{name}""#)),
        );
    }
    format!(
        "<?xml version=\"1.0\"?>\n<systemList catalogue-format=\"1\" catalogue-revision=\"{revision}\" min-misterstation=\"{min}\">\n{systems}</systemList>\n"
    )
}

fn sha_line(data: &[u8], name: &str) -> String {
    format!("{}  {name}\n", sha256_hex(data))
}

/// The catalogue in use: revision `revision` with NES and SNES.
fn in_use(revision: Option<u32>) -> InUse {
    InUse {
        choice: Choice {
            path: String::new(),
            source: Source::BuiltIn,
            revision,
            refused: None,
        },
        names: vec!["nes".into(), "snes".into()],
    }
}

#[test]
fn catalogue_names_give_their_revision() {
    assert_eq!(name_revision("mister-catalogue-12.cfg"), Some(12));
    assert_eq!(name_revision("MISTER-CATALOGUE-3.CFG"), Some(3));
    for bad in [
        "mister-catalogue-.cfg",
        "mister-catalogue-0.cfg",
        "mister-catalogue-1.cfg.sha256",
        "mister-catalogue-1a.cfg",
        "mister-catalogue--1.cfg",
        "es_systems.cfg",
    ] {
        assert_eq!(name_revision(bad), None, "{bad}");
    }
}

#[test]
fn a_valid_newer_catalogue_is_a_candidate() {
    let text = catalogue_text(2, "0.1.0", &["sms"]);
    let c = candidate(
        text.clone().into_bytes(),
        &sha_line(text.as_bytes(), "x"),
        2,
        &in_use(Some(1)),
        "0.1.0",
    )
    .unwrap();
    assert_eq!(c.header.revision, 2);
    assert_eq!(c.systems, 2);
    assert_eq!(c.added, ["sms"]);
    assert_eq!(c.removed, ["snes"]);
    assert_eq!(c.data, text.as_bytes());
}

#[test]
fn a_candidate_is_refused_before_anything_is_written() {
    let text = catalogue_text(2, "0.1.0", &[]);
    let data = text.as_bytes();
    let sum = sha_line(data, "x");
    let check = |data: &[u8], sum: &str, name: u32, used: Option<u32>, program: &str| {
        candidate(data.to_vec(), sum, name, &in_use(used), program).unwrap_err()
    };
    // integrity
    assert!(matches!(
        check(data, "nothing", 2, Some(1), "0.1.0"),
        CatalogueError::Checksum(_)
    ));
    let mut corrupt = data.to_vec();
    corrupt[100] ^= 1;
    assert!(matches!(
        check(&corrupt, &sum, 2, Some(1), "0.1.0"),
        CatalogueError::Checksum(_)
    ));
    // its name and its content disagree
    assert!(matches!(
        check(data, &sum, 3, Some(1), "0.1.0"),
        CatalogueError::Invalid(_)
    ));
    // not newer
    assert_eq!(
        check(data, &sum, 2, Some(2), "0.1.0"),
        CatalogueError::NotNewer {
            revision: 2,
            in_use: 2
        }
    );
    // a newer MiSTerStation needed
    let newer = catalogue_text(2, "0.9.0", &[]);
    assert_eq!(
        check(
            newer.as_bytes(),
            &sha_line(newer.as_bytes(), "x"),
            2,
            Some(1),
            "0.1.0"
        ),
        CatalogueError::Unusable(Unusable::Version("0.9.0".into()))
    );
    // another format
    let format2 = text.replace("catalogue-format=\"1\"", "catalogue-format=\"2\"");
    assert_eq!(
        check(
            format2.as_bytes(),
            &sha_line(format2.as_bytes(), "x"),
            2,
            Some(1),
            "0.1.0"
        ),
        CatalogueError::Unusable(Unusable::Format(2))
    );
    // a broken system, an es_systems.cfg without catalogue attributes
    let broken = text.replace("index=\"1\"", "index=\"42\"");
    assert!(matches!(
        check(broken.as_bytes(), &sha_line(broken.as_bytes(), "x"), 2, Some(1), "0.1.0"),
        CatalogueError::Invalid(e) if e.contains("slot index 42")
    ));
    let plain = format!("<systemList>{NES}</systemList>");
    assert!(matches!(
        check(plain.as_bytes(), &sha_line(plain.as_bytes(), "x"), 2, None, "0.1.0"),
        CatalogueError::Invalid(e) if e.contains("not a catalogue")
    ));
}

/// GitHub's latest release: its assets, other files around.
fn release_json(tag: &str, assets: &[&str]) -> String {
    let assets: Vec<String> = assets
        .iter()
        .map(|n| {
            format!(
                r#"{{"name": "{n}", "size": 1, "browser_download_url": "https://github.com/o/r/releases/download/{tag}/{n}"}}"#
            )
        })
        .collect();
    format!(
        r#"{{"tag_name": "{tag}", "draft": false, "assets": [{}]}}"#,
        assets.join(", ")
    )
}

#[test]
fn the_release_s_highest_catalogue_with_its_checksum_is_picked() {
    let json = release_json(
        "v0.2.0",
        &[
            "misterstation-mister-v0.2.0.tar.gz",
            "mister-catalogue-2.cfg",
            "mister-catalogue-2.cfg.sha256",
            "mister-catalogue-3.cfg",
            "mister-catalogue-3.cfg.sha256",
            // no checksum: never picked
            "mister-catalogue-4.cfg",
        ],
    );
    let a = latest_asset(json.as_bytes()).unwrap().unwrap();
    assert_eq!(a.tag, "v0.2.0");
    assert_eq!(a.revision, 3);
    assert!(a.url.ends_with("/v0.2.0/mister-catalogue-3.cfg"));
    assert!(a.checksum_url.ends_with("/mister-catalogue-3.cfg.sha256"));
    assert_eq!(
        latest_asset(release_json("v0.1.0", &["x.tar.gz"]).as_bytes()).unwrap(),
        None
    );
    assert_eq!(latest_asset(br#"{"tag_name": "v1"}"#).unwrap(), None);
    assert!(latest_asset(b"<html>").is_err());
    assert!(latest_asset(b"{}").is_err());
}

const RELEASES: &str = "https://api.github.com/repos/o/r/releases/latest";

fn server(revision: u32, text: &str) -> MemFetcher {
    let f = MemFetcher::default();
    let name = format!("mister-catalogue-{revision}.cfg");
    f.add(
        RELEASES,
        release_json("v0.2.0", &[&name, &format!("{name}.sha256")]).as_bytes(),
    );
    let base = "https://github.com/o/r/releases/download/v0.2.0";
    f.add(&format!("{base}/{name}"), text.as_bytes());
    f.add(
        &format!("{base}/{name}.sha256"),
        sha_line(text.as_bytes(), &name).as_bytes(),
    );
    f
}

#[test]
fn a_newer_catalogue_is_downloaded_and_checked() {
    let f = server(2, &catalogue_text(2, "0.1.0", &["snes"]));
    let cancel = AtomicBool::new(false);
    let Checked::Available(c) =
        check_release(&f, RELEASES, &in_use(Some(1)), "0.1.0", &cancel).unwrap()
    else {
        panic!("no catalogue")
    };
    assert_eq!(c.header.revision, 2);
    assert!(c.added.is_empty() && c.removed.is_empty());
    assert_eq!(f.requests.lock().unwrap().len(), 3);
}

#[test]
fn an_older_or_equal_catalogue_is_not_downloaded() {
    let f = server(2, &catalogue_text(2, "0.1.0", &[]));
    let cancel = AtomicBool::new(false);
    assert_eq!(
        check_release(&f, RELEASES, &in_use(Some(2)), "0.1.0", &cancel).unwrap(),
        Checked::UpToDate(2)
    );
    // only the release's description was asked
    assert_eq!(*f.requests.lock().unwrap(), [RELEASES]);
}

#[test]
fn a_release_without_a_catalogue_says_so() {
    let f = MemFetcher::default();
    f.add(RELEASES, release_json("v0.1.0", &["a.tar.gz"]).as_bytes());
    let cancel = AtomicBool::new(false);
    assert_eq!(
        check_release(&f, RELEASES, &in_use(Some(1)), "0.1.0", &cancel).unwrap_err(),
        CatalogueError::NotInRelease("v0.1.0".into())
    );
    // the server is not there
    let none = MemFetcher::default();
    assert!(matches!(
        check_release(&none, RELEASES, &in_use(Some(1)), "0.1.0", &cancel).unwrap_err(),
        CatalogueError::Fetch(_)
    ));
}

#[test]
fn without_network_or_clock_nothing_is_asked() {
    struct Never;
    impl Fetcher for Never {
        fn open(&self, url: &str) -> io::Result<Box<dyn Read + '_>> {
            panic!("fetched {url}")
        }
    }
    let cancel = AtomicBool::new(false);
    let used = in_use(Some(1));
    assert_eq!(
        check_online(&Never, RELEASES, false, &|| true, &used, "0.1.0", &cancel).unwrap_err(),
        CatalogueError::NoNetwork
    );
    assert_eq!(
        check_online(&Never, RELEASES, true, &|| false, &used, "0.1.0", &cancel).unwrap_err(),
        CatalogueError::Clock
    );
}

/// `MISTERSTATION_RELEASES_URL` pointing at a file: the release and its
/// assets read from the card, no clock needed.
#[test]
fn a_release_described_in_a_file_is_read_without_the_clock() {
    let t = tempfile::tempdir().unwrap();
    let text = catalogue_text(5, "0.1.0", &[]);
    let name = "mister-catalogue-5.cfg";
    std::fs::write(t.path().join(name), &text).unwrap();
    std::fs::write(
        t.path().join(format!("{name}.sha256")),
        sha_line(text.as_bytes(), name),
    )
    .unwrap();
    let url = |n: &str| format!("file://{}", t.path().join(n).display());
    let json = format!(
        r#"{{"tag_name": "v9", "assets": [{{"name": "{name}", "browser_download_url": "{}"}}, {{"name": "{name}.sha256", "browser_download_url": "{}"}}]}}"#,
        url(name),
        url(&format!("{name}.sha256"))
    );
    std::fs::write(t.path().join("latest.json"), json).unwrap();
    let fetcher = super::super::fetch::NetFetcher::new(60, "").unwrap();
    let cancel = AtomicBool::new(false);
    let got = check_online(
        &fetcher,
        &url("latest.json"),
        true,
        &|| panic!("the clock is not needed"),
        &in_use(Some(1)),
        "0.1.0",
        &cancel,
    )
    .unwrap();
    assert!(matches!(got, Checked::Available(c) if c.header.revision == 5));
}

fn roots(t: &Path) -> Roots {
    let roots = Roots::under(t);
    std::fs::create_dir_all(roots.proc_dir.join("self")).unwrap();
    std::fs::write(roots.proc_dir.join("self/mounts"), "").unwrap();
    roots
}

#[test]
fn the_offline_folder_s_highest_catalogue_is_found_and_read() {
    let t = tempfile::tempdir().unwrap();
    let roots = roots(t.path());
    assert!(catalogue_files(&roots).is_empty());
    let folder = roots.media_fat.join(local::FOLDER);
    std::fs::create_dir_all(&folder).unwrap();
    for (r, name) in [
        (2, "mister-catalogue-2.cfg"),
        (10, "MISTER-CATALOGUE-10.CFG"),
    ] {
        let text = catalogue_text(r, "0.1.0", &[]);
        std::fs::write(folder.join(name), &text).unwrap();
        std::fs::write(
            folder.join(format!("{name}.sha256")),
            sha_line(text.as_bytes(), name),
        )
        .unwrap();
    }
    std::fs::write(folder.join("notes.txt"), "x").unwrap();
    let found = catalogue_files(&roots);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].revision, 10);
    assert_eq!(found[0].kind, StorageKind::Sd);
    let c = read_file(&found[0].path, &in_use(Some(1)), "0.1.0").unwrap();
    assert_eq!(c.header.revision, 10);
    // the checksum is required
    std::fs::remove_file(folder.join("MISTER-CATALOGUE-10.CFG.sha256")).unwrap();
    assert!(matches!(
        read_file(&found[0].path, &in_use(Some(1)), "0.1.0").unwrap_err(),
        CatalogueError::Checksum(e) if e.contains(".sha256")
    ));
    assert!(matches!(
        read_file(&folder.join("notes.txt"), &in_use(Some(1)), "0.1.0").unwrap_err(),
        CatalogueError::Fetch(_)
    ));
}

#[test]
fn install_keeps_the_previous_catalogue_for_a_rollback() {
    let t = tempfile::tempdir().unwrap();
    let home = t.path();
    let installed = catalogue::installed_path(home);
    let previous = catalogue::previous_path(home);
    let r2 = catalogue_text(2, "0.1.0", &[]);
    let r3 = catalogue_text(3, "0.1.0", &[]);
    install(home, r2.as_bytes()).unwrap();
    assert_eq!(std::fs::read_to_string(&installed).unwrap(), r2);
    assert!(!previous.exists());
    install(home, r3.as_bytes()).unwrap();
    assert_eq!(std::fs::read_to_string(&installed).unwrap(), r3);
    assert_eq!(std::fs::read_to_string(&previous).unwrap(), r2);
    // only the two files (no staged or temporary file left)
    assert_eq!(
        std::fs::read_dir(installed.parent().unwrap())
            .unwrap()
            .count(),
        2
    );
    // back to revision 2, revision 3 kept as the previous one
    assert_eq!(restore_previous(home, "0.1.0").unwrap().revision, 2);
    assert_eq!(std::fs::read_to_string(&installed).unwrap(), r2);
    assert_eq!(std::fs::read_to_string(&previous).unwrap(), r3);
    // the built-in one: the installed one becomes the previous one
    use_builtin(home).unwrap();
    assert!(!installed.exists());
    assert_eq!(std::fs::read_to_string(&previous).unwrap(), r2);
    assert_eq!(restore_previous(home, "0.1.0").unwrap().revision, 2);
    assert!(installed.exists() && !previous.exists());
    assert!(restore_previous(home, "0.1.0").is_err());
}

#[test]
fn an_unusable_previous_catalogue_is_not_restored() {
    let t = tempfile::tempdir().unwrap();
    let home = t.path();
    install(home, catalogue_text(2, "0.9.0", &[]).as_bytes()).unwrap();
    install(home, catalogue_text(3, "0.1.0", &[]).as_bytes()).unwrap();
    assert_eq!(
        restore_previous(home, "0.1.0").unwrap_err(),
        CatalogueError::Unusable(Unusable::Version("0.9.0".into()))
    );
    // nothing moved
    let header = catalogue::read_header(&catalogue::installed_path(home))
        .unwrap()
        .unwrap();
    assert_eq!(header.revision, 3);
}

#[test]
fn the_state_tells_what_is_used_and_what_a_reload_changes() {
    let t = tempfile::tempdir().unwrap();
    let home = t.path();
    let es = home.join("es_systems.cfg");
    std::fs::write(&es, catalogue_text(1, "0.1.0", &[])).unwrap();
    let es = es.to_string_lossy().into_owned();
    let loaded = catalogue::choose(home, &es, "0.1.0", false);
    let s = State::read(home, &es, "0.1.0", Some(loaded.clone()));
    assert_eq!(
        (s.in_use.source, s.in_use.revision),
        (Source::BuiltIn, Some(1))
    );
    assert_eq!(s.builtin, Some(1));
    assert_eq!((s.installed.clone(), s.previous.clone()), (None, None));
    assert!(!s.reload_pending());
    install(home, catalogue_text(2, "0.1.0", &[]).as_bytes()).unwrap();
    let s = State::read(home, &es, "0.1.0", Some(loaded));
    assert_eq!(
        (s.in_use.source, s.in_use.revision),
        (Source::Installed, Some(2))
    );
    assert!(s.reload_pending());
    assert_eq!(s.installed.unwrap().unwrap().revision, 2);
    // the in-use names come from the file the systems load
    let used = InUse::read(home, &es, "0.1.0");
    assert_eq!(
        (used.revision(), used.names.as_slice()),
        (2, &["nes".to_owned()][..])
    );
}
