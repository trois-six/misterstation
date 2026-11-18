//! Ratchet on `unsafe` code. `unsafe_code` is denied crate-wide
//! (`Cargo.toml`); only the files of [`ALLOWED`] may allow it
//! (`allow(unsafe_code)`) and contain the `unsafe` keyword (blocks,
//! `unsafe fn`, `unsafe impl`, `unsafe extern`, `unsafe fn(..)` pointer
//! types, test modules included), each exactly as many times as its
//! baseline says: a file above its number has new unsafe code, a file
//! below it must have its number lowered in the same change, so the
//! counts only go down (a child module of an allowed one inherits the
//! allowance: it must still be listed and allow it itself). Comments and
//! string literals are ignored; macro expansions are not seen (one
//! `unsafe` in a macro counts once). See the "Unsafe policy" section of
//! `docs/ARCHITECTURE.md`.

use std::fs;
use std::path::{Path, PathBuf};

/// Files allowed to contain `unsafe`, relative to the repository root,
/// with the number of `unsafe` keywords each holds (see
/// [`count_unsafe`]): the FFI modules, the GPU and SDL backends,
/// `core::sys`, the measured speed shortcuts and the tests that call C
/// callbacks or compare with the C library.
const ALLOWED: &[(&str, usize)] = &[
    ("src/app/meta_data.rs", 1),
    ("src/app/system_data.rs", 1),
    ("src/core/audio/sdl.rs", 19),
    ("src/core/backend/gl.rs", 23),
    ("src/core/backend/gl/screen_effects.rs", 8),
    ("src/core/backend/gl_legacy.rs", 2),
    ("src/core/backend/gl_legacy/ffi.rs", 54),
    ("src/core/backend/sdl.rs", 7),
    ("src/core/backend/vulkan.rs", 9),
    ("src/core/backend/vulkan/context.rs", 12),
    ("src/core/backend/vulkan/effects.rs", 11),
    ("src/core/backend/vulkan/painter.rs", 27),
    ("src/core/backend/vulkan/swapchain.rs", 4),
    ("src/core/backend/vulkan/tests.rs", 5),
    ("src/core/cec_input.rs", 21),
    ("src/core/cec_input/libcec.rs", 12),
    ("src/core/cec_input/tests.rs", 2),
    ("src/core/components/video_vlc_component/ffi.rs", 39),
    ("src/core/guis/gui_text_edit_popup_keyboard/tests.rs", 1),
    ("src/core/input_manager/tests.rs", 1),
    ("src/core/perf_stats.rs", 13),
    ("src/core/renderer/software.rs", 11),
    ("src/core/renderer/software/simd.rs", 16),
    ("src/core/resources/font.rs", 11),
    ("src/core/sys/ifaddrs.rs", 10),
    ("src/core/sys/ioctl.rs", 10),
    ("src/core/sys/mmap.rs", 10),
    ("src/core/sys/mod.rs", 6),
    ("src/core/sys/process.rs", 4),
    ("src/core/sys/signal.rs", 3),
    ("src/core/sys/time.rs", 2),
    ("src/core/utils/c_num/tests.rs", 5),
    ("src/core/utils/time_util.rs", 12),
    ("src/core/video/ffmpeg_sys.rs", 12),
];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// `src` with its comments, string and character literals blanked out.
fn code_only(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let mut i = 0;
    while i < b.len() {
        let rest = &b[i..];
        let prev_ident = i > 0 && ident(b[i - 1]);
        if rest.starts_with(b"//") {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
        } else if rest.starts_with(b"/*") {
            let mut depth = 0;
            while i < b.len() {
                if b[i..].starts_with(b"/*") {
                    depth += 1;
                    i += 2;
                } else if b[i..].starts_with(b"*/") {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    i += 1;
                }
            }
        } else if !prev_ident && raw_string_start(rest).is_some() {
            let (prefix, hashes) = raw_string_start(rest).unwrap();
            i += prefix;
            let mut end = Vec::from(&b"\""[..]);
            end.extend(std::iter::repeat_n(b'#', hashes));
            while i < b.len() && !b[i..].starts_with(&end) {
                i += 1;
            }
            i += end.len();
            out.extend_from_slice(b"\"\"");
        } else if b[i] == b'"' || (!prev_ident && matches!(rest, [b'b' | b'c', b'"', ..])) {
            i += if b[i] == b'"' { 1 } else { 2 };
            while i < b.len() && b[i] != b'"' {
                i += if b[i] == b'\\' { 2 } else { 1 };
            }
            i += 1;
            out.extend_from_slice(b"\"\"");
        } else if b[i] == b'\'' && char_literal_len(rest).is_some() {
            i += char_literal_len(rest).unwrap();
            out.extend_from_slice(b"' '");
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `r"`, `r#"`, `br"`, `cr##"`...: the length of the opening and its `#`s.
fn raw_string_start(s: &[u8]) -> Option<(usize, usize)> {
    let mut i = usize::from(matches!(s.first(), Some(b'b' | b'c')));
    if s.get(i) != Some(&b'r') {
        return None;
    }
    i += 1;
    let hashes = s[i..].iter().take_while(|&&c| c == b'#').count();
    i += hashes;
    (s.get(i) == Some(&b'"')).then_some((i + 1, hashes))
}

/// The length of the character literal at the start of `s` (`'a'`,
/// `'\n'`, `'\u{1F600}'`, `'é'`), `None` for a lifetime.
fn char_literal_len(s: &[u8]) -> Option<usize> {
    if s.get(1) == Some(&b'\\') {
        let end = s[2..].iter().position(|&c| c == b'\'')?;
        return Some(end + 3);
    }
    let text = std::str::from_utf8(&s[1..s.len().min(6)])
        .unwrap_or_else(|e| std::str::from_utf8(&s[1..1 + e.valid_up_to()]).unwrap_or_default());
    let c = text.chars().next()?;
    (s.get(1 + c.len_utf8()) == Some(&b'\'')).then_some(c.len_utf8() + 2)
}

/// The `unsafe` keywords of `code` (whole words).
fn count_unsafe(code: &str) -> usize {
    code.match_indices("unsafe")
        .filter(|(at, _)| {
            let before = code[..*at].bytes().next_back();
            let after = code[at + 6..].bytes().next();
            let ident = |c: Option<u8>| c.is_some_and(|c| c.is_ascii_alphanumeric() || c == b'_');
            !ident(before) && !ident(after)
        })
        .count()
}

fn has_unsafe(code: &str) -> bool {
    count_unsafe(code) > 0
}

#[test]
fn unsafe_only_in_allowed_files() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    rust_files(&root.join("src"), &mut files);
    rust_files(&root.join("tests"), &mut files);
    files.push(root.join("build.rs"));
    let mut found = Vec::new();
    let mut counts = Vec::new();
    let mut allowing = Vec::new();
    for path in &files {
        let text = fs::read_to_string(path).unwrap();
        let code = code_only(&text);
        let rel = path.strip_prefix(root).unwrap().to_string_lossy();
        let rel = rel.replace('\\', "/");
        if code.contains("allow(unsafe_code)") {
            allowing.push(rel.clone());
        }
        let n = count_unsafe(&code);
        if n > 0 {
            counts.push((rel.clone(), n));
            found.push(rel);
        }
    }
    found.sort();
    allowing.sort();
    assert_eq!(
        allowing, found,
        "the files that allow unsafe_code and the files that contain unsafe code differ"
    );
    let new: Vec<_> = found
        .iter()
        .filter(|f| !ALLOWED.iter().any(|(a, _)| a == f))
        .collect();
    let gone: Vec<_> = ALLOWED
        .iter()
        .map(|(f, _)| f)
        .filter(|f| !found.iter().any(|g| g == *f))
        .collect();
    assert!(
        new.is_empty(),
        "unsafe code in files outside the allow list (use the safe helpers of core::sys, \
         or extend the list with a reviewed justification): {new:?}"
    );
    assert!(
        gone.is_empty(),
        "these files no longer contain unsafe code: remove them from ALLOWED: {gone:?}"
    );
    let mut more = Vec::new();
    let mut fewer = Vec::new();
    for (file, n) in &counts {
        if let Some(&(_, allowed)) = ALLOWED.iter().find(|(a, _)| a == file) {
            if *n > allowed {
                more.push(format!("{file}: {n} (baseline {allowed})"));
            } else if *n < allowed {
                fewer.push(format!("(\"{file}\", {n}),"));
            }
        }
    }
    assert!(
        more.is_empty(),
        "new unsafe code in allowed files (each `unsafe` needs a reviewed reason, see the \
         unsafe policy): {more:?}"
    );
    assert!(
        fewer.is_empty(),
        "unsafe code was removed: lower the baselines of ALLOWED to {fewer:?}"
    );
}

#[test]
fn code_only_strips_comments_and_literals() {
    let code = code_only(
        "// unsafe\n/* unsafe /* nested */ unsafe */ let a = \"unsafe\"; \
         let b = r#\"unsafe\"#; let c = b\"un\\\"safe\"; let d = 'u'; fn f<'a>() {}",
    );
    assert!(!has_unsafe(&code), "{code}");
    assert!(code.contains("fn f<'a>"));
    assert!(has_unsafe(&code_only("x; unsafe { y }")));
    assert!(!has_unsafe(&code_only("let not_unsafe = unsafe_code;")));
    assert_eq!(
        count_unsafe(&code_only(
            "unsafe extern \"C\" {} unsafe fn f() { unsafe { g() } } type F = unsafe fn(); \
             // unsafe\n#[allow(unsafe_code)] unsafe impl Send for X {}"
        )),
        5
    );
}
