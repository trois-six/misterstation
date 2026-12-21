use super::*;
use crate::core::utils::pugixml::XmlDocument;
use crate::core::utils::zip::test_zip::{Member, build};

fn spec(xml: &str) -> MisterSpec {
    let mut doc = XmlDocument::new();
    assert!(doc.load_string(xml).ok());
    MisterSpec::from_system_node(doc.document_element().unwrap())
        .unwrap()
        .unwrap()
}

fn sms() -> MisterSpec {
    spec(
        r#"<system><name>mastersystem</name>
           <mister rbf="_Console/SMS" folder="SMS">
             <slot ext=".sms" type="f" index="1" delay="1"/>
             <slot ext=".gg" type="f" index="2" delay="1" setname="GameGear"/>
           </mister></system>"#,
    )
}

/// Writes the zip `bytes` as `name` in a new folder.
fn zip_file(dir: &tempfile::TempDir, name: &str, bytes: &[u8]) -> String {
    let path = dir.path().join(name);
    std::fs::write(&path, bytes).unwrap();
    path.to_str().unwrap().to_owned()
}

/// The offset of the central directory record of the member `name`.
fn central_record(bytes: &[u8], name: &str) -> usize {
    let needle = name.as_bytes();
    (0..bytes.len() - needle.len())
        .rev()
        .find(|&i| {
            bytes[i..].starts_with(&[0x50, 0x4b, 0x01, 0x02])
                && bytes.get(i + 46..).is_some_and(|b| b.starts_with(needle))
        })
        .unwrap()
}

#[test]
fn which_systems_look_into_their_zips() {
    assert!(applies_to(&sms(), true));
    // a system that does not list zips: no
    assert!(!applies_to(&sms(), false));
    // a CD system: its zips are unpacked
    let psx = spec(
        r#"<system><name>psx</name><mister rbf="_Console/PSX">
           <slot ext=".cue .chd" type="s" index="1"/></mister></system>"#,
    );
    assert!(!applies_to(&psx, true));
    // a core loading the zip itself
    let whole = spec(
        r#"<system><name>x</name><mister rbf="_Computer/X">
           <slot ext=".zip" type="f" index="1"/></mister></system>"#,
    );
    assert!(!applies_to(&whole, true));
    // a core loaded directly (arcade)
    let direct = spec(r#"<system><name>arcade</name><mister mode="direct"/></system>"#);
    assert!(!applies_to(&direct, true));
    // the Neo Geo: the zips its catalogue does not name
    let neogeo = spec(
        r#"<system><name>neogeo</name><mister rbf="_Console/NeoGeo">
           <slot ext=".neo" type="f" index="1" romsets="1"/></mister></system>"#,
    );
    assert!(applies_to(&neogeo, false));
}

#[test]
fn split_member_follows_main() {
    assert_eq!(
        split_member("/g/SMS/Pack.zip/Sub/Game.sms"),
        Some(("/g/SMS/Pack.zip", "Sub/Game.sms"))
    );
    assert_eq!(
        split_member("/g/SMS/Pack.ZIP/Game.sms"),
        Some(("/g/SMS/Pack.ZIP", "Game.sms"))
    );
    assert_eq!(split_member("/g/SMS/Pack.zip"), None);
    assert_eq!(split_member("/g/SMS/Pack.zip/"), None);
    assert_eq!(split_member("/g/SMS/Game.sms"), None);
    // Main splits at the first ".zip": not followed by a folder separator
    assert_eq!(split_member("/g/SMS/My.Zip.Games/Game.sms"), None);
}

#[test]
fn several_games_are_listed_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let zip = zip_file(
        &dir,
        "Pack.zip",
        &build(&[
            Member::file("Alex Kidd.sms", b"a"),
            Member::file("readme.txt", b"r"),
            Member::stored("Hand/Columns.GG", b"c"),
            Member::file("Hand/", b""),
            Member::file("Deep/1/2/3/Game.sms", b"d"),
        ]),
    );
    let got = games(&sms(), &zip, 3).unwrap();
    assert_eq!(got.games, ["Alex Kidd.sms", "Hand/Columns.GG"]);
    assert_eq!(
        got.skipped,
        [Skipped {
            name: "Deep/1/2/3/Game.sms".to_owned(),
            reason: "folder past the maximum depth"
        }]
    );
    assert_eq!(games(&sms(), &zip, 4).unwrap().games.len(), 3);
}

#[test]
fn members_main_cannot_open_are_skipped_alone() {
    let dir = tempfile::tempdir().unwrap();
    let long = format!("{}.sms", "x".repeat(MAX_MEMBER_NAME));
    let mut bytes = build(&[
        Member::file("Good.sms", b"g"),
        Member::file("Inner.zip/Game.sms", b"n"),
        Member::file("../Up.sms", b"u"),
        Member::file("a//b.sms", b"e"),
        Member::file("C:Drive.sms", b"c"),
        Member::file(" Space.sms", b"s"),
        Member::file("Ctrl\u{1}.sms", b"t"),
        Member::file(&long, b"l"),
        Member::file("Link.sms", b"k").mode(0o120_777),
        Member::file("Secret.sms", b"z"),
        Member::file("Method.sms", b"m"),
        Member::file("Bad\u{e9}.sms", b"b"),
    ]);
    // encrypted, then a compression method Main does not read, then a
    // name that is not UTF-8 (Latin-1 é)
    let at = central_record(&bytes, "Secret.sms");
    bytes[at + 8] |= 1;
    let at = central_record(&bytes, "Method.sms");
    bytes[at + 10] = 12;
    let at = central_record(&bytes, "Bad\u{e9}.sms");
    bytes[at + 46 + 3] = 0xe9;
    bytes[at + 46 + 4] = b'x';
    let zip = zip_file(&dir, "Pack.zip", &bytes);
    let got = games(&sms(), &zip, MAX_DEPTH).unwrap();
    assert_eq!(got.games, ["Good.sms"]);
    let reasons: Vec<&str> = got.skipped.iter().map(|s| s.reason).collect();
    assert_eq!(
        reasons,
        [
            "nested archive",
            "traversal or empty path segment",
            "traversal or empty path segment",
            "backslash or colon in the name",
            "leading or trailing whitespace in the name",
            "control character in the name",
            "member name over 260 bytes",
            "symbolic link",
            "encrypted entry",
            "unsupported compression method",
            "unsupported legacy ZIP filename encoding",
        ]
    );
    // a control character is escaped in the log's name
    assert_eq!(got.skipped[5].name, "Ctrl\\u{1}.sms");
}

#[test]
fn ambiguous_paths_skip_the_whole_group() {
    let dir = tempfile::tempdir().unwrap();
    let zip = zip_file(
        &dir,
        "Pack.zip",
        &build(&[
            Member::file("Game.sms", b"1"),
            Member::file("GAME.SMS", b"2"),
            Member::file("Other.sms", b"3"),
            Member::file("Dir.sms", b"4"),
            Member::file("dir.sms/Inner.sms", b"5"),
            Member::file("Last.sms", b"6"),
        ]),
    );
    let got = games(&sms(), &zip, MAX_DEPTH).unwrap();
    assert_eq!(got.games, ["Other.sms", "dir.sms/Inner.sms", "Last.sms"]);
    assert_eq!(got.skipped.len(), 3);
    assert!(
        got.skipped
            .iter()
            .all(|s| s.reason == "duplicate or case-ambiguous member path")
    );
}

#[test]
fn a_broken_archive_is_refused_whole() {
    let dir = tempfile::tempdir().unwrap();
    let good = build(&[Member::file("A.sms", b"a"), Member::file("B.sms", b"b")]);
    // truncated: no end record
    let zip = zip_file(&dir, "Cut.zip", &good[..good.len() / 2]);
    assert!(games(&sms(), &zip, MAX_DEPTH).is_err());
    // a member whose data lies past the end
    let mut bytes = good.clone();
    let at = central_record(&bytes, "B.sms");
    bytes[at + 42..at + 46].copy_from_slice(&0x00ff_ffffu32.to_le_bytes());
    let zip = zip_file(&dir, "Far.zip", &bytes);
    assert!(
        games(&sms(), &zip, MAX_DEPTH)
            .unwrap_err()
            .contains("does not fit")
    );
    // a masked local header
    let mut bytes = good.clone();
    let at = central_record(&bytes, "A.sms");
    bytes[at + 9] |= 0x20;
    let zip = zip_file(&dir, "Masked.zip", &bytes);
    assert!(
        games(&sms(), &zip, MAX_DEPTH)
            .unwrap_err()
            .contains("masked")
    );
    // Main would split the path at an earlier ".zip"
    std::fs::create_dir(dir.path().join("Old.zip.d")).unwrap();
    let zip = zip_file(&dir, "Old.zip.d/Pack.zip", &good);
    assert!(games(&sms(), &zip, MAX_DEPTH).is_err());
    // not there
    assert!(games(&sms(), &format!("{}/None.zip", dir.path().display()), 1).is_err());
}

#[test]
fn too_many_members_are_refused_before_reading_them() {
    let bytes = build(&[Member::file("A.sms", b"a"), Member::file("B.sms", b"b")]);
    let open = |entries, central_directory| {
        Archive::open_with_limits(
            std::io::Cursor::new(bytes.clone()),
            OPTIONS,
            Limits {
                central_directory,
                entries,
            },
        )
    };
    assert!(open(2, 1024).is_ok());
    assert!(open(1, 1024).is_err());
    assert!(open(2, 16).is_err());
}

#[test]
fn a_member_is_checked_before_a_launch() {
    let dir = tempfile::tempdir().unwrap();
    let mut bytes = build(&[
        Member::file("Sub/Game.sms", b"g"),
        Member::file("Secret.sms", b"s"),
    ]);
    let at = central_record(&bytes, "Secret.sms");
    bytes[at + 8] |= 1;
    let zip = zip_file(&dir, "Pack.zip", &bytes);
    assert_eq!(check_member(&zip, "Sub/Game.sms"), Ok(()));
    // Main ignores ASCII case
    assert_eq!(check_member(&zip, "sub/GAME.sms"), Ok(()));
    assert_eq!(
        check_member(&zip, "Gone.sms"),
        Err("not in the archive".to_owned())
    );
    assert_eq!(
        check_member(&zip, "Secret.sms"),
        Err("encrypted entry".to_owned())
    );
}
