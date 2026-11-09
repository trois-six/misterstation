//! Ratchet on `unsafe` code: only the files of [`ALLOWED`] may contain the
//! `unsafe` keyword (blocks, `unsafe fn`, `unsafe impl`, `unsafe extern`),
//! and every file of the list must still contain some, so the list only
//! shrinks. Comments and string literals are ignored. See the "Unsafe
//! policy" section of `docs/ARCHITECTURE.md`.

use std::fs;
use std::path::{Path, PathBuf};

/// Files allowed to contain `unsafe`, relative to the repository root.
const ALLOWED: &[&str] = &[
    "src/app/api_system.rs",
    "src/app/collection_system_manager.rs",
    "src/app/components/rating_component.rs",
    "src/app/content_installer.rs",
    "src/app/es_main.rs",
    "src/app/es_main/tests.rs",
    "src/app/guis/gui_image_viewer/pdf.rs",
    "src/app/guis/gui_menu/batocera.rs",
    "src/app/guis/gui_meta_data_ed.rs",
    "src/app/guis/gui_net_play.rs",
    "src/app/meta_data.rs",
    "src/app/mister/command.rs",
    "src/app/mister/framebuffer.rs",
    "src/app/mister/launcher.rs",
    "src/app/mister/power.rs",
    "src/app/mister/sys.rs",
    "src/app/mister/system/bluetooth.rs",
    "src/app/mister/system/cifs.rs",
    "src/app/mister/system/dbus.rs",
    "src/app/mister/system/ini.rs",
    "src/app/mister/system/input_map/identity.rs",
    "src/app/mister/system/mod.rs",
    "src/app/mister/system/net.rs",
    "src/app/mister/system/netconfig.rs",
    "src/app/mister/system/root_rw.rs",
    "src/app/mister/system/services.rs",
    "src/app/mister/system/storage.rs",
    "src/app/mister/system/time.rs",
    "src/app/mister/system/update/clock.rs",
    "src/app/mister/system/update/linux.rs",
    "src/app/mister/system/update/mod.rs",
    "src/app/mister/system/update/space.rs",
    "src/app/mister/system/worker.rs",
    "src/app/mister/system/wpa.rs",
    "src/app/scraper_cmd_line.rs",
    "src/app/scrapers/screen_scraper_extensions.rs",
    "src/app/services/http_api.rs",
    "src/app/services/http_server.rs",
    "src/app/services/menu.rs",
    "src/app/system_data.rs",
    "src/app/volume_control.rs",
    "src/core/audio/alsa_ctl.rs",
    "src/core/audio/alsa_pcm.rs",
    "src/core/audio/linux.rs",
    "src/core/audio/mraudio.rs",
    "src/core/audio/sdl.rs",
    "src/core/backend/desktop_window.rs",
    "src/core/backend/evdev.rs",
    "src/core/backend/evdev_kbd.rs",
    "src/core/backend/fbdev.rs",
    "src/core/backend/gl.rs",
    "src/core/backend/gl/screen_effects.rs",
    "src/core/backend/gl_legacy.rs",
    "src/core/backend/gl_legacy/ffi.rs",
    "src/core/backend/gpu.rs",
    "src/core/backend/sdl.rs",
    "src/core/backend/vulkan.rs",
    "src/core/backend/vulkan/context.rs",
    "src/core/backend/vulkan/effects.rs",
    "src/core/backend/vulkan/painter.rs",
    "src/core/backend/vulkan/swapchain.rs",
    "src/core/backend/vulkan/tests.rs",
    "src/core/cec_input.rs",
    "src/core/cec_input/libcec.rs",
    "src/core/cec_input/tests.rs",
    "src/core/components/system_status.rs",
    "src/core/components/video_player_component.rs",
    "src/core/components/video_vlc_component.rs",
    "src/core/components/web_image_component.rs",
    "src/core/components/window_overlays.rs",
    "src/core/gun_manager.rs",
    "src/core/gun_manager/tests.rs",
    "src/core/guis/gui_text_edit_popup_keyboard/tests.rs",
    "src/core/input_manager/tests.rs",
    "src/core/locale.rs",
    "src/core/perf_stats.rs",
    "src/core/platform.rs",
    "src/core/power_saver.rs",
    "src/core/renderer/software.rs",
    "src/core/resources/font.rs",
    "src/core/scripting.rs",
    "src/core/settings.rs",
    "src/core/text_to_speech.rs",
    "src/core/theme_data.rs",
    "src/core/theme_data/environment.rs",
    "src/core/utils/file_system_util.rs",
    "src/core/utils/pugixml.rs",
    "src/core/utils/thread_pool.rs",
    "src/core/utils/time_util.rs",
    "src/core/video/audio_out.rs",
    "src/core/video/ffmpeg_sys.rs",
    "src/core/wait_fds.rs",
    "tests/es_reference_data.rs",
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

fn has_unsafe(code: &str) -> bool {
    code.match_indices("unsafe").any(|(at, _)| {
        let before = code[..at].bytes().next_back();
        let after = code[at + 6..].bytes().next();
        let ident = |c: Option<u8>| c.is_some_and(|c| c.is_ascii_alphanumeric() || c == b'_');
        !ident(before) && !ident(after)
    })
}

#[test]
fn unsafe_only_in_allowed_files() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    rust_files(&root.join("src"), &mut files);
    rust_files(&root.join("tests"), &mut files);
    files.push(root.join("build.rs"));
    let mut found = Vec::new();
    for path in &files {
        let text = fs::read_to_string(path).unwrap();
        if has_unsafe(&code_only(&text)) {
            let rel = path.strip_prefix(root).unwrap().to_string_lossy();
            found.push(rel.replace('\\', "/"));
        }
    }
    found.sort();
    let new: Vec<_> = found
        .iter()
        .filter(|f| !ALLOWED.contains(&f.as_str()))
        .collect();
    let gone: Vec<_> = ALLOWED
        .iter()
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
}
