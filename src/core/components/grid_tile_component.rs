//! Port of `es-core/src/components/GridTileComponent.{h,cpp}`.
//!
//! A tile of [`ImageGridComponent`](super::image_grid_component): a
//! nine-patch background and an image, with a "default" and a "selected"
//! set of properties and a 250 ms zoom animation between them.
//!
//! Ownership: the selection animation writes `mSelectedZoomPercent`
//! through `this` in ES. Here the zoom lives in an `Rc<Cell<f32>>` captured
//! by the animation closure, which also raises a "resize needed" flag; the
//! tile resizes right after its animations advanced, before its children
//! update, which is where ES's `setSelectedZoom` resized.
//!
//! ES re-applies every current property to the image and the background
//! on each `update` (rebuilding the nine-patch, looking up its texture and
//! re-rasterizing the image every frame, for every tile). Here the calls
//! whose arguments did not change since they were last applied are skipped:
//! they are idempotent, so the result is the same without the per-frame
//! work and allocations.

mod batocera;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::image_component::ImageComponent;
use super::nine_patch_component::NinePatchComponent;
use crate::core::animations::LambdaAnimation;
use crate::core::gui_component::{GuiComponent, GuiComponentBase};
use crate::core::math::{self, Transform, Vec2, Vec3};
use crate::core::renderer;
use crate::core::resources::texture_resource::TextureResource;
use crate::core::theme_data::{ThemeData, ThemeElement};

/// `struct GridTileProperties`.
#[derive(Debug, Clone, PartialEq)]
pub struct GridTileProperties {
    pub size: Vec2,
    pub padding: Vec2,
    pub image_color: u32,
    pub background_image: String,
    pub background_corner_size: Vec2,
    pub background_center_color: u32,
    pub background_edge_color: u32,
}

/// `mCurrentProperties`: the interpolated properties. The background image
/// is never interpolated (it is the selected or the default one), so it is
/// not copied here: [`GridTileComponent::current_background_image`] reads
/// it from the source properties (ES copies the string on every update).
#[derive(Debug, Clone, Copy, PartialEq)]
struct CurrentProperties {
    size: Vec2,
    padding: Vec2,
    image_color: u32,
    background_corner_size: Vec2,
    background_center_color: u32,
    background_edge_color: u32,
}

impl CurrentProperties {
    fn from(p: &GridTileProperties) -> Self {
        Self {
            size: p.size,
            padding: p.padding,
            image_color: p.image_color,
            background_corner_size: p.background_corner_size,
            background_center_color: p.background_center_color,
            background_edge_color: p.background_edge_color,
        }
    }
}

/// The animation slot used for the selection zoom.
const ZOOM_ANIMATION_SLOT: usize = 3;

/// The arguments last applied to the image and the background (see the
/// module docs).
#[derive(Debug, Default)]
struct Applied {
    /// `mImage->setMaxSize(...)`.
    image_max_size: Option<Vec2>,
    /// `mBackground.setImagePath(...)`.
    background_image: String,
}

/// `class GridTileComponent`.
pub struct GridTileComponent {
    base: GuiComponentBase,

    image: Rc<RefCell<ImageComponent>>,
    background: Rc<RefCell<NinePatchComponent>>,

    default_properties: GridTileProperties,
    selected_properties: GridTileProperties,
    current_properties: CurrentProperties,

    /// `mSelectedZoomPercent`, shared with the selection animation.
    selected_zoom_percent: Rc<Cell<f32>>,
    /// Set by the selection animation when it changed the zoom: the tile
    /// must `resize()`.
    zoom_changed: Rc<Cell<bool>>,
    selected: bool,
    visible: bool,

    /// `mAnimPosition` (written, never read, like ES).
    anim_position: Rc<Cell<Vec3>>,

    applied: Applied,

    /// Batocera's sub-elements (`None` for RetroPie themes).
    bato: Option<Box<batocera::TileBatocera>>,
    /// Batocera's `mIsDefaultImage`: the image is the grid's default game
    /// or folder picture (`:/cartridge.svg`, `:/folder.svg`). Only
    /// `batocera` themes read it.
    is_default_image: bool,
}

impl Default for GridTileComponent {
    fn default() -> Self {
        Self::new()
    }
}

impl GridTileComponent {
    /// `GridTileComponent(window)`.
    pub fn new() -> Self {
        let default_properties = GridTileProperties {
            size: Self::get_default_tile_size(),
            padding: Vec2::new(16.0, 16.0),
            image_color: 0xAAAAAABB,
            background_image: ":/frame.png".to_owned(),
            background_corner_size: Vec2::new(16.0, 16.0),
            background_center_color: 0xAAAAEEFF,
            background_edge_color: 0xAAAAEEFF,
        };

        let selected_properties = GridTileProperties {
            size: default_properties.size * 1.2,
            padding: default_properties.padding,
            image_color: 0xFFFFFFFF,
            background_image: default_properties.background_image.clone(),
            background_corner_size: default_properties.background_corner_size,
            background_center_color: 0xFFFFFFFF,
            background_edge_color: 0xFFFFFFFF,
        };

        let image = Rc::new(RefCell::new(ImageComponent::new()));
        image.borrow_mut().set_origin(0.5, 0.5);
        // Degauss: a tile shows a game's artwork (the image grids are the
        // game lists'), which keeps its shape on the display
        image.borrow_mut().set_artwork(true);

        let background = Rc::new(RefCell::new(NinePatchComponent::new(":/frame.png")));
        background.borrow_mut().set_origin(0.5, 0.5);

        let mut base = GuiComponentBase::new();
        base.add_child(background.clone());
        base.add_child(image.clone());

        let mut c = Self {
            base,
            image,
            background,
            current_properties: CurrentProperties::from(&default_properties),
            default_properties,
            selected_properties,
            selected_zoom_percent: Rc::new(Cell::new(0.0)),
            zoom_changed: Rc::new(Cell::new(false)),
            // ES leaves mSelected uninitialized before `setSelected(false,
            // false)` reads it.
            selected: false,
            visible: false,
            anim_position: Rc::new(Cell::new(Vec3::ZERO)),
            applied: Applied {
                image_max_size: None,
                background_image: ":/frame.png".to_owned(),
            },
            bato: None,
            is_default_image: false,
        };

        c.update_image_draw_hint();
        c.set_selected(false, false, None, false);
        c.set_visible(true);
        c
    }

    /// `OptimizeVRAM`: the image is sized between the default and the
    /// selected tile's sizes minus their paddings (the zoom animation
    /// resizes it every frame): its texture is reduced for the largest of
    /// them from the start, so the animation never reloads it.
    fn update_image_draw_hint(&mut self) {
        let d = &self.default_properties;
        let s = &self.selected_properties;
        let (a, b) = (d.size - d.padding * 2.0, s.size - s.padding * 2.0);
        let hint = Vec2::new(a.x.max(b.x), a.y.max(b.y));
        self.image.borrow_mut().set_draw_size_hint(hint);
    }

    /// `getDefaultTileSize`: made this a static function because the
    /// ImageGridComponent need to know the default tile max size to
    /// calculate the grid dimension before it instantiate the
    /// GridTileComponents.
    pub fn get_default_tile_size() -> Vec2 {
        let screen = Vec2::new(
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );

        screen * 0.22
    }

    /// `getSelectedTileSize`.
    pub fn get_selected_tile_size(&self) -> Vec2 {
        self.default_properties.size * 1.2
    }

    /// `isSelected`.
    pub fn is_selected(&self) -> bool {
        self.selected
    }

    /// `reset` (Batocera's `resetImages` also clears the label and the
    /// marquee, and stops the video).
    pub fn reset(&mut self) {
        if self.bato.is_some() {
            self.set_label("");
            self.set_marquee("");
        }
        self.set_image("");
        self.stop_video();
    }

    /// Not in ES: the image reads its next files when first drawn, or
    /// before on the loader thread (`ImageComponent::set_deferred`).
    pub fn defer_image(&mut self) {
        self.image.borrow_mut().set_deferred();
    }

    /// `setImage(const std::string&)`.
    pub fn set_image(&mut self, path: &str) {
        // Batocera: the bundled default pictures are default images (its
        // grid's `isDefaultImage` argument is true for these paths only)
        self.is_default_image = path == ":/folder.svg" || path == ":/cartridge.svg";
        self.image.borrow_mut().set_image(path, false);
        self.invalidate_batocera();

        // Resize now to prevent flickering images when scrolling
        self.resize();
    }

    /// `setImage(const std::shared_ptr<TextureResource>&)`.
    #[cfg(test)]
    pub fn set_image_texture(&mut self, texture: Option<Rc<TextureResource>>) {
        self.image.borrow_mut().set_image_texture(texture);
        self.invalidate_batocera();

        // Resize now to prevent flickering images when scrolling
        self.resize();
    }

    /// `setSelected(selected, allowAnimation = true, pPosition = NULL,
    /// force = false)`. Batocera's `startsVideo` is always true here (its
    /// grid passes false only for mouse drags).
    pub fn set_selected(
        &mut self,
        selected: bool,
        allow_animation: bool,
        p_position: Option<Vec3>,
        force: bool,
    ) {
        if self.selected == selected && !force {
            // batocera: the selected tile (re)starts its video
            if selected {
                self.start_video();
            }
            return;
        }

        // batocera: the themed children's selection storyboards
        if self.selected != selected && self.bato.is_some() {
            self.handle_storyboard(selected);
        }

        self.selected = selected;

        // batocera: a deselected tile stops its video
        if !selected {
            self.stop_video();
        }

        if selected {
            match p_position.filter(|_| allow_animation) {
                None => {
                    self.base.cancel_animation(ZOOM_ANIMATION_SLOT);

                    self.set_selected_zoom(1.0);
                    self.anim_position.set(Vec3::ZERO);

                    // batocera
                    self.start_video();

                    self.resize();
                }
                Some(p) => {
                    self.anim_position.set(p);

                    let func = self.zoom_animation(false);

                    let zoom = self.selected_zoom_percent.clone();
                    let changed = self.zoom_changed.clone();
                    let anim_position = self.anim_position.clone();
                    // batocera: the video starts when the zoom ends
                    let start_video = self.video_start_flag();
                    self.base.cancel_animation(ZOOM_ANIMATION_SLOT);
                    self.base.set_animation(
                        Box::new(LambdaAnimation::new(func, 250)),
                        0,
                        Some(Box::new(move || {
                            set_zoom_cell(&zoom, &changed, 1.0);
                            anim_position.set(Vec3::ZERO);
                            if let Some(start) = &start_video {
                                start.set(true);
                            }
                        })),
                        false,
                        ZOOM_ANIMATION_SLOT,
                    );
                }
            }
        } else if !allow_animation {
            self.base.cancel_animation(ZOOM_ANIMATION_SLOT);
            self.set_selected_zoom(0.0);

            self.resize();
        } else {
            self.set_selected_zoom(1.0);

            let func = self.zoom_animation(true);

            let zoom = self.selected_zoom_percent.clone();
            let changed = self.zoom_changed.clone();
            self.base.cancel_animation(ZOOM_ANIMATION_SLOT);
            self.base.set_animation(
                Box::new(LambdaAnimation::new(func, 250)),
                0,
                Some(Box::new(move || set_zoom_cell(&zoom, &changed, 0.0))),
                false,
                ZOOM_ANIMATION_SLOT,
            );
        }
    }

    /// The `func` lambda of `setSelected`: a cubic ease out of the zoom,
    /// towards 1 (selecting) or 0 (`unselect`).
    fn zoom_animation(&self, unselect: bool) -> impl FnMut(f32) + 'static {
        let zoom = self.selected_zoom_percent.clone();
        let changed = self.zoom_changed.clone();
        move |t: f32| {
            let t = t - 1.0; // cubic ease out
            let pct = math::lerp(0.0, 1.0, t * t * t + 1.0);

            if unselect {
                set_zoom_cell(&zoom, &changed, (1.0 - f64::from(pct)) as f32);
            } else {
                set_zoom_cell(&zoom, &changed, pct);
            }
        }
    }

    /// `setSelectedZoom`.
    fn set_selected_zoom(&mut self, percent: f32) {
        if self.selected_zoom_percent.get() == percent {
            return;
        }

        self.selected_zoom_percent.set(percent);
        self.resize();
    }

    /// `setVisible`. ES quirk: this hides `GuiComponent::setVisible`
    /// (non-virtual) with the tile's own flag, which only the tile's
    /// `render` reads.
    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    /// The tile's own visibility flag (see [`Self::set_visible`]).
    #[cfg(test)]
    pub fn is_tile_visible(&self) -> bool {
        self.visible
    }

    /// `resize`.
    fn resize(&mut self) {
        if self.bato.is_some() {
            self.resize_batocera();
            return;
        }
        self.calc_current_properties();
        let cur = self.current_properties;

        let max_size = cur.size - cur.padding * 2.0;
        if self.applied.image_max_size != Some(max_size) {
            self.image.borrow_mut().set_max_size_v(max_size);
            self.applied.image_max_size = Some(max_size);
        }

        let mut bg = self.background.borrow_mut();
        let cs = cur.background_corner_size;
        // setCornerSize truncates to integers
        if bg.get_corner_size() != Vec2::new(cs.x as i32 as f32, cs.y as i32 as f32) {
            bg.set_corner_size_v(cs);
        }
        let fit = cur.size - bg.get_corner_size() * 2.0;
        // what fitTo(fit) sets (no position, no padding)
        let corner = bg.get_corner_size();
        let origin = bg.get_origin();
        let fit_size = fit + corner * 2.0;
        let fit_position = Vec3::new(
            0.0 + math::lerp(-corner.x, corner.x, origin.x),
            0.0 + math::lerp(-corner.y, corner.y, origin.y),
            0.0,
        );
        if bg.get_size() != fit_size || bg.get_position() != fit_position {
            bg.fit_to(fit, Vec3::ZERO, Vec2::ZERO);
        }
    }

    /// `calcCurrentProperties`.
    fn calc_current_properties(&mut self) {
        let zoom = self.selected_zoom_percent.get();
        let d = &self.default_properties;
        let s = &self.selected_properties;
        let mut cur = CurrentProperties::from(if self.selected { s } else { d });

        let zoom_percent_inverse = (1.0 - f64::from(zoom)) as f32;

        if zoom != 0.0 && zoom != 1.0 {
            if d.size != s.size {
                cur.size = d.size * zoom_percent_inverse + s.size * zoom;
            }

            if d.padding != s.padding {
                cur.padding = d.padding * zoom_percent_inverse + s.padding * zoom;
            }

            if d.image_color != s.image_color {
                cur.image_color = mix_colors(d.image_color, s.image_color, zoom);
            }

            if d.background_corner_size != s.background_corner_size {
                cur.background_corner_size = d.background_corner_size * zoom_percent_inverse
                    + s.background_corner_size * zoom;
            }

            if d.background_center_color != s.background_center_color {
                cur.background_center_color =
                    mix_colors(d.background_center_color, s.background_center_color, zoom);
            }

            if d.background_edge_color != s.background_edge_color {
                cur.background_edge_color =
                    mix_colors(d.background_edge_color, s.background_edge_color, zoom);
            }
        }

        self.current_properties = cur;
    }

    /// `mCurrentProperties.mBackgroundImage`.
    fn current_background_image(&self) -> &str {
        if self.selected {
            &self.selected_properties.background_image
        } else {
            &self.default_properties.background_image
        }
    }

    /// `getBackgroundPosition`.
    pub fn get_background_position(&self) -> Vec3 {
        self.background.borrow().get_position() + self.base.position
    }

    /// `getTexture`.
    pub fn get_texture(&self) -> Option<Rc<TextureResource>> {
        self.image.borrow().get_texture()
    }

    /// `forceSize`.
    pub fn force_size(&mut self, size: Vec2, selected_zoom: f32) {
        self.default_properties.size = size;
        self.selected_properties.size = size * selected_zoom;
        self.update_image_draw_hint();
        self.invalidate_batocera();
    }

    /// `mDefaultProperties`.
    #[cfg(test)]
    pub fn default_properties(&self) -> &GridTileProperties {
        &self.default_properties
    }

    /// `mSelectedProperties`.
    #[cfg(test)]
    pub fn selected_properties(&self) -> &GridTileProperties {
        &self.selected_properties
    }

    /// `mSelectedZoomPercent`.
    #[cfg(test)]
    pub fn selected_zoom_percent(&self) -> f32 {
        self.selected_zoom_percent.get()
    }

    /// `mImage`.
    #[cfg(test)]
    pub fn image(&self) -> &Rc<RefCell<ImageComponent>> {
        &self.image
    }

    /// `mBackground`.
    #[cfg(test)]
    pub fn background(&self) -> &Rc<RefCell<NinePatchComponent>> {
        &self.background
    }

    /// Resizes if the selection animation changed the zoom since the last
    /// call (ES's `setSelectedZoom` resizes from inside the animation);
    /// batocera: starts the video when the selection animation ended.
    fn apply_animated_zoom(&mut self) {
        if self.zoom_changed.replace(false) {
            self.resize();
        }
        if self
            .bato
            .as_ref()
            .and_then(|b| b.video.as_ref())
            .is_some_and(|v| v.start_pending.replace(false))
        {
            self.start_video();
        }
    }
}

/// `this->setSelectedZoom(percent)` from the animation closures: the zoom
/// is stored and the owner resizes (see
/// [`GridTileComponent::apply_animated_zoom`]).
fn set_zoom_cell(zoom: &Cell<f32>, changed: &Cell<bool>, percent: f32) {
    if zoom.get() == percent {
        return;
    }

    zoom.set(percent);
    changed.set(true);
}

/// `applyThemeToProperties`.
fn apply_theme_to_properties(elem: &ThemeElement, properties: &mut GridTileProperties) {
    let screen = Vec2::new(
        renderer::get_screen_width() as f32,
        renderer::get_screen_height() as f32,
    );

    if elem.has("size") {
        properties.size = elem.get_vec2("size") * screen;
    }

    if elem.has("padding") {
        properties.padding = elem.get_vec2("padding") * screen;

        // hack to fix broken themes now that this uses percentage rather than pixels
        if properties.padding.x > screen.x {
            properties.padding = properties.padding / screen;
        }
    }

    if elem.has("imageColor") {
        properties.image_color = elem.get_uint("imageColor");
    }

    if elem.has("backgroundImage") {
        properties.background_image = elem.get_string("backgroundImage").to_owned();
    }

    if elem.has("backgroundCornerSize") {
        properties.background_corner_size = elem.get_vec2("backgroundCornerSize") * screen;

        // hack to fix broken themes now that this uses percentage rather than pixels
        if properties.background_corner_size.x > screen.x {
            properties.background_corner_size = properties.background_corner_size / screen;
        }
    }

    if elem.has("backgroundColor") {
        properties.background_center_color = elem.get_uint("backgroundColor");
        properties.background_edge_color = elem.get_uint("backgroundColor");
    }

    if elem.has("backgroundCenterColor") {
        properties.background_center_color = elem.get_uint("backgroundCenterColor");
    }

    if elem.has("backgroundEdgeColor") {
        properties.background_edge_color = elem.get_uint("backgroundEdgeColor");
    }
}

/// `mixColors`: mixes each byte of the two colors (computed in double,
/// truncated).
pub fn mix_colors(first: u32, second: u32, percent: f32) -> u32 {
    let alpha0 = ((first >> 24) & 0xFF) as u8;
    let blue0 = ((first >> 16) & 0xFF) as u8;
    let green0 = ((first >> 8) & 0xFF) as u8;
    let red0 = (first & 0xFF) as u8;

    let alpha1 = ((second >> 24) & 0xFF) as u8;
    let blue1 = ((second >> 16) & 0xFF) as u8;
    let green1 = ((second >> 8) & 0xFF) as u8;
    let red1 = (second & 0xFF) as u8;

    let p = f64::from(percent);
    let mix = |a: u8, b: u8| (f64::from(a) * (1.0 - p) + f64::from(b) * p) as u8;
    let alpha = mix(alpha0, alpha1);
    let blue = mix(blue0, blue1);
    let green = mix(green0, green1);
    let red = mix(red0, red1);

    (u32::from(alpha) << 24) | (u32::from(blue) << 16) | (u32::from(green) << 8) | u32::from(red)
}

impl GuiComponent for GridTileComponent {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    /// ES quirk: the transform is `getTransform() * parentTrans` (reversed)
    /// and only the tile's own visibility flag is checked.
    fn render(&mut self, parent_trans: &Transform) {
        if self.bato.is_some() {
            self.render_batocera(parent_trans);
            return;
        }
        let trans = self.get_transform() * *parent_trans;

        if self.visible {
            self.base.render_children(&trans);
        }
    }

    /// Update all the tile properties to the new status (selected or
    /// default).
    fn update(&mut self, delta_time: i32) {
        // GuiComponent::update
        self.base.update_self(delta_time);
        self.apply_animated_zoom();
        self.base.update_children(delta_time);

        if self.bato.is_some() {
            self.update_batocera(delta_time);
            return;
        }

        self.calc_current_properties();
        let cur = self.current_properties;

        if self.applied.background_image != self.current_background_image() {
            let path = if self.selected {
                &self.selected_properties.background_image
            } else {
                &self.default_properties.background_image
            };
            self.background.borrow_mut().set_image_path(path);
            self.applied.background_image.clear();
            self.applied.background_image.push_str(path);
        }

        self.image.borrow_mut().set_color_shift(cur.image_color);
        {
            let mut bg = self.background.borrow_mut();
            bg.set_center_color(cur.background_center_color);
            bg.set_edge_color(cur.background_edge_color);
        }

        self.resize();
    }

    /// ES quirk: `element` and `properties` are ignored; the "default" and
    /// "selected" gridtile elements of `view` are read.
    fn apply_theme(&mut self, theme: &Rc<ThemeData>, view: &str, _element: &str, _properties: u32) {
        // Apply theme to the default gridtile
        if let Some(elem) = theme.get_element(view, "default", "gridtile") {
            apply_theme_to_properties(elem, &mut self.default_properties);
        }

        // Apply theme to the selected gridtile
        // NOTE that some of the default gridtile properties influence on the selected gridtile properties
        // See THEMES.md for more informations
        let elem = theme.get_element(view, "selected", "gridtile");

        self.selected_properties.size = self.get_selected_tile_size();
        self.selected_properties.padding = self.default_properties.padding;
        self.selected_properties
            .background_image
            .clone_from(&self.default_properties.background_image);
        self.selected_properties.background_corner_size =
            self.default_properties.background_corner_size;

        if let Some(elem) = elem {
            apply_theme_to_properties(elem, &mut self.selected_properties);
        }
        self.update_image_draw_hint();

        // batocera: the `gridtile.*` sub-elements
        if theme.is_batocera() {
            self.apply_batocera_theme(theme, view);
        }
    }

    fn on_show(&mut self) {
        self.base.show_children();
        self.on_show_batocera();
    }

    fn on_hide(&mut self) {
        self.base.hide_children();
        self.on_hide_batocera();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::components::test_util::{self, Recorder};
    use crate::core::settings;
    use crate::core::theme_data::theme_flags;

    fn tile() -> GridTileComponent {
        test_util::screen();
        GridTileComponent::new()
    }

    #[test]
    fn defaults_follow_the_screen() {
        let _lock = crate::core::test_lock::lock();
        let t = tile();
        assert_eq!(
            GridTileComponent::get_default_tile_size(),
            Vec2::new(1280.0, 720.0) * 0.22
        );
        let d = t.default_properties();
        assert_eq!(d.size, Vec2::new(1280.0 * 0.22, 720.0 * 0.22));
        assert_eq!(d.padding, Vec2::new(16.0, 16.0));
        assert_eq!(d.image_color, 0xAAAAAABB);
        assert_eq!(d.background_center_color, 0xAAAAEEFF);
        let s = t.selected_properties();
        assert_eq!(s.size, d.size * 1.2);
        assert_eq!(s.image_color, 0xFFFFFFFF);
        assert_eq!(s.background_image, ":/frame.png");
        assert!(!t.is_selected());
        assert!(t.is_tile_visible());
        assert_eq!(t.selected_zoom_percent(), 0.0);
    }

    #[test]
    fn mix_colors_interpolates_each_byte() {
        assert_eq!(mix_colors(0x00000000, 0xFFFFFFFF, 0.5), 0x7F7F7F7F);
        assert_eq!(mix_colors(0x10203040, 0x10203040, 0.3), 0x10203040);
        assert_eq!(mix_colors(0xAAAAAABB, 0xFFFFFFFF, 0.0), 0xAAAAAABB);
        assert_eq!(mix_colors(0xAAAAAABB, 0xFFFFFFFF, 1.0), 0xFFFFFFFF);
        // 0xAA * 0.75 + 0xFF * 0.25 = 191.25
        assert_eq!(mix_colors(0xAA000000, 0xFF000000, 0.25), 0xBF000000);
    }

    #[test]
    fn selecting_without_animation_zooms_at_once() {
        let _lock = crate::core::test_lock::lock();
        let mut t = tile();
        t.set_image(":/cartridge.svg");
        let d = t.default_properties().clone();
        // the background wraps the default size
        assert_eq!(t.background().borrow().get_size(), d.size);
        // the image fits inside the padding
        assert_eq!(t.image().borrow().target_size(), d.size - d.padding * 2.0);

        t.set_selected(true, false, None, false);
        assert!(t.is_selected());
        assert_eq!(t.selected_zoom_percent(), 1.0);
        let s = t.selected_properties().clone();
        assert_eq!(t.background().borrow().get_size(), s.size);
        t.update(16);
        assert_eq!(t.image().borrow().vertices()[0].col, 0xFFFFFFFF);

        // already selected: nothing happens unless forced
        t.set_selected(true, true, Some(Vec3::new(1.0, 2.0, 0.0)), false);
        assert!(!t.base().is_animation_playing(ZOOM_ANIMATION_SLOT));

        t.set_selected(false, false, None, false);
        assert_eq!(t.selected_zoom_percent(), 0.0);
        assert_eq!(t.background().borrow().get_size(), d.size);
        t.update(16);
        assert_eq!(t.image().borrow().vertices()[0].col, 0xAAAAAABB);
    }

    #[test]
    fn selection_animates_with_a_cubic_ease_out() {
        let _lock = crate::core::test_lock::lock();
        let mut t = tile();
        t.set_image(":/cartridge.svg");
        let d = t.default_properties().clone();
        let s = t.selected_properties().clone();

        // without a previous position, selection is immediate
        t.set_selected(true, true, None, false);
        assert_eq!(t.selected_zoom_percent(), 1.0);
        t.set_selected(false, false, None, false);

        t.set_selected(true, true, Some(Vec3::new(10.0, 20.0, 0.0)), false);
        assert!(t.base().is_animation_playing(ZOOM_ANIMATION_SLOT));
        assert_eq!(t.anim_position.get(), Vec3::new(10.0, 20.0, 0.0));
        assert_eq!(t.selected_zoom_percent(), 0.0);
        t.update(125);
        // t = 0.5 - 1 => -0.125 + 1
        assert_eq!(t.selected_zoom_percent(), 0.875);
        let size = d.size * (1.0 - 0.875f64) as f32 + s.size * 0.875;
        assert_eq!(t.background().borrow().get_size(), size);
        assert_eq!(
            t.image().borrow().vertices()[0].col & 0xFF,
            // alpha of mix(0xAAAAAABB, 0xFFFFFFFF, 0.875)
            mix_colors(0xAAAAAABB, 0xFFFFFFFF, 0.875) & 0xFF
        );
        t.update(125);
        assert_eq!(t.selected_zoom_percent(), 1.0);
        assert!(!t.base().is_animation_playing(ZOOM_ANIMATION_SLOT));
        assert_eq!(t.anim_position.get(), Vec3::ZERO);
        assert_eq!(t.background().borrow().get_size(), s.size);

        // unselecting animates back from 1 to 0
        t.set_selected(false, true, None, false);
        assert_eq!(t.selected_zoom_percent(), 1.0);
        t.update(125);
        assert_eq!(t.selected_zoom_percent(), 0.125);
        // while unselected the default properties are the base
        t.update(200);
        assert_eq!(t.selected_zoom_percent(), 0.0);
        assert_eq!(t.background().borrow().get_size(), d.size);

        // a non-animated change cancels the animation (no callback)
        t.set_selected(true, true, Some(Vec3::new(1.0, 1.0, 0.0)), false);
        t.update(100);
        t.set_selected(false, false, None, false);
        assert!(!t.base().is_animation_playing(ZOOM_ANIMATION_SLOT));
        assert_eq!(t.selected_zoom_percent(), 0.0);
        t.update(500);
        assert_eq!(t.selected_zoom_percent(), 0.0);
    }

    #[test]
    fn theme_sets_default_and_selected_properties() {
        let _lock = crate::core::test_lock::lock();
        let mut t = tile();
        let theme = test_util::theme(
            r#"<view name="grid">
                <gridtile name="default">
                    <size>0.1 0.2</size>
                    <padding>0.01 0.02</padding>
                    <imageColor>11223344</imageColor>
                    <backgroundImage>:/button.png</backgroundImage>
                    <backgroundCornerSize>0.005 0.01</backgroundCornerSize>
                    <backgroundColor>55667788</backgroundColor>
                    <backgroundEdgeColor>99AABBCC</backgroundEdgeColor>
                </gridtile>
                <gridtile name="selected">
                    <imageColor>FFFFFF80</imageColor>
                    <backgroundCenterColor>01020304</backgroundCenterColor>
                </gridtile>
            </view>"#,
        );
        t.apply_theme(&theme, "grid", "gridtile", theme_flags::ALL);
        let d = t.default_properties().clone();
        let screen = Vec2::new(1280.0, 720.0);
        assert_eq!(d.size, Vec2::new(0.1, 0.2) * screen);
        assert_eq!(d.padding, Vec2::new(0.01, 0.02) * screen);
        assert_eq!(d.image_color, 0x11223344);
        assert_eq!(d.background_image, ":/button.png");
        assert_eq!(d.background_corner_size, Vec2::new(0.005, 0.01) * screen);
        assert_eq!(d.background_center_color, 0x55667788);
        assert_eq!(d.background_edge_color, 0x99AABBCC);
        let s = t.selected_properties().clone();
        // size, padding, background image and corner size follow the default
        assert_eq!(s.size, d.size * 1.2);
        assert_eq!(s.padding, d.padding);
        assert_eq!(s.background_image, ":/button.png");
        assert_eq!(s.background_corner_size, d.background_corner_size);
        // colors keep their own defaults unless themed
        assert_eq!(s.image_color, 0xFFFFFF80);
        assert_eq!(s.background_center_color, 0x01020304);
        assert_eq!(s.background_edge_color, 0xFFFFFFFF);

        // the background follows the theme on the next update
        t.update(16);
        let bg = t.background().borrow();
        assert_eq!(bg.get_corner_size(), Vec2::new(6.0, 7.0));
        assert_eq!(bg.get_size(), d.size);
        assert_eq!(bg.vertices().unwrap()[0].col, 0x99AABBCC);
    }

    #[test]
    fn theme_pixel_paddings_are_fixed_up() {
        let _lock = crate::core::test_lock::lock();
        let mut t = tile();
        let theme = test_util::theme(
            r#"<view name="grid">
                <gridtile name="default">
                    <padding>2 3</padding>
                </gridtile>
            </view>"#,
        );
        t.apply_theme(&theme, "grid", "gridtile", theme_flags::ALL);
        // 2 * 1280 > 1280: divided back
        assert_eq!(t.default_properties().padding, Vec2::new(2.0, 3.0));
    }

    #[test]
    fn force_size_and_background_position() {
        let _lock = crate::core::test_lock::lock();
        let mut t = tile();
        t.force_size(Vec2::new(100.0, 50.0), 1.5);
        assert_eq!(t.default_properties().size, Vec2::new(100.0, 50.0));
        assert_eq!(t.selected_properties().size, Vec2::new(150.0, 75.0));
        t.set_position(200.0, 100.0, 0.0);
        t.update(0);
        // the background is centered (origin 0.5): fitTo puts it at 0
        assert_eq!(t.get_background_position(), Vec3::new(200.0, 100.0, 0.0));
        assert_eq!(t.background().borrow().get_size(), Vec2::new(100.0, 50.0));
    }

    #[test]
    fn render_uses_the_tile_visibility() {
        let _lock = crate::core::test_lock::lock();
        let rec = Recorder::install(1280, 720);
        let mut t = tile();
        t.set_image(":/cartridge.svg");
        t.update(0);
        t.set_position(300.0, 200.0, 0.0);
        t.render(&Transform::IDENTITY);
        let cmds = rec.frame();
        // background then image, centered on the position
        assert_eq!(cmds.len(), 2);
        let d = t.default_properties().size;
        let x0 = cmds[0]
            .verts
            .iter()
            .map(|v| v.pos.x)
            .fold(f32::MAX, f32::min);
        assert_eq!(x0, (300.0 - d.x / 2.0).round());

        t.set_visible(false);
        t.render(&Transform::IDENTITY);
        assert!(rec.frame().is_empty());
        // the base flag is not what the tile reads
        assert!(t.is_visible());
    }

    #[test]
    fn reset_and_texture() {
        let _lock = crate::core::test_lock::lock();
        let mut t = tile();
        assert!(t.get_texture().is_none());
        t.set_image(":/cartridge.svg");
        let tex = t.get_texture().unwrap();
        t.reset();
        assert!(t.get_texture().is_none());
        t.set_image_texture(Some(tex.clone()));
        assert!(Rc::ptr_eq(&t.get_texture().unwrap(), &tex));
    }

    #[test]
    fn optimize_vram_keeps_the_zoom_animation_s_pixels() {
        let _lock = crate::core::test_lock::lock();
        let saved = (
            settings::get_bool("OptimizeVRAM"),
            settings::get_string("Renderer"),
        );
        settings::set_string("Renderer", "software");
        let rec = Recorder::install(1280, 720);
        let dir = tempfile::tempdir().unwrap();
        // real scraped media: 640x480 shown in a 250x126 tile
        let png = |name: &str| {
            let img = image::RgbaImage::from_fn(640, 480, |x, y| {
                let n = x.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(40_503);
                image::Rgba([n as u8, (n >> 11) as u8, (x ^ y) as u8, 255])
            });
            let path = dir.path().join(name);
            img.save(&path).unwrap();
            path.to_str().unwrap().to_owned()
        };
        let (on, off) = (png("on.png"), png("off.png"));
        let tile_at = |path: &str| {
            let mut t = tile();
            t.set_position(640.0, 360.0, 0.0);
            t.set_image(path);
            t
        };
        settings::set_bool("OptimizeVRAM", false);
        let mut whole = tile_at(&off);
        settings::set_bool("OptimizeVRAM", true);
        let mut reduced = tile_at(&on);
        let texture = reduced.get_texture().unwrap();
        // the selected image is 306x158 at most: 480 / 159 = 3.0, one step
        assert_eq!(texture.reduction(), 1);
        let frame = |t: &mut GridTileComponent| {
            t.render(&Transform::IDENTITY);
            crate::core::renderer::software::rasterize(
                &crate::core::renderer::DisplayList::from_cmds(&rec.frame()),
                1280,
                720,
            )
        };
        assert!(frame(&mut reduced) == frame(&mut whole));
        let from = Some(Vec3::new(10.0, 20.0, 0.0));
        for t in [&mut whole, &mut reduced] {
            t.set_selected(true, true, from, false);
        }
        for step in 0..20 {
            for t in [&mut whole, &mut reduced] {
                t.update(16);
            }
            assert!(frame(&mut reduced) == frame(&mut whole), "step {step}");
        }
        for t in [&mut whole, &mut reduced] {
            t.set_selected(false, true, None, false);
        }
        for step in 0..20 {
            for t in [&mut whole, &mut reduced] {
                t.update(16);
            }
            assert!(frame(&mut reduced) == frame(&mut whole), "step {step}");
        }
        // never reloaded
        assert_eq!(texture.reduction(), 1);
        settings::set_bool("OptimizeVRAM", saved.0);
        settings::set_string("Renderer", &saved.1);
    }

    fn png_file(dir: &std::path::Path, name: &str, w: u32, h: u32) -> String {
        let path = dir.join(name);
        image::RgbaImage::from_pixel(w, h, image::Rgba([10, 20, 30, 255]))
            .save(&path)
            .unwrap();
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn retropie_tiles_have_no_batocera_state() {
        let _lock = crate::core::test_lock::lock();
        let mut t = tile();
        let theme = test_util::theme(
            r#"<view name="grid"><gridtile name="default"><size>0.1 0.2</size></gridtile></view>"#,
        );
        t.apply_theme(&theme, "grid", "gridtile", theme_flags::ALL);
        assert!(!t.is_batocera());
        assert!(t.label().is_none());
        assert!(!t.image().borrow().has_batocera_properties());
    }

    /// Carbon's grid (`views/grid.xml`, `views/tiles.xml`): label,
    /// favorite flag, selection framing the image, the selected
    /// background's color pulse.
    #[test]
    fn batocera_sub_elements_lay_the_tile_out() {
        let _lock = crate::core::test_lock::lock();
        let _rec = Recorder::install(1280, 720);
        let dir = tempfile::tempdir().unwrap();
        let fav = png_file(dir.path(), "fav.png", 8, 8);
        let game = png_file(dir.path(), "game.png", 100, 50);
        let theme = test_util::theme_batocera(&format!(
            r#"<view name="grid">
                <gridtile name="default">
                    <size>0.25 0.25</size>
                    <padding>5 5</padding>
                    <selectionMode>image</selectionMode>
                    <imageColor>FFFFFFB0</imageColor>
                </gridtile>
                <gridtile name="selected"><imageColor>FFFFFFFF</imageColor></gridtile>
                <text name="gridtile">
                    <color>FFFFFF80</color>
                    <size>1 0.24</size>
                </text>
                <text name="gridtile:selected"><color>FFFFFFFF</color></text>
                <image name="gridtile.favorite">
                    <path>{fav}</path>
                    <pos>0.9 0.1</pos>
                    <maxSize>0.1 0.1</maxSize>
                </image>
                <ninepatch name="gridtile.background:selected">
                    <animateColor>EFEF60B0</animateColor>
                    <animateColorTime>750</animateColorTime>
                </ninepatch>
            </view>"#
        ));
        let mut t = tile();
        t.apply_theme(&theme, "grid", "gridtile", theme_flags::ALL);
        assert!(t.is_batocera());
        t.set_image(&game);
        t.set_label("Sonic");
        t.set_favorite(true);
        t.update(16);

        let size = Vec2::new(320.0, 180.0);
        assert_eq!(t.get_size(), size);
        // the label takes the bottom 24 % of the tile (truncated)
        let label = t.label().unwrap();
        assert_eq!(label.text(), "Sonic");
        assert!(label.is_visible());
        let label_h = (180.0f32 * 0.24) as i32 as f32;
        assert_eq!(label.get_position(), Vec3::new(0.0, 180.0 - label_h, 0.0));
        assert_eq!(label.get_size(), Vec2::new(320.0, label_h));
        // the image fits the area above it, inside the padding
        let area = Vec2::new(320.0 - 10.0, 180.0 - 5.0 - label_h);
        let img = t.image().borrow();
        assert_eq!(
            img.get_position(),
            Vec3::new(5.0 + area.x / 2.0, 5.0 + area.y / 2.0, 0.0)
        );
        let img_size = img.get_size();
        assert!(img_size.y <= area.y && img_size.x <= area.x);
        drop(img);
        // the favorite flag is placed in the image's box
        assert!(t.favorite().unwrap().is_visible());
        // selectionMode image: the background frames the image
        let bg_size = t.background().borrow().get_size();
        assert_eq!(bg_size, img_size + Vec2::new(10.0, 10.0));

        // selected: the label's color and the background's pulse
        t.set_selected(true, false, None, false);
        t.update(16);
        assert_eq!(t.get_size(), size * 1.2);
        assert_eq!(t.label().unwrap().get_size().x, 384.0);
        // Batocera bug fixed: without `singleLineScroll` the selected label
        // does not scroll (Batocera's `autoScroll` is left uninitialized:
        // carbon's selected label scrolled on one line on a cabinet), it
        // wraps like the others
        assert_eq!(
            t.label().unwrap().auto_scroll(),
            crate::core::components::text_component::AutoScroll::None
        );
        let bg = t.background().borrow();
        // the pulse starts at `animateColor`
        assert_eq!(bg.vertices().unwrap()[0].col, 0xEFEF60B0);
    }

    #[test]
    fn batocera_tile_children_play_selection_storyboards() {
        let _lock = crate::core::test_lock::lock();
        let _rec = Recorder::install(1280, 720);
        crate::core::components::register_theme_extras();
        let theme = test_util::theme_batocera(
            r#"<view name="grid">
                <gridtile name="default">
                    <rectangle name="glow">
                        <color>FFFFFFFF</color>
                        <storyboard event="activate">
                            <animation property="opacity" from="0" to="1" duration="100"/>
                        </storyboard>
                    </rectangle>
                </gridtile>
            </view>"#,
        );
        let mut t = tile();
        t.apply_theme(&theme, "grid", "gridtile", theme_flags::ALL);
        t.on_show();
        t.set_selected(true, false, None, false);
        t.update(50);
        let extras = &t.bato.as_ref().unwrap().extras;
        assert_eq!(extras.len(), 1);
        let opacity = extras[0].borrow().get_opacity();
        assert!(opacity > 100 && opacity < 160, "{opacity}");
    }

    #[test]
    fn item_templates_leave_the_tiles_alone() {
        let _lock = crate::core::test_lock::lock();
        let theme = test_util::theme_batocera(
            r#"<view name="grid">
                <imagegrid name="gamegrid"><itemTemplate><text name="t"/></itemTemplate></imagegrid>
                <text name="gridtile"><color>FFFFFF80</color></text>
            </view>"#,
        );
        let mut t = tile();
        t.apply_theme(&theme, "grid", "gridtile", theme_flags::ALL);
        assert!(!t.is_batocera());
    }

    /// Batocera's per-tile video (`showVideoAtDelay` on the grid): only the
    /// selected tile creates a player and plays its video, after the
    /// grid's delay; the `:videoplaying` variants are mixed in while it
    /// fades in.
    #[test]
    fn batocera_selected_tile_plays_its_video() {
        use crate::core::components::video_component::VideoEffect;
        let _env = crate::core::components::video_component::tests::TestEnv::new();
        // the playback logic, whatever player the build has
        let _starts = crate::core::video::NullPlayerStarts::new();
        let rec = Recorder::install(1280, 720);
        let dir = tempfile::tempdir().unwrap();
        let game = png_file(dir.path(), "game.png", 100, 50);
        let theme = test_util::theme_batocera(
            r#"<view name="grid">
                <imagegrid name="gamegrid"><showVideoAtDelay>500</showVideoAtDelay></imagegrid>
                <gridtile name="default">
                    <size>0.25 0.25</size>
                    <padding>5 5</padding>
                    <imageSizeMode>minSize</imageSizeMode>
                </gridtile>
                <text name="gridtile"><color>FFFFFF80</color><size>1 0.24</size></text>
                <text name="gridtile:selected"><color>FFFFFFC0</color></text>
                <text name="gridtile:videoplaying"><color>00000040</color></text>
                <video name="gridtile.video"><delay>2</delay></video>
            </view>"#,
        );
        let mut t = tile();
        t.apply_theme(&theme, "grid", "gridtile", theme_flags::ALL);
        assert!(t.has_video());
        t.set_image(&game);
        t.set_label("Sonic");
        t.on_show();
        t.set_video("/roms/sonic.mp4", Some(500));
        t.update(16);
        // not selected: no player
        assert!(t.video().is_none());

        // selected: a player for the selected tile, its path, the grid's
        // delay, Batocera's `size` effect; covering the selected tile
        t.set_selected(true, false, None, false);
        let v = t.video().expect("a player").clone();
        {
            let v = v.borrow();
            assert!(v.video().video_path().ends_with("sonic.mp4"));
            assert_eq!(v.video().config().start_delay, 500);
            assert_eq!(v.video().effect(), VideoEffect::Size);
            assert!(v.video().target_is_min);
            assert_eq!(v.get_z_index(), 11.0);
        }
        t.update(16);
        assert_eq!(t.label().unwrap().get_color(), 0xFFFFFFC0);

        // playing, half faded in: the label's color mixed towards its
        // `:videoplaying` one (cubic ease in)
        v.borrow_mut().v.is_playing = true;
        v.borrow_mut().v.fade_in = 0.5;
        t.update(0);
        let pc = 1.0 - 0.5f64.powi(3);
        let alpha = (f64::from(0xC0u8) * (1.0 - pc) + f64::from(0x40u8) * pc) as u32;
        assert_eq!(t.label().unwrap().get_color() & 0xFF, alpha);
        // faded in: the `:videoplaying` properties; the video covers the
        // image, which isn't drawn
        v.borrow_mut().v.fade_in = 1.0;
        t.update(0);
        assert_eq!(t.label().unwrap().get_color(), 0x00000040);
        let _ = rec.frame();
        t.render(&Transform::IDENTITY);
        let with_video = rec.frame().len();
        v.borrow_mut().v.is_playing = false;
        t.update(0);
        t.render(&Transform::IDENTITY);
        assert_eq!(
            rec.frame().len(),
            with_video + 1,
            "the image is drawn again"
        );

        // deselected: the video stops, the tile keeps its player
        t.set_selected(false, false, None, false);
        assert!(v.borrow().video().video_path().is_empty());
        assert!(t.video().is_some());

        // a grid without the property: no video
        let plain =
            test_util::theme_batocera(r#"<view name="grid"><imagegrid name="gamegrid"/></view>"#);
        let mut t = tile();
        t.apply_theme(&plain, "grid", "gridtile", theme_flags::ALL);
        assert!(!t.has_video());
        t.set_video("/roms/sonic.mp4", Some(500));
        t.set_selected(true, false, None, false);
        assert!(t.video().is_none());
    }
}
