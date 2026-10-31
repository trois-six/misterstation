//! Port of `es-core/src/components/TextEditComponent.{h,cpp}`.
//!
//! Used to enter text. The cursor is a byte offset into the UTF-8 text,
//! moved a character at a time with `Utils::String` cursors like ES.

use std::cell::RefCell;
use std::rc::Rc;

use super::nine_patch_component::NinePatchComponent;
use crate::core::backend::keycodes::{
    SDLK_DELETE, SDLK_END, SDLK_ESCAPE, SDLK_HOME, SDLK_LEFT, SDLK_RETURN, SDLK_RIGHT,
};
use crate::core::gui_component::{self, GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{DEVICE_KEYBOARD, Input, InputConfig};
use crate::core::input_manager;
use crate::core::math::{Transform, Vec2, Vec2i, Vec3};
use crate::core::renderer;
use crate::core::resources::font::{
    DEFAULT_LINE_SPACING, FONT_PATH_LIGHT, Font, TextCache, font_size_medium,
};
use crate::core::utils::string_util;

const TEXT_PADDING_HORIZ: i32 = 10;
const TEXT_PADDING_VERT: i32 = 2;

const CURSOR_REPEAT_START_DELAY: i32 = 500;
const CURSOR_REPEAT_SPEED: i32 = 28; // lower is faster

/// `std::string::npos` for [`TextEditComponent::set_cursor`].
pub const NPOS: usize = usize::MAX;

/// `mText.substr(0, n)`: the first `n` bytes (all of them past the end).
/// A cut multi-byte character is left out (a Rust string can't hold half
/// of one); cursors only land on character boundaries anyway.
fn substr(text: &str, n: usize) -> &str {
    let mut n = n.min(text.len());
    while !text.is_char_boundary(n) {
        n -= 1;
    }
    &text[..n]
}

/// `class TextEditComponent`.
pub struct TextEditComponent {
    base: GuiComponentBase,

    text: String,
    focused: bool,
    editing: bool,
    /// cursor position in characters (a byte offset, like ES)
    cursor: usize,

    cursor_repeat_timer: i32,
    cursor_repeat_dir: i32,

    scroll_offset: Vec2,

    r#box: Rc<RefCell<NinePatchComponent>>,

    font: Rc<Font>,
    text_cache: Option<TextCache>,

    /// The cursor position `render` draws at, computed on first use after
    /// a text or cursor change (ES measures it every frame).
    cursor_pos: Option<Vec2>,
}

impl Default for TextEditComponent {
    fn default() -> Self {
        Self::new()
    }
}

impl TextEditComponent {
    /// `TextEditComponent(window)`.
    pub fn new() -> Self {
        let r#box = gui_component::make(NinePatchComponent::new(":/textinput_ninepatch.png"));
        let mut c = Self {
            base: GuiComponentBase::new(),
            text: String::new(),
            focused: false,
            editing: false,
            cursor: 0,
            // ES leaves it uninitialized; it is set before every use.
            cursor_repeat_timer: 0,
            cursor_repeat_dir: 0,
            scroll_offset: Vec2::new(0.0, 0.0),
            r#box: r#box.clone(),
            font: Font::get(font_size_medium() as i32, FONT_PATH_LIGHT),
            text_cache: None,
            cursor_pos: None,
        };
        c.base.add_child(r#box);

        c.on_focus_lost();

        let h = c.font.get_height(DEFAULT_LINE_SPACING) + TEXT_PADDING_VERT as f32;
        c.set_size(4096.0, h);
        c
    }

    /// `isEditing`.
    pub fn is_editing(&self) -> bool {
        self.editing
    }

    /// `getFont`.
    pub fn get_font(&self) -> &Rc<Font> {
        &self.font
    }

    /// `startEditing`.
    fn start_editing(&mut self) {
        input_manager::start_text_input();
        self.editing = true;
        self.update_help_prompts();
    }

    /// `stopEditing`.
    fn stop_editing(&mut self) {
        input_manager::stop_text_input();
        self.editing = false;
        self.update_help_prompts();
    }

    /// `updateCursorRepeat`.
    fn update_cursor_repeat(&mut self, delta_time: i32) {
        if self.cursor_repeat_dir == 0 {
            return;
        }

        self.cursor_repeat_timer += delta_time;
        while self.cursor_repeat_timer >= CURSOR_REPEAT_SPEED {
            self.move_cursor(self.cursor_repeat_dir);
            self.cursor_repeat_timer -= CURSOR_REPEAT_SPEED;
        }
    }

    /// `moveCursor`.
    fn move_cursor(&mut self, amt: i32) {
        self.cursor = string_util::move_cursor(&self.text, self.cursor, amt);
        self.on_cursor_changed();
    }

    /// `setCursor`: `NPOS` puts it at the end.
    ///
    /// Positions past the end or inside a multi-byte character are moved
    /// back to the end / the character's start (ES would later insert
    /// there, throwing or producing invalid UTF-8).
    pub fn set_cursor(&mut self, pos: usize) {
        self.cursor = if pos == NPOS {
            self.text.len()
        } else {
            substr(&self.text, pos).len()
        };

        self.move_cursor(0);
    }

    /// `mCursor`: the cursor's byte offset.
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// `mScrollOffset`.
    pub fn scroll_offset(&self) -> Vec2 {
        self.scroll_offset
    }

    /// `onTextChanged`.
    fn on_text_changed(&mut self) {
        let color = 0x77777700 | u32::from(self.get_opacity());
        let cache = if self.is_multiline() {
            let wrapped_text = self.font.wrap_text(&self.text, self.get_text_area_size().x);
            self.font
                .build_text_cache_at(&wrapped_text, 0.0, 0.0, color)
        } else {
            self.font.build_text_cache_at(&self.text, 0.0, 0.0, color)
        };
        self.text_cache = Some(cache);

        if self.cursor > self.text.len() {
            self.cursor = self.text.len();
        }
        self.cursor_pos = None;
    }

    /// `onCursorChanged`.
    fn on_cursor_changed(&mut self) {
        self.cursor_pos = None;
        if self.is_multiline() {
            let text_size = self.font.get_wrapped_text_cursor_offset(
                &self.text,
                self.get_text_area_size().x,
                self.cursor,
                DEFAULT_LINE_SPACING,
            );

            let area = self.get_text_area_size();
            let font_height = self.font.get_height(DEFAULT_LINE_SPACING);
            if self.scroll_offset.y + area.y < text_size.y + font_height {
                //need to scroll down?
                self.scroll_offset.y = text_size.y - area.y + font_height;
            } else if self.scroll_offset.y > text_size.y {
                //need to scroll up?
                self.scroll_offset.y = text_size.y;
            }
        } else {
            let cursor_pos = self
                .font
                .size_text(substr(&self.text, self.cursor), DEFAULT_LINE_SPACING);

            let area = self.get_text_area_size();
            if self.scroll_offset.x + area.x < cursor_pos.x {
                self.scroll_offset.x = cursor_pos.x - area.x;
            } else if self.scroll_offset.x > cursor_pos.x {
                self.scroll_offset.x = cursor_pos.x;
            }
        }
    }

    /// `isMultiline`.
    fn is_multiline(&self) -> bool {
        self.get_size().y > self.font.get_height(DEFAULT_LINE_SPACING) * 1.25
    }

    /// `getTextAreaPos`.
    fn get_text_area_pos(&self) -> Vec2 {
        Vec2::new(
            TEXT_PADDING_HORIZ as f32 / 2.0,
            TEXT_PADDING_VERT as f32 / 2.0,
        )
    }

    /// `getTextAreaSize`.
    fn get_text_area_size(&self) -> Vec2 {
        let size = self.base.size();
        Vec2::new(
            size.x - TEXT_PADDING_HORIZ as f32,
            size.y - TEXT_PADDING_VERT as f32,
        )
    }

    /// The cursor position drawn by `render` (cached, see `cursor_pos`).
    fn render_cursor_pos(&mut self) -> Vec2 {
        if let Some(p) = self.cursor_pos {
            return p;
        }
        let p = if self.is_multiline() {
            self.font.get_wrapped_text_cursor_offset(
                &self.text,
                self.get_text_area_size().x,
                self.cursor,
                DEFAULT_LINE_SPACING,
            )
        } else {
            let mut p = self
                .font
                .size_text(substr(&self.text, self.cursor), DEFAULT_LINE_SPACING);
            p.y = 0.0;
            p
        };
        self.cursor_pos = Some(p);
        p
    }
}

impl GuiComponent for TextEditComponent {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn on_focus_gained(&mut self) {
        self.focused = true;
        self.r#box
            .borrow_mut()
            .set_image_path(":/textinput_ninepatch_active.png");
    }

    fn on_focus_lost(&mut self) {
        self.focused = false;
        self.r#box
            .borrow_mut()
            .set_image_path(":/textinput_ninepatch.png");
    }

    fn on_size_changed(&mut self) {
        let size = self.base.size();
        self.r#box.borrow_mut().fit_to(
            size,
            Vec3::ZERO,
            Vec2::new(-34.0, -32.0 - TEXT_PADDING_VERT as f32),
        );
        self.on_text_changed(); // wrap point probably changed
    }

    fn set_value(&mut self, val: &str) {
        self.text = val.to_owned();
        self.on_text_changed();
    }

    fn get_value(&self) -> String {
        self.text.clone()
    }

    /// ES quirk: the text and cursor are refreshed even when not editing.
    fn text_input(&mut self, text: &str) {
        if self.editing {
            self.cursor_repeat_dir = 0;
            if text.as_bytes().first() == Some(&b'\x08') {
                if self.cursor > 0 {
                    let new_cursor = string_util::prev_cursor(&self.text, self.cursor);
                    self.text.replace_range(new_cursor..self.cursor, "");
                    self.cursor = new_cursor;
                }
            } else {
                self.text.insert_str(self.cursor, text);
                self.cursor += text.len();
            }
        }

        self.on_text_changed();
        self.on_cursor_changed();
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        let keyboard = config.get_device_id() == DEVICE_KEYBOARD;
        let cursor_left = (!keyboard && config.is_mapped_like("left", input))
            || (keyboard && input.id == SDLK_LEFT);
        let cursor_right = (!keyboard && config.is_mapped_like("right", input))
            || (keyboard && input.id == SDLK_RIGHT);

        if input.value == 0 {
            if cursor_left || cursor_right {
                self.cursor_repeat_dir = 0;
            }

            return false;
        }

        if (config.is_mapped_to("a", input) || (keyboard && input.id == SDLK_RETURN))
            && self.focused
            && !self.editing
        {
            self.start_editing();
            return true;
        }

        if self.editing {
            if keyboard && input.id == SDLK_RETURN {
                if self.is_multiline() {
                    self.text_input("\n");
                } else {
                    self.stop_editing();
                }

                return true;
            }

            if (keyboard && input.id == SDLK_ESCAPE)
                || (!keyboard && config.is_mapped_to("b", input))
            {
                self.stop_editing();
                return true;
            }

            if (!keyboard && config.is_mapped_like("up", input))
                || (!keyboard && config.is_mapped_like("down", input))
            {
                // up and down: nothing yet (ES leaves both as "TODO")
            } else if cursor_left || cursor_right {
                self.cursor_repeat_dir = if cursor_left { -1 } else { 1 };
                self.cursor_repeat_timer = -(CURSOR_REPEAT_START_DELAY - CURSOR_REPEAT_SPEED);
                self.move_cursor(self.cursor_repeat_dir);
            } else if keyboard {
                match input.id {
                    SDLK_HOME => self.set_cursor(0),
                    SDLK_END => self.set_cursor(NPOS),
                    SDLK_DELETE if self.cursor < self.text.len() => {
                        // Fake as Backspace one char to the right
                        self.move_cursor(1);
                        self.text_input("\x08");
                    }
                    _ => {}
                }
            }

            //consume all input when editing text
            return true;
        }

        false
    }

    fn update(&mut self, delta_time: i32) {
        self.update_cursor_repeat(delta_time);

        // GuiComponent::update
        self.base.update_self(delta_time);
        self.base.update_children(delta_time);
    }

    fn render(&mut self, parent_trans: &Transform) {
        // ES quirk: getTransform() * parentTrans (operands swapped).
        let mut trans = self.get_transform() * *parent_trans;
        self.base.render_children(&trans);

        // text + cursor rendering
        // offset into our "text area" (padding)
        let area_pos = self.get_text_area_pos();
        trans.set_translation(trans.translation() + Vec3::new(area_pos.x, area_pos.y, 0.0));

        let t = trans.translation();
        let clip_pos = Vec2i::new(t.x as i32, t.y as i32);
        let area_size = self.get_text_area_size();
        let dim_scaled = trans * Vec3::new(area_size.x, area_size.y, 0.0); // use "text area" size for clipping
        let clip_dim = Vec2i::new((dim_scaled.x - t.x) as i32, (dim_scaled.y - t.y) as i32);
        renderer::push_clip_rect(clip_pos, clip_dim);

        trans.translate(Vec3::new(-self.scroll_offset.x, -self.scroll_offset.y, 0.0));
        renderer::set_matrix(&trans);

        if let Some(cache) = &self.text_cache {
            self.font.render_text_cache(Some(cache));
        }

        // pop the clip early to allow the cursor to be drawn outside of the "text area"
        renderer::pop_clip_rect();

        // draw cursor
        if self.editing {
            let cursor_pos = self.render_cursor_pos();

            let font_height = self.font.get_height(DEFAULT_LINE_SPACING);
            let cursor_height = font_height * 0.8;
            renderer::draw_rect(
                cursor_pos.x,
                cursor_pos.y + (font_height - cursor_height) / 2.0,
                2.0,
                cursor_height,
                0x000000FF,
                0x000000FF,
            );
        }
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        let mut prompts = Vec::new();
        if self.editing {
            prompts.push(("up/down/left/right".to_owned(), "move cursor".to_owned()));
            prompts.push(("b".to_owned(), "stop editing".to_owned()));
        } else {
            prompts.push(("a".to_owned(), "edit".to_owned()));
        }
        prompts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::backend::keycodes::SDLK_a;
    use crate::core::components::test_util::{self, Recorder};
    use crate::core::input_config::InputType;

    fn keyboard() -> InputConfig {
        let c = InputConfig::new(DEVICE_KEYBOARD, "Keyboard", "-1");
        c.map_input(
            "a",
            Input::new(DEVICE_KEYBOARD, InputType::Key, SDLK_a, 1, true),
        );
        c
    }

    fn joystick() -> InputConfig {
        let c = InputConfig::new(0, "Pad", "guid");
        c.map_input("a", Input::new(0, InputType::Button, 0, 1, true));
        c.map_input("b", Input::new(0, InputType::Button, 1, 1, true));
        c.map_input("left", Input::new(0, InputType::Hat, 0, 8, true));
        c.map_input("right", Input::new(0, InputType::Hat, 0, 2, true));
        c
    }

    fn key(id: i32, value: i32) -> Input {
        Input::new(DEVICE_KEYBOARD, InputType::Key, id, value, true)
    }

    fn editing(w: f32) -> TextEditComponent {
        test_util::screen();
        let mut t = TextEditComponent::new();
        let h = t.get_size().y;
        t.set_size(w, h);
        t.on_focus_gained();
        assert!(t.input(&keyboard(), key(SDLK_RETURN, 1)));
        assert!(t.is_editing());
        t
    }

    #[test]
    fn utf8_editing_moves_by_characters() {
        let _lock = test_util::settings_lock();
        let cfg = keyboard();
        let mut t = editing(400.0);
        assert!(input_manager::is_text_input_active());
        t.text_input("h");
        t.text_input("é");
        t.text_input("€");
        assert_eq!(t.get_value(), "hé€");
        assert_eq!(t.cursor(), 6);

        // left moves a whole character
        t.input(&cfg, key(SDLK_LEFT, 1));
        assert_eq!(t.cursor(), 3);
        t.input(&cfg, key(SDLK_LEFT, 0));
        // backspace removes "é"
        t.text_input("\x08");
        assert_eq!(t.get_value(), "h€");
        assert_eq!(t.cursor(), 1);
        // delete removes the character on the right
        t.input(&cfg, key(SDLK_DELETE, 1));
        assert_eq!(t.get_value(), "h");
        assert_eq!(t.cursor(), 1);
        t.input(&cfg, key(SDLK_DELETE, 1));
        assert_eq!(t.get_value(), "h");
        t.input(&cfg, key(SDLK_HOME, 1));
        assert_eq!(t.cursor(), 0);
        t.text_input("\x08");
        assert_eq!(t.get_value(), "h");
        t.text_input("ä");
        t.input(&cfg, key(SDLK_END, 1));
        assert_eq!(t.cursor(), 3);
        assert_eq!(t.get_value(), "äh");

        // inside a character / past the end
        t.set_cursor(1);
        assert_eq!(t.cursor(), 0);
        t.set_cursor(99);
        assert_eq!(t.cursor(), 3);

        // the text cache is gray with the component opacity
        let cache = t.text_cache.as_ref().unwrap();
        assert_eq!(cache.vertex_lists().next().unwrap()[0].col, 0x777777FF);

        // single line: return stops editing
        t.input(&cfg, key(SDLK_RETURN, 1));
        assert!(!t.is_editing());
        assert!(!input_manager::is_text_input_active());
        // not editing: typing doesn't change the text
        t.text_input("x");
        assert_eq!(t.get_value(), "äh");
        input_manager::start_text_input();
    }

    #[test]
    fn a_starts_editing_only_when_focused_and_b_stops() {
        let _lock = test_util::settings_lock();
        test_util::screen();
        let pad = joystick();
        let mut t = TextEditComponent::new();
        let a = Input::new(0, InputType::Button, 0, 1, true);
        let b = Input::new(0, InputType::Button, 1, 1, true);
        assert!(!t.input(&pad, a));
        assert_eq!(t.get_help_prompts(), vec![("a".into(), "edit".into())]);
        t.on_focus_gained();
        assert!(t.input(&pad, a));
        assert!(t.is_editing());
        assert_eq!(
            t.get_help_prompts(),
            vec![
                ("up/down/left/right".into(), "move cursor".into()),
                ("b".into(), "stop editing".into())
            ]
        );
        // editing consumes everything
        assert!(t.input(&pad, Input::new(0, InputType::Button, 7, 1, true)));
        assert!(t.input(&pad, b));
        assert!(!t.is_editing());
        input_manager::start_text_input();
    }

    #[test]
    fn cursor_repeat_after_500ms_then_every_28ms() {
        let _lock = test_util::settings_lock();
        let pad = joystick();
        let mut t = editing(400.0);
        t.text_input("abcdefghijklmnop");
        t.set_cursor(0);
        let right = Input::new(0, InputType::Hat, 0, 2, true);
        assert!(t.input(&pad, right));
        assert_eq!(t.cursor(), 1);
        t.update(471);
        assert_eq!(t.cursor(), 1);
        t.update(1 + 27);
        assert_eq!(t.cursor(), 1);
        t.update(1);
        assert_eq!(t.cursor(), 2);
        t.update(56);
        assert_eq!(t.cursor(), 4);
        // release (centered hat)
        assert!(!t.input(&pad, Input::new(0, InputType::Hat, 0, 0, true)));
        t.update(1000);
        assert_eq!(t.cursor(), 4);
        input_manager::start_text_input();
    }

    #[test]
    fn single_line_scrolls_to_the_cursor_and_multiline_inserts_newlines() {
        let _lock = test_util::settings_lock();
        let cfg = keyboard();
        let mut t = editing(60.0);
        t.text_input("WWWWWWWWWW");
        let w = t.font.size_text("WWWWWWWWWW", 1.5).x;
        assert_eq!(t.scroll_offset().x, w - 50.0);
        t.input(&cfg, key(SDLK_HOME, 1));
        assert_eq!(t.scroll_offset().x, 0.0);

        // multiline: return inserts a newline
        let mut m = TextEditComponent::new();
        let h = m.font.get_height(1.5);
        m.set_size(300.0, h * 3.0);
        m.on_focus_gained();
        m.input(&cfg, key(SDLK_RETURN, 1));
        m.text_input("a");
        assert!(m.input(&cfg, key(SDLK_RETURN, 1)));
        assert!(m.is_editing());
        assert_eq!(m.get_value(), "a\n");
        m.text_input("b\nc\nd");
        // scrolled so the cursor line is visible
        let y = 3.0 * h; // three newlines before the cursor
        assert_eq!(m.scroll_offset().y, y - (h * 3.0 - 2.0) + h);
        input_manager::start_text_input();
    }

    #[test]
    fn render_clips_text_and_draws_the_cursor() {
        let _lock = test_util::settings_lock();
        let rec = Recorder::install(1280, 720);
        let mut t = editing(200.0);
        t.set_position(100.0, 50.0, 0.0);
        t.text_input("ab");
        t.render(&Transform::IDENTITY);
        let cmds = rec.frame();
        let text = cmds
            .iter()
            .find(|c| c.texture.is_some() && c.verts[0].col == 0x777777FF)
            .unwrap();
        // text area: 5px / 1px padding
        let h = t.get_size().y;
        assert_eq!(
            text.clip,
            renderer::Rect::new(105, 51, 190, (h - 2.0) as i32)
        );
        let cursor = cmds.last().unwrap();
        assert_eq!(cursor.verts[0].col, 0x000000FF);
        let x = 105.0 + t.font.size_text("ab", 1.5).x;
        assert_eq!(cursor.verts[0].pos.x, x.round());
        input_manager::start_text_input();
    }
}
