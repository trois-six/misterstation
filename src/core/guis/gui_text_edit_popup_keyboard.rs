//! The on-screen keyboard: a text entry popup driven with a gamepad.
//!
//! Not an ES file: re-implemented from the behavior of Batocera's
//! `GuiTextEditPopupKeyboard` (feature P6 of the Batocera inventory). It
//! replaces ES's text entry popup everywhere: callers keep building a
//! [`GuiTextEditPopup`](super::gui_text_edit_popup::GuiTextEditPopup),
//! which builds this keyboard (see its factory).
//!
//! Layout: a title, the text field, then a 13x5 key grid in the layout of
//! the language (`system.language`) (US, French AZERTY or Korean 2-set), with four
//! layers: plain, SHIFT, ALT GR and ALT GR + SHIFT. The last row holds
//! SHIFT, SPACE, RESET (accept an empty text) and CANCEL; DEL and OK sit
//! on the right. The pad shortcuts: L deletes, R adds a space, Y toggles
//! SHIFT, X resets, START accepts, B cancels. Moving past the left or
//! right edge of the keyboard wraps to the other side; down from the last
//! row goes to the text field, up from the text field to the keyboard.
//! A physical keyboard types into the text field as in ES's popup.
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
use crate::core::components::nine_patch_component::NinePatchComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::components::text_edit_component::TextEditComponent;
use crate::core::gui_component::{self, ComponentId, ComponentRef, GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{DEVICE_KEYBOARD, Input, InputConfig};
use crate::core::math::{Transform, Vec2, Vec2i, Vec3};
use crate::core::renderer;
use crate::core::resources::font::{
    Alignment, DEFAULT_LINE_SPACING, Font, TextCache, font_size_large, font_size_medium,
};
use crate::core::system_conf;
use crate::core::utils::string_util;
use crate::core::window;

use super::gui_text_edit_popup::OkCallback;

/// The confirm button (Batocera's `BUTTON_OK`, ES's `"a"` until the
/// confirm / cancel swap exists, feature I1).
const BUTTON_OK: &str = "a";
/// The cancel button (Batocera's `BUTTON_BACK`, see [`BUTTON_OK`]).
const BUTTON_BACK: &str = "b";

/// Icons of the special keys, from the icon font (FontAwesome code points,
/// as Batocera's bundled icon font).
const ICON_DEL: &str = "\u{F177}";
const ICON_OK: &str = "\u{F058}";
const ICON_NEWLINE: &str = "\u{F149}";
const ICON_SHIFT: &str = "\u{F176}";
const ICON_ALT: &str = "\u{F141}";

/// The layers of a key row: plain, SHIFT, ALT GR, ALT GR + SHIFT.
const BUTTON_LAYER_SIZE: usize = 4;

/// The keys per row.
const KEYS_PER_ROW: usize = 13;

/// A layout: 5 rows of 4 layers of 13 keys. `-rowspan-` / `-colspan-`
/// extend the key above / on the left; an empty first-layer key is no key.
type Layout = [[&'static str; KEYS_PER_ROW]; 5 * BUTTON_LAYER_SIZE];

#[rustfmt::skip]
const LAST_ROW: [&str; KEYS_PER_ROW] = [
    "SHIFT", "-colspan-", "SPACE", "-colspan-", "-colspan-", "-colspan-", "-colspan-",
    "-colspan-", "-colspan-", "RESET", "-colspan-", "CANCEL", "-colspan-",
];

#[rustfmt::skip]
static KB_US: Layout = [
    ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "_", "+", "DEL"],
    ["!", "@", "#", "$", "%", "^", "&", "*", "(", ")", "-", "=", "DEL"],
    ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "_", "+", "DEL"],
    ["!", "@", "#", "$", "%", "^", "&", "*", "(", ")", "-", "=", "DEL"],

    ["q", "w", "e", "r", "t", "y", "u", "i", "o", "p", "{", "}", "OK"],
    ["Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P", "[", "]", "OK"],
    ["à", "ä", "è", "ë", "ì", "ï", "ò", "ö", "ù", "ü", "¨", "¿", "OK"],
    ["à", "ä", "è", "ë", "ì", "ï", "ò", "ö", "ù", "ü", "¨", "¿", "OK"],

    ["a", "s", "d", "f", "g", "h", "j", "k", "l", ";", "\"", "|", "-rowspan-"],
    ["A", "S", "D", "F", "G", "H", "J", "K", "L", ":", "'", "\\", "-rowspan-"],
    ["á", "â", "é", "ê", "í", "î", "ó", "ô", "ú", "û", "ñ", "¡", "-rowspan-"],
    ["á", "â", "é", "ê", "í", "î", "ó", "ô", "ú", "û", "ñ", "¡", "-rowspan-"],

    ["~", "z", "x", "c", "v", "b", "n", "m", ",", ".", "?", "ALT", "-colspan-"],
    ["`", "Z", "X", "C", "V", "B", "N", "M", "<", ">", "/", "ALT", "-colspan-"],
    ["€", "", "", "", "", "", "", "", "", "", "", "ALT", "-colspan-"],
    ["€", "", "", "", "", "", "", "", "", "", "", "ALT", "-colspan-"],

    LAST_ROW, LAST_ROW, LAST_ROW, LAST_ROW,
];

#[rustfmt::skip]
static KB_FR: Layout = [
    ["&", "é", "\"", "'", "(", "#", "è", "!", "ç", "à", ")", "-", "DEL"],
    ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "@", "_", "DEL"],
    ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "@", "_", "DEL"],
    ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "@", "_", "DEL"],

    ["a", "z", "e", "r", "t", "y", "u", "i", "o", "p", "^", "$", "OK"],
    ["A", "Z", "E", "R", "T", "Y", "U", "I", "O", "P", "¨", "*", "OK"],
    ["à", "ä", "ë", "ì", "ï", "ò", "ö", "ü", "\\", "|", "§", "°", "OK"],
    ["à", "ä", "ë", "ì", "ï", "ò", "ö", "ü", "\\", "|", "§", "°", "OK"],

    ["q", "s", "d", "f", "g", "h", "j", "k", "l", "m", "ù", "`", "-rowspan-"],
    ["Q", "S", "D", "F", "G", "H", "J", "K", "L", "M", "%", "£", "-rowspan-"],
    ["á", "â", "ê", "í", "î", "ó", "ô", "ú", "û", "ñ", "¡", "¿", "-rowspan-"],
    ["á", "â", "ê", "í", "î", "ó", "ô", "ú", "û", "ñ", "¡", "¿", "-rowspan-"],

    ["<", "w", "x", "c", "v", "b", "n", ",", ";", ":", "=", "ALT", "-colspan-"],
    [">", "W", "X", "C", "V", "B", "N", "?", ".", "/", "+", "ALT", "-colspan-"],
    ["€", "[", "]", "{", "}", "", "", "", "", "", "", "ALT", "-colspan-"],
    ["€", "[", "]", "{", "}", "", "", "", "", "", "", "ALT", "-colspan-"],

    LAST_ROW, LAST_ROW, LAST_ROW, LAST_ROW,
];

#[rustfmt::skip]
static KB_KR: Layout = [
    ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "-", "=", "DEL"],
    ["!", "@", "#", "$", "%", "^", "&", "*", "(", ")", "_", "+", "DEL"],
    ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "-", "=", "DEL"],
    ["!", "@", "#", "$", "%", "^", "&", "*", "(", ")", "_", "+", "DEL"],

    ["ㅂ", "ㅈ", "ㄷ", "ㄱ", "ㅅ", "ㅛ", "ㅕ", "ㅑ", "ㅐ", "ㅔ", "[", "]", "OK"],
    ["ㅃ", "ㅉ", "ㄸ", "ㄲ", "ㅆ", "ㅛ", "ㅕ", "ㅑ", "ㅒ", "ㅖ", "{", "}", "OK"],
    ["q", "w", "e", "r", "t", "y", "u", "i", "o", "p", "[", "]", "OK"],
    ["Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P", "{", "}", "OK"],

    ["ㅁ", "ㄴ", "ㅇ", "ㄹ", "ㅎ", "ㅗ", "ㅓ", "ㅏ", "ㅣ", ";", "'", "\\", "-rowspan-"],
    ["ㅁ", "ㄴ", "ㅇ", "ㄹ", "ㅎ", "ㅗ", "ㅓ", "ㅏ", "ㅣ", ":", "\"", "|", "-rowspan-"],
    ["a", "s", "d", "f", "g", "h", "j", "k", "l", ";", "'", "\\", "-rowspan-"],
    ["A", "S", "D", "F", "G", "H", "J", "K", "L", ":", "\"", "|", "-rowspan-"],

    ["ㅋ", "ㅌ", "ㅊ", "ㅍ", "ㅠ", "ㅜ", "ㅡ", ",", ".", "/", "`", "ALT", "-colspan-"],
    ["ㅋ", "ㅌ", "ㅊ", "ㅍ", "ㅠ", "ㅜ", "ㅡ", "<", ">", "?", "~", "ALT", "-colspan-"],
    ["z", "x", "c", "v", "b", "n", "m", ",", ".", "/", "`", "ALT", "-colspan-"],
    ["Z", "X", "C", "V", "B", "N", "M", "<", ">", "?", "~", "ALT", "-colspan-"],

    LAST_ROW, LAST_ROW, LAST_ROW, LAST_ROW,
];

/// The layout of a language setting value (`fr_FR` → French, `ko_KR` →
/// Korean, anything else US).
fn layout_for_language(language: &str) -> &'static Layout {
    let mut language = language.to_owned();
    if !language.is_empty()
        && let Some(short_name_divider) = language.find('_')
    {
        language = string_util::to_lower(&language[..short_name_divider]);
    }

    match language.as_str() {
        "fr" => &KB_FR,
        "ko" => &KB_KR,
        _ => &KB_US,
    }
}

/// Batocera's `Renderer::ScreenSettings::fullScreenMenus()` on a screen
/// without the `FullScreenMenu` / `ForceSmallScreen` overrides: menus fill
/// small screens (480 pixels or less in either direction).
fn full_screen_menus() -> bool {
    renderer::get_screen_width() <= 480 || renderer::get_screen_height() <= 480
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
    matches!(u32::from(c), 0x3131..=0x3163 | 0xAC00..=0xD7A3)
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

/// Types `input` into the text field at its cursor, as Batocera's
/// `startEditing(); textInput(input); stopEditing()`: `"\x08"` deletes
/// the character before the cursor; a Korean jamo after a Korean character
/// is composed with it.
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
        return;
    }

    value.insert_str(cursor, input);
    text.set_value(&value);
    text.set_cursor(cursor + input.len());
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
        } else if key == "RESET" {
            self.accept("");
            return;
        } else if key == "CANCEL" {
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
/// red background when toggled), with Batocera's default menu colors.
/// ES's `ButtonComponent` keeps ES's look for ES's buttons.
struct KeyButton {
    base: GuiComponentBase,
    state: Rc<State>,
    kind: KeyKind,

    font: Rc<Font>,
    focused: bool,
    padding: f32,

    /// The label `text_cache` was built for.
    cache_label: String,
    text_cache: Option<TextCache>,
    text_cache_color: u32,
    r#box: NinePatchComponent,
    /// The image path and color last given to `box`.
    box_look: (&'static str, u32),
}

/// Batocera's default menu theme: `Text.color`, `Text.selectedColor`,
/// `Text.selectorColor`, the toggled color and the unfocused key
/// background.
const KEY_TEXT_COLOR: u32 = 0x777777FF;
const KEY_TEXT_COLOR_FOCUSED: u32 = 0xFFFFFFFF;
const KEY_BOX_COLOR: u32 = 0x777777FF;
const KEY_BOX_COLOR_FOCUSED: u32 = 0x878787FF;
const KEY_BOX_COLOR_TOGGLED: u32 = 0xFF0000FF;
const KEY_BACKGROUND_COLOR: u32 = 0x60606025;

impl KeyButton {
    fn new(state: Rc<State>, kind: KeyKind) -> Self {
        Self {
            base: GuiComponentBase::new(),
            state,
            kind,
            font: Font::get(font_size_medium() as i32, Font::get_default_path()),
            focused: false,
            padding: button_grid_horiz_padding() / 4.0,
            cache_label: String::new(),
            text_cache: None,
            text_cache_color: 0,
            r#box: NinePatchComponent::new(":/button.png"),
            box_look: (":/button.png", 0xFFFFFFFF),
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
            (":/button_filled.png", KEY_BOX_COLOR_TOGGLED)
        } else if self.focused {
            (":/button_filled.png", KEY_BOX_COLOR_FOCUSED)
        } else {
            (":/button.png", KEY_BOX_COLOR)
        };
        if look != self.box_look {
            self.r#box.set_image_path(look.0);
            self.r#box.set_center_color(look.1);
            self.r#box.set_edge_color(look.1);
            self.box_look = look;
        }
    }

    fn text_color(&self) -> u32 {
        if self.focused {
            KEY_TEXT_COLOR_FOCUSED
        } else {
            KEY_TEXT_COLOR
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
        self.r#box.fit_to(
            Vec2::new(size.x - 2.0 * p, size.y - 2.0 * p),
            Vec3::new(p, p, 0.0),
            Vec2::new(-32.0, -32.0),
        );
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if config.is_mapped_to(BUTTON_OK, input) && input.value != 0 {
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
            KeyKind::Shift => "SHIFTS FOR UPPER, LOWER, AND SPECIAL".to_owned(),
            KeyKind::Alt => "ALT GR".to_owned(),
        };
        vec![(BUTTON_OK.to_owned(), help)]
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
        let background = gui_component::make(NinePatchComponent::new(":/frame.png"));
        let grid = gui_component::make(ComponentGrid::new(Vec2i::new(1, 6)));

        base.add_child(background.clone());
        base.add_child(grid.clone());

        let title = gui_component::make(TextComponent::with_text(
            &string_util::to_upper(title),
            Font::get(font_size_large() as i32, Font::get_default_path()),
            0x555555FF,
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
                    _ => KeyKind::Key(labels),
                };
                let button: ComponentRef = gui_component::make(KeyButton::new(state.clone(), kind));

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
        popup.set_position(
            (screen_width - size.x) / 2.0,
            (screen_height - size.y) / 2.0,
            0.0,
        );
        popup
    }

    /// `mText`.
    pub fn text(&self) -> &Rc<RefCell<TextEditComponent>> {
        &self.text
    }

    /// `mMultiLine`.
    pub fn is_multi_line(&self) -> bool {
        self.state.multi_line
    }

    /// `mShift`.
    pub fn is_shifted(&self) -> bool {
        self.state.shift.get()
    }

    /// `mAlt`.
    pub fn is_alted(&self) -> bool {
        self.state.alt.get()
    }

    /// The keyboard grid's cursor.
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
        if config.is_mapped_to(BUTTON_BACK, input) && input.value != 0 {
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

        prompts.push(p("x", "RESET"));
        prompts.push(p("y", "SHIFT"));
        prompts.push(p("start", "OK"));
        prompts.push(p(BUTTON_BACK, "BACK"));
        prompts.push(p("r", "SPACE"));
        prompts.push(p("l", "DELETE"));
        prompts
    }
}

#[cfg(test)]
mod tests;
