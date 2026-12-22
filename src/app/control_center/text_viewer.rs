//! The text documents of the control center (the behavior of Batocera's
//! `GuiTextViewer`): the whole screen, scrolled with a pad, a wheel or a
//! finger.

use std::io::Read;
use std::rc::Rc;

use crate::core::components::menu_theme::menu_theme;
use crate::core::frame_elision;
use crate::core::gui_component::{GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{Input, InputConfig, button_back, button_ok};
use crate::core::locale::tr;
use crate::core::math::{Transform, Vec2i};
use crate::core::mouse::{self, HitTest};
use crate::core::power_saver;
use crate::core::renderer;
use crate::core::resources::font::{Alignment, Font};
use crate::core::utils::string_util;
use crate::core::window;

use super::card::look::with_alpha;
use super::card::texts::{Area, Texts};

/// The most of a document shown.
const MAX_BYTES: u64 = 512 * 1024;
const MONO_FONT: &str = "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf";
const REPEAT_DELAY_MS: i32 = 350;
const REPEAT_MS: i32 = 40;
const LINE_SPACING: f32 = 1.2;

/// See the [module](self).
pub struct GuiTextViewer {
    base: GuiComponentBase,
    title: String,
    title_font: Rc<Font>,
    font: Rc<Font>,
    text: String,
    lines: Vec<String>,
    texts: Texts,
    pad: f32,
    title_h: f32,
    scroll: f32,
    /// Up or down held: the direction and the time to the next line.
    repeat: Option<(f32, i32)>,
    /// Where the finger went down, the scroll then, and whether it moved.
    drag: Option<(i32, f32, bool)>,
}

impl Drop for GuiTextViewer {
    fn drop(&mut self) {
        self.set_repeat(None);
    }
}

fn read(path: &str) -> String {
    let mut bytes = Vec::new();
    let read = std::fs::File::open(path).and_then(|f| f.take(MAX_BYTES).read_to_end(&mut bytes));
    if let Err(e) = read {
        log::warn!("ControlCenter: {path}: {e}");
    }
    String::from_utf8_lossy(&bytes)
        .replace('\r', "")
        .replace('\t', "    ")
}

impl GuiTextViewer {
    #[must_use]
    pub fn new(title: &str, path: &str) -> Self {
        let menu = menu_theme();
        let text_font = menu.text_font();
        let font_path = if std::path::Path::new(MONO_FONT).exists() {
            MONO_FONT
        } else {
            text_font.get_path()
        };
        #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
        let font = Font::get((text_font.get_size() as f32 * 0.8) as i32, font_path);
        #[allow(clippy::cast_precision_loss)]
        let (w, h) = (
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        let title_font = menu.title_font();
        let mut viewer = Self {
            base: GuiComponentBase::new(),
            title: string_util::to_upper(title),
            title_h: title_font.get_height(2.0),
            title_font,
            font,
            text: read(path),
            lines: Vec::new(),
            texts: Texts::default(),
            pad: h * 0.03,
            scroll: 0.0,
            repeat: None,
            drag: None,
        };
        viewer.set_size(w, h);
        viewer.set_font_size(viewer.font.get_size());
        viewer
    }

    #[allow(clippy::cast_possible_truncation)]
    fn set_font_size(&mut self, size: i32) {
        let screen = self.get_size();
        let size = size.clamp((screen.y * 0.015) as i32, (screen.y * 0.08) as i32);
        let path = self.font.get_path().to_owned();
        self.font = Font::get(size.max(1), &path);
        self.texts.clear();
        self.lines.clear();
        let width = screen.x - 3.0 * self.pad;
        for paragraph in self.text.split('\n') {
            if paragraph.is_empty() {
                self.lines.push(String::new());
            } else {
                let wrapped = self.font.wrap_text(paragraph, width);
                self.lines.extend(wrapped.split('\n').map(str::to_owned));
            }
        }
        self.scroll_by(0.0);
    }

    fn zoom(&mut self, dir: i32) {
        let size = self.font.get_size();
        self.set_font_size(size + dir * (size / 8).max(1));
    }

    fn line_h(&self) -> f32 {
        self.font.get_height(LINE_SPACING)
    }

    fn view_h(&self) -> f32 {
        self.get_size().y - self.title_h - 2.0 * self.pad
    }

    #[allow(clippy::cast_precision_loss)]
    fn max_scroll(&self) -> f32 {
        (self.lines.len() as f32 * self.line_h() - self.view_h()).max(0.0)
    }

    fn scroll_by(&mut self, by: f32) {
        self.scroll = (self.scroll + by).clamp(0.0, self.max_scroll());
        frame_elision::request();
    }

    fn set_repeat(&mut self, repeat: Option<(f32, i32)>) {
        match (self.repeat.is_some(), repeat.is_some()) {
            (false, true) => power_saver::hold(),
            (true, false) => power_saver::release(),
            _ => {}
        }
        self.repeat = repeat;
    }
}

impl GuiComponent for GuiTextViewer {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        let up = config.is_mapped_like("up", input);
        let vertical = up || config.is_mapped_like("down", input);
        if input.value == 0 {
            if vertical {
                self.set_repeat(None);
            }
            return true;
        }
        let page = self.view_h() - self.line_h();
        if config.is_mapped_to(button_back(), input) || config.is_mapped_to(button_ok(), input) {
            window::remove_gui(self.id());
        } else if vertical {
            let dir = if up { -1.0 } else { 1.0 };
            self.set_repeat(Some((dir, REPEAT_DELAY_MS + REPEAT_MS)));
            self.scroll_by(dir * self.line_h());
        } else if config.is_mapped_like("left", input) {
            self.scroll_by(-page);
        } else if config.is_mapped_like("right", input) {
            self.scroll_by(page);
        } else if config.is_mapped_to("pageup", input) {
            self.zoom(-1);
        } else if config.is_mapped_to("pagedown", input) {
            self.zoom(1);
        }
        true
    }

    fn update(&mut self, delta_time: i32) {
        self.base.update_self(delta_time);
        let Some((dir, mut left)) = self.repeat else {
            return;
        };
        left -= delta_time;
        while left <= 0 {
            left += REPEAT_MS;
            self.scroll_by(dir * self.line_h());
        }
        self.repeat = Some((dir, left));
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss
    )]
    fn render(&mut self, parent_trans: &Transform) {
        let trans = *parent_trans * self.get_transform();
        let menu = menu_theme();
        let size = self.get_size();
        renderer::set_matrix(&trans);
        let background = with_alpha(menu.background_color, 0xFF);
        renderer::draw_rect(0.0, 0.0, size.x, size.y, background, background);
        let title = Area::new(self.pad, 0.0, size.x - 2.0 * self.pad, self.title_h);
        self.texts.draw(
            &self.title_font,
            &self.title,
            title,
            menu.title_color,
            Alignment::Center,
            &trans,
        );

        let (top, view, line_h) = (self.title_h + self.pad, self.view_h(), self.line_h());
        let t = trans.translation();
        renderer::push_clip_rect(
            Vec2i::new(t.x as i32, (t.y + top) as i32),
            Vec2i::new(size.x as i32, view as i32),
        );
        let first = (self.scroll / line_h) as usize;
        let count = (view / line_h) as usize + 2;
        for (i, line) in self.lines.iter().enumerate().skip(first).take(count) {
            let y = (top + i as f32 * line_h - self.scroll).round();
            let area = Area::new(1.5 * self.pad, y, size.x, line_h);
            self.texts.draw(
                &self.font,
                line,
                area,
                menu.text_color,
                Alignment::Left,
                &trans,
            );
        }
        renderer::pop_clip_rect();

        let hidden = self.max_scroll();
        if hidden > 0.0 {
            let bar = line_h.max(view * view / (view + hidden));
            let y = top + (view - bar) * (self.scroll / hidden);
            let color = with_alpha(menu.text_color, 0x80);
            renderer::set_matrix(&trans);
            let x = size.x - 0.6 * self.pad;
            renderer::draw_rect(x, y, 0.3 * self.pad, bar, color, color);
        }
    }

    fn hit_test(&mut self, _x: i32, _y: i32, _trans: &Transform, hits: &mut HitTest) -> bool {
        hits.push_self();
        true
    }

    fn on_mouse_click(&mut self, button: i32, pressed: bool, _x: i32, y: i32) -> Option<bool> {
        if button != 1 {
            return Some(true);
        }
        if pressed {
            self.drag = Some((y, self.scroll, false));
            mouse::set_mouse_capture(self.id());
        } else {
            mouse::release_mouse_capture();
            if let Some((_, _, false)) = self.drag.take() {
                window::remove_gui(self.id());
            }
        }
        Some(true)
    }

    #[allow(clippy::cast_precision_loss)]
    fn on_mouse_move(&mut self, _x: i32, y: i32) {
        let Some((down, scroll, moved)) = &mut self.drag else {
            return;
        };
        let d = (y - *down) as f32;
        *moved |= d.abs() > self.pad * 0.5;
        if *moved {
            let wanted = *scroll - d;
            self.scroll = 0.0;
            self.scroll_by(wanted);
        }
    }

    #[allow(clippy::cast_precision_loss)]
    fn on_mouse_wheel(&mut self, delta: i32) -> bool {
        self.scroll_by(-(delta as f32) * 3.0 * self.line_h());
        true
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        vec![
            ("up/down".to_owned(), tr("SCROLL").to_owned()),
            ("lr".to_owned(), tr("ZOOM").to_owned()),
            (button_back().to_owned(), tr("CLOSE").to_owned()),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::test_lock;

    #[test]
    fn a_text_is_wrapped_scrolled_and_zoomed() {
        let _lock = test_lock::lock();
        // (the size of the screen is shared by the tests)
        crate::core::components::test_util::screen();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        let mut text = "first\r\n\n\tindented\n".to_owned();
        text += &"a line of words ".repeat(400);
        std::fs::write(&path, &text).unwrap();
        let mut v = GuiTextViewer::new("Notes", path.to_str().unwrap());
        assert_eq!(v.title, "NOTES");
        assert_eq!(&v.lines[..3], ["first", "", "    indented"]);
        let n = v.lines.len();
        assert!(n > 4, "{n}");
        v.scroll_by(1e9);
        assert!((v.scroll - v.max_scroll()).abs() < 0.01);
        v.zoom(1);
        assert!(v.lines.len() > n);
        for _ in 0..50 {
            v.zoom(1);
        }
        #[allow(clippy::cast_possible_truncation)]
        let most = (v.get_size().y * 0.08) as i32;
        assert_eq!(v.font.get_size(), most);
        v.scroll_by(-1e9);
        assert!(v.scroll.abs() < f32::EPSILON);
        v.on_mouse_click(1, true, 0, 500);
        v.on_mouse_move(0, 300);
        assert!((v.scroll - v.max_scroll().min(200.0)).abs() < 0.01);
        assert_eq!(v.on_mouse_click(1, false, 0, 300), Some(true));
    }

    #[test]
    fn a_missing_text_is_empty() {
        let _lock = test_lock::lock();
        let v = GuiTextViewer::new("x", "/nonexistent/x");
        assert_eq!(v.lines, [""]);
    }
}
