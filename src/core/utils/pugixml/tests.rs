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
