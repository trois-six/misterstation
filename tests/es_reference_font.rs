//! Differential tests of text layout and SVG sizing against the reference
//! EmulationStation: `Font` metrics through FreeType (`sizeText`,
//! `sizeCodePoint`, `wrapText`, `sizeWrappedText`,
//! `getWrappedTextCursorOffset`, `getHeight`, `getLetterHeight`) and the
//! vertices of `buildTextCache` (positions, atlas coordinates, colors) for
//! ES's fonts, the carbon theme's font and the system fallback fonts; and
//! `TextureData`'s SVG rasterization: sizes and pixels. Skipped when the
//! reference is not built (see `docs/es-reference.md`).

mod es_reference;

use es_reference::{Diff, Harness, carbon_theme_dir, fmt_f, fmt_v2, iterations, rng};
use misterstation::core::resources::font::{Alignment, Font};
use misterstation::core::resources::texture_data::{self, TextureData};
use rand::Rng;
use rand::rngs::StdRng;
use rand::seq::IndexedRandom;

const PIECES: &[&str] = &[
    "a",
    "W",
    "i",
    "The ",
    "quick ",
    "brown ",
    "fox ",
    "jumps",
    " ",
    "  ",
    "\n",
    "-",
    ".",
    ",",
    "(USA)",
    "é",
    "Ü",
    "ß",
    "€",
    "あ",
    "漢字",
    "한",
    "Ж",
    "😀",
    "\u{2003}",
    "supercalifragilistic",
    "1942",
    "!",
    "?",
    "\t",
];

/// The porting-notes entry of the bundled fallback fonts (T4).
const BUNDLED_FONTS: &str = "core-resources Bundled fallback fonts (Batocera T4)";

fn random_text(rng: &mut StdRng) -> String {
    (0..rng.random_range(0..10))
        .map(|_| *PIECES.choose(rng).unwrap())
        .collect()
}

fn fonts() -> Vec<String> {
    vec![
        ":/opensans_hebrew_condensed_regular.ttf".to_owned(),
        ":/opensans_hebrew_condensed_light.ttf".to_owned(),
        carbon_theme_dir()
            .join("art/Cabin-Bold.ttf")
            .to_str()
            .unwrap()
            .to_owned(),
    ]
}

/// ES's `Renderer::convertColor` (RGBA to the GL21 backend's ABGR): ES
/// stores converted colors in its text caches, MiSTerStation converts in
/// the backend.
fn convert_color(c: u32) -> u32 {
    let (r, g, b, a) = (c >> 24, (c >> 16) & 255, (c >> 8) & 255, c & 255);
    (a << 24) | (b << 16) | (g << 8) | r
}

/// Whether ES's `wrapText(text, max_width)` loops forever (documented
/// deviation: a line whose first character is wider than the box and not
/// whitespace gives a cut of 0). Simulated with our glyph advances, which
/// the comparisons check against ES's.
fn es_wrap_hangs(font: &Font, text: &str, max_width: f32) -> bool {
    use misterstation::core::utils::string_util::{chars2_unicode, prev_cursor};
    if max_width <= 0.0 {
        return false;
    }
    let is_white_space = |c: u32| [0x20, 0x0A, 0x09, 0x0B, 0x0C, 0x0D].contains(&c);
    let mut text = text.to_owned();
    while !text.is_empty() {
        let (mut cursor, mut line_width, mut last_white_space) = (0usize, 0.0f32, 0usize);
        while line_width < max_width && cursor < text.len() {
            let c = chars2_unicode(&text, &mut cursor);
            line_width += font.size_code_point(c, 1.5).x;
            if is_white_space(c) {
                last_white_space = cursor;
            }
            if c == 0x0A {
                line_width = 0.0;
            }
        }
        if cursor == text.len() && line_width <= max_width {
            return false;
        }
        let cut = if last_white_space != 0 {
            last_white_space
        } else {
            prev_cursor(&text, cursor)
        };
        if cut == 0 {
            return true;
        }
        text.drain(..cut);
    }
    false
}

#[test]
fn font_metrics() {
    let Some(mut es) = Harness::start() else {
        return;
    };
    let mut diff = Diff::new("Font");
    let mut rng = rng();
    let fonts = fonts();
    let sizes = [8, 12, 16, 24, 36, 48, 72, 100];

    for font in &fonts {
        for size in sizes {
            let s = size.to_string();
            let f = Font::get(size, font);
            for ls in [1.0f32, 1.5, 2.0] {
                diff.eq(
                    format!("getHeight({font}, {size}, {ls})"),
                    es.ok1("font.height", &[font, &s, &fmt_f(ls)]),
                    fmt_f(f.get_height(ls)),
                );
            }
            diff.eq(
                format!("getLetterHeight({font}, {size})"),
                es.ok1("font.letterheight", &[font, &s]),
                fmt_f(f.get_letter_height()),
            );
            for cp in [
                32u32, 65, 87, 105, 233, 0x20AC, 0x3042, 0x1F600, 0x10FFFF, 0,
            ] {
                diff.eq(
                    format!("sizeCodePoint({font}, {size}, {cp:#x})"),
                    es.ok1("font.sizecodepoint", &[font, &s, &cp.to_string(), "1.5"]),
                    {
                        let v = f.size_code_point(cp, 1.5);
                        fmt_v2(v.x, v.y)
                    },
                );
            }
        }
    }

    for _ in 0..iterations(300) {
        let font = fonts.choose(&mut rng).unwrap();
        let size = *sizes.choose(&mut rng).unwrap();
        let s = size.to_string();
        let text = random_text(&mut rng);
        let ls = *[1.0f32, 1.5, 1.25].choose(&mut rng).unwrap();
        let x_len = *[0.0f32, 1.0, 40.0, 100.0, 250.0, 1000.0]
            .choose(&mut rng)
            .unwrap();
        // a fresh font per request on both sides: the atlas holds the same
        // glyphs in the same order
        let f = || Font::get(size, font);
        // documented deviation (T4): a Hangul syllable, missing from ES's
        // system fallback fonts here, is drawn from the bundled Hangul font
        let bundled = text.chars().any(|c| ('\u{AC00}'..='\u{D7A3}').contains(&c));

        if es_wrap_hangs(&f(), &text, x_len) {
            let ours = f().wrap_text(&text, x_len);
            diff.record_deviation(
                "core-resources ES bugs fixed: wrapText hangs on a first character wider than the box",
                format!(
                    "wrapText({font}, {size}, {text:?}, {x_len}): ES loops forever, ours {ours:?}"
                ),
            );
            continue;
        }
        let v = f().size_text(&text, ls);
        diff.eq_or_deviation(
            format!("sizeText({font}, {size}, {text:?}, {ls})"),
            es.ok1("font.size", &[font, &s, &text, &fmt_f(ls)]),
            fmt_v2(v.x, v.y),
            bundled,
            BUNDLED_FONTS,
        );
        diff.eq_or_deviation(
            format!("wrapText({font}, {size}, {text:?}, {x_len})"),
            es.ok1("font.wrap", &[font, &s, &text, &fmt_f(x_len)]),
            f().wrap_text(&text, x_len),
            bundled,
            BUNDLED_FONTS,
        );
        let v = f().size_wrapped_text(&text, x_len, ls);
        diff.eq_or_deviation(
            format!("sizeWrappedText({font}, {size}, {text:?}, {x_len}, {ls})"),
            es.ok1(
                "font.sizewrapped",
                &[font, &s, &text, &fmt_f(x_len), &fmt_f(ls)],
            ),
            fmt_v2(v.x, v.y),
            bundled,
            BUNDLED_FONTS,
        );
        let cursor = rng.random_range(0..=text.len());
        // With x_len <= 0, wrapText returns "" and ES walks its cursor past
        // the end of that empty string (undefined behavior): only positive
        // widths are comparable (ES's TextEditComponent never passes 0).
        if x_len > 0.0 && text.is_char_boundary(cursor) {
            let v = f().get_wrapped_text_cursor_offset(&text, x_len, cursor, ls);
            diff.eq_or_deviation(
                format!("getWrappedTextCursorOffset({font}, {size}, {text:?}, {x_len}, {cursor})"),
                es.ok1(
                    "font.cursoroffset",
                    &[
                        font,
                        &s,
                        &text,
                        &fmt_f(x_len),
                        &cursor.to_string(),
                        &fmt_f(ls),
                    ],
                ),
                fmt_v2(v.x, v.y),
                bundled,
                BUNDLED_FONTS,
            );
        }

        // buildTextCache
        let (alignment, align_name) = *[
            (Alignment::Left, "left"),
            (Alignment::Center, "center"),
            (Alignment::Right, "right"),
        ]
        .choose(&mut rng)
        .unwrap();
        let color: u32 = *[0xFFFF_FFFF, 0x1234_5678, 0x0000_00FF]
            .choose(&mut rng)
            .unwrap();
        let (ox, oy) = (
            rng.random_range(-50.0f32..50.0),
            rng.random_range(0.0f32..100.0),
        );
        let (ox, oy) = (
            fmt_f(ox).parse::<f32>().unwrap(),
            fmt_f(oy).parse::<f32>().unwrap(),
        );
        let theirs = es.ok(
            "font.cache",
            &[
                font,
                &s,
                &text,
                &fmt_f(ox),
                &fmt_f(oy),
                &format!("{color:08X}"),
                &fmt_f(x_len),
                align_name,
                &fmt_f(ls),
            ],
        );
        let cache = f().build_text_cache(
            &text,
            misterstation::core::math::Vec2::new(ox, oy),
            color,
            x_len,
            alignment,
            ls,
        );
        let mut ours = vec![fmt_v2(cache.metrics.size.x, cache.metrics.size.y)];
        // (the coordinates in ES's 2048x512 atlas: MiSTerStation's atlases
        // grow from 64 rows, with the same texels)
        for list in cache.vertex_lists_in_es_atlas() {
            let mut line = format!("list {}", list.len());
            for v in list {
                line += &format!(
                    " | {} {} {:08X}",
                    fmt_v2(v.pos.x, v.pos.y),
                    fmt_v2(v.tex.x, v.tex.y),
                    convert_color(v.col)
                );
            }
            ours.push(line);
        }
        diff.eq_or_deviation(
            format!(
                "buildTextCache({font}, {size}, {text:?}, {ox} {oy}, {x_len}, {align_name}, {ls})"
            ),
            theirs,
            ours,
            bundled,
            BUNDLED_FONTS,
        );
    }

    diff.finish();
}

#[test]
fn svg_size() {
    let Some(mut es) = Harness::start() else {
        return;
    };
    let mut diff = Diff::new("TextureData (SVG size)");
    let mut svgs: Vec<String> =
        std::fs::read_dir(format!("{}/resources", env!("CARGO_MANIFEST_DIR")))
            .unwrap()
            .map(|e| e.unwrap().path().to_str().unwrap().to_owned())
            .filter(|p| p.ends_with(".svg"))
            .collect();
    for dir in ["art", "art/logo", "art/controller"] {
        if let Ok(entries) = std::fs::read_dir(carbon_theme_dir().join(dir)) {
            let mut files: Vec<String> = entries
                .map(|e| e.unwrap().path().to_str().unwrap().to_owned())
                .filter(|p| p.ends_with(".svg"))
                .collect();
            files.sort();
            svgs.extend(files.into_iter().take(15));
        }
    }
    svgs.sort();
    for path in &svgs {
        for (w, h) in [
            (0.0f32, 0.0f32),
            (0.0, 48.0),
            (64.0, 0.0),
            (100.0, 37.5),
            (13.0, 7.0),
        ] {
            let theirs = es.ok("texture.svgsize", &[path, &fmt_f(w), &fmt_f(h)]);
            let td = TextureData::new(false);
            td.init_from_path(path);
            if w != 0.0 || h != 0.0 {
                td.set_source_size(w, h);
            }
            let ok = td.load();
            diff.eq(
                format!("SVG {path} at {w}x{h}"),
                theirs,
                vec![
                    es_reference::fmt_b(ok),
                    td.width().to_string(),
                    td.height().to_string(),
                    fmt_f(td.source_width()),
                    fmt_f(td.source_height()),
                ],
            );
        }
    }
    diff.finish();
}

/// Every `.svg` file under `dir`, sorted.
fn svg_files(dir: &std::path::Path, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<std::path::PathBuf> = entries.map(|e| e.unwrap().path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            svg_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "svg") {
            out.push(path.to_str().unwrap().to_owned());
        }
    }
}

/// `TextureData::initSVGFromMemory`'s pixels (nanosvg's parser and
/// rasterizer, then the vertical flip), byte for byte, for every SVG of
/// MiSTerStation's resources and of the carbon theme, at their own size
/// and at the heights the views and menus ask for.
#[test]
fn svg_pixels() {
    let Some(mut es) = Harness::start() else {
        return;
    };
    let mut diff = Diff::new("TextureData (SVG pixels)");
    let mut svgs = Vec::new();
    svg_files(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("resources"),
        &mut svgs,
    );
    svg_files(&carbon_theme_dir(), &mut svgs);
    assert!(svgs.len() > 100, "{} SVG files", svgs.len());
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("pixels.rgba");
    let out = out.to_str().unwrap();
    for path in &svgs {
        let data = std::fs::read(path).unwrap();
        for h in [0.0f32, 7.0, 21.6, 37.5, 48.0, 300.0] {
            let theirs = es.ok("texture.svgpixels", &[path, "0", &fmt_f(h), out]);
            let ours = texture_data::rasterize_svg(&data, h);
            let Some(ours) = ours else {
                diff.eq(
                    format!("SVG {path} at height {h}"),
                    theirs,
                    vec!["0".into()],
                );
                continue;
            };
            let size = vec![
                "1".to_owned(),
                ours.width.to_string(),
                ours.height.to_string(),
            ];
            if !diff.eq(format!("SVG {path} at height {h}: size"), theirs, size) {
                continue;
            }
            let es_pixels = std::fs::read(out).unwrap();
            assert_eq!(es_pixels.len(), ours.pixels.len(), "{path} at {h}");
            let differing = es_pixels
                .as_chunks::<4>()
                .0
                .iter()
                .zip(ours.pixels.as_chunks::<4>().0)
                .filter(|(a, b)| a != b)
                .count();
            // nanosvg's arithmetic is reproduced, but sinf, cosf, tanf,
            // acosf, atan2f and pow are the C library's: against the
            // x86-64 glibc harness, the port built with another C library
            // (musl, the DE10-Nano's) may round an arc, a rotation or a
            // round join differently by a few pixels, as ES built there
            // would
            let other_libm = !cfg!(all(target_arch = "x86_64", target_env = "gnu"));
            diff.eq_or_deviation(
                format!("SVG {path} at height {h}: differing pixels"),
                0,
                differing,
                other_libm && differing <= 16,
                "core-resources: nanosvg uses the platform's C math functions (x86-64 glibc harness, musl target)",
            );
        }
    }
    diff.finish();
}
