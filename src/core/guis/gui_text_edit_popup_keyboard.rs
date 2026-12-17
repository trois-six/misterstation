//! The on-screen keyboard: a text entry popup driven with a gamepad.
//!
//! Not an ES file: re-implemented from the behavior of Batocera's
//! `GuiTextEditPopupKeyboard` (feature P6 of the Batocera inventory). It
//! replaces ES's text entry popup everywhere: callers keep building a
//! [`GuiTextEditPopup`](super::gui_text_edit_popup::GuiTextEditPopup),
//! which builds this keyboard (see its factory).
//!
//! Layout: a title, the text field, then a 13x5 key grid in the layout of
//! the language (`system.language`): Batocera's US, French AZERTY and
//! Korean 2-set, and MiSTerStation's German, Spanish, Italian, Portuguese
//! (Portugal, Brazil) and Japanese kana (tables in [`layouts`]), with four
//! layers: plain, SHIFT, ALT GR and ALT GR + SHIFT. The last row holds
//! SHIFT, SPACE, RESET (accept an empty text) and CANCEL; DEL and OK sit
//! on the right. The pad shortcuts: L deletes, R adds a space, Y toggles
//! SHIFT, X resets, START accepts, B cancels. Moving past the left or
//! right edge of the keyboard wraps to the other side; down from the last
//! row goes to the text field, up from the text field to the keyboard.
//! A physical keyboard types into the text field as in ES's popup.
//! For a password (`GuiTextEditPopup::with_password`) the text field shows
//! dots, the character just typed in clear for a moment.
//!
//! Cost: built when opened (about 55 keys, each a nine-patch and a text
//! cache), dropped when closed; nothing exists while no text is edited.
//! Changing layer rebuilds the labels' text caches on the next frame,
//! like Batocera.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::core::backend::keycodes::SDLK_ESCAPE;
use crate::core::components::component_grid::ComponentGrid;
use crate::core::components::component_grid::grid_flags::{BORDER_TOP, UpdateType};
use crate::core::components::menu_component::MenuFrameShader;
use crate::core::components::menu_theme::{MenuTheme, apply_color_opacity, menu_theme};
use crate::core::components::nine_patch_component::NinePatchComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::components::text_edit_component::TextEditComponent;
use crate::core::gui_component::{
    self, ANIMATE_TO_DURATION, AnimateTo, ComponentId, ComponentRef, GuiComponent,
    GuiComponentBase, animate_flags, step_animate_to,
};
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{
    DEVICE_KEYBOARD, Input, InputConfig, button_back, button_ok, unswapped_prompt,
};
use crate::core::locale::{n_, tr};
use crate::core::math::{Transform, Vec2, Vec2i, Vec3};
use crate::core::renderer;
use crate::core::resources::font::{Alignment, DEFAULT_LINE_SPACING, Font, TextCache};
use crate::core::system_conf;
use crate::core::utils::string_util;
use crate::core::window;

use super::gui_text_edit_popup::OkCallback;

mod layouts;

use layouts::{BUTTON_LAYER_SIZE, KANA_MARK, KEYS_PER_ROW, Layout, layout_for_language};

/// Icons of the special keys, from the icon font (FontAwesome code points,
/// as Batocera's bundled icon font).
const ICON_DEL: &str = "\u{F177}";
const ICON_OK: &str = "\u{F058}";
const ICON_NEWLINE: &str = "\u{F149}";
const ICON_SHIFT: &str = "\u{F176}";
const ICON_ALT: &str = "\u{F141}";

/// Batocera's `Renderer::ScreenSettings::fullScreenMenus()`: the
/// `FullScreenMenu` setting, else a small output (480 pixels or less in
/// either direction, or `ForceSmallScreen`). The keyboard is Batocera's:
/// its rule holds with every theme.
fn full_screen_menus() -> bool {
    crate::core::components::menu_theme::screen_full_screen_menus()
}

/// `OSK_WIDTH`.
fn osk_width() -> f32 {
    let w = renderer::get_screen_width() as f32;
    if full_screen_menus() { w } else { w * 0.78 }
}

/// `OSK_HEIGHT`.
fn osk_height() -> f32 {
    let h = renderer::get_screen_height() as f32;
    if full_screen_menus() { h } else { h * 0.60 }
}

/// `OSK_PADDINGX`.
fn osk_padding_x() -> f32 {
    renderer::get_screen_width() as f32 * 0.02
}

/// `OSK_PADDINGY` (from the screen width, as Batocera).
fn osk_padding_y() -> f32 {
    renderer::get_screen_width() as f32 * 0.01
}

/// `BUTTON_GRID_HORIZ_PADDING`.
fn button_grid_horiz_padding() -> f32 {
    renderer::get_screen_width() as f32 * 0.005_208_333_3
}

/// Hangul compatibility jamo and syllables (Batocera's `isKorean` on the
/// first character).
fn is_korean_char(c: char) -> bool {
    crate::core::utils::string_util::is_korean(u32::from(c))
}

/// Batocera's `isKorean(text)`: the text starts with Korean.
fn is_korean(text: &str) -> bool {
    text.chars().next().is_some_and(is_korean_char)
}

/// Hangul composition (2-set keyboard) of the jamo the Korean layout types.
mod hangul {
    /// The initial consonants, in syllable order.
    const CHOSEONG: [char; 19] = [
        'ㄱ', 'ㄲ', 'ㄴ', 'ㄷ', 'ㄸ', 'ㄹ', 'ㅁ', 'ㅂ', 'ㅃ', 'ㅅ', 'ㅆ', 'ㅇ', 'ㅈ', 'ㅉ', 'ㅊ',
        'ㅋ', 'ㅌ', 'ㅍ', 'ㅎ',
    ];
    /// The vowels, in syllable order.
    const JUNGSEONG: [char; 21] = [
        'ㅏ', 'ㅐ', 'ㅑ', 'ㅒ', 'ㅓ', 'ㅔ', 'ㅕ', 'ㅖ', 'ㅗ', 'ㅘ', 'ㅙ', 'ㅚ', 'ㅛ', 'ㅜ', 'ㅝ',
        'ㅞ', 'ㅟ', 'ㅠ', 'ㅡ', 'ㅢ', 'ㅣ',
    ];
    /// The final consonants, in syllable order (index 0: none).
    const JONGSEONG: [char; 28] = [
        ' ', 'ㄱ', 'ㄲ', 'ㄳ', 'ㄴ', 'ㄵ', 'ㄶ', 'ㄷ', 'ㄹ', 'ㄺ', 'ㄻ', 'ㄼ', 'ㄽ', 'ㄾ', 'ㄿ',
        'ㅀ', 'ㅁ', 'ㅂ', 'ㅄ', 'ㅅ', 'ㅆ', 'ㅇ', 'ㅈ', 'ㅊ', 'ㅋ', 'ㅌ', 'ㅍ', 'ㅎ',
    ];
    /// The double final consonants and their two parts.
    const DOUBLE_FINALS: [(char, char, char); 11] = [
        ('ㄳ', 'ㄱ', 'ㅅ'),
        ('ㄵ', 'ㄴ', 'ㅈ'),
        ('ㄶ', 'ㄴ', 'ㅎ'),
        ('ㄺ', 'ㄹ', 'ㄱ'),
        ('ㄻ', 'ㄹ', 'ㅁ'),
        ('ㄼ', 'ㄹ', 'ㅂ'),
        ('ㄽ', 'ㄹ', 'ㅅ'),
        ('ㄾ', 'ㄹ', 'ㅌ'),
        ('ㄿ', 'ㄹ', 'ㅍ'),
        ('ㅀ', 'ㄹ', 'ㅎ'),
        ('ㅄ', 'ㅂ', 'ㅅ'),
    ];
    /// The double vowels and their two parts.
    const DOUBLE_VOWELS: [(char, char, char); 7] = [
        ('ㅘ', 'ㅗ', 'ㅏ'),
        ('ㅙ', 'ㅗ', 'ㅐ'),
        ('ㅚ', 'ㅗ', 'ㅣ'),
        ('ㅝ', 'ㅜ', 'ㅓ'),
        ('ㅞ', 'ㅜ', 'ㅔ'),
        ('ㅟ', 'ㅜ', 'ㅣ'),
        ('ㅢ', 'ㅡ', 'ㅣ'),
    ];

    fn index(list: &[char], c: char) -> Option<usize> {
        list.iter().position(|&x| x == c)
    }

    fn is_consonant(c: char) -> bool {
        ('\u{3131}'..='\u{314E}').contains(&c)
    }

    fn is_vowel(c: char) -> bool {
        ('\u{314F}'..='\u{3163}').contains(&c)
    }

    fn double_final(a: char, b: char) -> Option<char> {
        DOUBLE_FINALS
            .iter()
            .find(|&&(_, x, y)| x == a && y == b)
            .map(|&(d, _, _)| d)
    }

    fn split_final(d: char) -> Option<(char, char)> {
        DOUBLE_FINALS
            .iter()
            .find(|&&(x, _, _)| x == d)
            .map(|&(_, a, b)| (a, b))
    }

    fn double_vowel(a: char, b: char) -> Option<char> {
        DOUBLE_VOWELS
            .iter()
            .find(|&&(_, x, y)| x == a && y == b)
            .map(|&(d, _, _)| d)
    }

    /// The syllable of an initial, a vowel and a final (`' '`: none).
    fn syllable(initial: char, vowel: char, last: char) -> Option<char> {
        let l = index(&CHOSEONG, initial)?;
        let v = index(&JUNGSEONG, vowel)?;
        let t = index(&JONGSEONG, last)?;
        char::from_u32(0xAC00 + ((l * 21 + v) * 28 + t) as u32)
    }

    /// The initial, vowel and final of a syllable.
    fn split(s: char) -> Option<(char, char, char)> {
        let code = u32::from(s).checked_sub(0xAC00)?;
        if code >= 19 * 21 * 28 {
            return None;
        }
        let code = code as usize;
        Some((
            CHOSEONG[code / (28 * 21)],
            JUNGSEONG[(code / 28) % 21],
            JONGSEONG[code % 28],
        ))
    }

    /// What `prev`, the Korean character before the cursor, becomes when
    /// the jamo `input` is typed after it; `None` to insert `input` as is.
    pub fn compose(prev: char, input: char) -> Option<String> {
        let one = |c: char| Some(c.to_string());
        let two = |a: char, b: char| Some([a, b].iter().collect());

        if is_consonant(prev) {
            if is_consonant(input) {
                // ㄱ + ㅅ = ㄳ
                return one(double_final(prev, input)?);
            }
            if is_vowel(input) {
                // ㄳ + ㅏ = ㄱ사
                if let Some((first, second)) = split_final(prev) {
                    return two(first, syllable(second, input, ' ')?);
                }
                return one(syllable(prev, input, ' ')?);
            }
            return None;
        }

        if is_vowel(prev) {
            // ㅗ + ㅏ = ㅘ
            return if is_vowel(input) {
                one(double_vowel(prev, input)?)
            } else {
                None
            };
        }

        let (initial, vowel, last) = split(prev)?;
        if last != ' ' {
            if is_consonant(input) {
                // 갈 + ㄱ = 갉
                return one(syllable(initial, vowel, double_final(last, input)?)?);
            }
            if is_vowel(input) {
                // 갉 + ㅏ = 갈가, 각 + ㅏ = 가가
                return match split_final(last) {
                    Some((first, second)) => two(
                        syllable(initial, vowel, first)?,
                        syllable(second, input, ' ')?,
                    ),
                    None => two(syllable(initial, vowel, ' ')?, syllable(last, input, ' ')?),
                };
            }
            return None;
        }

        if is_consonant(input) {
            // 가 + ㄱ = 각 (ㄸ ㅃ ㅉ are never finals)
            return one(syllable(initial, vowel, input)?);
        }
        if is_vowel(input) {
            // 고 + ㅏ = 과
            return one(syllable(initial, double_vowel(vowel, input)?, ' ')?);
        }
        None
    }
}

/// The Japanese layout's mark key (a MiSTerStation addition): the kana
/// before the cursor cycles through its forms, as the `小゛゜` key of
/// Japanese phone keyboards.
mod kana {
    /// The forms of each kana the mark key changes, in hiragana and in
    /// cycle order: plain, small, voiced (dakuten), semi-voiced
    /// (handakuten). The small ka / ke (`ゕ ゖ`, `ヵ ヶ`) are left out: they
    /// would add a press before the common voiced `が げ`.
    const CYCLES: [&[char]; 29] = [
        &['あ', 'ぁ'],
        &['い', 'ぃ'],
        &['う', 'ぅ', 'ゔ'],
        &['え', 'ぇ'],
        &['お', 'ぉ'],
        &['か', 'が'],
        &['き', 'ぎ'],
        &['く', 'ぐ'],
        &['け', 'げ'],
        &['こ', 'ご'],
        &['さ', 'ざ'],
        &['し', 'じ'],
        &['す', 'ず'],
        &['せ', 'ぜ'],
        &['そ', 'ぞ'],
        &['た', 'だ'],
        &['ち', 'ぢ'],
        &['つ', 'っ', 'づ'],
        &['て', 'で'],
        &['と', 'ど'],
        &['は', 'ば', 'ぱ'],
        &['ひ', 'び', 'ぴ'],
        &['ふ', 'ぶ', 'ぷ'],
        &['へ', 'べ', 'ぺ'],
        &['ほ', 'ぼ', 'ぽ'],
        &['や', 'ゃ'],
        &['ゆ', 'ゅ'],
        &['よ', 'ょ'],
        &['わ', 'ゎ'],
    ];

    /// Katakana `ァ`..`ヶ` are hiragana `ぁ`..`ゖ` plus this.
    const KATAKANA_OFFSET: u32 = 0x60;

    /// The next form of `c` when the mark key is pressed after it; `None`
    /// when `c` has a single form (the key then types nothing).
    pub fn cycle(c: char) -> Option<char> {
        let code = u32::from(c);
        let katakana = (0x30A1..=0x30F6).contains(&code);
        let hiragana = if katakana {
            char::from_u32(code - KATAKANA_OFFSET)?
        } else {
            c
        };

        let forms = CYCLES.iter().find(|forms| forms.contains(&hiragana))?;
        let i = forms.iter().position(|&f| f == hiragana)?;
        let next = forms[(i + 1) % forms.len()];
        if katakana {
            char::from_u32(u32::from(next) + KATAKANA_OFFSET)
        } else {
            Some(next)
        }
    }
}

/// Types `input` into the text field at its cursor, as Batocera's
/// `startEditing(); textInput(input); stopEditing()`: `"\x08"` deletes
/// the character before the cursor; a Korean jamo after a Korean character
/// is composed with it; the Japanese mark key changes the kana before the
/// cursor. A password field shows the character typed (or changed) in
/// clear for a moment.
fn type_text(text: &RefCell<TextEditComponent>, input: &str) {
    let mut text = text.borrow_mut();
    let mut value = text.get_value();
    let cursor = text.cursor();

    if input.as_bytes().first() == Some(&b'\x08') {
        if cursor > 0 {
            let new_cursor = string_util::prev_cursor(&value, cursor);
            value.replace_range(new_cursor..cursor, "");
            text.set_value(&value);
            text.set_cursor(new_cursor);
        }
        return;
    }

    if input == KANA_MARK {
        if let Some(prev) = value[..cursor].chars().next_back()
            && let Some(next) = kana::cycle(prev)
        {
            let start = cursor - prev.len_utf8();
            value.replace_range(start..cursor, next.encode_utf8(&mut [0; 4]));
            text.set_value(&value);
            text.set_cursor(start + next.len_utf8());
            text.reveal_typed();
        }
        return;
    }

    let mut chars = input.chars();
    if let (Some(c), None) = (chars.next(), chars.next())
        && is_korean_char(c)
        && let Some(prev) = value[..cursor].chars().next_back()
        && is_korean_char(prev)
        && let Some(composed) = hangul::compose(prev, c)
    {
        let start = cursor - prev.len_utf8();
        value.replace_range(start..cursor, &composed);
        text.set_value(&value);
        text.set_cursor(start + composed.len());
        text.reveal_typed();
        return;
    }

    value.insert_str(cursor, input);
    text.set_value(&value);
    text.set_cursor(cursor + input.len());
    text.reveal_typed();
}

/// What the keys share with the popup.
struct State {
    id: ComponentId,
    text: Rc<RefCell<TextEditComponent>>,
    ok_callback: OkCallback,
    multi_line: bool,
    shift: Cell<bool>,
    alt: Cell<bool>,
}

impl State {
    /// `toggleKeyState` of SHIFT: the keys show their new layer from the
    /// next frame.
    fn shift_keys(&self) {
        self.shift.set(!self.shift.get());
        window::request_help_prompts_update();
    }

    /// `altKeys`: ALT GR (releasing SHIFT).
    fn alt_keys(&self) {
        if self.shift.get() {
            self.shift_keys();
        }
        self.alt.set(!self.alt.get());
        window::request_help_prompts_update();
    }

    /// The index of the current layer.
    fn layer(&self) -> usize {
        match (self.alt.get(), self.shift.get()) {
            (true, true) => 3,
            (true, false) => 2,
            (false, true) => 1,
            (false, false) => 0,
        }
    }

    /// Accepts `value` and closes the popup (`delete this`).
    fn accept(&self, value: &str) {
        (self.ok_callback)(value);
        window::remove_gui(self.id);
    }

    /// The action of a key (`makeButton`'s callback).
    fn press_key(&self, labels: &[String; BUTTON_LAYER_SIZE]) {
        let key = labels[0].as_str();
        if key == ICON_OK {
            if self.multi_line && (self.shift.get() || self.alt.get()) {
                // Batocera quirk fixed: Batocera inserts "\r\n"; ES's own
                // multi-line editing inserts "\n"
                type_text(&self.text, "\n");
            } else {
                let value = self.text.borrow().get_value();
                self.accept(&value);
            }
            return;
        } else if key == ICON_DEL {
            type_text(&self.text, "\x08");
            return;
        } else if key == " " {
            type_text(&self.text, " ");
            return;
        } else if key == tr("RESET") {
            self.accept("");
            return;
        } else if key == tr("CANCEL") {
            window::remove_gui(self.id);
            return;
        }

        if self.alt.get() {
            if self.shift.get() && labels[3].is_empty() {
                return;
            }
            if labels[2].is_empty() {
                return;
            }
        }

        let text = labels[self.layer()].as_str();
        type_text(&self.text, text);

        if is_korean(text) && self.shift.get() {
            self.shift_keys();
        }
    }
}

/// What a key does.
enum KeyKind {
    /// A key typing its label of the current layer (or DEL, OK, SPACE,
    /// RESET, CANCEL).
    Key([String; BUTTON_LAYER_SIZE]),
    /// SHIFT, highlighted while on.
    Shift,
    /// ALT GR, highlighted while on.
    Alt,
}

/// A key: Batocera's `ButtonComponent` as the keyboard configures it (no
/// upper-casing, a padding, no background unless focused or toggled, a
/// red background when toggled), with the menu theme's font, colors,
/// button images and corner size (Batocera's default menu theme with a
/// RetroPie theme). ES's `ButtonComponent` keeps ES's look for ES's
/// buttons.
struct KeyButton {
    base: GuiComponentBase,
    state: Rc<State>,
    kind: KeyKind,

    /// The menu theme the key was built with.
    theme: Rc<MenuTheme>,
    font: Rc<Font>,
    focused: bool,
    padding: f32,

    /// The label `text_cache` was built for.
    cache_label: String,
    text_cache: Option<TextCache>,
    text_cache_color: u32,
    r#box: NinePatchComponent,
    /// The image (filled or not) and color last given to `box`.
    box_look: (bool, u32),
}

/// The toggled key's color and the unfocused key background (Batocera's
/// constants).
const KEY_BOX_COLOR_TOGGLED: u32 = 0xFF0000FF;
const KEY_BACKGROUND_COLOR: u32 = 0x60606025;

impl KeyButton {
    fn new(state: Rc<State>, kind: KeyKind, theme: Rc<MenuTheme>) -> Self {
        let mut r#box = NinePatchComponent::new(&theme.button.path);
        r#box.set_corner_size_v(theme.button.corner_size);
        Self {
            base: GuiComponentBase::new(),
            state,
            kind,
            font: theme.text_font(),
            theme,
            focused: false,
            padding: button_grid_horiz_padding() / 4.0,
            cache_label: String::new(),
            text_cache: None,
            text_cache_color: 0,
            r#box,
            box_look: (false, 0xFFFFFFFF),
        }
    }

    /// The label shown on the current layer.
    fn label(&self) -> &str {
        match &self.kind {
            KeyKind::Key(labels) => &labels[self.state.layer()],
            KeyKind::Shift => ICON_SHIFT,
            KeyKind::Alt => ICON_ALT,
        }
    }

    /// SHIFT / ALT GR while on.
    fn is_toggled(&self) -> bool {
        match self.kind {
            KeyKind::Key(_) => false,
            KeyKind::Shift => self.state.shift.get(),
            KeyKind::Alt => self.state.alt.get(),
        }
    }

    /// `updateImage`.
    fn update_image(&mut self) {
        let look = if self.is_toggled() {
            (true, KEY_BOX_COLOR_TOGGLED)
        } else if self.focused {
            (true, self.theme.text_selector_color)
        } else {
            (false, self.theme.text_color)
        };
        if look != self.box_look {
            let button = &self.theme.button;
            self.r#box.set_image_path(if look.0 {
                &button.filled_path
            } else {
                &button.path
            });
            self.r#box.set_center_color(look.1);
            self.r#box.set_edge_color(look.1);
            self.box_look = look;
        }
    }

    fn text_color(&self) -> u32 {
        if self.focused {
            self.theme.text_selected_color
        } else {
            self.theme.text_color
        }
    }

    /// What pressing the key does.
    fn press(&self) {
        match &self.kind {
            KeyKind::Key(labels) => self.state.press_key(labels),
            KeyKind::Shift => self.state.shift_keys(),
            KeyKind::Alt => self.state.alt_keys(),
        }
    }
}

impl GuiComponent for KeyButton {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn on_size_changed(&mut self) {
        let size = self.base.size();
        let p = self.padding;
        // Batocera: the padding follows the corner size
        let padding = self.r#box.get_corner_size() * -2.0;
        self.r#box.fit_to(
            Vec2::new(size.x - 2.0 * p, size.y - 2.0 * p),
            Vec3::new(p, p, 0.0),
            padding,
        );
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if config.is_mapped_to(button_ok(), input) && input.value != 0 {
            self.press();
            return true;
        }
        false
    }

    fn on_focus_gained(&mut self) {
        self.focused = true;
    }

    fn on_focus_lost(&mut self) {
        self.focused = false;
    }

    fn render(&mut self, parent_trans: &Transform) {
        let mut trans = *parent_trans * self.get_transform();
        let size = self.base.size();

        self.update_image();
        if self.is_toggled() || self.focused {
            self.r#box.render(&trans);
        } else {
            let p = self.padding;
            renderer::set_matrix(&trans);
            renderer::draw_rect(
                p,
                p,
                size.x - 2.0 * p,
                size.y - 2.0 * p,
                KEY_BACKGROUND_COLOR,
                KEY_BACKGROUND_COLOR,
            );
        }

        // the label of the current layer (rebuilt when the layer changes)
        let color = self.text_color();
        if self.text_cache.is_none() || self.cache_label != self.label() {
            let label = self.label().to_owned();
            self.text_cache = Some(self.font.build_text_cache_at(&label, 0.0, 0.0, color));
            self.text_cache_color = color;
            self.cache_label = label;
        }
        if let Some(cache) = &mut self.text_cache {
            let center_offset = Vec3::new(
                (size.x - cache.metrics.size.x) / 2.0,
                (size.y - cache.metrics.size.y) / 2.0,
                0.0,
            );
            trans.translate(center_offset);
            renderer::set_matrix(&trans);
            if self.text_cache_color != color {
                cache.set_color(color);
                self.text_cache_color = color;
            }
            self.font.render_text_cache(Some(cache));
            trans.translate(-center_offset);
        }

        self.base.render_children(&trans);
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        let help = match self.kind {
            KeyKind::Key(_) => self.label().to_owned(),
            KeyKind::Shift => n_("SHIFTS FOR UPPER, LOWER, AND SPECIAL").to_owned(),
            KeyKind::Alt => n_("ALT GR").to_owned(),
        };
        vec![(button_ok().to_owned(), help)]
    }
}

/// A key of the keyboard grid: its cell, span and component.
struct KeyCell {
    pos: Vec2i,
    span: Vec2i,
    button: ComponentRef,
}

/// The on-screen keyboard popup.
pub struct GuiTextEditPopupKeyboard {
    base: GuiComponentBase,

    background: Rc<RefCell<NinePatchComponent>>,
    grid: Rc<RefCell<ComponentGrid>>,

    title: Rc<RefCell<TextComponent>>,
    text: Rc<RefCell<TextEditComponent>>,
    keyboard_grid: Rc<RefCell<ComponentGrid>>,
    keys: Vec<KeyCell>,

    state: Rc<State>,
    /// Batocera: the menu theme's `menuShader` under the frame.
    menu_shader: MenuFrameShader,
    /// Batocera's opening animation (a single-line keyboard), while it
    /// runs.
    opening: Option<AnimateTo>,
}

impl GuiTextEditPopupKeyboard {
    /// `GuiTextEditPopupKeyboard(window, title, initValue, okCallback,
    /// multiLine)`, in the layout of the language (`system.language`, the
    /// `Language` setting).
    pub fn new(title: &str, init_value: &str, ok_callback: OkCallback, multi_line: bool) -> Self {
        let language = system_conf::get("system.language");
        Self::with_layout(
            title,
            init_value,
            ok_callback,
            multi_line,
            layout_for_language(&language),
        )
    }

    fn with_layout(
        title: &str,
        init_value: &str,
        ok_callback: OkCallback,
        multi_line: bool,
        layout: &'static Layout,
    ) -> Self {
        let mut base = GuiComponentBase::new();
        let id = base.id();
        // Batocera: the menu theme's frame, title font and color
        let theme = menu_theme();
        let background = gui_component::make(NinePatchComponent::new(":/frame.png"));
        theme.apply_frame(&mut background.borrow_mut());
        let grid = gui_component::make(ComponentGrid::new(Vec2i::new(1, 6)));

        base.add_child(background.clone());
        base.add_child(grid.clone());

        let title = gui_component::make(TextComponent::with_text(
            &string_util::to_upper(title),
            theme.title_font(),
            theme.title_color,
            Alignment::Center,
        ));

        let keyboard_grid = gui_component::make(ComponentGrid::new(Vec2i::new(
            KEYS_PER_ROW as i32,
            (layout.len() / BUTTON_LAYER_SIZE) as i32,
        )));

        let text = gui_component::make(TextEditComponent::new());
        text.borrow_mut().set_value(init_value);

        if !multi_line {
            text.borrow_mut().set_cursor(init_value.len());
        }

        // Header
        grid.borrow_mut()
            .set_entry(title.clone(), Vec2i::new(0, 0), false, true);

        // Text edit add
        grid.borrow_mut().set_entry_ex(
            text.clone(),
            Vec2i::new(0, 1),
            true,
            false,
            Vec2i::new(1, 1),
            BORDER_TOP,
            UpdateType::Always,
        );

        let state = Rc::new(State {
            id,
            text: text.clone(),
            ok_callback,
            multi_line,
            shift: Cell::new(false),
            alt: Cell::new(false),
        });

        // Keyboard
        let mut keys = Vec::new();
        for i in 0..layout.len() / BUTTON_LAYER_SIZE {
            for j in 0..layout[i].len() {
                let lower = layout[BUTTON_LAYER_SIZE * i][j];
                if lower.is_empty() || lower == "-rowspan-" || lower == "-colspan-" {
                    continue;
                }

                let mut labels = [
                    lower.to_owned(),
                    layout[BUTTON_LAYER_SIZE * i + 1][j].to_owned(),
                    layout[BUTTON_LAYER_SIZE * i + 2][j].to_owned(),
                    layout[BUTTON_LAYER_SIZE * i + 3][j].to_owned(),
                ];

                let kind = match lower {
                    "SHIFT" => KeyKind::Shift,
                    "ALT" => KeyKind::Alt,
                    "DEL" => KeyKind::Key(std::array::from_fn(|_| ICON_DEL.to_owned())),
                    "OK" => {
                        let other = if multi_line { ICON_NEWLINE } else { ICON_OK };
                        KeyKind::Key([
                            ICON_OK.to_owned(),
                            other.to_owned(),
                            other.to_owned(),
                            other.to_owned(),
                        ])
                    }
                    "SPACE" => {
                        labels[0] = " ".to_owned();
                        labels[1] = " ".to_owned();
                        KeyKind::Key(labels)
                    }
                    // Batocera translates the labels of the word keys
                    "RESET" | "CANCEL" => {
                        KeyKind::Key(std::array::from_fn(|_| tr(lower).to_owned()))
                    }
                    _ => KeyKind::Key(labels),
                };
                let button: ComponentRef =
                    gui_component::make(KeyButton::new(state.clone(), kind, theme.clone()));

                // the "-colspan-" cells on its right, the "-rowspan-" cells
                // below it
                let col_span = 1 + layout[BUTTON_LAYER_SIZE * i][j + 1..]
                    .iter()
                    .take_while(|&&k| k == "-colspan-")
                    .count() as i32;
                let row_span = 1 + layout[BUTTON_LAYER_SIZE * (i + 1)..]
                    .iter()
                    .step_by(BUTTON_LAYER_SIZE)
                    .take_while(|row| row[j] == "-rowspan-")
                    .count() as i32;

                let pos = Vec2i::new(j as i32, i as i32);
                let span = Vec2i::new(col_span, row_span);
                keyboard_grid.borrow_mut().set_entry_ex(
                    button.clone(),
                    pos,
                    true,
                    true,
                    span,
                    0,
                    UpdateType::Always,
                );
                keys.push(KeyCell { pos, span, button });
            }
        }

        // Add keyboard keys
        // Batocera quirk fixed: Batocera spans 2 columns of this 1-column
        // grid
        grid.borrow_mut().set_entry_ex(
            keyboard_grid.clone(),
            Vec2i::new(0, 2),
            true,
            true,
            Vec2i::new(1, 4),
            0,
            UpdateType::Always,
        );

        // Determine size from text size
        let font_height = text.borrow().get_font().get_height(DEFAULT_LINE_SPACING);
        let mut text_height = font_height;
        if multi_line {
            text_height *= 4.0;
        }
        text.borrow_mut().set_size(0.0, text_height);

        let mut popup = Self {
            base,
            background,
            grid,
            title,
            text,
            keyboard_grid,
            keys,
            state,
            menu_shader: MenuFrameShader::from_menu_theme(),
            opening: None,
        };

        // If multiline, set all dimensions back to default, else draw size
        // for keyboard.
        let (screen_width, screen_height) = (
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        if multi_line {
            if full_screen_menus() {
                popup.set_size(osk_width(), screen_height);
            } else {
                popup.set_size(osk_width(), osk_height() - font_height + text_height);
            }
        } else {
            popup.set_size(osk_width(), osk_height());
        }
        let size = popup.get_size();
        let center = Vec2::new(
            (screen_width - size.x) / 2.0,
            (screen_height - size.y) / 2.0,
        );
        popup.set_position(center.x, center.y, 0.0);
        if !multi_line {
            // Batocera: a zoom and a fade (the keyboard is Batocera's: with
            // every theme)
            popup.opening = AnimateTo::start(
                &mut popup,
                center,
                center,
                animate_flags::OPACITY | animate_flags::SCALE,
                ANIMATE_TO_DURATION,
            );
        }
        popup
    }

    /// Whether the opening animation runs.
    #[cfg(test)]
    pub fn is_opening(&self) -> bool {
        self.opening.is_some()
    }

    /// `mText`.
    pub fn text(&self) -> &Rc<RefCell<TextEditComponent>> {
        &self.text
    }

    /// `mMultiLine`.
    #[cfg(test)]
    pub fn is_multi_line(&self) -> bool {
        self.state.multi_line
    }

    /// `mShift`.
    #[cfg(test)]
    pub fn is_shifted(&self) -> bool {
        self.state.shift.get()
    }

    /// `mAlt`.
    #[cfg(test)]
    pub fn is_alted(&self) -> bool {
        self.state.alt.get()
    }

    /// The keyboard grid's cursor.
    #[cfg(test)]
    pub fn keyboard_cursor(&self) -> Vec2i {
        self.keyboard_grid.borrow().cursor()
    }

    /// The key covering a cell of the keyboard grid.
    fn key_at(&self, cell: Vec2i) -> Option<usize> {
        self.keys.iter().position(|k| {
            cell.x >= k.pos.x
                && cell.y >= k.pos.y
                && cell.x < k.pos.x + k.span.x
                && cell.y < k.pos.y + k.span.y
        })
    }

    /// Batocera's `ComponentGrid::setCursorTo(Vector2i)` on the keyboard
    /// grid: the cursor goes to exactly this cell, even inside a key
    /// spanning several cells (which decides where the next move goes).
    /// ES's grid only places its cursor on a cell through moves, so the
    /// cell is reached by a move from a neighbor that is itself reached
    /// exactly.
    fn set_keyboard_cursor(&self, target: Vec2i) {
        fn reach(popup: &GuiTextEditPopupKeyboard, target: Vec2i, depth: u32) -> bool {
            let Some(key) = popup.key_at(target) else {
                return false;
            };
            if popup.keys[key].pos == target {
                let button = popup.keys[key].button.clone();
                popup.keyboard_grid.borrow_mut().set_cursor_to(&button);
                return true;
            }
            if depth == 0 {
                return false;
            }
            for dir in [
                Vec2i::new(1, 0),
                Vec2i::new(0, 1),
                Vec2i::new(-1, 0),
                Vec2i::new(0, -1),
            ] {
                let from = Vec2i::new(target.x - dir.x, target.y - dir.y);
                let grid_size = popup.keyboard_grid.borrow().grid_size();
                if from.x < 0 || from.y < 0 || from.x >= grid_size.x || from.y >= grid_size.y {
                    continue;
                }
                if popup.key_at(from) == Some(key) {
                    continue;
                }
                if reach(popup, from, depth - 1) {
                    return popup.keyboard_grid.borrow_mut().move_cursor(dir);
                }
            }
            false
        }

        reach(self, target, 4);
    }

    /// The grid's `setUnhandledInputCallback`: wraps around the keyboard.
    fn unhandled_input(&mut self, config: &InputConfig, input: Input) -> bool {
        let keyboard_selected = || {
            self.grid
                .borrow()
                .get_selected_component()
                .is_some_and(|c| std::ptr::addr_eq(Rc::as_ptr(&c), Rc::as_ptr(&self.keyboard_grid)))
        };

        if config.is_mapped_like("down", input) {
            let text: ComponentRef = self.text.clone();
            self.grid.borrow_mut().set_cursor_to(&text);
            return true;
        } else if config.is_mapped_like("up", input) {
            let keyboard: ComponentRef = self.keyboard_grid.clone();
            self.grid.borrow_mut().set_cursor_to(&keyboard);
            return true;
        } else if config.is_mapped_like("left", input) {
            if keyboard_selected() {
                let cur_cursor = self.keyboard_grid.borrow().cursor();
                self.set_keyboard_cursor(Vec2i::new(KEYS_PER_ROW as i32 - 1, cur_cursor.y));
                return true;
            }
        } else if config.is_mapped_like("right", input) && keyboard_selected() {
            let cur_cursor = self.keyboard_grid.borrow().cursor();
            self.set_keyboard_cursor(Vec2i::new(0, cur_cursor.y));
            return true;
        }

        false
    }
}

impl GuiComponent for GuiTextEditPopupKeyboard {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    /// `GuiComponent::render`, with Batocera's `menuShader` under the frame
    /// (nothing more without one).
    fn render(&mut self, parent_trans: &Transform) {
        if !self.is_visible() {
            return;
        }
        let trans = *parent_trans * self.get_transform();
        if self.menu_shader.is_active() {
            let mut frame = self.background.borrow_mut();
            match &self.opening {
                // opening: computed at rest, drawn where the keyboard is
                Some(opening) => {
                    let to = opening.to();
                    let mut rest = *parent_trans;
                    rest.translate(Vec3::new(to.x, to.y, 0.0));
                    let opacity = self.base.opacity;
                    self.menu_shader
                        .render_scaled(&mut frame, &rest, &trans, opacity);
                }
                None => self.menu_shader.render(&mut frame, &trans),
            }
        }
        self.base.render_children(&trans);
    }

    fn update(&mut self, delta_time: i32) {
        self.base.update_self(delta_time);
        if self.opening.is_some() {
            step_animate_to(self, |k| &mut k.opening);
        }
        self.base.update_children(delta_time);
    }

    /// `GuiComponent::setOpacity`; the frame fades with it (Batocera's
    /// `NinePatchComponent::onOpacityChanged`). Only the opening animation
    /// changes it.
    fn set_opacity(&mut self, opacity: u8) {
        self.base.opacity = opacity;
        self.base.set_children_opacity(opacity);
        let theme = menu_theme();
        let mut frame = self.background.borrow_mut();
        frame.set_edge_color(apply_color_opacity(theme.background_color, opacity));
        frame.set_center_color(apply_color_opacity(theme.frame.center_color, opacity));
    }

    fn on_size_changed(&mut self) {
        let size = self.base.size();
        let (padding_x, padding_y) = (osk_padding_x(), osk_padding_y());

        self.background
            .borrow_mut()
            .fit_to(size, Vec3::ZERO, Vec2::new(-32.0, -32.0));

        {
            let mut text = self.text.borrow_mut();
            let h = text.get_size().y;
            text.set_size(size.x - (2.0 * padding_x), h);
        }

        // update grid: title and text rows fixed, the keyboard takes the
        // rest (Batocera sets absolute heights, here relative to the size)
        let title_height = self
            .title
            .borrow()
            .get_font()
            .map_or(0.0, |f| f.get_height(DEFAULT_LINE_SPACING));
        let text_height = self.text.borrow().get_size().y;
        {
            let mut grid = self.grid.borrow_mut();
            if size.y > 0.0 {
                grid.set_row_height_perc(0, (title_height + padding_y) / size.y, false);
                grid.set_row_height_perc(1, (text_height + 2.0 * padding_y) / size.y, false);
            }
            grid.set_size_v(size);
        }

        let mut keyboard = self.keyboard_grid.borrow_mut();
        let pos = keyboard.get_position();
        let sz = keyboard.get_size();

        // Small margin between buttons
        keyboard.set_size(size.x - padding_x - padding_x, sz.y - padding_y);
        keyboard.set_position(padding_x, pos.y, pos.z);
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        // GuiComponent::input: the grid, with its unhandled input callback
        let handled = self.grid.borrow_mut().input(config, input);
        if handled || (input.value != 0 && self.unhandled_input(config, input)) {
            return true;
        }

        // pressing start
        if config.is_mapped_to("start", input) && input.value != 0 {
            let value = self.text.borrow().get_value();
            self.state.accept(&value);
            return true;
        }

        // Batocera bug fixed: the escape key closed the popup on its
        // release too, so the escape that stops editing the text closed it
        if config.get_device_id() == DEVICE_KEYBOARD && input.id == SDLK_ESCAPE && input.value != 0
        {
            window::remove_gui(self.id());
            return true;
        }

        // pressing back when not text editing closes us
        if config.is_mapped_to(button_back(), input) && input.value != 0 {
            window::remove_gui(self.id());
            return true;
        }

        // For deleting a chara (Left Top Button)
        if config.is_mapped_to("pageup", input) && input.value != 0 {
            type_text(&self.text, "\x08");
        }

        // For Adding a space (Right Top Button)
        if config.is_mapped_to("pagedown", input) && input.value != 0 {
            type_text(&self.text, " ");
        }

        // For Shifting (Y)
        // Degauss: the keyboard's X and Y are the buttons themselves, not
        // swapped by `InvertXYButtons` (A and B follow `InvertButtons`)
        if config.is_mapped_to("y", input) && input.value != 0 {
            self.state.shift_keys();
        }

        if config.is_mapped_to("x", input) && input.value != 0 {
            self.state.accept("");
            return true;
        }

        false
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        let mut prompts = self.grid.borrow_mut().get_help_prompts();
        let p = |a: &str, b: &str| (a.to_owned(), b.to_owned());

        prompts.push(p(unswapped_prompt("x"), "RESET"));
        prompts.push(p(unswapped_prompt("y"), n_("SHIFT")));
        prompts.push(p("start", "OK"));
        prompts.push(p(button_back(), "BACK"));
        prompts.push(p("r", n_("SPACE")));
        prompts.push(p("l", "DELETE"));
        prompts
    }
}

#[cfg(test)]
mod tests;
