//! Tests of `ua_catalog.rs`, on Update_All's files of the release
//! `UpdateAll_2026-12-10_22.45.44` (commit 69ac49d5), saved in
//! `tests/fixtures/mister-system/update-all/` (GPL-3.0, test data only).

use super::*;
use crate::app::mister::system::update::catalog::{Catalog, Origin};

const TAG: &str = "UpdateAll_2026-12-10_22.45.44";

fn fixture(name: &str) -> String {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/mister-system/update-all")
        .join(TAG);
    std::fs::read_to_string(dir.join(name)).unwrap()
}

fn release() -> UaCatalog {
    parse(&fixture(DATABASES_PY), &fixture(MODEL_PY)).unwrap()
}

fn find<'a>(c: &'a UaCatalog, id: &str) -> Option<&'a CatalogDb> {
    c.dbs.iter().find(|d| d.section == id)
}

/// The built-in list is this release's, read by the parser (with
/// `MISTERSTATION_REGENERATE_CATALOG=1`, the file is written again).
#[test]
fn the_builtin_list_is_the_release_s() {
    let builtin = Catalog::builtin();
    let expected = builtin.updated(
        release(),
        Origin::Release {
            tag: TAG.into(),
            published: Some("2026-12-10T22:45:47Z".into()),
            at: None,
        },
    );
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/app/mister/system/update/catalog_builtin.json");
    if std::env::var_os("MISTERSTATION_REGENERATE_CATALOG").is_some() {
        std::fs::write(&path, expected.to_json()).unwrap();
    }
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        expected.to_json(),
        "run MISTERSTATION_REGENERATE_CATALOG=1 cargo test --lib ua_catalog"
    );
}

#[test]
fn the_release_s_databases_are_offered_in_its_groups() {
    let c = release();
    let groups: Vec<&str> = c.dbs.iter().fold(Vec::new(), |mut g, d| {
        if !g.contains(&d.group.as_ref()) {
            g.push(&d.group);
        }
        g
    });
    assert_eq!(groups, ["Other Cores", "Tools & Scripts", "Extra Content"]);
    // JTCORES, on the main menu, heads the group after it
    let jt = &c.dbs[0];
    assert_eq!(
        (
            jt.section.as_ref(),
            jt.title.as_ref(),
            jt.description.as_ref()
        ),
        ("jtcores", "JTCORES for MiSTer", "Cores by Jotego Team")
    );
    assert_eq!(
        jt.db_url,
        "https://raw.githubusercontent.com/jotego/jtcores_mister/main/jtbindb.json.zip"
    );
    let coin = find(&c, "Coin-OpCollection/Distribution-MiSTerFPGA").unwrap();
    assert_eq!(coin.description, "Arcades by CoC");
    // new in this release: the hybrid DS core, in Other Cores
    let nds = find(&c, "nds4mister").unwrap();
    assert_eq!(nds.group, "Other Cores");
    assert_eq!(nds.description, "Experimental Nintendo DS core");
    assert!(nds.requires.contains("games/NDS/"), "{}", nds.requires);
    assert!(!nds.requires.contains("Maintainer"));
    // removed from Update_All
    assert!(find(&c, "Dinierto/MiSTer-GBA-Borders").is_none());
    // Zaparoo Core: enabled with its section alone (its frontend, which
    // edits MiSTer.ini, is another setting)
    assert_eq!(
        find(&c, "ZaparooProject/Zaparoo_MiSTer").unwrap().group,
        "Tools & Scripts"
    );
    // an empty description: the entry's title
    let wp = find(&c, "anime0t4ku_wallpapers").unwrap();
    assert_eq!(wp.description, "Unrestricted Anime0t4ku 16:9 Wallpapers");
    assert_eq!(wp.group, "Extra Content");
    for d in &c.dbs {
        assert!(d.db_url.starts_with("https://"), "{}", d.db_url);
        assert!(!d.description.contains(['{', '}']), "{}", d.description);
    }
}

#[test]
fn what_needs_more_than_a_section_is_not_offered() {
    let c = release();
    for id in [
        // several URLs, chosen in Update_All's menus
        "distribution_mister",
        "names_txt",
        "arcade_names_txt",
        // no entry: Update_All's own
        "update_all_mister",
        // MiSTer.ini edits not reviewed (the frontends, the other
        // per-core Mains)
        "degauss",
        "MultiDatabases/physical-disc",
        "MultiDatabases/maldita-castilla",
        "MultiDatabases/sonic-mania",
        "MultiDatabases/duke3d",
        "MultiDatabases/mister-quake",
        "MultiDatabases/nblood",
        "MultiDatabases/3s-arm",
        "MultiDatabases/mister-dvd",
        // a filter for the screen shape
        "Ranny-Snice/Ranny-Snice-Wallpapers",
        // packs
        "ajgowans/manualsdb-3do",
        "chipster6502/artworkdb-snes",
        "chipster6502/artworkdb-snes-titles",
    ] {
        assert!(find(&c, id).is_none(), "{id} offered");
        let managed = c.managed.iter().any(|m| m == id)
            || c.managed_prefixes
                .iter()
                .any(|p| id.starts_with(p.as_str()));
        assert!(managed, "{id} not Update_All's");
    }
    assert_eq!(
        c.managed_prefixes,
        ["ajgowans/manualsdb-", "chipster6502/artworkdb-"]
    );
    assert!(
        !c.managed
            .iter()
            .any(|m| m.starts_with("ajgowans/manualsdb-"))
    );
}

/// The RetroAchievements cores: Update_All's `[RA_*] main=MiSTer_RA`, the
/// reviewed edit (`catalog::INI_EDITS`), so offered; written otherwise by
/// Update_All, not offered.
#[test]
fn a_reviewed_mister_ini_edit_is_offered() {
    let c = release();
    let ra = find(&c, "theypsilon/RetroAchievementsDB_MiSTer").unwrap();
    assert_eq!(ra.description, "Cores with achievement support");
    assert!(
        !c.managed
            .iter()
            .any(|m| m == "theypsilon/RetroAchievementsDB_MiSTer")
    );

    let dbs = fixture(DATABASES_PY);
    let model = fixture(MODEL_PY);
    let changed = model.replace(
        r#""target": {"RA_*": {"main": "MiSTer_RA"}}},
    {
        "type": "condition","#,
        r#""target": {"RA_*": {"main": "MiSTer_RA_Other"}}},
    {
        "type": "condition","#,
    );
    assert_ne!(changed, model);
    let c = parse(&dbs, &changed).unwrap();
    assert!(find(&c, "theypsilon/RetroAchievementsDB_MiSTer").is_none());
}

#[test]
fn what_a_database_needs_is_update_all_s_confirmation() {
    let c = release();
    let requires = |id: &str| find(&c, id).unwrap().requires.to_string();
    // `_try_toggle_with_user_dependency(var, title, lines)`
    assert!(requires("MultiDatabases/diablo").contains("DIABDAT.MPQ"));
    // an inline confirmation
    assert!(
        requires("MikeS11/YC_Builds-MiSTer").contains("modified VGA cable"),
        "{}",
        requires("MikeS11/YC_Builds-MiSTer")
    );
    // a function called with the variable: its literal text, hard wraps
    // joined
    let bios = requires("bios_db");
    assert!(
        bios.starts_with(
            "This database may contain links to copyrighted ROMs, potentially illegal in your region."
        ),
        "{bios}"
    );
    assert_eq!(requires("arcade_roms_db"), bios);
    // nothing asked
    assert_eq!(requires("llapi_folder"), "");
    // a question about another database (Zaparoo) is not this one's
    assert_eq!(requires("mrext/all"), "");
}

#[test]
fn renamed_and_removed_ids_are_former() {
    let c = release();
    let former = |id: &str| c.former.iter().find(|f| f.id == id);
    assert_eq!(
        former("atrac17/Coin-Op_Collection")
            .unwrap()
            .replaced_by
            .as_deref(),
        Some("Coin-OpCollection/Distribution-MiSTerFPGA")
    );
    assert_eq!(
        former("uberyoji_mister_boot_roms")
            .unwrap()
            .replaced_by
            .as_deref(),
        Some("uberyoji_mister_boot_roms_mgl")
    );
    for id in [
        "n64_dev",
        "misteraddons/reflexadapt",
        "RGarciaLago/Wallpaper_Collection",
        "mrext/tapto",
    ] {
        assert!(former(id).is_some_and(|f| f.replaced_by.is_none()), "{id}");
    }
    // still in AllDBs: never former
    assert!(former("degauss").is_none() && former("mrext/all").is_none());
}

#[test]
fn lines_are_joined_as_update_all_shows_them() {
    let l = |v: &[&str]| join_lines(&v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>());
    assert_eq!(
        l(&[
            "Needs a cable,",
            "a modified one.",
            " ",
            "Ready?",
            "Maintainer: x"
        ]),
        "Needs a cable, a modified one.\nReady?"
    );
    assert_eq!(l(&[" ", "a", "", "b"]), "a\nb");
    assert_eq!(
        l(&["Copy them to:", "games/NDS/", "It needs more."]),
        "Copy them to:\ngames/NDS/\nIt needs more."
    );
    assert_eq!(l(&[]), "");
}

#[test]
fn the_pyz_commit_is_read() {
    assert_eq!(
        pyz_commit("default_commit = 'ece63f8'\n").as_deref(),
        Some("ece63f8")
    );
    assert_eq!(pyz_commit("default_commit = 'x y'\n"), None);
    assert_eq!(pyz_commit("other = 'abc'\n"), None);
    assert_eq!(pyz_commit("(("), None);
}

/// One change to `databases.py`: the parse fails (the list in use is
/// then kept).
fn databases_fails(from: &str, to: &str) -> ParseError {
    let src = fixture(DATABASES_PY);
    assert!(src.contains(from), "{from}");
    parse(&src.replacen(from, to, 1), &fixture(MODEL_PY)).unwrap_err()
}

fn model_fails(from: &str, to: &str) -> ParseError {
    let src = fixture(MODEL_PY);
    assert!(src.contains(from), "{from}");
    parse(&fixture(DATABASES_PY), &src.replacen(from, to, 1)).unwrap_err()
}

#[test]
fn an_unknown_construct_fails() {
    let jt = "self.JTCORES = Database(db_id='jtcores', ";
    // another statement in AllDBs.__init__
    let e = databases_fails("        # JT\n", "        if True:\n            pass\n");
    assert_eq!(e.file, DATABASES_PY);
    assert!(e.message.contains("not a database attribute"), "{e}");
    // positional arguments, another keyword, a computed URL
    for to in [
        "self.JTCORES = Database('jtcores', ",
        "self.JTCORES = Database(id='jtcores', ",
        "self.JTCORES = Db(db_id='jtcores', ",
    ] {
        let e = databases_fails(jt, to);
        assert!(e.message.contains("Database("), "{to}: {e}");
    }
    let e = databases_fails(
        "db_url='https://raw.githubusercontent.com/jotego/jtcores_mister/main/jtbindb.json.zip'",
        "db_url=BASE + 'jtbindb.json.zip'",
    );
    assert!(e.message.contains("must be strings"), "{e}");
    // an unknown constant
    let e = databases_fails(
        "Database(db_id=DB_ID_DEGAUSS,",
        "Database(db_id=DB_ID_OTHER,",
    );
    assert!(e.message.contains("unknown constant DB_ID_OTHER"), "{e}");
    // what is needed, gone or changed
    for (from, to) in [
        ("class AllDBs:", "class AllDatabases:"),
        ("def changed_db_ids()", "def renamed_db_ids()"),
        (
            "def removed_db_ids() -> dict[str, str]:\n    return {",
            "def removed_db_ids() -> dict[str, str]:\n    x = 1\n    return {",
        ),
        ("_old_ini_variables_to_db_ids = {", "_old_ini_variables = {"),
        (
            "MANUALS_DB_ID_PREFIX = 'ajgowans/manualsdb-'",
            "MANUALS_DB_ID_PREFIX = ''",
        ),
    ] {
        databases_fails(from, to);
    }
    // not Python this reader reads
    let e = databases_fails("class AllDBs:", "class AllDBs:\n    ¤");
    assert!(e.message.starts_with("line "), "{e}");
}

#[test]
fn a_changed_settings_screen_fails() {
    for (from, to) in [
        ("def _main_menu(", "def main_menu("),
        ("    model = {", "    screen = {"),
        ("    \"items\": {", "    \"menus\": {"),
        // a syntax error
        (
            "\"header\": \"Hybrid Cores\",",
            "\"header\": \"Hybrid Cores\" \"x\" :,",
        ),
    ] {
        let e = model_fails(from, to);
        assert_eq!(e.file, MODEL_PY, "{from}");
    }
    // the main menu leads nowhere: too few databases
    let e = model_fails(
        "\"entries\": [\n        {\n            \"title\": \"# Main Distribution\"",
        "\"other\": [\n        {\n            \"title\": \"# Main Distribution\"",
    );
    assert_eq!(e.file, MODEL_PY);
}

#[test]
fn invalid_ids_or_urls_fail() {
    let e = databases_fails("db_id='llapi_folder'", "db_id='llapi folder'");
    assert!(e.message.contains("not a valid database id"), "{e}");
    let e = databases_fails(
        "'https://raw.githubusercontent.com/MiSTer-LLAPI/LLAPI_folder_MiSTer/main/llapidb.json.zip'",
        "'http://raw.githubusercontent.com/MiSTer-LLAPI/LLAPI_folder_MiSTer/main/llapidb.json.zip'",
    );
    assert!(e.message.contains("not a valid URL"), "{e}");
}

#[test]
fn a_new_database_in_the_same_forms_is_offered() {
    let dbs = fixture(DATABASES_PY).replacen(
        "        # HYBRID CORES\n",
        "        # HYBRID CORES\n        self.NEW_CORE = Database(db_id='someone/new-core', db_url='https://example.org/db.json.zip', title='New Core')\n",
        1,
    );
    let model = fixture(MODEL_PY).replacen(
        "                \"nds4mister\": {\"group\": \"db\"",
        "                \"someone/new-core\": {\"group\": \"db\", \"default\": \"false\", \"values\": [\"false\", \"true\"]},\n                \"nds4mister\": {\"group\": \"db\"",
        1,
    ).replacen(
        "                {\n                    \"title\": \"# NDS4MiSTer\",",
        "                {\n                    \"title\": \"# New Core\",\n                    \"description\": \"{someone/new-core:enabled} A new core\",\n                    \"actions\": {\"ok\": [{\"type\": \"rotate_variable\", \"target\": \"someone/new-core\"}]},\n                },\n                {\n                    \"title\": \"# NDS4MiSTer\",",
        1,
    );
    let c = parse(&dbs, &model).unwrap();
    let new = find(&c, "someone/new-core").unwrap();
    assert_eq!(
        (
            new.title.as_ref(),
            new.description.as_ref(),
            new.group.as_ref()
        ),
        ("New Core", "A new core", "Other Cores")
    );
    let at = |id: &str| c.dbs.iter().position(|d| d.section == id).unwrap();
    assert_eq!(at("someone/new-core") + 1, at("nds4mister"));
}
