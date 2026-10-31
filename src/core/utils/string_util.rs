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
    } else if unicode < 0xFFFF {
        // ES quirk: U+FFFF itself falls through to the four byte branch
        // (overlong encoding).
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
/// for which ES emits invalid bytes (surrogates, U+FFFF, > U+10FFFF) come
/// out as U+FFFD; every valid scalar value is encoded exactly like ES.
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

/// `toLower`: byte-wise `tolower` in the C locale (ES never calls
/// `setlocale`), i.e. ASCII only.
pub fn to_lower(string: &str) -> String {
    string.to_ascii_lowercase()
}

/// `toUpper`: byte-wise `toupper` in the C locale, i.e. ASCII only.
pub fn to_upper(string: &str) -> String {
    string.to_ascii_uppercase()
}

/// `trim`: strips spaces and tabs only (not newlines).
pub fn trim(string: &str) -> String {
    string.trim_matches([' ', '\t']).to_owned()
}

/// `replace`: replaces every occurrence of `replace` with `with`.
///
/// ES quirk: ES searches again from the start of the string after every
/// replacement, so text produced by a replacement can match again
/// (`replace("aab", "ab", "b")` is `"b"`, not `"ab"`), and the call never
/// returns when `with` contains `replace` or `replace` is empty. Both are
/// kept. A new match can only start less than `replace.len()` bytes before
/// the previous replacement, so the search resumes there: same result as
/// ES without rescanning the untouched prefix.
pub fn replace(string: &str, replace: &str, with: &str) -> String {
    let mut string = string.to_owned();
    let mut from = 0;

    while let Some(found) = string[from..].find(replace) {
        let pos = from + found;
        string.replace_range(pos..pos + replace.len(), with);
        // resume where a match overlapping the inserted text could start
        from = pos.saturating_sub(replace.len().saturating_sub(1));
        while !string.is_char_boundary(from) {
            from -= 1;
        }
    }

    string
}

/// `startsWith` (`_string.find(_start) == 0`).
pub fn starts_with(string: &str, start: &str) -> bool {
    string.starts_with(start)
}

/// `endsWith`.
///
/// ES quirk: ES compares the position of the *first* occurrence of `end`
/// with `size() - end.size()` (unsigned), so:
/// * `ends_with("abab", "ab")` is `false` (first match at 0);
/// * `ends_with("x", "")` is `false` for any non-empty string;
/// * `ends_with(s, e)` is `true` when `e` is exactly one byte longer than
///   `s` and not found (`npos == size_t(-1)`).
pub fn ends_with(string: &str, end: &str) -> bool {
    let expected = string.len().wrapping_sub(end.len());
    match string.find(end) {
        Some(pos) => pos == expected,
        None => usize::MAX == expected,
    }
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
/// rest of the delimiter. Kept (pieces that are not valid UTF-8 are decoded
/// lossily). With an empty delimiter ES ends with `substr(length() + 1)`,
/// which throws `std::out_of_range`; here the last piece is empty instead.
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
pub fn scramble(input: &str, key: &str) -> String {
    from_bytes(scramble_bytes(input.as_bytes(), key.as_bytes()))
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
        // ES quirk: U+FFFF is written with the four byte form
        assert_eq!(unicode2_chars_bytes(0xFFFF), vec![0xF0, 0x8F, 0xBF, 0xBF]);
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
        assert_eq!(to_lower("AbC Éé"), "abc Éé");
        assert_eq!(to_upper("abc éÉ"), "ABC éÉ");
        assert_eq!(trim(" \t a b \t"), "a b");
        assert_eq!(trim("\na\n"), "\na\n");
        assert_eq!(trim(" \t "), "");
        assert_eq!(trim(""), "");
    }

    #[test]
    fn replace_rescans_from_start() {
        assert_eq!(replace("aab", "ab", "b"), "b");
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
        // ES quirks
        assert!(!ends_with("abab", "ab"));
        assert!(!ends_with("x", ""));
        assert!(ends_with("", ""));
        assert!(ends_with("ab", "abc"));
        assert!(ends_with("ab", "xyz"));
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
    fn scramble_is_xor() {
        let key = "key";
        let scrambled = scramble_bytes(b"ABC", key.as_bytes());
        assert_eq!(scramble_bytes(&scrambled, key.as_bytes()), b"ABC");
        assert_eq!(scramble("ab", ""), "ab");
        assert_eq!(scramble("\x01", "\x03"), "\x02");
    }
}
