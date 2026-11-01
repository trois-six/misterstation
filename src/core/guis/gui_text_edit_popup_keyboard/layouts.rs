//! The key layouts of the on-screen keyboard: static tables, nothing is
//! built until a keyboard opens.
//!
//! Batocera has US, French and Korean; German, Spanish, Italian,
//! Portuguese (Portugal and Brazil) and Japanese are MiSTerStation
//! additions. Each layout is 5 rows of 4 layers (plain, SHIFT, ALT GR,
//! ALT GR + SHIFT) of 13 keys, with the same special keys: DEL, OK (two
//! rows), ALT GR, and the last row (SHIFT, SPACE, RESET, CANCEL).
//!
//! The added Latin layouts put the national keyboard's plain and SHIFT
//! characters on the first two layers, at their places (the physical
//! keys left out of the 12 / 12 / 12 / 11 grid go to ALT GR). The
//! keyboard has no dead keys, so ALT GR holds the national ALT GR symbols
//! and the accented letters grouped by vowel, ALT GR + SHIFT their upper
//! case.

use crate::core::utils::string_util;

/// The layers of a key row: plain, SHIFT, ALT GR, ALT GR + SHIFT.
pub(super) const BUTTON_LAYER_SIZE: usize = 4;

/// The keys per row.
pub(super) const KEYS_PER_ROW: usize = 13;

/// A layout: 5 rows of 4 layers of 13 keys. `-rowspan-` / `-colspan-`
/// extend the key above / on the left; an empty first-layer key is no key.
pub(super) type Layout = [[&'static str; KEYS_PER_ROW]; 5 * BUTTON_LAYER_SIZE];

/// The Japanese mark key: it cycles the kana before the cursor through
/// its small, voiced (dakuten) and semi-voiced (handakuten) forms.
pub(super) const KANA_MARK: &str = "゛゜";

#[rustfmt::skip]
const LAST_ROW: [&str; KEYS_PER_ROW] = [
    "SHIFT", "-colspan-", "SPACE", "-colspan-", "-colspan-", "-colspan-", "-colspan-",
    "-colspan-", "-colspan-", "RESET", "-colspan-", "CANCEL", "-colspan-",
];

#[rustfmt::skip]
pub(super) static KB_US: Layout = [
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
pub(super) static KB_FR: Layout = [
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
pub(super) static KB_KR: Layout = [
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

/// German (QWERTZ). The `^` / `°` key goes to the last key of the first
/// row's ALT GR layers.
#[rustfmt::skip]
pub(super) static KB_DE: Layout = [
    ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "ß", "´", "DEL"],
    ["!", "\"", "§", "$", "%", "&", "/", "(", ")", "=", "?", "`", "DEL"],
    ["¹", "²", "³", "¼", "½", "¬", "{", "[", "]", "}", "\\", "^", "DEL"],
    ["¹", "²", "³", "¼", "½", "¬", "{", "[", "]", "}", "\\", "°", "DEL"],

    ["q", "w", "e", "r", "t", "z", "u", "i", "o", "p", "ü", "+", "OK"],
    ["Q", "W", "E", "R", "T", "Z", "U", "I", "O", "P", "Ü", "*", "OK"],
    ["@", "€", "á", "à", "â", "é", "è", "ê", "í", "ì", "î", "~", "OK"],
    ["@", "€", "Á", "À", "Â", "É", "È", "Ê", "Í", "Ì", "Î", "~", "OK"],

    ["a", "s", "d", "f", "g", "h", "j", "k", "l", "ö", "ä", "#", "-rowspan-"],
    ["A", "S", "D", "F", "G", "H", "J", "K", "L", "Ö", "Ä", "'", "-rowspan-"],
    ["ó", "ò", "ô", "ú", "ù", "û", "ç", "ñ", "å", "æ", "ø", "œ", "-rowspan-"],
    ["Ó", "Ò", "Ô", "Ú", "Ù", "Û", "Ç", "Ñ", "Å", "Æ", "Ø", "Œ", "-rowspan-"],

    ["<", "y", "x", "c", "v", "b", "n", "m", ",", ".", "-", "ALT", "-colspan-"],
    [">", "Y", "X", "C", "V", "B", "N", "M", ";", ":", "_", "ALT", "-colspan-"],
    ["|", "µ", "ë", "ï", "ÿ", "«", "»", "„", "“", "”", "–", "ALT", "-colspan-"],
    ["|", "µ", "Ë", "Ï", "Ÿ", "‹", "›", "‚", "‘", "’", "—", "ALT", "-colspan-"],

    LAST_ROW, LAST_ROW, LAST_ROW, LAST_ROW,
];

/// Spanish (Spain). The `º` / `ª` key goes to the last key of the first
/// row's ALT GR layers.
#[rustfmt::skip]
pub(super) static KB_ES: Layout = [
    ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "'", "¡", "DEL"],
    ["!", "\"", "·", "$", "%", "&", "/", "(", ")", "=", "?", "¿", "DEL"],
    ["|", "@", "#", "~", "€", "¬", "²", "³", "½", "¼", "\\", "º", "DEL"],
    ["|", "@", "#", "~", "€", "¬", "²", "³", "½", "¼", "\\", "ª", "DEL"],

    ["q", "w", "e", "r", "t", "y", "u", "i", "o", "p", "`", "+", "OK"],
    ["Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P", "^", "*", "OK"],
    ["á", "é", "í", "ó", "ú", "ü", "à", "è", "ò", "ï", "[", "]", "OK"],
    ["Á", "É", "Í", "Ó", "Ú", "Ü", "À", "È", "Ò", "Ï", "[", "]", "OK"],

    ["a", "s", "d", "f", "g", "h", "j", "k", "l", "ñ", "´", "ç", "-rowspan-"],
    ["A", "S", "D", "F", "G", "H", "J", "K", "L", "Ñ", "¨", "Ç", "-rowspan-"],
    ["â", "ê", "î", "ô", "û", "ä", "ë", "ö", "ã", "õ", "{", "}", "-rowspan-"],
    ["Â", "Ê", "Î", "Ô", "Û", "Ä", "Ë", "Ö", "Ã", "Õ", "{", "}", "-rowspan-"],

    ["<", "z", "x", "c", "v", "b", "n", "m", ",", ".", "-", "ALT", "-colspan-"],
    [">", "Z", "X", "C", "V", "B", "N", "M", ";", ":", "_", "ALT", "-colspan-"],
    ["«", "»", "“", "”", "‘", "’", "–", "—", "…", "·", "°", "ALT", "-colspan-"],
    ["«", "»", "“", "”", "‘", "’", "–", "—", "…", "·", "°", "ALT", "-colspan-"],

    LAST_ROW, LAST_ROW, LAST_ROW, LAST_ROW,
];

/// Italian. The `\` / `|` key goes to the first row's ALT GR layers.
#[rustfmt::skip]
pub(super) static KB_IT: Layout = [
    ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "'", "ì", "DEL"],
    ["!", "\"", "£", "$", "%", "&", "/", "(", ")", "=", "?", "^", "DEL"],
    ["¹", "²", "³", "¼", "½", "¬", "|", "\\", "±", "×", "`", "~", "DEL"],
    ["¹", "²", "³", "¼", "½", "¬", "|", "\\", "±", "×", "`", "~", "DEL"],

    ["q", "w", "e", "r", "t", "y", "u", "i", "o", "p", "è", "+", "OK"],
    ["Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P", "é", "*", "OK"],
    ["à", "á", "è", "é", "ì", "í", "ò", "ó", "ù", "ú", "[", "]", "OK"],
    ["À", "Á", "È", "É", "Ì", "Í", "Ò", "Ó", "Ù", "Ú", "{", "}", "OK"],

    ["a", "s", "d", "f", "g", "h", "j", "k", "l", "ò", "à", "ù", "-rowspan-"],
    ["A", "S", "D", "F", "G", "H", "J", "K", "L", "ç", "°", "§", "-rowspan-"],
    ["â", "ê", "î", "ô", "û", "ä", "ë", "ï", "ö", "ü", "@", "#", "-rowspan-"],
    ["Â", "Ê", "Î", "Ô", "Û", "Ä", "Ë", "Ï", "Ö", "Ü", "@", "#", "-rowspan-"],

    ["<", "z", "x", "c", "v", "b", "n", "m", ",", ".", "-", "ALT", "-colspan-"],
    [">", "Z", "X", "C", "V", "B", "N", "M", ";", ":", "_", "ALT", "-colspan-"],
    ["€", "«", "»", "“", "”", "‘", "’", "ñ", "–", "…", "·", "ALT", "-colspan-"],
    ["€", "«", "»", "“", "”", "‘", "’", "Ñ", "—", "…", "·", "ALT", "-colspan-"],

    LAST_ROW, LAST_ROW, LAST_ROW, LAST_ROW,
];

/// Portuguese (Portugal).
#[rustfmt::skip]
pub(super) static KB_PT: Layout = [
    ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "'", "«", "DEL"],
    ["!", "\"", "#", "$", "%", "&", "/", "(", ")", "=", "?", "»", "DEL"],
    ["|", "@", "£", "§", "€", "¬", "{", "[", "]", "}", "\\", "`", "DEL"],
    ["|", "@", "£", "§", "€", "¬", "{", "[", "]", "}", "\\", "`", "DEL"],

    ["q", "w", "e", "r", "t", "y", "u", "i", "o", "p", "+", "´", "OK"],
    ["Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P", "*", "`", "OK"],
    ["á", "à", "â", "ã", "é", "ê", "í", "ó", "ô", "õ", "ú", "ü", "OK"],
    ["Á", "À", "Â", "Ã", "É", "Ê", "Í", "Ó", "Ô", "Õ", "Ú", "Ü", "OK"],

    ["a", "s", "d", "f", "g", "h", "j", "k", "l", "ç", "º", "~", "-rowspan-"],
    ["A", "S", "D", "F", "G", "H", "J", "K", "L", "Ç", "ª", "^", "-rowspan-"],
    ["è", "ì", "ò", "ù", "ä", "ë", "ï", "ö", "ñ", "¨", "°", "µ", "-rowspan-"],
    ["È", "Ì", "Ò", "Ù", "Ä", "Ë", "Ï", "Ö", "Ñ", "¨", "°", "µ", "-rowspan-"],

    ["<", "z", "x", "c", "v", "b", "n", "m", ",", ".", "-", "ALT", "-colspan-"],
    [">", "Z", "X", "C", "V", "B", "N", "M", ";", ":", "_", "ALT", "-colspan-"],
    ["«", "»", "“", "”", "‘", "’", "–", "—", "…", "·", "×", "ALT", "-colspan-"],
    ["«", "»", "“", "”", "‘", "’", "–", "—", "…", "·", "×", "ALT", "-colspan-"],

    LAST_ROW, LAST_ROW, LAST_ROW, LAST_ROW,
];

/// Portuguese (Brazil, ABNT2). The `/` / `?` key goes to the last row's
/// ALT GR layers.
#[rustfmt::skip]
pub(super) static KB_PT_BR: Layout = [
    ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "-", "=", "DEL"],
    ["!", "@", "#", "$", "%", "¨", "&", "*", "(", ")", "_", "+", "DEL"],
    ["¹", "²", "³", "£", "¢", "¬", "{", "[", "]", "}", "\\", "§", "DEL"],
    ["¹", "²", "³", "£", "¢", "¬", "{", "[", "]", "}", "\\", "§", "DEL"],

    ["q", "w", "e", "r", "t", "y", "u", "i", "o", "p", "´", "[", "OK"],
    ["Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P", "`", "{", "OK"],
    ["á", "à", "â", "ã", "é", "ê", "í", "ó", "ô", "õ", "ú", "ü", "OK"],
    ["Á", "À", "Â", "Ã", "É", "Ê", "Í", "Ó", "Ô", "Õ", "Ú", "Ü", "OK"],

    ["a", "s", "d", "f", "g", "h", "j", "k", "l", "ç", "~", "]", "-rowspan-"],
    ["A", "S", "D", "F", "G", "H", "J", "K", "L", "Ç", "^", "}", "-rowspan-"],
    ["è", "ì", "ò", "ù", "ä", "ë", "ï", "ö", "ñ", "º", "ª", "°", "-rowspan-"],
    ["È", "Ì", "Ò", "Ù", "Ä", "Ë", "Ï", "Ö", "Ñ", "º", "ª", "°", "-rowspan-"],

    ["\\", "z", "x", "c", "v", "b", "n", "m", ",", ".", ";", "ALT", "-colspan-"],
    ["|", "Z", "X", "C", "V", "B", "N", "M", "<", ">", ":", "ALT", "-colspan-"],
    ["/", "?", "€", "«", "»", "“", "”", "‘", "’", "–", "…", "ALT", "-colspan-"],
    ["/", "?", "€", "«", "»", "“", "”", "‘", "’", "—", "…", "ALT", "-colspan-"],

    LAST_ROW, LAST_ROW, LAST_ROW, LAST_ROW,
];

/// Japanese (kana): hiragana on the plain layer, katakana on SHIFT (Y
/// switches them), in gojūon order (the a, ka / sa, ta / na, ha / ma, ra
/// groups, then the ya and wa columns). The mark key (`゛゜`) cycles the
/// kana before the cursor (see [`KANA_MARK`]). ALT GR has the digits,
/// lower-case Latin letters and Japanese punctuation, ALT GR + SHIFT the
/// symbols and upper-case letters. 48 keys are needed (46 kana, the mark
/// key and `ー`): ALT GR is one column wide here, the last key of the
/// fourth row.
#[rustfmt::skip]
pub(super) static KB_JA: Layout = [
    ["あ", "い", "う", "え", "お", "か", "き", "く", "け", "こ", "や", KANA_MARK, "DEL"],
    ["ア", "イ", "ウ", "エ", "オ", "カ", "キ", "ク", "ケ", "コ", "ヤ", KANA_MARK, "DEL"],
    ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "、", "。", "DEL"],
    ["!", "\"", "#", "$", "%", "&", "'", "(", ")", "=", "~", "|", "DEL"],

    ["さ", "し", "す", "せ", "そ", "た", "ち", "つ", "て", "と", "ゆ", "ー", "OK"],
    ["サ", "シ", "ス", "セ", "ソ", "タ", "チ", "ツ", "テ", "ト", "ユ", "ー", "OK"],
    ["q", "w", "e", "r", "t", "y", "u", "i", "o", "p", "「", "」", "OK"],
    ["Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P", "[", "]", "OK"],

    ["な", "に", "ぬ", "ね", "の", "は", "ひ", "ふ", "へ", "ほ", "よ", "を", "-rowspan-"],
    ["ナ", "ニ", "ヌ", "ネ", "ノ", "ハ", "ヒ", "フ", "ヘ", "ホ", "ヨ", "ヲ", "-rowspan-"],
    ["a", "s", "d", "f", "g", "h", "j", "k", "l", "・", "〜", "…", "-rowspan-"],
    ["A", "S", "D", "F", "G", "H", "J", "K", "L", ":", ";", "@", "-rowspan-"],

    ["ま", "み", "む", "め", "も", "ら", "り", "る", "れ", "ろ", "わ", "ん", "ALT"],
    ["マ", "ミ", "ム", "メ", "モ", "ラ", "リ", "ル", "レ", "ロ", "ワ", "ン", "ALT"],
    ["z", "x", "c", "v", "b", "n", "m", ",", ".", "-", "?", "+", "ALT"],
    ["Z", "X", "C", "V", "B", "N", "M", "<", ">", "_", "/", "*", "ALT"],

    LAST_ROW, LAST_ROW, LAST_ROW, LAST_ROW,
];

/// The layout of a language setting value: the language before `_`
/// (`fr` French, `ko` Korean, `de` German, `es` Spanish, `it` Italian,
/// `pt` Portuguese, Brazilian with the `BR` region, `ja` Japanese),
/// anything else US.
pub(super) fn layout_for_language(language: &str) -> &'static Layout {
    let mut language = language.to_owned();
    let mut region = String::new();
    if !language.is_empty()
        && let Some(short_name_divider) = language.find('_')
    {
        // the region, without an encoding or modifier (`pt_BR.UTF-8`)
        let rest = &language[short_name_divider + 1..];
        let end = rest.find(['.', '@']).unwrap_or(rest.len());
        region = string_util::to_lower(&rest[..end]);
        language = string_util::to_lower(&language[..short_name_divider]);
    }

    match language.as_str() {
        "fr" => &KB_FR,
        "ko" => &KB_KR,
        "de" => &KB_DE,
        "es" => &KB_ES,
        "it" => &KB_IT,
        "pt" if region == "br" => &KB_PT_BR,
        "pt" => &KB_PT,
        "ja" => &KB_JA,
        _ => &KB_US,
    }
}
