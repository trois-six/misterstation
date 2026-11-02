//! Batocera's frame-rate box and frame limit (M11, M12).
//!
//! * SHOW FRAMERATE (`DrawFramerate`, ES's own setting): Batocera's text
//!   adds the texture memory known, cached in RAM and allowed, and the
//!   texture loading queue, in the mini font, refreshed every 250 ms (ES:
//!   500 ms), drawn with a shadow inside a translucent framed box.
//! * FPS LIMIT (`FpsLimit`, 0 = none): the main loop waits after drawing a
//!   frame so that frames are at least `1000 / limit` ms apart.
//!
//! Not an ES file; re-implemented from Batocera's behavior. Nothing here
//! exists while SHOW FRAMERATE is off (the font and the box are created
//! with the first text and dropped by [`release`]).

use std::cell::RefCell;
use std::rc::Rc;

use super::rectangle_component::RectangleComponent;
use crate::core::gui_component::GuiComponent;
use crate::core::math::{Transform, Vec2};
use crate::core::resources::font::{Alignment, FONT_PATH_REGULAR, Font, TextCache, font_size_mini};
use crate::core::resources::texture_resource::{self, TextureResource};
use crate::core::settings;

/// How often the text is rebuilt (Batocera; ES: 500 ms). The window also
/// averages the frame time over this period.
pub const UPDATE_INTERVAL_MS: i32 = 250;

/// The text color.
pub const TEXT_COLOR: u32 = 0xFFFF40FF;
/// The shadow color.
const SHADOW_COLOR: u32 = 0x000000FF;
/// The box: fill, border color, border width, corner radius.
const BOX_FILL: u32 = 0x00000080;
const BOX_BORDER: u32 = 0xFFFFFF30;
const BOX_BORDER_WIDTH: f32 = 2.0;
const BOX_CORNER: f32 = 3.0;

/// The memory figures of the text.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MemoryStats {
    /// Font atlases.
    pub font_vram: usize,
    /// Textures in video memory (`TextureResource::getTotalMemUsage`).
    pub texture_vram: usize,
    /// Texture data cached in RAM: here the baked effect variants the
    /// software renderer keeps.
    pub texture_cache: usize,
    /// All known textures at full size (`getTotalTextureSize`).
    pub texture_known: usize,
    /// `MaxVRAM`, in MB.
    pub max_vram: i32,
    /// Textures waiting for the loader.
    pub queued: usize,
}

impl MemoryStats {
    /// The figures now (walks the textures: every 250 ms, only while the
    /// frame rate is shown).
    pub fn current() -> Self {
        Self {
            font_vram: Font::get_total_mem_usage(),
            texture_vram: TextureResource::get_total_mem_usage(),
            texture_cache: texture_resource::get_baked_mem_usage(),
            texture_known: TextureResource::get_total_texture_size(),
            max_vram: settings::get_int("MaxVRAM"),
            queued: texture_resource::with_manager(|m| m.get_queue_size()),
        }
    }
}

/// Batocera's frame-rate text: frames per second and frame time over the
/// last period, then the memory figures in MiB.
pub fn framerate_text(
    frame_time_elapsed: i32,
    frame_count_elapsed: i32,
    m: &MemoryStats,
) -> String {
    let mb = |bytes: usize| bytes as f32 / 1024.0 / 1024.0;
    // std::fixed stays on, so the memory figures keep 2 decimals
    format!(
        "{:.1}fps, {:.2}ms\nFont VRAM: {:.2} Tex VRAM: {:.2} Cached Tex RAM: {:.2} Known Tex: {:.2} Max VRAM: {} Queued : {}",
        1000.0f32 * frame_count_elapsed as f32 / frame_time_elapsed as f32,
        frame_time_elapsed as f32 / frame_count_elapsed as f32,
        mb(m.font_vram),
        mb(m.texture_vram),
        mb(m.texture_cache),
        mb(m.texture_known),
        m.max_vram,
        m.queued
    )
}

/// What the box keeps between two texts.
struct FramerateBox {
    /// Keeps the text caches' glyph atlases alive.
    font: Rc<Font>,
    shadow: TextCache,
    frame: RectangleComponent,
}

thread_local! {
    static BOX: RefCell<Option<FramerateBox>> = const { RefCell::new(None) };
}

/// Builds the text caches of `text` (the shadow is kept here) and returns
/// the main one, which the window keeps (`mFrameDataText`).
pub fn build(text: &str) -> TextCache {
    let font = BOX
        .with(|b| b.borrow().as_ref().map(|b| b.font.clone()))
        .unwrap_or_else(|| Font::get(font_size_mini() as i32, FONT_PATH_REGULAR));
    let cache = |offset: f32, color: u32| {
        font.build_text_cache(
            text,
            Vec2::new(50.0 + offset, 50.0 + offset),
            color,
            0.0,
            Alignment::Left,
            1.2,
        )
    };
    let main = cache(0.0, TEXT_COLOR);
    let shadow = cache(1.0, SHADOW_COLOR);

    let size = main.metrics.size;
    BOX.with(|b| {
        let mut b = b.borrow_mut();
        let state = b.get_or_insert_with(|| {
            let mut frame = RectangleComponent::new();
            frame.set_color(BOX_FILL);
            frame.set_border(BOX_BORDER, BOX_BORDER_WIDTH);
            frame.set_round_corners(BOX_CORNER);
            FramerateBox {
                font: font.clone(),
                shadow: TextCache::default(),
                frame,
            }
        });
        state.shadow = shadow;
        state.frame.set_position(40.0, 45.0, 0.0);
        state.frame.set_size(size.x + 10.0, size.y + 10.0);
    });
    main
}

/// Draws the box, the shadow and `main`.
pub fn render(main: &TextCache) {
    BOX.with(|b| {
        let mut b = b.borrow_mut();
        let Some(state) = b.as_mut() else { return };
        state.frame.render(&Transform::IDENTITY);
        crate::core::renderer::set_matrix(&Transform::IDENTITY);
        state.font.render_text_cache(Some(&state.shadow));
        state.font.render_text_cache(Some(main));
    });
}

/// Drops the box (SHOW FRAMERATE turned off).
pub fn release() {
    BOX.with(|b| b.borrow_mut().take());
}

/// Whether the box exists.
pub fn is_built() -> bool {
    BOX.with(|b| b.borrow().is_some())
}

/// Batocera's frame limit: how long to wait after a frame that took
/// `process_ms` with `FpsLimit` = `limit` (none above 100 ms, as Batocera).
pub fn frame_wait(limit: i32, process_ms: i32) -> Option<u32> {
    if limit <= 0 {
        return None;
    }
    let frame_time = (1000 + limit / 2) / limit;
    if process_ms >= frame_time {
        return None;
    }
    let time_to_wait = frame_time - process_ms;
    (time_to_wait > 0 && time_to_wait < 100).then_some(time_to_wait as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::components::test_util;

    #[test]
    fn text_format() {
        let m = MemoryStats {
            font_vram: 1024 * 1024,
            texture_vram: 3 * 1024 * 1024 / 2,
            texture_cache: 0,
            texture_known: 10 * 1024 * 1024,
            max_vram: 80,
            queued: 2,
        };
        assert_eq!(
            framerate_text(1000, 60, &m),
            "60.0fps, 16.67ms\nFont VRAM: 1.00 Tex VRAM: 1.50 Cached Tex RAM: 0.00 Known Tex: 10.00 Max VRAM: 80 Queued : 2"
        );
    }

    #[test]
    fn frame_limit() {
        assert_eq!(frame_wait(0, 3), None);
        // 60 fps: 1030 / 60 = 17 ms per frame
        assert_eq!(frame_wait(60, 5), Some(12));
        assert_eq!(frame_wait(60, 17), None);
        assert_eq!(frame_wait(60, 30), None);
        // 25 fps: 40 ms
        assert_eq!(frame_wait(25, 0), Some(40));
        // 144 fps: 7 ms
        assert_eq!(frame_wait(144, 2), Some(5));
    }

    #[test]
    fn box_draws_frame_shadow_and_text() {
        let _lock = test_util::settings_lock();
        let rec = test_util::Recorder::install(1280, 720);
        let main = build("60.0fps, 16.67ms\nFont VRAM: 1.00");
        assert!(is_built());
        assert!(main.metrics.size.x > 0.0);
        render(&main);
        let frame = rec.frame();
        // fill, border, then the glyphs of the shadow and of the text
        assert!(frame.len() >= 4, "{}", frame.len());
        assert!(frame[0].texture.is_none());
        assert!(frame.iter().any(|c| c.texture.is_some()));
        release();
        assert!(!is_built());
        render(&main);
        assert!(rec.frame().is_empty());
    }
}
