//! Port of `es-core/src/components/ImageComponent.{h,cpp}`.
//!
//! Vertices and texture coordinates are computed exactly like ES: textures
//! are stored bottom-up (FreeImage order), so the top edge of the quad
//! samples `v = 1` (`py` for tiled textures) and the bottom edge `v = 0`.
//! They are rebuilt only when ES rebuilds them (size, crop, flip, texture
//! or color change), never per frame.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::Instant;

use crate::core::gui_component::{
    self, ComponentRef, GuiComponent, GuiComponentBase, apply_theme_base,
};
use crate::core::help_prompt::HelpPrompt;
use crate::core::math::{self, Transform, Vec2, Vec2i};
use crate::core::renderer::{self, Vertex};
use crate::core::resources::texture_resource::TextureResource;
use crate::core::settings;
use crate::core::theme_data::{self, ThemeData, theme_flags};

/// `SDL_GetTicks`: milliseconds since the first call (only used in debug
/// logs).
fn get_ticks() -> u32 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u32
}

/// `Math::min` (`a < b ? a : b`).
fn min(a: f32, b: f32) -> f32 {
    if a < b { a } else { b }
}

/// `Math::max` (`a > b ? a : b`).
fn max(a: f32, b: f32) -> f32 {
    if a > b { a } else { b }
}

/// `Renderer::convertColor`: the renderer takes ES colors (`0xRRGGBBAA`)
/// and each backend converts, so this is the identity.
fn convert_color(color: u32) -> u32 {
    color
}

/// `class ImageComponent`.
pub struct ImageComponent {
    base: GuiComponentBase,

    target_size: Vec2,

    flip_x: bool,
    flip_y: bool,
    target_is_max: bool,
    target_is_min: bool,

    vertices: [Vertex; 4],

    color_shift: u32,
    color_shift_end: u32,
    color_gradient_horizontal: bool,

    default_path: String,
    texture_path: String,

    texture: Option<Rc<TextureResource>>,
    fade_opacity: u8,
    fading: bool,
    force_load: bool,
    dynamic: bool,
    rotate_by_target_size: bool,
    async_pending: bool,
    async_start_time: u32,

    top_left_crop: Vec2,
    bottom_right_crop: Vec2,
}

impl Default for ImageComponent {
    fn default() -> Self {
        Self::new()
    }
}

impl ImageComponent {
    /// `ImageComponent(window)`: `forceLoad = false`, `dynamic = true`.
    pub fn new() -> Self {
        Self::new_ex(false, true)
    }

    /// `ImageComponent(window, forceLoad, dynamic)`.
    pub fn new_ex(force_load: bool, dynamic: bool) -> Self {
        let mut c = Self {
            base: GuiComponentBase::new(),
            target_size: Vec2::new(0.0, 0.0),
            flip_x: false,
            flip_y: false,
            target_is_max: false,
            target_is_min: false,
            vertices: [Vertex::default(); 4],
            color_shift: 0xFFFFFFFF,
            color_shift_end: 0xFFFFFFFF,
            color_gradient_horizontal: true,
            default_path: String::new(),
            texture_path: String::new(),
            texture: None,
            fade_opacity: 0,
            fading: false,
            force_load,
            dynamic,
            rotate_by_target_size: false,
            async_pending: false,
            async_start_time: 0,
            top_left_crop: Vec2::new(0.0, 0.0),
            bottom_right_crop: Vec2::new(1.0, 1.0),
        };
        c.update_colors();
        c
    }

    /// `getTextureSize`: the size of the current texture, or (0, 0) if none
    /// is loaded. May be different than drawn size (use `get_size` for
    /// that).
    pub fn get_texture_size(&self) -> Vec2i {
        match &self.texture {
            Some(texture) => texture.get_size(),
            None => Vec2i::new(0, 0),
        }
    }

    /// `resize`: calculates the correct `mSize` from our resizing
    /// information (set by `set_resize` / `set_max_size`). Used internally
    /// whenever the resizing parameters or texture change.
    fn resize(&mut self) {
        let Some(texture) = self.texture.clone() else {
            return;
        };

        let texture_size = texture.get_source_image_size();
        if texture_size == Vec2::ZERO {
            return;
        }

        let mut size;
        if texture.is_tiled() {
            size = self.target_size;
        } else {
            // SVG rasterization is determined by height (see SVGResource.cpp), and rasterization is done in terms of pixels
            // if rounding is off enough in the rasterization step (for images with extreme aspect ratios), it can cause cutoff when the aspect ratio breaks
            // so, we always make sure the resultant height is an integer to make sure cutoff doesn't happen, and scale width from that
            // (you'll see this scattered throughout the function)
            // this is probably not the best way, so if you're familiar with this problem and have a better solution, please make a pull request!

            if self.target_is_max {
                size = texture_size;

                let resize_scale =
                    Vec2::new(self.target_size.x / size.x, self.target_size.y / size.y);

                if resize_scale.x < resize_scale.y {
                    size.x *= resize_scale.x; // this will be mTargetSize.x(). We can't exceed it, nor be lower than it.
                    // we need to make sure we're not creating an image larger than max size
                    size.y *= resize_scale.x;
                    size.y = min(math::round(size.y), self.target_size.y);
                } else {
                    size.y = math::round(size.y * resize_scale.y); // this will be mTargetSize.y(). We can't exceed it.

                    // for SVG rasterization, always calculate width from rounded height (see comment above)
                    // we need to make sure we're not creating an image larger than max size
                    size.x = min(
                        (size.y / texture_size.y) * texture_size.x,
                        self.target_size.x,
                    );
                }
            } else if self.target_is_min {
                size = texture_size;

                let resize_scale =
                    Vec2::new(self.target_size.x / size.x, self.target_size.y / size.y);

                if resize_scale.x > resize_scale.y {
                    size.x *= resize_scale.x;
                    size.y *= resize_scale.x;

                    let crop_percent = (size.y - self.target_size.y) / (size.y * 2.0);
                    self.crop(0.0, crop_percent, 0.0, crop_percent);
                } else {
                    size.x *= resize_scale.y;
                    size.y *= resize_scale.y;

                    let crop_percent = (size.x - self.target_size.x) / (size.x * 2.0);
                    self.crop(crop_percent, 0.0, crop_percent, 0.0);
                }

                // for SVG rasterization, always calculate width from rounded height (see comment above)
                // we need to make sure we're not creating an image smaller than min size
                size.y = max(math::round(size.y), self.target_size.y);
                size.x = max(
                    (size.y / texture_size.y) * texture_size.x,
                    self.target_size.x,
                );
            } else {
                // if both components are set, we just stretch
                // if no components are set, we don't resize at all
                size = if self.target_size == Vec2::ZERO {
                    texture_size
                } else {
                    self.target_size
                };

                // if only one component is set, we resize in a way that maintains aspect ratio
                // for SVG rasterization, we always calculate width from rounded height (see comment above)
                if self.target_size.x == 0.0 && self.target_size.y != 0.0 {
                    size.y = math::round(self.target_size.y);
                    size.x = (size.y / texture_size.y) * texture_size.x;
                } else if self.target_size.x != 0.0 && self.target_size.y == 0.0 {
                    size.y = math::round((self.target_size.x / texture_size.x) * texture_size.y);
                    size.x = (size.y / texture_size.y) * texture_size.x;
                }
            }
        }

        size.x = math::round(size.x);
        size.y = math::round(size.y);
        self.base.set_size_raw(size);
        // mSize.y() should already be rounded
        texture.rasterize_at(size.x as usize, size.y as usize);

        self.on_size_changed();
    }

    /// `setDefaultImage`.
    pub fn set_default_image(&mut self, path: &str) {
        self.default_path = path.to_owned();
    }

    /// `setImage(path, tile)`: loads the image at the given filepath. Will
    /// tile if tile is true (retrieves texture as tiling, creates vertices
    /// accordingly).
    pub fn set_image(&mut self, path: &str, tile: bool) {
        self.async_pending = false;

        // Skip fileExists() — it calls stat64 which blocks on NAS paths.
        // TextureData::load() handles missing files gracefully (returns empty texture).
        if path.is_empty() {
            if self.default_path.is_empty() {
                self.texture = None;
            } else {
                self.texture = Some(TextureResource::get(
                    &self.default_path,
                    tile,
                    self.force_load,
                    self.dynamic,
                    true,
                ));
            }
        } else {
            self.texture = Some(TextureResource::get(
                path,
                tile,
                self.force_load,
                self.dynamic,
                true,
            ));
        }

        self.resize();
    }

    /// `setImage(const char* image, size_t length, bool tile)`: loads an
    /// image from memory.
    pub fn set_image_data(&mut self, image: &[u8], tile: bool) {
        self.texture = None;

        let texture = TextureResource::get("", tile, false, true, true);
        texture.init_from_memory(image);
        self.texture = Some(texture);

        self.resize();
    }

    /// `setImage(const std::shared_ptr<TextureResource>&)`: use an already
    /// existing texture.
    pub fn set_image_texture(&mut self, texture: Option<Rc<TextureResource>>) {
        self.texture = texture;
        self.async_pending = false;
        self.resize();
    }

    /// `setImageAsync`: loads the image asynchronously in a background
    /// thread. The image will fade in when ready.
    pub fn set_image_async(&mut self, path: &str, tile: bool) {
        if !settings::get_bool("AsyncFileIO") {
            self.set_image(path, tile);
            return;
        }

        self.async_pending = false;
        self.texture_path = path.to_owned();

        // Skip the fileExists() check used by setImage() — it calls stat64 which blocks
        // on NAS. Instead, just hand the path to TextureResource and let the background
        // thread's load() handle missing files gracefully.
        if path.is_empty() {
            if self.default_path.is_empty() {
                self.texture = None;
            } else {
                self.texture = Some(TextureResource::get(
                    &self.default_path,
                    tile,
                    self.force_load,
                    self.dynamic,
                    false,
                ));
            }
        } else {
            self.texture = Some(TextureResource::get(
                path,
                tile,
                self.force_load,
                self.dynamic,
                false,
            ));
        }

        if let Some(texture) = &self.texture {
            // Check if the texture is already loaded (e.g. cache hit)
            if texture.update_texture_size() {
                log::debug!("setImageAsync: immediate load for {path}");
                self.resize();
            } else {
                // Texture is loading in background - resize() will be called from update() when ready
                log::debug!("setImageAsync: queued async for {path}");
                self.async_pending = true;
                self.async_start_time = get_ticks();
            }
        } else {
            log::debug!("setImageAsync: no texture for {path}");
        }
    }

    /// `setResize`: resize the image to fit this size. If one axis is zero,
    /// scale that axis to maintain aspect ratio. If both are non-zero,
    /// potentially break the aspect ratio. If both are zero, no resizing.
    /// Can be set before or after an image is loaded. `set_max_size` and
    /// `set_resize` are mutually exclusive.
    pub fn set_resize(&mut self, width: f32, height: f32) {
        self.target_size = Vec2::new(width, height);
        self.target_is_max = false;
        self.target_is_min = false;
        self.resize();
    }

    /// `setResize(const Vector2f&)`.
    pub fn set_resize_v(&mut self, size: Vec2) {
        self.set_resize(size.x, size.y);
    }

    /// `setMaxSize`: resize the image to be as large as possible but fit
    /// within a box of this size. Can be set before or after an image is
    /// loaded. Never breaks the aspect ratio. `set_max_size` and
    /// `set_resize` are mutually exclusive.
    pub fn set_max_size(&mut self, width: f32, height: f32) {
        self.target_size = Vec2::new(width, height);
        self.target_is_max = true;
        self.target_is_min = false;
        self.resize();
    }

    /// `setMaxSize(const Vector2f&)`.
    pub fn set_max_size_v(&mut self, size: Vec2) {
        self.set_max_size(size.x, size.y);
    }

    /// `setMinSize`.
    pub fn set_min_size(&mut self, width: f32, height: f32) {
        self.target_size = Vec2::new(width, height);
        self.target_is_max = false;
        self.target_is_min = true;
        self.resize();
    }

    /// `setMinSize(const Vector2f&)`.
    pub fn set_min_size_v(&mut self, size: Vec2) {
        self.set_min_size(size.x, size.y);
    }

    /// `setRotateByTargetSize`: flag indicating if rotation should be based
    /// on target size vs. actual size.
    pub fn set_rotate_by_target_size(&mut self, rotate: bool) {
        self.rotate_by_target_size = rotate;
    }

    // Applied AFTER image positioning and sizing
    // cropTop(0.2) will crop 20% of the top of the image.

    /// `cropLeft`.
    pub fn crop_left(&mut self, percent: f32) {
        debug_assert!((0.0..=1.0).contains(&percent));
        self.top_left_crop.x = percent;
    }

    /// `cropTop`.
    pub fn crop_top(&mut self, percent: f32) {
        debug_assert!((0.0..=1.0).contains(&percent));
        self.top_left_crop.y = percent;
    }

    /// `cropRight`.
    pub fn crop_right(&mut self, percent: f32) {
        debug_assert!((0.0..=1.0).contains(&percent));
        self.bottom_right_crop.x = 1.0 - percent;
    }

    /// `cropBot`.
    pub fn crop_bot(&mut self, percent: f32) {
        debug_assert!((0.0..=1.0).contains(&percent));
        self.bottom_right_crop.y = 1.0 - percent;
    }

    /// `crop`. ES quirk: like every crop setter, it does not rebuild the
    /// vertices; the crop shows after the next size/flip/texture change.
    pub fn crop(&mut self, left: f32, top: f32, right: f32, bot: f32) {
        self.crop_left(left);
        self.crop_top(top);
        self.crop_right(right);
        self.crop_bot(bot);
    }

    /// `uncrop`.
    pub fn uncrop(&mut self) {
        self.crop(0.0, 0.0, 0.0, 0.0);
    }

    /// `setFlipX`: mirror on the X axis.
    pub fn set_flip_x(&mut self, flip: bool) {
        self.flip_x = flip;
        self.update_vertices();
    }

    /// `setFlipY`: mirror on the Y axis.
    pub fn set_flip_y(&mut self, flip: bool) {
        self.flip_y = flip;
        self.update_vertices();
    }

    /// `setColorShift`: multiply all pixels in the image by this color when
    /// rendering.
    pub fn set_color_shift(&mut self, color: u32) {
        self.color_shift = color;
        self.color_shift_end = color;
        self.update_colors();
    }

    /// `setColorShiftEnd`.
    pub fn set_color_shift_end(&mut self, color: u32) {
        self.color_shift_end = color;
        self.update_colors();
    }

    /// `setColorGradientHorizontal`.
    pub fn set_color_gradient_horizontal(&mut self, horizontal: bool) {
        self.color_gradient_horizontal = horizontal;
        self.update_colors();
    }

    /// `updateVertices`.
    fn update_vertices(&mut self) {
        let Some(texture) = &self.texture else {
            return;
        };
        if !texture.is_initialized() {
            return;
        }

        // we go through this mess to make sure everything is properly rounded
        // if we just round vertices at the end, edge cases occur near sizes of 0.5
        let size = self.base.size();
        let top_left = size * self.top_left_crop;
        let bottom_right = size * self.bottom_right_crop;
        let tiled = texture.is_tiled();
        let texture_size = texture.get_size();
        let px = if tiled {
            size.x / texture_size.x as f32
        } else {
            1.0
        };
        let py = if tiled {
            size.y / texture_size.y as f32
        } else {
            1.0
        };

        let tl = self.top_left_crop;
        let br = self.bottom_right_crop;
        self.vertices[0] = Vertex::new(
            Vec2::new(top_left.x, top_left.y),
            Vec2::new(tl.x, py - tl.y),
            0,
        );
        self.vertices[1] = Vertex::new(
            Vec2::new(top_left.x, bottom_right.y),
            Vec2::new(tl.x, 1.0 - br.y),
            0,
        );
        self.vertices[2] = Vertex::new(
            Vec2::new(bottom_right.x, top_left.y),
            Vec2::new(br.x * px, py - tl.y),
            0,
        );
        self.vertices[3] = Vertex::new(
            Vec2::new(bottom_right.x, bottom_right.y),
            Vec2::new(br.x * px, 1.0 - br.y),
            0,
        );

        self.update_colors();

        // round vertices
        for v in &mut self.vertices {
            v.pos = v.pos.round();
        }

        if self.flip_x {
            for v in &mut self.vertices {
                v.tex.x = px - v.tex.x;
            }
        }

        if self.flip_y {
            for v in &mut self.vertices {
                v.tex.y = py - v.tex.y;
            }
        }
    }

    /// `updateColors`.
    fn update_colors(&mut self) {
        // ES computes the factor in double and stores it in a float.
        let fade = if self.fading {
            f64::from(self.fade_opacity) / 255.0
        } else {
            1.0
        };
        let opacity = ((f64::from(self.base.opacity) * fade) / 255.0) as f32;
        let color = convert_color(
            (self.color_shift & 0xFFFFFF00)
                | u32::from(((self.color_shift & 0xFF) as f32 * opacity) as u8),
        );
        let color_end = convert_color(
            (self.color_shift_end & 0xFFFFFF00)
                | u32::from(((self.color_shift_end & 0xFF) as f32 * opacity) as u8),
        );

        self.vertices[0].col = color;
        self.vertices[1].col = if self.color_gradient_horizontal {
            color_end
        } else {
            color
        };
        self.vertices[2].col = if self.color_gradient_horizontal {
            color
        } else {
            color_end
        };
        self.vertices[3].col = color_end;
    }

    /// `fadeIn`.
    fn fade_in(&mut self, texture_loaded: bool) {
        if !self.force_load {
            if !texture_loaded {
                // Start the fade if this is the first time we've encountered the unloaded texture
                if !self.fading {
                    // Start with a zero opacity and flag it as fading
                    self.fade_opacity = 0;
                    self.fading = true;
                    self.update_colors();
                }
            } else if self.fading {
                // The texture is loaded and we need to fade it in. The fade is based on the frame rate
                // and is 1/4 second if running at 60 frames per second although the actual value is not
                // that important
                let opacity = i32::from(self.fade_opacity) + 255 / 15;
                // See if we've finished fading
                if opacity >= 255 {
                    self.fade_opacity = 255;
                    self.fading = false;
                } else {
                    self.fade_opacity = opacity as u8;
                }
                self.update_colors();
            }
        }
    }

    /// `hasImage`.
    pub fn has_image(&self) -> bool {
        self.texture.is_some()
    }

    /// `getTexture`.
    pub fn get_texture(&self) -> Option<Rc<TextureResource>> {
        self.texture.clone()
    }

    /// `isAsyncPending`.
    pub fn is_async_pending(&self) -> bool {
        self.async_pending
    }

    /// The four vertices of the quad (triangle strip order), as last built.
    pub fn vertices(&self) -> &[Vertex; 4] {
        &self.vertices
    }

    /// `mTargetSize`.
    pub fn target_size(&self) -> Vec2 {
        self.target_size
    }
}

thread_local! {
    /// The `static int skipCount` of `ImageComponent::render`.
    static SKIP_COUNT: Cell<i32> = const { Cell::new(0) };
}

impl GuiComponent for ImageComponent {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    /// `getSize`: the cropped size.
    fn get_size(&self) -> Vec2 {
        self.base.size() * (self.bottom_right_crop - self.top_left_crop)
    }

    fn on_size_changed(&mut self) {
        self.update_vertices();
    }

    /// ES quirk: unlike `GuiComponent::setOpacity`, the opacity is not
    /// propagated to the children.
    fn set_opacity(&mut self, opacity: u8) {
        self.base.opacity = opacity;
        self.update_colors();
    }

    fn update(&mut self, delta_time: i32) {
        self.base.update_self(delta_time);
        self.base.update_children(delta_time);

        if self.async_pending {
            if let Some(texture) = &self.texture {
                if texture.update_texture_size() {
                    let size = texture.get_size();
                    log::debug!(
                        "ImageComponent::update: async load complete for {} size={}x{} time={}ms",
                        self.texture_path,
                        size.x,
                        size.y,
                        get_ticks().wrapping_sub(self.async_start_time)
                    );
                    self.async_pending = false;
                    self.resize();
                }
            }
        }
    }

    fn get_rotation_size(&self) -> Vec2 {
        if self.rotate_by_target_size {
            self.target_size
        } else {
            self.base.size()
        }
    }

    fn render(&mut self, parent_trans: &Transform) {
        if !self.is_visible() {
            return;
        }

        let trans = *parent_trans * self.get_transform();
        renderer::set_matrix(&trans);

        if let Some(texture) = self.texture.clone() {
            if self.base.opacity > 0 && !self.async_pending {
                if settings::get_bool("DebugImage") {
                    let size = self.base.size();
                    let target_size_pos = (self.target_size - size) * self.base.origin * -1.0;
                    renderer::draw_rect(
                        target_size_pos.x,
                        target_size_pos.y,
                        self.target_size.x,
                        self.target_size.y,
                        0xFF000033,
                        0xFF000033,
                    );
                    renderer::draw_rect(0.0, 0.0, size.x, size.y, 0x00000033, 0x00000033);
                }
                if texture.is_initialized() {
                    // actually draw the image
                    // The bind() function returns false if the texture is not currently loaded. A blank
                    // texture is bound in this case but we want to handle a fade so it doesn't just 'jump' in
                    // when it finally loads
                    let loaded = texture.bind();
                    self.fade_in(loaded);
                    renderer::draw_triangle_strips(&self.vertices);
                } else {
                    log::error!("Image texture is not initialized!");
                    self.texture = None;
                }
            } else if self.async_pending {
                // Resolve mAsyncPending for failed loads even when update() isn't being called
                // (e.g. game list rendered in background during system carousel transition).
                if texture.update_texture_size() {
                    self.async_pending = false;
                } else {
                    let skip_count = SKIP_COUNT.with(|c| {
                        c.set(c.get().wrapping_add(1));
                        c.get()
                    });
                    if skip_count % 60 == 1 {
                        // log every ~1 second at 60fps
                        let size = self.base.size();
                        log::debug!(
                            "render: skipping due to mAsyncPending for {} mSize={}x{} opacity={}",
                            self.texture_path,
                            size.x,
                            size.y,
                            self.base.opacity
                        );
                    }
                }
            }
        }

        self.base.render_children(&trans);
    }

    fn apply_theme(&mut self, theme: &Rc<ThemeData>, view: &str, element: &str, properties: u32) {
        use theme_flags::*;

        // ES quirk: `properties ^ SIZE` *adds* SIZE when the caller did not
        // ask for it, so the base `<size>` is applied in that case.
        let base_properties = (properties ^ SIZE)
            | if properties & (SIZE | POSITION) != 0 {
                ORIGIN
            } else {
                0
            };
        apply_theme_base(self, theme, view, element, base_properties);

        let Some(elem) = theme.get_element(view, element, "image") else {
            return;
        };

        let scale = self.base.parent_size_or_screen();

        if properties & SIZE != 0 {
            if elem.has("size") {
                self.set_resize_v(elem.get_vec2("size") * scale);
            } else if elem.has("maxSize") {
                self.set_max_size_v(elem.get_vec2("maxSize") * scale);
            } else if elem.has("minSize") {
                self.set_min_size_v(elem.get_vec2("minSize") * scale);
            }
        }

        if elem.has("default") {
            self.set_default_image(elem.get_string("default"));
        }

        if properties & PATH != 0 && elem.has("path") {
            let tile = elem.has("tile") && elem.get_bool("tile");
            self.set_image(elem.get_string("path"), tile);
        }

        if properties & COLOR != 0 {
            if elem.has("color") {
                self.set_color_shift(elem.get_uint("color"));
            }

            if elem.has("colorEnd") {
                self.set_color_shift_end(elem.get_uint("colorEnd"));
            }

            if elem.has("gradientType") {
                self.set_color_gradient_horizontal(elem.get_string("gradientType") == "horizontal");
            }
        }
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        vec![("a".to_owned(), "select".to_owned())]
    }
}

/// The `"image"` component of `ThemeData::makeExtras` (`new
/// ImageComponent(window)`).
fn make_extra() -> ComponentRef {
    gui_component::make(ImageComponent::new())
}

/// Registers [`ImageComponent`] as the `"image"` theme extra (see
/// [`theme_data::register_extra_factory`]). Called by
/// `components::register_theme_extras`, which `window::init` runs.
pub fn register_theme_extra() {
    theme_data::register_extra_factory("image", make_extra);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::components::test_util::{self, Recorder};
    use crate::core::math::Vec3;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(w, h, image::Rgba([1, 2, 3, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        png
    }

    /// A 40x20 texture decoded from memory, held by the component only.
    fn texture(tile: bool) -> Rc<TextureResource> {
        let t = TextureResource::get("", tile, false, true, true);
        t.init_from_memory(&png(40, 20));
        t
    }

    #[test]
    fn pixel_textures_have_no_source_size() {
        // ES quirk: initFromPixels doesn't set the source size, so the
        // component never sizes itself from such a texture.
        let t = TextureResource::get("", false, false, true, true);
        t.init_from_pixels(&[255u8; 4 * 2 * 4], 4, 2);
        let mut img = ImageComponent::new();
        img.set_image_texture(Some(t));
        assert_eq!(img.get_size(), Vec2::ZERO);
        assert_eq!(img.get_texture_size(), Vec2i::new(4, 2));
    }

    fn image() -> ImageComponent {
        let mut img = ImageComponent::new();
        img.set_image_texture(Some(texture(false)));
        img
    }

    fn pos(img: &ImageComponent) -> [(f32, f32); 4] {
        img.vertices().map(|v| (v.pos.x, v.pos.y))
    }

    fn tex(img: &ImageComponent) -> [(f32, f32); 4] {
        img.vertices().map(|v| (v.tex.x, v.tex.y))
    }

    #[test]
    fn resize_keeps_aspect_ratio_from_rounded_height() {
        let mut img = image();
        assert_eq!(img.get_size(), Vec2::new(40.0, 20.0));
        img.set_resize(100.0, 0.0);
        assert_eq!(img.get_size(), Vec2::new(100.0, 50.0));
        img.set_resize(0.0, 30.0);
        assert_eq!(img.get_size(), Vec2::new(60.0, 30.0));
        img.set_resize(0.0, 7.4);
        // height rounded first, width derived from it then rounded
        assert_eq!(img.get_size(), Vec2::new(14.0, 7.0));
        img.set_resize(10.0, 70.0);
        assert_eq!(img.get_size(), Vec2::new(10.0, 70.0));
        assert_eq!(img.target_size(), Vec2::new(10.0, 70.0));
    }

    #[test]
    fn max_size_fits_inside() {
        let mut img = image();
        img.set_max_size(100.0, 100.0);
        assert_eq!(img.get_size(), Vec2::new(100.0, 50.0));
        img.set_max_size(100.0, 30.0);
        assert_eq!(img.get_size(), Vec2::new(60.0, 30.0));
        img.set_max_size_v(Vec2::new(33.0, 33.0));
        assert_eq!(img.get_size(), Vec2::new(33.0, 17.0));
    }

    #[test]
    fn min_size_covers_and_crops() {
        let mut img = image();
        img.set_min_size(100.0, 100.0);
        // 200x100 scaled, a quarter cropped on each side
        assert_eq!(img.base.size(), Vec2::new(200.0, 100.0));
        assert_eq!(img.get_size(), Vec2::new(100.0, 100.0));
        assert_eq!(
            pos(&img),
            [(50.0, 0.0), (50.0, 100.0), (150.0, 0.0), (150.0, 100.0)]
        );
        // textures are bottom-up: the top edge samples v = 1
        assert_eq!(
            tex(&img),
            [(0.25, 1.0), (0.25, 0.0), (0.75, 1.0), (0.75, 0.0)]
        );
        // ES quirk: the crop stays after switching back to setResize
        img.set_resize(40.0, 20.0);
        assert_eq!(img.get_size(), Vec2::new(20.0, 20.0));
        img.uncrop();
        assert_eq!(img.get_size(), Vec2::new(40.0, 20.0));
        // ...and uncrop doesn't rebuild the vertices
        assert_eq!(pos(&img)[0], (10.0, 0.0));
    }

    #[test]
    fn plain_vertices_and_flips() {
        let mut img = image();
        img.set_resize(41.0, 21.0);
        assert_eq!(
            pos(&img),
            [(0.0, 0.0), (0.0, 21.0), (41.0, 0.0), (41.0, 21.0)]
        );
        assert_eq!(tex(&img), [(0.0, 1.0), (0.0, 0.0), (1.0, 1.0), (1.0, 0.0)]);
        img.set_flip_x(true);
        assert_eq!(tex(&img), [(1.0, 1.0), (1.0, 0.0), (0.0, 1.0), (0.0, 0.0)]);
        img.set_flip_y(true);
        assert_eq!(tex(&img), [(1.0, 0.0), (1.0, 1.0), (0.0, 0.0), (0.0, 1.0)]);
        img.set_flip_x(false);
        assert_eq!(tex(&img), [(0.0, 0.0), (0.0, 1.0), (1.0, 0.0), (1.0, 1.0)]);
    }

    #[test]
    fn crop_rounds_positions() {
        let mut img = image();
        img.crop(0.1, 0.25, 0.0, 0.0);
        img.set_resize(45.0, 21.0);
        // 4.5 rounds up, 5.25 down
        assert_eq!(pos(&img)[0], (5.0, 5.0));
        assert_eq!(tex(&img)[0], (0.1, 0.75));
        assert_eq!(img.get_size(), Vec2::new(45.0, 21.0) * Vec2::new(0.9, 0.75));
    }

    #[test]
    fn tiled_texture_repeats() {
        // tiled: the size is the target, (0, 0) without one. ES quirk: that
        // rasterizes the shared texture at 0x0, which zeroes its source size
        // and stops any later resize of it.
        let mut img = ImageComponent::new();
        img.set_image_texture(Some(texture(true)));
        assert_eq!(img.get_size(), Vec2::new(0.0, 0.0));
        img.set_resize(100.0, 50.0);
        assert_eq!(img.get_size(), Vec2::new(0.0, 0.0));

        let mut img = ImageComponent::new();
        img.set_resize(100.0, 50.0);
        img.set_image_texture(Some(texture(true)));
        assert_eq!(img.get_size(), Vec2::new(100.0, 50.0));
        assert_eq!(tex(&img), [(0.0, 2.5), (0.0, 0.0), (2.5, 2.5), (2.5, 0.0)]);
        img.set_flip_y(true);
        assert_eq!(tex(&img)[1], (0.0, 2.5));
    }

    #[test]
    fn colors_gradient_opacity_and_fade() {
        let mut img = image();
        img.set_color_shift(0xFF000080);
        assert!(img.vertices().iter().all(|v| v.col == 0xFF000080));
        img.set_color_shift_end(0x00FF00FF);
        let cols = img.vertices().map(|v| v.col);
        assert_eq!(cols, [0xFF000080, 0x00FF00FF, 0xFF000080, 0x00FF00FF]);
        img.set_color_gradient_horizontal(false);
        let cols = img.vertices().map(|v| v.col);
        assert_eq!(cols, [0xFF000080, 0xFF000080, 0x00FF00FF, 0x00FF00FF]);
        img.set_opacity(128);
        // 0x80 * 128/255 = 64.25, truncated
        assert_eq!(img.vertices()[0].col, 0xFF000040);

        img.set_opacity(255);
        img.fade_in(false);
        assert_eq!(img.vertices()[0].col & 0xFF, 0);
        img.fade_in(true);
        assert_eq!(img.fade_opacity, 17);
        for _ in 0..14 {
            img.fade_in(true);
        }
        assert!(!img.fading);
        assert_eq!(img.vertices()[0].col, 0xFF000080);

        // forceLoad images never fade
        let mut forced = ImageComponent::new_ex(true, true);
        forced.fade_in(false);
        assert!(!forced.fading);
    }

    #[test]
    fn rotation_size_and_help() {
        let mut img = image();
        img.set_resize(0.0, 10.0);
        assert_eq!(img.get_rotation_size(), Vec2::new(20.0, 10.0));
        img.set_rotate_by_target_size(true);
        assert_eq!(img.get_rotation_size(), Vec2::new(0.0, 10.0));
        assert_eq!(img.get_help_prompts(), vec![("a".into(), "select".into())]);
        assert!(img.has_image());
        img.set_image("", false);
        assert!(!img.has_image());
        assert_eq!(img.get_texture_size(), Vec2i::new(0, 0));
    }

    #[test]
    fn memory_image_and_default_path() {
        let _lock = crate::core::test_lock::lock();
        let mut img = ImageComponent::new();
        img.set_image_data(&png(6, 3), false);
        assert_eq!(img.get_size(), Vec2::new(6.0, 3.0));

        img.set_default_image(":/frame.png");
        img.set_image("", false);
        assert!(img.has_image());
        assert_eq!(img.get_texture_size(), Vec2i::new(48, 48));
    }

    #[test]
    fn render_draws_the_quad_with_the_transform() {
        let _lock = test_util::settings_lock();
        let rec = Recorder::install(1280, 720);
        let mut img = image();
        img.set_position(100.0, 50.0, 0.0);
        img.set_origin(0.5, 0.5);
        img.render(&Transform::IDENTITY);
        let frame = rec.frame();
        assert_eq!(frame.len(), 1);
        let cmd = &frame[0];
        assert!(cmd.texture.is_some());
        let p: Vec<_> = cmd.verts.iter().map(|v| (v.pos.x, v.pos.y)).collect();
        assert_eq!(
            p,
            [(80.0, 40.0), (80.0, 60.0), (120.0, 40.0), (120.0, 60.0)]
        );

        // invisible / transparent: nothing drawn
        img.set_opacity(0);
        img.render(&Transform::IDENTITY);
        img.set_opacity(255);
        img.set_visible(false);
        img.render(&Transform::IDENTITY);
        assert!(rec.frame().is_empty());

        // DebugImage adds the target and size rectangles
        img.set_visible(true);
        img.set_resize(80.0, 0.0);
        settings::set_bool("DebugImage", true);
        img.render(&Transform::IDENTITY);
        settings::set_bool("DebugImage", false);
        let frame = rec.frame();
        assert_eq!(frame.len(), 3);
        assert!(frame[0].texture.is_none() && frame[1].texture.is_none());
        assert_eq!(frame[1].verts[0].col, 0x00000033);
    }

    #[test]
    fn theme_size_path_color() {
        let _lock = test_util::settings_lock();
        renderer::set_screen_size(1280, 720);
        let theme = test_util::theme(
            r#"<view name="detailed">
                <image name="md_image">
                    <pos>0.5 0.25</pos>
                    <maxSize>0.25 0.25</maxSize>
                    <origin>0.5 0.5</origin>
                    <path>:/frame.png</path>
                    <color>FF0000FF</color>
                    <colorEnd>0000FFFF</colorEnd>
                    <gradientType>vertical</gradientType>
                </image>
            </view>"#,
        );
        let mut img = ImageComponent::new();
        img.apply_theme(&theme, "detailed", "md_image", theme_flags::ALL);
        assert_eq!(img.get_position(), Vec3::new(640.0, 180.0, 0.0));
        assert_eq!(img.get_origin(), Vec2::new(0.5, 0.5));
        // 48x48 frame.png in a 320x180 box
        assert_eq!(img.get_size(), Vec2::new(180.0, 180.0));
        let cols = img.vertices().map(|v| v.col);
        assert_eq!(cols, [0xFF0000FF, 0xFF0000FF, 0x0000FFFF, 0x0000FFFF]);

        // Without SIZE in `properties`, <maxSize> is ignored and the image
        // keeps its texture size. ES quirk: `rasterizeAt` overwrote the
        // source size of the shared (cached) frame.png texture, so that size
        // is now 180x180 instead of the file's 48x48.
        let mut img2 = ImageComponent::new();
        img2.apply_theme(&theme, "detailed", "md_image", theme_flags::PATH);
        assert_eq!(img2.get_size(), Vec2::new(180.0, 180.0));
        assert_eq!(img2.get_texture_size(), Vec2i::new(48, 48));
    }

    #[test]
    fn theme_extra_factory() {
        test_util::screen();
        let _lock = test_util::settings_lock();
        crate::core::components::register_theme_extras();
        let theme = test_util::theme(
            r#"<view name="system">
                <image name="bg" extra="true"><path>:/frame.png</path></image>
                <text name="label" extra="true"><text>Hi</text></text>
            </view>"#,
        );
        let extras = ThemeData::make_extras(&theme, "system");
        assert_eq!(extras.len(), 2);
        let first = extras[0].borrow();
        assert!(first.as_any().downcast_ref::<ImageComponent>().is_some());
        assert_eq!(first.get_z_index(), 10.0);
        let second = extras[1].borrow();
        assert_eq!(second.get_value(), "Hi");
    }
}
