//! The part of RapidJSON 1.1.0 (`rapidjson::Document`) the TheGamesDB
//! scraper uses: `Parse` with the default flags, `GetParseError_En`, and
//! the `Value` queries (`IsInt`, `IsString`, `HasMember`, `operator[]`,
//! member iteration).
//!
//! Not an ES file: ES links RapidJSON. A hand-written reader is used here
//! instead of a JSON crate because ES's observable behavior depends on
//! RapidJSON's details:
//!
//! * the parse error texts end up in the scraper's error message, shown
//!   to the user;
//! * `IsInt()` is true only for numbers written without fraction or
//!   exponent that fit in an `int`;
//! * objects keep duplicate member names, `HasMember` / `operator[]` find
//!   the first one, member iteration sees all of them in document order;
//! * `GetString()` is a C string: a string holding `\u0000` stops there
//!   when ES copies it into an `std::string`;
//! * the input is the C string of the HTTP content (it ends at the first
//!   NUL byte), and encodings are not validated (no
//!   `kParseValidateEncodingFlag`).
//!
//! RapidJSON asserts (`RAPIDJSON_ASSERT`, undefined behavior in release
//! builds) when `HasMember` is called on a value that is not an object;
//! here it answers false.

use std::borrow::Cow;

/// `rapidjson::ParseErrorCode` (the codes the default reader can produce).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseErrorCode {
    DocumentEmpty,
    DocumentRootNotSingular,
    ValueInvalid,
    ObjectMissName,
    ObjectMissColon,
    ObjectMissCommaOrCurlyBracket,
    ArrayMissCommaOrSquareBracket,
    StringUnicodeEscapeInvalidHex,
    StringUnicodeSurrogateInvalid,
    StringEscapeInvalid,
    StringMissQuotationMark,
    StringInvalidEncoding,
    NumberTooBig,
    NumberMissFraction,
    NumberMissExponent,
    /// `kParseErrorTermination`: here, a value nested deeper than
    /// [`MAX_DEPTH`].
    Termination,
}

/// The deepest nesting of arrays and objects parsed.
///
/// ES bug fixed: RapidJSON's default reader recurses once per level, so an
/// answer of a few kilobytes of `[[[[...` (a scraper server, the web API's
/// game import) overflowed the stack and killed the frontend. Deeper
/// values fail with `kParseErrorTermination`; real answers nest less than
/// ten levels.
pub const MAX_DEPTH: usize = 256;

/// `rapidjson::GetParseError_En`.
pub fn get_parse_error_en(code: ParseErrorCode) -> &'static str {
    use ParseErrorCode::*;
    match code {
        DocumentEmpty => "The document is empty.",
        DocumentRootNotSingular => "The document root must not be followed by other values.",
        ValueInvalid => "Invalid value.",
        ObjectMissName => "Missing a name for object member.",
        ObjectMissColon => "Missing a colon after a name of object member.",
        ObjectMissCommaOrCurlyBracket => "Missing a comma or '}' after an object member.",
        ArrayMissCommaOrSquareBracket => "Missing a comma or ']' after an array element.",
        StringUnicodeEscapeInvalidHex => "Incorrect hex digit after \\u escape in string.",
        StringUnicodeSurrogateInvalid => "The surrogate pair in string is invalid.",
        StringEscapeInvalid => "Invalid escape character in string.",
        StringMissQuotationMark => "Missing a closing quotation mark in string.",
        StringInvalidEncoding => "Invalid encoding in string.",
        NumberTooBig => "Number too big to be stored in double.",
        NumberMissFraction => "Miss fraction part in number.",
        NumberMissExponent => "Miss exponent in number.",
        Termination => "Terminate parsing due to Handler error.",
    }
}

/// `rapidjson::Value`.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    False,
    True,
    /// A number for which `IsInt()` is true.
    Int(i32),
    /// Any other number (`int64`, `uint`, `double`...).
    Number(f64),
    /// The raw bytes of the string (may hold NUL bytes and, as RapidJSON
    /// does not validate encodings, invalid UTF-8).
    String(Vec<u8>),
    Array(Vec<Value>),
    /// Members in document order, duplicates included.
    Object(Vec<(Vec<u8>, Value)>),
}

/// The `Null` value `operator[]` hands out for a missing member (RapidJSON
/// asserts there).
static NULL: Value = Value::Null;

impl Value {
    pub fn is_int(&self) -> bool {
        matches!(self, Value::Int(_))
    }

    /// `GetInt()`; 0 for anything that is not an int (RapidJSON asserts).
    pub fn get_int(&self) -> i32 {
        match self {
            Value::Int(i) => *i,
            _ => 0,
        }
    }

    pub fn is_string(&self) -> bool {
        matches!(self, Value::String(_))
    }

    /// `std::string(GetString())`: the bytes up to the first NUL, decoded
    /// lossily; `""` for anything that is not a string.
    pub fn get_string(&self) -> Cow<'_, str> {
        match self {
            Value::String(s) => {
                let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
                String::from_utf8_lossy(&s[..end])
            }
            _ => Cow::Borrowed(""),
        }
    }

    pub fn is_array(&self) -> bool {
        matches!(self, Value::Array(_))
    }

    pub fn is_object(&self) -> bool {
        matches!(self, Value::Object(_))
    }

    /// `Size()` of an array; 0 for anything else.
    pub fn size(&self) -> usize {
        match self {
            Value::Array(a) => a.len(),
            _ => 0,
        }
    }

    /// `operator[](index)` of an array; `Null` when out of range.
    pub fn at(&self, index: usize) -> &Value {
        match self {
            Value::Array(a) => a.get(index).unwrap_or(&NULL),
            _ => &NULL,
        }
    }

    /// `FindMember(name)`: the first member called `name`. The query is a
    /// C string (`HasMember(key.c_str())`): it ends at its first NUL.
    pub fn find_member(&self, name: &str) -> Option<&Value> {
        let name = name.as_bytes();
        let name = &name[..name.iter().position(|&c| c == 0).unwrap_or(name.len())];
        match self {
            Value::Object(members) => members
                .iter()
                .find(|(n, _)| n.as_slice() == name)
                .map(|(_, v)| v),
            _ => None,
        }
    }

    /// `HasMember(name)` (false for a value that is not an object, where
    /// RapidJSON asserts).
    pub fn has_member(&self, name: &str) -> bool {
        self.find_member(name).is_some()
    }

    /// `operator[](name)`: the first member called `name`, `Null` when
    /// there is none (RapidJSON asserts).
    pub fn get(&self, name: &str) -> &Value {
        self.find_member(name).unwrap_or(&NULL)
    }

    /// The member `name` as a string, `None` when there is none or it is
    /// not a string (the Batocera engines' `HasMember` + `IsString` +
    /// `GetString`).
    pub fn string_member(&self, name: &str) -> Option<String> {
        let value = self.find_member(name)?;
        value.is_string().then(|| value.get_string().into_owned())
    }

    /// `MemberBegin()` .. `MemberEnd()`: all members, in document order.
    pub fn members(&self) -> impl Iterator<Item = (&[u8], &Value)> {
        let members: &[(Vec<u8>, Value)] = match self {
            Value::Object(m) => m,
            _ => &[],
        };
        members.iter().map(|(n, v)| (n.as_slice(), v))
    }
}

/// `rapidjson::Document`: `Parse` + `HasParseError` / `GetParseError`.
#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    root: Value,
    error: Option<ParseErrorCode>,
}

impl Document {
    /// `Document doc; doc.Parse(text)`. `text` is a C string: parsing
    /// stops at its first NUL byte.
    pub fn parse(text: &[u8]) -> Self {
        let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
        let mut reader = Reader {
            s: &text[..end],
            pos: 0,
            depth: 0,
        };
        match reader.parse() {
            Ok(root) => Self { root, error: None },
            Err(code) => Self {
                root: Value::Null,
                error: Some(code),
            },
        }
    }

    pub fn has_parse_error(&self) -> bool {
        self.error.is_some()
    }

    pub fn get_parse_error(&self) -> Option<ParseErrorCode> {
        self.error
    }

    /// The root value (`Document` derives from `Value` in RapidJSON).
    pub fn root(&self) -> &Value {
        &self.root
    }
}

/// `GenericReader` with `kParseDefaultFlags` (recursive, like RapidJSON's
/// default reader).
struct Reader<'a> {
    s: &'a [u8],
    pos: usize,
    /// The arrays and objects open around the current value.
    depth: usize,
}

type ParseResult<T> = Result<T, ParseErrorCode>;

impl Reader<'_> {
    /// `Peek()`: `'\0'` at the end of the C string.
    fn peek(&self) -> u8 {
        self.s.get(self.pos).copied().unwrap_or(0)
    }

    fn take(&mut self) -> u8 {
        let c = self.peek();
        if self.pos < self.s.len() {
            self.pos += 1;
        }
        c
    }

    fn consume(&mut self, expect: u8) -> bool {
        if self.peek() == expect && expect != 0 {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    /// `SkipWhitespace`: space, `\n`, `\r`, `\t`.
    fn skip_whitespace(&mut self) {
        while matches!(self.peek(), b' ' | b'\n' | b'\r' | b'\t') {
            self.pos += 1;
        }
    }

    /// `Parse<kParseDefaultFlags>`.
    fn parse(&mut self) -> ParseResult<Value> {
        self.skip_whitespace();
        if self.peek() == 0 {
            return Err(ParseErrorCode::DocumentEmpty);
        }
        let value = self.parse_value()?;
        self.skip_whitespace();
        if self.peek() != 0 {
            return Err(ParseErrorCode::DocumentRootNotSingular);
        }
        Ok(value)
    }

    fn parse_value(&mut self) -> ParseResult<Value> {
        match self.peek() {
            b'n' => self.parse_literal(b"null", Value::Null),
            b't' => self.parse_literal(b"true", Value::True),
            b'f' => self.parse_literal(b"false", Value::False),
            b'"' => self.parse_string().map(Value::String),
            b'{' => self.nested(Self::parse_object),
            b'[' => self.nested(Self::parse_array),
            _ => self.parse_number(),
        }
    }

    /// Parses an array or an object one level deeper ([`MAX_DEPTH`]).
    fn nested(&mut self, parse: fn(&mut Self) -> ParseResult<Value>) -> ParseResult<Value> {
        if self.depth >= MAX_DEPTH {
            return Err(ParseErrorCode::Termination);
        }
        self.depth += 1;
        let value = parse(self);
        self.depth -= 1;
        value
    }

    fn parse_literal(&mut self, literal: &[u8], value: Value) -> ParseResult<Value> {
        self.take();
        for &c in &literal[1..] {
            if !self.consume(c) {
                return Err(ParseErrorCode::ValueInvalid);
            }
        }
        Ok(value)
    }

    fn parse_object(&mut self) -> ParseResult<Value> {
        self.take(); // Skip '{'
        let mut members = Vec::new();
        self.skip_whitespace();
        if self.consume(b'}') {
            return Ok(Value::Object(members));
        }
        loop {
            if self.peek() != b'"' {
                return Err(ParseErrorCode::ObjectMissName);
            }
            let name = self.parse_string()?;
            self.skip_whitespace();
            if !self.consume(b':') {
                return Err(ParseErrorCode::ObjectMissColon);
            }
            self.skip_whitespace();
            let value = self.parse_value()?;
            members.push((name, value));
            self.skip_whitespace();
            match self.peek() {
                b',' => {
                    self.take();
                    self.skip_whitespace();
                }
                b'}' => {
                    self.take();
                    return Ok(Value::Object(members));
                }
                _ => return Err(ParseErrorCode::ObjectMissCommaOrCurlyBracket),
            }
        }
    }

    fn parse_array(&mut self) -> ParseResult<Value> {
        self.take(); // Skip '['
        let mut elements = Vec::new();
        self.skip_whitespace();
        if self.consume(b']') {
            return Ok(Value::Array(elements));
        }
        loop {
            elements.push(self.parse_value()?);
            self.skip_whitespace();
            if self.consume(b',') {
                self.skip_whitespace();
            } else if self.consume(b']') {
                return Ok(Value::Array(elements));
            } else {
                return Err(ParseErrorCode::ArrayMissCommaOrSquareBracket);
            }
        }
    }

    /// `ParseHex4`.
    fn parse_hex4(&mut self) -> ParseResult<u32> {
        let mut codepoint = 0u32;
        for _ in 0..4 {
            let c = self.peek();
            let digit = match c {
                b'0'..=b'9' => c - b'0',
                b'A'..=b'F' => c - b'A' + 10,
                b'a'..=b'f' => c - b'a' + 10,
                _ => return Err(ParseErrorCode::StringUnicodeEscapeInvalidHex),
            };
            codepoint = (codepoint << 4) + u32::from(digit);
            self.take();
        }
        Ok(codepoint)
    }

    /// `ParseStringToStream`: the raw bytes of a string.
    fn parse_string(&mut self) -> ParseResult<Vec<u8>> {
        self.take(); // Skip '\"'
        let mut out = Vec::new();
        loop {
            let c = self.peek();
            if c == b'\\' {
                // Escape
                self.take();
                let e = self.peek();
                let escaped = match e {
                    b'"' => Some(b'"'),
                    b'\\' => Some(b'\\'),
                    b'/' => Some(b'/'),
                    b'b' => Some(0x08),
                    b'f' => Some(0x0C),
                    b'n' => Some(b'\n'),
                    b'r' => Some(b'\r'),
                    b't' => Some(b'\t'),
                    _ => None,
                };
                if let Some(escaped) = escaped {
                    self.take();
                    out.push(escaped);
                } else if e == b'u' {
                    // Unicode
                    self.take();
                    let mut codepoint = self.parse_hex4()?;
                    if (0xD800..=0xDBFF).contains(&codepoint) {
                        // Handle UTF-16 surrogate pair
                        if !self.consume(b'\\') || !self.consume(b'u') {
                            return Err(ParseErrorCode::StringUnicodeSurrogateInvalid);
                        }
                        let codepoint2 = self.parse_hex4()?;
                        if !(0xDC00..=0xDFFF).contains(&codepoint2) {
                            return Err(ParseErrorCode::StringUnicodeSurrogateInvalid);
                        }
                        codepoint =
                            (((codepoint - 0xD800) << 10) | (codepoint2 - 0xDC00)) + 0x10000;
                    }
                    // RapidJSON 1.1.0 encodes a lone low surrogate as is
                    encode_utf8(&mut out, codepoint);
                } else {
                    return Err(ParseErrorCode::StringEscapeInvalid);
                }
            } else if c == b'"' {
                // Closing double quote
                self.take();
                return Ok(out);
            } else if c < 0x20 {
                // RFC 4627: unescaped = %x20-21 / %x23-5B / %x5D-10FFFF
                if c == 0 {
                    return Err(ParseErrorCode::StringMissQuotationMark);
                }
                return Err(ParseErrorCode::StringInvalidEncoding);
            } else {
                out.push(c);
                self.take();
            }
        }
    }

    /// `ParseNumber`.
    fn parse_number(&mut self) -> ParseResult<Value> {
        let start = self.pos;

        // Parse minus
        let minus = self.consume(b'-');

        // Parse int: zero / ( digit1-9 *DIGIT )
        let mut integer: u64 = 0;
        let mut integer_overflow = false;
        match self.peek() {
            b'0' => {
                self.take();
            }
            b'1'..=b'9' => {
                while self.peek().is_ascii_digit() {
                    let d = u64::from(self.take() - b'0');
                    match integer.checked_mul(10).and_then(|v| v.checked_add(d)) {
                        Some(v) => integer = v,
                        None => integer_overflow = true,
                    }
                }
            }
            _ => return Err(ParseErrorCode::ValueInvalid),
        }

        let mut use_double = integer_overflow;

        // Parse frac = decimal-point 1*DIGIT
        if self.consume(b'.') {
            if !self.peek().is_ascii_digit() {
                return Err(ParseErrorCode::NumberMissFraction);
            }
            while self.peek().is_ascii_digit() {
                self.take();
            }
            use_double = true;
        }

        // Parse exp = e [ minus / plus ] 1*DIGIT
        if self.consume(b'e') || self.consume(b'E') {
            if !self.consume(b'+') {
                self.consume(b'-');
            }
            if !self.peek().is_ascii_digit() {
                return Err(ParseErrorCode::NumberMissExponent);
            }
            while self.peek().is_ascii_digit() {
                self.take();
            }
            use_double = true;
        }

        if !use_double {
            // Int(-i) when i <= 0x80000000, Uint(i) with kIntFlag when
            // i <= 0x7FFFFFFF
            if minus && integer <= 0x8000_0000 {
                return Ok(Value::Int((integer as i64).wrapping_neg() as i32));
            }
            if !minus && integer <= 0x7FFF_FFFF {
                return Ok(Value::Int(integer as i32));
            }
            let d = integer as f64;
            return Ok(Value::Number(if minus { -d } else { d }));
        }

        let literal = std::str::from_utf8(&self.s[start..self.pos]).unwrap_or("0");
        let d: f64 = literal.parse().unwrap_or(0.0);
        if !d.is_finite() {
            return Err(ParseErrorCode::NumberTooBig);
        }
        Ok(Value::Number(d))
    }
}

/// `UTF8::Encode`.
fn encode_utf8(out: &mut Vec<u8>, codepoint: u32) {
    if codepoint <= 0x7F {
        out.push(codepoint as u8);
    } else if codepoint <= 0x7FF {
        out.push((0xC0 | ((codepoint >> 6) & 0xFF)) as u8);
        out.push((0x80 | (codepoint & 0x3F)) as u8);
    } else if codepoint <= 0xFFFF {
        out.push((0xE0 | ((codepoint >> 12) & 0xFF)) as u8);
        out.push((0x80 | ((codepoint >> 6) & 0x3F)) as u8);
        out.push((0x80 | (codepoint & 0x3F)) as u8);
    } else {
        out.push((0xF0 | ((codepoint >> 18) & 0xFF)) as u8);
        out.push((0x80 | ((codepoint >> 12) & 0x3F)) as u8);
        out.push((0x80 | ((codepoint >> 6) & 0x3F)) as u8);
        out.push((0x80 | (codepoint & 0x3F)) as u8);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ParseErrorCode::*;

    fn err(text: &str) -> Option<ParseErrorCode> {
        Document::parse(text.as_bytes()).get_parse_error()
    }

    #[test]
    fn parse_errors() {
        assert_eq!(err(""), Some(DocumentEmpty));
        assert_eq!(err(" \n\t"), Some(DocumentEmpty));
        assert_eq!(err("<html>"), Some(ValueInvalid));
        assert_eq!(err("{} x"), Some(DocumentRootNotSingular));
        assert_eq!(err("01"), Some(DocumentRootNotSingular));
        assert_eq!(err("nul"), Some(ValueInvalid));
        assert_eq!(err("{a:1}"), Some(ObjectMissName));
        assert_eq!(err("{\"a\":1,}"), Some(ObjectMissName));
        assert_eq!(err("{\"a\" 1}"), Some(ObjectMissColon));
        assert_eq!(
            err("{\"a\":1 \"b\":2}"),
            Some(ObjectMissCommaOrCurlyBracket)
        );
        assert_eq!(err("[1 2]"), Some(ArrayMissCommaOrSquareBracket));
        assert_eq!(err("[1,]"), Some(ValueInvalid));
        assert_eq!(err("\"\\u12g4\""), Some(StringUnicodeEscapeInvalidHex));
        assert_eq!(err("\"\\ud800x\""), Some(StringUnicodeSurrogateInvalid));
        assert_eq!(
            err("\"\\ud800\\u0041\""),
            Some(StringUnicodeSurrogateInvalid)
        );
        assert_eq!(err("\"\\x\""), Some(StringEscapeInvalid));
        assert_eq!(err("\"abc"), Some(StringMissQuotationMark));
        assert_eq!(err("\"a\tb\""), Some(StringInvalidEncoding));
        assert_eq!(err("1e400"), Some(NumberTooBig));
        assert_eq!(err("1."), Some(NumberMissFraction));
        assert_eq!(err("1e+"), Some(NumberMissExponent));
        assert_eq!(err("-"), Some(ValueInvalid));
        // the content is a C string
        assert_eq!(err("{}\0garbage"), None);
        assert_eq!(err("\0{}"), Some(DocumentEmpty));
        assert_eq!(get_parse_error_en(ValueInvalid), "Invalid value.");
        assert_eq!(
            get_parse_error_en(Termination),
            "Terminate parsing due to Handler error."
        );
        assert_eq!(
            get_parse_error_en(ObjectMissCommaOrCurlyBracket),
            "Missing a comma or '}' after an object member."
        );
    }

    #[test]
    fn nesting_is_bounded() {
        // ES bug fixed: deep nesting overflowed the stack
        let nested =
            |depth: usize, open: &str, close: &str| open.repeat(depth) + &close.repeat(depth);
        assert_eq!(err(&nested(MAX_DEPTH, "[", "]")), None);
        assert_eq!(err(&nested(MAX_DEPTH + 1, "[", "]")), Some(Termination));
        let objects = "{\"a\":".repeat(MAX_DEPTH - 1) + "{}" + &"}".repeat(MAX_DEPTH - 1);
        assert_eq!(err(&objects), None);
        let objects = "{\"a\":".repeat(MAX_DEPTH) + "{}" + &"}".repeat(MAX_DEPTH);
        assert_eq!(err(&objects), Some(Termination));
        // a megabyte of brackets: an error, not a crash
        assert_eq!(err(&"[".repeat(1 << 20)), Some(Termination));
        // the depth is per path, not per document
        let wide = format!("[{}]", vec![nested(MAX_DEPTH - 1, "[", "]"); 3].join(","));
        assert_eq!(err(&wide), None);
    }

    #[test]
    fn values() {
        let doc = Document::parse(
            br#"{"a": 1, "a": 2, "big": 2147483648, "neg": -2147483648, "f": 1.0,
                "e": 1e2, "s": "x\u00e9\ud83d\ude00\n", "nul": "ab\u0000cd",
                "arr": [true, false, null], "o": {}}"#,
        );
        assert!(!doc.has_parse_error());
        let root = doc.root();
        assert!(root.is_object());
        // first duplicate wins, iteration sees both
        assert_eq!(root.get("a").get_int(), 1);
        assert_eq!(root.members().filter(|(n, _)| *n == b"a").count(), 2);
        assert!(!root.get("big").is_int());
        assert_eq!(root.get("neg").get_int(), i32::MIN);
        assert!(!root.get("f").is_int());
        assert!(!root.get("e").is_int());
        assert_eq!(root.get("s").get_string(), "xé😀\n");
        assert_eq!(root.get("nul").get_string(), "ab");
        assert_eq!(root.get("arr").size(), 3);
        assert_eq!(*root.get("arr").at(0), Value::True);
        assert_eq!(*root.get("arr").at(9), Value::Null);
        assert!(root.get("o").is_object());
        assert!(!root.has_member("missing"));
        assert!(!root.get("arr").has_member("a"));
        assert_eq!(*Document::parse(b"-0").root(), Value::Int(0));
    }
}
