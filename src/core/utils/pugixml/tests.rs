//! Characterization tests of the pugixml parser port. The expected values
//! were checked against pugixml 1.15 through the reference harness
//! (`pugi.roundtrip`, see docs/es-reference.md).

use super::*;

fn load(text: &str) -> (XmlDocument, XmlParseResult) {
    let mut doc = XmlDocument::new();
    let result = doc.load_buffer(text.as_bytes());
    (doc, result)
}

fn error(text: &str) -> (&'static str, isize) {
    let (_, result) = load(text);
    assert!(!result.ok(), "{text:?} parsed");
    (result.description(), result.offset)
}

/// The top-level element's first text, after a successful parse.
fn text_of(text: &str) -> String {
    let (doc, result) = load(text);
    assert!(result.ok(), "{text:?}: {}", result.description());
    doc.document_element().unwrap().text().get().to_owned()
}

#[test]
fn default_parse_keeps_elements_attributes_text_and_cdata() {
    let (doc, result) = load(
        "<?xml version=\"1.0\"?>\n<!DOCTYPE x>\n<!-- c -->\n<r a=\"1\" b='2'>\n  <x>t</x>\n  \
         <?pi v?><![CDATA[c<d]]>\n  <y/>  </r>\n<!-- tail -->",
    );
    assert!(result.ok());
    assert_eq!(result.encoding, XmlEncoding::Utf8);
    let kinds: Vec<_> = doc.children().map(|n| n.node_type()).collect();
    assert_eq!(kinds, [XmlNodeType::Element]);
    let r = doc.child("r").unwrap();
    assert_eq!(r.name(), "r");
    let attrs: Vec<_> = r.attributes().map(|a| (a.name(), a.value())).collect();
    assert_eq!(attrs, [("a", "1"), ("b", "2")]);
    let children: Vec<_> = r
        .children()
        .map(|n| (n.node_type(), n.name(), n.value()))
        .collect();
    assert_eq!(
        children,
        [
            (XmlNodeType::Element, "x", ""),
            (XmlNodeType::Cdata, "", "c<d"),
            (XmlNodeType::Element, "y", ""),
        ]
    );
    assert_eq!(r.child_value_named("x"), "t");
    assert_eq!(r.text().get(), "c<d");
    assert_eq!(r.child("x").unwrap().parent(), Some(r));
    assert_eq!(doc.root().node_type(), XmlNodeType::Document);
    assert!(doc.root().parent().is_none());
}

#[test]
fn full_parse_keeps_every_node_type() {
    let mut doc = XmlDocument::new();
    let result = doc.load_string_with(
        "<?xml version=\"1.0\" encoding='UTF-8'?><!DOCTYPE  x [<!ELEMENT x ANY>]><!--c--><?pi  v ?><x/>",
        PARSE_FULL,
    );
    assert!(result.ok());
    let nodes: Vec<_> = doc
        .children()
        .map(|n| (n.node_type(), n.name(), n.value()))
        .collect();
    assert_eq!(
        nodes,
        [
            (XmlNodeType::Declaration, "xml", ""),
            (XmlNodeType::Doctype, "", "x [<!ELEMENT x ANY>]"),
            (XmlNodeType::Comment, "", "c"),
            (XmlNodeType::Pi, "pi", "v "),
            (XmlNodeType::Element, "x", ""),
        ]
    );
    let decl: Vec<_> = doc
        .first_child()
        .unwrap()
        .attributes()
        .map(|a| (a.name(), a.value()))
        .collect();
    assert_eq!(decl, [("version", "1.0"), ("encoding", "UTF-8")]);
}

#[test]
fn whitespace_only_text_is_dropped() {
    let (doc, _) = load("<a> \t\r\n <b>  x  </b>\n</a>");
    let a = doc.child("a").unwrap();
    assert_eq!(a.children().count(), 1);
    assert!(a.text().is_empty());
    assert_eq!(a.text().data(), None);
    assert_eq!(a.text().as_string("def"), "def");
    assert_eq!(a.child_value_named("b"), "  x  ");
}

#[test]
fn references() {
    assert_eq!(text_of("<a>&amp;&lt;&gt;&quot;&apos;</a>"), "&<>\"'");
    assert_eq!(text_of("<a>&#65;&#x42;&#X43;&#x6a;</a>"), "AB&#X43;j");
    assert_eq!(text_of("<a>&#233;&#x20AC;&#x1F600;</a>"), "é€😀");
    // control characters are kept
    assert_eq!(text_of("<a>x&#1;y&#01;&#27;</a>"), "x\u{1}y\u{1}\u{1b}");
    assert_eq!(text_of("<a>\u{1b}[0m</a>"), "\u{1b}[0m");
    // a NUL ends the C string
    assert_eq!(text_of("<a>x&#0;y</a>"), "x");
    // unknown or malformed references are kept verbatim
    assert_eq!(
        text_of("<a>&#1a;&#;&#x;&lt&amp &nbsp; R&D &</a>"),
        "&#1a;&#;&#x;&lt&amp &nbsp; R&D &"
    );
    // surrogates and code points above U+10FFFF are written like pugixml
    // (invalid UTF-8, stored lossily)
    assert_eq!(text_of("<a>&#xD800;</a>"), "\u{FFFD}\u{FFFD}\u{FFFD}");
    assert_eq!(text_of("<a>&#99999999999;</a>").chars().count(), 4);
    // in attributes too
    let (doc, _) = load("<a b=\"&#1;&amp;&#x41;\" c='&quot;\"'/>");
    let a = doc.child("a").unwrap();
    assert_eq!(a.attribute("b").unwrap().value(), "\u{1}&A");
    assert_eq!(a.attribute("c").unwrap().value(), "\"\"");
}

#[test]
fn end_of_line_and_attribute_whitespace() {
    assert_eq!(text_of("<a>x\r\ny\rz\n</a>"), "x\ny\nz\n");
    assert_eq!(text_of("<a><![CDATA[x\r\ny]]></a>"), "x\ny");
    let (doc, _) = load("<a b=\"x\r\ny\tz\n \"/>");
    assert_eq!(
        doc.child("a").unwrap().attribute("b").unwrap().value(),
        "x y z  "
    );

    let mut doc = XmlDocument::new();
    doc.load_string_with(
        "<a b=\" \tx \r\n y  \"/>",
        PARSE_DEFAULT | PARSE_WNORM_ATTRIBUTE,
    );
    assert_eq!(
        doc.child("a").unwrap().attribute("b").unwrap().value(),
        "x y"
    );
    doc.load_string_with("<a b=\"x\r\ny\"/>", PARSE_EOL);
    assert_eq!(
        doc.child("a").unwrap().attribute("b").unwrap().value(),
        "x\ny"
    );
    doc.load_string_with("<a b=\"x\r\n&amp;\"/>", PARSE_MINIMAL);
    assert_eq!(
        doc.child("a").unwrap().attribute("b").unwrap().value(),
        "x\r\n&amp;"
    );
}

#[test]
fn lenient_input_pugixml_accepts() {
    // text outside the root element is dropped
    let (doc, result) = load("junk<a/>junk<b/>\n");
    assert!(result.ok());
    assert_eq!(doc.children().count(), 2);
    // ]]> in text, '>' anywhere, duplicated attributes, prefixes
    assert_eq!(text_of("<a>x]]>y</a>"), "x]]>y");
    let (doc, result) = load("<p:a b=\"1\" b=\"2\" x:c='>'/>");
    assert!(result.ok());
    let a = doc.child("p:a").unwrap();
    assert_eq!(a.attributes().count(), 3);
    assert_eq!(a.attribute("b").unwrap().value(), "1");
    // a raw NUL ends the document
    let (doc, result) = load("<a/>\0junk<");
    assert!(result.ok());
    assert_eq!(doc.children().count(), 1);
    // closing tag with trailing whitespace, internal DOCTYPE subset
    assert!(load("<a>x</a  >").1.ok());
    assert!(load("<!DOCTYPE a [<!ENTITY x \"y\">]><a/>").1.ok());
    // a non top-level declaration is skipped without parse_declaration
    assert!(load("<a><?xml v?></a>").1.ok());
}

#[test]
fn errors_and_offsets() {
    assert_eq!(error("<a><b></a>"), ("Start-end tags mismatch", 8));
    assert_eq!(error("<a>"), ("Start-end tags mismatch", 2));
    assert_eq!(error("</a>"), ("Start-end tags mismatch", 2));
    assert_eq!(error("<a>\0junk</a>"), ("Start-end tags mismatch", 3));
    assert_eq!(error(""), ("No document element found", 0));
    assert_eq!(error("  \n"), ("No document element found", 3));
    assert_eq!(
        error("<?xml version=\"1.0\"?>"),
        ("No document element found", 21)
    );
    assert_eq!(error("<!-- c --> text"), ("No document element found", 15));
    assert_eq!(error("<a b=1/>"), ("Error parsing element attribute", 5));
    assert_eq!(error("<a b"), ("Error parsing element attribute", 5));
    assert_eq!(error("<a b=\""), ("Error parsing element attribute", 5));
    assert_eq!(error("<a"), ("Error parsing start element tag", 1));
    assert_eq!(error("<!-- c"), ("Error parsing comment", 5));
    assert_eq!(error("<a></a "), ("Error parsing end element tag", 6));
    assert_eq!(
        error("<a><!DOCTYPE b></a>"),
        ("Error parsing document type declaration", 3)
    );
    assert_eq!(error("<a><![CDATA[x</a>").0, "Error parsing CDATA section");
    assert_eq!(error("<a><1/></a>").0, "Could not determine tag type");
    assert_eq!(error("<a/><").0, "Could not determine tag type");
    assert_eq!(
        error("<? x?><a/>").0,
        "Error parsing document declaration/processing instruction"
    );
}

#[test]
fn a_failed_parse_keeps_the_partial_tree() {
    let (doc, result) = load("<inputList><inputConfig type=\"keyboard\"/><bad");
    assert!(!result.ok());
    let list = doc.child("inputList").unwrap();
    assert_eq!(
        list.child("inputConfig")
            .unwrap()
            .attribute("type")
            .unwrap()
            .value(),
        "keyboard"
    );
    assert!(list.child("bad").is_some());
}

#[test]
fn encodings() {
    // UTF-16 LE with BOM
    let utf16: Vec<u8> = "\u{feff}<a>é</a>"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let mut doc = XmlDocument::new();
    let result = doc.load_buffer(&utf16);
    assert!(result.ok());
    assert_eq!(result.encoding, XmlEncoding::Utf16Le);
    assert_eq!(doc.child("a").unwrap().text().get(), "é");
    // UTF-16 BE without BOM
    let utf16: Vec<u8> = "<a>é</a>"
        .encode_utf16()
        .flat_map(u16::to_be_bytes)
        .collect();
    let result = doc.load_buffer(&utf16);
    assert_eq!(result.encoding, XmlEncoding::Utf16Be);
    assert_eq!(doc.child("a").unwrap().text().get(), "é");
    // UTF-32 BE with BOM
    let utf32: Vec<u8> = "\u{feff}<a>😀</a>"
        .chars()
        .flat_map(|c| u32::from(c).to_be_bytes())
        .collect();
    let result = doc.load_buffer(&utf32);
    assert_eq!(result.encoding, XmlEncoding::Utf32Be);
    assert_eq!(doc.child("a").unwrap().text().get(), "😀");
    // Latin-1 from the declaration
    let result =
        doc.load_buffer(b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?><a b=\"\xe9\">\xe9</a>");
    assert_eq!(result.encoding, XmlEncoding::Latin1);
    let a = doc.child("a").unwrap();
    assert_eq!(
        (a.text().get(), a.attribute("b").unwrap().value()),
        ("é", "é")
    );
    // UTF-8 BOM skipped
    let result = doc.load_buffer(b"\xef\xbb\xbf<a/>");
    assert!(result.ok());
    // raw Latin-1 bytes without declaration stay bytes (stored lossily)
    doc.load_buffer(b"<a>\xe9</a>");
    assert_eq!(doc.child("a").unwrap().text().get(), "\u{FFFD}");
    // load_string forces UTF-8 and stops at the first NUL
    let result = doc.load_string("<a/>\0<b>");
    assert!(result.ok());
    assert_eq!(result.encoding, XmlEncoding::Utf8);
}

#[test]
fn load_file_statuses_and_last_character() {
    let dir = tempfile::tempdir().unwrap();
    let mut doc = XmlDocument::new();

    let missing = dir.path().join("missing.xml");
    let result = doc.load_file(missing.to_str().unwrap());
    assert_eq!(result.status, XmlParseStatus::FileNotFound);
    assert_eq!(result.description(), "File was not found");

    let result = doc.load_file(dir.path().to_str().unwrap());
    assert_eq!(result.description(), "Error reading from file/stream");

    let file = dir.path().join("a.xml");
    std::fs::write(
        &file,
        "<gameList><game><path>./a.nes</path></game></gameList>\n",
    )
    .unwrap();
    let result = doc.load_file(file.to_str().unwrap());
    assert!(result.ok());
    assert_eq!(
        doc.child("gameList")
            .and_then(|l| l.child("game"))
            .map(|g| g.child_value_named("path")),
        Some("./a.nes")
    );

    // a Latin-1 file without non-ASCII byte is parsed in place without a
    // terminator: its last character is pugixml's `endch`
    std::fs::write(
        &file,
        "<?xml version=\"1.0\" encoding=\"latin1\"?><a><b/></a>",
    )
    .unwrap();
    let result = doc.load_file(file.to_str().unwrap());
    assert!(result.ok(), "{}", result.description());
    assert_eq!(result.encoding, XmlEncoding::Latin1);
    assert!(doc.child("a").unwrap().child("b").is_some());
    std::fs::write(&file, "<?xml version=\"1.0\" encoding=\"latin1\"?><a/><").unwrap();
    let result = doc.load_file(file.to_str().unwrap());
    assert_eq!(result.status, XmlParseStatus::UnrecognizedTag);
}

#[test]
fn navigation() {
    let (doc, _) =
        load("<l><i n=\"a\" v=\"1\"/><x/><i n=\"b\" v=\"0x10\"/><i n=\"c\" v=\"-2.5\">t</i></l>");
    let l = doc.child("l").unwrap();
    let names: Vec<_> = l
        .children_named("i")
        .map(|i| i.attribute("n").unwrap().value())
        .collect();
    assert_eq!(names, ["a", "b", "c"]);
    let first = l.child("i").unwrap();
    assert_eq!(
        first
            .next_sibling_named("i")
            .and_then(|i| i.attribute("v"))
            .map(|a| a.as_int()),
        Some(16)
    );
    assert_eq!(first.next_sibling().unwrap().name(), "x");
    let c = l.find_child_by_attribute("i", "n", "c").unwrap();
    assert_eq!(c.attribute("v").unwrap().as_float(), -2.5);
    assert_eq!(c.text().as_int(7), 0);
    assert_eq!(l.child("x").unwrap().text().as_int(7), 7);
    assert!(l.find_child_by_attribute("i", "n", "d").is_none());
    assert!(l.attribute("n").is_none());
    assert_eq!(l.first_attribute().map(|a| a.name()), None);
    assert_eq!(doc.document_element(), Some(l));
}

#[test]
fn value_conversions() {
    assert_eq!(format_float(0.1), "0.100000001");
    assert_eq!(format_float(1.5), "1.5");
    assert_eq!(format_float(100.0), "100");
    assert_eq!(format_double(0.1), "0.10000000000000001");
    assert!(as_bool("true") && as_bool("1") && as_bool("Yes") && !as_bool("false") && !as_bool(""));
    assert_eq!(as_int(" 42abc"), 42);
    assert_eq!(as_int("-17"), -17);
    assert_eq!(as_int("+0x1F"), 31);
    assert_eq!(as_int("99999999999"), i32::MAX);
    assert_eq!(as_int("-99999999999"), i32::MIN);
    assert_eq!(as_int("2147483648"), i32::MAX);
    assert_eq!(as_int("-2147483648"), i32::MIN);
    assert_eq!(as_int("abc"), 0);
    assert_eq!(as_uint("4294967295"), u32::MAX);
    assert_eq!(as_uint("-1"), 0);
    assert_eq!(as_float(" 1.5e2x"), 150.0);
    assert_eq!(as_float(""), 0.0);
}

thread_local! {
    /// Forces [`collect_strings`]'s copying path.
    static COPY_STRINGS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether [`collect_strings`] must copy the strings (see [`COPY_STRINGS`]).
pub(super) fn copy_strings() -> bool {
    COPY_STRINGS.with(std::cell::Cell::get)
}

type Dump = Vec<(XmlNodeType, String, String)>;

/// Every node and attribute of a document, depth first: type, name, value.
fn dump(doc: &XmlDocument) -> Dump {
    fn walk(node: XmlNode<'_>, out: &mut Dump) {
        out.push((node.node_type(), node.name().into(), node.value().into()));
        for a in node.attributes() {
            out.push((XmlNodeType::Null, a.name().into(), a.value().into()));
        }
        for c in node.children() {
            walk(c, out);
        }
    }
    let mut out = Vec::new();
    walk(doc.root(), &mut out);
    out
}

/// Parses `bytes` with `options`, the strings used in place in the parse
/// buffer when possible (`in_place`) or always copied.
fn parse_bytes(bytes: &[u8], options: u32, in_place: bool) -> (XmlDocument, XmlParseResult) {
    COPY_STRINGS.with(|c| c.set(!in_place));
    let mut doc = XmlDocument::new();
    let result = doc.load_buffer_with(bytes, options, XmlEncoding::Auto);
    COPY_STRINGS.with(|c| c.set(false));
    (doc, result)
}

/// The string table used in place gives the documents the copying path
/// gives: same tree, same strings, same results, for every parse option,
/// escapes next to multi-byte characters (which leave stale bytes behind
/// the compacted string), invalid input and bundled files.
#[test]
fn strings_in_place_match_copied_strings() {
    let mut inputs: Vec<Vec<u8>> = [
        "<a b='&amp;éé' c=\"x&#xE9;y&lt;z\">t&amp;éèê&amp;ü<c>&#233;&#x1F600;</c>\r\n x\r\n</a>",
        "<a>&amp;é&amp;</a>",
        "<a>Pokémon &amp; Café\r\n\r\nmore &quot;text&quot; à la fin</a>",
        "<?xml version=\"1.0\"?><!DOCTYPE x [<!ENTITY e 'é'>]><!-- é&amp;\r\né --><r><![CDATA[é\r\né]]>é<?pi é?>é</r>",
        "<a b='  é \t\r\n é  '>  é \r\n é  </a>",
        "<a>&#xD800;é</a>",
        "<a>&#x110000;é</a>",
        "<a>x&#0;é</a>",
        "<a>é",
        "<a>é</a>é",
        "<a>é</b>",
        "<a b='é",
        "",
    ]
    .iter()
    .map(|s| s.as_bytes().to_vec())
    .collect();
    inputs.push(b"<a b='\xe9'>caf\xe9 &amp; \xe9</a>".to_vec());
    inputs.push(b"<a>\xc3</a>".to_vec());
    inputs.push(b"<a>abc\xc3\xa9".to_vec());
    inputs.push(b"\xef\xbb\xbf<a>\xc3\xa9</a>".to_vec());
    inputs.push(b"<?xml version='1.0' encoding='latin1'?><a>caf\xe9</a>".to_vec());
    inputs.push(b"\xff\xfe<\0a\0>\0\xe9\0<\0/\0a\0>\0".to_vec());
    for file in [
        "resources/mamebioses.xml",
        "resources/gamesdb.xml",
        "resources/genres.xml",
        "tools/es-reference/fixtures/themes/entities.xml",
        "tests/fixtures/scrapers/screenscraper_jeuinfos.xml",
    ] {
        let path = format!("{}/{file}", env!("CARGO_MANIFEST_DIR"));
        inputs.push(std::fs::read(&path).unwrap());
    }

    for input in &inputs {
        for options in [
            PARSE_DEFAULT,
            PARSE_FULL,
            PARSE_MINIMAL,
            PARSE_DEFAULT | PARSE_WNORM_ATTRIBUTE | PARSE_TRIM_PCDATA,
            PARSE_FULL | PARSE_EMBED_PCDATA | PARSE_MERGE_PCDATA | PARSE_WS_PCDATA,
            PARSE_DEFAULT | PARSE_FRAGMENT,
        ] {
            let (doc, result) = parse_bytes(input, options, true);
            let (copied, copied_result) = parse_bytes(input, options, false);
            let what = String::from_utf8_lossy(&input[..input.len().min(80)]);
            assert_eq!(dump(&doc), dump(&copied), "{what:?} {options:#x}");
            assert_eq!(
                (result.status, result.offset, result.encoding),
                (
                    copied_result.status,
                    copied_result.offset,
                    copied_result.encoding
                ),
                "{what:?}"
            );
        }
    }
}

#[test]
fn strings_in_place() {
    // an escape before multi-byte characters: the stale bytes the
    // compaction leaves are cleared, the buffer is the table
    let input = "<a b='&amp;éé'>&amp;éé</a>";
    let (doc, result) = parse_bytes(input.as_bytes(), PARSE_DEFAULT, true);
    assert!(result.ok());
    assert_eq!(doc.strings.len(), input.len() + 1);
    let a = doc.child("a").unwrap();
    assert_eq!(a.text().get(), "&éé");
    assert_eq!(a.attribute("b").unwrap().value(), "&éé");

    // invalid UTF-8 and surrogates: copied, lossily converted
    let (doc, _) = parse_bytes(b"<a>caf\xe9</a>", PARSE_DEFAULT, true);
    assert_eq!(doc.child("a").unwrap().text().get(), "caf\u{FFFD}");
    assert_eq!(doc.strings, "acaf\u{FFFD}");
    assert_eq!(text_of("<a>&#xD800;x</a>"), "\u{FFFD}\u{FFFD}\u{FFFD}x");
}

#[test]
fn byte_count() {
    assert_eq!(count_byte(b"", b'<'), 0);
    let big: Vec<u8> = (0..10_000u32)
        .map(|i| if i % 3 == 0 { b'<' } else { b'a' })
        .collect();
    let expected = big.iter().filter(|&&c| c == b'<').count();
    assert_eq!(count_byte(&big, b'<'), expected);
    assert_eq!(count_byte(&[b'<'; 1000], b'<'), 1000);
}

thread_local! {
    /// Forces [`scan_until`]'s byte-by-byte table loop (pugixml's).
    static TABLE_SCAN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether [`scan_until`] must use the table loop (see [`TABLE_SCAN`]).
pub(super) fn table_scan() -> bool {
    TABLE_SCAN.with(std::cell::Cell::get)
}

/// The stop types the word scans handle.
const STOP_TYPES: [u8; 6] = [
    CT_PARSE_PCDATA,
    CT_PARSE_ATTR,
    CT_PARSE_ATTR_WS,
    CT_PARSE_ATTR_WNORM,
    CT_PARSE_CDATA,
    CT_PARSE_COMMENT,
];

#[test]
fn stop_sets_are_the_table_types() {
    for ct in STOP_TYPES {
        let set = stops(ct).unwrap();
        for c in 0..=255u8 {
            assert_eq!(set.contains(&c), is_chartype(c, ct), "type {ct} byte {c}");
        }
        // the bit trick needs ASCII stops
        assert!(set.iter().all(|&c| c < 0x80));
    }
    for ct in [CT_SPACE, CT_SYMBOL, CT_START_SYMBOL] {
        assert!(stops(ct).is_none());
    }
}

/// Random bytes, mostly the characters the scans and the parser look at
/// (stops, their neighbors, bytes with the high bit set).
fn random_bytes(rng: &mut rand::rngs::StdRng, len: usize) -> Vec<u8> {
    use rand::Rng;
    const ALPHABET: &[u8] = b"\0&\r<>'\"\n\t ]-!?/=;#xa1\x01\x7f\x80\xff\xc3\xa9%'(/\\_.:";
    (0..len)
        .map(|_| {
            if rng.random_bool(0.4) {
                ALPHABET[rng.random_range(0..ALPHABET.len())]
            } else {
                rng.random()
            }
        })
        .collect()
}

#[test]
fn word_scans_match_the_table_scans() {
    use rand::SeedableRng;
    let mut rng = rand::rngs::StdRng::seed_from_u64(0x9e37_79b9);
    for len in 0..300 {
        let b = random_bytes(&mut rng, len);
        for s in 0..=len {
            for ct in STOP_TYPES {
                assert_eq!(
                    scan_until(&b, s, ct),
                    scan_until_table(&b, s, ct),
                    "{b:?} from {s}, type {ct}"
                );
            }
            let naive = b[s..].iter().position(|&c| c == 0).unwrap_or(len - s);
            assert_eq!(c_strlen(&b, s), naive, "{b:?} from {s}");
        }
    }

    // one stop in a word of non-stops, at every position, next to bytes
    // that borrow (0x00 is a stop, 0x01 and 0x80 / 0xff are not)
    for ct in STOP_TYPES {
        for &stop in stops(ct).unwrap() {
            for filler in [b'a', 0x01, 0x80, 0xff, stop ^ 1, stop.wrapping_add(1)] {
                if is_chartype(filler, ct) {
                    continue;
                }
                for at in 0..2 * WORD + 3 {
                    let mut b = vec![filler; 2 * WORD + 3];
                    b[at] = stop;
                    for s in 0..=at {
                        assert_eq!(scan_until(&b, s, ct), at, "{b:?} from {s}");
                    }
                    assert_eq!(scan_until(&b, at + 1, ct), b.len());
                }
            }
        }
    }
}

/// The parser gives the same documents and results with the word scans as
/// with pugixml's table loop, on edge cases, random input and bundled
/// files, with every parse option set.
#[test]
fn word_scans_parse_like_the_table_scans() {
    use rand::{Rng, SeedableRng};

    fn parse(input: &[u8], options: u32, table: bool) -> (Dump, XmlParseStatus, isize) {
        TABLE_SCAN.with(|c| c.set(table));
        let mut doc = XmlDocument::new();
        let result = doc.load_buffer_with(input, options, XmlEncoding::Auto);
        TABLE_SCAN.with(|c| c.set(false));
        (dump(&doc), result.status, result.offset)
    }

    let mut inputs: Vec<Vec<u8>> = [
        "<a b='x&amp;y' c=\"1\r\n2\t3  4\" d='\"' e=\"'\">t&lt;\r\nu&#x41;v<b/>w\r</a>",
        "<a><!-- c - - -> \r\n --><![CDATA[x]] ]>\r\n]]><?pi a?b?></a>",
        "<a>  lead  \t trail \r\n </a>",
        "<a b='  1 \t\r\n 2  '/>",
        "<a b='unterminated",
        "<a>text without end",
        "<a><!-- unterminated",
        "<a><![CDATA[unterminated",
        "<?xml version=\"1.0\"?>\n<gameList>\n\t<game>\n\t\t<path>./A Game (USA).nes</path>\n\t\t\
         <name>A Game &amp; more</name>\n\t\t<desc>Long text, \"quoted\" &apos;s.\r\n</desc>\n\t</game>\n</gameList>\n",
    ]
    .iter()
    .map(|s| s.as_bytes().to_vec())
    .collect();
    for file in [
        "resources/mamebioses.xml",
        "resources/gamesdb.xml",
        "resources/genres.xml",
        "tools/es-reference/fixtures/themes/entities.xml",
        "tests/fixtures/scrapers/screenscraper_jeuinfos.xml",
    ] {
        let path = format!("{}/{file}", env!("CARGO_MANIFEST_DIR"));
        inputs.push(std::fs::read(&path).unwrap());
    }
    // random documents: random markup around random text
    let mut rng = rand::rngs::StdRng::seed_from_u64(0x5eed);
    const PIECES: &[&str] = &[
        "<a>",
        "</a>",
        "<b x='",
        "'>",
        "\" y=\"",
        "<c/>",
        "<!--",
        "-->",
        "<![CDATA[",
        "]]>",
        "<?p ",
        "?>",
        "&amp;",
        "&#x41;",
        "&#65;",
        "&bad;",
        "\r\n",
        "\n\t\t",
        "  ",
        "<!DOCTYPE d>",
    ];
    for _ in 0..2000 {
        let mut doc = Vec::new();
        for _ in 0..rng.random_range(1..30) {
            if rng.random_bool(0.5) {
                doc.extend_from_slice(PIECES[rng.random_range(0..PIECES.len())].as_bytes());
            } else {
                let len = rng.random_range(0..24);
                doc.extend(random_bytes(&mut rng, len));
            }
        }
        inputs.push(doc);
    }

    for input in &inputs {
        for options in [
            PARSE_DEFAULT,
            PARSE_FULL,
            PARSE_MINIMAL,
            PARSE_DEFAULT | PARSE_WNORM_ATTRIBUTE | PARSE_TRIM_PCDATA,
            PARSE_DEFAULT | PARSE_WCONV_ATTRIBUTE | PARSE_WNORM_ATTRIBUTE,
            PARSE_FULL | PARSE_EMBED_PCDATA | PARSE_MERGE_PCDATA | PARSE_WS_PCDATA,
            PARSE_CDATA | PARSE_COMMENTS | PARSE_FRAGMENT,
        ] {
            let what = String::from_utf8_lossy(&input[..input.len().min(80)]);
            assert_eq!(
                parse(input, options, false),
                parse(input, options, true),
                "{what:?} {options:#x}"
            );
        }
    }
}

#[test]
fn nesting_is_bounded() {
    // MiSTerStation: the tree walkers recurse, so the depth is capped
    let nested = |depth: usize| "<a>".repeat(depth) + &"</a>".repeat(depth);
    assert!(load(&nested(MAX_DEPTH)).1.ok());
    let text = nested(MAX_DEPTH + 1);
    let (doc, result) = load(&text);
    assert_eq!(result.status, XmlParseStatus::OutOfMemory);
    assert_eq!(result.offset, 3 * MAX_DEPTH as isize + 1);
    // the tree parsed before the error is kept
    let mut depth = 0;
    let mut node = doc.document_element();
    while let Some(n) = node {
        depth += 1;
        node = n.child("a");
    }
    assert_eq!(depth, MAX_DEPTH);
    // self-closed elements, closed elements and the declaration pop
    let branch = format!(
        "{}<b/><c></c><d x='1'/>{}",
        "<a>".repeat(MAX_DEPTH - 2),
        "</a>".repeat(MAX_DEPTH - 2)
    );
    let wide = format!("<?xml version=\"1.0\"?><r>{}</r>", branch.repeat(3));
    assert!(load(&wide).1.ok());
    // a megabyte of open tags: an error, not a crash
    assert_eq!(
        load(&"<a>".repeat(1 << 18)).1.status,
        XmlParseStatus::OutOfMemory
    );
}

#[test]
fn large_files_fail_like_pugixml_out_of_memory() {
    // MiSTerStation: larger than MAX_FILE_SIZE (a sparse file)
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("huge.xml");
    let file = std::fs::File::create(&path).unwrap();
    file.set_len(MAX_FILE_SIZE + 1).unwrap();
    let mut doc = XmlDocument::new();
    let result = doc.load_file(path.to_str().unwrap());
    assert_eq!(result.status, XmlParseStatus::OutOfMemory);
    assert_eq!(result.description(), "Could not allocate memory");

    // a file of '<' reserves a bounded number of nodes
    let mut doc = XmlDocument::new();
    let result = doc.load_buffer(&vec![b'<'; 4 * MAX_RESERVED_NODES]);
    assert!(!result.ok());
    assert!(doc.nodes.capacity() <= MAX_RESERVED_NODES + 1);
}
