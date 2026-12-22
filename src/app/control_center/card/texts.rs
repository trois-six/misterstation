//! The texts of the card, laid out once: the same text in the same font,
//! width and color is drawn again without measuring or allocating.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hash, Hasher};
use std::rc::Rc;

use crate::core::math::{Transform, Vec2, Vec3};
use crate::core::renderer;
use crate::core::resources::font::{Alignment, Font, TextCache};
use crate::core::utils::fx_hasher::FxHasher;

/// More texts than this and they are all laid out again (values that
/// change every second pile up).
const MAX_TEXTS: usize = 400;

/// Where a text is drawn: vertically centered.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Area {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
}

struct Laid {
    text: Box<str>,
    cache: TextCache,
    /// Kept for its glyphs, and so that no other font has its address.
    _font: Rc<Font>,
}

#[derive(Default)]
pub struct Texts(HashMap<u64, Laid, BuildHasherDefault<FxHasher>>);

/// `text` cut to `width`, with `...` where it was.
fn fit(font: &Font, text: &str, width: f32) -> String {
    let mut text = text.to_owned();
    if font.size_text(&text, 1.0).x <= width {
        return text;
    }
    while text.pop().is_some() {
        let cut = text.len();
        text.push_str("...");
        if font.size_text(&text, 1.0).x <= width {
            return text;
        }
        text.truncate(cut);
    }
    "...".to_owned()
}

impl Texts {
    pub fn draw(
        &mut self,
        font: &Rc<Font>,
        text: &str,
        area: Area,
        color: u32,
        align: Alignment,
        trans: &Transform,
    ) {
        if text.is_empty() || area.w <= 0.0 {
            return;
        }
        // whole pixels, as Batocera's: a width animated by less is one text
        let width = area.w.trunc();
        let mut hasher = FxHasher::default();
        (
            Rc::as_ptr(font) as usize,
            color,
            width.to_bits(),
            align as u8,
            text,
        )
            .hash(&mut hasher);
        let key = hasher.finish();
        if self.0.get(&key).is_none_or(|laid| *laid.text != *text) {
            if self.0.len() >= MAX_TEXTS {
                self.0.clear();
            }
            let shown = fit(font, text, area.w);
            let cache = font.build_text_cache(&shown, Vec2::ZERO, color, width, align, 1.0);
            self.0.insert(
                key,
                Laid {
                    text: text.into(),
                    cache,
                    _font: font.clone(),
                },
            );
        }
        let Some(laid) = self.0.get(&key) else {
            return;
        };
        let mut t = *trans;
        let y = area.y + (area.h - laid.cache.metrics.size.y) / 2.0;
        t.translate(Vec3::new(area.x, y, 0.0));
        renderer::set_matrix(&t);
        font.render_text_cache(Some(&laid.cache));
    }

    /// Forgets the texts (their fonts are reloaded).
    pub fn clear(&mut self) {
        self.0.clear();
    }

    #[cfg(test)]
    pub fn contains(&self, text: &str) -> bool {
        self.0.values().any(|laid| &*laid.text == text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::resources::font::FONT_PATH_REGULAR;
    use crate::core::test_lock;

    #[test]
    fn long_texts_are_cut() {
        let _lock = test_lock::lock();
        let font = Font::get(20, FONT_PATH_REGULAR);
        let full = font.size_text("A long text", 1.0).x;
        assert_eq!(fit(&font, "A long text", full), "A long text");
        let cut = fit(&font, "A long text", full * 0.7);
        assert!(cut.ends_with("...") && cut.starts_with("A l"), "{cut}");
        assert!(font.size_text(&cut, 1.0).x <= full * 0.7);
        assert_eq!(fit(&font, "ééé", 0.0), "...");
    }
}
