//! Port of `es-core/src/resources/Font.{h,cpp}` and its `TextCache`.
//!
//! A TrueType Font renderer that uses FreeType. The library is automatically
//! initialized when it's needed.
//!
//! Glyphs are rendered by FreeType itself (2.13, built from the sources
//! bundled by `freetype-sys-nopng`) with ES's exact calls,
//! `FT_Set_Pixel_Sizes(face, 0, size)` and
//! `FT_Load_Char(face, c, FT_LOAD_RENDER)`, so bitmap sizes, bearings and
//! advances, and with them every layout ES derives from them
//! (`getHeight()` is the tallest glyph bitmap times the line spacing), are
//! the same. Atlases are 1 byte per texel alpha textures.
//!
//! The fallback fonts are ES's chain (`getFallbackFontPaths`), or
//! Batocera's while a Batocera-format theme is the UI theme or on a
//! Batocera installation (see [`set_batocera_theme_fonts`]).
//!
//! Fonts are main-thread objects shared as `Rc<Font>`; their mutable state
//! (glyph cache, atlases, face cache) sits behind a `RefCell` so every method
//! takes `&self` like ES's (mostly non-const) methods on a `shared_ptr`.

#![allow(unsafe_code)]

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::hash::BuildHasherDefault;
use std::rc::{Rc, Weak};

use freetype_sys_nopng as ft;

use super::resource_manager::{self, IReloadable, ResourceData};
use super::rtl;
use crate::core::locale;
use crate::core::math::{Vec2, Vec2i};
use crate::core::renderer::{self, TextureRef, TextureType, Vertex};
use crate::core::theme_data::{ThemeElement, theme_flags};
use crate::core::utils::fx_hasher::FxHasher;
use crate::core::utils::{file_system_util, string_util};

fn min_screen_dimension() -> f32 {
    renderer::get_screen_height().min(renderer::get_screen_width()) as f32
}

/// `FONT_SIZE_MINI`.
pub fn font_size_mini() -> u32 {
    (0.030f32 * min_screen_dimension()) as u32
}

/// `FONT_SIZE_SMALL`.
pub fn font_size_small() -> u32 {
    (0.035f32 * min_screen_dimension()) as u32
}

/// `FONT_SIZE_MEDIUM`.
pub fn font_size_medium() -> u32 {
    (0.045f32 * min_screen_dimension()) as u32
}

/// `FONT_SIZE_LARGE`.
pub fn font_size_large() -> u32 {
    (0.085f32 * min_screen_dimension()) as u32
}

/// `FONT_PATH_LIGHT`.
pub const FONT_PATH_LIGHT: &str = ":/opensans_hebrew_condensed_light.ttf";
/// `FONT_PATH_REGULAR`.
pub const FONT_PATH_REGULAR: &str = ":/opensans_hebrew_condensed_regular.ttf";
/// Batocera's Linux `FONT_PATH_REGULAR` and `FONT_PATH_LIGHT` (Ubuntu
/// Condensed 0.83, the same file as Batocera's): what ES's default font
/// paths load on a Batocera installation (see [`Font::get`]).
pub const FONT_PATH_BATOCERA: &str = ":/ubuntu_condensed.ttf";
/// Batocera's Hebrew fallback font (Rubik Regular 2.000, the file Batocera
/// ships): the last font of Batocera's fallback chain (see
/// [`set_batocera_theme_fonts`]); ES's chain takes Hebrew from ES's own
/// menu font.
pub const FONT_PATH_BATOCERA_HEBREW: &str = ":/Rubik-Regular.ttf";

/// The file loaded for `path`: on a Batocera installation (`batocera`,
/// `ThemeEnvironment::batocera_fonts`) ES's default font paths are
/// Batocera's default font, [`FONT_PATH_BATOCERA`] (its Linux
/// `FONT_PATH_REGULAR` and `FONT_PATH_LIGHT`, the regular and light fonts
/// alike); any other path, and every path elsewhere, is kept.
fn default_font_file(path: &str, batocera: bool) -> &str {
    if batocera && (path == FONT_PATH_REGULAR || path == FONT_PATH_LIGHT) {
        FONT_PATH_BATOCERA
    } else {
        path
    }
}

/// ES's default `lineSpacing` argument.
pub const DEFAULT_LINE_SPACING: f32 = 1.5;

/// `enum Alignment`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Alignment {
    #[default]
    Left,
    /// centers both horizontally and vertically
    Center,
    Right,
    Top,
    Bottom,
}

impl Alignment {
    /// The alignment of a menu label (Batocera, T3): `Left`, `Right` with
    /// a right-to-left UI language.
    #[inline]
    pub fn start() -> Alignment {
        if locale::is_rtl() {
            Alignment::Right
        } else {
            Alignment::Left
        }
    }
}

/// `Font::FontTexture::textureSize`.
const TEXTURE_SIZE: Vec2i = Vec2i::new(2048, 512);

/// The height an atlas is created with (see [`FontTexture::height`]).
const INITIAL_ATLAS_HEIGHT: i32 = 64;

/// `mTextures.reserve(10)`: ES refuses to grow the atlas vector past its
/// capacity.
const MAX_TEXTURES: usize = 10;

/// A texture slot shared with the [`TextCache`]s built from it: ES's
/// `unsigned int* textureIdPtr`, which follows the texture across
/// unload/reload (game launches).
type TextureSlot = Rc<RefCell<Option<TextureRef>>>;

thread_local! {
    /// `Font::sLibrary`.
    static LIBRARY: Cell<ft::FT_Library> = const { Cell::new(std::ptr::null_mut()) };
    /// `Font::sFontMap`, also keyed by the fallback chain (see
    /// [`set_batocera_theme_fonts`]).
    static FONT_MAP: RefCell<HashMap<(String, i32, FallbackFonts), Weak<Font>>> =
        RefCell::new(HashMap::new());
    /// The canonical path of each font path [`Font::get`] was given (see
    /// [`canonical_font_path`]).
    static CANONICAL_PATHS: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
}

/// Font paths whose canonical path is remembered; past this, the cache
/// starts over. A theme names a handful of font files (carbon: 5), each
/// asked for by every text of every view and menu.
const CANONICAL_PATHS_MAX: usize = 64;

/// `getCanonicalPath(path)` for [`Font::get`], remembered per path: ES
/// canonicalizes the path on every call, one `lstat` per path component
/// (a theme's text elements ask for their font hundreds of times while a
/// theme loads, and every menu row asks again). The paths of a running
/// frontend's fonts don't change; the cache holds at most
/// [`CANONICAL_PATHS_MAX`] paths (a few KB).
fn canonical_font_path(path: &str) -> String {
    if let Some(canonical) = CANONICAL_PATHS.with_borrow(|c| c.get(path).cloned()) {
        return canonical;
    }
    let canonical = file_system_util::get_canonical_path(path);
    CANONICAL_PATHS.with_borrow_mut(|c| {
        if c.len() >= CANONICAL_PATHS_MAX {
            c.clear();
        }
        c.insert(path.to_owned(), canonical.clone());
    });
    canonical
}

/// `Font::FontTexture`.
struct FontTexture {
    texture: TextureSlot,
    /// ES's size: glyphs are placed in it as ES places them.
    texture_size: Vec2i,
    /// Deliberate difference (memory): the rows the texture really has, a
    /// power of two from [`INITIAL_ATLAS_HEIGHT`] up to ES's 512, grown
    /// when a glyph is placed below them ([`FontInner::grow_atlas`]). ES
    /// allocates each atlas at 2048x512 (1 MB of alpha), most of it
    /// never written: a screen's fonts hold a few rows of glyphs each.
    /// The texture coordinates are computed against it; their texels, and
    /// so the pixels drawn, are ES's.
    height: i32,

    write_pos: Vec2i,
    row_height: i32,
}

impl FontTexture {
    fn new() -> Self {
        FontTexture {
            texture: Rc::new(RefCell::new(None)),
            texture_size: TEXTURE_SIZE,
            height: INITIAL_ATLAS_HEIGHT,
            write_pos: Vec2i::new(0, 0),
            row_height: 0,
        }
    }

    /// The size the texture coordinates of its glyphs are relative to:
    /// the texture's.
    fn uv_size(&self) -> Vec2i {
        Vec2i::new(self.texture_size.x, self.height)
    }

    /// `findEmpty`: shelf packing, 1px between glyphs and rows.
    fn find_empty(&mut self, size: Vec2i) -> Option<Vec2i> {
        if size.x >= self.texture_size.x || size.y >= self.texture_size.y {
            return None;
        }

        if self.write_pos.x + size.x >= self.texture_size.x
            && self.write_pos.y + self.row_height + size.y + 1 < self.texture_size.y
        {
            // row full, but it should fit on the next row
            // move cursor to next row
            self.write_pos = Vec2i::new(0, self.write_pos.y + self.row_height + 1); // leave 1px of space between glyphs
            self.row_height = 0;
        }

        if self.write_pos.x + size.x >= self.texture_size.x
            || self.write_pos.y + size.y >= self.texture_size.y
        {
            // nope, still won't fit
            return None;
        }

        let cursor_out = self.write_pos;
        self.write_pos.x += size.x + 1; // leave 1px of space between glyphs

        if size.y > self.row_height {
            self.row_height = size.y;
        }

        Some(cursor_out)
    }

    /// `initTexture`: initializes the texture according to this
    /// FontTexture's settings. `owner` is the font, the texture its
    /// `index`th atlas.
    fn init_texture(&self, owner: &Weak<RefCell<FontInner>>, index: usize) {
        let size = self.uv_size();
        let texture = renderer::create_texture(
            TextureType::Alpha,
            false,
            false,
            size.x as u32,
            size.y as u32,
            None,
        );
        // ES's atlases live in VRAM only (`updateTexture` of each glyph);
        // the glyphs are rendered again after an unload (`rebuildTextures`):
        // a GPU backend drops the RAM copy once uploaded. A CPU reader (a
        // text's glow) gets it back, its glyphs rendered again.
        let owner = owner.clone();
        texture.release_after_upload_with(Box::new(move || {
            owner.upgrade()?.try_borrow_mut().ok()?.atlas_texels(index)
        }));
        *self.texture.borrow_mut() = Some(texture);
    }

    /// `deinitTexture`: deinitializes the texture if any exists.
    fn deinit_texture(&self) {
        *self.texture.borrow_mut() = None;
    }
}

impl Drop for FontTexture {
    fn drop(&mut self) {
        self.deinit_texture();
    }
}

/// The bytes of a font file a face reads from.
enum FaceData {
    /// ES's `ResourceData`, read for the face (the font itself).
    Owned(ResourceData),
    /// A fallback font file, mapped once per path and shared by every font
    /// size (item B8 of the Batocera report).
    Shared(Rc<SharedFontFile>),
}

impl FaceData {
    fn as_slice(&self) -> &[u8] {
        match self {
            FaceData::Owned(data) => data.as_slice(),
            FaceData::Shared(file) => file.as_slice(),
        }
    }

    /// `ResourceData::length`.
    fn len(&self) -> usize {
        self.as_slice().len()
    }
}

/// A fallback or bundled font file, shared by every face that reads it
/// (see [`SharedFontFile::open`]).
type SharedFontFile = crate::core::sys::mmap::FileBytes;

/// The largest font file read into memory; a larger one is mapped.
///
/// A mapping keeps a font's pages reclaimable page cache, read from the
/// storage when FreeType touches them: what the large CJK and Hangul
/// fallback fonts (about 1.2 MB each, bundled or system fonts that are
/// not rewritten while the program runs) are. The UI fonts (at most 260
/// KB each, about 450 KB for all of them) are read, so a file truncated
/// or rewritten under the program can never fault a glyph load (`SIGBUS`).
const FONT_MAP_ABOVE: usize = 512 * 1024;

impl SharedFontFile {
    /// Reads or maps `path`; `None` when it cannot be opened or is empty.
    fn open_font(path: &str) -> Option<Self> {
        Self::open(std::path::Path::new(path), FONT_MAP_ABOVE)
    }
}

thread_local! {
    /// The fallback font files opened so far, by path: mapped on the first
    /// glyph that needs them and kept for the process lifetime, so a face
    /// opened again (ES clears the face cache after every text build) or by
    /// another font size reads no file again. Nothing is opened for text
    /// the font itself covers.
    static SHARED_FONT_FILES: RefCell<HashMap<String, Option<Rc<SharedFontFile>>>> =
        RefCell::new(HashMap::new());
}

/// The shared bytes of the fallback font file `path` (see
/// [`SHARED_FONT_FILES`]); a file that cannot be opened is not retried.
fn shared_font_file(path: &str) -> Option<Rc<SharedFontFile>> {
    SHARED_FONT_FILES.with(|files| {
        files
            .borrow_mut()
            .entry(path.to_owned())
            .or_insert_with(|| SharedFontFile::open_font(path).map(Rc::new))
            .clone()
    })
}

/// The shared bytes of a font's own file when it is a bundled resource
/// (`:/...`), `None` for any other path or when it can't be opened.
///
/// Deliberate difference (performance): ES reads the whole font file again
/// whenever it opens the face, once per font size and again for every text
/// build that meets a new glyph (it clears the face cache after each one):
/// the menu walk read the bundled light font 8 times. The bundled files sit
/// with the program and don't change while it runs, so they are mapped
/// once and shared like the fallback files. Theme fonts are still read per
/// face as in ES (a theme may sit on removable storage, where a mapping
/// would fault once the device is gone).
fn resource_font_file(path: &str) -> Option<Rc<SharedFontFile>> {
    if !path.starts_with(":/") {
        return None;
    }
    let file = resource_manager::get_resource_path(path);
    if file == path {
        // not found: get_file_data fails as in ES
        return None;
    }
    shared_font_file(&file)
}

/// `Font::FontFace`: a FreeType face over the file bytes it keeps alive.
struct FontFace {
    data: FaceData,
    face: ft::FT_Face,
}

impl FontFace {
    fn new(data: FaceData, size: i32) -> Self {
        let mut face: ft::FT_Face = std::ptr::null_mut();
        let library = LIBRARY.with(Cell::get);
        let bytes = data.as_slice();
        // SAFETY: `bytes` stays alive and unmoved as long as the face (it is
        // owned by `self.data`, whose heap buffer or mapping never moves);
        // `face` is a valid out pointer. FreeType rejects a null library or
        // empty data.
        let err = unsafe {
            ft::FT_New_Memory_Face(
                library,
                bytes.as_ptr(),
                bytes.len() as ft::FT_Long,
                0,
                &raw mut face,
            )
        };
        if err != 0 {
            face = std::ptr::null_mut();
        } else {
            // SAFETY: `face` was just created successfully.
            unsafe {
                ft::FT_Set_Pixel_Sizes(face, 0, size as ft::FT_UInt);
            }
        }
        FontFace { data, face }
    }
}

impl Drop for FontFace {
    fn drop(&mut self) {
        if !self.face.is_null() {
            // SAFETY: the face was created by FT_New_Memory_Face and is
            // released once.
            unsafe {
                ft::FT_Done_Face(self.face);
            }
        }
    }
}

/// `Font::Glyph`.
#[derive(Debug, Clone, Copy)]
struct Glyph {
    /// Index of the glyph's `FontTexture` (ES: a pointer into `mTextures`).
    texture: usize,

    tex_pos: Vec2,
    /// in texels!
    tex_size: Vec2,

    advance: Vec2,
    bearing: Vec2,
}

/// A glyph rendered by `FT_Load_Char(face, id, FT_LOAD_RENDER)`.
struct RenderedGlyph {
    width: i32,
    rows: i32,
    pitch: i32,
    buffer: *const u8,
    metrics: ft::FT_Glyph_Metrics,
}

/// `FT_Load_Char(face, id, FT_LOAD_RENDER)`; `None` on error.
fn load_char(face: ft::FT_Face, id: u32) -> Option<RenderedGlyph> {
    if face.is_null() {
        return None;
    }
    // SAFETY: `face` is a live face; the glyph slot it points to is valid
    // until the next FT_Load_Char on the same face.
    unsafe {
        if ft::FT_Load_Char(face, ft::FT_ULong::from(id), ft::FT_LOAD_RENDER) != 0 {
            return None;
        }
        let g = &*(*face).glyph;
        Some(RenderedGlyph {
            width: g.bitmap.width,
            rows: g.bitmap.rows,
            pitch: g.bitmap.pitch,
            buffer: g.bitmap.buffer,
            metrics: g.metrics,
        })
    }
}

/// `Renderer::updateTexture(..., g->bitmap.buffer)`.
fn upload_glyph(texture: &TextureSlot, cursor: Vec2i, glyph: &RenderedGlyph) {
    let Some(texture) = texture.borrow().clone() else {
        return;
    };
    let (w, h) = (glyph.width.max(0) as usize, glyph.rows.max(0) as usize);
    if w == 0 || h == 0 || glyph.buffer.is_null() {
        return;
    }
    if glyph.pitch == w as i32 {
        // SAFETY: a rendered 8-bit bitmap holds `rows * pitch` bytes.
        let data = unsafe { std::slice::from_raw_parts(glyph.buffer, w * h) };
        renderer::update_texture(
            &texture,
            cursor.x as u32,
            cursor.y as u32,
            w as u32,
            h as u32,
            data,
        );
    } else {
        // Padded or bottom-up rows (never produced by the gray renderer).
        let pitch = glyph.pitch.unsigned_abs() as usize;
        // SAFETY: as above, `rows * |pitch|` bytes.
        let src = unsafe { std::slice::from_raw_parts(glyph.buffer, pitch * h) };
        let mut data = Vec::with_capacity(w * h);
        for row in 0..h {
            let r = if glyph.pitch < 0 { h - 1 - row } else { row };
            data.extend_from_slice(&src[r * pitch..r * pitch + w]);
        }
        renderer::update_texture(
            &texture,
            cursor.x as u32,
            cursor.y as u32,
            w as u32,
            h as u32,
            &data,
        );
    }
}

/// `getFallbackFontPaths` (Linux).
fn get_fallback_font_paths() -> Vec<String> {
    let paths = [
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/freefont/FreeMono.ttf",
        DROID_SANS_FALLBACK, // japanese, chinese, present on Debian
    ];

    paths
        .iter()
        .filter(|p| resource_manager::file_exists(p))
        .map(|p| (*p).to_owned())
        .collect()
}

/// ES's third system fallback font, Debian's `fonts-droid-fallback` (its
/// 1:8.1.0r7 package is byte for byte the `DroidSansFallbackFull.ttf`
/// Batocera ships).
const DROID_SANS_FALLBACK: &str = "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf";

/// The fallback chain a font uses: ES's, or Batocera's while a
/// Batocera-format theme is loaded or on a Batocera installation (see
/// [`set_batocera_theme_fonts`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum FallbackFonts {
    Es,
    Batocera,
}

thread_local! {
    /// Whether the UI theme (the first system's) is a Batocera-format
    /// theme (see [`set_batocera_theme_fonts`]).
    static BATOCERA_THEME_FONTS: Cell<bool> = const { Cell::new(false) };
}

/// Owner's decision (2026-11-15): Batocera-format themes use Batocera's
/// fallback font chain, RetroPie themes ES's. Called with the UI theme's
/// format whenever the themes are (re)loaded (the first system's theme,
/// as the renderers' Batocera mode). On a Batocera installation the chain
/// is Batocera's with every theme (Batocera's ES knows no other).
///
/// The fonts got from then on use the new chain; a font already built keeps
/// its own, glyphs and atlases (fonts are shared per path, size and chain),
/// so the text of a component built before the switch stays whole until
/// the component is built again (the views and menus are rebuilt by a theme
/// reload; the window's default fonts are got again by
/// `window::on_theme_changed`). With a RetroPie theme and outside Batocera
/// nothing changes: one chain, ES's, for the whole run.
pub fn set_batocera_theme_fonts(batocera: bool) {
    BATOCERA_THEME_FONTS.with(|b| b.set(batocera));
}

/// The fallback chain of the fonts got now (see [`set_batocera_theme_fonts`]).
fn current_fallback_fonts(batocera_installation: bool) -> FallbackFonts {
    if batocera_installation || BATOCERA_THEME_FONTS.with(Cell::get) {
        FallbackFonts::Batocera
    } else {
        FallbackFonts::Es
    }
}

/// A font of the fallback chain and the code points it is tried for
/// (`None`: every code point, as ES's fallback fonts).
#[derive(Debug, Clone, PartialEq, Eq)]
struct FallbackFont {
    path: String,
    ranges: Option<&'static [(u32, u32)]>,
    /// Batocera quirk kept: Droid Sans Fallback is skipped for Batocera's
    /// Korean code points (`isKorean`; "this font has a bug when handling
    /// Korean characters"), drawn by Pyeojin Gothic instead.
    skip_korean: bool,
}

impl FallbackFont {
    fn new(path: String, ranges: Option<&'static [(u32, u32)]>) -> Self {
        FallbackFont {
            path,
            ranges,
            skip_korean: false,
        }
    }

    fn serves(&self, id: u32) -> bool {
        !(self.skip_korean && string_util::is_korean(id))
            && self
                .ranges
                .is_none_or(|ranges| ranges.iter().any(|&(a, b)| (a..=b).contains(&id)))
    }
}

/// The icon font (a Font Awesome 4.7 subset): tried before the system
/// fallback fonts for the private-use code points the UI writes as icons.
const ICON_FONT: (&str, &[(u32, u32)]) = (":/fonts/icons.ttf", &[(0xF000, 0xF2FF)]);

/// ES's first system fallback font, DejaVu Sans, cut down to Basic Latin
/// and Latin-1 (`scripts/gen-fonts.py`): at its place in the chain, for
/// those code points, where the system file is missing (MiSTer Linux).
/// Theme fonts lacking some of them (an icon font with digits only) then
/// render and place their text as on a Debian system: the text layout
/// reads the `S` glyph's bearing, from the fallback when the font has no
/// `S` (Alekfull-ARTFLIX's players icon sat 8 pixels higher on the
/// DE10-Nano than on a PC).
const LATIN_FONT: (&str, &[(u32, u32)]) = (":/fonts/latin.ttf", &[(0x20, 0x7E), (0xA0, 0xFF)]);

/// The file name of [`LATIN_FONT`]'s source among the system fonts.
const DEJAVU_SANS: &str = "/DejaVuSans.ttf";

/// The Hebrew block and the Hebrew presentation forms.
const HEBREW_RANGES: &[(u32, u32)] = &[(0x0590, 0x05FF), (0xFB1D, 0xFB4F)];

/// The code points of `cjk.ttf`: kana, CJK symbols, common ideographs,
/// full-width forms.
const CJK_RANGES: &[(u32, u32)] = &[
    (0x3000, 0x30FF),
    (0x31F0, 0x31FF),
    (0x3400, 0x4DBF),
    (0x4E00, 0x9FFF),
    (0xFF00, 0xFFEF),
];

/// The fonts bundled for what MiSTer Linux lacks (`scripts/gen-fonts.py`),
/// tried after ES's system fallback fonts, each only for its code points.
const BUNDLED_FALLBACK_FONTS: &[(&str, &[(u32, u32)])] = &[
    // Latin Extended, Greek, Cyrillic, Vietnamese (Open Sans Condensed)
    (
        ":/fonts/latin-greek-cyrillic.ttf",
        &[
            (0x0100, 0x024F),
            (0x0300, 0x036F),
            (0x0370, 0x03FF),
            (0x0400, 0x04FF),
            (0x1E00, 0x1EFF),
            (0x2000, 0x206F),
            (0x20A0, 0x20CF),
        ],
    ),
    // Hebrew: ES's own menu font
    (FONT_PATH_REGULAR, HEBREW_RANGES),
    // Arabic and its presentation forms (Vazirmatn)
    (
        ":/fonts/arabic.ttf",
        &[
            (0x0600, 0x06FF),
            (0x0750, 0x077F),
            (0xFB50, 0xFDFF),
            (0xFE70, 0xFEFF),
        ],
    ),
    // kana, CJK symbols, common ideographs, full-width forms (Droid Sans
    // Fallback)
    (":/fonts/cjk.ttf", CJK_RANGES),
    // Hangul jamo and syllables (Nanum Gothic)
    (
        ":/fonts/hangul.ttf",
        &[(0x1100, 0x11FF), (0x3130, 0x318F), (0xAC00, 0xD7A3)],
    ),
];

/// ES's fallback chain after the font itself: the icon font for its code
/// points, ES's system fonts (`getFallbackFontPaths`) for every code point
/// (DejaVu Sans' Latin subset, [`LATIN_FONT`], in DejaVu Sans' place when
/// the system lacks it), then the bundled fonts for theirs. `system` are
/// the system fonts found; a bundled font is kept when `resolve` finds its
/// file.
fn build_fallback_chain(
    system: Vec<String>,
    resolve: impl Fn(&str) -> Option<String>,
) -> Vec<FallbackFont> {
    let mut chain = Vec::new();
    if let Some(path) = resolve(ICON_FONT.0) {
        chain.push(FallbackFont::new(path, Some(ICON_FONT.1)));
    }
    if !system.iter().any(|path| path.ends_with(DEJAVU_SANS))
        && let Some(path) = resolve(LATIN_FONT.0)
    {
        chain.push(FallbackFont::new(path, Some(LATIN_FONT.1)));
    }
    chain.extend(system.into_iter().map(|path| FallbackFont::new(path, None)));
    for &(resource, ranges) in BUNDLED_FALLBACK_FONTS {
        if let Some(path) = resolve(resource) {
            chain.push(FallbackFont::new(path, Some(ranges)));
        }
    }
    chain
}

/// The CJK ideographs (unified, extension A, compatibility, supplementary
/// planes).
const IDEOGRAPH_RANGES: &[(u32, u32)] = &[
    (0x3400, 0x4DBF),
    (0x4E00, 0x9FFF),
    (0xF900, 0xFAFF),
    (0x20000, 0x2FFFF),
];

/// One of Batocera's fallback fonts, as bundled (`scripts/gen-fonts.py`):
/// the file, the code points it is opened for (a superset of what its file
/// holds, so the files a text does not need stay closed: Batocera tries
/// each font for every code point, which only its file's coverage
/// decides) and whether it is Droid Sans Fallback (the Korean skip).
struct BatoceraFont {
    resource: &'static str,
    ranges: &'static [(u32, u32)],
    droid: bool,
}

/// Batocera's fallback fonts (`getFallbackFontPaths`), in Batocera's order:
/// Font Awesome 4.3, Droid Sans Fallback, Pyeojin Gothic Medium,
/// Vazirmatn, Rubik. Each is cut to the code points it serves in that chain
/// (those the fonts before it lack), split where that keeps the files a
/// text needs small, so the glyph picked, its bitmap and its metrics are
/// Batocera's (`scripts/gen-fonts.py --verify` renders every glyph of the
/// subsets against Batocera's files). Droid Sans Fallback's rare
/// ideographs (3 MB) are not bundled: [`DROID_SANS_FALLBACK`] draws them
/// where the system has it (the same file), as ES's chain does.
const BATOCERA_FALLBACK_FONTS: &[BatoceraFont] = &[
    // `:/fontawesome-webfont.ttf`: Batocera's Font Awesome 4.3.0, whole
    // (its space and Latin-1 symbols come before any other fallback font)
    BatoceraFont {
        resource: ":/fonts/fontawesome-webfont.ttf",
        ranges: &[
            (0x0020, 0x0020),
            (0x00A0, 0x00D8),
            (0x2000, 0x200A),
            (0x202F, 0x202F),
            (0x205F, 0x205F),
            (0x2122, 0x2122),
            (0x221E, 0x221E),
            (0x2260, 0x2260),
            (0x25FC, 0x25FC),
            (0xF000, 0xF23E),
            (0xF500, 0xF500),
        ],
        droid: false,
    },
    // `:/DroidSansFallbackFull.ttf`: the common CJK (ES's chain's file)...
    BatoceraFont {
        resource: ":/fonts/cjk.ttf",
        ranges: CJK_RANGES,
        droid: true,
    },
    // ... and the rest but the rare ideographs: Hangul Jamo, CJK
    // compatibility, small and vertical forms...
    BatoceraFont {
        resource: ":/fonts/droid-extra.ttf",
        ranges: &[
            (0x0000, 0x0000),
            (0x0E3F, 0x0E3F),
            (0x1100, 0x11F9),
            (0x202A, 0x202D),
            (0x3105, 0x33DD),
            (0xFE10, 0xFE6B),
            (0x10400, 0x1044F),
        ],
        droid: true,
    },
    // `:/PyeojinGothic-Medium.ttf`: Basic Latin and Latin-1 (Droid Sans
    // Fallback has no Latin: Batocera draws a theme font's missing `S`
    // from Pyeojin Gothic)...
    BatoceraFont {
        resource: ":/fonts/pyeojin-latin.ttf",
        ranges: &[(0x0000, 0x00FF)],
        droid: false,
    },
    // ... the rest outside Korean...
    BatoceraFont {
        resource: ":/fonts/pyeojin.ttf",
        ranges: &[
            (0x0100, 0x052F),
            (0x1D43, 0x2B1C),
            (0x2C7C, 0x2E18),
            (0x3008, 0x3163),
            (0x321C, 0x321C),
            (0xA69F, 0xA92E),
            (0xE000, 0xF6C3),
            (0xFE20, 0xFFDC),
            (0x1F10B, 0x1F852),
            (0xF0000, 0xF0002),
        ],
        droid: false,
    },
    // ... and Korean (Batocera's `isKorean`)
    BatoceraFont {
        resource: ":/fonts/pyeojin-hangul.ttf",
        ranges: &[(0x3131, 0x3163), (0xAC00, 0xD7A3)],
        droid: false,
    },
    // `:/Vazirmatn-Regular.ttf`: Arabic (ES's chain's file)...
    BatoceraFont {
        resource: ":/fonts/arabic.ttf",
        ranges: VAZIRMATN_RANGES,
        droid: false,
    },
    // ... and the few other code points it serves
    BatoceraFont {
        resource: ":/fonts/vazirmatn-extra.ttf",
        ranges: VAZIRMATN_RANGES,
        droid: false,
    },
    // `:/Rubik-Regular.ttf`: Hebrew (the file Batocera ships, whole)
    BatoceraFont {
        resource: FONT_PATH_BATOCERA_HEBREW,
        ranges: &[
            (0x051A, 0x0525),
            (0x05B0, 0x05F4),
            (0x2154, 0x2154),
            (0xFB2A, 0xFB4B),
        ],
        droid: false,
    },
];

/// The code points Vazirmatn serves in Batocera's chain.
const VAZIRMATN_RANGES: &[(u32, u32)] = &[
    (0x0149, 0x0149),
    (0x060C, 0x06F9),
    (0x0762, 0x0763),
    (0x200E, 0x202E),
    (0x220E, 0x2215),
    (0x25CC, 0x25CC),
    (0xFB01, 0xFB04),
    (0xFB50, 0xFBFF),
    (0xFD3E, 0xFD3F),
    (0xFDF2, 0xFDFC),
    (0xFE70, 0xFEFF),
    (0xFFFC, 0xFFFD),
];

/// Batocera's fallback chain after the font itself
/// ([`BATOCERA_FALLBACK_FONTS`], each kept when `resolve` finds its file),
/// with [`DROID_SANS_FALLBACK`] (`system_droid`, when the system has it) in
/// Droid Sans Fallback's place for the ideographs the bundled subsets lack,
/// then the icon font for the UI's icons Font Awesome 4.3 lacks (none
/// today: the code points Batocera draws as missing glyphs).
fn build_batocera_fallback_chain(
    system_droid: Option<String>,
    resolve: impl Fn(&str) -> Option<String>,
) -> Vec<FallbackFont> {
    let mut chain = Vec::new();
    let mut system_droid = system_droid;
    for (i, font) in BATOCERA_FALLBACK_FONTS.iter().enumerate() {
        if let Some(path) = resolve(font.resource) {
            chain.push(FallbackFont {
                path,
                ranges: Some(font.ranges),
                skip_korean: font.droid,
            });
        }
        // after the last part of Droid Sans Fallback
        let last_droid = font.droid
            && !BATOCERA_FALLBACK_FONTS
                .get(i + 1)
                .is_some_and(|next| next.droid);
        if last_droid && let Some(path) = system_droid.take() {
            chain.push(FallbackFont {
                path,
                ranges: Some(IDEOGRAPH_RANGES),
                skip_korean: true,
            });
        }
    }
    if let Some(path) = resolve(ICON_FONT.0) {
        chain.push(FallbackFont::new(path, Some(ICON_FONT.1)));
    }
    chain
}

/// A bundled `:/` font's file path, when it exists.
fn resolve_bundled_font(resource: &str) -> Option<String> {
    let path = resource_manager::get_resource_path(resource);
    (path != resource && file_system_util::exists(&path)).then_some(path)
}

#[cfg(test)]
thread_local! {
    /// A fallback chain replacing the real one in tests, so they don't
    /// depend on the fonts installed on the machine.
    static TEST_FALLBACK_CHAIN: RefCell<Option<Rc<Vec<FallbackFont>>>> =
        const { RefCell::new(None) };
}

/// The fallback chain `fonts`, computed once (ES's and Batocera's
/// `static const` list), its files checked the first time a font needs it.
fn fallback_chain(fonts: FallbackFonts) -> Rc<Vec<FallbackFont>> {
    #[cfg(test)]
    if let Some(chain) = TEST_FALLBACK_CHAIN.with(|c| c.borrow().clone()) {
        return chain;
    }
    thread_local! {
        static CHAINS: RefCell<[Option<Rc<Vec<FallbackFont>>>; 2]> =
            const { RefCell::new([None, None]) };
    }
    CHAINS.with_borrow_mut(|chains| {
        chains[fonts as usize]
            .get_or_insert_with(|| {
                Rc::new(match fonts {
                    FallbackFonts::Es => {
                        build_fallback_chain(get_fallback_font_paths(), resolve_bundled_font)
                    }
                    FallbackFonts::Batocera => build_batocera_fallback_chain(
                        resource_manager::file_exists(DROID_SANS_FALLBACK)
                            .then(|| DROID_SANS_FALLBACK.to_owned()),
                        resolve_bundled_font,
                    ),
                })
            })
            .clone()
    })
}

/// The mutable part of a `Font`.
struct FontInner {
    /// This part itself, for the atlases' restorers.
    me: Weak<RefCell<FontInner>>,
    size: i32,
    path: String,
    /// The fallback chain of its glyphs, fixed at its creation.
    fallback: FallbackFonts,
    textures: Vec<FontTexture>,
    face_cache: BTreeMap<usize, FontFace>,
    /// Looked up for every character of every text built: hashed with
    /// [`FxHasher`] (the code points of the user's own texts need no
    /// protection against hash flooding; SipHash showed in the profiles).
    glyph_map: HashMap<u32, Glyph, BuildHasherDefault<FxHasher>>,
    max_glyph_height: i32,
    loaded: bool,
}

/// `class Font`.
pub struct Font {
    size: i32,
    path: String,
    /// Shared (weakly) with the atlases' restorers.
    inner: Rc<RefCell<FontInner>>,
}

impl std::fmt::Debug for Font {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Font")
            .field("size", &self.size)
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl FontInner {
    /// `getTextureForNewGlyph`: the atlas and the place of the new glyph,
    /// and whether the atlas grew for it ([`grow_atlas`](Self::grow_atlas):
    /// its glyphs were rendered again, so FreeType's glyph slot no longer
    /// holds the new glyph).
    fn get_texture_for_new_glyph(&mut self, glyph_size: Vec2i) -> Option<(usize, Vec2i, bool)> {
        if let Some(tex) = self.textures.last_mut() {
            // check if the most recent texture has space
            // will this one work?
            if let Some(cursor) = tex.find_empty(glyph_size) {
                let index = self.textures.len() - 1;
                let grew = self.grow_atlas(index, cursor.y + glyph_size.y);
                return Some((index, cursor, grew)); // yes
            }
        }

        if self.textures.len() >= MAX_TEXTURES {
            log::error!("Glyph too many to create a new texture!");
            return None;
        }

        // current textures are full,
        // make a new one
        self.textures.push(FontTexture::new());
        let index = self.textures.len() - 1;
        let tex = &mut self.textures[index];
        tex.init_texture(&self.me, index);

        match tex.find_empty(glyph_size) {
            Some(cursor) => {
                let grew = self.grow_atlas(index, cursor.y + glyph_size.y);
                Some((index, cursor, grew))
            }
            None => {
                log::error!(
                    "Glyph too big to fit on a new texture (glyph size > {}, {})!",
                    tex.texture_size.x,
                    tex.texture_size.y
                );
                None
            }
        }
    }

    /// Makes the `index`th atlas tall enough for a glyph ending at row
    /// `bottom` (see [`FontTexture::height`]): with one row more, blank,
    /// which a filtered sample of the glyph's last row reads in ES's
    /// atlas too (`findEmpty` keeps it free there). The texture is made
    /// again at the next power of two and its glyphs rendered into it
    /// again (`rebuildTextures`), their texture coordinates scaled to it
    /// (exactly: the heights are powers of two). The text caches built
    /// before follow at their next draw ([`TextCache`]). Returns whether
    /// it grew: the glyphs rendered again went through the faces' glyph
    /// slots.
    fn grow_atlas(&mut self, index: usize, bottom: i32) -> bool {
        let tex = &mut self.textures[index];
        let rows = bottom + 1;
        if rows <= tex.height {
            return false;
        }
        let old = tex.height;
        tex.height = (rows as u32)
            .next_power_of_two()
            .min(tex.texture_size.y as u32) as i32;
        let scale = old as f32 / tex.height as f32;
        for glyph in self.glyph_map.values_mut() {
            if glyph.texture == index {
                glyph.tex_pos.y *= scale;
                glyph.tex_size.y *= scale;
            }
        }
        self.textures[index].init_texture(&self.me, index);
        let glyphs: Vec<(u32, Glyph)> = self
            .glyph_map
            .iter()
            .filter(|(_, g)| g.texture == index)
            .map(|(k, v)| (*k, *v))
            .collect();
        self.upload_glyphs(glyphs);
        true
    }

    /// `getFaceForChar`: the font itself, then the fallback fonts, in order.
    fn get_face_for_char(&mut self, id: u32) -> ft::FT_Face {
        let face = match self.get_face_index_for_char(id) {
            Some(i) => self.face_cache.get(&i),
            // nothing has a valid glyph - return the "real" face so we get a
            // "missing" character
            None => self.face_cache.values().next(),
        };
        face.map_or(std::ptr::null_mut(), |f| f.face)
    }

    /// The face cache index of the first face of the chain (0: the font
    /// itself) holding a glyph for `id`, opening faces as needed. A
    /// fallback font restricted to some code points is skipped, unopened,
    /// for the others.
    fn get_face_index_for_char(&mut self, id: u32) -> Option<usize> {
        // the chain is looked up (and, the first time, its files checked)
        // only when the font itself lacks the glyph
        let mut fallback_fonts: Option<Rc<Vec<FallbackFont>>> = None;

        // look through our current font + fallback fonts to see if any have
        // the glyph we're looking for
        let mut i = 0;
        loop {
            if i > 0 {
                let fallback = self.fallback;
                let chain = fallback_fonts.get_or_insert_with(|| fallback_chain(fallback));
                if i > chain.len() {
                    return None;
                }
                if !chain[i - 1].serves(id) {
                    i += 1;
                    continue;
                }
            }
            let size = self.size;
            let face = self.face_cache.entry(i).or_insert_with(|| {
                // doesn't exist yet
                // i == 0 -> mPath
                // otherwise, take from fallbackFonts (shared bytes)
                let data = match &fallback_fonts {
                    Some(chain) if i > 0 => shared_font_file(&chain[i - 1].path).map_or_else(
                        || FaceData::Owned(ResourceData::default()),
                        FaceData::Shared,
                    ),
                    // a bundled font file (`:/...`): shared and kept like
                    // the fallback files (deliberate difference, see
                    // `resource_font_file`)
                    _ => resource_font_file(&self.path).map_or_else(
                        || FaceData::Owned(resource_manager::get_file_data(&self.path)),
                        FaceData::Shared,
                    ),
                };
                FontFace::new(data, size)
            });

            // SAFETY: FT_Get_Char_Index accepts a null face (returns 0).
            if unsafe { ft::FT_Get_Char_Index(face.face, ft::FT_ULong::from(id)) } != 0 {
                return Some(i);
            }
            i += 1;
        }
    }

    /// `clearFaceCache`.
    fn clear_face_cache(&mut self) {
        self.face_cache.clear();
    }

    /// `getGlyph`.
    fn get_glyph(&mut self, id: u32) -> Option<Glyph> {
        // is it already loaded?
        if let Some(glyph) = self.glyph_map.get(&id) {
            return Some(*glyph);
        }

        // nope, need to make a glyph
        let face = self.get_face_for_char(id);
        if face.is_null() {
            log::error!(
                "Could not find appropriate font face for character {id} for font {}",
                self.path
            );
            return None;
        }

        let Some(mut g) = load_char(face, id) else {
            log::error!(
                "Could not find glyph for character {id} for font {}, size {}!",
                self.path,
                self.size
            );
            return None;
        };

        let glyph_size = Vec2i::new(g.width, g.rows);

        // getTextureForNewGlyph can fail if the glyph is bigger than the max
        // texture size (absurdly large font size)
        let Some((tex, cursor, grew)) = self.get_texture_for_new_glyph(glyph_size) else {
            log::error!(
                "Could not create glyph for character {id} for font {}, size {} (no suitable texture found)!",
                self.path,
                self.size
            );
            return None;
        };
        let texture_size = self.textures[tex].uv_size();

        // create glyph
        let glyph = Glyph {
            texture: tex,
            tex_pos: Vec2::new(
                cursor.x as f32 / texture_size.x as f32,
                cursor.y as f32 / texture_size.y as f32,
            ),
            tex_size: Vec2::new(
                glyph_size.x as f32 / texture_size.x as f32,
                glyph_size.y as f32 / texture_size.y as f32,
            ),

            advance: Vec2::new(
                g.metrics.horiAdvance as f32 / 64.0,
                g.metrics.vertAdvance as f32 / 64.0,
            ),
            bearing: Vec2::new(
                g.metrics.horiBearingX as f32 / 64.0,
                g.metrics.horiBearingY as f32 / 64.0,
            ),
        };
        self.glyph_map.insert(id, glyph);

        // Bug fixed (MiSTerStation's growing atlases): the atlas grew for
        // this glyph and rendered its other glyphs again through the same
        // face, overwriting the glyph slot `g` points into: the bitmap of
        // the last of them was uploaded in this glyph's place (an "a" drawn
        // as a "7", or as a sheared copy of a glyph of another width).
        // The glyph is rendered again (the same bitmap: same face, same
        // size).
        if grew {
            match load_char(face, id) {
                Some(again) => g = again,
                None => return Some(glyph),
            }
        }

        // upload glyph bitmap to texture
        upload_glyph(&self.textures[tex].texture, cursor, &g);

        // update max glyph height
        if glyph_size.y > self.max_glyph_height {
            self.max_glyph_height = glyph_size.y;
        }

        // done
        Some(glyph)
    }

    /// `rebuildTextures`: completely recreate the texture data for all
    /// textures based on mGlyphs information.
    fn rebuild_textures(&mut self) {
        // recreate textures
        for (index, tex) in self.textures.iter().enumerate() {
            tex.init_texture(&self.me, index);
        }

        // reupload the texture data
        let glyphs: Vec<(u32, Glyph)> = self.glyph_map.iter().map(|(k, v)| (*k, *v)).collect();
        self.upload_glyphs(glyphs);
    }

    /// The end of `rebuildTextures`: renders `glyphs` into their textures
    /// again.
    fn upload_glyphs(&mut self, glyphs: Vec<(u32, Glyph)>) {
        for (id, glyph) in glyphs {
            let face = self.get_face_for_char(id);

            // load the glyph bitmap through FT
            let Some(g) = load_char(face, id) else {
                continue;
            };

            let tex = &self.textures[glyph.texture];

            // find the position/size
            let size = tex.uv_size();
            let cursor = Vec2i::new(
                (glyph.tex_pos.x * size.x as f32) as i32,
                (glyph.tex_pos.y * size.y as f32) as i32,
            );

            // upload to texture
            upload_glyph(&tex.texture, cursor, &g);
        }
    }

    /// `unloadTextures`.
    /// The texels of the `index`th atlas, its glyphs rendered again
    /// (`rebuildTextures` into memory): what it holds on the GPU.
    fn atlas_texels(&mut self, index: usize) -> Option<Vec<u8>> {
        let size = self.textures.get(index)?.uv_size();
        let (w, h) = (size.x as usize, size.y as usize);
        let mut texels = vec![0u8; w * h];
        let glyphs: Vec<(u32, Glyph)> = self
            .glyph_map
            .iter()
            .filter(|(_, g)| g.texture == index)
            .map(|(k, v)| (*k, *v))
            .collect();
        // the faces opened for this are closed again (a theme's font file
        // is read into memory for its face)
        let open: Vec<usize> = self.face_cache.keys().copied().collect();
        for (id, glyph) in glyphs {
            let face = self.get_face_for_char(id);
            let Some(g) = load_char(face, id) else {
                continue;
            };
            // the position, as rebuildTextures computes it
            let x = (glyph.tex_pos.x * size.x as f32) as usize;
            let y = (glyph.tex_pos.y * size.y as f32) as usize;
            let (gw, gh) = (g.width.max(0) as usize, g.rows.max(0) as usize);
            if gw == 0 || gh == 0 || g.buffer.is_null() || x + gw > w || y + gh > h {
                continue;
            }
            let pitch = g.pitch.unsigned_abs() as usize;
            // SAFETY: a rendered 8-bit bitmap holds `rows * |pitch|` bytes.
            let src = unsafe { std::slice::from_raw_parts(g.buffer, pitch * gh) };
            for row in 0..gh {
                let r = if g.pitch < 0 { gh - 1 - row } else { row };
                let start = (y + row) * w + x;
                texels[start..start + gw].copy_from_slice(&src[r * pitch..r * pitch + gw]);
            }
        }
        self.face_cache.retain(|k, _| open.contains(k));
        Some(texels)
    }

    fn unload_textures(&mut self) {
        for tex in &self.textures {
            tex.deinit_texture();
        }
    }

    /// `sizeCodePoint`.
    fn size_code_point(&mut self, character: u32, line_spacing: f32) -> Vec2 {
        let mut line_width = 0.0;

        let line_height = self.get_height(line_spacing);

        let mut y = line_height;

        if character == u32::from('\n') {
            line_width = 0.0;
            y += line_height;
        } else if let Some(glyph) = self.get_glyph(character) {
            line_width = glyph.advance.x;
        }

        Vec2::new(line_width, y)
    }

    /// `sizeText`.
    fn size_text(&mut self, text: &str, line_spacing: f32) -> Vec2 {
        let mut line_width = 0.0f32;
        let mut highest_width = 0.0f32;

        let line_height = self.get_height(line_spacing);

        let mut y = line_height;

        let mut i = 0;
        while i < text.len() {
            let character = string_util::chars2_unicode(text, &mut i); // advances i

            if character == u32::from('\n') {
                if line_width > highest_width {
                    highest_width = line_width;
                }

                line_width = 0.0;
                y += line_height;
            }

            // ES quirk: the newline's own glyph advance is added to the next
            // line's width (there is no `continue` above).
            if let Some(glyph) = self.get_glyph(character) {
                line_width += glyph.advance.x;
            }
        }

        if line_width > highest_width {
            highest_width = line_width;
        }

        Vec2::new(highest_width, y)
    }

    /// `getHeight`.
    fn get_height(&self, line_spacing: f32) -> f32 {
        self.max_glyph_height as f32 * line_spacing
    }

    /// `wrapText`: breaks up a normal string with newlines to make it fit
    /// width (in pixels).
    fn wrap_text(&mut self, text: &str, max_width: f32) -> String {
        let mut out = String::new();

        if max_width <= 0.0 {
            return out;
        }

        let mut text = text;
        while !text.is_empty() {
            // find next cut-point
            let mut cursor = 0;
            let mut line_width = 0.0f32;
            let mut last_white_space = 0;

            while line_width < max_width && cursor < text.len() {
                let c = string_util::chars2_unicode(text, &mut cursor); // also advances cursor!
                line_width += self.size_code_point(c, DEFAULT_LINE_SPACING).x;
                if is_white_space(c) {
                    last_white_space = cursor;
                }

                if c == u32::from('\n') {
                    line_width = 0.0;
                }
            }

            if cursor == text.len() && line_width <= max_width {
                // arrived at end of text while being in bounds of textbox
                // second clause is mandatory for short descriptions which
                // coincidentially ending with cursor at text end but slightly
                // overrunning the bounding box to be wrapped on the next line,
                // thus have to hit the else branch
                out.push_str(text);
                text = "";
            } else {
                // need to cut at last whitespace or lacking that, the
                // previous cursor.
                let mut cut = if last_white_space != 0 {
                    last_white_space
                } else {
                    string_util::prev_cursor(text, cursor)
                };
                // Deviation: when the first character alone is wider than the
                // box ES cuts nothing and loops forever; cut after it instead.
                if cut == 0 {
                    cut = cursor;
                }
                out.push_str(&text[..cut]);
                out.push('\n');
                text = &text[cut..];
            }
        }
        out
    }

    /// `getNewlineStartOffset`.
    fn get_newline_start_offset(
        &mut self,
        text: &str,
        char_start: usize,
        x_len: f32,
        alignment: Alignment,
    ) -> f32 {
        let line = || {
            let rest = text.get(char_start..).unwrap_or("");
            match rest.find('\n') {
                Some(end) => &rest[..end],
                None => rest,
            }
        };
        match alignment {
            Alignment::Left => 0.0,
            Alignment::Center => (x_len - self.size_text(line(), DEFAULT_LINE_SPACING).x) / 2.0,
            Alignment::Right => x_len - self.size_text(line(), DEFAULT_LINE_SPACING).x,
            _ => 0.0,
        }
    }
}

/// `isWhiteSpace`: naive way to find whitespace characters, only includes
/// the common ones in the ASCII range!
fn is_white_space(c: u32) -> bool {
    c == u32::from(' ')
        || c == u32::from('\n')
        || c == u32::from('\t')
        || c == 0x0B // '\v'
        || c == 0x0C // '\f'
        || c == u32::from('\r')
}

impl Font {
    /// `initLibrary`.
    pub fn init_library() {
        debug_assert!(LIBRARY.with(Cell::get).is_null());
        let mut library: ft::FT_Library = std::ptr::null_mut();
        // SAFETY: `library` is a valid out pointer.
        if unsafe { ft::FT_Init_FreeType(&raw mut library) } != 0 {
            library = std::ptr::null_mut();
            log::error!("Error initializing FreeType!");
        }
        LIBRARY.with(|l| l.set(library));
    }

    /// `Font::get`: fonts are shared per (canonical path, size).
    ///
    /// On a Batocera installation the size is multiplied by Batocera's
    /// `FontScale` (`Font::get(size, path, false)`: 1.31 below 720 output
    /// lines, 1.5 below 320, the `FontScale` setting when set; see
    /// `ThemeEnvironment::font_scale`), with every theme; elsewhere it is
    /// 1 and ES's sizes are kept. The menu theme's fonts take
    /// `MenuFontScale` instead ([`get_unscaled`](Self::get_unscaled)).
    ///
    /// On a Batocera installation ES's default font paths
    /// ([`FONT_PATH_REGULAR`], [`FONT_PATH_LIGHT`]) load Batocera's default
    /// font, [`FONT_PATH_BATOCERA`], as Batocera's Linux build defines them
    /// (`ThemeEnvironment::batocera_fonts`); a theme naming one of them in
    /// its `fontPath` gets that file, as in Batocera
    /// ([`get_from_theme`](Self::get_from_theme)).
    pub fn get(size: i32, path: &str) -> Rc<Font> {
        let env = crate::core::theme_data::environment();
        Self::get_file(
            Self::scaled_size(size, env.font_scale),
            default_font_file(path, env.batocera_fonts),
            env.batocera_fonts,
        )
    }

    /// [`get`](Self::get) at exactly `size`.
    pub fn get_unscaled(size: i32, path: &str) -> Rc<Font> {
        let batocera = crate::core::theme_data::environment().batocera_fonts;
        Self::get_file(size, default_font_file(path, batocera), batocera)
    }

    /// `size` times Batocera's `FontScale` (see [`get`](Self::get)).
    fn scaled_size(size: i32, scale: f32) -> i32 {
        if scale > 0.0 && scale != 1.0 {
            (size as f32 * scale) as i32
        } else {
            size
        }
    }

    /// The font of the file `path` at exactly `size` (ES's `Font::get`
    /// body); an empty path is the default font (Batocera's on a Batocera
    /// installation, `batocera`). Fonts are also shared per fallback chain
    /// (see [`set_batocera_theme_fonts`]).
    fn get_file(size: i32, path: &str, batocera: bool) -> Rc<Font> {
        // (remembered per path: see `canonical_font_path`)
        let canonical_path = canonical_font_path(path);

        let def = (
            if canonical_path.is_empty() {
                default_font_file(Self::get_default_path(), batocera).to_owned()
            } else {
                canonical_path
            },
            size,
            current_fallback_fonts(batocera),
        );
        let found = FONT_MAP.with(|map| map.borrow().get(&def).and_then(Weak::upgrade));
        if let Some(font) = found {
            return font;
        }

        let font = Rc::new(Font::new(def.1, &def.0, def.2));
        FONT_MAP.with(|map| map.borrow_mut().insert(def, Rc::downgrade(&font)));
        resource_manager::add_reloadable(Rc::downgrade(&font) as Weak<dyn IReloadable>);
        font
    }

    /// `Font::Font`, with the fallback chain `fallback`.
    fn new(size: i32, path: &str, fallback: FallbackFonts) -> Self {
        debug_assert!(size > 0);

        if LIBRARY.with(Cell::get).is_null() {
            Self::init_library();
        }

        let mut inner = FontInner {
            me: Weak::new(),
            size,
            path: path.to_owned(),
            fallback,
            textures: Vec::with_capacity(MAX_TEXTURES),
            face_cache: BTreeMap::new(),
            glyph_map: HashMap::default(),
            max_glyph_height: 0,
            loaded: true,
        };

        let inner = Rc::new_cyclic(|me| {
            inner.me = me.clone();
            RefCell::new(inner)
        });

        // always initialize ASCII characters
        for i in 32..128 {
            inner.borrow_mut().get_glyph(i);
        }

        inner.borrow_mut().clear_face_cache();

        Font {
            size,
            path: path.to_owned(),
            inner,
        }
    }

    /// `sizeText`: returns the expected size of a string when rendered.
    /// Extra spacing is applied to the Y axis.
    pub fn size_text(&self, text: &str, line_spacing: f32) -> Vec2 {
        self.inner.borrow_mut().size_text(text, line_spacing)
    }

    /// `sizeCodePoint`: returns the expected size of a Unicode code point.
    pub fn size_code_point(&self, character: u32, line_spacing: f32) -> Vec2 {
        self.inner
            .borrow_mut()
            .size_code_point(character, line_spacing)
    }

    /// `buildTextCache(text, offsetX, offsetY, color)`.
    pub fn build_text_cache_at(
        &self,
        text: &str,
        offset_x: f32,
        offset_y: f32,
        color: u32,
    ) -> TextCache {
        self.build_text_cache(
            text,
            Vec2::new(offset_x, offset_y),
            color,
            0.0,
            Alignment::Left,
            DEFAULT_LINE_SPACING,
        )
    }

    /// `buildTextCache`: six vertices (a degenerate-joined quad strip) per
    /// glyph, grouped by atlas texture.
    pub fn build_text_cache(
        &self,
        text: &str,
        offset: Vec2,
        color: u32,
        x_len: f32,
        alignment: Alignment,
        line_spacing: f32,
    ) -> TextCache {
        self.build_text_cache_ex(text, offset, color, x_len, alignment, line_spacing, false)
    }

    /// [`build_text_cache`](Self::build_text_cache) that also marks, when
    /// `mark_extra` is set, the glyphs of the `(...)` and `[...]` segments
    /// (brackets included) for [`TextCache::set_colors`] (Batocera's
    /// `extraTextColor`, which tags them through the vertex `saturation`).
    /// Unmarked caches carry no per-glyph data.
    #[allow(clippy::too_many_arguments)]
    pub fn build_text_cache_ex(
        &self,
        text: &str,
        offset: Vec2,
        color: u32,
        x_len: f32,
        alignment: Alignment,
        line_spacing: f32,
        mark_extra: bool,
    ) -> TextCache {
        // Batocera (T3): with a right-to-left UI language, each line is
        // shaped and put in display order (nothing in other languages)
        let text: &str = &if locale::is_rtl() {
            rtl::visual(text)
        } else {
            std::borrow::Cow::Borrowed(text)
        };

        let mut inner = self.inner.borrow_mut();
        let inner = &mut *inner;

        let mut x = offset.x
            + if x_len != 0.0 {
                inner.get_newline_start_offset(text, 0, x_len, alignment)
            } else {
                0.0
            };

        let y_top = inner.get_glyph(u32::from('S')).map_or(0.0, |g| g.bearing.y);
        let y_bot = inner.get_height(line_spacing);
        let mut y = offset.y + (y_bot + y_top) / 2.0;

        // vertices by texture
        let mut vert_map: Vec<Vec<Vertex>> = Vec::new();
        // by texture, the atlas height its vertices were computed for: an
        // atlas growing during the build (a glyph added to it) scales them
        let mut uv_heights: Vec<i32> = Vec::new();
        // the extra-color flags of the glyphs, by texture (`mark_extra`)
        let mut extra_map: Vec<Vec<bool>> = Vec::new();
        let mut in_parenthesis = false;
        let mut in_block = false;

        let mut cursor = 0;
        while cursor < text.len() {
            let character = string_util::chars2_unicode(text, &mut cursor); // also advances cursor

            // invalid character
            if character == 0 {
                continue;
            }

            if character == u32::from('\n') {
                y += inner.get_height(line_spacing);
                x = offset.x
                    + if x_len != 0.0 {
                        inner.get_newline_start_offset(
                            text, cursor, /* cursor is already advanced */
                            x_len, alignment,
                        )
                    } else {
                        0.0
                    };
                continue;
            }

            if mark_extra {
                if character == u32::from('(') {
                    in_parenthesis = true;
                } else if character == u32::from(')') {
                    in_parenthesis = false;
                }
                if character == u32::from('[') {
                    in_block = true;
                } else if character == u32::from(']') {
                    in_block = false;
                }
            }

            let Some(glyph) = inner.get_glyph(character) else {
                continue;
            };

            if vert_map.len() <= glyph.texture {
                vert_map.resize_with(glyph.texture + 1, Vec::new);
                uv_heights.resize(glyph.texture + 1, 0);
            }
            let height = inner.textures[glyph.texture].height;
            if uv_heights[glyph.texture] != height {
                scale_v(
                    &mut vert_map[glyph.texture],
                    uv_heights[glyph.texture],
                    height,
                );
                uv_heights[glyph.texture] = height;
            }
            if mark_extra {
                if extra_map.len() <= glyph.texture {
                    extra_map.resize_with(glyph.texture + 1, Vec::new);
                }
                extra_map[glyph.texture].push(
                    in_parenthesis
                        || in_block
                        || character == u32::from(']')
                        || character == u32::from(')'),
                );
            }
            let verts = &mut vert_map[glyph.texture];

            let glyph_start_x = x + glyph.bearing.x;
            let texture_size = inner.textures[glyph.texture].uv_size();
            let converted_color = color;
            let glyph_w = glyph.tex_size.x * texture_size.x as f32;
            let glyph_h = glyph.tex_size.y * texture_size.y as f32;
            let top = y - glyph.bearing.y;

            let v1 = Vertex::new(
                Vec2::new(glyph_start_x, top).round(),
                Vec2::new(glyph.tex_pos.x, glyph.tex_pos.y),
                converted_color,
            );
            let v2 = Vertex::new(
                Vec2::new(glyph_start_x, top + glyph_h).round(),
                Vec2::new(glyph.tex_pos.x, glyph.tex_pos.y + glyph.tex_size.y),
                converted_color,
            );
            let v3 = Vertex::new(
                Vec2::new(glyph_start_x + glyph_w, top).round(),
                Vec2::new(glyph.tex_pos.x + glyph.tex_size.x, glyph.tex_pos.y),
                converted_color,
            );
            let v4 = Vertex::new(
                Vec2::new(glyph_start_x + glyph_w, top + glyph_h).round(),
                Vec2::new(
                    glyph.tex_pos.x + glyph.tex_size.x,
                    glyph.tex_pos.y + glyph.tex_size.y,
                ),
                converted_color,
            );

            // make duplicates of first and last vertex so this can be
            // rendered as a triangle strip
            verts.extend_from_slice(&[v1, v1, v2, v3, v4, v4]);

            // advance
            x += glyph.advance.x;
        }

        let metrics = CacheMetrics {
            size: inner.size_text(text, line_spacing),
        };
        let vertex_lists = vert_map
            .into_iter()
            .enumerate()
            .filter(|(_, verts)| !verts.is_empty())
            .map(|(i, verts)| VertexList {
                verts: RefCell::new(verts),
                uv_height: Cell::new(uv_heights[i]),
                texture: inner.textures[i].texture.clone(),
                extra: extra_map
                    .get_mut(i)
                    .filter(|e| e.contains(&true))
                    .map(std::mem::take)
                    .unwrap_or_default(),
            })
            .collect();

        inner.clear_face_cache();

        TextCache {
            vertex_lists,
            metrics,
        }
    }

    /// `renderTextCache`.
    pub fn render_text_cache(&self, cache: Option<&TextCache>) {
        let Some(cache) = cache else {
            log::error!("Attempted to draw NULL TextCache!");
            return;
        };

        for list in &cache.vertex_lists {
            let texture = list.texture.borrow();
            debug_assert!(texture.is_some());
            list.follow_atlas(texture.as_ref());

            renderer::bind_texture(texture.as_ref());
            // Batocera creates its glyph atlases `linear` (filtered with
            // its rendering only)
            renderer::set_texture_linear(true);
            renderer::draw_triangle_strips(&list.verts.borrow());
        }
    }

    /// `wrapText`: inserts newlines into text to make it wrap properly.
    pub fn wrap_text(&self, text: &str, x_len: f32) -> String {
        self.inner.borrow_mut().wrap_text(text, x_len)
    }

    /// `sizeWrappedText`: returns the expected size of a string after
    /// wrapping is applied.
    pub fn size_wrapped_text(&self, text: &str, x_len: f32, line_spacing: f32) -> Vec2 {
        let mut inner = self.inner.borrow_mut();
        let text = inner.wrap_text(text, x_len);
        inner.size_text(&text, line_spacing)
    }

    /// `getWrappedTextCursorOffset`: returns the position of the cursor
    /// after moving "cursor" characters (`stop` is a byte offset into
    /// `text`).
    pub fn get_wrapped_text_cursor_offset(
        &self,
        text: &str,
        x_len: f32,
        stop: usize,
        line_spacing: f32,
    ) -> Vec2 {
        let mut inner = self.inner.borrow_mut();
        let wrapped_text = inner.wrap_text(text, x_len);

        let mut line_width = 0.0f32;
        let mut y = 0.0f32;

        let mut wrap_cursor = 0;
        let mut cursor = 0;
        while cursor < stop {
            let wrapped_character = string_util::chars2_unicode(&wrapped_text, &mut wrap_cursor);
            let character = string_util::chars2_unicode(text, &mut cursor);

            if wrapped_character == u32::from('\n') && character != u32::from('\n') {
                //this is where the wordwrap inserted a newline
                //reset lineWidth and increment y, but don't consume a cursor character
                line_width = 0.0;
                y += inner.get_height(line_spacing);

                cursor = string_util::prev_cursor(text, cursor); // unconsume
                continue;
            }

            if character == u32::from('\n') {
                line_width = 0.0;
                y += inner.get_height(line_spacing);
                continue;
            }

            if let Some(glyph) = inner.get_glyph(character) {
                line_width += glyph.advance.x;
            }
        }

        Vec2::new(line_width, y)
    }

    /// `getHeight`: the tallest glyph bitmap of the font times
    /// `line_spacing`.
    pub fn get_height(&self, line_spacing: f32) -> f32 {
        self.inner.borrow().get_height(line_spacing)
    }

    /// `getLetterHeight`: the height of the 'S' bitmap.
    pub fn get_letter_height(&self) -> f32 {
        let mut inner = self.inner.borrow_mut();
        let Some(glyph) = inner.get_glyph(u32::from('S')) else {
            return 0.0;
        };
        glyph.tex_size.y * inner.textures[glyph.texture].uv_size().y as f32
    }

    /// `getSize`.
    pub fn get_size(&self) -> i32 {
        self.size
    }

    /// `getPath`.
    pub fn get_path(&self) -> &str {
        &self.path
    }

    /// Whether the font uses the fallback chain the fonts got now use (see
    /// [`set_batocera_theme_fonts`]).
    pub fn has_current_fallback_fonts(&self) -> bool {
        let batocera = crate::core::theme_data::environment().batocera_fonts;
        self.inner.borrow().fallback == current_fallback_fonts(batocera)
    }

    /// `getDefaultPath`.
    pub fn get_default_path() -> &'static str {
        FONT_PATH_REGULAR
    }

    /// `getFromTheme`: `orig` (possibly none) unless the element sets
    /// `fontPath` / `fontSize` within `properties`.
    pub fn get_from_theme(
        elem: &ThemeElement,
        properties: u32,
        orig: Option<&Rc<Font>>,
    ) -> Option<Rc<Font>> {
        if properties & theme_flags::FONT_PATH == 0 && properties & theme_flags::FONT_SIZE == 0 {
            return orig.cloned();
        }

        let env = crate::core::theme_data::environment();
        let mut size = orig.map_or(font_size_medium() as i32, |f| f.size);
        // (`orig`'s path is already the file it loaded)
        let mut path = orig.map_or_else(
            || default_font_file(Self::get_default_path(), env.batocera_fonts).to_owned(),
            |f| f.path.clone(),
        );
        // `orig`'s size is already scaled (Batocera's `FontScale`)
        let mut scaled = orig.is_some();

        let sh = renderer::get_screen_height() as f32;
        if properties & theme_flags::FONT_SIZE != 0 && elem.has("fontSize") {
            size = (sh * elem.get_float("fontSize")) as i32;
            scaled = false;
        }
        if properties & theme_flags::FONT_PATH != 0 && elem.has("fontPath") {
            // the file the theme names, ES's `:/opensans...` included on a
            // Batocera installation (Batocera loads what the theme names)
            path = elem.get_string("fontPath").to_owned();
        }

        // Batocera bug fixed: Batocera scales `orig`'s size again when the
        // element only sets `fontPath` (a font 1.31 times larger each time
        // on a small screen)
        if !scaled {
            size = Self::scaled_size(size, env.font_scale);
        }
        Some(Self::get_file(size, &path, env.batocera_fonts))
    }

    /// `getMemUsage`: an approximation of VRAM used by this font's texture
    /// (in bytes).
    ///
    /// ES quirk: atlases are counted at 4 bytes per texel although they are
    /// alpha textures (1 byte per texel, here as in ES).
    pub fn get_mem_usage(&self) -> usize {
        let inner = self.inner.borrow();
        let mut mem_usage = 0;
        for tex in &inner.textures {
            mem_usage += (tex.texture_size.x * tex.texture_size.y * 4) as usize;
        }

        for face in inner.face_cache.values() {
            mem_usage += face.data.len();
        }

        mem_usage
    }

    /// `getTotalMemUsage`: an approximation of total VRAM used by font
    /// textures (in bytes); forgets the fonts no longer alive.
    pub fn get_total_mem_usage() -> usize {
        let fonts: Vec<Rc<Font>> = FONT_MAP.with(|map| {
            let mut map = map.borrow_mut();
            map.retain(|_, f| f.strong_count() > 0);
            map.values().filter_map(Weak::upgrade).collect()
        });

        fonts.iter().map(|f| f.get_mem_usage()).sum()
    }
}

impl IReloadable for Font {
    /// `unload`.
    fn unload(&self) -> bool {
        let mut inner = self.inner.borrow_mut();
        if inner.loaded {
            inner.unload_textures();
            inner.loaded = false;
            return true;
        }

        false
    }

    /// `reload`.
    fn reload(&self) {
        let mut inner = self.inner.borrow_mut();
        if inner.loaded {
            return;
        }

        inner.rebuild_textures();
        inner.loaded = true;
    }
}

impl Drop for Font {
    /// `~Font`.
    fn drop(&mut self) {
        self.unload();
    }
}

/// `TextCache::VertexList`.
#[derive(Debug)]
struct VertexList {
    verts: RefCell<Vec<Vertex>>,
    /// The atlas height the texture coordinates are relative to: an atlas
    /// that grew since is followed at the next draw
    /// ([`VertexList::follow_atlas`]).
    uv_height: Cell<i32>,
    /// this follows the texture across unload/reload (when launching a game)
    texture: TextureSlot,
    /// Per glyph: drawn in the extra color (see
    /// [`Font::build_text_cache_ex`]); empty when no glyph is.
    extra: Vec<bool>,
}

/// `TextCache::CacheMetrics`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CacheMetrics {
    pub size: Vec2,
}

/// `class TextCache`: used to store a sort of "pre-rendered" string.
///
/// When a TextCache is constructed ([`Font::build_text_cache`]), the
/// vertices and texture coordinates of the string are calculated and stored
/// in the TextCache object. Rendering a previously constructed TextCache
/// ([`Font::render_text_cache`]) every frame is MUCH faster than rebuilding
/// one every frame.
#[derive(Debug, Default)]
pub struct TextCache {
    vertex_lists: Vec<VertexList>,
    pub metrics: CacheMetrics,
}

impl TextCache {
    /// `setColor`.
    pub fn set_color(&mut self, color: u32) {
        let converted_color = color;

        for list in &mut self.vertex_lists {
            for vert in list.verts.get_mut() {
                vert.col = converted_color;
            }
        }
    }

    /// `setColors` (Batocera): `extra_color` for the glyphs marked by
    /// [`Font::build_text_cache_ex`], `color` for the others.
    pub fn set_colors(&mut self, color: u32, extra_color: u32) {
        for list in &mut self.vertex_lists {
            if list.extra.is_empty() {
                for vert in list.verts.get_mut() {
                    vert.col = color;
                }
                continue;
            }
            for (glyph, &extra) in list
                .verts
                .get_mut()
                .as_chunks_mut::<6>()
                .0
                .iter_mut()
                .zip(&list.extra)
            {
                let col = if extra { extra_color } else { color };
                for vert in glyph {
                    vert.col = col;
                }
            }
        }
    }

    /// Whether some glyph is marked for the extra color.
    #[cfg(test)]
    pub fn has_extra(&self) -> bool {
        self.vertex_lists.iter().any(|l| !l.extra.is_empty())
    }

    /// The vertices of each texture list, in ES's order.
    pub fn vertex_lists(&self) -> impl Iterator<Item = std::cell::Ref<'_, [Vertex]>> {
        self.vertex_lists
            .iter()
            .map(|l| std::cell::Ref::map(l.verts.borrow(), Vec::as_slice))
    }

    /// The vertices of each texture list with the texture coordinates ES
    /// computes, relative to its 2048x512 atlas (see
    /// [`FontTexture::height`]: the same texels): for the comparisons
    /// with the reference ES.
    pub fn vertex_lists_in_es_atlas(&self) -> Vec<Vec<Vertex>> {
        self.vertex_lists
            .iter()
            .map(|l| {
                let mut verts = l.verts.borrow().clone();
                scale_v(&mut verts, l.uv_height.get(), TEXTURE_SIZE.y);
                verts
            })
            .collect()
    }
}

impl VertexList {
    /// Scales the texture coordinates to the atlas `texture` if it grew
    /// since they were computed ([`FontInner::grow_atlas`]): once per
    /// growth, exactly (powers of two).
    fn follow_atlas(&self, texture: Option<&TextureRef>) {
        let Some(texture) = texture else { return };
        let height = texture.height() as i32;
        if height != self.uv_height.get() {
            scale_v(&mut self.verts.borrow_mut(), self.uv_height.get(), height);
            self.uv_height.set(height);
        }
    }
}

/// Scales the texture rows of `verts`, relative to an atlas `from` texels
/// high, to one `to` texels high (`from` 0: none yet). Exact: both are
/// powers of two.
fn scale_v(verts: &mut [Vertex], from: i32, to: i32) {
    if from == 0 || from == to {
        return;
    }
    let scale = from as f32 / to as f32;
    for vert in verts {
        vert.tex.y *= scale;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::renderer::Pixels;

    fn font() -> Rc<Font> {
        // `cargo test` runs in the repository root, which has resources/.
        Font::get(32, FONT_PATH_REGULAR)
    }

    fn width(f: &Font, text: &str) -> f32 {
        f.size_text(text, 1.0).x
    }

    #[test]
    fn freetype_metrics_at_32px() {
        let _lock = crate::core::test_lock::lock();
        let f = font();
        let mut inner = f.inner.borrow_mut();
        let s = inner.get_glyph(u32::from('S')).unwrap();
        assert_eq!(s.advance, Vec2::new(13.0, 32.0));
        assert_eq!(s.bearing, Vec2::new(1.0, 24.0));
        assert_eq!(s.tex_size.x * 2048.0, 11.0);
        let rows = inner.textures[s.texture].height as f32;
        assert_eq!(s.tex_size.y * rows, 25.0);
        let g = inner.get_glyph(u32::from('g')).unwrap();
        assert_eq!(g.bearing, Vec2::new(0.0, 18.0));
        assert_eq!(g.tex_size.y * rows, 26.0);
        assert_eq!(inner.get_glyph(u32::from(' ')).unwrap().advance.x, 7.0);
        assert_eq!(inner.get_glyph(u32::from('W')).unwrap().advance.x, 23.0);
        // The tallest ASCII bitmap.
        assert_eq!(inner.max_glyph_height, 33);
        drop(inner);
        assert_eq!(f.get_letter_height(), 25.0);
        assert_eq!(f.get_height(1.0), 33.0);
        assert_eq!(f.get_height(DEFAULT_LINE_SPACING), 49.5);
        assert_eq!(f.get_size(), 32);
        assert!(
            f.get_path()
                .ends_with("opensans_hebrew_condensed_regular.ttf")
        );
    }

    #[test]
    fn fonts_are_shared_per_path_and_size() {
        let _lock = crate::core::test_lock::lock();
        let a = font();
        let b = Font::get(32, FONT_PATH_REGULAR);
        let c = Font::get(20, FONT_PATH_REGULAR);
        let d = Font::get(32, "");
        assert!(Rc::ptr_eq(&a, &b));
        assert!(!Rc::ptr_eq(&a, &c));
        assert!(Rc::ptr_eq(&a, &d));
        // One 2048x512 atlas counted at 4 bytes per texel; the face cache is
        // cleared after construction.
        assert_eq!(a.get_mem_usage(), 2048 * 512 * 4);
        assert_eq!(Font::get_total_mem_usage(), 2 * 2048 * 512 * 4);
        drop(c);
        assert_eq!(Font::get_total_mem_usage(), 2048 * 512 * 4);
    }

    #[test]
    fn batocera_font_scale_applies_once() {
        let _lock = crate::core::test_lock::lock();
        let previous = crate::core::theme_data::environment();
        crate::core::theme_data::set_environment(crate::core::theme_data::ThemeEnvironment {
            font_scale: 1.31,
            ..Default::default()
        });
        assert_eq!(Font::get(20, FONT_PATH_REGULAR).get_size(), 26);
        assert_eq!(Font::get_unscaled(20, FONT_PATH_REGULAR).get_size(), 20);
        crate::core::theme_data::set_environment((*previous).clone());
        assert_eq!(Font::get(20, FONT_PATH_REGULAR).get_size(), 20);
    }

    #[test]
    fn batocera_installation_default_font_is_ubuntu_condensed() {
        use crate::core::theme_data::{ThemeEnvironment, set_environment};

        let _lock = crate::core::test_lock::lock();
        // the theme sizes below derive from the screen, which is
        // process-wide: a 1280x720 one (other tests install tiny screens,
        // or none, where they would be 0 px)
        crate::core::components::test_util::screen();
        let previous = crate::core::theme_data::environment();
        let theme = crate::core::components::test_util::theme(
            "<view name=\"basic\">\
             <text name=\"a\"><fontSize>0.05</fontSize></text>\
             <text name=\"b\"><fontPath>:/opensans_hebrew_condensed_light.ttf</fontPath></text>\
             </view>",
        );
        let elem = |name: &str| theme.get_element("basic", name, "text").unwrap().clone();
        let all = theme_flags::FONT_PATH | theme_flags::FONT_SIZE;

        // elsewhere: ES's files
        assert!(!previous.batocera_fonts);
        assert_eq!(
            Font::get(20, FONT_PATH_REGULAR).get_path(),
            FONT_PATH_REGULAR
        );
        assert_eq!(default_font_file(FONT_PATH_LIGHT, false), FONT_PATH_LIGHT);

        set_environment(ThemeEnvironment {
            batocera_fonts: true,
            ..Default::default()
        });
        // Batocera's Linux FONT_PATH_REGULAR and FONT_PATH_LIGHT: one file,
        // one font per size
        let regular = Font::get(20, FONT_PATH_REGULAR);
        assert_eq!(regular.get_path(), FONT_PATH_BATOCERA);
        assert!(Rc::ptr_eq(&regular, &Font::get(20, FONT_PATH_LIGHT)));
        assert!(Rc::ptr_eq(
            &regular,
            &Font::get_unscaled(20, Font::get_default_path())
        ));
        assert!(Rc::ptr_eq(&regular, &Font::get(20, "")));
        // other files are kept
        assert_eq!(
            Font::get(20, ":/fonts/icons.ttf").get_path(),
            ":/fonts/icons.ttf"
        );
        // theme fonts: the default font unless the theme names a file
        let a = Font::get_from_theme(&elem("a"), all, None).unwrap();
        assert_eq!(a.get_path(), FONT_PATH_BATOCERA);
        let b = Font::get_from_theme(&elem("b"), all, None).unwrap();
        assert_eq!(b.get_path(), FONT_PATH_LIGHT);
        let b = Font::get_from_theme(&elem("b"), all, Some(&regular)).unwrap();
        assert_eq!(b.get_path(), FONT_PATH_LIGHT);
        // Ubuntu Condensed's metrics: Batocera 43.1's FONT_SIZE_SMALL line
        // at 1080 lines (37 px) is 54 px, opensans' 57
        assert_eq!(Font::get(37, FONT_PATH_REGULAR).get_height(1.5), 54.0);
        set_environment((*previous).clone());
        assert_eq!(Font::get(37, FONT_PATH_REGULAR).get_height(1.5), 57.0);
    }

    #[test]
    fn atlases_grow_on_demand_with_es_texels() {
        let _lock = crate::core::test_lock::lock();
        let f = Font::get(47, FONT_PATH_REGULAR);
        let alpha = |f: &Font| {
            let inner = f.inner.borrow();
            let texture = inner.textures[0].texture.borrow().clone().unwrap();
            let texels = match &*texture.pixels() {
                renderer::Pixels::Alpha(p) => p.clone(),
                renderer::Pixels::Rgba(_) => unreachable!(),
            };
            (texture.width(), texture.height(), texels)
        };
        let early = f.build_text_cache_at("AB", 0.0, 0.0, 0xFFFF_FFFF);
        let (w, h, small) = alpha(&f);
        assert_eq!((w, h), (2048, INITIAL_ATLAS_HEIGHT as u32));

        // enough glyphs for several rows of the 2048-wide atlas
        let many: String = (0x21u8..0x7f).map(char::from).chain('¡'..='ÿ').collect();
        let _late = f.build_text_cache_at(&many, 0.0, 0.0, 0xFFFF_FFFF);
        let (w, h, grown) = alpha(&f);
        assert_eq!(w, 2048);
        assert!(
            h > INITIAL_ATLAS_HEIGHT as u32 && h <= 512 && h.is_power_of_two(),
            "{h}"
        );
        // the glyphs placed as ES places them: the first ones unchanged
        assert!(small.iter().zip(&grown).all(|(a, b)| *a == 0 || a == b));
        // ES's placement: the last row ends above row 512 with a free row
        let inner = f.inner.borrow();
        let bottom = inner
            .glyph_map
            .values()
            .map(|g| ((g.tex_pos.y + g.tex_size.y) * h as f32) as u32)
            .max()
            .unwrap();
        assert!(bottom < h, "{bottom} {h}");
        drop(inner);

        // a cache built before follows the atlas at its next draw: the
        // coordinates of a cache built now
        let fresh = f.build_text_cache_at("AB", 0.0, 0.0, 0xFFFF_FFFF);
        let texture = f.inner.borrow().textures[0].texture.borrow().clone();
        for list in &early.vertex_lists {
            list.follow_atlas(texture.as_ref());
        }
        let verts = |c: &TextCache| {
            c.vertex_lists()
                .flat_map(|l| l.to_vec())
                .collect::<Vec<_>>()
        };
        assert_eq!(verts(&early), verts(&fresh));
        // ES's coordinates, in its 512-row atlas: the same texel rows
        let es = early.vertex_lists_in_es_atlas();
        for (ours, es) in verts(&early).iter().zip(es.iter().flatten()) {
            assert_eq!(es.tex.y * 512.0, ours.tex.y * h as f32);
            assert_eq!(es.tex.x, ours.tex.x);
        }
        // ES's memory accounting is kept (2048x512, 4 bytes per texel)
        assert!(f.get_mem_usage() >= 2048 * 512 * 4);
    }

    /// The glyph an atlas grows for is uploaded with its own bitmap, not
    /// with the last one the growth rendered again (the carousel's "a"
    /// drawn as a "7" at 1080 lines).
    #[test]
    fn a_glyph_growing_its_atlas_keeps_its_bitmap() {
        let _lock = crate::core::test_lock::lock();
        // a size no other test uses: a fresh font, grown by the glyphs of
        // the second row
        let f = Font::get(61, FONT_PATH_REGULAR);
        let many: String = (0x21u8..0x7f).map(char::from).chain('¡'..='ÿ').collect();
        let mut grew = 0;
        for c in many.chars() {
            let before = f.inner.borrow().textures.last().map(|t| t.height);
            let _ = f.build_text_cache_at(&c.to_string(), 0.0, 0.0, 0xFFFF_FFFF);
            let inner = &mut *f.inner.borrow_mut();
            if before.is_some_and(|h| h != inner.textures.last().unwrap().height) {
                grew += 1;
            }
            // every atlas holds its glyphs as FreeType renders them
            for index in 0..inner.textures.len() {
                let texture = inner.textures[index].texture.borrow().clone().unwrap();
                let texels = match &*texture.pixels() {
                    renderer::Pixels::Alpha(p) => p.clone(),
                    renderer::Pixels::Rgba(_) => unreachable!(),
                };
                let expected = inner.atlas_texels(index).unwrap();
                assert!(texels == expected, "atlas {index} after {c:?}");
            }
        }
        assert!(grew > 0, "no glyph grew an atlas holding glyphs");
    }

    #[test]
    fn find_empty_shelf_packing() {
        let mut t = FontTexture::new();
        assert_eq!(t.find_empty(Vec2i::new(2048, 1)), None);
        assert_eq!(t.find_empty(Vec2i::new(1, 512)), None);
        assert_eq!(t.find_empty(Vec2i::new(2000, 10)), Some(Vec2i::new(0, 0)));
        assert_eq!(t.find_empty(Vec2i::new(40, 20)), Some(Vec2i::new(2001, 0)));
        // 2042 + 6 >= 2048: next row, 1px below the tallest glyph.
        assert_eq!(t.find_empty(Vec2i::new(6, 5)), Some(Vec2i::new(0, 21)));
        assert_eq!(t.row_height, 5);
        assert_eq!(t.find_empty(Vec2i::new(3, 400)), Some(Vec2i::new(7, 21)));
        // Doesn't fit below: full.
        assert_eq!(t.find_empty(Vec2i::new(2045, 100)), None);
    }

    #[test]
    fn size_text_and_newline_quirk() {
        let _lock = crate::core::test_lock::lock();
        let f = font();
        assert_eq!(f.size_text("", 1.5), Vec2::new(0.0, 49.5));
        assert_eq!(f.size_text("A", 1.5), Vec2::new(14.0, 49.5));
        // ES quirk: the '\n' glyph advance (12px, the missing glyph) counts
        // on the second line: 12 + 23.
        assert_eq!(f.size_text("A\nW", 1.0), Vec2::new(35.0, 66.0));
        assert_eq!(
            f.size_code_point(u32::from('\n'), 1.0),
            Vec2::new(0.0, 66.0)
        );
        assert_eq!(
            f.size_code_point(u32::from('W'), 1.0),
            Vec2::new(23.0, 33.0)
        );
    }

    #[test]
    fn wrap_text_cases() {
        let _lock = crate::core::test_lock::lock();
        let f = font();
        assert_eq!(f.wrap_text("abc", 0.0), "");
        assert_eq!(f.wrap_text("", 100.0), "");
        let w = width(&f, "aaa ");
        assert_eq!(f.wrap_text("aaa bbb", w + 1.0), "aaa \nbbb");
        assert_eq!(f.wrap_text("aaa bbb", 1000.0), "aaa bbb");
        // No whitespace: cut before the character that overflowed.
        let w3 = width(&f, "abc");
        assert_eq!(f.wrap_text("abcdef", w3 + 0.5), "abc\ndef");
        // Ending exactly at the edge stays on the line.
        assert_eq!(f.wrap_text("abc", w3), "abc");
        // Existing newlines reset the line width.
        assert_eq!(f.wrap_text("aaa\nbbb", w + 1.0), "aaa\nbbb");
        // Deviation: a character wider than the box gets its own line (ES
        // loops forever).
        assert_eq!(f.wrap_text("WW", 5.0), "W\nW\n");
        // Multi-byte characters are never split.
        let e = width(&f, "éé");
        assert_eq!(f.wrap_text("ééé", e + 0.5), "éé\né");

        let size = f.size_wrapped_text("aaa bbb", w + 1.0, 1.0);
        // The '\n' advance quirk of sizeText applies to the wrapped text.
        assert_eq!(size, Vec2::new(12.0 + width(&f, "bbb"), 66.0));
    }

    #[test]
    fn wrapped_cursor_offset() {
        let _lock = crate::core::test_lock::lock();
        let f = font();
        let w = width(&f, "aaa ");
        let text = "aaa bbb";
        assert_eq!(
            f.get_wrapped_text_cursor_offset(text, w + 1.0, 2, 1.0),
            Vec2::new(width(&f, "aa"), 0.0)
        );
        assert_eq!(
            f.get_wrapped_text_cursor_offset(text, w + 1.0, text.len(), 1.0),
            Vec2::new(width(&f, "bbb"), 33.0)
        );
        assert_eq!(
            f.get_wrapped_text_cursor_offset("a\nb", 1000.0, 3, 1.5),
            Vec2::new(width(&f, "b"), 49.5)
        );
    }

    fn positions(cache: &TextCache) -> Vec<(f32, f32)> {
        cache
            .vertex_lists()
            .flat_map(|l| l.to_vec())
            .map(|v| (v.pos.x, v.pos.y))
            .collect()
    }

    #[test]
    fn text_cache_vertex_layout() {
        let _lock = crate::core::test_lock::lock();
        let f = font();
        let cache = f.build_text_cache(
            "S",
            Vec2::new(10.0, 20.0),
            0x1122_33FF,
            0.0,
            Alignment::Left,
            1.5,
        );
        // y = 20 + (49.5 + 24) / 2 = 56.75; top = 32.75, bottom = 57.75.
        assert_eq!(
            positions(&cache),
            vec![
                (11.0, 33.0),
                (11.0, 33.0),
                (11.0, 58.0),
                (22.0, 33.0),
                (22.0, 58.0),
                (22.0, 58.0)
            ]
        );
        let s = f.inner.borrow_mut().get_glyph(u32::from('S')).unwrap();
        let verts: Vec<Vertex> = cache.vertex_lists().flat_map(|l| l.to_vec()).collect();
        assert_eq!(verts[1].tex, s.tex_pos);
        assert_eq!(
            verts[2].tex,
            Vec2::new(s.tex_pos.x, s.tex_pos.y + s.tex_size.y)
        );
        assert_eq!(
            verts[3].tex,
            Vec2::new(s.tex_pos.x + s.tex_size.x, s.tex_pos.y)
        );
        assert!(verts.iter().all(|v| v.col == 0x1122_33FF));
        assert_eq!(cache.metrics.size, Vec2::new(13.0, 49.5));

        // Spaces emit degenerate quads; '\n' none.
        let cache = f.build_text_cache_at("S S\nS", 0.0, 0.0, 0xFFFF_FFFF);
        assert_eq!(cache.vertex_lists().map(|l| l.len()).sum::<usize>(), 4 * 6);
        let p = positions(&cache);
        // Third glyph: x = 13 + 7 + 1 bearing; next line starts at x = 0.
        assert_eq!(p[12].0, 21.0);
        assert_eq!(p[18], (1.0, p[0].1 + 49.0));
    }

    #[test]
    fn text_cache_alignment() {
        let _lock = crate::core::test_lock::lock();
        let f = font();
        let first_x = |text: &str, align: Alignment| {
            let cache = f.build_text_cache(text, Vec2::ZERO, 0xFFFF_FFFF, 100.0, align, 1.5);
            positions(&cache)
                .iter()
                .step_by(6)
                .map(|p| p.0)
                .collect::<Vec<_>>()
        };
        // (100 - 13) / 2 = 43.5, + bearing 1 -> 44.5 rounds half up to 45.
        assert_eq!(first_x("S", Alignment::Center), vec![45.0]);
        assert_eq!(first_x("S", Alignment::Right), vec![88.0]);
        assert_eq!(first_x("S", Alignment::Left), vec![1.0]);
        assert_eq!(first_x("S", Alignment::Top), vec![1.0]);
        // Each line is aligned on its own: (100 - 26) / 2 = 37.
        assert_eq!(first_x("S\nSS", Alignment::Center), vec![45.0, 38.0, 51.0]);
    }

    #[test]
    fn set_color_and_render() {
        let _lock = crate::core::test_lock::lock();
        let f = font();
        let mut cache = f.build_text_cache_at("Hi", 0.0, 0.0, 0x0000_00FF);
        cache.set_color(0xABCD_EF80);
        assert!(
            cache
                .vertex_lists()
                .flat_map(|l| l.to_vec())
                .all(|v| v.col == 0xABCD_EF80)
        );
        f.render_text_cache(Some(&cache));
        f.render_text_cache(None);
    }

    fn alpha_sum(f: &Font) -> u64 {
        let inner = f.inner.borrow();
        let slot = inner.textures[0].texture.borrow();
        let Some(tex) = slot.as_ref() else { return 0 };
        let Pixels::Alpha(p) = &*tex.pixels() else {
            panic!("font atlas is not an alpha texture")
        };
        p.iter().map(|&a| u64::from(a)).sum()
    }

    #[test]
    fn unload_and_reload_rebuild_the_atlas() {
        let _lock = crate::core::test_lock::lock();
        let f = Font::get(24, FONT_PATH_LIGHT);
        let cache = f.build_text_cache_at("Hello", 0.0, 0.0, 0xFFFF_FFFF);
        let before = alpha_sum(&f);
        assert!(before > 0);
        assert!(f.unload());
        assert!(!f.unload());
        assert_eq!(alpha_sum(&f), 0);
        assert!(
            cache
                .vertex_lists
                .iter()
                .all(|l| l.texture.borrow().is_none())
        );
        f.reload();
        assert_eq!(alpha_sum(&f), before);
        // The text cache follows the new texture.
        assert!(
            cache
                .vertex_lists
                .iter()
                .all(|l| l.texture.borrow().is_some())
        );
    }

    #[test]
    fn atlases_are_released_once_on_the_gpu_and_rebuilt_on_reload() {
        let _lock = crate::core::test_lock::lock();
        let f = Font::get(25, FONT_PATH_LIGHT);
        let _cache = f.build_text_cache_at("Hello", 0.0, 0.0, 0xFFFF_FFFF);
        let before = alpha_sum(&f);
        let mem = f.get_mem_usage();
        let atlas = || {
            f.inner.borrow().textures[0]
                .texture
                .borrow()
                .clone()
                .unwrap()
        };
        let texels = || match &*atlas().pixels() {
            Pixels::Alpha(p) => p.clone(),
            Pixels::Rgba(_) => unreachable!(),
        };
        let original = texels();
        // a GPU backend uploaded it: the RAM copy goes (ES's atlases live
        // in VRAM only); the accounting is unchanged
        atlas().on_uploaded();
        assert!(atlas().is_released());
        assert_eq!(f.get_mem_usage(), mem);
        // a CPU reader (a glow) gets the same texels back, rendered again,
        // and they stay
        atlas().ensure_texels();
        assert!(!atlas().is_released());
        assert_eq!(texels(), original);
        atlas().on_uploaded();
        assert!(!atlas().is_released());
        // a new atlas (after a reload) is released again
        assert!(f.unload());
        f.reload();
        atlas().on_uploaded();
        assert!(atlas().is_released());
        // new glyphs (ASCII is loaded with the font) are kept for the
        // backend
        let _more = f.build_text_cache_at("éàü", 0.0, 0.0, 0xFFFF_FFFF);
        let pending = atlas().take_pending();
        assert!(!pending.is_empty());
        assert!(pending.iter().all(|(_, p)| matches!(p, Pixels::Alpha(_))));
        // unload / reload (a game launch): the glyphs are rendered again
        // into a new atlas held in RAM until uploaded
        assert!(f.unload());
        f.reload();
        assert!(!atlas().is_released());
        assert!(alpha_sum(&f) > before);
    }

    #[test]
    fn missing_font_file_has_no_glyphs() {
        let _lock = crate::core::test_lock::lock();
        let f = Font::get(16, "/nonexistent/font.ttf");
        // Glyphs come from the fallback fonts installed on the system, if
        // any; without them nothing is measured (the bundled fallback fonts
        // have no ASCII).
        assert_eq!(f.get_size(), 16);
        if get_fallback_font_paths().is_empty() {
            assert_eq!(f.get_height(1.0), 0.0);
            assert_eq!(f.size_text("abc", 1.0).x, 0.0);
        }
    }

    #[test]
    fn canonical_font_paths_are_remembered_and_bounded() {
        // (the `exists` answers `getCanonicalPath` caches are shared)
        let _lock = crate::core::test_lock::lock();
        let dir = std::env::temp_dir().join(format!("ms-font-canon-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("real")).unwrap();
        std::fs::write(dir.join("real/a.ttf"), b"").unwrap();
        std::os::unix::fs::symlink(dir.join("real"), dir.join("link")).unwrap();
        let link = format!("{}/link/a.ttf", dir.display());
        let real = format!("{}/real/a.ttf", dir.display());

        CANONICAL_PATHS.with_borrow_mut(HashMap::clear);
        // ES's canonical path: the symlink resolved
        assert_eq!(canonical_font_path(&link), real);
        assert_eq!(
            canonical_font_path(&link),
            file_system_util::get_canonical_path(&link)
        );
        // remembered: the file system is not asked again
        std::fs::remove_file(dir.join("link")).unwrap();
        assert_eq!(canonical_font_path(&link), real);
        assert_eq!(canonical_font_path(":/fonts/x.ttf"), ":/fonts/x.ttf");

        // bounded: the cache starts over when full
        for i in 0..3 * CANONICAL_PATHS_MAX {
            let p = format!("{}/real/{i}.ttf", dir.display());
            assert_eq!(canonical_font_path(&p), p);
            assert!(CANONICAL_PATHS.with_borrow(HashMap::len) <= CANONICAL_PATHS_MAX);
        }
        CANONICAL_PATHS.with_borrow_mut(HashMap::clear);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn white_space() {
        for c in [' ', '\n', '\t', '\x0B', '\x0C', '\r'] {
            assert!(is_white_space(u32::from(c)));
        }
        assert!(!is_white_space(0xA0));
    }

    /// The chain of a machine without system fonts (MiSTer Linux): the
    /// bundled fonts of `resources/fonts/`, found through the cwd.
    fn with_bundled_chain_only<R>(f: impl FnOnce(&Vec<FallbackFont>) -> R) -> R {
        let chain = Rc::new(build_fallback_chain(Vec::new(), resolve_bundled_font));
        TEST_FALLBACK_CHAIN.with(|c| *c.borrow_mut() = Some(chain.clone()));
        let result = f(&chain);
        TEST_FALLBACK_CHAIN.with(|c| *c.borrow_mut() = None);
        result
    }

    /// The path of the face holding `id`, and the faces opened to find it.
    fn face_for(font: &Font, chain: &[FallbackFont], id: u32) -> (Option<String>, Vec<usize>) {
        let mut inner = font.inner.borrow_mut();
        inner.clear_face_cache();
        let index = inner.get_face_index_for_char(id);
        let opened = inner.face_cache.keys().copied().collect();
        let path = index.map(|i| {
            if i == 0 {
                inner.path.clone()
            } else {
                chain[i - 1].path.clone()
            }
        });
        inner.clear_face_cache();
        (path, opened)
    }

    #[test]
    fn bundled_chain_order() {
        let _lock = crate::core::test_lock::lock();
        let resolve = |r: &str| Some(format!("/x/{}", r.trim_start_matches(":/")));
        let chain = build_fallback_chain(vec!["/sys/DejaVuSans.ttf".into()], resolve);
        let paths: Vec<&str> = chain.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "/x/fonts/icons.ttf",
                "/sys/DejaVuSans.ttf",
                "/x/fonts/latin-greek-cyrillic.ttf",
                "/x/opensans_hebrew_condensed_regular.ttf",
                "/x/fonts/arabic.ttf",
                "/x/fonts/cjk.ttf",
                "/x/fonts/hangul.ttf",
            ]
        );
        // the system fonts serve everything, the bundled ones their ranges
        assert!(chain[1].serves(0x41) && chain[1].serves(0x3042));
        assert!(chain[0].serves(0xF011) && !chain[0].serves(0x41));
        assert!(chain[5].serves(0x3042) && !chain[5].serves(0xAC00));
        // a missing bundled file is left out
        assert!(build_fallback_chain(Vec::new(), |_| None).is_empty());

        // without DejaVu Sans (MiSTer Linux), its Latin subset at its place,
        // for Basic Latin and Latin-1 only
        let chain = build_fallback_chain(vec!["/sys/FreeMono.ttf".into()], resolve);
        let paths: Vec<&str> = chain.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            paths[..3],
            [
                "/x/fonts/icons.ttf",
                "/x/fonts/latin.ttf",
                "/sys/FreeMono.ttf"
            ]
        );
        assert!(chain[1].serves(u32::from('S')) && chain[1].serves(0xE9));
        assert!(!chain[1].serves(0x0416) && !chain[1].serves(0x7F) && !chain[1].serves(0x3042));
    }

    #[test]
    fn bundled_fonts_serve_their_scripts() {
        let _lock = crate::core::test_lock::lock();
        with_bundled_chain_only(|chain| {
            assert_eq!(chain.len(), 7, "{chain:?}");
            // a font without Latin letters (the icon font, as a theme's
            // icon font with digits only): DejaVu Sans' as on a PC
            let icons = Font::get(23, ICON_FONT.0);
            let (path, opened) = face_for(&icons, chain, u32::from('S'));
            assert!(path.unwrap().ends_with("fonts/latin.ttf"));
            assert_eq!(opened, [0, 2]);
            let font = Font::get(23, FONT_PATH_REGULAR);
            let expect = |id: u32, file: &str| {
                let (path, _) = face_for(&font, chain, id);
                let path = path.unwrap_or_else(|| panic!("no face for U+{id:04X}"));
                assert!(path.ends_with(file), "U+{id:04X}: {path}");
            };
            expect(u32::from('A'), "opensans_hebrew_condensed_regular.ttf");
            expect(0xF011, "fonts/icons.ttf"); // power icon
            expect(0xF1B9, "fonts/icons.ttf"); // car icon
            expect(0x3042, "fonts/cjk.ttf"); // あ
            expect(0x30AB, "fonts/cjk.ttf"); // カ
            expect(0x4E2D, "fonts/cjk.ttf"); // 中
            expect(0xAC00, "fonts/hangul.ttf"); // 가
            expect(0xD7A3, "fonts/hangul.ttf"); // 힣
            expect(0x3131, "fonts/hangul.ttf"); // ㄱ
            expect(0x0628, "fonts/arabic.ttf"); // ب
            expect(0xFE91, "fonts/arabic.ttf"); // initial beh
            expect(0x0416, "fonts/latin-greek-cyrillic.ttf"); // Ж
            expect(0x03A9, "fonts/latin-greek-cyrillic.ttf"); // Ω
            expect(0x0142, "fonts/latin-greek-cyrillic.ttf"); // ł
            expect(0x1EA1, "fonts/latin-greek-cyrillic.ttf"); // ạ
            // Hebrew comes from the font itself
            expect(0x05D0, "opensans_hebrew_condensed_regular.ttf");
            // nothing has it: no face
            assert_eq!(face_for(&font, chain, 0x10FFFD).0, None);
        });
    }

    /// Batocera's chain of the bundled files, without a system Droid Sans
    /// Fallback (MiSTer Linux).
    fn with_batocera_chain<R>(f: impl FnOnce(&Vec<FallbackFont>) -> R) -> R {
        let chain = Rc::new(build_batocera_fallback_chain(None, resolve_bundled_font));
        TEST_FALLBACK_CHAIN.with(|c| *c.borrow_mut() = Some(chain.clone()));
        let result = f(&chain);
        TEST_FALLBACK_CHAIN.with(|c| *c.borrow_mut() = None);
        result
    }

    /// The code points a font file maps (its Unicode cmap).
    fn file_code_points(path: &str) -> Vec<u32> {
        if LIBRARY.with(Cell::get).is_null() {
            Font::init_library();
        }
        let face = FontFace::new(FaceData::Owned(resource_manager::get_file_data(path)), 16);
        assert!(!face.face.is_null(), "{path}");
        let mut out = Vec::new();
        let mut glyph: ft::FT_UInt = 0;
        // SAFETY: a live face; `glyph` is a valid out pointer.
        let mut c = unsafe { ft::FT_Get_First_Char(face.face, &raw mut glyph) };
        while glyph != 0 {
            out.push(c as u32);
            // SAFETY: as above.
            c = unsafe { ft::FT_Get_Next_Char(face.face, c, &raw mut glyph) };
        }
        out
    }

    #[test]
    fn batocera_chain_order() {
        let _lock = crate::core::test_lock::lock();
        let resolve = |r: &str| Some(format!("/x/{}", r.trim_start_matches(":/")));
        // Batocera's order: Font Awesome, Droid Sans Fallback, Pyeojin
        // Gothic, Vazirmatn, Rubik; no system font but Droid Sans Fallback,
        // in its place; the UI's icons last
        let chain =
            build_batocera_fallback_chain(Some("/sys/DroidSansFallbackFull.ttf".into()), resolve);
        let paths: Vec<&str> = chain.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "/x/fonts/fontawesome-webfont.ttf",
                "/x/fonts/cjk.ttf",
                "/x/fonts/droid-extra.ttf",
                "/sys/DroidSansFallbackFull.ttf",
                "/x/fonts/pyeojin-latin.ttf",
                "/x/fonts/pyeojin.ttf",
                "/x/fonts/pyeojin-hangul.ttf",
                "/x/fonts/arabic.ttf",
                "/x/fonts/vazirmatn-extra.ttf",
                "/x/Rubik-Regular.ttf",
                "/x/fonts/icons.ttf",
            ]
        );
        // Batocera quirk kept: Droid Sans Fallback (its three parts) is
        // skipped for Korean code points, and only it
        let skipped: Vec<bool> = chain.iter().map(|f| f.skip_korean).collect();
        assert_eq!(
            skipped,
            [
                false, true, true, true, false, false, false, false, false, false, false
            ]
        );
        // the system file only for the ideographs the bundled parts lack
        assert!(chain[3].serves(0x4E00) && chain[3].serves(0x3400));
        assert!(!chain[3].serves(0x3042) && !chain[3].serves(u32::from('S')));
        assert!(!chain[2].serves(0x3131) && chain[2].serves(0x3164));
        assert!(chain[6].serves(0x3131) && chain[6].serves(0xAC00));
        // without the system file, the bundled parts only
        let chain = build_batocera_fallback_chain(None, resolve);
        assert_eq!(chain.len(), 10);
        assert!(build_batocera_fallback_chain(None, |_| None).is_empty());
    }

    /// Every code point of a bundled Batocera font is reachable: the
    /// ranges a font is opened for keep no glyph Batocera would draw from
    /// it out of reach. (The parts of one font may share code points: the
    /// auto-hinter's reference characters, drawn from either.)
    #[test]
    fn batocera_chain_ranges_cover_the_files() {
        let _lock = crate::core::test_lock::lock();
        let chain = build_batocera_fallback_chain(None, resolve_bundled_font);
        assert_eq!(chain.len(), 10, "{chain:?}");
        let maps: Vec<Vec<u32>> = chain.iter().map(|f| file_code_points(&f.path)).collect();
        let source = |i: usize| {
            let path = &chain[i].path;
            ["pyeojin", "cjk", "droid", "arabic", "vazirmatn"]
                .iter()
                .find(|name| path.contains(*name))
                .map_or(path.as_str(), |name| match *name {
                    "cjk" | "droid" => "droid",
                    "arabic" | "vazirmatn" => "vazirmatn",
                    other => other,
                })
        };
        for (i, map) in maps.iter().enumerate() {
            for &c in map {
                // the entry drawing it
                let drawn = (0..chain.len())
                    .find(|&j| chain[j].serves(c) && maps[j].binary_search(&c).is_ok());
                let reached = drawn.is_some_and(|j| j <= i || source(j) == source(i));
                // Droid Sans Fallback's Korean code points are not in its
                // parts (Batocera skips it for them)
                assert!(
                    reached || (chain[i].skip_korean && string_util::is_korean(c)),
                    "U+{c:04X} of {} is out of reach",
                    chain[i].path
                );
            }
        }
    }

    /// The glyph of `id` in `font`: advance and bearing, through the chain.
    fn glyph_of(font: &Font, id: u32) -> (f32, f32, f32) {
        let mut inner = font.inner.borrow_mut();
        let g = inner.get_glyph(id).unwrap();
        inner.clear_face_cache();
        (g.advance.x, g.bearing.x, g.bearing.y)
    }

    #[test]
    fn batocera_chain_draws_batocera_glyphs() {
        let _lock = crate::core::test_lock::lock();
        with_batocera_chain(|chain| {
            let expect = |font: &Font, id: u32, file: &str| {
                let (path, _) = face_for(font, chain, id);
                let path = path.unwrap_or_else(|| panic!("no face for U+{id:04X}"));
                assert!(path.ends_with(file), "U+{id:04X}: {path}");
            };
            // a font without Latin letters (as Alekfull-ARTFLIX's players
            // icon font): Batocera draws its `S` from Pyeojin Gothic (Droid
            // Sans Fallback has no Latin), its space from Font Awesome
            let icons = Font::get(23, ICON_FONT.0);
            let (path, opened) = face_for(&icons, chain, u32::from('S'));
            assert!(path.unwrap().ends_with("fonts/pyeojin-latin.ttf"));
            // the files a code point cannot come from stay closed
            assert_eq!(opened, [0, 4]);
            expect(&icons, u32::from(' '), "fonts/fontawesome-webfont.ttf");
            expect(&icons, 0xE9, "fonts/pyeojin-latin.ttf"); // é
            expect(&icons, 0xA9, "fonts/fontawesome-webfont.ttf"); // ©
            // with Pyeojin Gothic's metrics
            let pyeojin = Font::get(23, ":/fonts/pyeojin-latin.ttf");
            assert_eq!(
                glyph_of(&icons, u32::from('S')),
                glyph_of(&pyeojin, u32::from('S'))
            );

            let font = Font::get(23, FONT_PATH_REGULAR);
            expect(
                &font,
                u32::from('A'),
                "opensans_hebrew_condensed_regular.ttf",
            );
            // Batocera's Font Awesome 4.3 draws the icons
            expect(&font, 0xF011, "fonts/fontawesome-webfont.ttf");
            expect(&font, 0xF1B9, "fonts/fontawesome-webfont.ttf");
            expect(&font, 0x3042, "fonts/cjk.ttf"); // あ
            expect(&font, 0x4E2D, "fonts/cjk.ttf"); // 中
            expect(&font, 0x3164, "fonts/droid-extra.ttf"); // Hangul filler
            expect(&font, 0x1100, "fonts/droid-extra.ttf"); // ᄀ (not "Korean")
            // Batocera quirk kept: Droid Sans Fallback skipped for Korean
            let (path, opened) = face_for(&font, chain, 0xAC00); // 가
            assert!(path.unwrap().ends_with("fonts/pyeojin-hangul.ttf"));
            assert_eq!(opened, [0, 6]);
            expect(&font, 0xD7A3, "fonts/pyeojin-hangul.ttf"); // 힣
            // ㄱ: Pyeojin Gothic (the part with its half-width forms, which
            // share its glyph)
            let (path, _) = face_for(&font, chain, 0x3131);
            assert!(path.unwrap().contains("fonts/pyeojin"));
            expect(&font, 0x0416, "fonts/pyeojin.ttf"); // Ж
            expect(&font, 0x03A9, "fonts/pyeojin.ttf"); // Ω
            expect(&font, 0x0142, "fonts/pyeojin.ttf"); // ł
            expect(&font, 0x0628, "fonts/arabic.ttf"); // ب
            expect(&font, 0xFE91, "fonts/arabic.ttf"); // initial beh
            expect(&font, 0x0149, "fonts/vazirmatn-extra.ttf"); // ŉ
            // Hebrew comes from the font itself (ES's menu font has it)...
            expect(&font, 0x05D0, "opensans_hebrew_condensed_regular.ttf");
            // ... and from Rubik for Batocera's (Ubuntu Condensed has none)
            let ubuntu = Font::get_unscaled(23, FONT_PATH_BATOCERA);
            expect(&ubuntu, 0x05D0, "Rubik-Regular.ttf"); // א
            expect(&ubuntu, 0x0416, "ubuntu_condensed.ttf");
            // nothing has it: no face
            assert_eq!(face_for(&font, chain, 0x10FFFD).0, None);
        });
    }

    #[test]
    fn es_chain_draws_the_s_from_dejavu_sans() {
        let _lock = crate::core::test_lock::lock();
        with_bundled_chain_only(|_| {
            let icons = Font::get(23, ICON_FONT.0);
            let latin = Font::get(23, LATIN_FONT.0);
            assert_eq!(
                glyph_of(&icons, u32::from('S')),
                glyph_of(&latin, u32::from('S'))
            );
        });
        // the two chains place it differently
        let es = with_bundled_chain_only(|_| glyph_of(&Font::get(23, ICON_FONT.0), u32::from('S')));
        let batocera = with_batocera_chain(|_| {
            glyph_of(&Font::get(23, ":/fonts/pyeojin-latin.ttf"), u32::from('S'))
        });
        assert_ne!(es, batocera);
    }

    #[test]
    fn the_chain_follows_the_theme_format() {
        use crate::core::theme_data::{ThemeEnvironment, set_environment};

        let _lock = crate::core::test_lock::lock();
        let previous = crate::core::theme_data::environment();
        set_environment(ThemeEnvironment::default());

        // a RetroPie theme, outside Batocera: ES's chain
        set_batocera_theme_fonts(false);
        let es = Font::get(20, FONT_PATH_REGULAR);
        assert!(es.has_current_fallback_fonts());
        assert_eq!(es.inner.borrow().fallback, FallbackFonts::Es);
        assert!(Rc::ptr_eq(&es, &Font::get(20, FONT_PATH_REGULAR)));

        // a Batocera theme: the fonts got from then on use Batocera's
        // chain; those got before keep theirs
        set_batocera_theme_fonts(true);
        assert!(!es.has_current_fallback_fonts());
        let batocera = Font::get(20, FONT_PATH_REGULAR);
        assert!(!Rc::ptr_eq(&es, &batocera));
        assert_eq!(batocera.inner.borrow().fallback, FallbackFonts::Batocera);
        assert_eq!(es.inner.borrow().fallback, FallbackFonts::Es);
        assert!(Rc::ptr_eq(&batocera, &Font::get(20, FONT_PATH_REGULAR)));

        // back to a RetroPie theme: ES's fonts again
        set_batocera_theme_fonts(false);
        assert!(Rc::ptr_eq(&es, &Font::get(20, FONT_PATH_REGULAR)));

        // a Batocera installation: Batocera's chain with every theme
        set_environment(ThemeEnvironment {
            batocera_fonts: true,
            ..Default::default()
        });
        assert_eq!(current_fallback_fonts(true), FallbackFonts::Batocera);
        assert_eq!(
            Font::get(20, FONT_PATH_REGULAR).inner.borrow().fallback,
            FallbackFonts::Batocera
        );
        set_environment((*previous).clone());

        // the two chains: Batocera's has no system font but Droid Sans
        // Fallback, ES's none of Batocera's files
        let batocera = fallback_chain(FallbackFonts::Batocera);
        assert!(
            batocera
                .iter()
                .any(|f| f.path.ends_with("fonts/pyeojin-latin.ttf"))
        );
        assert!(
            batocera
                .iter()
                .all(|f| !f.path.starts_with("/usr/") || f.path == DROID_SANS_FALLBACK)
        );
        let es = fallback_chain(FallbackFonts::Es);
        assert!(!es.iter().any(|f| f.path.contains("pyeojin")
            || f.path.ends_with("Rubik-Regular.ttf")
            || f.path.ends_with("fontawesome-webfont.ttf")));
    }

    #[test]
    fn fallback_fonts_are_opened_only_when_needed() {
        let _lock = crate::core::test_lock::lock();
        with_bundled_chain_only(|chain| {
            let font = Font::get(25, FONT_PATH_REGULAR);
            // ASCII: only the font itself
            assert_eq!(face_for(&font, chain, u32::from('e')).1, [0]);
            // a kana opens the CJK font and nothing else
            let cjk = chain
                .iter()
                .position(|f| f.path.ends_with("fonts/cjk.ttf"))
                .unwrap()
                + 1;
            assert_eq!(face_for(&font, chain, 0x3042).1, [0, cjk]);
            // an icon: the icon font, after the font itself
            assert_eq!(face_for(&font, chain, 0xF011).1, [0, 1]);
            // a code point no font has opens only the faces serving it
            let (path, opened) = face_for(&font, chain, 0xE000);
            assert_eq!((path, opened), (None, vec![0]));
        });
    }

    #[test]
    fn fallback_bytes_are_shared_between_sizes() {
        let _lock = crate::core::test_lock::lock();
        with_bundled_chain_only(|chain| {
            let cjk = chain
                .iter()
                .position(|f| f.path.ends_with("fonts/cjk.ttf"))
                .unwrap()
                + 1;
            let small = Font::get(19, FONT_PATH_REGULAR);
            let large = Font::get(41, FONT_PATH_REGULAR);
            let bytes_of = |font: &Font| {
                let mut inner = font.inner.borrow_mut();
                assert_eq!(inner.get_face_index_for_char(0x3042), Some(cjk));
                match &inner.face_cache[&cjk].data {
                    FaceData::Shared(file) => file.clone(),
                    FaceData::Owned(_) => panic!("fallback bytes not shared"),
                }
            };
            let a = bytes_of(&small);
            let b = bytes_of(&large);
            assert!(Rc::ptr_eq(&a, &b));
            assert!(!a.as_slice().is_empty());
            // still counted per face, as ES counts the file of each face
            assert!(small.get_mem_usage() >= a.as_slice().len());
            small.inner.borrow_mut().clear_face_cache();
            large.inner.borrow_mut().clear_face_cache();
            // kept once opened: the next face reads no file
            let c = bytes_of(&small);
            assert!(Rc::ptr_eq(&a, &c));
            small.inner.borrow_mut().clear_face_cache();
        });
    }

    #[test]
    fn bundled_font_bytes_are_shared_between_sizes() {
        let _lock = crate::core::test_lock::lock();
        let bytes_of = |font: &Font| {
            let mut inner = font.inner.borrow_mut();
            assert_eq!(inner.get_face_index_for_char(u32::from('e')), Some(0));
            match &inner.face_cache[&0].data {
                FaceData::Shared(file) => file.clone(),
                FaceData::Owned(_) => panic!("bundled font bytes not shared"),
            }
        };
        let small = Font::get(17, FONT_PATH_LIGHT);
        let large = Font::get(43, FONT_PATH_LIGHT);
        let a = bytes_of(&small);
        let b = bytes_of(&large);
        assert!(Rc::ptr_eq(&a, &b));
        // the same bytes ES reads
        let file = resource_manager::get_file_data(FONT_PATH_LIGHT);
        assert_eq!(a.as_slice(), file.as_slice());
        // still counted per face, as ES counts the file of each face
        assert!(small.get_mem_usage() >= file.length);
        small.inner.borrow_mut().clear_face_cache();
        large.inner.borrow_mut().clear_face_cache();

        // theme fonts and missing resources are read as in ES
        assert!(resource_font_file(":/does_not_exist.ttf").is_none());
        let theme = resource_manager::get_resource_path(FONT_PATH_LIGHT);
        assert!(resource_font_file(&theme).is_none());
    }

    #[test]
    fn icons_render_from_the_icon_font() {
        let _lock = crate::core::test_lock::lock();
        with_bundled_chain_only(|_| {
            let font = Font::get(29, FONT_PATH_REGULAR);
            // the power icon has a real (non-empty) bitmap and advance
            let size = font.size_code_point(0xF011, 1.0);
            assert!(size.x > 10.0, "{size:?}");
            let kana = font.size_code_point(0x3042, 1.0);
            assert!(kana.x > 10.0, "{kana:?}");
        });
    }

    #[test]
    fn bracketed_glyphs_take_the_extra_color() {
        let _lock = crate::core::test_lock::lock();
        let f = font();
        let colors = |c: &TextCache| -> Vec<u32> {
            c.vertex_lists()
                .flat_map(|l| {
                    l.as_chunks::<6>()
                        .0
                        .iter()
                        .map(|g| g[0].col)
                        .collect::<Vec<_>>()
                })
                .collect()
        };
        // "ab (c) [d] e": the spaces have glyphs too
        let text = "ab (c) [d] e";
        let mut c = f.build_text_cache_ex(text, Vec2::ZERO, 1, 0.0, Alignment::Left, 1.5, true);
        assert!(c.has_extra());
        c.set_colors(1, 2);
        let n = colors(&c).len();
        assert_eq!(n, text.chars().count());
        // one texture: glyphs in text order
        let expected: Vec<u32> = "111222122211"
            .bytes()
            .map(|b| u32::from(b - b'0'))
            .collect();
        assert_eq!(colors(&c), expected);
        c.set_color(3);
        assert!(colors(&c).iter().all(|&col| col == 3));

        // unmarked: no per-glyph data, set_colors is set_color
        let mut plain = f.build_text_cache(text, Vec2::ZERO, 1, 0.0, Alignment::Left, 1.5);
        assert!(!plain.has_extra());
        plain.set_colors(1, 2);
        assert!(colors(&plain).iter().all(|&col| col == 1));
        let none = f.build_text_cache_ex("abc", Vec2::ZERO, 1, 0.0, Alignment::Left, 1.5, true);
        assert!(!none.has_extra());
    }
}
