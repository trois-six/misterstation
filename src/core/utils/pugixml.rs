//! Port of pugixml 1.15's DOM parser (`xml_document::load_file`,
//! `load_string`, `load_buffer`), the XML library ES is built with
//! (`external/pugixml`, submodule commit `ee86beb`). Not an ES file:
//! every ES file loader (`es_systems.cfg`, `gamelist.xml`, themes,
//! `es_settings.cfg`, `es_input.cfg`, MAME names, collections,
//! ScreenScraper answers) goes through it, so MiSTerStation must accept,
//! reject and decode exactly what it does.
//!
//! pugixml is MIT licensed, Copyright (c) 2006-2025 Arseny Kapoulkine; its
//! license is in `LICENSES/pugixml.txt`.
//!
//! # What is ported
//!
//! * encoding detection (BOMs, `<?xml ... encoding="latin1"?>`) and the
//!   conversion of UTF-16, UTF-32 and Latin-1 input to UTF-8, with
//!   pugixml's decoders (invalid sequences are skipped);
//! * the in-place parser (`xml_parser`): every `parse_*` option, the
//!   `strconv_*` functions with their gaps, character and entity
//!   references (unknown ones are kept verbatim, `&#1;` gives a control
//!   character, `&#0;` ends the string like a C string does), the
//!   end-of-buffer handling of the last character (`endch`), the error
//!   statuses and their offsets, and `status_no_document_element`;
//! * the read-only node API ES uses: `child`, `next_sibling`, `children`,
//!   `attribute`, `text`, `child_value`, `find_child_by_attribute`, and the
//!   value conversions (`as_int`, `as_float`, ..., `set_value` formatting).
//!
//! A failed load keeps what was parsed before the error, like pugixml
//! (`InputManager::writeDeviceConfig` saves such a partial document).
//!
//! # Representation
//!
//! Nodes and attributes live in two arrays indexed by `u32` (no allocation
//! per node). pugixml's strings are C strings inside the parse buffer; here
//! the buffer is parsed in place exactly like pugixml (same writes, same
//! terminators), and a name or value is the range of the buffer up to its
//! first NUL. The parsed buffer is validated as UTF-8 once, as a whole, and
//! kept as the document's string table: no string is copied. When it is not
//! valid UTF-8 (raw Latin-1 bytes in a file without declaration, a
//! surrogate written by `&#xD800;`), every string is copied into a new
//! table instead, lossily converted when it is not valid UTF-8 itself, as
//! every MiSTerStation string is UTF-8.
//!
//! # Example
//!
//! ```
//! use misterstation::core::utils::pugixml::XmlDocument;
//!
//! let mut doc = XmlDocument::new();
//! let result = doc.load_string("<gameList><game id='1'><name>A &amp; B</name></game></gameList>");
//! assert!(result.ok());
//! let game = doc.child("gameList").and_then(|l| l.child("game")).unwrap();
//! assert_eq!(game.attribute("id").map(|a| a.as_int()), Some(1));
//! assert_eq!(game.child_value_named("name"), "A & B");
//!
//! let result = doc.load_string("<a><b></a>");
//! assert_eq!(result.description(), "Start-end tags mismatch");
//! assert_eq!(result.offset, 8);
//! ```

use std::ffi::CString;
use std::fmt;
use std::io::Read;

// Parsing options (pugixml.hpp) ------------------------------------------------

/// Minimal parsing mode (equivalent to turning all other flags off).
pub const PARSE_MINIMAL: u32 = 0x0000;
/// Processing instructions are added to the DOM tree.
pub const PARSE_PI: u32 = 0x0001;
/// Comments are added to the DOM tree.
pub const PARSE_COMMENTS: u32 = 0x0002;
/// CDATA sections are added to the DOM tree.
pub const PARSE_CDATA: u32 = 0x0004;
/// Whitespace-only PCDATA sections are added to the DOM tree.
pub const PARSE_WS_PCDATA: u32 = 0x0008;
/// Character and entity references are expanded.
pub const PARSE_ESCAPES: u32 = 0x0010;
/// EOL characters are normalized (CR/LF and CR to LF).
pub const PARSE_EOL: u32 = 0x0020;
/// Whitespace characters of attribute values are converted to spaces.
pub const PARSE_WCONV_ATTRIBUTE: u32 = 0x0040;
/// Attribute values are normalized (trimmed, inner whitespace collapsed).
pub const PARSE_WNORM_ATTRIBUTE: u32 = 0x0080;
/// The document declaration is added to the DOM tree.
pub const PARSE_DECLARATION: u32 = 0x0100;
/// The document type declaration is added to the DOM tree.
pub const PARSE_DOCTYPE: u32 = 0x0200;
/// Whitespace-only PCDATA that is the only child of its element is kept.
pub const PARSE_WS_PCDATA_SINGLE: u32 = 0x0400;
/// Leading and trailing whitespace of PCDATA is trimmed.
pub const PARSE_TRIM_PCDATA: u32 = 0x0800;
/// A document without element nodes is accepted, top-level PCDATA kept.
pub const PARSE_FRAGMENT: u32 = 0x1000;
/// PCDATA is stored in the element value when possible.
pub const PARSE_EMBED_PCDATA: u32 = 0x2000;
/// Adjacent PCDATA fragments (split by comments or PIs) are merged.
pub const PARSE_MERGE_PCDATA: u32 = 0x4000;
/// The default parsing mode, the one every ES loader uses.
pub const PARSE_DEFAULT: u32 = PARSE_CDATA | PARSE_ESCAPES | PARSE_WCONV_ATTRIBUTE | PARSE_EOL;
/// Every node type is added to the DOM tree.
pub const PARSE_FULL: u32 =
    PARSE_DEFAULT | PARSE_PI | PARSE_COMMENTS | PARSE_DECLARATION | PARSE_DOCTYPE;

// Types ------------------------------------------------------------------------

/// `xml_node_type`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XmlNodeType {
    /// Empty (null) node handle.
    Null,
    /// A document tree's absolute root.
    Document,
    /// Element tag, i.e. `<node/>`.
    Element,
    /// Plain character data, i.e. `text`.
    Pcdata,
    /// Character data, i.e. `<![CDATA[text]]>`.
    Cdata,
    /// Comment tag, i.e. `<!-- text -->`.
    Comment,
    /// Processing instruction, i.e. `<?name?>`.
    Pi,
    /// Document declaration, i.e. `<?xml version="1.0"?>`.
    Declaration,
    /// Document type declaration, i.e. `<!DOCTYPE doc>`.
    Doctype,
}

/// `xml_encoding`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XmlEncoding {
    /// Auto-detect input encoding using BOM or < / <? detection.
    Auto,
    /// UTF8 encoding.
    Utf8,
    /// Little-endian UTF16.
    Utf16Le,
    /// Big-endian UTF16.
    Utf16Be,
    /// UTF16 with native endianness.
    Utf16,
    /// Little-endian UTF32.
    Utf32Le,
    /// Big-endian UTF32.
    Utf32Be,
    /// UTF32 with native endianness.
    Utf32,
    /// The same encoding `wchar_t` has (UTF32 on Linux).
    Wchar,
    /// ISO-8859-1 (also known as Latin-1).
    Latin1,
}

/// `xml_parse_status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XmlParseStatus {
    /// No error.
    Ok,
    /// File was not found during `load_file()`.
    FileNotFound,
    /// Error reading from file/stream.
    IoError,
    /// Could not allocate memory.
    OutOfMemory,
    /// Internal error occurred.
    InternalError,
    /// Parser could not determine tag type.
    UnrecognizedTag,
    /// Parsing error occurred while parsing document declaration/processing
    /// instruction.
    BadPi,
    /// Parsing error occurred while parsing comment.
    BadComment,
    /// Parsing error occurred while parsing CDATA section.
    BadCdata,
    /// Parsing error occurred while parsing document type declaration.
    BadDoctype,
    /// Parsing error occurred while parsing PCDATA section.
    BadPcdata,
    /// Parsing error occurred while parsing start element tag.
    BadStartElement,
    /// Parsing error occurred while parsing element attribute.
    BadAttribute,
    /// Parsing error occurred while parsing end element tag.
    BadEndElement,
    /// There was a mismatch of start-end tags (closing tag had incorrect
    /// name, some tag was not closed or there was an excessive closing tag).
    EndElementMismatch,
    /// Unable to append nodes since root type is not an element or document.
    AppendInvalidRoot,
    /// Parsing resulted in a document without element nodes.
    NoDocumentElement,
}

/// `xml_parse_result`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct XmlParseResult {
    /// Parsing status.
    pub status: XmlParseStatus,
    /// Last parsed offset (in bytes of the UTF-8 parse buffer).
    pub offset: isize,
    /// Source document encoding.
    pub encoding: XmlEncoding,
}

impl Default for XmlParseResult {
    /// `xml_parse_result()`: `status_internal_error`.
    fn default() -> Self {
        Self {
            status: XmlParseStatus::InternalError,
            offset: 0,
            encoding: XmlEncoding::Auto,
        }
    }
}

impl XmlParseResult {
    /// `make_parse_result(status, offset)`.
    fn new(status: XmlParseStatus, offset: isize) -> Self {
        Self {
            status,
            offset,
            encoding: XmlEncoding::Auto,
        }
    }

    /// `operator bool`: parsing succeeded.
    pub fn ok(&self) -> bool {
        self.status == XmlParseStatus::Ok
    }

    /// `description()`: the error text ES logs.
    pub fn description(&self) -> &'static str {
        use XmlParseStatus as S;
        match self.status {
            S::Ok => "No error",

            S::FileNotFound => "File was not found",
            S::IoError => "Error reading from file/stream",
            S::OutOfMemory => "Could not allocate memory",
            S::InternalError => "Internal error occurred",

            S::UnrecognizedTag => "Could not determine tag type",

            S::BadPi => "Error parsing document declaration/processing instruction",
            S::BadComment => "Error parsing comment",
            S::BadCdata => "Error parsing CDATA section",
            S::BadDoctype => "Error parsing document type declaration",
            S::BadPcdata => "Error parsing PCDATA section",
            S::BadStartElement => "Error parsing start element tag",
            S::BadAttribute => "Error parsing element attribute",
            S::BadEndElement => "Error parsing end element tag",
            S::EndElementMismatch => "Start-end tags mismatch",

            S::AppendInvalidRoot => "Unable to append nodes: root is not an element or document",

            S::NoDocumentElement => "No document element found",
        }
    }
}

impl fmt::Display for XmlParseResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.description())
    }
}

/// No node / no string.
const NONE: u32 = u32::MAX;

/// The deepest nesting of elements a document may have.
///
/// MiSTerStation: pugixml parses any depth (iteratively), but the code
/// walking the parsed tree here recurses (the copy into
/// [`xml_writer`](super::xml_writer), its writer, the theme loader), so a
/// few kilobytes of `<a><a><a>...` (a gamelist, a theme, a scraper answer)
/// overflowed the stack and killed the frontend. A deeper element fails
/// the parse with `status_out_of_memory` (pugixml's status for a resource
/// it cannot get), keeping the tree parsed before it. Real files nest
/// fewer than ten levels.
pub const MAX_DEPTH: usize = 256;

/// The most nodes reserved before parsing (`load_buffer_impl`).
///
/// MiSTerStation: the reservation was one node (44 bytes) per `<` byte,
/// so a file of `<` reserved 44 times its size (1.1 GB for 25 MB) before
/// failing at its first tag. Larger documents grow as they parse. 256 Ki
/// nodes (11 MiB) cover a gamelist of about 20,000 games.
const MAX_RESERVED_NODES: usize = 256 * 1024;

/// The largest file `load_file` reads (it reads files whole, like
/// pugixml).
///
/// MiSTerStation: pugixml fails with `status_out_of_memory` when the
/// buffer cannot be allocated; here a failed allocation aborts the
/// program, so a larger file fails the same way before trying. Far above
/// any real gamelist, theme or settings file.
pub const MAX_FILE_SIZE: u64 = 256 * 1024 * 1024;

/// A string of the document: during parsing, `start` is the offset of a C
/// string in the parse buffer; afterwards a range of the string table.
/// `start == NONE` is pugixml's null pointer (read as `""`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Str {
    start: u32,
    len: u32,
}

impl Str {
    const NULL: Str = Str {
        start: NONE,
        len: 0,
    };

    fn at(offset: usize) -> Str {
        Str {
            start: offset as u32,
            len: 0,
        }
    }

    fn is_null(self) -> bool {
        self.start == NONE
    }
}

/// `xml_node_struct`.
#[derive(Debug, Clone, Copy)]
struct NodeData {
    kind: XmlNodeType,
    name: Str,
    value: Str,
    parent: u32,
    first_child: u32,
    next_sibling: u32,
    /// The attributes of a node are contiguous in `attrs`.
    first_attr: u32,
    attr_count: u32,
}

impl NodeData {
    fn new(kind: XmlNodeType, parent: u32) -> Self {
        Self {
            kind,
            name: Str::NULL,
            value: Str::NULL,
            parent,
            first_child: NONE,
            next_sibling: NONE,
            first_attr: 0,
            attr_count: 0,
        }
    }
}

/// `xml_attribute_struct`.
#[derive(Debug, Clone, Copy)]
struct AttrData {
    name: Str,
    value: Str,
}

/// `xml_document`: the parsed tree. Node 0 is the document node.
#[derive(Debug, Clone)]
pub struct XmlDocument {
    strings: String,
    nodes: Vec<NodeData>,
    attrs: Vec<AttrData>,
}

impl Default for XmlDocument {
    fn default() -> Self {
        Self::new()
    }
}

// Character types ----------------------------------------------------------------

const CT_PARSE_PCDATA: u8 = 1; // \0, &, \r, <
const CT_PARSE_ATTR: u8 = 2; // \0, &, \r, ', "
const CT_PARSE_ATTR_WS: u8 = 4; // \0, &, \r, ', ", \n, tab
const CT_SPACE: u8 = 8; // \r, \n, space, tab
const CT_PARSE_CDATA: u8 = 16; // \0, ], >, \r
const CT_PARSE_COMMENT: u8 = 32; // \0, -, >, \r
const CT_SYMBOL: u8 = 64; // Any symbol > 127, a-z, A-Z, 0-9, _, :, -, .
const CT_START_SYMBOL: u8 = 128; // Any symbol > 127, a-z, A-Z, _, :
/// The stop type of `strconv_attribute_impl::parse_wnorm`.
const CT_PARSE_ATTR_WNORM: u8 = CT_PARSE_ATTR_WS | CT_SPACE;

#[rustfmt::skip]
static CHARTYPE_TABLE: [u8; 256] = [
    55,  0,   0,   0,   0,   0,   0,   0,      0,   12,  12,  0,   0,   63,  0,   0,   // 0-15
    0,   0,   0,   0,   0,   0,   0,   0,      0,   0,   0,   0,   0,   0,   0,   0,   // 16-31
    8,   0,   6,   0,   0,   0,   7,   6,      0,   0,   0,   0,   0,   96,  64,  0,   // 32-47
    64,  64,  64,  64,  64,  64,  64,  64,     64,  64,  192, 0,   1,   0,   48,  0,   // 48-63
    0,   192, 192, 192, 192, 192, 192, 192,    192, 192, 192, 192, 192, 192, 192, 192, // 64-79
    192, 192, 192, 192, 192, 192, 192, 192,    192, 192, 192, 0,   0,   16,  0,   192, // 80-95
    0,   192, 192, 192, 192, 192, 192, 192,    192, 192, 192, 192, 192, 192, 192, 192, // 96-111
    192, 192, 192, 192, 192, 192, 192, 192,    192, 192, 192, 0, 0, 0, 0, 0,           // 112-127

    192, 192, 192, 192, 192, 192, 192, 192,    192, 192, 192, 192, 192, 192, 192, 192, // 128+
    192, 192, 192, 192, 192, 192, 192, 192,    192, 192, 192, 192, 192, 192, 192, 192,
    192, 192, 192, 192, 192, 192, 192, 192,    192, 192, 192, 192, 192, 192, 192, 192,
    192, 192, 192, 192, 192, 192, 192, 192,    192, 192, 192, 192, 192, 192, 192, 192,
    192, 192, 192, 192, 192, 192, 192, 192,    192, 192, 192, 192, 192, 192, 192, 192,
    192, 192, 192, 192, 192, 192, 192, 192,    192, 192, 192, 192, 192, 192, 192, 192,
    192, 192, 192, 192, 192, 192, 192, 192,    192, 192, 192, 192, 192, 192, 192, 192,
    192, 192, 192, 192, 192, 192, 192, 192,    192, 192, 192, 192, 192, 192, 192, 192,
];

/// `PUGI_IMPL_IS_CHARTYPE(c, ct)`.
#[inline]
fn is_chartype(c: u8, ct: u8) -> bool {
    CHARTYPE_TABLE[usize::from(c)] & ct != 0
}

/// `PUGI_IMPL_SCANWHILE(!IS_CHARTYPE(*s, ct))`: the first offset from `s`
/// whose character has type `ct`. The buffer always ends with a NUL, which
/// has every "stop" type.
///
/// MiSTerStation: the stop types of the `strconv_*` functions (a handful
/// of ASCII characters each, [`stops`]) are searched a word at a time
/// ([`scan_until_any`]); any other type byte by byte with the table, as
/// pugixml does. Tests check that both give the same offsets.
#[inline]
fn scan_until(b: &[u8], s: usize, ct: u8) -> usize {
    #[cfg(test)]
    if tests::table_scan() {
        return scan_until_table(b, s, ct);
    }
    match stops(ct) {
        Some(set) => scan_until_any(b, s, set),
        None => scan_until_table(b, s, ct),
    }
}

/// [`scan_until`] byte by byte with [`CHARTYPE_TABLE`] (pugixml's loop).
#[inline]
fn scan_until_table(b: &[u8], s: usize, ct: u8) -> usize {
    b[s..]
        .iter()
        .position(|&c| is_chartype(c, ct))
        .map_or(b.len(), |p| s + p)
}

// Word-at-a-time scanning ----------------------------------------------------------
//
// MiSTerStation: most of a document's bytes are text and attribute values,
// which pugixml scans one byte (one table lookup) at a time for the few
// characters that end them (`scan_until`), and string lengths are measured
// with `memchr` (`c_strlen`). These look at a machine word at a time
// instead (4 bytes on the DE10-Nano, 8 on 64-bit), with the classic
// "has a zero byte" bit trick: plain integer operations, no SIMD, no
// `unsafe`, the same offsets.

/// Bytes per word of the word-at-a-time scans.
const WORD: usize = std::mem::size_of::<usize>();
/// `0x0101...`: 1 in every byte.
const LOW_BITS: usize = usize::MAX / 255;
/// `0x8080...`: the high bit of every byte.
const HIGH_BITS: usize = LOW_BITS << 7;

/// The characters of each `scan_until` stop type ([`CHARTYPE_TABLE`]'s
/// characters of that type); `None` for the other types.
const fn stops(ct: u8) -> Option<&'static [u8]> {
    match ct {
        CT_PARSE_PCDATA => Some(b"\0&\r<"),
        CT_PARSE_ATTR => Some(b"\0&\r'\""),
        CT_PARSE_ATTR_WS => Some(b"\0&\r'\"\n\t"),
        CT_PARSE_ATTR_WNORM => Some(b"\0&\r'\"\n\t "),
        CT_PARSE_CDATA => Some(b"\0]>\r"),
        CT_PARSE_COMMENT => Some(b"\0->\r"),
        _ => None,
    }
}

/// The bytes of `word` equal to one of `set` (all below 0x80): their high
/// bit is set in the result. Exact for the lowest such byte (a byte above
/// it may be flagged by the borrow), which is all the scans read: the
/// result is non-zero if and only if a byte of `word` is in `set`.
#[inline(always)]
fn word_matches(word: usize, set: &[u8]) -> usize {
    let mut found = 0;
    for &c in set {
        debug_assert!(c < 0x80);
        // a byte of `x` is zero where `word` has `c`
        let x = word ^ (LOW_BITS * usize::from(c));
        found |= x.wrapping_sub(LOW_BITS) & !x;
    }
    found & HIGH_BITS
}

/// The first offset from `s` whose byte is in `set` (`b.len()` if none):
/// `b[s..].iter().position(|c| set.contains(c))`, a word at a time.
#[inline(always)]
fn scan_until_any(b: &[u8], mut s: usize, set: &[u8]) -> usize {
    while let Some(word) = b.get(s..).and_then(<[u8]>::first_chunk::<WORD>) {
        let found = word_matches(usize::from_le_bytes(*word), set);
        if found != 0 {
            // the lowest byte in memory order is the least significant
            return s + (found.trailing_zeros() / 8) as usize;
        }
        s += WORD;
    }
    b[s..]
        .iter()
        .position(|c| set.contains(c))
        .map_or(b.len(), |p| s + p)
}

/// `PUGI_IMPL_SCANWHILE(IS_CHARTYPE(*s, ct))`.
#[inline]
fn scan_while(b: &[u8], s: usize, ct: u8) -> usize {
    b[s..]
        .iter()
        .position(|&c| !is_chartype(c, ct))
        .map_or(b.len(), |p| s + p)
}

/// `PUGI_IMPL_SKIPWS()`.
#[inline]
fn skip_ws(b: &[u8], s: usize) -> usize {
    scan_while(b, s, CT_SPACE)
}

// Encoding detection and conversion ------------------------------------------------

fn native_utf16() -> XmlEncoding {
    if cfg!(target_endian = "little") {
        XmlEncoding::Utf16Le
    } else {
        XmlEncoding::Utf16Be
    }
}

fn native_utf32() -> XmlEncoding {
    if cfg!(target_endian = "little") {
        XmlEncoding::Utf32Le
    } else {
        XmlEncoding::Utf32Be
    }
}

/// `parse_declaration_encoding`: the value of the `encoding` pseudo
/// attribute of a leading `<?xml` declaration.
fn parse_declaration_encoding(data: &[u8]) -> Option<&[u8]> {
    let size = data.len();

    // check if we have a non-empty XML declaration
    if size < 6 || !(data.starts_with(b"<?xml") && is_chartype(data[5], CT_SPACE)) {
        return None;
    }

    // scan XML declaration until the encoding field
    let mut i = 6;
    while i + 1 < size {
        // declaration can not contain ? in quoted values
        if data[i] == b'?' {
            return None;
        }

        if data[i] == b'e' && data[i + 1] == b'n' {
            let mut offset = i;
            let scan_char = |offset: &mut usize, ch: u8| -> Option<()> {
                if *offset >= size || data[*offset] != ch {
                    return None;
                }
                *offset += 1;
                Some(())
            };
            let scan_space = |offset: &mut usize| {
                while *offset < size && is_chartype(data[*offset], CT_SPACE) {
                    *offset += 1;
                }
            };

            // encoding follows the version field which can't contain 'en' so this has to be the encoding if XML is well formed
            for &c in b"encoding" {
                scan_char(&mut offset, c)?;
            }

            // S? = S?
            scan_space(&mut offset);
            scan_char(&mut offset, b'=')?;
            scan_space(&mut offset);

            // the only two valid delimiters are ' and "
            let delimiter = if offset < size && data[offset] == b'"' {
                b'"'
            } else {
                b'\''
            };

            scan_char(&mut offset, delimiter)?;

            let start = offset;
            while offset < size && is_chartype(data[offset], CT_SYMBOL) {
                offset += 1;
            }
            let encoding = &data[start..offset];

            scan_char(&mut offset, delimiter)?;

            return Some(encoding);
        }
        i += 1;
    }

    None
}

/// `guess_buffer_encoding`.
fn guess_buffer_encoding(data: &[u8]) -> XmlEncoding {
    use XmlEncoding as E;

    // skip encoding autodetection if input buffer is too small
    if data.len() < 4 {
        return E::Utf8;
    }

    let (d0, d1, d2, d3) = (data[0], data[1], data[2], data[3]);

    // look for BOM in first few bytes
    if d0 == 0 && d1 == 0 && d2 == 0xfe && d3 == 0xff {
        return E::Utf32Be;
    }
    if d0 == 0xff && d1 == 0xfe && d2 == 0 && d3 == 0 {
        return E::Utf32Le;
    }
    if d0 == 0xfe && d1 == 0xff {
        return E::Utf16Be;
    }
    if d0 == 0xff && d1 == 0xfe {
        return E::Utf16Le;
    }
    if d0 == 0xef && d1 == 0xbb && d2 == 0xbf {
        return E::Utf8;
    }

    // look for <, <? or <?xm in various encodings
    if d0 == 0 && d1 == 0 && d2 == 0 && d3 == 0x3c {
        return E::Utf32Be;
    }
    if d0 == 0x3c && d1 == 0 && d2 == 0 && d3 == 0 {
        return E::Utf32Le;
    }
    if d0 == 0 && d1 == 0x3c && d2 == 0 && d3 == 0x3f {
        return E::Utf16Be;
    }
    if d0 == 0x3c && d1 == 0 && d2 == 0x3f && d3 == 0 {
        return E::Utf16Le;
    }

    // look for utf16 < followed by node name (this may fail, but is better than utf8 since it's zero terminated so early)
    if d0 == 0 && d1 == 0x3c {
        return E::Utf16Be;
    }
    if d0 == 0x3c && d1 == 0 {
        return E::Utf16Le;
    }

    // no known BOM detected; parse declaration
    if d0 == 0x3c
        && d1 == 0x3f
        && d2 == 0x78
        && d3 == 0x6d
        && let Some(enc) = parse_declaration_encoding(data)
    {
        // iso-8859-1 (case-insensitive)
        if enc.len() == 10
            && (enc[0] | b' ') == b'i'
            && (enc[1] | b' ') == b's'
            && (enc[2] | b' ') == b'o'
            && &enc[3..] == b"-8859-1"
        {
            return E::Latin1;
        }

        // latin1 (case-insensitive)
        if enc.len() == 6
            && (enc[0] | b' ') == b'l'
            && (enc[1] | b' ') == b'a'
            && (enc[2] | b' ') == b't'
            && (enc[3] | b' ') == b'i'
            && (enc[4] | b' ') == b'n'
            && enc[5] == b'1'
        {
            return E::Latin1;
        }
    }

    E::Utf8
}

/// `get_buffer_encoding`.
fn get_buffer_encoding(encoding: XmlEncoding, data: &[u8]) -> XmlEncoding {
    match encoding {
        // replace wchar encoding with utf implementation (wchar_t is 32-bit on Linux)
        XmlEncoding::Wchar => native_utf32(),
        // replace utf16 encoding with utf16 with specific endianness
        XmlEncoding::Utf16 => native_utf16(),
        // replace utf32 encoding with utf32 with specific endianness
        XmlEncoding::Utf32 => native_utf32(),
        // only do autodetection if no explicit encoding is requested
        XmlEncoding::Auto => guess_buffer_encoding(data),
        other => other,
    }
}

/// `utf8_writer::any`. Code points above U+10FFFF are written with the
/// truncated lead byte, like pugixml.
fn utf8_write(out: &mut [u8], at: usize, ch: u32) -> usize {
    if ch < 0x80 {
        // U+0000..U+007F
        out[at] = ch as u8;
        at + 1
    } else if ch < 0x800 {
        // U+0080..U+07FF
        out[at] = (0xC0 | (ch >> 6)) as u8;
        out[at + 1] = (0x80 | (ch & 0x3F)) as u8;
        at + 2
    } else if ch < 0x10000 {
        // U+0800..U+FFFF
        out[at] = (0xE0 | (ch >> 12)) as u8;
        out[at + 1] = (0x80 | ((ch >> 6) & 0x3F)) as u8;
        out[at + 2] = (0x80 | (ch & 0x3F)) as u8;
        at + 3
    } else {
        // U+10000..U+10FFFF
        out[at] = (0xF0 | (ch >> 18)) as u8;
        out[at + 1] = (0x80 | ((ch >> 12) & 0x3F)) as u8;
        out[at + 2] = (0x80 | ((ch >> 6) & 0x3F)) as u8;
        out[at + 3] = (0x80 | (ch & 0x3F)) as u8;
        at + 4
    }
}

fn utf8_push(out: &mut Vec<u8>, ch: u32) {
    let mut tmp = [0u8; 4];
    let len = utf8_write(&mut tmp, 0, ch);
    out.extend_from_slice(&tmp[..len]);
}

/// `utf16_decoder::process` with `utf8_writer`.
fn decode_utf16(data: &[u8], big_endian: bool, out: &mut Vec<u8>) {
    let units: Vec<u16> = data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| {
            if big_endian {
                u16::from_be_bytes([c[0], c[1]])
            } else {
                u16::from_le_bytes([c[0], c[1]])
            }
        })
        .collect();
    let mut i = 0;
    while i < units.len() {
        let lead = units[i];

        if lead < 0xD800 || u32::from(lead).wrapping_sub(0xE000) < 0x2000 {
            // U+0000..U+D7FF, U+E000..U+FFFF
            utf8_push(out, u32::from(lead));
            i += 1;
        } else if u32::from(lead).wrapping_sub(0xD800) < 0x400 && i + 1 < units.len() {
            // surrogate pair lead
            let next = units[i + 1];
            if u32::from(next).wrapping_sub(0xDC00) < 0x400 {
                utf8_push(
                    out,
                    0x10000 + ((u32::from(lead) & 0x3ff) << 10) + (u32::from(next) & 0x3ff),
                );
                i += 2;
            } else {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
}

/// `utf32_decoder::process` with `utf8_writer`.
fn decode_utf32(data: &[u8], big_endian: bool, out: &mut Vec<u8>) {
    for c in data.as_chunks::<4>().0 {
        let ch = if big_endian {
            u32::from_be_bytes([c[0], c[1], c[2], c[3]])
        } else {
            u32::from_le_bytes([c[0], c[1], c[2], c[3]])
        };
        utf8_push(out, ch);
    }
}

/// The input of `load_buffer_impl`: a buffer pugixml may parse in place
/// (`is_mutable`, `load_file`) or one it must copy (`load_buffer`).
enum Contents<'a> {
    Mutable(Vec<u8>),
    Shared(&'a [u8]),
}

impl Contents<'_> {
    fn bytes(&self) -> &[u8] {
        match self {
            Contents::Mutable(v) => v,
            Contents::Shared(s) => s,
        }
    }

    /// `get_mutable_buffer`: the buffer itself, or a copy with a NUL
    /// terminator added.
    fn into_mutable(self) -> Vec<u8> {
        match self {
            Contents::Mutable(v) => v,
            Contents::Shared(s) => {
                let mut buffer = Vec::with_capacity(s.len() + 1);
                buffer.extend_from_slice(s);
                buffer.push(0);
                buffer
            }
        }
    }
}

/// `convert_buffer` (UTF-8 build): the UTF-8 parse buffer. Its length is
/// pugixml's `length` (the conversions add a NUL terminator).
fn convert_buffer(encoding: XmlEncoding, contents: Contents<'_>) -> Vec<u8> {
    use XmlEncoding as E;
    let decode = |contents: &Contents<'_>, f: fn(&[u8], bool, &mut Vec<u8>), big_endian| {
        let data = contents.bytes();
        let mut out = Vec::with_capacity(data.len() + 1);
        f(data, big_endian, &mut out);
        out.push(0);
        out
    };

    match encoding {
        // fast path: no conversion required
        E::Utf8 => contents.into_mutable(),
        // source encoding is utf16
        E::Utf16Le | E::Utf16Be => decode(&contents, decode_utf16, encoding == E::Utf16Be),
        // source encoding is utf32
        E::Utf32Le | E::Utf32Be => decode(&contents, decode_utf32, encoding == E::Utf32Be),
        // source encoding is latin1
        _ => {
            let data = contents.bytes();
            // get size of prefix that does not need utf8 conversion
            let prefix_length = data.iter().position(|&c| c > 127).unwrap_or(data.len());

            // if no conversion is needed, just return the original buffer
            if prefix_length == data.len() {
                return contents.into_mutable();
            }

            let mut out = Vec::with_capacity(data.len() + (data.len() - prefix_length) + 1);
            out.extend_from_slice(&data[..prefix_length]);
            for &c in &data[prefix_length..] {
                utf8_push(&mut out, u32::from(c));
            }
            out.push(0);
            out
        }
    }
}

// String conversion ------------------------------------------------------------

/// `struct gap`: in-place compaction of a string being decoded.
#[derive(Default)]
struct Gap {
    end: Option<usize>,
    size: usize,
}

impl Gap {
    /// Push new gap, move s count bytes further (skipping the gap).
    /// Collapse previous gap.
    fn push(&mut self, b: &mut [u8], s: &mut usize, count: usize) {
        if let Some(end) = self.end {
            // there was a gap already; collapse it
            // Move [old_gap_end, new_gap_start) to [old_gap_start, ...)
            debug_assert!(*s >= end);
            b.copy_within(end..*s, end - self.size);
        }

        *s += count; // end of current gap

        // "merge" two gaps
        self.end = Some(*s);
        self.size += count;
    }

    /// Collapse all gaps, return past-the-end pointer
    ///
    /// MiSTerStation: the `size` bytes the move leaves behind (stale
    /// copies of the string's end, which the parser has passed and nothing
    /// reads) are cleared, where pugixml leaves them: they could hold part
    /// of a multi-byte character and make the buffer invalid UTF-8, which
    /// would deny [`collect_strings`] its copy-free path.
    fn flush(&self, b: &mut [u8], s: usize) -> usize {
        match self.end {
            Some(end) => {
                // Move [old_gap_end, current_pos) to [old_gap_start, ...)
                debug_assert!(s >= end);
                b.copy_within(end..s, end - self.size);
                b[s - self.size..s].fill(0);
                s - self.size
            }
            None => s,
        }
    }
}

/// `*++stre == c0 && *++stre == c1 ...`: advances `stre` over `seq`,
/// stopping on the first mismatch.
fn match_next(b: &[u8], stre: &mut usize, seq: &[u8]) -> bool {
    for &c in seq {
        *stre += 1;
        if b[*stre] != c {
            return false;
        }
    }
    true
}

/// `strconv_escape`: decodes the reference at `s` (`&`) in place; returns
/// where scanning resumes.
fn strconv_escape(b: &mut [u8], mut s: usize, g: &mut Gap) -> usize {
    let mut stre = s + 1;

    match b[stre] {
        b'#' => {
            // &#...
            let mut ucsc: u32 = 0;

            if b[stre + 1] == b'x' {
                // &#x... (hex code)
                stre += 2;

                let mut ch = b[stre];

                if ch == b';' {
                    return stre;
                }

                loop {
                    if ch.wrapping_sub(b'0') <= 9 {
                        ucsc = ucsc.wrapping_mul(16).wrapping_add(u32::from(ch - b'0'));
                    } else if (ch | b' ').wrapping_sub(b'a') <= 5 {
                        ucsc = ucsc
                            .wrapping_mul(16)
                            .wrapping_add(u32::from((ch | b' ') - b'a' + 10));
                    } else if ch == b';' {
                        break;
                    } else {
                        // cancel
                        return stre;
                    }

                    stre += 1;
                    ch = b[stre];
                }

                stre += 1;
            } else {
                // &#... (dec code)
                stre += 1;
                let mut ch = b[stre];

                if ch == b';' {
                    return stre;
                }

                loop {
                    if ch.wrapping_sub(b'0') <= 9 {
                        ucsc = ucsc.wrapping_mul(10).wrapping_add(u32::from(ch - b'0'));
                    } else if ch == b';' {
                        break;
                    } else {
                        // cancel
                        return stre;
                    }

                    stre += 1;
                    ch = b[stre];
                }

                stre += 1;
            }

            s = utf8_write(b, s, ucsc);

            let count = stre - s;
            g.push(b, &mut s, count);
            stre
        }
        b'a' => {
            // &a
            stre += 1;

            let replacement = if b[stre] == b'm' {
                // &am
                match_next(b, &mut stre, b"p;").then_some(b'&') // &amp;
            } else if b[stre] == b'p' {
                // &ap
                match_next(b, &mut stre, b"os;").then_some(b'\'') // &apos;
            } else {
                None
            };
            match replacement {
                Some(c) => escape_done(b, s, stre, c, g),
                None => stre,
            }
        }
        b'g' if match_next(b, &mut stre, b"t;") => escape_done(b, s, stre, b'>', g), // &gt;
        b'l' if match_next(b, &mut stre, b"t;") => escape_done(b, s, stre, b'<', g), // &lt;
        b'q' if match_next(b, &mut stre, b"uot;") => escape_done(b, s, stre, b'"', g), // &quot;
        _ => stre,
    }
}

/// The end of a named entity: `*s++ = c; ++stre; g.push(s, stre - s);
/// return stre;`.
fn escape_done(b: &mut [u8], mut s: usize, mut stre: usize, c: u8, g: &mut Gap) -> usize {
    b[s] = c;
    s += 1;
    stre += 1;

    let count = stre - s;
    g.push(b, &mut s, count);
    stre
}

/// `PUGI_IMPL_ENDSWITH(c, e)`.
#[inline]
fn ends_with(c: u8, e: u8, endch: u8) -> bool {
    c == e || (c == 0 && endch == e)
}

/// `strconv_comment` (with `parse_eol`).
fn strconv_comment(b: &mut [u8], mut s: usize, endch: u8) -> Option<usize> {
    let mut g = Gap::default();

    loop {
        s = scan_until(b, s, CT_PARSE_COMMENT);

        if b[s] == b'\r' {
            // Either a single 0x0d or 0x0d 0x0a pair
            b[s] = b'\n'; // replace first one with 0x0a
            s += 1;

            if b[s] == b'\n' {
                g.push(b, &mut s, 1);
            }
        } else if b[s] == b'-' && b[s + 1] == b'-' && ends_with(b[s + 2], b'>', endch) {
            // comment ends here
            let end = g.flush(b, s);
            b[end] = 0;

            return Some(s + if b[s + 2] == b'>' { 3 } else { 2 });
        } else if b[s] == 0 {
            return None;
        } else {
            s += 1;
        }
    }
}

/// `strconv_cdata` (with `parse_eol`).
fn strconv_cdata(b: &mut [u8], mut s: usize, endch: u8) -> Option<usize> {
    let mut g = Gap::default();

    loop {
        s = scan_until(b, s, CT_PARSE_CDATA);

        if b[s] == b'\r' {
            // Either a single 0x0d or 0x0d 0x0a pair
            b[s] = b'\n'; // replace first one with 0x0a
            s += 1;

            if b[s] == b'\n' {
                g.push(b, &mut s, 1);
            }
        } else if b[s] == b']' && b[s + 1] == b']' && ends_with(b[s + 2], b'>', endch) {
            // CDATA ends here
            let end = g.flush(b, s);
            b[end] = 0;

            return Some(s + 1);
        } else if b[s] == 0 {
            return None;
        } else {
            s += 1;
        }
    }
}

/// `strconv_pcdata_impl<opt_trim, opt_eol, opt_escape>::parse`.
fn strconv_pcdata(b: &mut [u8], mut s: usize, trim: bool, eol: bool, escape: bool) -> usize {
    let mut g = Gap::default();

    let begin = s;

    loop {
        s = scan_until(b, s, CT_PARSE_PCDATA);

        if b[s] == b'<' || b[s] == 0 {
            // PCDATA ends here ('<'), or the buffer does
            let next = if b[s] == b'<' { s + 1 } else { s };
            let mut end = g.flush(b, s);

            if trim {
                while end > begin && is_chartype(b[end - 1], CT_SPACE) {
                    end -= 1;
                }
            }

            b[end] = 0;

            return next;
        } else if eol && b[s] == b'\r' {
            // Either a single 0x0d or 0x0d 0x0a pair
            b[s] = b'\n'; // replace first one with 0x0a
            s += 1;

            if b[s] == b'\n' {
                g.push(b, &mut s, 1);
            }
        } else if escape && b[s] == b'&' {
            s = strconv_escape(b, s, &mut g);
        } else {
            s += 1;
        }
    }
}

/// The attribute value conversion `get_strconv_attribute` selects.
#[derive(Clone, Copy)]
enum AttrConv {
    Simple,
    Eol,
    Wconv,
    Wnorm,
}

/// `strconv_attribute_impl<opt_escape>::parse_*`.
fn strconv_attribute(
    b: &mut [u8],
    mut s: usize,
    end_quote: u8,
    conv: AttrConv,
    escape: bool,
) -> Option<usize> {
    let mut g = Gap::default();

    // (each arm scans for a constant type, see `scan_until`)
    let scan = |b: &[u8], s: usize| match conv {
        AttrConv::Wnorm => scan_until(b, s, CT_PARSE_ATTR_WNORM),
        AttrConv::Wconv => scan_until(b, s, CT_PARSE_ATTR_WS),
        AttrConv::Eol | AttrConv::Simple => scan_until(b, s, CT_PARSE_ATTR),
    };

    // trim leading whitespaces
    if matches!(conv, AttrConv::Wnorm) && is_chartype(b[s], CT_SPACE) {
        let str = skip_ws(b, s + 1);
        let count = str - s;
        g.push(b, &mut s, count);
    }

    loop {
        s = scan(b, s);

        if b[s] == end_quote {
            let str = g.flush(b, s);
            if let AttrConv::Wnorm = conv {
                let mut str = str;
                loop {
                    b[str] = 0;
                    str -= 1;
                    if !is_chartype(b[str], CT_SPACE) {
                        break;
                    }
                }
            } else {
                b[str] = 0;
            }

            return Some(s + 1);
        }

        match conv {
            AttrConv::Wnorm if is_chartype(b[s], CT_SPACE) => {
                b[s] = b' ';
                s += 1;

                if is_chartype(b[s], CT_SPACE) {
                    let str = skip_ws(b, s + 1);
                    let count = str - s;
                    g.push(b, &mut s, count);
                }
                continue;
            }
            AttrConv::Wconv if is_chartype(b[s], CT_SPACE) => {
                if b[s] == b'\r' {
                    b[s] = b' ';
                    s += 1;

                    if b[s] == b'\n' {
                        g.push(b, &mut s, 1);
                    }
                } else {
                    b[s] = b' ';
                    s += 1;
                }
                continue;
            }
            AttrConv::Eol if b[s] == b'\r' => {
                b[s] = b'\n';
                s += 1;

                if b[s] == b'\n' {
                    g.push(b, &mut s, 1);
                }
                continue;
            }
            _ => {}
        }

        if escape && b[s] == b'&' {
            s = strconv_escape(b, s, &mut g);
        } else if b[s] == 0 {
            return None;
        } else {
            s += 1;
        }
    }
}

// Parser ----------------------------------------------------------------------

/// `struct xml_parser`.
struct Parser {
    b: Vec<u8>,
    nodes: Vec<NodeData>,
    attrs: Vec<AttrData>,
    /// `first_child->prev_sibling_c` of every node (the last child).
    last_child: Vec<u32>,
    error_offset: Option<usize>,
    error_status: XmlParseStatus,
    optmsk: u32,
    /// The elements open around the cursor ([`MAX_DEPTH`]).
    depth: usize,
}

/// `PUGI_IMPL_THROW_ERROR` makes the function return `NULL`: `None` here.
type Step = Option<usize>;

impl Parser {
    fn opt(&self, flag: u32) -> bool {
        self.optmsk & flag != 0
    }

    /// `PUGI_IMPL_THROW_ERROR(err, m)`.
    fn throw(&mut self, status: XmlParseStatus, offset: usize) -> Step {
        self.error_offset = Some(offset);
        self.error_status = status;
        None
    }

    /// `append_new_node(parent, alloc, type)`.
    fn push_node(&mut self, parent: u32, kind: XmlNodeType) -> u32 {
        let id = self.nodes.len() as u32;
        self.nodes.push(NodeData::new(kind, parent));
        self.last_child.push(NONE);

        let p = parent as usize;
        match self.last_child[p] {
            NONE => self.nodes[p].first_child = id,
            last => self.nodes[last as usize].next_sibling = id,
        }
        self.last_child[p] = id;
        id
    }

    /// `append_new_attribute(node, alloc)`.
    fn push_attribute(&mut self, node: u32, name: usize) -> usize {
        let n = &mut self.nodes[node as usize];
        if n.attr_count == 0 {
            n.first_attr = self.attrs.len() as u32;
        }
        n.attr_count += 1;
        self.attrs.push(AttrData {
            name: Str::at(name),
            value: Str::NULL,
        });
        self.attrs.len() - 1
    }

    fn parent(&self, node: u32) -> u32 {
        self.nodes[node as usize].parent
    }

    // DOCTYPE consists of nested sections of the following possible types:
    // <!-- ... -->, <? ... ?>, "...", '...'
    // <![...]]>
    // <!...>
    // First group can not contain nested groups
    // Second group can contain nested groups of the same type
    // Third group can contain all other groups
    fn parse_doctype_primitive(&mut self, mut s: usize) -> Step {
        let b = &self.b;
        if b[s] == b'"' || b[s] == b'\'' {
            // quoted string
            let ch = b[s];
            s += 1;
            while b[s] != 0 && b[s] != ch {
                s += 1;
            }
            if b[s] == 0 {
                return self.throw(XmlParseStatus::BadDoctype, s);
            }

            s += 1;
        } else if b[s] == b'<' && b[s + 1] == b'?' {
            // <? ... ?>
            s += 2;
            while b[s] != 0 && !(b[s] == b'?' && b[s + 1] == b'>') {
                s += 1;
            } // no need for ENDSWITH because ?> can't terminate proper doctype
            if b[s] == 0 {
                return self.throw(XmlParseStatus::BadDoctype, s);
            }

            s += 2;
        } else if b[s] == b'<' && b[s + 1] == b'!' && b[s + 2] == b'-' && b[s + 3] == b'-' {
            s += 4;
            while b[s] != 0 && !(b[s] == b'-' && b[s + 1] == b'-' && b[s + 2] == b'>') {
                s += 1;
            } // no need for ENDSWITH because --> can't terminate proper doctype
            if b[s] == 0 {
                return self.throw(XmlParseStatus::BadDoctype, s);
            }

            s += 3;
        } else {
            return self.throw(XmlParseStatus::BadDoctype, s);
        }

        Some(s)
    }

    fn parse_doctype_ignore(&mut self, mut s: usize) -> Step {
        let mut depth = 0usize;

        debug_assert!(self.b[s] == b'<' && self.b[s + 1] == b'!' && self.b[s + 2] == b'[');
        s += 3;

        while self.b[s] != 0 {
            let b = &self.b;
            if b[s] == b'<' && b[s + 1] == b'!' && b[s + 2] == b'[' {
                // nested ignore section
                s += 3;
                depth += 1;
            } else if b[s] == b']' && b[s + 1] == b']' && b[s + 2] == b'>' {
                // ignore section end
                s += 3;

                if depth == 0 {
                    return Some(s);
                }

                depth -= 1;
            } else {
                s += 1;
            }
        }

        self.throw(XmlParseStatus::BadDoctype, s)
    }

    fn parse_doctype_group(&mut self, mut s: usize, endch: u8) -> Step {
        let mut depth = 0usize;

        debug_assert!((self.b[s] == b'<' || self.b[s] == 0) && self.b[s + 1] == b'!');
        s += 2;

        while self.b[s] != 0 {
            let b = &self.b;
            if b[s] == b'<' && b[s + 1] == b'!' && b[s + 2] != b'-' {
                if b[s + 2] == b'[' {
                    // ignore
                    s = self.parse_doctype_ignore(s)?;
                } else {
                    // some control group
                    s += 2;
                    depth += 1;
                }
            } else if b[s] == b'<' || b[s] == b'"' || b[s] == b'\'' {
                // unknown tag (forbidden), or some primitive group
                s = self.parse_doctype_primitive(s)?;
            } else if b[s] == b'>' {
                if depth == 0 {
                    return Some(s);
                }

                depth -= 1;
                s += 1;
            } else {
                s += 1;
            }
        }

        if depth != 0 || endch != b'>' {
            return self.throw(XmlParseStatus::BadDoctype, s);
        }

        Some(s)
    }

    fn parse_exclamation(&mut self, mut s: usize, cursor: u32, endch: u8) -> Step {
        // parse node contents, starting with exclamation mark
        s += 1;

        if self.b[s] == b'-' {
            // '<!-...'
            s += 1;

            if self.b[s] == b'-' {
                // '<!--...'
                s += 1;

                let mut comment = NONE;
                if self.opt(PARSE_COMMENTS) {
                    comment = self.push_node(cursor, XmlNodeType::Comment); // Append a new node on the tree.
                    self.nodes[comment as usize].value = Str::at(s); // Save the offset.
                }

                if self.opt(PARSE_EOL) && self.opt(PARSE_COMMENTS) {
                    let value = s;
                    match strconv_comment(&mut self.b, s, endch) {
                        Some(next) => s = next,
                        None => return self.throw(XmlParseStatus::BadComment, value),
                    }
                } else {
                    // Scan for terminating '-->'.
                    let b = &self.b;
                    while b[s] != 0
                        && !(b[s] == b'-' && b[s + 1] == b'-' && ends_with(b[s + 2], b'>', endch))
                    {
                        s += 1;
                    }
                    if b[s] == 0 {
                        return self.throw(XmlParseStatus::BadComment, s);
                    }

                    if comment != NONE {
                        self.b[s] = 0; // Zero-terminate this segment at the first terminating '-'.
                    }

                    s += if self.b[s + 2] == b'>' { 3 } else { 2 }; // Step over the '\0->'.
                }
            } else {
                return self.throw(XmlParseStatus::BadComment, s);
            }
        } else if self.b[s] == b'[' {
            // '<![CDATA[...'
            if match_next(&self.b, &mut s, b"CDATA[") {
                s += 1;

                if self.opt(PARSE_CDATA) {
                    let cdata = self.push_node(cursor, XmlNodeType::Cdata); // Append a new node on the tree.
                    self.nodes[cdata as usize].value = Str::at(s); // Save the offset.

                    if self.opt(PARSE_EOL) {
                        let value = s;
                        match strconv_cdata(&mut self.b, s, endch) {
                            Some(next) => s = next,
                            None => return self.throw(XmlParseStatus::BadCdata, value),
                        }
                    } else {
                        // Scan for terminating ']]>'.
                        s = self.scan_cdata_end(s, endch);
                        if self.b[s] == 0 {
                            return self.throw(XmlParseStatus::BadCdata, s);
                        }

                        self.b[s] = 0; // Zero-terminate this segment.
                        s += 1;
                    }
                } else {
                    // Flagged for discard, but we still have to scan for the terminator.
                    // Scan for terminating ']]>'.
                    s = self.scan_cdata_end(s, endch);
                    if self.b[s] == 0 {
                        return self.throw(XmlParseStatus::BadCdata, s);
                    }

                    s += 1;
                }

                s += if self.b[s + 1] == b'>' { 2 } else { 1 }; // Step over the last ']>'.
            } else {
                return self.throw(XmlParseStatus::BadCdata, s);
            }
        } else if self.b[s..].starts_with(b"DOCTYP") && ends_with(self.b[s + 6], b'E', endch) {
            s -= 2;

            if self.parent(cursor) != NONE {
                return self.throw(XmlParseStatus::BadDoctype, s);
            }

            let mut mark = s + 9;

            s = self.parse_doctype_group(s, endch)?;

            debug_assert!((self.b[s] == 0 && endch == b'>') || self.b[s] == b'>');
            if self.b[s] != 0 {
                self.b[s] = 0;
                s += 1;
            }

            if self.opt(PARSE_DOCTYPE) {
                mark = skip_ws(&self.b, mark);

                let doctype = self.push_node(cursor, XmlNodeType::Doctype);

                self.nodes[doctype as usize].value = Str::at(mark);
            }
        } else if self.b[s] == 0 && endch == b'-' {
            return self.throw(XmlParseStatus::BadComment, s);
        } else if self.b[s] == 0 && endch == b'[' {
            return self.throw(XmlParseStatus::BadCdata, s);
        } else {
            return self.throw(XmlParseStatus::UnrecognizedTag, s);
        }

        Some(s)
    }

    /// `PUGI_IMPL_SCANFOR(s[0] == ']' && s[1] == ']' && ENDSWITH(s[2], '>'))`.
    fn scan_cdata_end(&self, mut s: usize, endch: u8) -> usize {
        let b = &self.b;
        while b[s] != 0 && !(b[s] == b']' && b[s + 1] == b']' && ends_with(b[s + 2], b'>', endch)) {
            s += 1;
        }
        s
    }

    /// `PUGI_IMPL_SCANFOR(s[0] == '?' && ENDSWITH(s[1], '>'))`.
    fn scan_pi_end(&self, mut s: usize, endch: u8) -> usize {
        let b = &self.b;
        while b[s] != 0 && !(b[s] == b'?' && ends_with(b[s + 1], b'>', endch)) {
            s += 1;
        }
        s
    }

    fn parse_question(&mut self, mut s: usize, ref_cursor: &mut u32, endch: u8) -> Step {
        // load into registers
        let mut cursor = *ref_cursor;

        // parse node contents, starting with question mark
        s += 1;

        // read PI target
        let target = s;

        if !is_chartype(self.b[s], CT_START_SYMBOL) {
            return self.throw(XmlParseStatus::BadPi, s);
        }

        s = scan_while(&self.b, s, CT_SYMBOL);
        if self.b[s] == 0 {
            return self.throw(XmlParseStatus::BadPi, s);
        }

        // determine node type; stricmp / strcasecmp is not portable
        let b = &self.b;
        let declaration = (b[target] | b' ') == b'x'
            && (b[target + 1] | b' ') == b'm'
            && (b[target + 2] | b' ') == b'l'
            && target + 3 == s;

        if if declaration {
            self.opt(PARSE_DECLARATION)
        } else {
            self.opt(PARSE_PI)
        } {
            if declaration {
                // disallow non top-level declarations
                if self.parent(cursor) != NONE {
                    return self.throw(XmlParseStatus::BadPi, s);
                }

                cursor = self.push_node(cursor, XmlNodeType::Declaration);
            } else {
                cursor = self.push_node(cursor, XmlNodeType::Pi);
            }

            self.nodes[cursor as usize].name = Str::at(target);

            // PUGI_IMPL_ENDSEG()
            let ch = self.b[s];
            self.b[s] = 0;
            s += 1;

            // parse value/attributes
            if ch == b'?' {
                // empty node
                if !ends_with(self.b[s], b'>', endch) {
                    return self.throw(XmlParseStatus::BadPi, s);
                }
                s += usize::from(self.b[s] == b'>');

                cursor = self.parent(cursor);
            } else if is_chartype(ch, CT_SPACE) {
                s = skip_ws(&self.b, s);

                // scan for tag end
                let value = s;

                s = self.scan_pi_end(s, endch);
                if self.b[s] == 0 {
                    return self.throw(XmlParseStatus::BadPi, s);
                }

                if declaration {
                    // replace ending ? with / so that 'element' terminates properly
                    self.b[s] = b'/';

                    // we exit from this function with cursor at node_declaration, which is a signal to parse() to go to LOC_ATTRIBUTES
                    s = value;
                } else {
                    // store value and step over >
                    self.nodes[cursor as usize].value = Str::at(value);

                    cursor = self.parent(cursor);

                    // PUGI_IMPL_ENDSEG()
                    self.b[s] = 0;
                    s += 1;

                    s += usize::from(self.b[s] == b'>');
                }
            } else {
                return self.throw(XmlParseStatus::BadPi, s);
            }
        } else {
            // scan for tag end
            s = self.scan_pi_end(s, endch);
            if self.b[s] == 0 {
                return self.throw(XmlParseStatus::BadPi, s);
            }

            s += if self.b[s + 1] == b'>' { 2 } else { 1 };
        }

        // store from registers
        *ref_cursor = cursor;

        Some(s)
    }

    /// The parent of `cursor` (`PUGI_IMPL_POPNODE`), one element less deep
    /// when `cursor` is an element (and not the declaration, whose
    /// attributes end the same way).
    fn pop_element(&mut self, cursor: u32) -> u32 {
        if self.nodes[cursor as usize].kind == XmlNodeType::Element {
            self.depth -= 1;
        }
        self.parent(cursor)
    }

    fn parse_tree(&mut self, mut s: usize, root: u32, endch: u8) -> Step {
        enum Goto {
            Loop,
            Tag,
            Attributes,
        }

        let attr_conv = match (self.optmsk >> 4) & 15 {
            0 | 1 => AttrConv::Simple,
            2 | 3 => AttrConv::Eol,
            4..=7 => AttrConv::Wconv,
            _ => AttrConv::Wnorm,
        };
        let attr_escape = self.opt(PARSE_ESCAPES);
        let (pcdata_trim, pcdata_eol, pcdata_escape) = (
            self.opt(PARSE_TRIM_PCDATA),
            self.opt(PARSE_EOL),
            self.opt(PARSE_ESCAPES),
        );

        let mut cursor = root;
        let mut merged_pcdata = s;
        let mut goto = Goto::Loop;

        loop {
            match goto {
                Goto::Loop => {
                    if self.b[s] == 0 {
                        break;
                    }

                    if self.b[s] == b'<' {
                        s += 1;
                        goto = Goto::Tag;
                        continue;
                    }

                    let mark = s; // Save this offset while searching for a terminator.

                    s = skip_ws(&self.b, s); // Eat whitespace if no genuine PCDATA here.

                    if self.b[s] == b'<' || self.b[s] == 0 {
                        // We skipped some whitespace characters because otherwise we would take the tag branch instead of PCDATA one
                        debug_assert!(mark != s);

                        let skip = if !self.opt(PARSE_WS_PCDATA | PARSE_WS_PCDATA_SINGLE)
                            || self.opt(PARSE_TRIM_PCDATA)
                        {
                            true
                        } else if self.opt(PARSE_WS_PCDATA_SINGLE) {
                            self.b[s] != b'<'
                                || self.b[s + 1] != b'/'
                                || self.nodes[cursor as usize].first_child != NONE
                        } else {
                            false
                        };
                        if skip {
                            continue;
                        }
                    }

                    if !self.opt(PARSE_TRIM_PCDATA) {
                        s = mark;
                    }

                    if self.parent(cursor) != NONE || self.opt(PARSE_FRAGMENT) {
                        let parsed_pcdata = s;

                        s = strconv_pcdata(&mut self.b, s, pcdata_trim, pcdata_eol, pcdata_escape);

                        let node = self.nodes[cursor as usize];
                        let last = self.last_child[cursor as usize];
                        if self.opt(PARSE_EMBED_PCDATA)
                            && node.parent != NONE
                            && node.first_child == NONE
                            && node.value.is_null()
                        {
                            self.nodes[cursor as usize].value = Str::at(parsed_pcdata); // Save the offset.
                        } else if self.opt(PARSE_MERGE_PCDATA)
                            && node.first_child != NONE
                            && self.nodes[last as usize].kind == XmlNodeType::Pcdata
                        {
                            // Catch up to the end of last parsed value; only needed for the first fragment.
                            merged_pcdata += c_strlen(&self.b, merged_pcdata);

                            let length = c_strlen(&self.b, parsed_pcdata);

                            // Must use memmove instead of memcpy as this move may overlap
                            self.b.copy_within(
                                parsed_pcdata..parsed_pcdata + length + 1,
                                merged_pcdata,
                            );
                            merged_pcdata += length;
                        } else {
                            let pcdata = self.push_node(cursor, XmlNodeType::Pcdata); // Append a new node on the tree.

                            self.nodes[pcdata as usize].value = Str::at(parsed_pcdata); // Save the offset.
                            merged_pcdata = parsed_pcdata; // Used for parse_merge_pcdata above, cheaper to save unconditionally
                        }

                        if self.b[s] == 0 {
                            break;
                        }
                    } else {
                        // '...<'
                        while self.b[s] != 0 && self.b[s] != b'<' {
                            s += 1;
                        }
                        if self.b[s] == 0 {
                            break;
                        }

                        s += 1;
                    }

                    // We're after '<'
                    goto = Goto::Tag;
                }

                Goto::Tag => {
                    goto = Goto::Loop;

                    if is_chartype(self.b[s], CT_START_SYMBOL) {
                        // '<#...'
                        // MiSTerStation: bounded nesting (see MAX_DEPTH)
                        if self.depth >= MAX_DEPTH {
                            return self.throw(XmlParseStatus::OutOfMemory, s);
                        }
                        self.depth += 1;
                        cursor = self.push_node(cursor, XmlNodeType::Element); // Append a new node to the tree.

                        self.nodes[cursor as usize].name = Str::at(s);

                        s = scan_while(&self.b, s, CT_SYMBOL); // Scan for a terminator.
                        // PUGI_IMPL_ENDSEG(): save char in 'ch', terminate & step over.
                        let ch = self.b[s];
                        self.b[s] = 0;
                        s += 1;

                        if ch == b'>' {
                            // end of tag
                        } else if is_chartype(ch, CT_SPACE) {
                            goto = Goto::Attributes;
                        } else if ch == b'/' {
                            // '<#.../'
                            if !ends_with(self.b[s], b'>', endch) {
                                return self.throw(XmlParseStatus::BadStartElement, s);
                            }

                            cursor = self.pop_element(cursor); // Pop.

                            s += usize::from(self.b[s] == b'>');
                        } else if ch == 0 {
                            // we stepped over null terminator, backtrack & handle closing tag
                            s -= 1;

                            if endch != b'>' {
                                return self.throw(XmlParseStatus::BadStartElement, s);
                            }
                        } else {
                            return self.throw(XmlParseStatus::BadStartElement, s);
                        }
                    } else if self.b[s] == b'/' {
                        s += 1;

                        let mark = s;

                        let name = self.nodes[cursor as usize].name;
                        if name.is_null() {
                            return self.throw(XmlParseStatus::EndElementMismatch, mark);
                        }
                        let mut name = name.start as usize;

                        while is_chartype(self.b[s], CT_SYMBOL) {
                            let matches = self.b[s] == self.b[name];
                            s += 1;
                            name += 1;
                            if !matches {
                                return self.throw(XmlParseStatus::EndElementMismatch, mark);
                            }
                        }

                        if self.b[name] != 0 {
                            if self.b[s] == 0 && self.b[name] == endch && self.b[name + 1] == 0 {
                                return self.throw(XmlParseStatus::BadEndElement, s);
                            } else {
                                return self.throw(XmlParseStatus::EndElementMismatch, mark);
                            }
                        }

                        cursor = self.pop_element(cursor); // Pop.

                        s = skip_ws(&self.b, s);

                        if self.b[s] == 0 {
                            if endch != b'>' {
                                return self.throw(XmlParseStatus::BadEndElement, s);
                            }
                        } else {
                            if self.b[s] != b'>' {
                                return self.throw(XmlParseStatus::BadEndElement, s);
                            }
                            s += 1;
                        }
                    } else if self.b[s] == b'?' {
                        // '<?...'
                        s = self.parse_question(s, &mut cursor, endch)?;

                        if self.nodes[cursor as usize].kind == XmlNodeType::Declaration {
                            goto = Goto::Attributes;
                        }
                    } else if self.b[s] == b'!' {
                        // '<!...'
                        s = self.parse_exclamation(s, cursor, endch)?;
                    } else if self.b[s] == 0 && endch == b'?' {
                        return self.throw(XmlParseStatus::BadPi, s);
                    } else {
                        return self.throw(XmlParseStatus::UnrecognizedTag, s);
                    }
                }

                Goto::Attributes => {
                    goto = Goto::Loop;

                    loop {
                        s = skip_ws(&self.b, s); // Eat any whitespace.

                        if is_chartype(self.b[s], CT_START_SYMBOL) {
                            // <... #...
                            let a = self.push_attribute(cursor, s); // Make space for this attribute.

                            s = scan_while(&self.b, s, CT_SYMBOL); // Scan for a terminator.
                            // PUGI_IMPL_ENDSEG(): save char in 'ch', terminate & step over.
                            let mut ch = self.b[s];
                            self.b[s] = 0;
                            s += 1;

                            if is_chartype(ch, CT_SPACE) {
                                s = skip_ws(&self.b, s); // Eat any whitespace.

                                ch = self.b[s];
                                s += 1;
                            }

                            if ch == b'=' {
                                // '<... #=...'
                                s = skip_ws(&self.b, s); // Eat any whitespace.

                                if self.b[s] == b'"' || self.b[s] == b'\'' {
                                    // '<... #="...'
                                    let quote = self.b[s]; // Save quote char to avoid breaking on "''" -or- '""'.
                                    s += 1; // Step over the quote.
                                    self.attrs[a].value = Str::at(s); // Save the offset.

                                    match strconv_attribute(
                                        &mut self.b,
                                        s,
                                        quote,
                                        attr_conv,
                                        attr_escape,
                                    ) {
                                        Some(next) => s = next,
                                        None => {
                                            let value = self.attrs[a].value.start as usize;
                                            return self.throw(XmlParseStatus::BadAttribute, value);
                                        }
                                    }

                                    // After this line the loop continues from the start;
                                    // Whitespaces, / and > are ok, symbols and EOF are wrong,
                                    // everything else will be detected
                                    if is_chartype(self.b[s], CT_START_SYMBOL) {
                                        return self.throw(XmlParseStatus::BadAttribute, s);
                                    }
                                } else {
                                    return self.throw(XmlParseStatus::BadAttribute, s);
                                }
                            } else {
                                return self.throw(XmlParseStatus::BadAttribute, s);
                            }
                        } else if self.b[s] == b'/' {
                            s += 1;

                            if self.b[s] == b'>' {
                                cursor = self.pop_element(cursor);
                                s += 1;
                                break;
                            } else if self.b[s] == 0 && endch == b'>' {
                                cursor = self.pop_element(cursor);
                                break;
                            } else {
                                return self.throw(XmlParseStatus::BadStartElement, s);
                            }
                        } else if self.b[s] == b'>' {
                            s += 1;

                            break;
                        } else if self.b[s] == 0 && endch == b'>' {
                            break;
                        } else {
                            return self.throw(XmlParseStatus::BadStartElement, s);
                        }
                    }
                }
            }
        }

        // check that last tag is closed
        if cursor != root {
            return self.throw(XmlParseStatus::EndElementMismatch, s);
        }

        Some(s)
    }
}

/// `strlength` of the C string at `start`.
fn c_strlen(b: &[u8], start: usize) -> usize {
    // a word at a time; `memchr` costs more to set up than the few words of
    // most strings
    scan_until_any(b, start, b"\0") - start
}

/// `xml_parser::parse`: parses `buffer` (its whole length is pugixml's
/// `length`) into `doc`.
fn parse(mut buffer: Vec<u8>, doc: &mut XmlDocument, optmsk: u32) -> XmlParseResult {
    let length = buffer.len();

    // early-out for empty documents
    if length == 0 {
        return XmlParseResult::new(
            if optmsk & PARSE_FRAGMENT != 0 {
                XmlParseStatus::Ok
            } else {
                XmlParseStatus::NoDocumentElement
            },
            0,
        );
    }
    if length >= NONE as usize {
        return XmlParseResult::new(XmlParseStatus::OutOfMemory, 0);
    }

    // save last character and make buffer zero-terminated (speeds up parsing)
    let endch = buffer[length - 1];
    buffer[length - 1] = 0;

    // skip BOM to make sure it does not end up as part of parse output
    let buffer_data = if buffer.starts_with(b"\xef\xbb\xbf") {
        3
    } else {
        0
    };

    // create parser
    let mut parser = Parser {
        b: buffer,
        nodes: std::mem::take(&mut doc.nodes),
        attrs: std::mem::take(&mut doc.attrs),
        last_child: Vec::new(),
        error_offset: None,
        error_status: XmlParseStatus::Ok,
        optmsk,
        depth: 0,
    };
    // Every element and almost every text node follows a '<': reserving
    // that many nodes up front avoids growing (copying) the arrays while
    // parsing large gamelists (MiSTerStation: at most MAX_RESERVED_NODES).
    let tags = count_byte(&parser.b, b'<').min(MAX_RESERVED_NODES);
    parser.nodes.reserve(tags);
    parser.last_child.reserve(parser.nodes.capacity());
    parser.last_child.resize(parser.nodes.len(), NONE);

    // perform actual parsing
    parser.parse_tree(buffer_data, 0, endch);

    let mut result = XmlParseResult::new(
        parser.error_status,
        parser.error_offset.map_or(0, |o| o as isize),
    );
    debug_assert!(result.offset >= 0 && result.offset as usize <= length);

    // the strings of the (possibly partial) tree
    doc.strings = collect_strings(parser.b, &mut parser.nodes, &mut parser.attrs);
    doc.nodes = parser.nodes;
    doc.attrs = parser.attrs;

    if result.ok() {
        // since we removed last character, we have to handle the only possible false positive (stray <)
        if endch == b'<' {
            return XmlParseResult::new(XmlParseStatus::UnrecognizedTag, length as isize - 1);
        }

        // check if there are any element nodes parsed
        if optmsk & PARSE_FRAGMENT == 0 && !doc.root().children().any(|n| n.is_element()) {
            return XmlParseResult::new(XmlParseStatus::NoDocumentElement, length as isize - 1);
        }
    } else {
        // roll back offset if it occurs on a null terminator in the source buffer
        if result.offset > 0 && result.offset as usize == length - 1 && endch == 0 {
            result.offset -= 1;
        }
    }

    result
}

/// The number of `needle` bytes in `b`. Counted per block of 255 bytes in
/// byte-wide counters, which the compiler vectorizes (16 bytes per NEON or
/// SSE2 instruction); `filter().count()` widens each byte to a `usize`.
fn count_byte(b: &[u8], needle: u8) -> usize {
    b.chunks(255)
        .map(|block| {
            block
                .iter()
                .fold(0u8, |n, &c| n.wrapping_add(u8::from(c == needle)))
        })
        .map(usize::from)
        .sum()
}

/// Turns the offsets of every string (a C string in the parse buffer)
/// into ranges of the document's string table, and returns that table.
///
/// When the parsed buffer is valid UTF-8 and every string starts and ends
/// on a character boundary (always, unless the file has invalid bytes, or
/// a character reference gives a surrogate), the buffer itself is the
/// table: its strings are used where they are, without copying them or
/// validating each one. Otherwise each string is copied into a new table,
/// lossily converted when it is not valid UTF-8.
fn collect_strings(b: Vec<u8>, nodes: &mut [NodeData], attrs: &mut [AttrData]) -> String {
    fn measure(b: &[u8], s: &mut Str) -> usize {
        if s.is_null() {
            return 0;
        }
        let start = s.start as usize;
        s.len = if start < b.len() {
            c_strlen(b, start) as u32
        } else {
            0
        };
        s.len as usize
    }
    fn on_boundaries(text: &str, s: Str) -> bool {
        s.is_null()
            || (text.is_char_boundary(s.start as usize)
                && text.is_char_boundary((s.start + s.len) as usize))
    }
    fn copy(b: &[u8], s: &mut Str, out: &mut String) {
        if s.is_null() {
            return;
        }
        let bytes = &b[s.start as usize..][..s.len as usize];
        let start = out.len();
        match std::str::from_utf8(bytes) {
            Ok(text) => out.push_str(text),
            Err(_) => out.push_str(&String::from_utf8_lossy(bytes)),
        }
        *s = Str {
            start: start as u32,
            len: (out.len() - start) as u32,
        };
    }

    let mut total = 0;
    for n in nodes.iter_mut() {
        total += measure(&b, &mut n.name) + measure(&b, &mut n.value);
    }
    for a in attrs.iter_mut() {
        total += measure(&b, &mut a.name) + measure(&b, &mut a.value);
    }

    // the buffer as the table: a range of a `str` between two character
    // boundaries is valid UTF-8
    let b = match String::from_utf8(b) {
        #[cfg(test)]
        Ok(text) if tests::copy_strings() => text.into_bytes(),
        Ok(text) => {
            if nodes
                .iter()
                .all(|n| on_boundaries(&text, n.name) && on_boundaries(&text, n.value))
                && attrs
                    .iter()
                    .all(|a| on_boundaries(&text, a.name) && on_boundaries(&text, a.value))
            {
                return text;
            }
            text.into_bytes()
        }
        Err(e) => e.into_bytes(),
    };
    let b = &b[..];

    let mut out = String::with_capacity(total);
    for n in nodes.iter_mut() {
        copy(b, &mut n.name, &mut out);
        copy(b, &mut n.value, &mut out);
    }
    for a in attrs.iter_mut() {
        copy(b, &mut a.name, &mut out);
        copy(b, &mut a.value, &mut out);
    }
    out
}

// xml_document ------------------------------------------------------------------

impl XmlDocument {
    /// `xml_document()`: an empty document.
    pub fn new() -> Self {
        Self {
            strings: String::new(),
            nodes: vec![NodeData::new(XmlNodeType::Document, NONE)],
            attrs: Vec::new(),
        }
    }

    /// `reset()`: removes all nodes.
    pub fn reset(&mut self) {
        self.strings.clear();
        self.nodes.clear();
        self.nodes.push(NodeData::new(XmlNodeType::Document, NONE));
        self.attrs.clear();
    }

    /// `load_file(path)`: `parse_default`, encoding auto-detected.
    pub fn load_file(&mut self, path: &str) -> XmlParseResult {
        self.load_file_with(path, PARSE_DEFAULT, XmlEncoding::Auto)
    }

    /// `load_file(path, options, encoding)` (`load_file_impl`).
    pub fn load_file_with(
        &mut self,
        path: &str,
        options: u32,
        encoding: XmlEncoding,
    ) -> XmlParseResult {
        self.reset();

        // fopen of the C string
        let path = path.split('\0').next().unwrap_or("");
        let Ok(mut file) = std::fs::File::open(path) else {
            return XmlParseResult::new(XmlParseStatus::FileNotFound, 0);
        };

        // get file size (can result in I/O errors); anything that's not a
        // regular file doesn't have a coherent length
        let size = match file.metadata() {
            Ok(m) if m.is_file() => m.len(),
            _ => return XmlParseResult::new(XmlParseStatus::IoError, 0),
        };
        let Ok(size) = usize::try_from(size) else {
            return XmlParseResult::new(XmlParseStatus::OutOfMemory, 0);
        };

        // allocate buffer for the whole file (MiSTerStation: bounded, and
        // a failed allocation is pugixml's status instead of an abort)
        let mut contents = Vec::new();
        if size as u64 > MAX_FILE_SIZE || contents.try_reserve_exact(size + 1).is_err() {
            return XmlParseResult::new(XmlParseStatus::OutOfMemory, 0);
        }

        // read file in memory
        let read = (&mut file).take(size as u64).read_to_end(&mut contents);
        if read.is_err() || contents.len() != size {
            return XmlParseResult::new(XmlParseStatus::IoError, 0);
        }

        let real_encoding = get_buffer_encoding(encoding, &contents);

        // zero_terminate_buffer
        if real_encoding == XmlEncoding::Utf8 {
            contents.push(0);
        }

        self.load_buffer_impl(Contents::Mutable(contents), options, real_encoding)
    }

    /// `load_string(contents)`: `parse_default`, UTF-8 forced, up to the
    /// first NUL.
    pub fn load_string(&mut self, contents: &str) -> XmlParseResult {
        self.load_string_with(contents, PARSE_DEFAULT)
    }

    /// `load_string(contents, options)`.
    pub fn load_string_with(&mut self, contents: &str, options: u32) -> XmlParseResult {
        let bytes = contents.as_bytes();
        let len = bytes.iter().position(|&c| c == 0).unwrap_or(bytes.len());
        self.load_buffer_with(&bytes[..len], options, XmlEncoding::Utf8)
    }

    /// `load_buffer(contents, size)`: `parse_default`, encoding
    /// auto-detected; the buffer is copied.
    pub fn load_buffer(&mut self, contents: &[u8]) -> XmlParseResult {
        self.load_buffer_with(contents, PARSE_DEFAULT, XmlEncoding::Auto)
    }

    /// `load_buffer(contents, size, options, encoding)`.
    pub fn load_buffer_with(
        &mut self,
        contents: &[u8],
        options: u32,
        encoding: XmlEncoding,
    ) -> XmlParseResult {
        self.reset();
        self.load_buffer_impl(Contents::Shared(contents), options, encoding)
    }

    /// `load_buffer_impl`.
    fn load_buffer_impl(
        &mut self,
        contents: Contents<'_>,
        options: u32,
        encoding: XmlEncoding,
    ) -> XmlParseResult {
        // get actual encoding
        let buffer_encoding = get_buffer_encoding(encoding, contents.bytes());

        // get private buffer
        let buffer = convert_buffer(buffer_encoding, contents);

        // parse
        let mut res = parse(buffer, self, options);

        // remember encoding
        res.encoding = buffer_encoding;

        res
    }

    /// The document node (an `xml_document` is an `xml_node`).
    pub fn root(&self) -> XmlNode<'_> {
        XmlNode { doc: self, id: 0 }
    }

    /// `child(name)` of the document.
    pub fn child(&self, name: &str) -> Option<XmlNode<'_>> {
        self.root().child(name)
    }

    /// `children()` of the document.
    pub fn children(&self) -> Children<'_> {
        self.root().children()
    }

    /// `first_child()` of the document.
    pub fn first_child(&self) -> Option<XmlNode<'_>> {
        self.root().first_child()
    }

    /// `document_element()`: the first top-level element.
    pub fn document_element(&self) -> Option<XmlNode<'_>> {
        self.children().find(|n| n.is_element())
    }

    fn str(&self, s: Str) -> &str {
        if s.is_null() {
            ""
        } else {
            &self.strings[s.start as usize..(s.start + s.len) as usize]
        }
    }

    fn node(&self, id: u32) -> Option<XmlNode<'_>> {
        (id != NONE).then_some(XmlNode { doc: self, id })
    }
}

// xml_node ----------------------------------------------------------------------

/// `xml_node`: a handle to a node of an [`XmlDocument`]. pugixml's null
/// handles are `None`.
#[derive(Clone, Copy)]
pub struct XmlNode<'a> {
    doc: &'a XmlDocument,
    id: u32,
}

impl fmt::Debug for XmlNode<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("XmlNode")
            .field("type", &self.node_type())
            .field("name", &self.name())
            .field("value", &self.value())
            .finish()
    }
}

impl PartialEq for XmlNode<'_> {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.doc, other.doc) && self.id == other.id
    }
}

impl Eq for XmlNode<'_> {}

impl<'a> XmlNode<'a> {
    fn data(self) -> &'a NodeData {
        &self.doc.nodes[self.id as usize]
    }

    /// `type()`.
    pub fn node_type(self) -> XmlNodeType {
        self.data().kind
    }

    /// `type() == node_element`.
    pub fn is_element(self) -> bool {
        self.node_type() == XmlNodeType::Element
    }

    /// `name()`: `""` for nodes without a name.
    pub fn name(self) -> &'a str {
        self.doc.str(self.data().name)
    }

    /// `value()`: `""` for nodes without a value.
    pub fn value(self) -> &'a str {
        self.doc.str(self.data().value)
    }

    /// `parent()`.
    pub fn parent(self) -> Option<XmlNode<'a>> {
        self.doc.node(self.data().parent)
    }

    /// `first_child()`.
    pub fn first_child(self) -> Option<XmlNode<'a>> {
        self.doc.node(self.data().first_child)
    }

    /// `next_sibling()`.
    pub fn next_sibling(self) -> Option<XmlNode<'a>> {
        self.doc.node(self.data().next_sibling)
    }

    /// `next_sibling(name)`: the next sibling with this name.
    pub fn next_sibling_named(self, name: &str) -> Option<XmlNode<'a>> {
        let mut node = self.next_sibling();
        while let Some(n) = node {
            if n.has_name(name) {
                return Some(n);
            }
            node = n.next_sibling();
        }
        None
    }

    /// `i->name && strequal(name, i->name)`.
    fn has_name(self, name: &str) -> bool {
        !self.data().name.is_null() && self.name() == name
    }

    /// `child(name)`: the first child with this name.
    pub fn child(self, name: &str) -> Option<XmlNode<'a>> {
        self.children().find(|c| c.has_name(name))
    }

    /// `children()`.
    pub fn children(self) -> Children<'a> {
        Children {
            doc: self.doc,
            next: self.data().first_child,
        }
    }

    /// `children(name)`: `child(name)`, then `next_sibling(name)`.
    pub fn children_named<'n>(self, name: &'n str) -> impl Iterator<Item = XmlNode<'a>> + 'n
    where
        'a: 'n,
    {
        self.children().filter(move |c| c.has_name(name))
    }

    /// `first_attribute()`.
    pub fn first_attribute(self) -> Option<XmlAttribute<'a>> {
        self.attributes().next()
    }

    /// `attributes()`.
    pub fn attributes(self) -> impl Iterator<Item = XmlAttribute<'a>> + 'a {
        let data = self.data();
        let doc = self.doc;
        (data.first_attr..data.first_attr + data.attr_count).map(move |id| XmlAttribute { doc, id })
    }

    /// `attribute(name)`: the first attribute with this name.
    pub fn attribute(self, name: &str) -> Option<XmlAttribute<'a>> {
        self.attributes()
            .find(|a| !a.data().name.is_null() && a.name() == name)
    }

    /// `text()`.
    pub fn text(self) -> XmlText<'a> {
        XmlText {
            node: self.text_data(),
        }
    }

    /// `xml_text::_data`: the node itself if it is text, else its embedded
    /// value or first text (PCDATA or CDATA) child.
    fn text_data(self) -> Option<XmlNode<'a>> {
        if self.is_text_node() {
            return Some(self);
        }

        // element nodes can have value if parse_embed_pcdata was used
        if self.is_element() && !self.data().value.is_null() {
            return Some(self);
        }

        self.children().find(|n| n.is_text_node())
    }

    /// `is_text_node`: PCDATA or CDATA.
    fn is_text_node(self) -> bool {
        matches!(self.node_type(), XmlNodeType::Pcdata | XmlNodeType::Cdata)
    }

    /// `child_value()`.
    pub fn child_value(self) -> &'a str {
        // element nodes can have value if parse_embed_pcdata was used
        if self.is_element() && !self.data().value.is_null() {
            return self.value();
        }

        self.children()
            .find(|i| i.is_text_node() && !i.data().value.is_null())
            .map_or("", |i| i.value())
    }

    /// `child_value(name)`: `child(name).child_value()`.
    pub fn child_value_named(self, name: &str) -> &'a str {
        self.child(name).map_or("", |c| c.child_value())
    }

    /// `find_child_by_attribute(name, attr_name, attr_value)`.
    pub fn find_child_by_attribute(
        &self,
        name: &str,
        attr_name: &str,
        attr_value: &str,
    ) -> Option<XmlNode<'a>> {
        self.children().find(|i| {
            i.has_name(name)
                && i.attributes().any(|a| {
                    !a.data().name.is_null() && a.name() == attr_name && a.value() == attr_value
                })
        })
    }
}

/// `xml_node_iterator` over the children of a node.
#[derive(Clone)]
pub struct Children<'a> {
    doc: &'a XmlDocument,
    next: u32,
}

impl<'a> Iterator for Children<'a> {
    type Item = XmlNode<'a>;

    fn next(&mut self) -> Option<XmlNode<'a>> {
        let node = self.doc.node(self.next)?;
        self.next = node.data().next_sibling;
        Some(node)
    }
}

// xml_attribute ----------------------------------------------------------------

/// `xml_attribute`.
#[derive(Clone, Copy)]
pub struct XmlAttribute<'a> {
    doc: &'a XmlDocument,
    id: u32,
}

impl fmt::Debug for XmlAttribute<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("XmlAttribute")
            .field("name", &self.name())
            .field("value", &self.value())
            .finish()
    }
}

impl<'a> XmlAttribute<'a> {
    fn data(self) -> &'a AttrData {
        &self.doc.attrs[self.id as usize]
    }

    /// `name()`.
    pub fn name(self) -> &'a str {
        self.doc.str(self.data().name)
    }

    /// `value()`.
    pub fn value(self) -> &'a str {
        self.doc.str(self.data().value)
    }

    /// `as_int()`.
    pub fn as_int(self) -> i32 {
        as_int(self.value())
    }

    /// `as_uint()`.
    pub fn as_uint(self) -> u32 {
        as_uint(self.value())
    }

    /// `as_float()`.
    pub fn as_float(self) -> f32 {
        as_float(self.value())
    }

    /// `as_double()`.
    pub fn as_double(self) -> f64 {
        as_double(self.value())
    }

    /// `as_bool()`.
    pub fn as_bool(self) -> bool {
        as_bool(self.value())
    }
}

// xml_text ----------------------------------------------------------------------

/// `xml_text`: the text of a node (see [`XmlNode::text`]).
#[derive(Debug, Clone, Copy)]
pub struct XmlText<'a> {
    node: Option<XmlNode<'a>>,
}

impl<'a> XmlText<'a> {
    /// The text, `None` when the node has no text child (pugixml's
    /// `xml_text::_data()` and a null value).
    pub fn data(self) -> Option<&'a str> {
        self.node
            .filter(|n| !n.data().value.is_null())
            .map(|n| n.value())
    }

    /// `empty()`: no text node.
    pub fn is_empty(self) -> bool {
        self.node.is_none()
    }

    /// `get()`: `""` without text.
    pub fn get(self) -> &'a str {
        self.data().unwrap_or("")
    }

    /// `as_string(def)`.
    pub fn as_string<'d>(self, def: &'d str) -> &'d str
    where
        'a: 'd,
    {
        self.data().unwrap_or(def)
    }

    /// `as_int(def)`.
    pub fn as_int(self, def: i32) -> i32 {
        self.data().map_or(def, as_int)
    }

    /// `as_uint(def)`.
    pub fn as_uint(self, def: u32) -> u32 {
        self.data().map_or(def, as_uint)
    }

    /// `as_float(def)`.
    pub fn as_float(self, def: f32) -> f32 {
        self.data().map_or(def, as_float)
    }

    /// `as_double(def)`.
    pub fn as_double(self, def: f64) -> f64 {
        self.data().map_or(def, as_double)
    }

    /// `as_bool(def)`.
    pub fn as_bool(self, def: bool) -> bool {
        self.data().map_or(def, as_bool)
    }
}

// Value conversions ---------------------------------------------------------------

/// The part of a pugixml string before its first NUL.
pub(crate) fn c_str(s: &str) -> &str {
    s.split('\0').next().unwrap_or("")
}

/// `set_value(int)` (`integer_to_string`).
pub fn format_int(value: i32) -> String {
    value.to_string()
}

/// `set_value(bool)`: `"true"` / `"false"`.
pub fn format_bool(value: bool) -> String {
    if value { "true" } else { "false" }.to_owned()
}

fn snprintf_g(precision: i32, value: f64) -> String {
    let mut buf = [0u8; 128];
    // SAFETY: the buffer is writable for its length and the format string
    // takes exactly an int and a double.
    let len = unsafe {
        libc::snprintf(
            buf.as_mut_ptr().cast(),
            buf.len(),
            c"%.*g".as_ptr(),
            precision,
            value,
        )
    };
    let len = usize::try_from(len).unwrap_or(0).min(buf.len() - 1);
    String::from_utf8_lossy(&buf[..len]).into_owned()
}

/// `set_value(float)`: `"%.9g"` (pugixml's default float precision).
pub fn format_float(value: f32) -> String {
    snprintf_g(9, f64::from(value))
}

/// `set_value(double)`: `"%.17g"`.
pub fn format_double(value: f64) -> String {
    snprintf_g(17, value)
}

/// `get_value_bool`: true when the first character is `1`, `t`, `T`, `y`
/// or `Y`.
pub fn as_bool(value: &str) -> bool {
    // only look at first char
    // 1*, t* (true), T* (True), y* (yes), Y* (YES)
    matches!(
        value.as_bytes().first(),
        Some(b'1' | b't' | b'T' | b'y' | b'Y')
    )
}

/// `string_to_integer<unsigned>` for `as_int` / `as_uint`: leading
/// whitespace, sign, `0x` hex, saturating on overflow. Returns the
/// magnitude and whether it was negative.
fn string_to_integer(value: &str, minv_magnitude: u64, maxv: u64) -> (u64, bool) {
    let b = value.as_bytes();
    let at = |i: usize| b.get(i).copied().unwrap_or(0);
    let mut s = 0;

    while is_chartype(at(s), CT_SPACE) {
        s += 1;
    }

    let negative = at(s) == b'-';
    if at(s) == b'+' || at(s) == b'-' {
        s += 1;
    }

    let mut result: u32 = 0;

    let overflow = if at(s) == b'0' && (at(s + 1) | b' ') == b'x' {
        s += 2;

        // since overflow detection relies on length of the sequence skip leading zeros
        while at(s) == b'0' {
            s += 1;
        }
        let start = s;
        loop {
            let c = at(s);
            if c.is_ascii_digit() {
                result = result.wrapping_mul(16).wrapping_add(u32::from(c - b'0'));
            } else if (b'a'..=b'f').contains(&(c | b' ')) {
                result = result
                    .wrapping_mul(16)
                    .wrapping_add(u32::from((c | b' ') - b'a' + 10));
            } else {
                break;
            }
            s += 1;
        }
        s - start > 8
    } else {
        // since overflow detection relies on length of the sequence skip leading zeros
        while at(s) == b'0' {
            s += 1;
        }
        let start = s;
        while at(s).is_ascii_digit() {
            result = result
                .wrapping_mul(10)
                .wrapping_add(u32::from(at(s) - b'0'));
            s += 1;
        }
        let digits = s - start;
        digits >= 10
            && !(digits == 10 && (at(start) < b'4' || (at(start) == b'4' && result >> 31 != 0)))
    };

    let result = u64::from(result);
    if negative {
        if overflow || result > minv_magnitude {
            (minv_magnitude, true)
        } else {
            (result, true)
        }
    } else if overflow || result > maxv {
        (maxv, false)
    } else {
        (result, false)
    }
}

/// `get_value_int`.
pub fn as_int(value: &str) -> i32 {
    let (magnitude, negative) = string_to_integer(value, 1 << 31, i32::MAX as u64);
    if negative {
        (-(magnitude as i64)) as i32
    } else {
        magnitude as i32
    }
}

/// `get_value_uint`.
pub fn as_uint(value: &str) -> u32 {
    let (magnitude, negative) = string_to_integer(value, 0, u64::from(u32::MAX));
    if negative {
        0u32.wrapping_sub(magnitude as u32)
    } else {
        magnitude as u32
    }
}

/// `get_value_double`: C `strtod`.
pub fn as_double(value: &str) -> f64 {
    let Ok(c) = CString::new(c_str(value)) else {
        return 0.0;
    };
    // SAFETY: `c` is NUL terminated; a null end pointer is allowed.
    unsafe { libc::strtod(c.as_ptr(), std::ptr::null_mut()) }
}

/// `get_value_float`: C `strtod` narrowed to `float`.
pub fn as_float(value: &str) -> f32 {
    as_double(value) as f32
}

#[cfg(test)]
mod tests;
