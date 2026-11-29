//! Batocera's media viewers (`GuiImageViewer`, J1-J4, J6), re-implemented
//! from its behavior; not part of RetroPie ES.
//!
//! * [`show_image`]: a picture (a game's map), or a document when it is
//!   one; [`show_images`]: a slideshow of pictures (VIEW GAME MEDIA, the
//!   image viewer system); [`show_document`] (Batocera's `showPdf`): the
//!   pages of a CBZ archive, or of a PDF with the `pdf` feature (manuals,
//!   magazines, the user manual).
//! * One picture or page fills the screen; left / right turn the pages
//!   (wrapping around), A zooms ([`ZoomableImage`]: L / R zoom out / in,
//!   the d-pad pans, A or B closes), B closes.
//! * [`register`] gives the game lists their media actions (`video`,
//!   `manual`, `map`, `medias`); [`game_media_entries`] are the game menu's
//!   GAME MEDIA entries; [`open_item`] opens an item of the image viewer
//!   system; [`user_manual`] is QUICK ACCESS > VIEW USER MANUAL.
//!
//! Lean: Batocera extracts every page of a document to a temporary folder
//! (`/tmp`, RAM on a MiSTer) up front. Here the pages are rendered in
//! memory by one thread living while the viewer is open, the page shown
//! and its neighbours only, at the screen's size: at most three page
//! textures exist (about 3 x 3.7 MB at 1280x720). Pictures go through the
//! texture cache like any image. A page is turned at once (Batocera's grid
//! slides): no animation for the software renderer to redraw. PDF is a
//! build feature (`pdf`, PC and Raspberry Pi): without it a PDF manual is
//! not offered. Nothing exists until a viewer opens.

mod cbz;
pub mod pages;
#[cfg(feature = "pdf")]
mod pdf;

/// Test documents, for the menus' tests too.
#[cfg(test)]
pub(crate) mod test_util {
    /// A valid PDF of one page of 200 x 100 points filled with red (with or
    /// without the `pdf` feature: a build without it must ignore it).
    pub fn one_page_pdf() -> Vec<u8> {
        let content = "1 0 0 rg 0 0 200 100 re f";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R >>".to_owned(),
            format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            ),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, o) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
        for o in offsets {
            pdf.extend(format!("{o:010} 00000 n \n").as_bytes());
        }
        pdf.extend(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .as_bytes(),
        );
        pdf
    }
}

#[cfg(test)]
mod tests;

use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

use self::pages::{Document, PageLoader, Rgba};
use crate::app::file_data::{FileData, FileDataRef, FileType};
use crate::app::views::gamelist::hooks::{self, MediaAction};
use crate::core::components::image_component::ImageComponent;
use crate::core::gui_component::{
    self, ANIMATE_TO_DURATION, AnimateTo, GuiComponent, GuiComponentBase, animate_flags,
    step_animate_to,
};
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{self, Input, InputConfig, InputType};
use crate::core::locale::tr;
use crate::core::math::{Transform, Vec2};
use crate::core::paths;
use crate::core::renderer;
use crate::core::resources::texture_resource::TextureResource;
use crate::core::window;

/// `_imageExtensions` (`Utils::FileSystem::isImage`).
const IMAGE_EXTENSIONS: [&str; 5] = [".jpg", ".png", ".jpeg", ".gif", ".webp"];
/// `_videoExtensions` (`Utils::FileSystem::isVideo`).
const VIDEO_EXTENSIONS: [&str; 4] = [".mp4", ".avi", ".mkv", ".webm"];
/// `_audioExtensions` (`Utils::FileSystem::isAudio`).
const AUDIO_EXTENSIONS: [&str; 13] = [
    ".mp3", ".wav", ".ogg", ".flac", ".mod", ".xm", ".stm", ".s3m", ".far", ".it", ".669", ".mtm",
    ".opus",
];
/// The tiles' `<padding>` (each side), in pixels.
const PADDING: f32 = 4.0;

/// The lower-case extension of `path`, with its dot.
fn extension(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rfind('.')
        .map_or_else(String::new, |i| name[i..].to_lowercase())
}

/// `Utils::FileSystem::isImage`.
pub fn is_image(path: &str) -> bool {
    IMAGE_EXTENSIONS.contains(&extension(path).as_str())
}

/// `Utils::FileSystem::isVideo`.
pub fn is_video(path: &str) -> bool {
    VIDEO_EXTENSIONS.contains(&extension(path).as_str())
}

/// `Utils::FileSystem::isAudio`.
pub fn is_audio(path: &str) -> bool {
    AUDIO_EXTENSIONS.contains(&extension(path).as_str())
}

/// Whether `path` is a file (not cached: media change while the frontend
/// runs).
fn file_exists(path: &str) -> bool {
    !path.is_empty() && std::path::Path::new(path).is_file()
}

/// Whether this build can show the document at `path` (a CBZ archive, a
/// PDF with the `pdf` feature, or a picture). Batocera offers manuals only
/// when its PDF tools are installed (`PDFEXTRACTION`).
pub fn can_show_document(path: &str) -> bool {
    pages::Kind::of(path).is_some() || is_image(path)
}

// ---------------------------------------------------------------------------
// Opening the viewers
// ---------------------------------------------------------------------------

/// `GuiImageViewer::showImage(path, zoomSingleFile)`: a document opens as
/// one; a picture zoomed, or alone in the viewer.
pub fn show_image(path: &str, zoom_single_file: bool) {
    if !file_exists(path) {
        return;
    }
    let ext = extension(path);
    if ext == ".cbz" || ext == ".pdf" {
        show_document(path);
        return;
    }
    if zoom_single_file {
        window::push_gui(gui_component::make(ZoomableImage::from_path(path)));
        return;
    }
    show_images(&[path.to_owned()]);
}

/// `GuiImageViewer::showPdf` / `showCbz`: the pages of a document. Nothing
/// when it cannot be shown (another type, no page, `pdf` feature off).
pub fn show_document(path: &str) {
    if !file_exists(path) {
        return;
    }
    if pages::Kind::of(path).is_none() {
        // a picture given as a manual
        if is_image(path) {
            show_images(&[path.to_owned()]);
        }
        return;
    }
    let Some(doc) = Document::open(path) else {
        return;
    };
    window::push_gui(gui_component::make(GuiImageViewer::new_document(path, doc)));
}

/// `GuiImageViewer::showImages(images)`.
pub fn show_images(images: &[String]) {
    if images.is_empty() {
        return;
    }
    window::push_gui(gui_component::make(GuiImageViewer::new_images(
        images.to_vec(),
        0,
    )));
}

/// The pictures of a game's media (`FileData::getFileMedias`): every path
/// metadata but the video, manual and magazine, when it is an existing
/// picture, in the metadata's order.
pub fn get_file_medias(game: &FileData) -> Vec<String> {
    let md = game.metadata.borrow();
    let mut keys: Vec<&'static str> = md
        .get_mdd()
        .iter()
        .filter(|d| d.r#type == crate::app::meta_data::MetaDataType::MdPath)
        .map(|d| d.key)
        .collect();
    keys.extend(
        md.get_sparse_mdd()
            .iter()
            .filter(|d| d.r#type == crate::app::meta_data::MetaDataType::MdPath)
            .map(|d| d.key),
    );

    let mut ret = Vec::new();
    for key in keys {
        if key == "video" || key == "manual" || key == "magazine" {
            continue;
        }
        let Some(path) = md.get_opt(key).filter(|p| !p.is_empty()) else {
            continue;
        };
        if !is_image(path) || ret.iter().any(|p| p == path) {
            continue;
        }
        if file_exists(path) {
            ret.push(path.to_owned());
        }
    }
    ret
}

/// A metadata path of a game (`getMetadata(id)`), `""` when unset.
fn metadata_path(game: &FileData, key: &str) -> String {
    game.metadata.borrow().get_opt(key).unwrap_or("").to_owned()
}

/// A GAME MEDIA entry: its label and what it opens.
pub type MediaEntry = (&'static str, Rc<dyn Fn()>);

/// The GAME MEDIA entries of a game's menu (Batocera's `GuiGameOptions`):
/// VIEW GAME MANUAL, VIEW GAME MAGAZINE, VIEW GAME MAP, VIEW FULLSCREEN
/// VIDEO, VIEW GAME MEDIA, those whose media exists (one `stat` each),
/// with what they open. The menu adds its GAME MEDIA group when there is
/// one, and closes itself after running an entry.
pub fn game_media_entries(game: &FileDataRef) -> Vec<MediaEntry> {
    let source = game.get_source_file_data();
    let mut entries: Vec<MediaEntry> = Vec::new();

    let manual = metadata_path(&source, "manual");
    if can_show_document(&manual) && file_exists(&manual) {
        entries.push((
            tr("VIEW GAME MANUAL"),
            Rc::new(move || show_document(&manual)),
        ));
    }
    let magazine = metadata_path(&source, "magazine");
    if can_show_document(&magazine) && file_exists(&magazine) {
        entries.push((
            tr("VIEW GAME MAGAZINE"),
            Rc::new(move || show_document(&magazine)),
        ));
    }
    let map = metadata_path(&source, "map");
    if file_exists(&map) && (is_image(&map) || can_show_document(&map)) {
        entries.push((
            tr("VIEW GAME MAP"),
            Rc::new(move || show_image(&map, extension(&map) != ".pdf")),
        ));
    }
    let video = metadata_path(&source, "video");
    if file_exists(&video) {
        entries.push((
            tr("VIEW FULLSCREEN VIDEO"),
            Rc::new(move || super::gui_video_viewer::play_video(&video)),
        ));
    }
    if !get_file_medias(&source).is_empty() {
        let source = source.clone();
        entries.push((
            tr("VIEW GAME MEDIA"),
            Rc::new(move || show_images(&get_file_medias(&source))),
        ));
    }
    entries
}

/// A media action of the game lists (theme elements' `onAction`, the
/// `video`, `manual`, `map` and `medias` actions).
pub fn show_media(game: &FileDataRef, action: MediaAction) {
    let source = game.get_source_file_data();
    match action {
        MediaAction::Video => {
            let path = metadata_path(&source, "video");
            if !path.is_empty() {
                super::gui_video_viewer::play_video(&path);
            }
        }
        MediaAction::Manual => {
            let path = metadata_path(&source, "manual");
            if !path.is_empty() {
                show_document(&path);
            }
        }
        MediaAction::Map => {
            let path = metadata_path(&source, "map");
            if !path.is_empty() {
                show_image(&path, extension(&path) != ".pdf");
            }
        }
        MediaAction::Medias => show_images(&get_file_medias(&source)),
        // the achievements are RetroAchievements' (wave 3j)
        MediaAction::Cheevos => {}
    }
}

/// Registers the media viewers with the game lists (once, at startup).
pub fn register() {
    hooks::set_media_viewer(Some(Rc::new(|game: &FileDataRef, action| {
        show_media(game, action);
    })));
}

/// Opens an item of Batocera's image viewer system (`ViewController::
/// launch` of an `imageviewer` game): a video plays, a document opens,
/// a picture shows among the pictures of its folder (nothing for music).
pub fn open_item(game: &FileDataRef) {
    if game.get_type() != FileType::Game {
        return;
    }
    let path = game.get_path().to_owned();
    let ext = extension(&path);
    if is_video(&path) {
        super::gui_video_viewer::play_video(&path);
    } else if ext == ".pdf" || ext == ".cbz" {
        show_document(&path);
    } else if !is_audio(&path) {
        let image_of = |f: &FileData| {
            let image = f.get_image_path();
            if image.is_empty() && is_image(f.get_path()) {
                f.get_path().to_owned()
            } else {
                image
            }
        };
        let game_image = image_of(game);
        if !file_exists(&game_image) {
            return;
        }
        let mut images: Vec<String> = Vec::new();
        if let Some(parent) = game.get_parent() {
            for sibling in parent.get_children_list_to_display().iter() {
                let image = image_of(sibling);
                if !image.is_empty() && !images.contains(&image) {
                    images.push(image);
                }
            }
        }
        if !images.contains(&game_image) {
            images.push(game_image.clone());
        }
        let cursor = images.iter().position(|i| *i == game_image).unwrap_or(0);
        window::push_gui(gui_component::make(GuiImageViewer::new_images(
            images, cursor,
        )));
    }
}

/// QUICK ACCESS > VIEW USER MANUAL (J6): shown when the user manual
/// (`paths` `manual`, `~/.emulationstation/notice.pdf` by default) exists
/// and this build can show it.
pub fn user_manual() -> Option<fn()> {
    let path = paths::get().user_manual.clone();
    (can_show_document(&path) && file_exists(&path)).then_some(open_user_manual as fn())
}

/// Opens the user manual.
fn open_user_manual() {
    show_document(&paths::get().user_manual);
}

// ---------------------------------------------------------------------------
// GuiImageViewer
// ---------------------------------------------------------------------------

/// What the viewer shows.
enum Content {
    /// Pictures, from the texture cache.
    Images(Vec<String>),
    /// The pages of a document, rendered by its thread.
    Document {
        path: String,
        count: usize,
        loader: Option<PageLoader>,
        /// The page textures kept (the page shown and its neighbours).
        textures: Vec<(usize, Rc<TextureResource>)>,
        /// The pages asked for and not received yet.
        pending: Vec<usize>,
    },
}

/// Batocera's `class GuiImageViewer`.
pub struct GuiImageViewer {
    base: GuiComponentBase,
    content: Content,
    cursor: usize,
    image: ImageComponent,
    /// Batocera's opening animation (rising from the bottom edge, zooming
    /// and fading in), while it runs.
    opening: Option<AnimateTo>,
    /// Batocera's mouse (I8): a press (where the pointer was last, the
    /// horizontal drag not turned into pages yet, whether it dragged).
    press: Option<((i32, i32), i32, bool)>,
}

/// A texture of decoded pixels.
fn texture_of(image: &Rgba) -> Rc<TextureResource> {
    let texture = TextureResource::get("", false, false, true, true);
    texture.init_from_pixels(&image.pixels, image.width, image.height);
    texture
}

impl GuiImageViewer {
    fn new(content: Content, cursor: usize) -> Self {
        let mut gui = Self {
            base: GuiComponentBase::new(),
            content,
            cursor,
            image: ImageComponent::new(),
            opening: None,
            press: None,
        };
        let (w, h) = (
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        gui.set_size(w, h);
        gui.image.set_origin(0.5, 0.5);
        gui.image.set_position(w / 2.0, h / 2.0, 0.0);
        gui.image.set_max_size(w - PADDING * 2.0, h - PADDING * 2.0);
        gui.show_page();
        // Batocera: `animateTo((0, screen height), (0, 0))`, every effect
        // (with every theme: ES has no viewer)
        gui.opening = AnimateTo::start(
            &mut gui,
            Vec2::new(0.0, h),
            Vec2::ZERO,
            animate_flags::ALL,
            ANIMATE_TO_DURATION,
        );
        gui
    }

    /// Whether the opening animation runs.
    #[cfg(test)]
    pub fn is_opening(&self) -> bool {
        self.opening.is_some()
    }

    /// A viewer of pictures, on `images[cursor]`.
    pub fn new_images(images: Vec<String>, cursor: usize) -> Self {
        let cursor = cursor.min(images.len().saturating_sub(1));
        Self::new(Content::Images(images), cursor)
    }

    /// A viewer of a document's pages.
    pub fn new_document(path: &str, doc: Document) -> Self {
        let count = doc.page_count();
        let loader = PageLoader::start(
            doc,
            (renderer::get_screen_width() as f32 - PADDING * 2.0) as u32,
            (renderer::get_screen_height() as f32 - PADDING * 2.0) as u32,
            window::ui_thread(),
        );
        Self::new(
            Content::Document {
                path: path.to_owned(),
                count,
                loader,
                textures: Vec::new(),
                pending: Vec::new(),
            },
            0,
        )
    }

    /// The number of pictures or pages.
    pub fn count(&self) -> usize {
        match &self.content {
            Content::Images(images) => images.len(),
            Content::Document { count, .. } => *count,
        }
    }

    /// The picture or page shown.
    #[cfg(test)]
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// The page textures kept (tests).
    #[cfg(test)]
    pub fn kept_pages(&self) -> Vec<usize> {
        match &self.content {
            Content::Images(_) => Vec::new(),
            Content::Document { textures, .. } => textures.iter().map(|(i, _)| *i).collect(),
        }
    }

    /// The image component (tests).
    #[cfg(test)]
    pub fn image(&self) -> &ImageComponent {
        &self.image
    }

    /// Shows the picture or page at the cursor; for a document, asks for
    /// it and its neighbours and drops the other textures.
    fn show_page(&mut self) {
        let cursor = self.cursor;
        match &mut self.content {
            Content::Images(images) => {
                if let Some(path) = images.get(cursor) {
                    let path = path.clone();
                    self.image.set_image_async(&path, false);
                }
            }
            Content::Document {
                count,
                loader,
                textures,
                pending,
                ..
            } => {
                let count = *count;
                textures.retain(|(i, _)| pages::is_near(*i, cursor, count));
                pending.retain(|i| pages::is_near(*i, cursor, count));
                let texture = textures.iter().find(|(i, _)| *i == cursor);
                self.image
                    .set_image_texture(texture.map(|(_, t)| t.clone()));
                if let Some(loader) = loader {
                    loader.set_shown(cursor);
                    let next = (cursor + 1) % count;
                    let prev = (cursor + count - 1) % count;
                    for index in [cursor, next, prev] {
                        if !textures.iter().any(|(i, _)| *i == index) && !pending.contains(&index) {
                            pending.push(index);
                            loader.request(index);
                        }
                    }
                }
            }
        }
    }

    /// Takes the pages the thread rendered.
    fn receive_pages(&mut self) {
        let cursor = self.cursor;
        let Content::Document {
            count,
            loader: Some(loader),
            textures,
            pending,
            ..
        } = &mut self.content
        else {
            return;
        };
        let results = loader.take_results();
        if results.is_empty() {
            return;
        }
        for result in results {
            pending.retain(|i| *i != result.index);
            if !pages::is_near(result.index, cursor, *count) {
                continue;
            }
            let Some(image) = result.image else {
                log::error!("ImageViewer: page {} cannot be shown", result.index + 1);
                continue;
            };
            let texture = texture_of(&image);
            textures.retain(|(i, _)| *i != result.index);
            textures.push((result.index, texture.clone()));
            if result.index == cursor {
                self.image.set_image_texture(Some(texture));
            }
        }
    }

    /// Turns `delta` pages (wrapping around: Batocera's `scrollLoop`).
    fn move_cursor(&mut self, delta: i32) {
        let count = self.count();
        if count < 2 {
            return;
        }
        let count = count as i32;
        self.cursor = (self.cursor as i32 + delta).rem_euclid(count) as usize;
        self.show_page();
    }

    /// `delete this`.
    fn close(&self) {
        window::remove_gui(self.id());
    }

    /// A: zooms on the picture or page shown.
    fn zoom(&self) {
        match &self.content {
            Content::Images(images) => {
                if let Some(path) = images.get(self.cursor) {
                    window::push_gui(gui_component::make(ZoomableImage::from_path(path)));
                }
            }
            Content::Document { path, textures, .. } => {
                let shown = textures
                    .iter()
                    .find(|(i, _)| *i == self.cursor)
                    .map(|(_, t)| t.clone());
                window::push_gui(gui_component::make(ZoomableImage::from_page(
                    path,
                    self.cursor,
                    shown,
                )));
            }
        }
    }
}

impl GuiComponent for GuiImageViewer {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if input.value != 0 && config.is_mapped_to(input_config::button_ok(), input) {
            self.zoom();
            return true;
        }
        if input.value != 0 && config.is_mapped_to(input_config::button_back(), input) {
            self.close();
            return true;
        }
        if input.value != 0 && config.is_mapped_like("left", input) {
            self.move_cursor(-1);
            return true;
        }
        if input.value != 0 && config.is_mapped_like("right", input) {
            self.move_cursor(1);
            return true;
        }
        false
    }

    fn update(&mut self, delta_time: i32) {
        self.receive_pages();
        self.base.update_self(delta_time);
        if self.opening.is_some() {
            step_animate_to(self, |v| &mut v.opening);
        }
        self.image.update(delta_time);
    }

    /// `GuiComponent::setOpacity`: the picture and the background fade
    /// with it (only the opening animation changes it).
    fn set_opacity(&mut self, opacity: u8) {
        self.base.opacity = opacity;
        self.image.set_opacity(opacity);
    }

    fn render(&mut self, parent_trans: &Transform) {
        let trans = *parent_trans * self.get_transform();
        renderer::set_matrix(&trans);
        let size = self.base.size();
        let color = u32::from(self.base.opacity);
        renderer::draw_rect(0.0, 0.0, size.x, size.y, color, color);
        self.image.render(&trans);
    }

    /// Batocera's grid of pages (I8): a click on the page shown is OK
    /// (it zooms); a drag across half the screen turns a page.
    fn on_mouse_click(&mut self, button: i32, pressed: bool, x: i32, y: i32) -> Option<bool> {
        use crate::core::mouse;
        if button != 1 {
            return Some(false);
        }
        if pressed {
            self.press = Some(((x, y), 0, false));
            mouse::set_mouse_capture(self.id());
        } else if mouse::has_mouse_capture(self.id()) {
            mouse::release_mouse_capture();
            if let Some((_, _, false)) = self.press.take() {
                window::defer(|| crate::core::input_manager::send_mouse_click(1));
            }
        }
        Some(true)
    }

    fn on_mouse_move(&mut self, x: i32, _y: i32) {
        if !crate::core::mouse::has_mouse_capture(self.id()) {
            return;
        }
        let Some(((px, py), mut drag, _)) = self.press else {
            return;
        };
        drag += px - x;
        let page = renderer::get_screen_width();
        let mut turned = 0;
        while drag * 2 >= page && page > 0 {
            drag -= page;
            turned += 1;
        }
        while -drag * 2 >= page && page > 0 {
            drag += page;
            turned -= 1;
        }
        self.press = Some(((x, py), drag, true));
        if turned != 0 {
            self.move_cursor(turned);
        }
    }

    /// The grid's wheel: a page per notch.
    fn on_mouse_wheel(&mut self, delta: i32) -> bool {
        self.move_cursor(-delta);
        true
    }

    /// Batocera's prompt action: BACK closes.
    fn help_prompt_action(&mut self, button: &str) -> bool {
        if button == input_config::button_back() {
            self.close();
            return true;
        }
        false
    }

    /// Batocera bug fixed: A zooms on every picture, the ZOOM prompt was
    /// only shown for documents.
    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        vec![
            (input_config::button_back().to_owned(), "close".to_owned()),
            (input_config::button_ok().to_owned(), "zoom".to_owned()),
        ]
    }
}

// ---------------------------------------------------------------------------
// ZoomableImageComponent
// ---------------------------------------------------------------------------

/// The pixels of a zoomed page, filled by its thread.
type ZoomSlot = Arc<Mutex<Option<Option<Rgba>>>>;

/// Batocera's `ZoomableImageComponent`: a picture or page fitting the
/// screen, then zoomed to the screen's width (350 ms); L / R zoom, the
/// d-pad pans, A or B closes.
pub struct ZoomableImage {
    base: GuiComponentBase,
    image: ImageComponent,
    /// The zoom animation: elapsed ms, from and to scale and origin.
    animation: Option<(i32, f32, f32, Vec2, Vec2)>,
    first_show: bool,
    zooming: f32,
    moving: Vec2,
    /// Batocera's `mPressedPoint` (I8): a drag pans the picture.
    pressed_point: Option<(i32, i32)>,
    /// A document page rendered larger in the background (dropped with
    /// the GUI if it comes later).
    zoomed: Option<ZoomSlot>,
}

/// The zoom animation's length (ms).
const ZOOM_ANIMATION_MS: i32 = 350;

impl ZoomableImage {
    fn new() -> Self {
        let (w, h) = (
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        let mut gui = Self {
            base: GuiComponentBase::new(),
            image: ImageComponent::new_ex(true, false),
            animation: None,
            first_show: true,
            zooming: 0.0,
            moving: Vec2::ZERO,
            pressed_point: None,
            zoomed: None,
        };
        gui.set_size(w, h);
        gui.image.set_position(w * 0.5, h * 0.5, 0.0);
        gui.image.set_origin(0.5, 0.5);
        gui.image.set_max_size(w, h);
        gui
    }

    /// `ZoomableImageComponent(window, image)`.
    pub fn from_path(path: &str) -> Self {
        let mut gui = Self::new();
        gui.image.set_image(path, false);
        gui
    }

    /// A document's page: `shown` (the screen-size texture) at once, then
    /// the page rendered larger by a thread of its own (it ends after the
    /// page).
    pub fn from_page(path: &str, page: usize, shown: Option<Rc<TextureResource>>) -> Self {
        let mut gui = Self::new();
        gui.image.set_image_texture(shown);
        let slot: ZoomSlot = Arc::new(Mutex::new(None));
        let thread_slot = slot.clone();
        let ui = window::ui_thread();
        let path = path.to_owned();
        let started = std::thread::Builder::new()
            .name("es-zoom".to_owned())
            .spawn(move || {
                let image = Document::open(&path).and_then(|mut d| d.render(page, 0, 0, true));
                *thread_slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(image);
                ui.wake();
            });
        if started.is_ok() {
            gui.zoomed = Some(slot);
        }
        gui
    }

    /// Whether the zoomed page arrived (tests).
    #[cfg(test)]
    pub fn has_zoomed_page(&self) -> bool {
        self.zoomed.is_none() && self.image.has_image()
    }

    /// `runAnimation()`: from fitting the screen to the screen's width
    /// (the top of a tall page), or its height.
    fn run_animation(&mut self) {
        let sz = self.image.get_size();
        if sz.x <= 0.0 || sz.y <= 0.0 {
            return;
        }
        let (w, h) = (
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        let from_origin = self.image.get_origin();
        let from_scale = self.image.get_scale();
        let mut to_scale = w / sz.x;
        let mut to_origin = from_origin;

        let img_height = sz.y * to_scale;
        if img_height > h {
            to_origin = Vec2::new(0.5, h / img_height / 2.0);
        } else {
            to_scale = h / sz.y;
        }
        self.animation = Some((0, from_scale, to_scale, from_origin, to_origin));
    }

    /// Takes the zoomed page when it arrived: the same view, sharper.
    fn receive_zoomed(&mut self) {
        let Some(slot) = &self.zoomed else {
            return;
        };
        let Some(result) = slot.lock().unwrap_or_else(PoisonError::into_inner).take() else {
            return;
        };
        self.zoomed = None;
        let Some(image) = result else {
            return;
        };
        let old = self.image.get_size();
        let scale = self.image.get_scale();
        let (w, h) = (image.width as f32, image.height as f32);
        // the large texture replaces the small one at the same displayed
        // size
        self.image.set_max_size(w, h);
        self.image.set_image_texture(Some(texture_of(&image)));
        let new = self.image.get_size();
        if new.x > 0.0 && old.x > 0.0 {
            let factor = old.x / new.x;
            self.image.set_scale(scale * factor);
            if let Some((_, from, to, _, _)) = &mut self.animation {
                *from *= factor;
                *to *= factor;
            }
        }
    }
}

impl GuiComponent for ZoomableImage {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if input.value != 0 {
            if config.is_mapped_to(input_config::button_back(), input)
                || config.is_mapped_to(input_config::button_ok(), input)
            {
                window::remove_gui(self.id());
                return true;
            }
            if config.is_mapped_like("leftshoulder", input) {
                self.zooming = -1.0;
                return true;
            }
            if config.is_mapped_like("rightshoulder", input) {
                self.zooming = 1.0;
                return true;
            }
            if config.is_mapped_like("down", input) {
                self.moving.y = 1.0;
                return true;
            }
            if config.is_mapped_like("up", input) {
                self.moving.y = -1.0;
                return true;
            }
            if config.is_mapped_like("left", input) {
                self.moving.x = -1.0;
                return true;
            }
            if config.is_mapped_like("right", input) {
                self.moving.x = 1.0;
                return true;
            }
        } else {
            if input.r#type == InputType::Hat {
                self.moving = Vec2::ZERO;
                return true;
            }
            if config.is_mapped_like("left", input) || config.is_mapped_like("right", input) {
                self.moving.x = 0.0;
                return true;
            }
            if config.is_mapped_like("down", input) || config.is_mapped_like("up", input) {
                self.moving.y = 0.0;
                return true;
            }
            if config.is_mapped_like("leftshoulder", input)
                || config.is_mapped_like("rightshoulder", input)
            {
                self.zooming = 0.0;
                return true;
            }
        }
        false
    }

    fn update(&mut self, delta_time: i32) {
        self.receive_zoomed();
        self.image.update(delta_time);

        if self.first_show {
            self.first_show = false;
            self.run_animation();
        }

        if let Some((elapsed, from_scale, to_scale, from_origin, to_origin)) = &mut self.animation {
            *elapsed = (*elapsed + delta_time).min(ZOOM_ANIMATION_MS);
            let t = *elapsed as f32 / ZOOM_ANIMATION_MS as f32;
            // Math::easeOutCubic
            let cubic = 1.0 - (1.0 - t).powi(3);
            let scale = *from_scale * (1.0 - cubic) + *to_scale * cubic;
            let origin = Vec2::new(
                from_origin.x * (1.0 - cubic) + to_origin.x * cubic,
                from_origin.y * (1.0 - cubic) + to_origin.y * cubic,
            );
            self.image.set_scale(scale);
            self.image.set_origin(origin.x, origin.y);
            if *elapsed >= ZOOM_ANIMATION_MS {
                self.animation = None;
            }
        }

        if self.zooming != 0.0 {
            let zoom_speed = delta_time as f32 * 0.0015;
            let scale = (self.image.get_scale() + self.zooming * zoom_speed).max(0.01);
            self.image.set_scale(scale);
        }

        if self.moving.x != 0.0 || self.moving.y != 0.0 {
            let move_speed = delta_time as f32 * 0.0003;
            let org = self.image.get_origin();
            self.image.set_origin(
                org.x + self.moving.x * move_speed,
                org.y + self.moving.y * move_speed,
            );
        }
    }

    fn render(&mut self, parent_trans: &Transform) {
        let trans = *parent_trans * self.get_transform();
        renderer::set_matrix(&trans);
        let size = self.base.size();
        renderer::draw_rect(0.0, 0.0, size.x, size.y, 0x000000FF, 0x000000FF);
        self.image.render(&trans);
    }

    /// Batocera's `ZoomableImageComponent::hitTest` (I8): the whole screen
    /// (not under the help bar).
    fn hit_test(
        &mut self,
        _x: i32,
        _y: i32,
        _parent_trans: &Transform,
        hits: &mut crate::core::mouse::HitTest,
    ) -> bool {
        hits.push_self();
        true
    }

    /// `onMouseWheel`: a tenth of the picture's size per notch.
    fn on_mouse_wheel(&mut self, delta: i32) -> bool {
        let scale = (self.image.get_scale() + delta as f32 * 0.1).max(0.01);
        self.image.set_scale(scale);
        true
    }

    /// `onMouseClick`: a press takes the mouse for a drag.
    fn on_mouse_click(&mut self, button: i32, pressed: bool, x: i32, y: i32) -> Option<bool> {
        use crate::core::mouse;
        if button != 1 {
            return Some(false);
        }
        if pressed {
            self.pressed_point = Some((x, y));
            mouse::set_mouse_capture(self.id());
        } else if mouse::has_mouse_capture(self.id()) {
            mouse::release_mouse_capture();
            self.pressed_point = None;
        }
        Some(true)
    }

    /// `onMouseMove`: a drag pans the picture.
    fn on_mouse_move(&mut self, x: i32, y: i32) {
        let Some((px, py)) = self.pressed_point else {
            return;
        };
        if !crate::core::mouse::has_mouse_capture(self.id()) {
            return;
        }
        let scale = self.image.get_scale();
        let size = self.image.get_size();
        if size.x != 0.0 && size.y != 0.0 {
            let org = self.image.get_origin();
            let dx = (px - x) as f32 / (size.x * scale);
            let dy = (py - y) as f32 / (size.y * scale);
            self.image.set_origin(org.x + dx, org.y + dy);
        }
        self.pressed_point = Some((x, y));
    }

    /// Batocera's prompt actions: BACK closes, L and R zoom.
    fn help_prompt_action(&mut self, button: &str) -> bool {
        if button == input_config::button_back() {
            window::remove_gui(self.id());
        } else if button == "l" {
            self.on_mouse_wheel(-1);
        } else if button == "r" {
            self.on_mouse_wheel(1);
        } else {
            return false;
        }
        true
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        vec![
            (input_config::button_back().to_owned(), "back".to_owned()),
            ("l".to_owned(), "zoom out".to_owned()),
            ("r".to_owned(), "zoom in".to_owned()),
            ("up/down/left/right".to_owned(), "move".to_owned()),
        ]
    }
}
