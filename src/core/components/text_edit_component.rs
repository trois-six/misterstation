//! Port of `es-core/src/components/TextEditComponent.{h,cpp}`.
//!
//! Used to enter text. The cursor is a byte offset into the UTF-8 text,
//! moved a character at a time with `Utils::String` cursors like ES.
//!
//! MiSTerStation addition (the owner's decision for password entry, not in
//! ES or Batocera): a password field ([`TextEditComponent::set_password`])
//! shows each character as a dot ([`PASSWORD_DOT`]), the last typed one in
//! clear for [`PASSWORD_REVEAL_MS`] milliseconds. The value is unchanged;
//! only what is drawn is masked. The reveal counts down in `update` with
//! the frame delta and asks the main loop for one wake-up when it ends
//! (`power_saver::wake_in`): no timer of its own. A field that is not a
//! password costs one `bool` test per text or cursor change.
//!
//! Batocera (with a `batocera` menu theme; ES's cursor with RetroPie
//! themes): the cursor blinks while editing (shown for the first half of
//! each [`BLINK_TIME`] period, always while it moves) and is shown at a
//! quarter of its opacity while not editing. The blink counts in `update`
//! with the frame delta and asks the main loop for a wake-up at each
//! change (`power_saver::wake_in`): no timer; a field that is not edited
//! changes nothing.

use std::cell::RefCell;
use std::rc::Rc;

use super::menu_theme::menu_theme;
use super::nine_patch_component::NinePatchComponent;
use crate::core::backend::keycodes::{
    SDLK_DELETE, SDLK_END, SDLK_ESCAPE, SDLK_HOME, SDLK_LEFT, SDLK_RETURN, SDLK_RIGHT,
};
use crate::core::gui_component::{self, GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{DEVICE_KEYBOARD, Input, InputConfig};
use crate::core::input_manager;
use crate::core::math::{Transform, Vec2, Vec2i, Vec3};
use crate::core::power_saver;
use crate::core::renderer;
use crate::core::resources::font::{
    DEFAULT_LINE_SPACING, FONT_PATH_LIGHT, Font, TextCache, font_size_medium,
};
use crate::core::utils::string_util;

const TEXT_PADDING_HORIZ: i32 = 10;
const TEXT_PADDING_VERT: i32 = 2;

const CURSOR_REPEAT_START_DELAY: i32 = 500;
const CURSOR_REPEAT_SPEED: i32 = 28; // lower is faster

/// Batocera's `BLINKTIME`: the cursor's blink period, in milliseconds.
pub const BLINK_TIME: i32 = 1000;

/// `std::string::npos` for [`TextEditComponent::set_cursor`].
pub const NPOS: usize = usize::MAX;

/// What a password field shows for each character.
pub const PASSWORD_DOT: char = '\u{2022}';

/// How long a password field shows the last typed character, in
/// milliseconds.
pub const PASSWORD_REVEAL_MS: i32 = 1000;

/// What a menu row shows for a password that is set (Batocera's mask, the
/// same whatever the password's length).
pub const PASSWORD_MASK: &str = "*********";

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

    /// A password field (MiSTerStation): the text is drawn masked.
    password: bool,
    /// The character a password field shows in clear: its byte offset in
    /// `text` and the milliseconds left.
    reveal: Option<(usize, i32)>,
    /// What a password field draws (empty otherwise).
    masked: String,

    /// The text color: the menu theme's `Text.color` (ES's `0x777777`).
    color: u32,
    /// The cursor color: the text color with a `batocera` menu theme
    /// (Batocera), else ES's black.
    cursor_color: u32,
    /// Batocera's cursor (a `batocera` menu theme): blinking, and shown
    /// faint while not editing.
    batocera_cursor: bool,
    /// `mBlinkTime` (Batocera): the time into the blink period.
    blink_time: i32,
}

impl Default for TextEditComponent {
    fn default() -> Self {
        Self::new()
    }
}

impl TextEditComponent {
    /// `TextEditComponent(window)`.
    ///
    /// Batocera: the menu theme's text-input images (`Icons`) and text
    /// color, the cursor in the text color (ES's images, grey and black by
    /// default).
    pub fn new() -> Self {
        let theme = menu_theme();
        let r#box = gui_component::make(NinePatchComponent::new(&theme.icons.textinput_ninepatch));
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
            password: false,
            reveal: None,
            masked: String::new(),
            color: theme.text_color,
            cursor_color: if theme.themed {
                theme.text_color
            } else {
                0x000000FF
            },
            // Batocera's blinking cursor: with a batocera theme, any theme on
            // a Batocera installation
            batocera_cursor: theme.themed || crate::core::installation::is_batocera(),
            blink_time: 0,
        };
        c.base.add_child(r#box);

        c.on_focus_lost();

        let h = c.font.get_height(DEFAULT_LINE_SPACING) + TEXT_PADDING_VERT as f32;
        c.set_size(4096.0, h);
        c
    }

    /// `isEditing`.
    #[cfg(test)]
    pub fn is_editing(&self) -> bool {
        self.editing
    }

    /// `getFont`.
    pub fn get_font(&self) -> &Rc<Font> {
        &self.font
    }

    /// Makes this a password field (MiSTerStation): every character is
    /// drawn as a dot, the last typed one in clear for a moment. The value
    /// is not changed.
    pub fn set_password(&mut self, password: bool) {
        if self.password == password {
            return;
        }
        self.password = password;
        self.reveal = None;
        if !password {
            self.masked = String::new();
        }
        self.on_text_changed();
        self.on_cursor_changed();
    }

    /// Whether this is a password field.
    #[cfg(test)]
    pub fn is_password(&self) -> bool {
        self.password
    }

    /// What is drawn: the text, or a password field's masked text.
    pub fn shown_text(&self) -> &str {
        if self.password {
            &self.masked
        } else {
            &self.text
        }
    }

    /// Shows the character before the cursor (the one just typed) in clear
    /// for [`PASSWORD_REVEAL_MS`], in a password field; nothing otherwise.
    pub fn reveal_typed(&mut self) {
        if !self.password {
            return;
        }
        self.reveal = self.text[..self.cursor]
            .chars()
            .next_back()
            .map(|c| (self.cursor - c.len_utf8(), PASSWORD_REVEAL_MS));
        if self.reveal.is_some() {
            // the main loop wakes up to mask it, even when idle
            power_saver::wake_in(PASSWORD_REVEAL_MS);
        }
        self.on_text_changed();
        self.on_cursor_changed();
    }

    /// Rebuilds `masked`: a dot per character, the revealed one in clear.
    fn update_masked(&mut self) {
        let reveal = self.reveal.map(|(at, _)| at);
        self.masked.clear();
        for (i, c) in self.text.char_indices() {
            self.masked
                .push(if Some(i) == reveal { c } else { PASSWORD_DOT });
        }
    }

    /// The cursor's byte offset in [`shown_text`](Self::shown_text).
    fn shown_cursor(&self) -> usize {
        if !self.password {
            return self.cursor;
        }
        let reveal = self.reveal.map(|(at, _)| at);
        self.text[..self.cursor]
            .char_indices()
            .map(|(i, c)| {
                if Some(i) == reveal {
                    c.len_utf8()
                } else {
                    PASSWORD_DOT.len_utf8()
                }
            })
            .sum()
    }

    /// Counts a password field's reveal down; masks the character once it
    /// is over.
    fn update_reveal(&mut self, delta_time: i32) {
        let Some((_, left)) = &mut self.reveal else {
            return;
        };
        *left -= delta_time;
        if *left <= 0 {
            self.reveal = None;
            self.on_text_changed();
            self.on_cursor_changed();
        }
    }

    /// `startEditing`.
    fn start_editing(&mut self) {
        input_manager::start_text_input();
        self.editing = true;
        self.update_help_prompts();
        self.wake_for_blink();
    }

    /// Whether the cursor shows now: ES, while editing; Batocera, while
    /// not editing (faint), and while editing in the first half of the
    /// blink period or while it moves.
    pub fn cursor_shown(&self) -> bool {
        if !self.batocera_cursor {
            return self.editing;
        }
        !self.editing || self.blink_time < BLINK_TIME / 2 || self.cursor_repeat_dir != 0
    }

    /// The main loop wakes up for the blink's next change while editing
    /// (Batocera's cursor), even when idle.
    fn wake_for_blink(&self) {
        if self.batocera_cursor && self.editing {
            power_saver::wake_in(BLINK_TIME / 2 - self.blink_time % (BLINK_TIME / 2));
        }
    }

    /// Batocera's `update` blink count.
    fn update_blink(&mut self, delta_time: i32) {
        let half = BLINK_TIME / 2;
        let shown = self.blink_time < half;
        self.blink_time += delta_time;
        if self.blink_time >= BLINK_TIME {
            self.blink_time = 0;
        }
        if shown != (self.blink_time < half) {
            self.wake_for_blink();
        }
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
    #[cfg(test)]
    pub fn scroll_offset(&self) -> Vec2 {
        self.scroll_offset
    }

    /// `onTextChanged`.
    fn on_text_changed(&mut self) {
        if self.password {
            // a revealed character the text no longer has
            if self
                .reveal
                .is_some_and(|(at, _)| at >= self.text.len() || !self.text.is_char_boundary(at))
            {
                self.reveal = None;
            }
            self.update_masked();
        }

        let color = (self.color & 0xFFFFFF00) | u32::from(self.get_opacity());
        let text = self.shown_text();
        let cache = if self.is_multiline() {
            let wrapped_text = self.font.wrap_text(text, self.get_text_area_size().x);
            self.font
                .build_text_cache_at(&wrapped_text, 0.0, 0.0, color)
        } else {
            self.font.build_text_cache_at(text, 0.0, 0.0, color)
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
        let text = self.shown_text();
        let cursor = self.shown_cursor();
        if self.is_multiline() {
            let text_size = self.font.get_wrapped_text_cursor_offset(
                text,
                self.get_text_area_size().x,
                cursor,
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
                .size_text(substr(text, cursor), DEFAULT_LINE_SPACING);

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
        let text = self.shown_text();
        let cursor = self.shown_cursor();
        let p = if self.is_multiline() {
            self.font.get_wrapped_text_cursor_offset(
                text,
                self.get_text_area_size().x,
                cursor,
                DEFAULT_LINE_SPACING,
            )
        } else {
            let mut p = self
                .font
                .size_text(substr(text, cursor), DEFAULT_LINE_SPACING);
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
            .set_image_path(&menu_theme().icons.textinput_ninepatch_active);
    }

    fn on_focus_lost(&mut self) {
        self.focused = false;
        self.r#box
            .borrow_mut()
            .set_image_path(&menu_theme().icons.textinput_ninepatch);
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
        self.reveal = None;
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
                self.reveal = None;
            } else {
                self.text.insert_str(self.cursor, text);
                self.cursor += text.len();
                // a password field shows what was typed for a moment
                if self.password {
                    self.reveal_typed();
                    return;
                }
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

        if (config.is_mapped_to(crate::core::input_config::button_ok(), input)
            || (keyboard && input.id == SDLK_RETURN))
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
                || (!keyboard
                    && config.is_mapped_to(crate::core::input_config::button_back(), input))
            {
                self.stop_editing();
                return true;
            }

            if (!keyboard && config.is_mapped_like("up", input))
                || (!keyboard && config.is_mapped_like("down", input))
            {
                // up and down: nothing yet (ES leaves both as "TODO")
            } else if cursor_left || cursor_right {
                // Batocera: the blink starts again, the cursor shown
                if self.batocera_cursor {
                    self.blink_time = 0;
                    self.wake_for_blink();
                }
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
        if self.batocera_cursor {
            self.update_blink(delta_time);
        }
        self.update_cursor_repeat(delta_time);
        self.update_reveal(delta_time);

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
        if self.cursor_shown() {
            let cursor_pos = self.render_cursor_pos();

            let font_height = self.font.get_height(DEFAULT_LINE_SPACING);
            let cursor_height = font_height * 0.8;
            let color = if !self.batocera_cursor {
                self.cursor_color
            } else if self.editing {
                // Batocera: the text color at the component's opacity
                (self.cursor_color & 0xFFFFFF00) | u32::from(self.get_opacity())
            } else {
                // a quarter of it while not editing
                (self.cursor_color & 0xFFFFFF00)
                    | u32::from((f32::from(self.get_opacity()) * 0.25) as u8)
            };
            renderer::draw_rect(
                cursor_pos.x,
                cursor_pos.y + (font_height - cursor_height) / 2.0,
                2.0,
                cursor_height,
                color,
                color,
            );
        }
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        let mut prompts = Vec::new();
        if self.editing {
            prompts.push(("up/down/left/right".to_owned(), "move cursor".to_owned()));
            prompts.push((
                crate::core::input_config::button_back().to_owned(),
                "stop editing".to_owned(),
            ));
        } else {
            prompts.push((
                crate::core::input_config::button_ok().to_owned(),
                "edit".to_owned(),
            ));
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
    fn a_password_shows_dots_and_the_last_typed_character_for_a_second() {
        let _lock = test_util::settings_lock();
        let cfg = keyboard();
        let dot = PASSWORD_DOT.to_string();
        let dots = |n| dot.repeat(n);
        let mut t = editing(400.0);
        t.set_value("pw");
        t.set_cursor(NPOS);
        assert_eq!(t.shown_text(), "pw");
        t.set_password(true);
        assert!(t.is_password());
        // a value set from outside is masked at once
        assert_eq!(t.shown_text(), dots(2));
        assert_eq!(t.get_value(), "pw");

        // the character typed shows, the cursor after it
        t.text_input("é");
        assert_eq!(t.get_value(), "pwé");
        assert_eq!(t.shown_text(), format!("{}é", dots(2)));
        assert_eq!(t.shown_cursor(), t.shown_text().len());
        let typed_x = t.render_cursor_pos().x;
        let shown = t
            .font
            .size_text(&format!("{}é", dots(2)), DEFAULT_LINE_SPACING);
        assert_eq!(typed_x, shown.x);
        // the text cache draws what is shown
        assert_eq!(
            t.text_cache
                .as_ref()
                .unwrap()
                .vertex_lists()
                .map(|v| v.len())
                .sum::<usize>(),
            t.font
                .build_text_cache_at(t.shown_text(), 0.0, 0.0, 0x777777FF)
                .vertex_lists()
                .map(|v| v.len())
                .sum::<usize>()
        );

        // masked after 1000 ms of frames, not before
        t.update(999);
        assert_eq!(t.shown_text(), format!("{}é", dots(2)));
        t.update(1);
        assert_eq!(t.shown_text(), dots(3));
        // the cursor moved with the narrower dot
        assert_eq!(
            t.render_cursor_pos().x,
            t.font.size_text(&dots(3), DEFAULT_LINE_SPACING).x
        );
        assert!(t.reveal.is_none());

        // typing in the middle shows that character; moving keeps it
        t.input(&cfg, key(SDLK_LEFT, 1));
        t.input(&cfg, key(SDLK_LEFT, 0));
        t.text_input("x");
        assert_eq!(t.get_value(), "pwxé");
        assert_eq!(t.shown_text(), format!("{}x{}", dots(2), dot));
        assert_eq!(t.shown_cursor(), 2 * dot.len() + 1);
        t.input(&cfg, key(SDLK_HOME, 1));
        assert_eq!(t.shown_text(), format!("{}x{}", dots(2), dot));
        assert_eq!(t.shown_cursor(), 0);
        // the next character replaces the reveal and restarts it
        t.update(600);
        t.text_input("y");
        assert_eq!(t.shown_text(), format!("y{}{}", dots(2), dots(2)));
        t.update(600);
        assert_eq!(t.shown_text(), format!("y{}", dots(4)));
        t.update(400);
        assert_eq!(t.shown_text(), dots(5));

        // deleting masks at once
        t.input(&cfg, key(SDLK_END, 1));
        t.text_input("z");
        t.text_input("\x08");
        assert_eq!(t.get_value(), "ypwxé");
        assert_eq!(t.shown_text(), dots(5));
        // a new value masks at once
        t.text_input("z");
        t.set_value("ab");
        assert_eq!(t.shown_text(), dots(2));
        t.update(5000);
        assert_eq!(t.shown_text(), dots(2));

        // off again: the text in clear, nothing kept
        t.text_input("c");
        t.set_password(false);
        assert_eq!(t.shown_text(), "abc");
        assert!(t.masked.is_empty() && t.reveal.is_none());
        t.text_input("d");
        assert_eq!(t.shown_text(), "abcd");
        input_manager::start_text_input();
    }

    #[test]
    fn a_reveal_wakes_the_idle_main_loop_once() {
        let _lock = test_util::settings_lock();
        let mut t = editing(400.0);
        t.set_password(true);
        // nothing to count down before a character is typed
        t.update(16);
        assert!(t.reveal.is_none());
        t.text_input("a");
        // the next wait for events ends by the time the reveal is over
        assert!((0..=PASSWORD_REVEAL_MS).contains(&power_saver::get_timeout()));
        t.update(PASSWORD_REVEAL_MS);
        assert_eq!(t.shown_text(), PASSWORD_DOT.to_string());
        // a field that is not a password reveals nothing
        let mut plain = editing(400.0);
        plain.text_input("a");
        plain.reveal_typed();
        assert!(plain.reveal.is_none());
        assert_eq!(plain.shown_text(), "a");
        input_manager::start_text_input();
    }

    #[test]
    fn a_multi_line_password_wraps_its_dots() {
        let _lock = test_util::settings_lock();
        let cfg = keyboard();
        test_util::screen();
        let mut m = TextEditComponent::new();
        let h = m.font.get_height(DEFAULT_LINE_SPACING);
        m.set_size(60.0, h * 3.0);
        m.set_password(true);
        m.on_focus_gained();
        m.input(&cfg, key(SDLK_RETURN, 1));
        m.text_input("abcdefghijklmnop");
        m.update(PASSWORD_REVEAL_MS);
        let shown = m.shown_text().to_owned();
        assert_eq!(shown, PASSWORD_DOT.to_string().repeat(16));
        // the cursor is placed in the wrapped dots
        let area = m.get_text_area_size().x;
        assert_eq!(
            m.render_cursor_pos(),
            m.font
                .get_wrapped_text_cursor_offset(&shown, area, shown.len(), DEFAULT_LINE_SPACING)
        );
        input_manager::start_text_input();
    }

    #[test]
    fn batocera_cursor_blinks_while_editing_and_is_faint_otherwise() {
        use crate::core::components::menu_theme::{MenuTheme, set_menu_theme};
        let _lock = test_util::settings_lock();
        let rec = Recorder::install(1280, 720);
        set_menu_theme(Some(MenuTheme {
            themed: true,
            text_color: 0x969696FF,
            ..MenuTheme::default()
        }));
        let mut t = TextEditComponent::new();
        let h = t.get_size().y;
        t.set_size(200.0, h);
        let cursor = |t: &mut TextEditComponent| {
            t.render(&Transform::IDENTITY);
            rec.frame()
                .iter()
                .rev()
                .find(|c| c.texture.is_none() && c.verts[0].pos.y > 0.0)
                .map(|c| c.verts[0].col)
        };

        // not editing: a quarter of the opacity
        assert!(t.cursor_shown());
        assert_eq!(cursor(&mut t), Some(0x9696963F));

        t.on_focus_gained();
        let kb = keyboard();
        assert!(t.input(&kb, key(SDLK_a, 1)));
        assert!(t.is_editing());
        assert_eq!(cursor(&mut t), Some(0x969696FF));
        // hidden in the second half of the period, shown again after it
        t.update(499);
        assert!(t.cursor_shown());
        t.update(1);
        assert!(!t.cursor_shown());
        assert_eq!(cursor(&mut t), None);
        t.update(499);
        assert!(!t.cursor_shown());
        t.update(1);
        assert!(t.cursor_shown());
        // moving it shows it at once
        t.update(600);
        assert!(!t.cursor_shown());
        let pad = joystick();
        assert!(t.input(&pad, Input::new(0, InputType::Hat, 0, 8, true)));
        assert!(t.cursor_shown());
        t.input(&pad, Input::new(0, InputType::Hat, 0, 0, true));

        set_menu_theme(None);
        input_manager::start_text_input();
    }

    #[test]
    fn es_cursor_shows_only_while_editing_and_never_blinks() {
        use crate::core::components::menu_theme::set_menu_theme;
        let _lock = test_util::settings_lock();
        set_menu_theme(None);
        let mut t = editing(200.0);
        assert!(t.cursor_shown());
        t.update(700);
        assert!(t.cursor_shown());
        let kb = keyboard();
        t.input(&kb, key(SDLK_ESCAPE, 1));
        assert!(!t.is_editing());
        assert!(!t.cursor_shown());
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
