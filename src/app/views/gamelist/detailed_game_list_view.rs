//! Port of `es-app/src/views/gamelist/DetailedGameListView.{h,cpp}`.
//!
//! The list's cursor-changed callback (`updateInfoPanel` in ES) raises a
//! flag served by [`SimpleGameListView::cursor_changed_hook`]; the panel's
//! fade animations live in a [`ComponentAnimations`] (see
//! `i_game_list_view`).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::basic_game_list_view::{BasicGameListView, BasicGameListViewImpl};
use super::batocera_details::{self, BatoceraPanel, FolderGrid, view_video_snapshot};
use super::i_game_list_view::{self, ComponentAnimations, IGameListView, add_child};
use super::i_simple_game_list_view::{
    DESCRIPTION_SCROLL_DELAY, ISimpleGameListView, SimpleGameListView,
};
use crate::app::components::rating_component::RatingComponent;
use crate::app::components::text_list_component::Alignment as ListAlignment;
use crate::app::file_data::{FileChangeType, FileDataRef, FileType};
use crate::app::views::view_controller;
use crate::core::animations::LambdaAnimation;
use crate::core::components::date_time_component::DateTimeComponent;
use crate::core::components::i_list::{IList, IListComponent};
use crate::core::components::image_component::ImageComponent;
use crate::core::components::scrollable_container::ScrollableContainer;
use crate::core::components::text_component::{AutoScroll, MultiLine, TextComponent};
use crate::core::components::video_component::VideoComponent;
use crate::core::gui_component::{self, ComponentRef, GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{Input, InputConfig};
use crate::core::locale::{n_, tr};
use crate::core::math::{self, Transform, Vec2, Vec3};
use crate::core::renderer;
use crate::core::resources::font::{
    Alignment, DEFAULT_LINE_SPACING, FONT_PATH_REGULAR, Font, font_size_medium, font_size_small,
};
use crate::core::resources::texture_resource::TextureResource;
use crate::core::theme_data::{ThemeData, theme_flags};
use crate::core::video::{self, VideoUse};
use crate::core::{settings, window};

/// The `md_lbl_*` elements, in `getMDLabels()` order.
pub const LBL_ELEMENTS: [&str; 8] = [
    "md_lbl_rating",
    "md_lbl_releasedate",
    "md_lbl_developer",
    "md_lbl_publisher",
    "md_lbl_genre",
    "md_lbl_players",
    "md_lbl_lastplayed",
    "md_lbl_playcount",
];

/// The `md_*` value elements, in `getMDValues()` order.
pub const VAL_ELEMENTS: [&str; 8] = [
    "md_rating",
    "md_releasedate",
    "md_developer",
    "md_publisher",
    "md_genre",
    "md_players",
    "md_lastplayed",
    "md_playcount",
];

/// The label texts, in `getMDLabels()` order.
pub const LBL_TEXTS: [&str; 8] = [
    n_("Rating: "),
    n_("Released: "),
    n_("Developer: "),
    n_("Publisher: "),
    n_("Genre: "),
    n_("Players: "),
    n_("Last played: "),
    n_("Times played: "),
];

/// The rows of Batocera's default metadata layout: its ten components
/// (ES's eight, then the game time and favorite, hidden unless themed)
/// in two columns, `components.size() / 2` rows.
const BATOCERA_MD_ROWS: usize = 5;

/// Batocera's `TextComponent` multi-line rule: a box no taller than this
/// many lines shows one line.
const BATOCERA_ONE_LINE_MAX: f32 = 1.8;

/// `Font::get(FONT_SIZE_SMALL)`.
pub(crate) fn small_font() -> Rc<Font> {
    Font::get(font_size_small() as i32, FONT_PATH_REGULAR)
}

/// `Font::get(FONT_SIZE_MEDIUM)`.
pub(crate) fn medium_font() -> Rc<Font> {
    Font::get(font_size_medium() as i32, FONT_PATH_REGULAR)
}

/// The metadata components shared by the detailed, video and grid views
/// (each ES file declares the same members).
pub struct MetaDataPanel {
    /// `mLblRating` ... `mLblPlayCount`.
    pub labels: [Rc<RefCell<TextComponent>>; 8],
    pub rating: Rc<RefCell<RatingComponent>>,
    pub release_date: Rc<RefCell<DateTimeComponent>>,
    pub developer: Rc<RefCell<TextComponent>>,
    pub publisher: Rc<RefCell<TextComponent>>,
    pub genre: Rc<RefCell<TextComponent>>,
    pub players: Rc<RefCell<TextComponent>>,
    pub last_played: Rc<RefCell<DateTimeComponent>>,
    pub play_count: Rc<RefCell<TextComponent>>,
    pub name: Rc<RefCell<TextComponent>>,

    pub desc_container: Rc<RefCell<ScrollableContainer>>,
    pub description: Rc<RefCell<TextComponent>>,
    /// The description is a single clipped line (Batocera dialect, box
    /// at most [`BATOCERA_ONE_LINE_MAX`] lines tall).
    desc_one_line: Cell<bool>,
    /// `md_genre` shows Batocera's `getGenre()` (the genres in the UI
    /// language): with a Batocera theme, and on a Batocera installation
    /// with every theme; ES's free-text genre elsewhere.
    batocera_genre: Cell<bool>,
}

impl MetaDataPanel {
    /// The members' constructors.
    pub fn new() -> Self {
        Self {
            labels: std::array::from_fn(|_| gui_component::make(TextComponent::new())),
            rating: gui_component::make(RatingComponent::new()),
            release_date: gui_component::make(DateTimeComponent::new()),
            developer: gui_component::make(TextComponent::new()),
            publisher: gui_component::make(TextComponent::new()),
            genre: gui_component::make(TextComponent::new()),
            players: gui_component::make(TextComponent::new()),
            last_played: gui_component::make(DateTimeComponent::new()),
            play_count: gui_component::make(TextComponent::new()),
            name: gui_component::make(TextComponent::new()),
            desc_container: gui_component::make(ScrollableContainer::new_ex(
                DESCRIPTION_SCROLL_DELAY,
            )),
            description: gui_component::make(TextComponent::new()),
            desc_one_line: Cell::new(false),
            batocera_genre: Cell::new(false),
        }
    }

    /// `getMDLabels()`.
    pub fn get_md_labels(&self) -> [ComponentRef; 8] {
        std::array::from_fn(|i| gui_component::as_ref(&self.labels[i]))
    }

    /// `getMDValues()`.
    pub fn get_md_values(&self) -> [ComponentRef; 8] {
        [
            self.rating.clone(),
            self.release_date.clone(),
            self.developer.clone(),
            self.publisher.clone(),
            self.genre.clone(),
            self.players.clone(),
            self.last_played.clone(),
            self.play_count.clone(),
        ]
    }

    /// The "metadata labels + values", name and description part of the
    /// constructors.
    pub fn add_children(&self, base: &mut GuiComponentBase, padding: f32) {
        let size = base.size();
        let values = self.get_md_values();
        // metadata labels + values
        for i in 0..8 {
            self.labels[i].borrow_mut().set_text(tr(LBL_TEXTS[i]));
            add_child(base, self.labels[i].clone());
            if i == 6 {
                self.last_played.borrow_mut().set_display_relative(true);
            }
            add_child(base, values[i].clone());
        }

        {
            let mut name = self.name.borrow_mut();
            name.set_position(size.x, size.y, 0.0);
            name.set_default_z_index(40.0);
            name.set_color(0xAAAAAAFF);
            name.set_font(Some(medium_font()));
            name.set_horizontal_alignment(Alignment::Center);
        }
        add_child(base, self.name.clone());

        {
            let mut c = self.desc_container.borrow_mut();
            c.set_position(size.x * padding, size.y * 0.65, 0.0);
            let y = c.get_position().y;
            c.set_size(size.x * (0.50 - 2.0 * padding), size.y - y);
            c.set_auto_scroll(true);
            c.set_default_z_index(40.0);
        }
        add_child(base, self.desc_container.clone());

        {
            let mut d = self.description.borrow_mut();
            d.set_font(Some(small_font()));
            d.set_size(self.desc_container.borrow().get_size().x, 0.0);
            // laid out once, when the theme is applied (`apply_theme`), not
            // also when the first updateInfoPanel gives it its text
            d.suspend_layout();
        }
        self.desc_container
            .borrow_mut()
            .base_mut()
            .add_child(self.description.clone());
    }

    /// `initMDLabels()`.
    pub fn init_md_labels(&self, size: crate::core::math::Vec2) {
        self.layout_md_labels(size, self.labels.len() / 2);
    }

    /// `initMDLabels()` with `row_count` rows (ES: `components.size() / 2`
    /// of its eight; Batocera: [`BATOCERA_MD_ROWS`]).
    fn layout_md_labels(&self, size: crate::core::math::Vec2, row_count: usize) {
        let components = &self.labels;

        let col_count: usize = 2;

        let start = Vec3::new(size.x * 0.01, size.y * 0.625, 0.0);

        let col_size = (size.x * 0.48) / col_count as f32;
        let row_padding = 0.01 * size.y;

        for i in 0..components.len() {
            let row = i % row_count;
            let pos = if row == 0 {
                start + Vec3::new(col_size * (i / row_count) as f32, 0.0, 0.0)
            } else {
                // work from the last component
                let lc = components[i - 1].borrow();
                lc.get_position() + Vec3::new(0.0, lc.get_size().y + row_padding, 0.0)
            };

            let mut c = components[i].borrow_mut();
            c.set_font(Some(small_font()));
            c.set_position_v(pos);
            c.set_default_z_index(40.0);
        }
    }

    /// `initMDValues()`.
    pub fn init_md_values(&self, size: crate::core::math::Vec2) {
        self.layout_md_values(size, false);
    }

    /// `initMDValues()`, ES's (`batocera` false) or Batocera's
    /// (`DetailedContainer::initMDValues`).
    ///
    /// Batocera's values are one line tall even when empty (its
    /// `TextComponent` sizes an empty text to one line, ES's leaves it at
    /// 0) and sit at their label's top: Batocera quirk, its `heightDiff`
    /// subtracts the label's height from itself. The description box
    /// starts under the tallest value.
    fn layout_md_values(&self, size: crate::core::math::Vec2, batocera: bool) {
        let labels = &self.labels;
        let values = self.get_md_values();

        let default_font = small_font();
        let line = default_font.get_height(DEFAULT_LINE_SPACING);
        self.rating.borrow_mut().set_size(line * 5.0, line);
        self.release_date
            .borrow_mut()
            .set_font(Some(default_font.clone()));
        self.developer
            .borrow_mut()
            .set_font(Some(default_font.clone()));
        self.publisher
            .borrow_mut()
            .set_font(Some(default_font.clone()));
        self.genre.borrow_mut().set_font(Some(default_font.clone()));
        self.players
            .borrow_mut()
            .set_font(Some(default_font.clone()));
        self.last_played
            .borrow_mut()
            .set_font(Some(default_font.clone()));
        self.play_count.borrow_mut().set_font(Some(default_font));

        let mut bottom = 0.0f32;

        let col_size = (size.x * 0.48) / 2.0;
        for i in 0..labels.len() {
            let (label_pos, label_size) = {
                let l = labels[i].borrow();
                (l.get_position(), l.get_size())
            };
            let mut v = values[i].borrow_mut();
            let mut h = v.get_size().y;
            if batocera && h == 0.0 {
                h = line;
            }
            let height_diff = if batocera {
                0.0
            } else {
                (label_size.y - h) / 2.0
            };
            v.set_position_v(label_pos + Vec3::new(label_size.x, height_diff, 0.0));
            v.set_size(col_size - label_size.x, h);
            v.set_default_z_index(40.0);

            let test_bot = v.get_position().y + v.get_size().y;
            if test_bot > bottom {
                bottom = test_bot;
            }
        }

        let mut c = self.desc_container.borrow_mut();
        let x = c.get_position().x;
        c.set_position(x, bottom + size.y * 0.01, 0.0);
        let (w, y) = (c.get_size().x, c.get_position().y);
        c.set_size(w, size.y - y);
    }

    /// The labels, values, name and description part of `onThemeChanged`
    /// (from `initMDLabels()` on), without the final `sortChildren()`.
    ///
    /// Batocera dialect (its `DetailedContainer::onThemeChanged`): the
    /// default layout, on Batocera's five rows, is computed before any
    /// label is themed, so the default description box stays at the
    /// bottom left even when the theme moves the labels away (ES places
    /// the values, and the description under them, after the themed
    /// labels: a theme hiding them at `2 2` pushes the description off
    /// the screen).
    pub fn apply_theme(&self, theme: &Rc<ThemeData>, view: &str, size: crate::core::math::Vec2) {
        use theme_flags::*;
        let batocera = theme.is_batocera();
        self.batocera_genre
            .set(batocera || crate::core::installation::is_batocera());
        let labels = self.get_md_labels();
        if batocera {
            self.layout_md_labels(size, BATOCERA_MD_ROWS);
            self.layout_md_values(size, true);
        } else {
            self.init_md_labels(size);
        }

        for (label, element) in labels.iter().zip(LBL_ELEMENTS) {
            label.borrow_mut().apply_theme(theme, view, element, ALL);
        }

        if !batocera {
            self.init_md_values(size);
        }
        let values = self.get_md_values();

        for (value, element) in values.iter().zip(VAL_ELEMENTS) {
            value
                .borrow_mut()
                .apply_theme(theme, view, element, ALL ^ TEXT);
        }

        self.desc_container.borrow_mut().apply_theme(
            theme,
            view,
            "md_description",
            POSITION | SIZE | Z_INDEX | VISIBLE,
        );
        let box_size = self.desc_container.borrow().get_size();
        let mut d = self.description.borrow_mut();
        // the description's size, theme and Batocera's one-line box laid
        // out once, at the end
        d.suspend_layout();
        if self.desc_one_line.replace(false) {
            d.set_multi_line(MultiLine::Auto);
            d.set_auto_scroll(AutoScroll::None);
        }
        d.set_size(box_size.x, 0.0);
        d.apply_theme(
            theme,
            view,
            "md_description",
            ALL ^ (POSITION | SIZE | ORIGIN | TEXT | ROTATION),
        );
        if batocera {
            // Batocera's description is a vertically scrolling text of the
            // box's size: a box of at most 1.8 lines (its height truncated,
            // `int sy`) shows its first line, whole and clipped (no "..."),
            // scrolling up out of the box as the whole text would
            let line = d
                .get_font()
                .map_or(0.0, |f| f.get_height(d.get_line_spacing()));
            if box_size.y > 0.0 && (box_size.y as i32) as f32 <= line * BATOCERA_ONE_LINE_MAX {
                d.set_size(box_size.x, box_size.y);
                d.set_multi_line(MultiLine::Single);
                d.set_auto_scroll(AutoScroll::Vertical);
                self.desc_one_line.set(true);
            }
        }
        d.resume_layout();
    }

    /// The metadata part of `updateInfoPanel()` for a selected file.
    pub fn set_values(&self, file: &FileDataRef) {
        let md = file.metadata.borrow();
        self.description.borrow_mut().set_text(md.get("desc"));
        self.desc_container.borrow_mut().reset();

        self.rating.borrow_mut().set_value(md.get("rating"));
        self.release_date
            .borrow_mut()
            .set_value(md.get("releasedate"));
        self.developer.borrow_mut().set_value(md.get("developer"));
        self.publisher.borrow_mut().set_value(md.get("publisher"));
        if self.batocera_genre.get() {
            self.genre
                .borrow_mut()
                .set_value(&crate::app::genres::display_genre(&md));
        } else {
            self.genre.borrow_mut().set_value(md.get("genre"));
        }
        self.players.borrow_mut().set_value(md.get("players"));
        self.name.borrow_mut().set_value(md.get("name"));

        if file.get_type() == FileType::Game {
            self.last_played
                .borrow_mut()
                .set_value(md.get("lastplayed"));
            self.play_count.borrow_mut().set_value(md.get("playcount"));
        } else {
            // ES bug fixed: a folder kept the previous game's play count
            // and last played; they are cleared ("never" and nothing, as
            // Batocera)
            self.last_played.borrow_mut().set_value("");
            self.play_count.borrow_mut().set_value("");
        }
    }
}

impl Default for MetaDataPanel {
    fn default() -> Self {
        Self::new()
    }
}

/// The fading loop of `updateInfoPanel()`: animates each component of
/// `fades` whose fade is not already heading for `fading_out`.
pub fn fade_components(fades: &mut ComponentAnimations, fading_out: bool) {
    for i in 0..fades.len() {
        let comp = fades.component(i).clone();
        // an animation is playing
        //   then animate if reverse != fadingOut
        // an animation is not playing
        //   then animate if opacity != our target opacity
        if (fades.is_animation_playing(i) && fades.is_animation_reversed(i) != fading_out)
            || (!fades.is_animation_playing(i)
                && comp.borrow().get_opacity() != if fading_out { 0 } else { 255 })
        {
            let func = move |t: f32| {
                comp.borrow_mut()
                    .set_opacity((math::lerp(0.0, 1.0, t) * 255.0) as u8);
            };
            fades.set_animation(
                i,
                Box::new(LambdaAnimation::new(func, 150)),
                0,
                None,
                fading_out,
            );
        }
    }
}

/// The `applyTheme` of the info panel's `md_thumbnail`, `md_marquee` and
/// `md_image` (in this order) in the detailed, video and carousel views:
/// `ALL ^ PATH` with Batocera's themes (the pictures' effects).
pub(crate) fn apply_media_themes(
    theme: &Rc<ThemeData>,
    view: &str,
    thumbnail: &Rc<RefCell<ImageComponent>>,
    marquee: &Rc<RefCell<ImageComponent>>,
    image: &Rc<RefCell<ImageComponent>>,
) {
    use theme_flags::*;
    let panel =
        batocera_details::md_media_flags(theme, POSITION | SIZE | Z_INDEX | ROTATION | VISIBLE);
    thumbnail
        .borrow_mut()
        .apply_theme(theme, view, "md_thumbnail", panel);
    marquee
        .borrow_mut()
        .apply_theme(theme, view, "md_marquee", panel);
    image
        .borrow_mut()
        .apply_theme(theme, view, "md_image", panel);
}

/// Batocera: `md_marquee` is one of the info panel's media images
/// (`BatoceraDetails`, the wheel as its fallback); its views have no
/// marquee of ES's, which would draw it a second time: with a `batocera`
/// theme, ES's marquee is hidden and emptied (the image of a RetroPie
/// theme shown before).
pub(crate) fn hide_es_marquee_with_batocera_themes(
    theme: &ThemeData,
    marquee: &Rc<RefCell<ImageComponent>>,
) {
    if theme.is_batocera() {
        let mut marquee = marquee.borrow_mut();
        marquee.set_visible(false);
        marquee.set_image("", false);
    }
}

/// The game the info panel shows: the list's selected game, none when
/// the list is empty or scrolls fast without media
/// ([`is_scrolling_without_medias`]).
pub(crate) fn info_panel_game(
    size: i32,
    scrolling: bool,
    selected: impl FnOnce() -> FileDataRef,
) -> Option<FileDataRef> {
    if size == 0 || is_scrolling_without_medias(scrolling) {
        None
    } else {
        Some(selected())
    }
}

/// `IGameListView::cursor_place` of a view's list.
pub(crate) fn list_place<D>(list: &IList<D, FileDataRef>) -> Option<(usize, usize)> {
    let index = usize::try_from(list.cursor).ok()?;
    let count = list.entries.len();
    (index < count && list.scroll_velocity == 0).then_some((index, count))
}

/// `IGameListView::prefetch_artwork` of an info panel: what its
/// `updateInfoPanel` would show for `file`, for the images it draws.
pub(crate) fn panel_artwork(
    file: &FileDataRef,
    theme: &ThemeData,
    image: &Rc<RefCell<ImageComponent>>,
    thumbnail: Option<&Rc<RefCell<ImageComponent>>>,
    marquee: &Rc<RefCell<ImageComponent>>,
    video: Option<&Rc<RefCell<VideoComponent>>>,
) -> Vec<Rc<TextureResource>> {
    let mut textures = Vec::new();
    if let Some(video) = video {
        let video = video.borrow();
        if video.is_visible() && video.show_snapshots() {
            let source = video.video().config().snapshot_source;
            let snapshot = batocera_details::view_video_snapshot(theme, source, file);
            textures.extend(video.video().static_image.prefetch(&snapshot));
        }
    }
    let image = image.borrow();
    if image.is_visible() {
        textures.extend(image.prefetch(&file.get_shown_image_path()));
    }
    if let Some(thumbnail) = thumbnail.map(|t| t.borrow()).filter(|t| t.is_visible()) {
        textures.extend(thumbnail.prefetch(&file.get_shown_thumbnail_path()));
    }
    let marquee = marquee.borrow();
    if marquee.is_visible() && !theme.is_batocera() {
        textures.extend(marquee.prefetch(&file.get_marquee_path()));
    }
    textures
}

/// Whether the info panel waits for the list to stop: the list scrolls
/// fast, and Batocera's `ScrollLoadMedias` (off by default: ES) does
/// not ask for the media during fast scrolls.
pub fn is_scrolling_without_medias(scrolling: bool) -> bool {
    scrolling && !settings::get_bool("ScrollLoadMedias")
}

/// The parts of an info panel Batocera's folder preview changes.
pub struct FolderPreviewHosts<'a> {
    pub md: &'a MetaDataPanel,
    pub image: &'a Rc<RefCell<ImageComponent>>,
    /// The view's `md_video`, if it has one.
    pub video: Option<&'a Rc<RefCell<VideoComponent>>>,
    /// The video view (Batocera's `VideoView`): its image is not given
    /// the folder's first image.
    pub video_view: bool,
}

/// Batocera's folder preview in an info panel (`updateDetailsForFolder`),
/// after the panel showed `file`: a folder without a description shows the
/// games it contains; when one of its games has an image, a video showing
/// snapshots shows the grid of its games' images ([`FolderGrid`], none playing), else
/// the folder's own image when it has none: the grid, or next to a video
/// showing snapshots the first game's image. The grid (made the first time,
/// a child of the view at the host's place and depth, faded with the panel)
/// is hidden for anything else.
pub fn show_folder_preview(
    hosts: &FolderPreviewHosts<'_>,
    grid: &mut Option<Rc<RefCell<FolderGrid>>>,
    base: &mut GuiComponentBase,
    fades: &mut ComponentAnimations,
    file: &FileDataRef,
) {
    if let Some(grid) = grid.as_ref() {
        grid.borrow_mut().set_visible(false);
    }
    if file.get_type() != FileType::Folder {
        return;
    }
    let Some((desc, _)) = batocera_details::folder_preview(file) else {
        return;
    };
    let md = hosts.md;
    md.description.borrow_mut().set_text(&desc);
    md.desc_container.borrow_mut().reset();

    // Degauss: the panel shows the folder's single artwork, no grid
    if file.folder_artwork_game().is_some() {
        return;
    }

    let (first, images) = batocera_details::folder_images(file);
    let Some(first) = first else {
        return;
    };
    let mut show_grid = |host: &dyn GuiComponent, size: Vec2| {
        let g = grid.get_or_insert_with(|| {
            let g = gui_component::make(FolderGrid::new());
            add_child(base, g.clone());
            register_fade(fades, g.clone());
            g
        });
        let mut g = g.borrow_mut();
        let pos = host.get_position();
        let origin = host.get_origin();
        g.set_position(pos.x - origin.x * size.x, pos.y - origin.y * size.y, 0.0);
        g.set_z_index(host.get_z_index());
        g.set_opacity(host.get_opacity());
        g.set_images(size, &images);
        g.set_visible(true);
    };

    let video = hosts.video.filter(|v| {
        let v = v.borrow();
        v.is_visible() && v.show_snapshots()
    });
    let mut placed = false;
    if let Some(video) = video {
        let mut v = video.borrow_mut();
        v.set_image("");
        v.set_video("");
        let size = v.video().target_size();
        show_grid(&*v, size);
        placed = true;
    }

    // (an image a theme hides, or doesn't define in Batocera's own views,
    // is not one: Batocera makes none)
    if file.get_shown_image_path().is_empty() && hosts.image.borrow().is_visible() {
        let mut image = hosts.image.borrow_mut();
        if video.is_none() {
            image.set_image("", false);
            let size = folder_image_size(&image);
            show_grid(&*image, size);
            placed = true;
        } else if !hosts.video_view {
            let path = first.get_image_path();
            image.set_image_async(&path, false);
        }
    }
    if placed {
        base.sort_children();
    }
}

/// The size Batocera's image takes for `:/blank.png` (8 x 8) before the
/// grid is laid over it: the largest square in its maximum size, else the
/// size it is resized to (a zero side follows the other).
fn folder_image_size(image: &ImageComponent) -> Vec2 {
    let t = image.target_size();
    if image.target_is_max() || t.x <= 0.0 || t.y <= 0.0 {
        let side = if t.x > 0.0 && t.y > 0.0 {
            t.x.min(t.y)
        } else {
            t.x.max(t.y)
        };
        Vec2::new(side, side)
    } else {
        t
    }
}

/// Registers `comp` in `fades`, updated through itself.
pub(crate) fn register_fade(fades: &mut ComponentAnimations, comp: ComponentRef) {
    let id = comp.borrow().id();
    fades.register(comp, id);
}

/// `class DetailedGameListView : public BasicGameListView`.
pub struct DetailedGameListView {
    basic: BasicGameListView,

    thumbnail: Rc<RefCell<ImageComponent>>,
    marquee: Rc<RefCell<ImageComponent>>,
    image: Rc<RefCell<ImageComponent>>,
    /// Batocera's `md_video` (`DetailedContainer::createVideo`), made only
    /// when the theme has a visible one (see
    /// [`batocera_details::detailed_view_has_video`]).
    video: Option<Rc<RefCell<VideoComponent>>>,
    /// ES's image was hidden for Batocera's video (Batocera's detailed
    /// view has `md_image` only when the theme defines it, next to a
    /// video).
    image_hidden_for_video: bool,
    /// Batocera's folder thumbnail grid, made for the first folder
    /// shown.
    folder_grid: Option<Rc<RefCell<FolderGrid>>>,

    md: MetaDataPanel,

    fades: ComponentAnimations,
    cursor_changed: Rc<Cell<bool>>,

    /// Batocera's elements and per-game theme files.
    batocera: BatoceraPanel,
}

impl DetailedGameListView {
    /// `DetailedGameListView(window, root)`.
    pub fn new(root: &FileDataRef) -> Self {
        let mut v = Self {
            basic: BasicGameListView::new(root),
            thumbnail: gui_component::make(ImageComponent::new()),
            marquee: gui_component::make(ImageComponent::new()),
            image: gui_component::make(ImageComponent::new()),
            video: None,
            image_hidden_for_video: false,
            folder_grid: None,
            md: MetaDataPanel::new(),
            fades: ComponentAnimations::new(),
            cursor_changed: Rc::new(Cell::new(false)),
            batocera: BatoceraPanel::default(),
        };
        // Degauss: the game's artwork keeps its shape on the display
        for image in [&v.thumbnail, &v.marquee, &v.image] {
            image.borrow_mut().set_artwork(true);
        }
        let size = v.basic.simple.base.size();
        // Not in ES: the game's media loaded visible first (see
        // `defers_images`)
        if v.basic.simple.defer_images {
            for image in [&v.thumbnail, &v.marquee, &v.image] {
                image.borrow_mut().set_deferred();
            }
        }

        //mHeaderImage.setPosition(mSize.x() * 0.25f, 0);

        let padding = 0.01;

        {
            let mut list = v.basic.list.borrow_mut();
            let y = list.get_position().y;
            list.set_position(size.x * (0.50 + padding), y, 0.0);
            let h = list.get_size().y;
            list.set_size(size.x * (0.50 - padding), h);
            list.set_alignment(ListAlignment::Left);
            let flag = v.cursor_changed.clone();
            list.set_cursor_changed_callback(Some(Rc::new(move |_state| flag.set(true))));
        }

        // Image
        {
            let mut image = v.image.borrow_mut();
            image.set_origin(0.5, 0.5);
            let list_y = v.basic.list.borrow().get_position().y;
            image.set_position(size.x * 0.25, list_y + size.y * 0.2125, 0.0);
            image.set_max_size(size.x * (0.50 - 2.0 * padding), size.y * 0.4);
            image.set_default_z_index(30.0);
        }
        add_child(&mut v.basic.simple.base, v.image.clone());

        // Thumbnail
        // Default to off the screen
        {
            let mut thumbnail = v.thumbnail.borrow_mut();
            thumbnail.set_origin(0.5, 0.5);
            thumbnail.set_position(2.0, 2.0, 0.0);
            thumbnail.set_max_size(size.x, size.y);
            thumbnail.set_default_z_index(35.0);
            thumbnail.set_visible(false);
        }
        add_child(&mut v.basic.simple.base, v.thumbnail.clone());

        // Marquee
        // Default to off the screen
        {
            let mut marquee = v.marquee.borrow_mut();
            marquee.set_origin(0.5, 0.5);
            marquee.set_position(2.0, 2.0, 0.0);
            marquee.set_max_size(size.x, size.y);
            marquee.set_default_z_index(35.0);
            marquee.set_visible(false);
        }
        add_child(&mut v.basic.simple.base, v.marquee.clone());

        v.md.add_children(&mut v.basic.simple.base, padding);

        // the components updateInfoPanel fades, in its order
        for c in v.md.get_md_values() {
            register_fade(&mut v.fades, c);
        }
        register_fade(&mut v.fades, v.thumbnail.clone());
        register_fade(&mut v.fades, v.marquee.clone());
        register_fade(&mut v.fades, v.image.clone());
        let container = v.md.desc_container.borrow().id();
        v.fades.register(v.md.description.clone(), container);
        register_fade(&mut v.fades, v.md.name.clone());
        for c in v.md.get_md_labels() {
            register_fade(&mut v.fades, c);
        }

        v.init_md_labels();
        v.init_md_values();
        v.update_info_panel();
        v
    }

    /// `initMDLabels()`.
    fn init_md_labels(&self) {
        self.md.init_md_labels(self.basic.simple.base.size());
    }

    /// `initMDValues()`.
    fn init_md_values(&self) {
        self.md.init_md_values(self.basic.simple.base.size());
    }

    /// `updateInfoPanel()`.
    fn update_info_panel(&mut self) {
        self.cursor_changed.set(false);
        let file = {
            let list = self.basic.list.borrow();
            info_panel_game(list.size(), list.is_scrolling(), || {
                list.get_selected().clone()
            })
        };
        // Batocera: `FileData::setSelectedGame` for the game the panel
        // shows (none while scrolling fast, unless `ScrollLoadMedias` asks
        // for every game: Batocera's `isScrolling()` is false then), only
        // while the view is shown (Batocera's `updateInfoPanel` returns
        // early when hidden; ES's panel is still updated here)
        if let Some(file) = file.as_ref().filter(|_| self.basic.simple.showing) {
            super::set_selected_game(file);
        }

        let fading_out = match file {
            None => {
                if let Some(video) = &self.video {
                    let mut video = video.borrow_mut();
                    video.set_video("");
                    video.set_image("");
                }
                //mImage.setImage("");
                //mDescription.setText("");
                true
            }
            Some(file) => {
                // Batocera: the game's own theme file
                let theme = self.basic.simple.theme.clone();
                if let Some(custom) = self.batocera.per_game_theme(&theme, self.get_name(), &file) {
                    self.apply_theme(&custom);
                }

                // Batocera's video and its snapshot (the game's image, see
                // `view_video_snapshot`)
                if let Some(video) = &self.video {
                    let mut video = video.borrow_mut();
                    if !video.set_video(&file.get_video_path()) {
                        video.set_default_video();
                    }
                    let snapshot = view_video_snapshot(
                        &self.basic.simple.theme,
                        video.video().config().snapshot_source,
                        &file,
                    );
                    video.set_image_async(&snapshot);
                }
                self.thumbnail
                    .borrow_mut()
                    .set_image_async(&file.get_shown_thumbnail_path(), false);
                self.image
                    .borrow_mut()
                    .set_image_async(&file.get_shown_image_path(), false);
                // Batocera: no marquee of ES's (see `apply_theme`)
                if !self.basic.simple.theme.is_batocera() {
                    self.marquee
                        .borrow_mut()
                        .set_image_async(&file.get_marquee_path(), false);
                }
                self.md.set_values(&file);

                // Batocera
                let hosts = FolderPreviewHosts {
                    md: &self.md,
                    image: &self.image,
                    video: self.video.as_ref(),
                    video_view: false,
                };
                show_folder_preview(
                    &hosts,
                    &mut self.folder_grid,
                    &mut self.basic.simple.base,
                    &mut self.fades,
                    &file,
                );
                self.batocera.update(&file);
                self.update_theme_extras_bindings(Some(&file));

                false
            }
        };

        fade_components(&mut self.fades, fading_out);
    }

    /// `onThemeChanged` with `theme` (the view's, or a game's own theme);
    /// `mTheme` is not changed.
    fn apply_theme(&mut self, theme: &Rc<ThemeData>) {
        self.basic_on_theme_changed(theme);

        use theme_flags::*;
        let name = self.get_name();
        apply_media_themes(theme, name, &self.thumbnail, &self.marquee, &self.image);
        self.md
            .name
            .borrow_mut()
            .apply_theme(theme, name, "md_name", ALL);

        self.md
            .apply_theme(theme, name, self.basic.simple.base.size());

        self.apply_video_theme(theme);

        // Batocera: the new elements of a Batocera theme
        self.batocera
            .on_theme_changed(theme, name, &mut self.basic.simple.base);

        hide_es_marquee_with_batocera_themes(theme, &self.marquee);

        self.basic.simple.base.sort_children();
    }

    /// Batocera's `md_video` (`DetailedContainer::onThemeChanged`): made
    /// when the theme shows one, placed by default as Batocera's
    /// `createVideo` (the image's place, a 2 s delay), themed with `ALL ^
    /// PATH`. A theme without one hides it (stopped: it holds no media).
    /// Next to it ES's image is hidden unless the theme defines `md_image`
    /// (Batocera's `loadIfThemed` makes it then only).
    fn apply_video_theme(&mut self, theme: &Rc<ThemeData>) {
        let name = self.get_name();
        if !batocera_details::detailed_view_has_video(theme, name) {
            if let Some(video) = &self.video {
                let mut video = video.borrow_mut();
                video.set_video("");
                video.set_image("");
                video.set_visible(false);
            }
            if std::mem::take(&mut self.image_hidden_for_video) {
                self.image.borrow_mut().set_visible(true);
            }
            return;
        }
        let video = self.video.get_or_insert_with(|| {
            let size = self.basic.simple.base.size();
            let padding = 0.01;
            let video = video::create_video_component(VideoUse::GameList);
            {
                let mut v = video.borrow_mut();
                v.set_origin(0.5, 0.5);
                v.set_position(size.x * 0.25, size.y * 0.4, 0.0);
                v.set_size(size.x * (0.5 - 2.0 * padding), size.y * 0.4);
                v.set_start_delay(2000);
                v.set_default_z_index(31.0);
            }
            video
        });
        let video = video.clone();
        {
            let mut v = video.borrow_mut();
            v.set_visible(true);
            v.apply_theme(
                theme,
                name,
                "md_video",
                theme_flags::ALL ^ theme_flags::PATH,
            );
        }
        if !self.has_child(&video) {
            add_child(&mut self.basic.simple.base, video.clone());
            register_fade(&mut self.fades, video.clone());
        }
        // Batocera updates the panel after a theme change: the new video
        // gets the selected game's media
        let file = {
            let list = self.basic.list.borrow();
            (list.size() != 0).then(|| list.get_selected().clone())
        };
        if let Some(file) = file.filter(|f| f.get_type() == FileType::Game) {
            let mut video = video.borrow_mut();
            if video.video().video_path().is_empty() && !video.set_video(&file.get_video_path()) {
                video.set_default_video();
            }
            let snapshot =
                view_video_snapshot(theme, video.video().config().snapshot_source, &file);
            video.set_image_async(&snapshot);
        }
        let image_themed = theme
            .get_element(name, "md_image", "image")
            .is_some_and(|e| e.properties().next().is_some());
        if !image_themed {
            self.image.borrow_mut().set_visible(false);
            self.image_hidden_for_video = true;
        }
    }

    /// Whether `c` is one of the view's children.
    fn has_child(&self, c: &Rc<RefCell<VideoComponent>>) -> bool {
        let id = c.borrow().id();
        self.basic
            .simple
            .base
            .children
            .iter()
            .any(|child| child.borrow().id() == id)
    }

    /// Batocera's elements.
    #[cfg(test)]
    pub fn batocera(&self) -> &BatoceraPanel {
        &self.batocera
    }

    /// Batocera's `md_video`, when the theme has one.
    #[cfg(test)]
    pub fn video(&self) -> Option<&Rc<RefCell<VideoComponent>>> {
        self.video.as_ref()
    }
}

impl BasicGameListViewImpl for DetailedGameListView {
    fn basic(&self) -> &BasicGameListView {
        &self.basic
    }
    fn basic_mut(&mut self) -> &mut BasicGameListView {
        &mut self.basic
    }
}

impl SimpleGameListView for DetailedGameListView {
    fn simple(&self) -> &ISimpleGameListView {
        &self.basic.simple
    }
    fn simple_mut(&mut self) -> &mut ISimpleGameListView {
        &mut self.basic.simple
    }
    fn get_quick_system_select_right_button(&self) -> &'static str {
        "right"
    }
    fn get_quick_system_select_left_button(&self) -> &'static str {
        "left"
    }
    fn populate_list(&mut self, files: &[FileDataRef]) {
        self.basic_populate_list(files);
    }
    fn get_file_data_entries(&self) -> Vec<FileDataRef> {
        self.basic_get_file_data_entries()
    }
    fn cursor_changed_hook(&mut self) {
        if self.cursor_changed.get() {
            self.update_info_panel();
        }
    }
    fn advance_component_animations(&mut self, child: &ComponentRef, delta_time: i32) {
        let id = child.borrow().id();
        self.fades.advance_for(id, delta_time);
    }
}

impl IGameListView for DetailedGameListView {
    fn on_file_changed(&mut self, file: &FileDataRef, change: FileChangeType) {
        self.basic_on_file_changed(file, change);
    }
    fn on_theme_changed(&mut self, theme: &Rc<ThemeData>) {
        self.apply_theme(theme);
        // Batocera: the new elements show the selected game
        if self.basic.simple.showing && theme.is_batocera() {
            self.update_info_panel();
        }
    }
    fn set_theme(&mut self, theme: &Rc<ThemeData>) {
        self.basic.simple.theme = theme.clone();
        self.on_theme_changed(theme);
    }
    fn get_theme(&self) -> Rc<ThemeData> {
        self.basic.simple.theme.clone()
    }
    fn get_cursor(&mut self) -> FileDataRef {
        self.basic_get_cursor()
    }
    fn set_cursor(&mut self, file: &FileDataRef, refresh_list_cursor_pos: bool) {
        self.basic_set_cursor(file, refresh_list_cursor_pos);
    }
    fn get_viewport_top(&mut self) -> i32 {
        self.basic_get_viewport_top()
    }
    fn set_viewport_top(&mut self, index: i32) {
        self.basic_set_viewport_top(index);
    }
    fn remove(&mut self, game: &FileDataRef, delete_file: bool, refresh_view: bool) {
        self.basic_remove(game, delete_file, refresh_view);
    }
    fn get_name(&self) -> &'static str {
        self.basic.simple.custom_theme_name.unwrap_or("detailed")
    }
    fn open_folder(&self) -> Option<FileDataRef> {
        self.simple().cursor_stack.last().cloned()
    }
    fn cursor_place(&self) -> Option<(usize, usize)> {
        list_place(self.basic.list.borrow().ilist())
    }
    fn prefetch_artwork(&self, index: usize) -> Vec<Rc<TextureResource>> {
        let list = self.basic.list.borrow();
        let Some(entry) = list.ilist().entries.get(index) else {
            return Vec::new();
        };
        panel_artwork(
            &entry.object,
            &self.basic.simple.theme,
            &self.image,
            Some(&self.thumbnail),
            &self.marquee,
            self.video.as_ref(),
        )
    }
    fn set_theme_name(&mut self, name: &str) {
        self.basic.simple.custom_theme_name =
            (!name.is_empty()).then(|| i_game_list_view::intern_theme_name(name));
    }
    fn on_default_version_changed(&mut self, version: &FileDataRef) {
        self.simple_on_default_version_changed(version);
    }
    fn launch(&mut self, game: &FileDataRef) {
        let mut target = Vec3::new(
            renderer::get_screen_width() as f32 / 2.0,
            renderer::get_screen_height() as f32 / 2.0,
            0.0,
        );
        let image = self.image.borrow();
        // Batocera's `getLaunchTarget`: the video's center first
        if let Some(video) = &self.video {
            let center = video.borrow().get_center();
            target = Vec3::new(center.x, center.y, 0.0);
        } else if image.has_image() {
            let center = image.get_center();
            target = Vec3::new(center.x, center.y, 0.0);
        }

        // the controller hides this view first: launch right after this input
        let game = game.clone();
        window::defer(move || view_controller::get().launch(&game, target));
    }
}

impl GuiComponent for DetailedGameListView {
    fn base(&self) -> &GuiComponentBase {
        &self.basic.simple.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.basic.simple.base
    }
    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        self.simple_input(config, input)
    }
    fn update(&mut self, delta_time: i32) {
        self.basic.simple.base.update_self(delta_time);
        self.simple_update_children(delta_time);
        self.simple_update_long_presses(delta_time);
    }
    fn render(&mut self, parent_trans: &Transform) {
        i_game_list_view::render(self, parent_trans);
    }
    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        self.basic_get_help_prompts()
    }
    // Batocera: the mouse
    fn on_action(&mut self, action: &str) -> bool {
        SimpleGameListView::on_action(self, action)
    }
    fn help_prompt_action(&mut self, button: &str) -> bool {
        self.simple_help_prompt_action(button)
    }
    // Degauss: the hold shortcuts
    fn hold_shortcut(&mut self, shortcut: &str, run: bool) -> bool {
        self.simple_hold_shortcut(shortcut, run)
    }
    /// `onMouseWheel`: the list's.
    fn on_mouse_wheel(&mut self, delta: i32) -> bool {
        self.basic.list.borrow_mut().on_mouse_wheel(delta)
    }
    fn get_help_style(&mut self) -> HelpStyle {
        i_game_list_view::get_help_style(&self.basic.simple.theme, self.get_name())
    }
    /// `GuiComponent::onShow`, then Batocera's `DetailedGameListView::onShow`
    /// announcement of the selected game from its `updateInfoPanel`. ES's
    /// detailed view has no `onShow`: with its themes the panel itself is
    /// not updated again, only the game announced.
    fn on_show(&mut self) {
        self.basic.simple.showing = true;
        self.basic.simple.base.show_children();
        if self.basic.simple.theme.is_batocera() {
            self.update_info_panel();
            return;
        }
        let file = {
            let list = self.basic.list.borrow();
            (list.size() != 0 && !is_scrolling_without_medias(list.is_scrolling()))
                .then(|| list.get_selected().clone())
        };
        if let Some(file) = file {
            super::set_selected_game(&file);
        }
    }
    /// `GuiComponent::onHide`, then the info panel update of the list's
    /// STOPPED event when hiding stopped its scrolling (see
    /// `TextListComponent::on_hide`).
    fn on_hide(&mut self) {
        self.basic.simple.showing = false;
        self.basic.simple.base.hide_children();
        self.cursor_changed_hook();
    }
    fn on_focus_lost(&mut self) {
        self.md.desc_container.borrow_mut().reset();
        self.basic.list.borrow_mut().stop_scrolling(true);
        self.cursor_changed_hook();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::system_data::SystemDataRef;
    use crate::app::views::view_controller::test_util::*;
    use crate::core::components::theme_ext::{PropValue, Themed as _};

    const GAMELIST: &str = "<gameList>\
        <game><path>./a.nes</path><name>Alpha</name><desc>The first game</desc>\
        <rating>0.8</rating><releasedate>19900102T000000</releasedate>\
        <developer>Dev A</developer><publisher>Pub A</publisher><genre>Shooter</genre>\
        <players>2</players><playcount>3</playcount><image>./a.png</image></game>\
        <game><path>./b.nes</path><name>Beta</name><developer>Dev B</developer></game>\
        </gameList>";

    fn view(system: &SystemDataRef) -> DetailedGameListView {
        let mut v = DetailedGameListView::new(system.get_root_folder());
        v.set_theme(&system.get_theme());
        v
    }

    fn text(c: &Rc<RefCell<TextComponent>>) -> String {
        c.borrow().text().to_owned()
    }

    #[test]
    fn info_panel_shows_the_selected_game() {
        let env = setup();
        env.write("nes/gamelist.xml", GAMELIST);
        let s = add_system(&env, "nes", &["a.nes", "b.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        let mut v = view(&s);
        assert_eq!(v.get_name(), "detailed");
        assert_eq!(text(&v.md.description), "The first game");
        assert_eq!(text(&v.md.developer), "Dev A");
        assert_eq!(text(&v.md.publisher), "Pub A");
        assert_eq!(text(&v.md.genre), "Shooter");
        assert_eq!(text(&v.md.players), "2");
        assert_eq!(text(&v.md.play_count), "3");
        assert_eq!(text(&v.md.name), "Alpha");
        assert_eq!(v.md.rating.borrow().get_value(), "0.8");
        assert_eq!(v.md.release_date.borrow().get_value(), "19900102T000000");
        let labels: Vec<String> = v.md.labels.iter().map(text).collect();
        assert_eq!(labels, LBL_TEXTS);

        // the list's cursor change updates the panel
        assert!(v.input(&keyboard(), key("down", 1)));
        assert_eq!(text(&v.md.developer), "Dev B");
        assert_eq!(text(&v.md.name), "Beta");
        // the fields of the new game are all set, defaults included
        assert_eq!(text(&v.md.publisher), "unknown");
        v.input(&keyboard(), key("down", 0));
    }

    /// The detailed view's own entry points into the list: the theme's
    /// view name, the prompts (the basic view's), the mouse, a removed or
    /// changed file, and the launch run once the input is over.
    #[test]
    fn list_entry_points_of_the_detailed_view() {
        let env = setup();
        let s = add_system(&env, "nes", &["a.nes", "b.nes", "c.nes", "d.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        settings::set_string("TransitionStyle", "slide");
        view_controller::init();
        let mut v = view(&s);
        let root = s.get_root_folder().clone();
        let games = root.get_children().clone();

        // a custom view of the theme
        v.set_theme_name("Boxes");
        assert_eq!(v.get_name(), "Boxes");
        v.set_theme_name("");
        assert_eq!(v.get_name(), "detailed");
        // the basic view's prompts
        let mut basic = BasicGameListView::new(&root);
        basic.set_theme(&s.get_theme());
        assert_eq!(v.get_help_prompts(), basic.get_help_prompts());

        // the wheel: a row per notch; the theme's actions; the prompts'
        assert!(v.on_mouse_wheel(-1));
        assert!(v.get_cursor() == games[1]);
        assert!(GuiComponent::on_action(&mut v, "random"));
        assert!(!GuiComponent::on_action(&mut v, "bogus"));
        assert!(!v.help_prompt_action("start"));

        // removed: the next game selected
        v.set_cursor(&games[1], false);
        v.remove(&games[1], false, true);
        assert!(v.get_cursor() == games[2]);
        assert_eq!(v.basic.list.borrow().size(), 3);
        // a file gone from the folder: the list made again, the cursor kept
        root.remove_child(&games[3]);
        v.on_file_changed(&games[3], FileChangeType::FileRemoved);
        assert_eq!(v.basic.list.borrow().size(), 2);
        assert!(v.get_cursor() == games[2]);

        // the launch, after the input
        let vc = view_controller::get();
        v.launch(&games[0]);
        assert!(!vc.is_input_locked());
        window::flush_deferred();
        assert!(vc.is_input_locked());
        view_controller::deinit();
    }

    #[test]
    fn screen_reader_says_the_game_then_its_description() {
        use crate::core::text_to_speech::test_support as tts;
        let env = setup();
        env.write("nes/gamelist.xml", GAMELIST);
        let s = add_system(&env, "nes", &["a.nes", "b.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        let mut v = view(&s);
        tts::start(None);
        v.on_show();
        let alpha = [
            ("Alpha".to_owned(), false),
            ("The first game".to_owned(), true),
        ];
        // Batocera's `onShow`: the selected game
        assert_eq!(tts::take_spoken(), alpha);
        v.input(&keyboard(), key("down", 1));
        v.input(&keyboard(), key("down", 0));
        // no description: the name only
        assert_eq!(tts::take_spoken(), [("Beta".to_owned(), false)]);
        v.input(&keyboard(), key("up", 1));
        v.input(&keyboard(), key("up", 0));
        assert_eq!(tts::take_spoken(), alpha);
        tts::finish();
    }

    #[test]
    fn fast_scrolls_announce_every_game_with_scroll_load_medias() {
        use crate::core::text_to_speech::test_support as tts;
        let env = setup();
        let files: Vec<String> = (0..40).map(|i| format!("g{i:02}.nes")).collect();
        let files: Vec<&str> = files.iter().map(String::as_str).collect();
        let s = add_system(&env, "nes", &files);
        crate::app::collection_system_manager::ensure_init_for_tests();
        let mut v = view(&s);
        v.on_show();
        tts::start(None);
        let config = keyboard();

        // ES's default: nothing while the list scrolls fast, the game it
        // stops on when released
        v.input(&config, key("down", 1));
        assert_eq!(tts::take_texts().len(), 1);
        v.update(600);
        v.update(200);
        assert!(v.basic.list.borrow().is_scrolling());
        assert!(tts::take_texts().is_empty());
        v.input(&config, key("down", 0));
        let stopped = v.basic.list.borrow().get_selected().get_name();
        assert_eq!(tts::take_texts(), [stopped]);

        // Batocera's `ScrollLoadMedias`: every game passed is announced
        // (and fires `game-selected`), the panel follows it
        settings::set_bool("ScrollLoadMedias", true);
        v.input(&config, key("down", 1));
        v.update(600);
        v.update(200);
        assert!(v.basic.list.borrow().is_scrolling());
        let spoken = tts::take_texts();
        let cursor = v.basic.list.borrow().get_selected().get_name();
        assert!(spoken.len() >= 3, "{spoken:?}");
        assert_eq!(spoken.last(), Some(&cursor));
        assert_eq!(text(&v.md.name), cursor);
        v.input(&config, key("down", 0));
        settings::set_bool("ScrollLoadMedias", false);
        tts::finish();
    }

    #[test]
    fn a_hidden_view_does_not_announce_its_cursor() {
        use crate::core::text_to_speech::test_support as tts;
        let env = setup();
        env.write("nes/gamelist.xml", GAMELIST);
        let s = add_system(&env, "nes", &["a.nes", "b.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        let mut v = view(&s);
        tts::start(None);
        let b = s.get_root_folder().get_children()[1].clone();
        // never shown: the panel follows the cursor, the reader is silent
        v.set_cursor(&b, false);
        assert_eq!(text(&v.md.name), "Beta");
        assert!(tts::take_spoken().is_empty());
        v.on_show();
        assert_eq!(tts::take_spoken(), [("Beta".to_owned(), false)]);
        // hidden again (a game launched, another view shown)
        v.on_hide();
        let a = s.get_root_folder().get_children()[0].clone();
        v.set_cursor(&a, false);
        assert_eq!(text(&v.md.name), "Alpha");
        assert!(tts::take_spoken().is_empty());
        tts::finish();
    }

    #[test]
    fn folder_preview_without_description() {
        let env = setup();
        crate::app::file_data::use_es_folder_display_for_tests();
        env.write(
            "nes/gamelist.xml",
            "<gameList><game><path>./sub/d.nes</path><name>Delta</name>\
             <image>./d.png</image></game></gameList>",
        );
        let s = add_system(&env, "nes", &["a.nes", "sub/c.nes", "sub/d.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        let mut v = view(&s);
        let sub = s.get_root_folder().get_children()[1].clone();
        assert_eq!(sub.get_type(), FileType::Folder);
        v.set_cursor(&sub, false);
        // The games of the folder, and the first image
        assert_eq!(
            text(&v.md.description),
            "This folder contains 2 games, including: \n- c\n- Delta"
        );
        // a game shows its own description again
        let a = s.get_root_folder().get_children()[0].clone();
        v.set_cursor(&a, false);
        assert_eq!(text(&v.md.description), "");
    }

    #[test]
    fn folder_clears_the_play_count_and_last_played() {
        let env = setup();
        crate::app::file_data::use_es_folder_display_for_tests();
        env.write(
            "nes/gamelist.xml",
            "<gameList><game><path>./a.nes</path><name>Alpha</name>\
             <playcount>3</playcount><lastplayed>20200102T000000</lastplayed>\
             </game></gameList>",
        );
        let s = add_system(&env, "nes", &["a.nes", "sub/c.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        let mut v = view(&s);
        let a = s.get_root_folder().get_children()[0].clone();
        let sub = s.get_root_folder().get_children()[1].clone();
        assert_eq!(sub.get_type(), FileType::Folder);
        v.set_cursor(&a, false);
        assert_eq!(text(&v.md.play_count), "3");
        assert_eq!(v.md.last_played.borrow().get_value(), "20200102T000000");
        // ES bug fixed: the folder doesn't keep Alpha's values
        v.set_cursor(&sub, false);
        assert_eq!(text(&v.md.play_count), "");
        assert_eq!(
            v.md.last_played.borrow().get_value(),
            crate::core::utils::time_util::DateTime::from_iso_string("").get_iso_string()
        );
    }

    #[test]
    fn batocera_theme_elements_and_per_game_theme() {
        let env = setup();
        env.write(
            "nes/theme.xml",
            "<theme><formatVersion>7</formatVersion><view name=\"detailed\">\
             <text name=\"md_gametime\"><pos>0.1 0.1</pos></text>\
             <text name=\"md_lbl_gametime\"><pos>0 0.1</pos></text>\
             <image name=\"md_favorite\"><pos>0.5 0.5</pos><size>0.1 0.1</size></image>\
             <image name=\"md_notfavorite\"><pos>0.5 0.5</pos><size>0.1 0.1</size></image>\
             <gameextras name=\"gameextras\"><path>./extras</path></gameextras>\
             </view></theme>",
        );
        env.write(
            "nes/extras/a.xml",
            "<theme><formatVersion>7</formatVersion><view name=\"detailed\">\
             <text name=\"pergame\" extra=\"true\"><text>Alpha!</text></text>\
             </view></theme>",
        );
        env.write(
            "nes/gamelist.xml",
            "<gameList><game><path>./a.nes</path><name>Alpha</name>\
             <favorite>true</favorite><gametime>3720</gametime></game></gameList>",
        );
        let s = add_system(&env, "nes", &["a.nes", "b.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        assert!(s.get_theme().is_batocera());
        let mut v = view(&s);
        // the elements of the theme, and nothing else
        assert_eq!(v.batocera().components().len(), 4);

        let children = s.get_root_folder().get_children().clone();
        v.set_cursor(&children[1], false);
        let extras = v.basic.simple.theme_extras.len();
        v.set_cursor(&children[0], false);
        // a.xml adds its extra for Alpha only
        assert_eq!(v.basic.simple.theme_extras.len(), extras + 1);
        let texts: Vec<String> = v
            .batocera()
            .components()
            .iter()
            .map(|c| c.borrow().get_value())
            .collect();
        assert!(texts.iter().any(|t| t == "1 h 2 mn"), "{texts:?}");
        let visible: Vec<bool> = v
            .batocera()
            .components()
            .iter()
            .map(|c| c.borrow().is_visible())
            .collect();
        // md_favorite shown, md_notfavorite hidden
        assert_eq!(visible[0..2], [true, false]);

        v.set_cursor(&children[1], false);
        assert_eq!(v.basic.simple.theme_extras.len(), extras);
        // the view's theme is kept
        assert!(Rc::ptr_eq(&v.get_theme(), &s.get_theme()));
    }

    #[test]
    fn metadata_layout() {
        let env = setup();
        let s = add_system(&env, "nes", &["a.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        let v = view(&s);
        // two columns of four labels from (1%, 62.5%)
        let pos: Vec<Vec3> =
            v.md.labels
                .iter()
                .map(|l| l.borrow().get_position())
                .collect();
        let near = |a: Vec3, b: Vec3| (a.x - b.x).abs() < 1e-3 && (a.y - b.y).abs() < 1e-3;
        assert!(near(pos[0], Vec3::new(12.8, 450.0, 0.0)), "{pos:?}");
        assert!(near(
            pos[4],
            Vec3::new(12.8 + 1280.0 * 0.48 / 2.0, 450.0, 0.0)
        ));
        let h = v.md.labels[0].borrow().get_size().y;
        assert!((pos[1].y - (450.0 + h + 7.2)).abs() < 1e-3);
        // values right of their labels, filling the column
        let l = v.md.labels[2].borrow();
        let d = v.md.developer.borrow();
        assert_eq!(d.get_position().x, l.get_position().x + l.get_size().x);
        assert!((d.get_size().x - (1280.0 * 0.24 - l.get_size().x)).abs() < 1e-3);
        // the list on the right half
        let list = v.basic.list.borrow();
        assert_eq!(list.get_position(), Vec3::new(1280.0 * 0.51, 144.0, 0.0));
        assert!(!v.thumbnail.borrow().is_visible());
        assert!(!v.marquee.borrow().is_visible());
    }

    #[test]
    fn scrolling_fades_the_panel_out_in_the_same_frame() {
        let env = setup();
        let files: Vec<String> = (0..20).map(|i| format!("g{i:02}.nes")).collect();
        let files: Vec<&str> = files.iter().map(String::as_str).collect();
        let s = add_system(&env, "nes", &files);
        crate::app::collection_system_manager::ensure_init_for_tests();
        let mut v = view(&s);
        let config = keyboard();
        v.input(&config, key("down", 1));
        assert_eq!(v.md.name.borrow().get_opacity(), 255);
        // past the first scroll tier: the list scrolls fast, the panel fades
        v.update(600);
        assert!(v.basic.list.borrow().is_scrolling());
        // the components after the list advanced their fade this frame
        assert_eq!(v.md.name.borrow().get_opacity(), 0);
        assert!(!v.fades.is_animation_playing(0));

        // released: the panel fades back in
        v.input(&config, key("down", 0));
        assert!(v.fades.is_animation_playing(0));
        assert!(!v.fades.is_animation_reversed(0));
        v.update(75);
        assert_eq!(v.md.name.borrow().get_opacity(), 127);
        v.update(75);
        assert_eq!(v.md.name.borrow().get_opacity(), 255);
    }

    #[test]
    fn hiding_stops_the_scrolling_and_shows_the_game() {
        let env = setup();
        let files: Vec<String> = (0..20).map(|i| format!("g{i:02}.nes")).collect();
        let files: Vec<&str> = files.iter().map(String::as_str).collect();
        let s = add_system(&env, "nes", &files);
        crate::app::collection_system_manager::ensure_init_for_tests();
        let mut v = view(&s);
        v.input(&keyboard(), key("down", 1));
        v.update(600);
        assert!(v.basic.list.borrow().is_scrolling());
        assert_eq!(v.md.name.borrow().get_opacity(), 0);

        // hidden while held (a launch): the release never comes
        v.on_hide();
        // ES bug fixed: the list stopped, and the panel fades the stopped
        // game in
        let list = v.basic.list.clone();
        assert_eq!(list.borrow().get_scrolling_velocity(), 0);
        let selected = list.borrow().get_selected().get_name();
        assert_eq!(text(&v.md.name), selected);
        assert!(v.fades.is_animation_playing(0));
        let cursor = list.borrow().cursor();
        v.update(2000);
        assert_eq!(list.borrow().cursor(), cursor);
        assert_eq!(v.md.name.borrow().get_opacity(), 255);
    }

    /// A theme hiding the metadata at `2 2` without placing the
    /// description (the NeoGeo theme's game lists).
    fn hidden_metadata_theme(format_version: &str) -> String {
        format!(
            "<theme>{format_version}<view name=\"detailed\">\
             <text name=\"md_lbl_rating, md_lbl_releasedate, md_lbl_developer, \
             md_lbl_publisher, md_lbl_genre, md_lbl_players, md_lbl_lastplayed, \
             md_lbl_playcount\"><pos>2 2</pos></text>\
             <text name=\"md_developer, md_publisher, md_genre, md_playcount\">\
             <pos>2 2</pos></text>\
             <text name=\"md_description\"><fontSize>0.03</fontSize></text>\
             </view></theme>"
        )
    }

    #[test]
    fn batocera_description_keeps_its_default_place() {
        let env = setup();
        env.write(
            "nes/theme.xml",
            &hidden_metadata_theme("<formatVersion>7</formatVersion>"),
        );
        env.write(
            "nes/gamelist.xml",
            "<gameList><game><path>./a.nes</path><name>Alpha</name>\
             <desc>Think like Bond, act like Bond, and experience an entirely new \
             adventure across the whole world.\nSecond paragraph.</desc></game></gameList>",
        );
        let s = add_system(&env, "nes", &["a.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        assert!(s.get_theme().is_batocera());
        let mut v = view(&s);
        let a = s.get_root_folder().get_children()[0].clone();
        v.set_cursor(&a, false);

        // Batocera's default layout (five rows from 62.5%), computed before
        // the labels were moved away: the box ends at the bottom of the
        // screen
        let line = small_font().get_height(DEFAULT_LINE_SPACING);
        let c = v.md.desc_container.borrow();
        let expected_y = 720.0 * 0.625 + 4.0 * (line + 7.2) + line + 7.2;
        assert!(
            (c.get_position().y - expected_y).abs() < 1.0,
            "{} vs {expected_y}",
            c.get_position().y
        );
        assert!((c.get_position().x - 12.8).abs() < 1e-3);
        let box_size = c.get_size();
        assert!((c.get_position().y + box_size.y - 720.0).abs() < 1e-3);

        // at most 1.8 lines tall: one line, whole, clipped by the box
        let d = v.md.description.borrow();
        let f = d.get_font().unwrap();
        assert!(box_size.y <= f.get_height(1.5) * 1.8);
        assert_eq!(d.get_size(), box_size);
        assert_eq!(d.auto_scroll(), AutoScroll::Vertical);
        let first_line = "Think like Bond, act like Bond, and experience an entirely new adventure across the whole world.";
        let cache = d.text_cache().unwrap().metrics.size;
        assert_eq!(cache, f.size_text(first_line, 1.5));
        assert!(cache.x > box_size.x);
    }

    #[test]
    fn retropie_description_follows_the_themed_labels() {
        let env = setup();
        env.write(
            "nes/theme.xml",
            &hidden_metadata_theme("<formatVersion>4</formatVersion>"),
        );
        env.write("nes/gamelist.xml", GAMELIST);
        let s = add_system(&env, "nes", &["a.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        assert!(!s.get_theme().is_batocera());
        let v = view(&s);
        // ES quirk: the values, then the description, follow the labels
        // moved off the screen
        let y = v.md.desc_container.borrow().get_position().y;
        assert!(y > 720.0, "{y}");
        assert_eq!(v.md.description.borrow().auto_scroll(), AutoScroll::None);
    }

    #[test]
    fn batocera_themes_get_their_md_video_in_the_detailed_view() {
        let env = setup();
        for f in ["a.png", "a-thumb.png"] {
            env.write(&format!("nes/{f}"), "");
        }
        env.write(
            "nes/gamelist.xml",
            "<gameList><game><path>./a.nes</path><name>Alpha</name>\
             <image>./a.png</image><thumbnail>./a-thumb.png</thumbnail></game></gameList>",
        );
        env.write(
            "nes/theme.xml",
            "<theme><formatVersion>7</formatVersion><view name=\"detailed\">\
             <video name=\"md_video\"><pos>0.1 0.2</pos><size>0.3 0.3</size>\
             <showSnapshotNoVideo>true</showSnapshotNoVideo>\
             <shader><path>:/shaders/scanlines.glsl</path></shader></video>\
             </view></theme>",
        );
        let s = add_system(&env, "nes", &["a.nes", "b.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        let mut v = view(&s);
        let video = v.video().expect("Batocera's md_video").clone();
        {
            let video = video.borrow();
            // themed with ALL ^ PATH: placed, its shader read
            assert_eq!(video.get_position().x, 128.0);
            assert_eq!(
                video.video().shader,
                crate::core::components::video_component::picture_shader::PictureShader::Scanlines
            );
            // Batocera's default delay, the game's image as the snapshot
            assert_eq!(video.video().config().start_delay, 2000);
            assert!(video.video().static_image_path.ends_with("/a.png"));
        }
        // no `md_image` next to the video: ES's image is hidden
        assert!(!v.image.borrow().is_visible());
        let children = s.get_root_folder().get_children().clone();
        v.set_cursor(&children[1], false);
        assert_eq!(video.borrow().video().video_path(), "");

        // a RetroPie theme: ES's detailed view, no video
        let env = setup();
        env.write(
            "nes/theme.xml",
            "<theme><formatVersion>4</formatVersion><view name=\"detailed\">\
             <video name=\"md_video\"><pos>0.1 0.2</pos></video></view></theme>",
        );
        let s = add_system(&env, "nes", &["a.nes"]);
        let v = view(&s);
        assert!(v.video().is_none());
        assert!(v.image.borrow().is_visible());
    }

    #[test]
    fn batocera_themes_style_the_image_and_bind_the_extras_on_show() {
        let env = setup();
        env.write(
            "nes/theme.xml",
            "<theme><formatVersion>7</formatVersion><view name=\"detailed\">\
             <image name=\"md_image\"><maxSize>0.3 0.3</maxSize>\
             <roundCorners>-0.25</roundCorners><color>FF0000FF</color></image>\
             <text name=\"label\" extra=\"true\"><text>{game:name}</text></text>\
             </view></theme>",
        );
        env.write("nes/gamelist.xml", GAMELIST);
        let s = add_system(&env, "nes", &["a.nes", "b.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        let mut v = view(&s);
        // Batocera: `ALL ^ PATH`
        let corners = v.image.borrow().get_property("roundCorners");
        assert_eq!(corners, Some(PropValue::Float(-0.25)));
        let label = |v: &DetailedGameListView| {
            let extra = v.basic.simple.theme_extras[0].borrow();
            let text = extra.as_any().downcast_ref::<TextComponent>().unwrap();
            text.text().to_owned()
        };
        // the first game without moving the cursor
        v.on_show();
        assert_eq!(label(&v), "Alpha");
        let theme = v.get_theme();
        v.set_theme(&theme);
        assert_eq!(label(&v), "Alpha");
    }

    #[test]
    fn folders_show_the_grid_of_images() {
        let env = setup();
        crate::app::file_data::use_es_folder_display_for_tests();
        let names: Vec<String> = (0..8).map(|i| format!("sub/g{i}.nes")).collect();
        let mut games = String::new();
        for i in 0..8 {
            env.write(&format!("nes/sub/g{i}.png"), "");
            games +=
                &format!("<game><path>./sub/g{i}.nes</path><image>./sub/g{i}.png</image></game>");
        }
        env.write("nes/gamelist.xml", &format!("<gameList>{games}</gameList>"));
        let mut files: Vec<&str> = names.iter().map(String::as_str).collect();
        files.push("a.nes");
        let s = add_system(&env, "nes", &files);
        crate::app::collection_system_manager::ensure_init_for_tests();
        let mut v = view(&s);
        let children = s.get_root_folder().get_children().clone();
        let sub = children
            .iter()
            .find(|c| c.get_type() == FileType::Folder)
            .unwrap()
            .clone();
        let game = children
            .iter()
            .find(|c| c.get_type() == FileType::Game)
            .unwrap()
            .clone();

        // ES's image (no video): the grid over it, the image emptied
        v.set_cursor(&game, false);
        assert!(v.folder_grid.is_none(), "made for the first folder only");
        v.set_cursor(&sub, false);
        let grid = v.folder_grid.clone().expect("the grid");
        {
            let g = grid.borrow();
            assert!(g.is_visible());
            // six of the eight images, column by column
            let shown: Vec<_> = g
                .images()
                .iter()
                .filter(|i| i.borrow().is_visible())
                .collect();
            assert_eq!(shown.len(), 6);
            let p0 = g.images()[0].borrow().get_position();
            let p1 = g.images()[1].borrow().get_position();
            let p2 = g.images()[2].borrow().get_position();
            assert_eq!(p0.x, p1.x);
            assert!(p1.y > p0.y && p2.x > p0.x && p2.y == p0.y);
        }
        assert!(!v.image.borrow().has_image());
        // a game hides it again
        v.set_cursor(&game, false);
        assert!(!grid.borrow().is_visible());
    }

    /// A system `nes` whose detailed view has a bitmap background, an
    /// SVG logo, a bitmap image extra and `md_image` (the first game's
    /// image a bitmap).
    fn system_with_images(env: &Env) -> SystemDataRef {
        env.write(
            "nes/theme.xml",
            "<theme><formatVersion>6</formatVersion><view name=\"detailed\">\
             <image name=\"background\"><path>./bg.png</path></image>\
             <image name=\"logo\"><path>./logo.svg</path></image>\
             <image name=\"bar\" extra=\"true\"><path>./bar.png</path>\
             <pos>0 0.9</pos><size>1 0.1</size></image>\
             <image name=\"md_image\"><pos>0.25 0.5</pos><maxSize>0.4 0.4</maxSize>\
             <origin>0.5 0.5</origin></image>\
             </view></theme>",
        );
        env.write(
            "nes/logo.svg",
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"90\" height=\"30\">\
             <rect width=\"90\" height=\"30\" fill=\"red\"/></svg>",
        );
        env.write("nes/gamelist.xml", GAMELIST);
        for (rel, w, h) in [("bg.png", 6u8, 4u8), ("bar.png", 3, 2), ("a.png", 5, 7)] {
            image::RgbaImage::from_fn(w.into(), h.into(), |x, y| {
                let (x, y) = (x.to_le_bytes()[0], y.to_le_bytes()[0]);
                image::Rgba([x.wrapping_mul(40), y.wrapping_mul(50), 90, 255])
            })
            .save(format!("{}/nes/{rel}", env.roms))
            .unwrap();
        }
        add_system(env, "nes", &["a.nes", "b.nes"])
    }

    /// `f` of each of the view's background, logo, `md_image` and image
    /// extras.
    fn with_images<R>(v: &DetailedGameListView, f: impl Fn(&ImageComponent) -> R) -> Vec<R> {
        let mut images = vec![
            gui_component::as_ref(&v.basic.simple.background),
            gui_component::as_ref(&v.basic.simple.header_image),
            gui_component::as_ref(&v.image),
        ];
        images.extend(v.basic.simple.theme_extras.iter().cloned());
        images
            .iter()
            .map(|c| {
                f(c.borrow()
                    .as_any()
                    .downcast_ref::<ImageComponent>()
                    .unwrap())
            })
            .collect()
    }

    /// The view's images loaded visible first: built unread; a frame at
    /// rest loads and draws what it shows, as ES's; a frame where the view
    /// is off the screen reads nothing, its updates then load them on the
    /// loader thread; once loaded the view is the same.
    #[test]
    fn images_load_visible_first() {
        let env = setup();
        settings::set_bool("AsyncImages", false);
        let s = system_with_images(&env);
        crate::app::collection_system_manager::ensure_init_for_tests();
        let deferred = |v: &DetailedGameListView| with_images(v, ImageComponent::is_deferred);
        let sizes = |v: &DetailedGameListView| with_images(v, GuiComponent::get_size);
        let pending = |v: &DetailedGameListView| {
            with_images(v, |i| i.get_texture().is_some_and(|t| t.is_load_pending())).contains(&true)
        };
        let pixels = |v: &mut DetailedGameListView, trans: &Transform| {
            v.render(trans);
            crate::core::renderer::software::rasterize(
                &crate::core::renderer::DisplayList::from_cmds(&env.rec.frame()),
                1280,
                720,
            )
        };
        let wait = std::time::Duration::from_mins(1);

        // a frame at rest: what shows is loaded first (two views built:
        // the second shares the files' textures, unread)
        let mut at_rest = view(&s);
        let mut v = view(&s);
        assert_eq!(deferred(&at_rest), [true; 4]);
        assert_eq!(deferred(&v), [true; 4]);
        assert!(
            !with_images(&at_rest, |i| i.get_texture().unwrap().is_load_pending()).contains(&false)
        );
        pixels(&mut at_rest, &Transform::IDENTITY);
        assert_eq!(deferred(&at_rest), [false; 4]);

        // off the screen (a view sliding in): not drawn, then loaded by its
        // updates
        pixels(
            &mut v,
            &Transform::from_translation(Vec3::new(0.0, 720.0, 0.0)),
        );
        assert_eq!(deferred(&v), [true; 4]);
        let start = std::time::Instant::now();
        let mut updates = 0;
        while deferred(&v).contains(&true) && start.elapsed() < wait {
            v.update(16);
            updates += 1;
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(deferred(&v), [false; 4], "timed out");
        assert_eq!(sizes(&v), sizes(&at_rest));
        // (the view loaded at once, in the same state, both settled: ES's
        // own loads of the SVG at its size and their fades done)
        for _ in 0..updates {
            at_rest.update(16);
        }
        let start = std::time::Instant::now();
        while (pending(&at_rest) || pending(&v)) && start.elapsed() < wait {
            pixels(&mut at_rest, &Transform::IDENTITY);
            pixels(&mut v, &Transform::IDENTITY);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        for _ in 0..30 {
            at_rest.update(16);
            v.update(16);
            pixels(&mut at_rest, &Transform::IDENTITY);
            pixels(&mut v, &Transform::IDENTITY);
        }
        let expected = pixels(&mut at_rest, &Transform::IDENTITY);
        let same = pixels(&mut v, &Transform::IDENTITY) == expected;
        assert!(same, "the view once loaded is the one loaded at once");
    }
}
