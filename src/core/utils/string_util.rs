//! Port of `es-core/src/utils/StringUtil.{h,cpp}` (`Utils::String`).
//!
//! Cursors are byte offsets into UTF-8 strings, as in ES. ES works on
//! `std::string` bytes and reads `_string[_string.length()]` as `'\0'`;
//! the helpers here read bytes the same way ([`byte_at`]), so cursors past
//! the end behave like ES's.
//!
//! `Utils::String::format` is not ported: Rust's `format!` replaces it.

/// `std::string::operator[]`: the byte at `index`, or `0` past the end
/// (ES reads the terminating NUL at `length()`).
#[inline]
fn byte_at(bytes: &[u8], index: usize) -> u8 {
    bytes.get(index).copied().unwrap_or(0)
}

/// `std::string` bytes back into a Rust string. Every function here only
/// inserts/removes ASCII at character boundaries, except where ES splits
/// multi-byte sequences on purpose; those are decoded lossily.
#[inline]
fn from_bytes(bytes: Vec<u8>) -> String {
    match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
    }
}

/// `chars2Unicode`: decodes the UTF-8 sequence at `cursor` and advances the
/// cursor past it. Invalid lead bytes return `'?'` and advance by one byte.
pub fn chars2_unicode(string: &str, cursor: &mut usize) -> u32 {
    let s = string.as_bytes();
    let c = byte_at(s, *cursor);
    let mut result: u32 = '?' as u32;

    let mut next = || {
        let b = byte_at(s, *cursor) as u32;
        *cursor += 1;
        b
    };

    if (c & 0x80) == 0 {
        // 0xxxxxxx, one byte character
        // 0xxxxxxx
        result = next();
    } else if (c & 0xE0) == 0xC0 {
        // 110xxxxx, two byte character
        // 110xxxxx 10xxxxxx
        result = (next() & 0x1F) << 6;
        result |= next() & 0x3F;
    } else if (c & 0xF0) == 0xE0 {
        // 1110xxxx, three byte character
        // 1110xxxx 10xxxxxx 10xxxxxx
        result = (next() & 0x0F) << 12;
        result |= (next() & 0x3F) << 6;
        result |= next() & 0x3F;
    } else if (c & 0xF8) == 0xF0 {
        // 11110xxx, four byte character
        // 11110xxx 10xxxxxx 10xxxxxx 10xxxxxx
        result = (next() & 0x07) << 18;
        result |= (next() & 0x3F) << 12;
        result |= (next() & 0x3F) << 6;
        result |= next() & 0x3F;
    } else {
        // error, invalid unicode
        *cursor += 1;
    }

    result
}

/// `unicode2Chars`, byte-exact: the bytes ES produces, including the
/// sequences that are not valid UTF-8 (see [`unicode2_chars`]).
pub fn unicode2_chars_bytes(unicode: u32) -> Vec<u8> {
    let mut result = Vec::with_capacity(4);

    if unicode < 0x80 {
        // one byte character
        result.push((unicode & 0xFF) as u8);
    } else if unicode < 0x800 {
        // two byte character
        result.push((((unicode >> 6) & 0xFF) | 0xC0) as u8);
        result.push(((unicode & 0x3F) | 0x80) as u8);
    } else if unicode <= 0xFFFF {
        // ES bug fixed: ES tests `< 0xFFFF`, so U+FFFF fell through to the
        // four byte branch (an overlong, invalid encoding).
        // three byte character
        result.push((((unicode >> 12) & 0xFF) | 0xE0) as u8);
        result.push((((unicode >> 6) & 0x3F) | 0x80) as u8);
        result.push(((unicode & 0x3F) | 0x80) as u8);
    } else if unicode <= 0x1fffff {
        // four byte character
        result.push((((unicode >> 18) & 0xFF) | 0xF0) as u8);
        result.push((((unicode >> 12) & 0x3F) | 0x80) as u8);
        result.push((((unicode >> 6) & 0x3F) | 0x80) as u8);
        result.push(((unicode & 0x3F) | 0x80) as u8);
    } else {
        // error, invalid unicode
        result.push(b'?');
    }

    result
}

/// `unicode2Chars`. A Rust `String` must be valid UTF-8: the code points
/// for which ES emits invalid bytes (surrogates, > U+10FFFF) come out as
/// U+FFFD; every valid scalar value is encoded exactly like ES.
pub fn unicode2_chars(unicode: u32) -> String {
    from_bytes(unicode2_chars_bytes(unicode))
}

/// `nextCursor`: byte offset of the character after the one at `cursor`.
pub fn next_cursor(string: &str, cursor: usize) -> usize {
    let s = string.as_bytes();
    let mut result = cursor;

    while result < s.len() {
        result += 1;

        if (byte_at(s, result) & 0xC0) != 0x80 {
            // break if current character is not 10xxxxxx
            break;
        }
    }

    result
}

/// `prevCursor`: byte offset of the character before `cursor`.
pub fn prev_cursor(string: &str, cursor: usize) -> usize {
    let s = string.as_bytes();
    let mut result = cursor;

    while result > 0 {
        result -= 1;

        if (byte_at(s, result) & 0xC0) != 0x80 {
            // break if current character is not 10xxxxxx
            break;
        }
    }

    result
}

/// `moveCursor`: moves `cursor` by `amount` characters.
pub fn move_cursor(string: &str, cursor: usize, amount: i32) -> usize {
    let mut result = cursor;

    if amount > 0 {
        for _ in 0..amount {
            result = next_cursor(string, result);
        }
    } else if amount < 0 {
        for _ in amount..0 {
            result = prev_cursor(string, result);
        }
    }

    result
}

/// `toLower`: [`lower_code_point`] on every character (Batocera's
/// `toLower`, see [`to_upper`]).
pub fn to_lower(string: &str) -> String {
    map_code_points(string, lower_code_point, str::to_ascii_lowercase)
}

/// `toUpper`: [`upper_code_point`] on every character (Batocera's
/// `toUpper` and its case table).
///
/// ES bug fixed: ES upper-cases byte by byte with `toupper` in the C locale
/// (it never calls `setlocale`), i.e. ASCII only, so upper-cased text kept
/// its lower-case accented letters ("VIDéO" for a theme's
/// `forceUppercase`, a menu title or an option list in French). Letters
/// outside Batocera's table are unchanged (`ß` stays `ß`).
///
/// Batocera bug fixed: `toUpper` / `toLower` rewrite the bytes in place,
/// adding the new three-byte sequence to the old one (`+=`) and writing a
/// two-byte sequence for a letter whose other case is ASCII (`ı`), which
/// produced invalid UTF-8; the result here is the converted text.
///
/// ASCII text (the common case) costs one copy, as ES's.
pub fn to_upper(string: &str) -> String {
    map_code_points(string, upper_code_point, str::to_ascii_uppercase)
}

/// `proper` (Batocera): the first character upper-cased, the rest
/// lower-cased.
///
/// Batocera bug fixed: Batocera upper-cases the first byte, splitting a
/// first character that is not ASCII; the first character is
/// upper-cased here.
pub fn proper(string: &str) -> String {
    let mut chars = string.chars();
    match chars.next() {
        None => String::new(),
        Some(first) => {
            let mut out = String::with_capacity(string.len());
            out.push(char::from_u32(upper_code_point(first as u32)).unwrap_or(first));
            out.push_str(&to_lower(chars.as_str()));
            out
        }
    }
}

/// `trim`: strips spaces and tabs only (not newlines).
pub fn trim(string: &str) -> String {
    string.trim_matches([' ', '\t']).to_owned()
}

/// `replace`: replaces every occurrence of `replace` with `with`.
///
/// ES bug fixed: ES searches again from the start of the string after
/// every replacement, so the call never returned when `with` contains
/// `replace` (a ROM path containing `%ROM%` hung the game launch) or
/// `replace` is empty, and text produced by a replacement matched again
/// (`replace("aab", "ab", "b")` was `"b"`). Occurrences are replaced once,
/// left to right; an empty `replace` changes nothing.
pub fn replace(string: &str, replace: &str, with: &str) -> String {
    if replace.is_empty() {
        return string.to_owned();
    }
    string.replace(replace, with)
}

/// `startsWith` (`_string.find(_start) == 0`).
pub fn starts_with(string: &str, start: &str) -> bool {
    string.starts_with(start)
}

/// `endsWith`.
///
/// ES bug fixed: ES compares the position of the *first* occurrence of
/// `end` with `size() - end.size()` (unsigned), so `"custom-a.cfg.cfg"`
/// did not end with `".cfg"` (that custom collection was ignored),
/// `ends_with("x", "")` was `false`, and a suffix one byte longer than the
/// string, not found, "matched" (`npos == size_t(-1)`). This is a plain
/// suffix test.
pub fn ends_with(string: &str, end: &str) -> bool {
    string.ends_with(end)
}

/// `removeParenthesis`: removes every `(...)` and `[...]` group (innermost
/// first), then trims.
pub fn remove_parenthesis(string: &str) -> String {
    const REMOVE: [u8; 4] = *b"()[]";
    let mut string = string.as_bytes().to_vec();
    let mut done = false;

    while !done {
        done = true;

        for i in (0..REMOVE.len()).step_by(2) {
            let end = string.iter().position(|&c| c == REMOVE[i + 1]);
            // find_last_of(c, end): last occurrence at or before `end`
            // (anywhere when `end` is npos)
            let limit = end.map_or(string.len(), |e| e + 1);
            let start = string[..limit].iter().rposition(|&c| c == REMOVE[i]);

            if let (Some(start), Some(end)) = (start, end) {
                string.drain(start..=end);
                done = false;
            }
        }
    }

    // only ASCII bytes were removed
    trim(&from_bytes(string))
}

/// `delimitedStringToVector(string, delimiter, sort = false)`.
///
/// ES quirk: after a delimiter ES skips only one byte (`start = comma + 1`),
/// so with a multi-byte delimiter the following element starts with the
/// rest of the delimiter. Kept: ES only splits on `,` and ` ` (pieces that
/// are not valid UTF-8 are decoded lossily).
///
/// ES bug fixed: with an empty delimiter ES ends with
/// `substr(length() + 1)`, which throws `std::out_of_range` (crash); here
/// the last piece is empty instead.
pub fn delimited_string_to_vector(string: &str, delimiter: &str, sort: bool) -> Vec<String> {
    let s = string.as_bytes();
    let d = delimiter.as_bytes();
    let find = |from: usize| -> Option<usize> {
        if from > s.len() {
            return None;
        }
        if d.is_empty() {
            return Some(from);
        }
        s[from..]
            .windows(d.len())
            .position(|w| w == d)
            .map(|p| p + from)
    };
    let substr =
        |from: usize, to: usize| from_bytes(s[from.min(s.len())..to.min(s.len())].to_vec());

    let mut vector = Vec::new();
    let mut start = 0;
    let mut comma = find(0);

    while let Some(c) = comma {
        vector.push(substr(start, c));
        start = c + 1;
        comma = find(start);
    }

    vector.push(substr(start, s.len()));
    if sort {
        vector.sort_unstable();
    }

    vector
}

/// `vectorToDelimitedString`.
///
/// ES quirks: the vector is always sorted first, and the delimiter is only
/// written once the output is non-empty, so leading empty elements vanish
/// (`["", "a"]` gives `"a"`).
pub fn vector_to_delimited_string(vector: &[String], delimiter: &str) -> String {
    let mut sorted: Vec<&String> = vector.iter().collect();
    sorted.sort_unstable();

    let mut string = String::new();
    for it in sorted {
        if !string.is_empty() {
            string.push_str(delimiter);
        }
        string.push_str(it);
    }

    string
}

/// `scramble`, byte-exact: XORs `input` with `key`. ES reads `key[i]` past
/// the end of the key (`'\0'`, then undefined memory); bytes past the key
/// are XORed with `0` here.
pub fn scramble_bytes(input: &[u8], key: &[u8]) -> Vec<u8> {
    input
        .iter()
        .enumerate()
        .map(|(i, &c)| c ^ byte_at(key, i))
        .collect()
}

/// `scramble` on strings; a result that is not valid UTF-8 is decoded
/// lossily (use [`scramble_bytes`] for binary data).
#[cfg(test)]
pub fn scramble(input: &str, key: &str) -> String {
    from_bytes(scramble_bytes(input.as_bytes(), key.as_bytes()))
}

// ---- Batocera additions (not in ES) ---------------------------------------
//
// Batocera's case table (`toUpper` / `toLower` above), case-insensitive
// compare, search and number parsing, used by the game list sorts and
// filters (`docs/porting/batocera-sort-filter.md`).

mod pinyin;
mod unicode_case;

/// Batocera's `toupperUnicode` (plus ASCII): the upper case of a code
/// point, for the letters of Batocera's case table
/// ([`unicode_case`]); other code points are unchanged.
pub fn upper_code_point(c: u32) -> u32 {
    if c < 0x80 {
        return if (u32::from(b'a')..=u32::from(b'z')).contains(&c) {
            c - 0x20
        } else {
            c
        };
    }
    lookup_case(&unicode_case::UPPER, c)
}

/// Batocera's `tolowerUnicode` (plus ASCII): the lower case of a code
/// point.
///
/// Batocera bug fixed: `tolowerUnicode` binary-searches its table of
/// upper-case letters, which is not sorted, so many upper-case letters
/// (Latin Extended-B, Greek, Georgian...) were never lowered; this is the
/// exact inverse of [`upper_code_point`].
pub fn lower_code_point(c: u32) -> u32 {
    if c < 0x80 {
        return if (u32::from(b'A')..=u32::from(b'Z')).contains(&c) {
            c + 0x20
        } else {
            c
        };
    }
    lookup_case(&unicode_case::LOWER, c)
}

fn lookup_case(table: &[(u16, u16)], c: u32) -> u32 {
    let Ok(key) = u16::try_from(c) else {
        return c;
    };
    match table.binary_search_by_key(&key, |&(from, _)| from) {
        Ok(i) => u32::from(table[i].1),
        Err(_) => c,
    }
}

fn map_code_points(string: &str, f: fn(u32) -> u32, ascii: fn(&str) -> String) -> String {
    if string.is_ascii() {
        return ascii(string);
    }
    // (a converted letter may take one byte less or more: `ı` / `I`)
    let mut out = String::with_capacity(string.len() + 4);
    out.extend(
        string
            .chars()
            .map(|c| char::from_u32(f(c as u32)).unwrap_or(c)),
    );
    out
}

/// The upper-cased code points of `string` up to its end or a NUL, as
/// Batocera's case-insensitive functions read them.
fn folded(string: &str) -> impl Iterator<Item = u32> + '_ {
    string
        .chars()
        .map(|c| upper_code_point(c as u32))
        .take_while(|&c| c != 0)
}

/// Batocera's `compareIgnoreCase`: compares the code points of both
/// strings, upper-cased by [`upper_code_point`]; a string that is a prefix
/// of the other comes first. Same order as comparing
/// [`to_upper`] of both (a NUL ends a string here, which XML text
/// never contains). No allocation.
pub fn compare_ignore_case(name1: &str, name2: &str) -> std::cmp::Ordering {
    folded(name1).cmp(folded(name2))
}

/// Batocera's `startsWithIgnoreCase`: whether `name1` starts with `name2`,
/// compared like [`compare_ignore_case`].
///
/// Batocera bug fixed: when both strings end together Batocera reads past
/// their ends; equal strings start with each other here.
pub fn starts_with_ignore_case(name1: &str, name2: &str) -> bool {
    let mut it1 = folded(name1);
    folded(name2).all(|u2| it1.next() == Some(u2))
}

/// Batocera's `containsIgnoreCase`: whether `what` occurs in `string`,
/// comparing bytes with C's `toupper`, i.e. ASCII letters case-insensitive
/// and every other byte exactly (no accent or Unicode case folding).
///
/// Batocera quirk kept (`std::search`): an empty `what` is found in any
/// non-empty string, and in no empty one.
pub fn contains_ignore_case(string: &str, what: &str) -> bool {
    let (s, w) = (string.as_bytes(), what.as_bytes());
    if w.is_empty() {
        return !s.is_empty();
    }
    s.windows(w.len())
        .any(|window| window.eq_ignore_ascii_case(w))
}

/// The pinyin initials of a CJK ideograph, as a bitmask of `a` (bit 0) to
/// `z` (bit 25); 0 when it has none or is not in the table.
fn pinyin_initials(c: u32) -> u32 {
    if let Some(i) = c.checked_sub(pinyin::FIRST)
        && let Some(&set) = pinyin::INDEX.get(i as usize)
    {
        return pinyin::SETS[usize::from(set)];
    }
    pinyin::OTHERS
        .iter()
        .find(|&&(code, _)| code == c)
        .map_or(0, |&(_, set)| set)
}

/// Batocera's `containsIgnoreCasePinyin`: whether `what` matches a run of
/// consecutive characters of `string`, each byte of `what` matching one
/// character: an ASCII character case-insensitively, a Chinese character
/// when the byte is the initial of one of its pinyin readings (`zg`
/// matches `中国`). `false` when `string` is all ASCII.
///
/// Lean: the initials are a 21 KB table of set indexes (Batocera builds a
/// hash map of 20,903 strings at startup), and the search walks the
/// string instead of building a vector per call.
pub fn contains_ignore_case_pinyin(string: &str, what: &str) -> bool {
    if string.is_ascii() {
        // all chars < 0x80
        return false;
    }
    let matches = |c: char, ch2: u8| -> bool {
        if c.is_ascii() {
            return (c as u8).eq_ignore_ascii_case(&ch2);
        }
        ch2.is_ascii_alphabetic()
            && pinyin_initials(c as u32) & (1 << (ch2.to_ascii_lowercase() - b'a')) != 0
    };
    string.char_indices().any(|(start, _)| {
        let mut chars = string[start..].chars();
        what.bytes()
            .all(|ch2| chars.next().is_some_and(|c| matches(c, ch2)))
    })
}

/// Batocera's `toInteger`: leading spaces, a sign, then decimal digits up
/// to the end, a `.`, a space or a line break; 0 when any other character
/// comes first (`"1-4"` is 0, where C's `atoi` gives 1). Batocera
/// accumulates an `int64_t` and returns it as an `int`.
pub fn to_integer(string: &str) -> i32 {
    // int64_t returned as int
    to_integer_i64(string) as i32
}

/// The `int64_t` Batocera's [`to_integer`] accumulates, before its
/// narrowing to `int` (for the callers that keep the 64-bit value).
pub fn to_integer_i64(string: &str) -> i64 {
    let b = string.trim_start_matches(' ').as_bytes();
    let (neg, digits) = match b.first() {
        Some(b'-') => (true, &b[1..]),
        Some(b'+') => (false, &b[1..]),
        _ => (false, b),
    };
    let mut value: i64 = 0;
    for &c in digits {
        if matches!(c, b'.' | b' ' | b'\r' | b'\n' | 0) {
            break;
        }
        if !c.is_ascii_digit() {
            return 0;
        }
        value = value.wrapping_mul(10).wrapping_add(i64::from(c - b'0'));
    }
    // Batocera bug fixed: `-value` overflows on the most negative
    // value ("-9223372036854775808"), undefined behavior in C++ (and a
    // panic in a debug build); it wraps here
    if neg { value.wrapping_neg() } else { value }
}

/// Batocera's `split(s, separator, removeEmptyEntries)`: the pieces of
/// `string` between the separators, without the empty ones when
/// `remove_empty`; nothing for an empty string. Borrowed, no allocation.
pub fn split_entries(
    string: &str,
    separator: char,
    remove_empty: bool,
) -> impl Iterator<Item = &str> {
    (!string.is_empty())
        .then(|| string.split(separator))
        .into_iter()
        .flatten()
        .filter(move |piece| !remove_empty || !piece.is_empty())
}

/// Batocera's `isKorean(unsigned int)`: the Hangul compatibility consonants
/// and vowels (ㄱ to ㅣ) and the Hangul syllables (가 to 힣).
pub fn is_korean(uni: u32) -> bool {
    matches!(uni, 0x3131..=0x3163 | 0xAC00..=0xD7A3)
}

/// Whether `text` is longer than the ASCII `suffix` and ends with it, in
/// any case. Compares bytes: slicing the text at `len - 4` panics when its
/// last characters are not ASCII (a file named in Japanese, without
/// extension).
#[must_use]
pub fn has_suffix_ignore_case(text: &str, suffix: &str) -> bool {
    text.len() > suffix.len()
        && text.as_bytes()[text.len() - suffix.len()..].eq_ignore_ascii_case(suffix.as_bytes())
}

/// Batocera's `trim`: strips spaces, tabs and line breaks (ES's [`trim`]
/// strips spaces and tabs only).
pub fn trim_whitespace(string: &str) -> &str {
    string.trim_matches([' ', '\t', '\r', '\n'])
}

/// Batocera's `key=value` files (`batocera.conf`, path overrides, theme
/// subset settings): the key and value of each line, split at its first
/// `=`, without the lines starting with `#` or `;` and those with an
/// empty key or value. Lines are `str::lines` (a `\r` before the `\n`
/// dropped), or, when `split_cr`, also end at any `\r`.
pub fn key_value_lines(text: &str, split_cr: bool) -> impl Iterator<Item = (&str, &str)> {
    let lines = (!split_cr).then(|| text.lines()).into_iter().flatten();
    let cr_lines = split_cr
        .then(|| text.split(['\r', '\n']))
        .into_iter()
        .flatten();
    lines
        .chain(cr_lines)
        .filter(|line| !line.starts_with('#') && !line.starts_with(';'))
        .filter_map(|line| line.split_once('='))
        .filter(|(key, value)| !key.is_empty() && !value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unicode_round_trip() {
        for (cp, bytes) in [
            (0x41u32, &b"A"[..]),
            (0xE9, "é".as_bytes()),
            (0x2191, "↑".as_bytes()),
            (0x1F600, "😀".as_bytes()),
        ] {
            assert_eq!(unicode2_chars_bytes(cp), bytes);
            let s = unicode2_chars(cp);
            let mut cursor = 0;
            assert_eq!(chars2_unicode(&s, &mut cursor), cp);
            assert_eq!(cursor, bytes.len());
        }
        // ES bug fixed: ES wrote U+FFFF with the four byte form
        assert_eq!(unicode2_chars_bytes(0xFFFF), vec![0xEF, 0xBF, 0xBF]);
        assert_eq!(unicode2_chars(0xFFFF), "\u{FFFF}");
        assert_eq!(unicode2_chars(0x200000), "?");
    }

    #[test]
    fn chars2_unicode_invalid_and_past_end() {
        let s = "é";
        // cursor on a continuation byte: '?' and one byte forward
        let mut cursor = 1;
        assert_eq!(chars2_unicode(s, &mut cursor), '?' as u32);
        assert_eq!(cursor, 2);
        // at the end ES reads the terminating NUL
        let mut cursor = 2;
        assert_eq!(chars2_unicode(s, &mut cursor), 0);
        assert_eq!(cursor, 3);
    }

    #[test]
    fn cursors() {
        let s = "aé😀b";
        assert_eq!(next_cursor(s, 0), 1);
        assert_eq!(next_cursor(s, 1), 3);
        assert_eq!(next_cursor(s, 3), 7);
        assert_eq!(next_cursor(s, 7), 8);
        assert_eq!(next_cursor(s, 8), 8);
        assert_eq!(prev_cursor(s, 8), 7);
        assert_eq!(prev_cursor(s, 7), 3);
        assert_eq!(prev_cursor(s, 3), 1);
        assert_eq!(prev_cursor(s, 0), 0);
        assert_eq!(move_cursor(s, 0, 3), 7);
        assert_eq!(move_cursor(s, 8, -2), 3);
        assert_eq!(move_cursor(s, 8, -10), 0);
        assert_eq!(move_cursor(s, 0, 10), 8);
        assert_eq!(move_cursor(s, 3, 0), 3);
    }

    #[test]
    fn case_and_trim() {
        // ES bug fixed: not ASCII only (Batocera's table)
        assert_eq!(to_lower("AbC Éé"), "abc éé");
        assert_eq!(to_upper("abc éÉ"), "ABC ÉÉ");
        assert_eq!(to_upper("Vidéo développeur"), "VIDÉO DÉVELOPPEUR");
        assert_eq!(to_upper("rechercher/aléatoire"), "RECHERCHER/ALÉATOIRE");
        assert_eq!(proper("éTÉ"), "Été");
        assert_eq!(proper("console"), "Console");
        assert_eq!(proper("PORTABLE CONSOLE"), "Portable console");
        assert_eq!(proper(""), "");
        assert_eq!(trim(" \t a b \t"), "a b");
        assert_eq!(trim("\na\n"), "\na\n");
        assert_eq!(trim(" \t "), "");
        assert_eq!(trim(""), "");
    }

    #[test]
    fn replace_rescans_from_start() {
        // ES bug fixed: ES rescanned ("b"), and looped forever on the next
        // two
        assert_eq!(replace("aab", "ab", "b"), "ab");
        assert_eq!(
            replace("%ROM%", "%ROM%", "/roms/%ROM%.nes"),
            "/roms/%ROM%.nes"
        );
        assert_eq!(replace("abc", "", "x"), "abc");
        assert_eq!(replace("a b c", " ", "%20"), "a%20b%20c");
        assert_eq!(replace("%ROM% %ROM%", "%ROM%", "x"), "x x");
        assert_eq!(replace("abc", "d", "e"), "abc");
        assert_eq!(replace("ééx", "éx", "y"), "éy");
    }

    #[test]
    fn starts_ends_with() {
        assert!(starts_with("abc", "ab"));
        assert!(starts_with("abc", ""));
        assert!(!starts_with("abc", "bc"));
        assert!(ends_with("abc", "bc"));
        assert!(ends_with("abc", "abc"));
        assert!(!ends_with("abc", "ab"));
        // ES bugs fixed: first occurrence compared, unsigned wrap
        assert!(ends_with("abab", "ab"));
        assert!(ends_with("custom-a.cfg.cfg", ".cfg"));
        assert!(ends_with("x", ""));
        assert!(ends_with("", ""));
        assert!(!ends_with("ab", "abc"));
        assert!(!ends_with("ab", "xyz"));
        assert!(!ends_with("ab", "wxyz"));
    }

    #[test]
    fn remove_parenthesis_cases() {
        assert_eq!(remove_parenthesis("Sonic (USA) [!]"), "Sonic");
        assert_eq!(remove_parenthesis("A (b (c) d) e"), "A  e");
        assert_eq!(remove_parenthesis("x) (y"), "x) (y");
        assert_eq!(remove_parenthesis("Game (Rev 1)(Europe)"), "Game");
        assert_eq!(remove_parenthesis("[a(b]c)"), "[a");
        assert_eq!(remove_parenthesis("Été (FR)"), "Été");
    }

    #[test]
    fn delimited_vectors() {
        assert_eq!(
            delimited_string_to_vector("a,an,the", ",", false),
            ["a", "an", "the"]
        );
        assert_eq!(
            delimited_string_to_vector("c,a,b", ",", true),
            ["a", "b", "c"]
        );
        assert_eq!(delimited_string_to_vector("", ",", false), [""]);
        assert_eq!(
            delimited_string_to_vector("a,,b,", ",", false),
            ["a", "", "b", ""]
        );
        assert_eq!(
            delimited_string_to_vector("B,a,C", ",", true),
            ["B", "C", "a"]
        );
        // ES quirk: only one byte of a multi-byte delimiter is skipped
        assert_eq!(delimited_string_to_vector("a::b", "::", false), ["a", ":b"]);
        assert_eq!(
            delimited_string_to_vector("ab", "", false),
            ["", "", "", ""]
        );

        let v = vec!["b".to_owned(), "a".to_owned()];
        assert_eq!(vector_to_delimited_string(&v, ","), "a,b");
        let v = vec!["a".to_owned(), String::new(), "b".to_owned()];
        assert_eq!(vector_to_delimited_string(&v, ","), "a,b");
        assert_eq!(vector_to_delimited_string(&[], ","), "");
    }

    #[test]
    fn batocera_case_table() {
        use std::cmp::Ordering::*;

        // tables sorted for the binary searches, and inverse of each other
        for table in [&unicode_case::UPPER[..], &unicode_case::LOWER[..]] {
            assert!(table.windows(2).all(|w| w[0].0 < w[1].0));
        }
        for &(lower, upper) in &unicode_case::UPPER {
            assert_eq!(upper_code_point(u32::from(lower)), u32::from(upper));
            if upper >= 0x80 {
                assert_eq!(lower_code_point(u32::from(upper)), u32::from(lower));
            }
        }
        assert_eq!(unicode_case::UPPER.len(), 640);

        assert_eq!(to_upper("été ÿ ı ⓐ ｚ abc"), "ÉTÉ Ÿ I Ⓐ Ｚ ABC");
        assert_eq!(to_lower("ÉTÉ Ÿ Ⓐ Ｚ ABC Ǝ"), "été ÿ ⓐ ｚ abc ɘ");
        // outside the table: unchanged (no full Unicode case mapping)
        assert_eq!(to_upper("ǝ ß ﬀ 😀"), "ǝ ß ﬀ 😀");

        assert_eq!(compare_ignore_case("abc", "ABC"), Equal);
        assert_eq!(compare_ignore_case("été", "ÉTÉ"), Equal);
        assert_eq!(compare_ignore_case("ab", "abc"), Less);
        assert_eq!(compare_ignore_case("abc", "AB"), Greater);
        // by code point after folding: '_' after the letters, as in ES
        assert_eq!(compare_ignore_case("_x", "z"), Greater);
        assert_eq!(compare_ignore_case("Zelda", "été"), Less);
        assert_eq!(compare_ignore_case("", ""), Equal);
        assert_eq!(compare_ignore_case("a\0b", "A"), Equal);
        // same order as the folded strings
        let words = [
            "Été", "ete", "Ägypten", "zz", "ZZ", "_", "1942", "", "ı", "I",
        ];
        for a in words {
            for b in words {
                assert_eq!(
                    compare_ignore_case(a, b),
                    to_upper(a).cmp(&to_upper(b)),
                    "{a} {b}"
                );
            }
        }

        assert!(starts_with_ignore_case("Super Mario", "super"));
        assert!(starts_with_ignore_case("ÉTÉ", "été"));
        assert!(starts_with_ignore_case("abc", "abc"));
        assert!(starts_with_ignore_case("abc", ""));
        assert!(!starts_with_ignore_case("ab", "abc"));
        assert!(!starts_with_ignore_case("abc", "b"));
    }

    #[test]
    fn batocera_search() {
        assert!(contains_ignore_case("Super Mario Bros", "mario"));
        assert!(contains_ignore_case("Super Mario Bros", "O BRO"));
        assert!(!contains_ignore_case("Super Mario", "luigi"));
        // ASCII only: no Unicode case or accent folding
        assert!(!contains_ignore_case("Pokémon", "POKÉMON"));
        assert!(!contains_ignore_case("Pokémon", "pokemon"));
        assert!(contains_ignore_case("Pokémon", "KéM"));
        // std::search quirk
        assert!(contains_ignore_case("a", ""));
        assert!(!contains_ignore_case("", ""));

        // 中 = zhong, 国 = guo, 王 = wang
        assert!(contains_ignore_case_pinyin("中国", "zg"));
        assert!(contains_ignore_case_pinyin("超级中国2", "ZG2"));
        assert!(contains_ignore_case_pinyin("a中国", "AZ"));
        assert!(!contains_ignore_case_pinyin("中国", "gz"));
        assert!(!contains_ignore_case_pinyin("中国", "zgx"));
        assert!(!contains_ignore_case_pinyin("王", "1"));
        assert!(contains_ignore_case_pinyin("王", "w"));
        // U+3007 (〇), outside the main range
        assert!(contains_ignore_case_pinyin("〇", "l"));
        // all ASCII: never (the plain search handles it)
        assert!(!contains_ignore_case_pinyin("abc", "a"));
        assert!(contains_ignore_case_pinyin("中", ""));
        assert_eq!(pinyin_initials(0x4E00), 1 << (b'y' - b'a'));
        assert_eq!(pinyin_initials(0x4DFF), 0);
        assert_eq!(pinyin_initials(0x9FA6), 0);
        assert_eq!(
            pinyin_initials(0x4E04),
            1 << (b's' - b'a'),
            "repeated initials ('ss')"
        );
        assert_eq!(pinyin_initials(0x4E06), 0, "no initials");
    }

    #[test]
    fn batocera_numbers_and_split() {
        assert_eq!(to_integer("12"), 12);
        assert_eq!(to_integer("  -7"), -7);
        assert_eq!(to_integer("+3.9"), 3);
        assert_eq!(to_integer("4 players"), 4);
        assert_eq!(to_integer("1-4"), 0);
        assert_eq!(to_integer("abc"), 0);
        assert_eq!(to_integer("12a"), 0);
        assert_eq!(to_integer("a12"), 0);
        assert_eq!(to_integer(""), 0);
        assert_eq!(to_integer("5\r\n"), 5);
        assert_eq!(
            to_integer("3000000000"),
            -1_294_967_296,
            "int64_t narrowed to int"
        );
        assert_eq!(to_integer_i64("3000000000"), 3_000_000_000);
        assert_eq!(to_integer_i64("-9223372036854775808"), i64::MIN);
        assert_eq!(to_integer("-9223372036854775808"), 0);
        assert_eq!(
            to_integer_i64("99999999999999999999"),
            7_766_279_631_452_241_919
        );

        let kv: Vec<_> =
            key_value_lines("#a=1\nb=2\r\n;c=3\nd=\n=e\nf\ng=h=i\rj=k", false).collect();
        assert_eq!(kv, [("b", "2"), ("g", "h=i\rj=k")]);
        let kv: Vec<_> = key_value_lines("g=h\rj=k\r\n#x=y", true).collect();
        assert_eq!(kv, [("g", "h"), ("j", "k")]);

        let v: Vec<&str> = split_entries("a,,b,", ',', true).collect();
        assert_eq!(v, ["a", "b"]);
        let v: Vec<&str> = split_entries("a,,b,", ',', false).collect();
        assert_eq!(v, ["a", "", "b", ""]);
        assert_eq!(split_entries("", ',', false).count(), 0);
        assert_eq!(split_entries(",", ',', true).count(), 0);

        assert_eq!(trim_whitespace(" \r\n\tx y\n"), "x y");
        assert_eq!(trim(" \nx\n "), "\nx\n");
    }

    #[test]
    fn korean_code_points() {
        // ㄱ, ㅣ, 가, 힣 and their neighbours
        assert!(is_korean(0x3131) && is_korean(0x3163));
        assert!(is_korean(0xAC00) && is_korean(0xD7A3));
        assert!(!is_korean(0x3130) && !is_korean(0x3164));
        assert!(!is_korean(0xABFF) && !is_korean(0xD7A4));
        // Hangul Jamo and the old compatibility jamo are not
        assert!(!is_korean(0x1100) && !is_korean(0x3165));
    }

    #[test]
    fn scramble_is_xor() {
        let key = "key";
        let scrambled = scramble_bytes(b"ABC", key.as_bytes());
        assert_eq!(scramble_bytes(&scrambled, key.as_bytes()), b"ABC");
        assert_eq!(scramble("ab", ""), "ab");
        assert_eq!(scramble("\x01", "\x03"), "\x02");
    }

    #[test]
    fn suffixes_are_compared_after_any_character() {
        assert!(has_suffix_ignore_case("a.ZIP", ".zip"));
        assert!(has_suffix_ignore_case("ゼルダ.zip", ".zip"));
        // nothing before it, or shorter
        assert!(!has_suffix_ignore_case(".zip", ".zip"));
        assert!(!has_suffix_ignore_case("zip", ".zip"));
        // the cut falls inside a character
        for name in ["ゼルダの伝説", "ééé", "a\u{fffd}end", "😀😀b"] {
            assert!(!has_suffix_ignore_case(name, ".zip"), "{name}");
            assert!(!has_suffix_ignore_case(name, ".7z"), "{name}");
        }
    }
}
