//! Differential tests of the utility layer against the reference
//! EmulationStation: `Utils::String`, `Utils::FileSystem`, `Utils::Time`
//! and pugixml (`core::utils::pugixml` and `xml_writer`). Skipped
//! when the reference is not built (see `docs/es-reference.md`).

mod es_reference;

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};

use es_reference::{Diff, Harness, Response, catch, fmt_b, fmt_f, iterations, rng};
use misterstation::core::utils::xml_writer;
use misterstation::core::utils::{file_system_util as fsu, string_util as su, time_util as tu};
use rand::Rng;
use rand::rngs::StdRng;
use rand::seq::IndexedRandom;

// Generators ------------------------------------------------------------------

/// Pieces random strings are built from: ASCII, spaces and tabs,
/// parentheses and brackets, delimiters, multi-byte characters.
const PIECES: &[&str] = &[
    "a", "b", "Z", "x", "0", "9", " ", "  ", "\t", "(", ")", "[", "]", ",", ";", ".", "-", "_",
    "ab", "abc", "The ", "the", "é", "É", "€", "あ", "𝄞", "ß", "İ", "\u{7f}", "\u{1}", "/", "\\",
    "&", "\"", "'", "*", "?", "!", "$", "{", "}", "<", ">", "^", "~", "\n",
];

fn random_string(rng: &mut StdRng, max_pieces: usize) -> String {
    let n = rng.random_range(0..=max_pieces);
    (0..n).map(|_| *PIECES.choose(rng).unwrap()).collect()
}

// Utils::String -----------------------------------------------------------------

fn strings_corpus(rng: &mut StdRng) -> Vec<String> {
    let mut corpus: Vec<String> = [
        "",
        " ",
        "\t",
        "a",
        "abc",
        " a b ",
        "\t a\t",
        "Hello World",
        "(USA)",
        "Game (USA) [!]",
        "Game [b1] (Europe)",
        "((nested))",
        "a(b)c[d]e",
        "(",
        ")",
        "[",
        "]",
        "(]",
        "[)",
        "x (y",
        "é",
        "Ünïcödé",
        "日本語",
        "𝄞𝄞",
        "abab",
        "ab",
        "b",
        "a,b,,c",
        ",a,",
        ",,",
        "a  b",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    for _ in 0..iterations(400) {
        corpus.push(random_string(rng, 8));
    }
    corpus
}

#[test]
fn string_util() {
    let Some(mut es) = Harness::start() else {
        return;
    };
    let mut diff = Diff::new("Utils::String");
    let mut rng = rng();
    let corpus = strings_corpus(&mut rng);

    for s in &corpus {
        for (cmd, ours, es_ascii) in [
            ("str.tolower", su::to_lower(s), s.to_ascii_lowercase()),
            ("str.toupper", su::to_upper(s), s.to_ascii_uppercase()),
        ] {
            let theirs = es.ok1(cmd, &[s]);
            diff.eq_or_deviation(
                format!("{cmd}({s:?})"),
                theirs,
                ours.clone(),
                ours != es_ascii,
                "core-utils ES bugs fixed: toUpper / toLower are ASCII only",
            );
        }
        for (cmd, ours) in [
            ("str.trim", su::trim(s)),
            ("str.removeparenthesis", su::remove_parenthesis(s)),
        ] {
            let theirs = es.ok1(cmd, &[s]);
            diff.eq(format!("{cmd}({s:?})"), theirs, ours);
        }
        // cursors at every byte offset, including the end and inside
        // multi-byte sequences
        for cursor in 0..=s.len() {
            let c = cursor.to_string();
            let mut ours_cursor = cursor;
            let ours_u = su::chars2_unicode(s, &mut ours_cursor);
            let theirs = es.ok("str.chars2unicode", &[s, &c]);
            diff.eq(
                format!("chars2Unicode({s:?}, {cursor})"),
                theirs,
                vec![ours_u.to_string(), ours_cursor.to_string()],
            );
            diff.eq(
                format!("nextCursor({s:?}, {cursor})"),
                es.ok1("str.nextcursor", &[s, &c]),
                su::next_cursor(s, cursor).to_string(),
            );
            diff.eq(
                format!("prevCursor({s:?}, {cursor})"),
                es.ok1("str.prevcursor", &[s, &c]),
                su::prev_cursor(s, cursor).to_string(),
            );
            for amount in [-3, -1, 0, 1, 2, 5] {
                diff.eq(
                    format!("moveCursor({s:?}, {cursor}, {amount})"),
                    es.ok1("str.movecursor", &[s, &c, &amount.to_string()]),
                    su::move_cursor(s, cursor, amount).to_string(),
                );
            }
        }
    }

    // pairs: startsWith, endsWith, replace, delimitedStringToVector
    for _ in 0..iterations(1500) {
        let s = random_string(&mut rng, 8);
        let t = random_string(&mut rng, 2);
        diff.eq(
            format!("startsWith({s:?}, {t:?})"),
            es.ok1("str.startswith", &[&s, &t]),
            fmt_b(su::starts_with(&s, &t)),
        );
        diff.eq_or_deviation(
            format!("endsWith({s:?}, {t:?})"),
            es.ok1("str.endswith", &[&s, &t]),
            fmt_b(su::ends_with(&s, &t)),
            es_ends_with(&s, &t) != s.ends_with(t.as_str()),
            "core-utils ES bugs fixed: endsWith compares the first occurrence",
        );
        let w = random_string(&mut rng, 2);
        // ES loops forever when `with` contains `replace` or `replace` is
        // empty (a bug the port fixes): not inputs ES can answer.
        if !t.is_empty() && !w.contains(&t) {
            diff.eq_or_deviation(
                format!("replace({s:?}, {t:?}, {w:?})"),
                es.ok1("str.replace", &[&s, &t, &w]),
                su::replace(&s, &t, &w),
                es_replace(&s, &t, &w) != s.replace(&t, &w),
                "core-utils ES bugs fixed: replace rescans from the start",
            );
        }
        for sort in [false, true] {
            let es_vec = es.call("str.delimitedtovector", &[&s, &t, &fmt_b(sort)]);
            let ours = catch(|| su::delimited_string_to_vector(&s, &t, sort));
            match (es_vec, ours) {
                (Response::Ok(v), Ok(o)) => {
                    let v: Vec<String> = v
                        .iter()
                        .map(|b| String::from_utf8_lossy(b).into_owned())
                        .collect();
                    diff.eq(
                        format!("delimitedStringToVector({s:?}, {t:?}, {sort})"),
                        v,
                        o,
                    );
                }
                (Response::Exception(e), Ok(o)) if t.is_empty() => diff.record_deviation(
                    "core-utils ES bugs fixed: delimitedStringToVector with an empty delimiter throws",
                    format!("({s:?}, \"\"): ES throws {e}, ours {o:?}"),
                ),
                (theirs, ours) => {
                    diff.eq(
                        format!("delimitedStringToVector({s:?}, {t:?}, {sort})"),
                        format!("{theirs:?}"),
                        format!("{ours:?}"),
                    );
                }
            }
        }
        // vectorToDelimitedString
        let items: Vec<String> = (0..rng.random_range(0..5))
            .map(|_| random_string(&mut rng, 3))
            .collect();
        let mut args: Vec<&str> = vec![&t];
        args.extend(items.iter().map(String::as_str));
        diff.eq(
            format!("vectorToDelimitedString({items:?}, {t:?})"),
            es.ok1("str.vectortodelimited", &args),
            su::vector_to_delimited_string(&items, &t),
        );
        // scramble (byte-exact variant)
        // and ES reads `_key[i]` without modulo: past `key.size()` that is
        // undefined behavior (heap or SSO garbage), so only inputs at most
        // one byte longer than the key (ES then reads the terminating NUL)
        // are comparable.
        if !t.is_empty() && s.len() <= t.len() + 1 {
            let theirs = match es.call_bytes("str.scramble", &[s.as_bytes(), t.as_bytes()]) {
                Response::Ok(mut v) => v.remove(0),
                Response::Exception(e) => panic!("scramble threw {e}"),
            };
            diff.eq(
                format!("scramble({s:?}, {t:?})"),
                theirs,
                su::scramble_bytes(s.as_bytes(), t.as_bytes()),
            );
        }
    }

    // unicode2Chars over the interesting ranges and random code points
    let mut points: Vec<u32> = vec![
        0,
        1,
        0x7F,
        0x80,
        0x7FF,
        0x800,
        0xD7FF,
        0xD800,
        0xDFFF,
        0xE000,
        0xFFFE,
        0xFFFF,
        0x10000,
        0x10FFFF,
        0x110000,
        0x1FFFFF,
        0x200000,
        u32::MAX,
    ];
    for _ in 0..iterations(500) {
        points.push(rng.random_range(0..0x220000));
    }
    for u in points {
        let theirs = match es.call("str.unicode2chars", &[&u.to_string()]) {
            Response::Ok(mut v) => v.remove(0),
            Response::Exception(e) => panic!("unicode2Chars threw {e}"),
        };
        diff.eq_or_deviation(
            format!("unicode2Chars({u:#x})"),
            theirs,
            su::unicode2_chars_bytes(u),
            u == 0xFFFF,
            "core-utils ES bugs fixed: unicode2Chars(0xFFFF) is overlong",
        );
    }

    diff.finish();
}

/// ES's `endsWith`: the *first* occurrence of `end` at `size - end.size`
/// (unsigned).
fn es_ends_with(string: &str, end: &str) -> bool {
    let expected = string.len().wrapping_sub(end.len());
    match string.find(end) {
        Some(pos) => pos == expected,
        None => expected == usize::MAX,
    }
}

/// ES's `replace`: searches again from the start after each replacement
/// (only for inputs where it terminates).
fn es_replace(string: &str, replace: &str, with: &str) -> String {
    let mut string = string.to_owned();
    while let Some(pos) = string.find(replace) {
        string.replace_range(pos..pos + replace.len(), with);
    }
    string
}

/// Whether ES's `removeCommonPath(path, common)` meets the cases the port
/// fixes: a prefix not ending at a `/`, or the root as common path.
fn plain_prefix_case(path: &str, common: &str, skip_directory_check: bool) -> bool {
    let path = fsu::get_generic_path(path);
    let common = if skip_directory_check || fsu::is_directory(common) {
        fsu::get_generic_path(common)
    } else {
        fsu::get_parent(common)
    };
    path.starts_with(&common)
        && (common.ends_with('/')
            || !(path.len() == common.len() || path.as_bytes()[common.len()] == b'/'))
}

// Utils::FileSystem --------------------------------------------------------------

/// A temporary tree with files, folders, hidden entries, executables and
/// symlinks (relative, absolute, dangling, to folders).
struct Tree {
    dir: tempfile::TempDir,
}

impl Tree {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for d in ["a", "a/b", "a/b/c", ".hidden_dir", "sp ace", "dots.d", "e"] {
            fs::create_dir_all(root.join(d)).unwrap();
        }
        for f in [
            "f.txt",
            "a/g.tar.gz",
            "a/b/h",
            "a/b/c/i.nes",
            ".hidden",
            "a/.h2",
            "sp ace/j k.sfc",
            "dots.d/x.y.z",
            "noext",
            "exec.sh",
        ] {
            fs::write(root.join(f), b"data").unwrap();
        }
        fs::set_permissions(root.join("exec.sh"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::set_permissions(root.join("a/b/h"), fs::Permissions::from_mode(0o710)).unwrap();
        symlink("a/b", root.join("rel_link")).unwrap();
        symlink(root.join("a/b/c"), root.join("abs_link")).unwrap();
        symlink("missing", root.join("dangling")).unwrap();
        symlink("../f.txt", root.join("a/up_link")).unwrap();
        symlink("rel_link/c", root.join("chain")).unwrap();
        Self { dir }
    }

    fn root(&self) -> String {
        self.dir.path().to_str().unwrap().to_owned()
    }
}

fn path_corpus(rng: &mut StdRng, root: &str) -> Vec<String> {
    let mut corpus: Vec<String> = [
        "",
        "/",
        ".",
        "..",
        "./",
        "../",
        "//",
        "a",
        "a/",
        "a//b",
        "/a/b/",
        "./a/./b/../c",
        "a\\b",
        "\\\\?\\C:\\x",
        "~",
        "~/",
        "~/x",
        "x/~/y",
        ".hidden",
        "a/.b",
        "a.b.c",
        ".a.b",
        "a.",
        "a/b.",
        "/..",
        "/../a",
        "a/../..",
        "noext",
        "f.txt",
        "a/b/c/i.nes",
        "sp ace/j k.sfc",
        "rel_link",
        "rel_link/c",
        "abs_link",
        "dangling",
        "chain",
        "chain/i.nes",
        "a/up_link",
        "exec.sh",
        "x y/(z)",
        "it's",
        "a\"b",
        "$HOME",
        "!*?;<>{}[]^&",
        ":/x",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    let tokens = [
        "a", "b", "c", "..", ".", "", "rel_link", "abs_link", "dangling", "chain", "f.txt", "x.y",
        ".h", "sp ace", "e", "a\\b", "~",
    ];
    for _ in 0..iterations(250) {
        let n = rng.random_range(0..5);
        let mut p = String::new();
        if rng.random_bool(0.5) {
            p.push_str(root);
            p.push('/');
        } else if rng.random_bool(0.2) {
            p.push('/');
        }
        for i in 0..n {
            if i > 0 {
                p.push_str(["/", "/", "//", "\\"].choose(rng).unwrap());
            }
            p.push_str(tokens.choose(rng).unwrap());
        }
        if rng.random_bool(0.1) {
            p.push('/');
        }
        corpus.push(p);
    }
    let rooted: Vec<String> = corpus
        .iter()
        .filter(|p| !p.starts_with('/') && !p.is_empty())
        .map(|p| format!("{root}/{p}"))
        .collect();
    corpus.extend(rooted);
    corpus
}

#[test]
fn file_system_util() {
    let Some(mut es) = Harness::start() else {
        return;
    };
    let mut diff = Diff::new("Utils::FileSystem");
    let mut rng = rng();
    let tree = Tree::new();
    let root = tree.root();

    // the same home path on both sides (ES caches it once set)
    let home = format!("{root}/a");
    es.ok("fs.sethome", &[&home]);
    fsu::set_home_path(&home);
    diff.eq(
        "getHomePath",
        es.ok1("fs.gethome", &[]),
        fsu::get_home_path(),
    );
    diff.eq("getCWDPath", es.ok1("fs.getcwd", &[]), fsu::get_cwd_path());

    let corpus = path_corpus(&mut rng, &root);
    let bytes = |r: Response| match r {
        Response::Ok(mut v) => v.remove(0),
        Response::Exception(e) => format!("exception {e}").into_bytes(),
    };
    for p in &corpus {
        let one: [(&str, PathQuery<'_>); 15] = [
            ("fs.preferred", Box::new(|| fsu::get_preferred_path(p))),
            ("fs.generic", Box::new(|| fsu::get_generic_path(p))),
            ("fs.escaped", Box::new(|| fsu::get_escaped_path(p))),
            ("fs.canonical", Box::new(|| fsu::get_canonical_path(p))),
            ("fs.parent", Box::new(|| fsu::get_parent(p))),
            ("fs.filename", Box::new(|| fsu::get_file_name(p))),
            ("fs.stem", Box::new(|| fsu::get_stem(p))),
            ("fs.extension", Box::new(|| fsu::get_extension(p))),
            ("fs.exists", Box::new(|| fmt_b(fsu::exists(p)))),
            ("fs.isabsolute", Box::new(|| fmt_b(fsu::is_absolute(p)))),
            (
                "fs.isregularfile",
                Box::new(|| fmt_b(fsu::is_regular_file(p))),
            ),
            ("fs.isdirectory", Box::new(|| fmt_b(fsu::is_directory(p)))),
            ("fs.issymlink", Box::new(|| fmt_b(fsu::is_symlink(p)))),
            ("fs.ishidden", Box::new(|| fmt_b(fsu::is_hidden(p)))),
            ("fs.isexecutable", Box::new(|| fmt_b(fsu::is_executable(p)))),
        ];
        for (cmd, ours) in one {
            let theirs = bytes(es.call(cmd, &[p]));
            let ours = catch(ours).unwrap_or_else(|e| format!("panic {e}"));
            diff.eq(format!("{cmd}({p:?})"), theirs, ours.into_bytes());
        }
        diff.eq_or_deviation(
            format!("fs.resolvesymlink({p:?})"),
            bytes(es.call("fs.resolvesymlink", &[p])),
            fsu::resolve_symlink(p).into_bytes(),
            !fsu::is_symlink(p),
            "core-utils ES bugs fixed: resolveSymlink of a non-symlink is st_size NULs",
        );
        diff.eq(
            format!("getPathList({p:?})"),
            es.ok("fs.pathlist", &[p]),
            fsu::get_path_list(p),
        );
        // only inside the tree (a recursive listing of "/" or ".." would
        // walk the whole file system)
        let canonical = fsu::get_canonical_path(p);
        let in_tree = canonical.starts_with(&root) && !canonical.contains("/..");
        for recursive in [false, true] {
            if in_tree && fsu::is_directory(p) {
                diff.eq(
                    format!("getDirContent({p:?}, {recursive})"),
                    es.ok("fs.dircontent", &[p, &fmt_b(recursive)]),
                    fsu::get_dir_content(p, recursive),
                );
            }
        }
    }

    // the shell characters ES's getEscapedPath misses
    for p in [
        "/roms/a `b`.zip",
        "/roms/a|b c.zip",
        "/roms/a\tb.zip",
        "/roms/a\nb\x01.zip",
        "/roms/a (b) [c] 'd'.zip",
    ] {
        let missed = p
            .bytes()
            .any(|b| b == b'`' || b == b'|' || b.is_ascii_control());
        diff.eq_or_deviation(
            format!("fs.escaped({p:?})"),
            bytes(es.call("fs.escaped", &[p])),
            fsu::get_escaped_path(p).into_bytes(),
            missed,
            "core-utils ES bugs fixed: getEscapedPath misses `, | and control characters",
        );
    }

    // two-path functions on random pairs
    for _ in 0..iterations(1500) {
        let p = corpus.choose(&mut rng).unwrap();
        let q = corpus.choose(&mut rng).unwrap();
        diff.eq(
            format!("getAbsolutePath({p:?}, {q:?})"),
            es.ok1("fs.absolute", &[p, q]),
            fsu::get_absolute_path(p, q),
        );
        for (allow_home, skip) in [(false, false), (true, false), (false, true), (true, true)] {
            let flags = [fmt_b(allow_home), fmt_b(skip)];
            diff.eq(
                format!("resolveRelativePath({p:?}, {q:?}, {allow_home}, {skip})"),
                es.ok1("fs.resolverelative", &[p, q, &flags[0], &flags[1]]),
                fsu::resolve_relative_path(p, q, allow_home, skip),
            );
            let theirs = es.call("fs.createrelative", &[p, q, &flags[0], &flags[1]]);
            let ours = catch(|| fsu::create_relative_path(p, q, allow_home, skip));
            compare_or_crash(
                &mut diff,
                format!("createRelativePath({p:?}, {q:?}, {allow_home}, {skip})"),
                theirs,
                ours.map(|s| vec![s]),
                plain_prefix_case(p, q, skip)
                    || (allow_home && plain_prefix_case(p, &fsu::get_home_path(), true)),
            );
        }
        for skip in [false, true] {
            let theirs = es.call("fs.removecommon", &[p, q, &fmt_b(skip)]);
            let ours = catch(|| fsu::remove_common_path(p, q, skip));
            compare_or_crash(
                &mut diff,
                format!("removeCommonPath({p:?}, {q:?}, {skip})"),
                theirs,
                ours.map(|(s, c)| vec![s, fmt_b(c)]),
                plain_prefix_case(p, q, skip),
            );
        }
    }

    // createDirectory / removeFile on two identical trees (one per side)
    let es_tree = Tree::new();
    let our_tree = Tree::new();
    for rel in [
        "new",
        "new/deep/er",
        "a",
        "f.txt/x",
        "a/b/c/i.nes",
        "dangling",
        "z/../y",
        "q//r/",
    ] {
        let (e, o) = (
            format!("{}/{rel}", es_tree.root()),
            format!("{}/{rel}", our_tree.root()),
        );
        diff.eq(
            format!("createDirectory({rel:?})"),
            es.ok1("fs.createdirectory", &[&e]),
            fmt_b(fsu::create_directory(&o)),
        );
    }
    for rel in [
        "f.txt", "f.txt", "a/b/h", "missing", "a", "dangling", "rel_link",
    ] {
        let (e, o) = (
            format!("{}/{rel}", es_tree.root()),
            format!("{}/{rel}", our_tree.root()),
        );
        diff.eq(
            format!("removeFile({rel:?})"),
            es.ok1("fs.removefile", &[&e]),
            fmt_b(fsu::remove_file(&o)),
        );
        diff.eq(
            format!("exists({rel:?}) after removeFile"),
            es.ok1("fs.exists", &[&e]),
            fmt_b(fsu::exists(&o)),
        );
    }
    let strip = |v: Vec<String>, root: &str| -> Vec<String> {
        v.into_iter()
            .map(|p| p.strip_prefix(root).unwrap_or(&p).to_owned())
            .collect()
    };
    diff.eq(
        "tree after createDirectory/removeFile",
        strip(
            es.ok("fs.dircontent", &[&es_tree.root(), "1"]),
            &es_tree.root(),
        ),
        strip(
            fsu::get_dir_content(&our_tree.root(), true),
            &our_tree.root(),
        ),
    );

    diff.finish();
}

/// A one-path query of our port, formatted like the harness' answer.
type PathQuery<'a> = Box<dyn Fn() -> String + 'a>;

/// Compares a result that ES may produce by throwing (a C++ exception,
/// i.e. an ES crash) against the port's result or panic; the documented
/// `removeCommonPath(p, p)` deviation is accepted, and the plain prefix
/// fix when `plain_prefix` says the inputs meet it.
fn compare_or_crash(
    diff: &mut Diff,
    what: String,
    theirs: Response,
    ours: Result<Vec<String>, String>,
    plain_prefix: bool,
) {
    match (theirs, ours) {
        (Response::Ok(v), Ok(o)) => {
            let v: Vec<String> = v
                .iter()
                .map(|b| String::from_utf8_lossy(b).into_owned())
                .collect();
            diff.eq_or_deviation(
                what,
                v,
                o,
                plain_prefix,
                "core-utils ES bugs fixed: removeCommonPath is a plain prefix test",
            );
        }
        (Response::Exception(e), Ok(o)) => diff.record_deviation(
            "core-utils ES bugs fixed: removeCommonPath(p, p) throws",
            format!("{what}: ES throws {e}, ours {o:?}"),
        ),
        (theirs, ours) => {
            diff.eq(what, format!("{theirs:?}"), format!("{ours:?}"));
        }
    }
}

// Utils::Time -------------------------------------------------------------------

#[test]
fn time_util() {
    let Some(mut es) = Harness::start() else {
        return;
    };
    let mut diff = Diff::new("Utils::Time");
    let mut rng = rng();

    diff.eq(
        "BLANK_DATE",
        es.ok1("time.blankdate", &[]),
        tu::blank_date().to_string(),
    );

    let formats = [
        tu::DEFAULT_FORMAT,
        "%Y-%m-%d",
        "%d/%m/%Y %H:%M",
        "%m/%d/%y",
        "%H:%M:%S",
        "%Y",
        "%Y%m%d",
        "%a %b %e %Y",
        "%A %B %d %j %p %I",
        "%%Y",
        "",
        "abc",
    ];

    // stringToTime: valid, truncated, garbage, out-of-range fields
    let mut strings: Vec<String> = [
        "",
        "1",
        "19850913T000000",
        "20201024T201500",
        "19700101T000000",
        "19691231T235959",
        "18000101T000000",
        "21000101T000000",
        "99991231T235959",
        "00000000T000000",
        "20200230T250000",
        "2020-0",
        "2020-01-01",
        "31/12/1999 23:59",
        "abc",
        "1985",
        "1985091",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    for _ in 0..iterations(800) {
        let len = rng.random_range(0..18);
        let s: String = (0..len)
            .map(|_| {
                if rng.random_bool(0.85) {
                    char::from(b'0' + rng.random_range(0..10))
                } else {
                    *['T', '-', '/', ' ', ':', 'x'].choose(&mut rng).unwrap()
                }
            })
            .collect();
        strings.push(s);
    }
    for s in &strings {
        for fmt in &formats[..4] {
            // ES's cursor may walk past the string's NUL (undefined
            // behavior: SSO/heap garbage); the port reads NULs there
            diff.eq_or_deviation(
                format!("stringToTime({s:?}, {fmt:?})"),
                es.ok1("time.stringtotime", &[s, fmt]),
                tu::string_to_time(s, fmt).to_string(),
                reads_past_terminator(s, fmt),
                "core-utils ES bugs fixed: stringToTime reads past the string",
            );
        }
        let ours = tu::DateTime::from_iso_string(s);
        let tm = ours.get_time_struct();
        let theirs = es.ok("time.datetime_iso", &[s]);
        diff.eq(
            format!("DateTime({s:?})"),
            theirs,
            [
                ours.get_time().to_string(),
                ours.get_iso_string().to_owned(),
                tm.tm_year.to_string(),
                tm.tm_mon.to_string(),
                tm.tm_mday.to_string(),
                tm.tm_hour.to_string(),
                tm.tm_min.to_string(),
                tm.tm_sec.to_string(),
                tm.tm_wday.to_string(),
                tm.tm_yday.to_string(),
                tm.tm_isdst.to_string(),
            ]
            .to_vec(),
        );
    }

    // timeToString / DateTime(time_t) / Duration over 1900..2100 and edges
    let mut times: Vec<i64> = vec![
        0,
        1,
        -1,
        86_400,
        3600,
        -2_208_988_800,
        4_102_444_800,
        2_147_483_647,
        2_147_483_648,
        -2_147_483_648,
        1_600_000_000,
    ];
    for _ in 0..iterations(800) {
        times.push(rng.random_range(-2_208_988_800..4_102_444_800));
    }
    for t in times {
        let ts = t.to_string();
        for fmt in &formats {
            diff.eq(
                format!("timeToString({t}, {fmt:?})"),
                es.ok1("time.timetostring", &[&ts, fmt]),
                tu::time_to_string(t, fmt),
            );
        }
        let dt = tu::DateTime::from_time(t);
        let tm = dt.get_time_struct();
        diff.eq(
            format!("DateTime({t})"),
            es.ok("time.datetime_time", &[&ts]),
            [
                dt.get_time().to_string(),
                dt.get_iso_string().to_owned(),
                tm.tm_year.to_string(),
                tm.tm_mon.to_string(),
                tm.tm_mday.to_string(),
                tm.tm_hour.to_string(),
                tm.tm_min.to_string(),
                tm.tm_sec.to_string(),
                tm.tm_wday.to_string(),
                tm.tm_yday.to_string(),
                tm.tm_isdst.to_string(),
            ]
            .to_vec(),
        );
        let d = tu::Duration::new(t);
        diff.eq(
            format!("Duration({t})"),
            es.ok("time.duration", &[&ts]),
            vec![
                d.get_days().to_string(),
                d.get_hours().to_string(),
                d.get_minutes().to_string(),
                d.get_seconds().to_string(),
            ],
        );
    }

    // every strftime conversion, flag and modifier, on years glibc and musl
    // print differently (0 to 999, above 9999)
    let mut all_formats: Vec<String> = Vec::new();
    for c in "aAbBcCdDeFgGhHIjklmMnpPrRsStTuUVwWxXyYzZ%vEOq".chars() {
        for prefix in ["", "_", "-", "0", "^", "#", "_5", "-5", "012", "E", "O"] {
            all_formats.push(format!("%{prefix}{c}"));
        }
    }
    all_formats.extend(
        ["%", "x%", "%E", "%5", "%E%%"]
            .iter()
            .map(|s| (*s).to_owned()),
    );
    // a few conversions per format: the result must fit ES's 256 bytes
    let all_formats: Vec<String> = all_formats.chunks(6).map(|c| c.join("|")).collect();
    for t in [
        -62_135_596_800i64, // year 1
        -62_000_000_000,
        -59_000_000_000,
        -30_610_224_000,
        -2_208_988_800,
        0,
        1_600_000_000,
        253_402_300_799,
        253_402_300_800, // year 10000
        400_000_000_000,
        5_438_000_000_000_000,
        67_767_976_233_316_800,
    ] {
        let ts = t.to_string();
        for fmt in [tu::DEFAULT_FORMAT, "%Y-%m-%d"]
            .into_iter()
            .chain(all_formats.iter().map(String::as_str))
        {
            diff.eq(
                format!("timeToString({t}, {fmt:?})"),
                es.ok1("time.timetostring", &[&ts, fmt]),
                tu::time_to_string(t, fmt),
            );
        }
        let dt = tu::DateTime::from_time(t);
        diff.eq(
            format!("DateTime({t}).getIsoString()"),
            es.ok("time.datetime_time", &[&ts])[1].clone(),
            dt.get_iso_string().to_owned(),
        );
    }

    for year in [-1, 0, 1, 70, 100, 1600, 1900, 1970, 2000, 2024, 2100, 2400] {
        diff.eq(
            format!("daysInYear({year})"),
            es.ok1("time.daysinyear", &[&year.to_string()]),
            tu::days_in_year(year).to_string(),
        );
        for month in -1..=13 {
            diff.eq(
                format!("daysInMonth({year}, {month})"),
                es.ok1("time.daysinmonth", &[&year.to_string(), &month.to_string()]),
                tu::days_in_month(year, month).to_string(),
            );
        }
    }

    diff.finish();
}

/// Whether ES's `stringToTime` reads `string` beyond its terminating NUL
/// (literal format characters advance the cursor without counting it).
fn reads_past_terminator(string: &str, format: &str) -> bool {
    let (len, f) = (string.len(), format.as_bytes());
    let (mut s, mut fi, mut parsed) = (0usize, 0usize, 0usize);
    while fi < f.len() && parsed < len {
        if f[fi] == b'%' {
            let spec = f.get(fi + 1).copied().unwrap_or(0);
            fi += 2;
            let width = match spec {
                b'Y' => 4,
                b'm' | b'd' | b'H' | b'M' | b'S' => 2,
                _ => 0,
            };
            if width > 0 {
                if parsed + width <= len {
                    s += width;
                    if s > len + 1 {
                        return true;
                    }
                }
                parsed += width;
            }
        } else {
            s += 1;
            fi += 1;
        }
    }
    false
}

// pugixml (xml_writer) ----------------------------------------------------------

#[test]
fn xml_values() {
    let Some(mut es) = Harness::start() else {
        return;
    };
    let mut diff = Diff::new("pugixml values");
    let mut rng = rng();

    let mut values: Vec<String> = [
        "",
        "0",
        "1",
        "-1",
        "+1",
        " 1",
        "1 ",
        "\t-2",
        "0x10",
        "0X1f",
        "-0x10",
        "0x",
        "x",
        "08",
        "2147483647",
        "2147483648",
        "-2147483648",
        "-2147483649",
        "4294967295",
        "4294967296",
        "99999999999999999999",
        "-99999999999999999999",
        "1.5",
        "-1.5e3",
        "1e40",
        "-1e40",
        "1e-50",
        ".5",
        "5.",
        "nan",
        "NaN",
        "inf",
        "-inf",
        "infinity",
        "0x1p3",
        "1e",
        "1e+",
        "true",
        "false",
        "True",
        "yes",
        "Yes",
        "no",
        "on",
        "t",
        "f",
        "TRUE",
        "1abc",
        "abc1",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    for _ in 0..iterations(800) {
        let len = rng.random_range(0..12);
        values.push(
            (0..len)
                .map(|_| {
                    *[
                        '0', '1', '5', '9', '-', '+', '.', 'e', 'E', 'x', 'a', 'f', ' ', 'n',
                    ]
                    .choose(&mut rng)
                    .unwrap()
                })
                .collect(),
        );
    }
    for v in &values {
        diff.eq(
            format!("as_int({v:?})"),
            es.ok1("pugi.as_int", &[v]),
            xml_writer::as_int(v).to_string(),
        );
        diff.eq(
            format!("as_uint({v:?})"),
            es.ok1("pugi.as_uint", &[v]),
            xml_writer::as_uint(v).to_string(),
        );
        diff.eq(
            format!("as_float({v:?})"),
            es.ok1("pugi.as_float", &[v]),
            fmt_f(xml_writer::as_float(v)),
        );
        diff.eq(
            format!("as_double({v:?})"),
            es.ok1("pugi.as_double", &[v]),
            fmt_d(xml_writer::as_double(v)),
        );
        diff.eq(
            format!("as_bool({v:?})"),
            es.ok1("pugi.as_bool", &[v]),
            fmt_b(xml_writer::as_bool(v)),
        );
    }

    let mut floats: Vec<f32> = vec![
        0.0,
        -0.0,
        1.0,
        -1.0,
        0.1,
        1.5,
        1e-7,
        1e-5,
        1e-4,
        123_456_790.0,
        1e16,
        f32::MAX,
        f32::MIN,
        f32::MIN_POSITIVE,
        f32::EPSILON,
        1e-45,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NAN,
    ];
    for _ in 0..iterations(1000) {
        floats.push(f32::from_bits(rng.random()));
        floats.push(rng.random_range(-1000.0..1000.0));
    }
    for f in floats {
        diff.eq(
            format!("format_float({f:e})"),
            es.ok1("pugi.format_float", &[&f.to_bits().to_string()]),
            xml_writer::format_float(f),
        );
    }
    let mut doubles: Vec<f64> = vec![0.0, 0.1, 1.0 / 3.0, 1e300, -1e-300, f64::NAN];
    for _ in 0..iterations(500) {
        doubles.push(f64::from_bits(rng.random()));
    }
    for d in doubles {
        diff.eq(
            format!("format_double({d:e})"),
            es.ok1("pugi.format_double", &[&d.to_bits().to_string()]),
            xml_writer::format_double(d),
        );
    }
    for i in [0, 1, -1, i32::MAX, i32::MIN, 42] {
        diff.eq(
            format!("format_int({i})"),
            es.ok1("pugi.format_int", &[&i.to_string()]),
            xml_writer::format_int(i),
        );
    }

    diff.finish();
}

/// C's `%.17g`, the format of the harness' doubles.
fn fmt_d(v: f64) -> String {
    xml_writer::format_double(v)
}

/// A random XML document: elements, attributes, text with entities and
/// special characters, comments, PIs, CDATA, declarations, whitespace.
fn random_xml(rng: &mut StdRng, depth: usize) -> String {
    let names = ["a", "game", "path", "x", "nm", "b:c", "_u", "é"];
    let texts = [
        "text",
        " spaced ",
        "a&amp;b",
        "&lt;&gt;",
        "&quot;&apos;",
        "&#65;&#x42;",
        "\t",
        "\n  \n",
        "é€",
        "&unknown;",
        "a & b",
        "x > y",
        "]]>",
        "line\nbreak",
        "\u{1}",
        "&#1;&#01;&#27;",
        "&#;&#x;&#1a;",
        "&#xD800;",
        "cr\r\nlf\r",
        "\u{1b}[0m",
        "&amp",
    ];
    let attr_values = [
        "v", "", "a&amp;b", "&lt;", "q\"uote", "'", "x y", "\t\n", "&#10;", ">", "&#1;", "\r\n",
        "<", "&x;",
    ];
    let mut out = String::new();
    let n = rng.random_range(0..4);
    for _ in 0..n {
        match rng.random_range(0..10) {
            0 => out += &format!("<!--{}-->", ["c", " c ", "-x", ""].choose(rng).unwrap()),
            1 => out += "<?pi data?>",
            2 => {
                out += &format!(
                    "<![CDATA[{}]]>",
                    ["x", "<y>", " ", "&amp;"].choose(rng).unwrap()
                )
            }
            3..=5 => out += texts.choose(rng).unwrap(),
            _ => {
                let name = names.choose(rng).unwrap();
                out += &format!("<{name}");
                for i in 0..rng.random_range(0..3) {
                    let q = if rng.random_bool(0.8) { '"' } else { '\'' };
                    let v = attr_values.choose(rng).unwrap().replace(q, "");
                    out += &format!(" k{i}={q}{v}{q}");
                }
                if depth == 0 || rng.random_bool(0.3) {
                    out += if rng.random_bool(0.5) { "/>" } else { "></" };
                    if out.ends_with("</") {
                        out += &format!("{name}>");
                    }
                } else {
                    out += ">";
                    out += &random_xml(rng, depth - 1);
                    out += &format!("</{name}>");
                }
            }
        }
    }
    out
}

/// Edge cases of pugixml's parser (`parse_default`): references, CDATA,
/// comments, PIs, DOCTYPE, encodings, attributes, whitespace, several
/// roots, errors.
fn xml_edge_cases() -> Vec<Vec<u8>> {
    let mut docs: Vec<Vec<u8>> = [
        "<a/>",
        "<?xml version=\"1.0\"?><a/>",
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<gameList>\n\t<game>\n\t\t<path>./x.nes</path>\n\t</game>\n</gameList>\n",
        "<a></a>",
        "<a> </a>",
        "<a>x<b/>y</a>",
        "<bool name=\"x\" value=\"true\" /><int name=\"y\" value=\"1\" />",
        "<a/><b/>text<c/>",
        "",
        "   ",
        "\r\n\t ",
        "text only",
        "<!-- only a comment -->",
        "<?pi only?>",
        "<?xml version=\"1.0\"?>",
        "<!DOCTYPE x>",
        // references
        "<a>&amp; &lt; &gt; &quot; &apos; &#9; &#13;</a>",
        "<a>&#65;&#x42;&#X43;&#x6a;&#x6A;&#0065;</a>",
        "<a>&#233;&#xe9;&#x20AC;&#x1F600;&#128512;</a>",
        "<a>&#1;</a>",
        "<a>&#01;</a>",
        "<a>&#31;&#x1f;&#127;&#x80;&#x9F;</a>",
        "<a>x&#0;y</a>",
        "<a b=\"x&#0;y\"/>",
        "<a>&#;&#x;&#a;&#1a;&#x1g;&#-1;&# 1;&#x 1;</a>",
        "<a>&#xD800;&#xDFFF;&#xFFFE;&#xFFFF;</a>",
        "<a>&#x10FFFF;&#x110000;&#xFFFFFFFF;&#x100000041;&#99999999999;</a>",
        "<a>&amp&lt&gt&quot&apos&am;&ap;&qu;</a>",
        "<a>&AMP;&Amp;&LT;&nbsp;&copy;&unknown;</a>",
        "<a>AT&T &</a>",
        "<a>&",
        "<a>&#",
        "<a>&#x",
        "<a>&amp",
        "<a b=\"&#9;&#10;&#13;\"/>",
        "<a b=\"&#1;\"/>",
        "<a b=\"&#27;\"/>",
        "<a b=\"&unknown; & &amp\"/>",
        "<a b='&quot;&apos;\"'/>",
        // control and special characters
        "<a>\u{1b}[0m</a>",
        "<a>\u{1}\u{2}\u{7f}</a>",
        "<a b=\"\u{1}\t\n\r\"/>",
        "<a>\0junk</a>",
        "<a/>\0junk",
        "<a/>\0",
        // CDATA
        "<a><![CDATA[x]]></a>",
        "<a><![CDATA[]]></a>",
        "<a><![CDATA[ ]]></a>",
        "<a><![CDATA[<b>&amp;]]]]></a>",
        "<a><![CDATA[x]]><![CDATA[y]]>z</a>",
        "<a><![CDATA[x\r\ny\rz]]></a>",
        "<a><![CDATA[x</a>",
        "<a><![CDAT[x]]></a>",
        "<a><![cdata[x]]></a>",
        "<![CDATA[top]]><a/>",
        // ]]> and > in text
        "<a>x]]>y</a>",
        "<a>]]></a>",
        "<a>x > y</a>",
        // comments
        "<!-- c --><a/><!-- d -->",
        "<a><!-- c --></a>",
        "<a>x<!-- c -->y</a>",
        "<a><!-- a -- b --></a>",
        "<a><!----></a>",
        "<a><!---></a>",
        "<a><!-- c</a>",
        "<a><!- c --></a>",
        "<!-- c",
        // processing instructions and declarations
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><a/>",
        "<?xml version='1.0'?><a/>",
        "<?XML version=\"1.0\"?><a/>",
        "<?xml?><a/>",
        "<?xml version=\"1.0\"><a/>",
        "<?xml-stylesheet href=\"x\"?><a/>",
        "<a><?pi x?></a>",
        "<a><?xml v?></a>",
        "<a><?pi</a>",
        "<? pi?><a/>",
        "<?1pi?><a/>",
        "<a/><?pi?>",
        // DOCTYPE
        "<!DOCTYPE x><x/>",
        "<!DOCTYPE x SYSTEM \"x.dtd\"><x/>",
        "<!DOCTYPE x [<!ENTITY e \"v\">]><x>&e;</x>",
        "<!DOCTYPE x [<!ELEMENT x ANY><!-- c > --><?pi > ?>]><x/>",
        "<!DOCTYPE x [<![IGNORE[ <!x> ]]>]><x/>",
        "<!DOCTYPE x [<!ENTITY e \"v>\">]><x/>",
        "<!DOCTYPE x [",
        "<!DOCTYPE x",
        "<!DOCTYPE x [<!ENTITY e \"v]><x/>",
        "<x><!DOCTYPE y></x>",
        "<!DOCTYPEx><x/>",
        "<!doctype x><x/>",
        "<!x><x/>",
        // attributes
        "<a b=\"1\" b=\"2\"/>",
        "<a\tb='1'\nc=\"2\"\r\nd = \"3\" />",
        "<a b=\"x\r\ny\tz\n\"/>",
        "<a b=\"  x  \"/>",
        "<a b=\"\"/>",
        "<a b=''/>",
        "<a b=\"'\" c='\"'/>",
        "<a b=\"<>\"/>",
        "<a b=1/>",
        "<a b/>",
        "<a b=/>",
        "<a b=\"1\"c=\"2\"/>",
        "<a b=\"1\"/c>",
        "<a b=\"1",
        "<a b=\"1\"",
        "<a 1b=\"1\"/>",
        "<a b:c=\"1\" xmlns:b=\"u\" xmlns=\"v\"/>",
        "<a -b=\"1\"/>",
        // names, prefixes and tags
        "<p:a/>",
        "<p:a></p:a>",
        "<_a/>",
        "<a.b-c_d:e/>",
        "<é/>",
        "<1a/>",
        "<-a/>",
        "< a/>",
        "<a ></a>",
        "<a></a >",
        "<a></a\n>",
        "<a></ a>",
        "<a></ab>",
        "<ab></a>",
        "<a></A>",
        "<a/ >",
        "<a//>",
        "<a>",
        "<a></b>",
        "<a><b></a>",
        "</a>",
        "<a/></a>",
        "<",
        "<a",
        "<a ",
        "<a/",
        "<a>x",
        "<a>x<",
        "<a>x</",
        "<a>x</a",
        "<a/><",
        "<>",
        "<a><></a>",
        "<a><=/></a>",
        // whitespace and line ends
        "<a>\r\n</a>",
        "<a>x\r\ny\rz\n</a>",
        "<a>  x  </a>",
        "<a>\n  <b>t</b>\n  </a>",
        "\n\n<a/>\n\n",
        // several roots, text outside
        "<a/>junk",
        "junk<a/>",
        "junk<a/>junk<b/>junk",
        "<a/>\n</b>",
        "</gameList>",
        "<gameList></gameList>\n\0junk",
    ]
    .iter()
    .map(|s| s.as_bytes().to_vec())
    .collect();

    // encodings and BOMs
    let utf16le = |s: &str| -> Vec<u8> { s.encode_utf16().flat_map(u16::to_le_bytes).collect() };
    let utf16be = |s: &str| -> Vec<u8> { s.encode_utf16().flat_map(u16::to_be_bytes).collect() };
    let utf32le =
        |s: &str| -> Vec<u8> { s.chars().flat_map(|c| u32::from(c).to_le_bytes()).collect() };
    let utf32be =
        |s: &str| -> Vec<u8> { s.chars().flat_map(|c| u32::from(c).to_be_bytes()).collect() };
    let sample = "<a b=\"é\">x€😀</a>";
    for (bom, enc) in [
        ("\u{feff}", &utf16le as &dyn Fn(&str) -> Vec<u8>),
        ("", &utf16le),
        ("\u{feff}", &utf16be),
        ("", &utf16be),
        ("\u{feff}", &utf32le),
        ("", &utf32le),
        ("\u{feff}", &utf32be),
        ("", &utf32be),
    ] {
        docs.push(enc(&format!("{bom}{sample}")));
        docs.push(enc(&format!("{bom}<?xml version=\"1.0\"?>{sample}")));
    }
    // odd lengths, lone surrogates, garbage after a UTF-16 BOM
    let mut odd = utf16le("\u{feff}<a>x</a>");
    odd.push(b'y');
    docs.push(odd);
    docs.push(b"\xff\xfe<\x00a\x00>\x00\x00\xd8x\x00<\x00/\x00a\x00>\x00".to_vec());
    docs.push(b"\xfe\xff\x00<\x00a\x00/\x00>\xd8\x00".to_vec());
    docs.push(b"\xff\xfe".to_vec());
    docs.push(b"\xef\xbb\xbf<a/>".to_vec());
    docs.push(b"\xef\xbb\xbf".to_vec());
    docs.push(b"\xef\xbb\xbf\xef\xbb\xbf<a/>".to_vec());
    for decl in [
        "<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?>",
        "<?xml version=\"1.0\" encoding=\"iso-8859-1\"?>",
        "<?xml version=\"1.0\" encoding='latin1'?>",
        "<?xml version=\"1.0\" encoding = \"Latin1\"?>",
        "<?xml version=\"1.0\" encoding=\"latin-1\"?>",
        "<?xml version=\"1.0\" encoding=\"windows-1252\"?>",
        "<?xml encoding=\"latin1\" version=\"1.0\"?>",
        "<?xml version=\"1.0\" encoding=\"latin1\"",
    ] {
        docs.push(format!("{decl}<a b=\"\u{e9}\">t</a>").into_bytes());
        let mut latin1 = decl.as_bytes().to_vec();
        latin1.extend_from_slice(b"<a b=\"\xe9\">\xe9\xff\x80</a>");
        docs.push(latin1);
        // ASCII only: parsed in place, the last character is `endch`
        docs.push(format!("{decl}<a/>").into_bytes());
        docs.push(format!("{decl}<a/><").into_bytes());
        docs.push(format!("{decl}<a></a>\n").into_bytes());
    }
    // raw bytes that are not UTF-8
    docs.push(b"<a b=\"\xe9\">\xe9\xff</a>".to_vec());
    docs.push(b"<a>\xc3</a>".to_vec());

    // every truncation of a few documents
    for full in [
        "<?xml version=\"1.0\"?>\n<!DOCTYPE g [<!ENTITY e \"v\">]>\n<gameList>\n\t<game id=\"1\" a='x&amp;y'>\n\t\t<path>./a&#1;.nes</path>\n\t\t<desc><![CDATA[c]]>&lt;d&gt;</desc>\n\t\t<!-- c -->\n\t\t<?pi v?>\n\t</game>\n</gameList>\n",
        "<a b=\"1\"><c/>t&#x41;<![CDATA[x]]></a>",
    ] {
        for end in 0..=full.len() {
            if full.is_char_boundary(end) {
                docs.push(full.as_bytes()[..end].to_vec());
            }
        }
    }
    docs
}

#[test]
fn xml_round_trip() {
    let Some(mut es) = Harness::start() else {
        return;
    };
    let mut diff = Diff::new("pugixml round trip");
    let mut rng = rng();

    let mut docs = xml_edge_cases();
    for _ in 0..iterations(600) {
        docs.push(random_xml(&mut rng, 3).into_bytes());
    }
    // random byte damage of random documents
    for _ in 0..iterations(300) {
        let mut doc = random_xml(&mut rng, 3).into_bytes();
        for _ in 0..rng.random_range(1..4) {
            if doc.is_empty() {
                break;
            }
            let at = rng.random_range(0..doc.len());
            doc[at] = *b"<>/&;\"'=!?[]-#x \0\r\n\x01".choose(&mut rng).unwrap();
        }
        docs.push(doc);
    }

    for doc in &docs {
        let theirs = match es.call_bytes("pugi.roundtrip", &[doc]) {
            Response::Ok(fields) => fields
                .iter()
                .map(|f| String::from_utf8_lossy(f).into_owned())
                .collect::<Vec<_>>(),
            Response::Exception(e) => panic!("ES threw on {doc:?}: {e}"),
        };
        let mut ours = xml_writer::Document::new();
        let result = ours.load_buffer(doc);
        let ours = if result.ok() {
            vec!["ok".to_owned(), ours.save()]
        } else {
            vec![
                "error".to_owned(),
                result.description().to_owned(),
                result.offset.to_string(),
            ]
        };
        diff.eq(
            format!("load_buffer + save of {:?}", String::from_utf8_lossy(doc)),
            theirs,
            ours,
        );
    }

    diff.finish();
}
