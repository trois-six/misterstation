//! XML document tree and writer producing exactly what pugixml's
//! `xml_document::save_file(path)` / `save(stream)` write with ES's
//! (default) options, plus pugixml-compatible parsing on top of
//! `roxmltree` and pugixml's value conversions. Not an ES file: it replaces
//! the parts of pugixml ES uses to *write* XML (`es_settings.cfg`,
//! `es_input.cfg`, `gamelist.xml`, ...).
//!
//! # Output format
//!
//! pugixml 1.9 - 1.15 `save_file` with `format_default` (`format_indent`)
//! and indent `"\t"`, which is what every ES call uses:
//!
//! * `<?xml version="1.0"?>` + `\n` first, unless the document has a
//!   [`Node::Declaration`] before its first element;
//! * one node per line, children indented with one tab per level;
//! * an element without children is written `<name attr="v" />`;
//! * text is written inline: `<name>text</name>`; an element whose only
//!   child is an empty text node is written `<name></name>` (released
//!   pugixml versions; only pugixml master writes `<name />`);
//! * escaping is pugixml 1.13 - 1.15's: in text `&` `<` `>` and control
//!   characters other than tab/LF/CR; in attribute values (always quoted
//!   with `"`) `&` `<` `"` and every control character including tab/LF/CR;
//!   `'` and `>` are not escaped in attributes. Control characters are
//!   written `&#NN;` with exactly two digits (`&#09;`, `&#10;`). Like C
//!   strings in pugixml, a value ends at its first NUL.
//!
//! # Parsing
//!
//! [`parse_with`] / [`Document::parse`] accept what pugixml's default
//! `load_file` accepts and roxmltree does not on its own: several
//! top-level elements (`es_settings.cfg`), a DOCTYPE, and `&` that does not
//! start a known entity or character reference (pugixml keeps such text
//! verbatim, e.g. `&nbsp;`). The tree keeps what pugixml's `parse_default`
//! keeps: elements, attributes (in source order, `xmlns` declarations
//! included) and text, but not comments, processing instructions, the
//! declaration, the DOCTYPE or whitespace-only text nodes. So
//! `Document::parse(text)?.save()` produces the same bytes as ES's
//! `doc.load_file(...)` + `doc.save_file(...)`.
//!
//! # Example
//!
//! ```
//! use misterstation::core::utils::xml_writer::Document;
//!
//! let mut doc = Document::new();
//! let root = doc.append_child("gameList");
//! let game = root.append_child("game");
//! game.append_child("path").set_text("./mario.sfc");
//! game.append_child("name").set_text("Mario & Luigi");
//! assert_eq!(
//!     doc.save(),
//!     "<?xml version=\"1.0\"?>\n<gameList>\n\t<game>\n\t\t<path>./mario.sfc</path>\n\
//!      \t\t<name>Mario &amp; Luigi</name>\n\t</game>\n</gameList>\n"
//! );
//! ```

use std::borrow::Cow;
use std::ffi::CString;

/// An attribute (`xml_attribute`). Order is preserved, duplicates allowed
/// (like pugixml's `append_attribute`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attribute {
    pub name: String,
    pub value: String,
}

/// A node of the tree (`xml_node` and its `xml_node_type`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    /// `node_element`.
    Element(Element),
    /// `node_pcdata`: text, escaped on output.
    Pcdata(String),
    /// `node_cdata`: written as `<![CDATA[...]]>`.
    Cdata(String),
    /// `node_comment`.
    Comment(String),
    /// `node_pi`: `<?target value?>`.
    Pi {
        target: String,
        value: Option<String>,
    },
    /// `node_declaration`: `<?xml attributes?>`.
    Declaration(Vec<Attribute>),
    /// `node_doctype`: `<!DOCTYPE value>`.
    Doctype(String),
}

impl Node {
    /// The element, if this node is one.
    pub fn as_element(&self) -> Option<&Element> {
        match self {
            Node::Element(e) => Some(e),
            _ => None,
        }
    }

    /// The element, if this node is one.
    pub fn as_element_mut(&mut self) -> Option<&mut Element> {
        match self {
            Node::Element(e) => Some(e),
            _ => None,
        }
    }

    /// `is_text_node`: pcdata or cdata.
    fn text(&self) -> Option<&str> {
        match self {
            Node::Pcdata(s) | Node::Cdata(s) => Some(s),
            _ => None,
        }
    }
}

/// An element node.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Element {
    pub name: String,
    pub attributes: Vec<Attribute>,
    pub children: Vec<Node>,
}

impl Element {
    /// A new, empty element.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            attributes: Vec::new(),
            children: Vec::new(),
        }
    }

    /// `attribute(name).value()`: the first attribute with this name.
    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|a| a.name == name)
            .map(|a| a.value.as_str())
    }

    /// `append_attribute(name).set_value(value)`. Chainable.
    pub fn append_attribute(
        &mut self,
        name: impl Into<String>,
        value: impl Into<String>,
    ) -> &mut Self {
        self.attributes.push(Attribute {
            name: name.into(),
            value: value.into(),
        });
        self
    }

    /// `attribute(name).set_value(value)`, appending the attribute when it
    /// does not exist. Chainable.
    pub fn set_attribute(&mut self, name: &str, value: impl Into<String>) -> &mut Self {
        match self.attributes.iter_mut().find(|a| a.name == name) {
            Some(a) => a.value = value.into(),
            None => {
                self.append_attribute(name, value);
            }
        }
        self
    }

    /// `child(name)`: the first child element with this name.
    pub fn child(&self, name: &str) -> Option<&Element> {
        self.elements().find(|e| e.name == name)
    }

    /// `child(name)`, mutable.
    pub fn child_mut(&mut self, name: &str) -> Option<&mut Element> {
        self.elements_mut().find(|e| e.name == name)
    }

    /// The child elements.
    pub fn elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(Node::as_element)
    }

    /// The child elements, mutable.
    pub fn elements_mut(&mut self) -> impl Iterator<Item = &mut Element> {
        self.children.iter_mut().filter_map(Node::as_element_mut)
    }

    /// `children(name)`: the child elements with this name.
    pub fn elements_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> {
        self.elements().filter(move |e| e.name == name)
    }

    /// `find_child_by_attribute(name, attr, value)`: index in
    /// [`children`](Self::children) of the first matching element.
    pub fn find_child_by_attribute(&self, name: &str, attr: &str, value: &str) -> Option<usize> {
        self.children.iter().position(|n| {
            n.as_element().is_some_and(|e| {
                e.name == name
                    && e.attributes
                        .iter()
                        .any(|a| a.name == attr && a.value == value)
            })
        })
    }

    /// `append_child(name)`.
    pub fn append_child(&mut self, name: impl Into<String>) -> &mut Element {
        self.append_element(Element::new(name))
    }

    /// `prepend_child(name)`.
    pub fn prepend_child(&mut self, name: impl Into<String>) -> &mut Element {
        self.children.insert(0, Node::Element(Element::new(name)));
        self.children[0].as_element_mut().expect("just inserted")
    }

    /// Appends an element built separately (`append_copy`).
    pub fn append_element(&mut self, element: Element) -> &mut Element {
        self.children.push(Node::Element(element));
        self.children
            .last_mut()
            .and_then(Node::as_element_mut)
            .expect("just pushed")
    }

    /// Appends any node.
    pub fn append_node(&mut self, node: Node) {
        self.children.push(node);
    }

    /// `remove_child(node)`, by index in [`children`](Self::children).
    pub fn remove_child(&mut self, index: usize) -> Node {
        self.children.remove(index)
    }

    /// `text().get()`: the first text (pcdata or cdata) child, `""` if none.
    pub fn text(&self) -> &str {
        self.children.iter().find_map(Node::text).unwrap_or("")
    }

    /// `text().set(value)`: replaces the first text child, or appends a
    /// pcdata child.
    pub fn set_text(&mut self, value: impl Into<String>) -> &mut Self {
        let value = value.into();
        match self.children.iter_mut().find(|n| n.text().is_some()) {
            Some(Node::Pcdata(s) | Node::Cdata(s)) => *s = value,
            _ => self.children.push(Node::Pcdata(value)),
        }
        self
    }

    /// `child(name).text().get()` (`child_value(name)` in pugixml terms).
    pub fn child_text(&self, name: &str) -> &str {
        self.child(name).map_or("", Element::text)
    }

    fn from_roxmltree(node: roxmltree::Node<'_, '_>, input: &str) -> Self {
        let range = node.range();
        let tag = &input[range.clone()];
        let qname_len = tag[1..]
            .find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
            .unwrap_or(tag.len() - 1);
        let mut element = Element::new(&tag[1..1 + qname_len]);
        element.attributes = attributes_from_roxmltree(node, &tag[1 + qname_len..]);
        append_roxmltree_children(&mut element.children, node, input, true);
        element
    }
}

/// Attributes in source order, `xmlns` declarations included (roxmltree
/// reports those separately). `rest` is the start tag after its name.
fn attributes_from_roxmltree(node: roxmltree::Node<'_, '_>, rest: &str) -> Vec<Attribute> {
    let input = node.document().input_text();
    let mut attributes = Vec::new();
    let b = rest.as_bytes();
    let mut i = 0;

    loop {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= b.len() || b[i] == b'/' || b[i] == b'>' {
            break;
        }
        let start = i;
        while i < b.len() && b[i] != b'=' && !b[i].is_ascii_whitespace() {
            i += 1;
        }
        let qname = &rest[start..i];
        while i < b.len() && b[i] != b'\'' && b[i] != b'"' {
            i += 1;
        }
        let Some(&quote) = b.get(i) else { break };
        i += 1;
        while i < b.len() && b[i] != quote {
            i += 1;
        }
        i += 1;

        let value = if qname == "xmlns" || qname.starts_with("xmlns:") {
            let prefix = qname.strip_prefix("xmlns:");
            node.namespaces()
                .find(|ns| ns.name() == prefix)
                .map(|ns| ns.uri().to_owned())
        } else {
            node.attributes()
                .find(|a| &input[a.range_qname()] == qname)
                .map(|a| a.value().to_owned())
        };

        if let Some(value) = value {
            attributes.push(Attribute {
                name: qname.to_owned(),
                value,
            });
        }
    }

    attributes
}

/// `parse_default` keeps elements and non-whitespace text only (and no
/// text at all outside the root element).
fn append_roxmltree_children(
    children: &mut Vec<Node>,
    parent: roxmltree::Node<'_, '_>,
    input: &str,
    keep_text: bool,
) {
    for child in parent.children() {
        if child.is_element() {
            children.push(Node::Element(Element::from_roxmltree(child, input)));
        } else if child.is_text() && keep_text {
            let text = child.text().unwrap_or("");
            // whitespace-only pcdata is dropped (no parse_ws_pcdata)
            if !text
                .bytes()
                .all(|c| matches!(c, b' ' | b'\t' | b'\r' | b'\n'))
            {
                children.push(Node::Pcdata(text.to_owned()));
            }
        }
    }
}

/// A document (`xml_document`): the top-level nodes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Document {
    pub children: Vec<Node>,
}

impl Document {
    /// An empty document.
    pub fn new() -> Self {
        Self::default()
    }

    /// `reset()`.
    pub fn reset(&mut self) {
        self.children.clear();
    }

    /// `load_string`: parses `text` like pugixml's `parse_default` (see the
    /// module documentation).
    pub fn parse(text: &str) -> Result<Self, String> {
        parse_with(text, Self::from_roxmltree)
    }

    /// `load_file`. The error is the description of what failed.
    pub fn load_file(path: &str) -> Result<Self, String> {
        let text = read_file(path)?;
        Self::parse(&text)
    }

    /// Copies a parsed roxmltree document (or the container node handed out
    /// by [`parse_with`]) with pugixml's `parse_default` filtering.
    pub fn from_roxmltree(root: roxmltree::Node<'_, '_>) -> Self {
        let mut doc = Self::new();
        let input = root.document().input_text();
        append_roxmltree_children(&mut doc.children, root, input, false);
        doc
    }

    /// `child(name)`: the first top-level element with this name.
    pub fn child(&self, name: &str) -> Option<&Element> {
        self.children
            .iter()
            .filter_map(Node::as_element)
            .find(|e| e.name == name)
    }

    /// `child(name)`, mutable.
    pub fn child_mut(&mut self, name: &str) -> Option<&mut Element> {
        self.children
            .iter_mut()
            .filter_map(Node::as_element_mut)
            .find(|e| e.name == name)
    }

    /// `append_child(name)`.
    pub fn append_child(&mut self, name: impl Into<String>) -> &mut Element {
        self.children.push(Node::Element(Element::new(name)));
        self.children
            .last_mut()
            .and_then(Node::as_element_mut)
            .expect("just pushed")
    }

    /// Appends any node.
    pub fn append_node(&mut self, node: Node) {
        self.children.push(node);
    }

    /// `save(stream)`: the serialized document.
    pub fn save(&self) -> String {
        let mut out = String::with_capacity(4096);
        self.save_to(&mut out);
        out
    }

    /// `save` into an existing buffer (appends).
    pub fn save_to(&self, out: &mut String) {
        if !has_declaration(&self.children) {
            out.push_str("<?xml version=\"1.0\"?>\n");
        }

        // node_output(document): children at depth 0
        let mut indent_flags = INDENT_INDENT;
        for child in &self.children {
            node_output(out, child, 0, &mut indent_flags);
        }

        if indent_flags & INDENT_NEWLINE != 0 {
            out.push('\n');
        }
    }

    /// `save_file(path)`: `false` if the file could not be written.
    pub fn save_file(&self, path: &str) -> bool {
        std::fs::write(path, self.save()).is_ok()
    }
}

fn read_file(path: &str) -> Result<String, String> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(match String::from_utf8(bytes) {
            Ok(s) => s,
            Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err("File was not found".to_owned()),
        Err(_) => Err("Error reading from file/stream".to_owned()),
    }
}

const WRAPPER: &str = "misterstation-document";

/// Parses `text` with roxmltree, accepting what pugixml's default
/// `load_string` accepts (several top-level elements, DOCTYPE, stray `&`),
/// and calls `f` with the node whose children are the document's
/// top-level nodes (the document root, or a synthetic wrapper element for
/// multi-root documents: use `.children()`, never `.parent()` or
/// `.tag_name()` on it).
///
/// The document is first parsed as is; the compatibility rewrites are only
/// tried when that fails, so well-formed files cost a single parse.
pub fn parse_with<R>(
    text: &str,
    f: impl FnOnce(roxmltree::Node<'_, '_>) -> R,
) -> Result<R, String> {
    let options = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..roxmltree::ParsingOptions::default()
    };

    let error = match roxmltree::Document::parse_with_options(text, options) {
        Ok(doc) => return Ok(f(doc.root())),
        Err(e) => e.to_string(),
    };

    // pugixml keeps unknown entities and lone '&' as text
    let escaped = escape_stray_ampersands(text);
    if let Cow::Owned(ref fixed) = escaped {
        if let Ok(doc) = roxmltree::Document::parse_with_options(fixed, options) {
            return Ok(f(doc.root()));
        }
    }

    // several top-level elements (es_settings.cfg)
    let wrapped = wrap_document(&escaped);
    match roxmltree::Document::parse_with_options(&wrapped, options) {
        Ok(doc) => {
            let wrapper = doc.root_element();
            Ok(f(wrapper))
        }
        Err(_) => Err(error),
    }
}

/// Puts everything after the XML declaration / DOCTYPE inside a wrapper
/// element.
fn wrap_document(text: &str) -> String {
    let mut prolog_end = 0;
    let body = text.trim_start_matches('\u{feff}');
    let offset = text.len() - body.len();
    if body.starts_with("<?xml") {
        if let Some(end) = body.find("?>") {
            prolog_end = offset + end + 2;
        }
    }
    let rest = &text[prolog_end..];
    if let Some(doctype) = rest.find("<!DOCTYPE") {
        if let Some(end) = rest[doctype..].find('>') {
            // DOCTYPE with an internal subset ends with "]>"
            let tail = &rest[doctype..];
            let end = match (tail.find('['), tail.find("]>")) {
                (Some(open), Some(close)) if open < end => close + 2,
                _ => end + 1,
            };
            prolog_end += doctype + end;
        }
    }
    let mut wrapped = String::with_capacity(text.len() + 2 * WRAPPER.len() + 5);
    wrapped.push_str(&text[..prolog_end]);
    wrapped.push('<');
    wrapped.push_str(WRAPPER);
    wrapped.push('>');
    wrapped.push_str(&text[prolog_end..]);
    wrapped.push_str("</");
    wrapped.push_str(WRAPPER);
    wrapped.push('>');
    wrapped
}

/// Escapes `&` that does not start `&amp;` `&lt;` `&gt;` `&quot;` `&apos;`
/// or a character reference, outside comments and CDATA sections.
fn escape_stray_ampersands(text: &str) -> Cow<'_, str> {
    fn is_reference(s: &[u8]) -> bool {
        let Some(end) = s.iter().take(16).position(|&c| c == b';') else {
            return false;
        };
        let name = &s[1..end];
        match name {
            b"amp" | b"lt" | b"gt" | b"quot" | b"apos" => true,
            [b'#', b'x', hex @ ..] => !hex.is_empty() && hex.iter().all(u8::is_ascii_hexdigit),
            [b'#', dec @ ..] => !dec.is_empty() && dec.iter().all(u8::is_ascii_digit),
            _ => false,
        }
    }

    let b = text.as_bytes();
    let mut out: Option<String> = None;
    let mut copied = 0;
    let mut i = 0;
    while i < b.len() {
        if b[i..].starts_with(b"<!--") {
            i = text[i..].find("-->").map_or(b.len(), |e| i + e + 3);
        } else if b[i..].starts_with(b"<![CDATA[") {
            i = text[i..].find("]]>").map_or(b.len(), |e| i + e + 3);
        } else if b[i] == b'&' && !is_reference(&b[i..]) {
            let o = out.get_or_insert_with(|| String::with_capacity(text.len() + 16));
            o.push_str(&text[copied..i]);
            o.push_str("&amp;");
            i += 1;
            copied = i;
        } else {
            i += 1;
        }
    }
    match out {
        Some(mut o) => {
            o.push_str(&text[copied..]);
            Cow::Owned(o)
        }
        None => Cow::Borrowed(text),
    }
}

const INDENT_NEWLINE: u8 = 1;
const INDENT_INDENT: u8 = 2;

/// `has_declaration`: a declaration before the first element.
fn has_declaration(children: &[Node]) -> bool {
    for child in children {
        match child {
            Node::Declaration(_) => return true,
            Node::Element(_) => return false,
            _ => {}
        }
    }
    false
}

/// The part of a pugixml string before its first NUL.
fn c_str(s: &str) -> &str {
    s.split('\0').next().unwrap_or("")
}

/// `text_output_escaped` with `ctx_special_pcdata` / `ctx_special_attr`.
fn text_output_escaped(out: &mut String, s: &str, attribute: bool) {
    let s = c_str(s);
    let bytes = s.as_bytes();
    let mut prev = 0;

    for (i, &c) in bytes.iter().enumerate() {
        let special = match c {
            b'&' | b'<' => true,
            b'>' => !attribute,
            b'"' => attribute,
            b'\t' | b'\n' | b'\r' => attribute,
            0..=31 => true,
            _ => false,
        };
        if !special {
            continue;
        }

        out.push_str(&s[prev..i]);
        prev = i + 1;
        match c {
            b'&' => out.push_str("&amp;"),
            b'<' => out.push_str("&lt;"),
            b'>' => out.push_str("&gt;"),
            b'"' => out.push_str("&quot;"),
            _ => {
                out.push_str("&#");
                out.push(char::from(b'0' + c / 10));
                out.push(char::from(b'0' + c % 10));
                out.push(';');
            }
        }
    }

    out.push_str(&s[prev..]);
}

/// `text_output_cdata`: `]]>` is split across two sections.
fn text_output_cdata(out: &mut String, s: &str) {
    let mut s = c_str(s);
    loop {
        out.push_str("<![CDATA[");
        let cut = s.find("]]>").map_or(s.len(), |p| p + 2);
        out.push_str(&s[..cut]);
        out.push_str("]]>");
        s = &s[cut..];
        if s.is_empty() {
            break;
        }
    }
}

/// `node_output_comment`: `--` and a trailing `-` get a space.
fn node_output_comment(out: &mut String, s: &str) {
    let s = c_str(s);
    out.push_str("<!--");
    let b = s.as_bytes();
    let mut prev = 0;
    for i in 0..b.len() {
        if b[i] == b'-' && (i + 1 == b.len() || b[i + 1] == b'-') {
            out.push_str(&s[prev..=i]);
            out.push(' ');
            prev = i + 1;
        }
    }
    out.push_str(&s[prev..]);
    out.push_str("-->");
}

/// `node_output_pi_value`: `?>` becomes `? >`.
fn node_output_pi_value(out: &mut String, s: &str) {
    out.push_str(&c_str(s).replace("?>", "? >"));
}

/// `node_output_attributes` (without `format_indent_attributes`).
fn node_output_attributes(out: &mut String, attributes: &[Attribute]) {
    for a in attributes {
        out.push(' ');
        out.push_str(c_str(&a.name));
        out.push_str("=\"");
        text_output_escaped(out, &a.value, true);
        out.push('"');
    }
}

/// `node_output_simple` for the non-element types.
fn node_output_simple(out: &mut String, node: &Node) {
    match node {
        Node::Pcdata(s) => text_output_escaped(out, s, false),
        Node::Cdata(s) => text_output_cdata(out, s),
        Node::Comment(s) => node_output_comment(out, s),
        Node::Pi { target, value } => {
            out.push_str("<?");
            out.push_str(c_str(target));
            if let Some(value) = value {
                out.push(' ');
                node_output_pi_value(out, value);
            }
            out.push_str("?>");
        }
        Node::Declaration(attributes) => {
            out.push_str("<?xml");
            node_output_attributes(out, attributes);
            out.push_str("?>");
        }
        Node::Doctype(value) => {
            out.push_str("<!DOCTYPE");
            if !value.is_empty() {
                out.push(' ');
                out.push_str(c_str(value));
            }
            out.push('>');
        }
        Node::Element(_) => unreachable!("elements are written by node_output"),
    }
}

fn push_indent(out: &mut String, depth: usize) {
    out.extend(std::iter::repeat_n('\t', depth));
}

/// `node_output`, recursive form of pugixml's iterative traversal with the
/// same `indent_flags` state machine.
fn node_output(out: &mut String, node: &Node, depth: usize, indent_flags: &mut u8) {
    if let Node::Pcdata(_) | Node::Cdata(_) = node {
        node_output_simple(out, node);
        *indent_flags = 0;
        return;
    }

    if *indent_flags & INDENT_NEWLINE != 0 {
        out.push('\n');
    }
    if *indent_flags & INDENT_INDENT != 0 {
        push_indent(out, depth);
    }

    let Node::Element(element) = node else {
        node_output_simple(out, node);
        *indent_flags = INDENT_NEWLINE | INDENT_INDENT;
        return;
    };

    *indent_flags = INDENT_NEWLINE | INDENT_INDENT;

    // node_output_start
    let name = c_str(&element.name);
    out.push('<');
    out.push_str(name);
    node_output_attributes(out, &element.attributes);

    if element.children.is_empty() {
        out.push_str(" />");
        return;
    }
    out.push('>');

    for child in &element.children {
        node_output(out, child, depth + 1, indent_flags);
    }

    // closing tag
    if *indent_flags & INDENT_NEWLINE != 0 {
        out.push('\n');
    }
    if *indent_flags & INDENT_INDENT != 0 {
        push_indent(out, depth);
    }
    out.push_str("</");
    out.push_str(name);
    out.push('>');
    *indent_flags = INDENT_NEWLINE | INDENT_INDENT;
}

/// `xml_attribute::set_value(int)` / `xml_text::set(int)`.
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

/// `as_bool()`: true when the first character is `1`, `t`, `T`, `y` or
/// `Y`.
pub fn as_bool(value: &str) -> bool {
    matches!(
        value.as_bytes().first(),
        Some(b'1' | b't' | b'T' | b'y' | b'Y')
    )
}

/// pugixml's `string_to_integer<unsigned>` for `as_int` / `as_uint`:
/// leading whitespace, sign, `0x` hex, saturating on overflow. Returns the
/// magnitude and whether it was negative.
fn string_to_integer(value: &str, minv_magnitude: u64, maxv: u64) -> (u64, bool) {
    let b = value.as_bytes();
    let at = |i: usize| b.get(i).copied().unwrap_or(0);
    let mut s = 0;

    while matches!(at(s), b' ' | b'\t' | b'\r' | b'\n') {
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

/// `as_int()`.
pub fn as_int(value: &str) -> i32 {
    let (magnitude, negative) = string_to_integer(value, 1 << 31, i32::MAX as u64);
    if negative {
        (-(magnitude as i64)) as i32
    } else {
        magnitude as i32
    }
}

/// `as_uint()`.
pub fn as_uint(value: &str) -> u32 {
    let (magnitude, negative) = string_to_integer(value, 0, u64::from(u32::MAX));
    if negative {
        0u32.wrapping_sub(magnitude as u32)
    } else {
        magnitude as u32
    }
}

/// `as_double()`: C `strtod`.
pub fn as_double(value: &str) -> f64 {
    let Ok(c) = CString::new(c_str(value)) else {
        return 0.0;
    };
    // SAFETY: `c` is NUL terminated; a null end pointer is allowed.
    unsafe { libc::strtod(c.as_ptr(), std::ptr::null_mut()) }
}

/// `as_float()`: C `strtod` narrowed to `float`.
pub fn as_float(value: &str) -> f32 {
    as_double(value) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    const DECL: &str = "<?xml version=\"1.0\"?>\n";

    #[test]
    fn empty_document() {
        assert_eq!(Document::new().save(), DECL);
    }

    #[test]
    fn settings_like_multi_root() {
        let mut doc = Document::new();
        doc.append_child("bool")
            .append_attribute("name", "A")
            .append_attribute("value", format_bool(true));
        doc.append_child("int")
            .append_attribute("name", "B")
            .append_attribute("value", format_int(-5));
        let map = doc.append_child("map");
        map.append_attribute("name", "M")
            .append_attribute("type", "int");
        map.append_child("int")
            .append_attribute("name", "x")
            .append_attribute("value", "1");
        doc.append_child("map")
            .append_attribute("name", "E")
            .append_attribute("type", "int");
        let expected = format!(
            "{DECL}<bool name=\"A\" value=\"true\" />\n<int name=\"B\" value=\"-5\" />\n\
             <map name=\"M\" type=\"int\">\n\t<int name=\"x\" value=\"1\" />\n</map>\n\
             <map name=\"E\" type=\"int\" />\n"
        );
        assert_eq!(doc.save(), expected);
        // round trip through the multi-root parser
        assert_eq!(Document::parse(&expected).unwrap(), doc);
    }

    #[test]
    fn gamelist_like() {
        let mut doc = Document::new();
        let root = doc.append_child("gameList");
        let game = root.append_child("game");
        game.append_child("name")
            .set_text("A <B> & \"C\" 'D'\ttab\nline");
        game.append_child("desc").set_text("");
        game.prepend_child("path").set_text("./a.zip");
        root.append_child("folder")
            .append_attribute("id", "<&\"'>\t\n\r\x01");
        assert_eq!(
            doc.save(),
            format!(
                "{DECL}<gameList>\n\t<game>\n\t\t<path>./a.zip</path>\n\
                 \t\t<name>A &lt;B&gt; &amp; \"C\" 'D'\ttab\nline</name>\n\t\t<desc></desc>\n\t</game>\n\
                 \t<folder id=\"&lt;&amp;&quot;'>&#09;&#10;&#13;&#01;\" />\n</gameList>\n"
            )
        );
    }

    #[test]
    fn mixed_content_and_other_nodes() {
        let mut doc = Document::new();
        doc.append_node(Node::Comment("a--b-".to_owned()));
        let root = doc.append_child("r");
        root.append_node(Node::Pcdata("t".to_owned()));
        root.append_child("e");
        root.append_node(Node::Cdata("x]]>y".to_owned()));
        root.append_node(Node::Pi {
            target: "pi".to_owned(),
            value: Some("v?>".to_owned()),
        });
        root.append_child("f").set_text("\x02");
        assert_eq!(
            doc.save(),
            format!(
                "{DECL}<!--a- -b- -->\n<r>t<e />\
                 <![CDATA[x]]]]><![CDATA[>y]]><?pi v? >?>\n\t<f>&#02;</f>\n</r>\n"
            )
        );

        let mut doc = Document::new();
        doc.append_node(Node::Declaration(vec![Attribute {
            name: "version".to_owned(),
            value: "1.0".to_owned(),
        }]));
        doc.append_node(Node::Doctype("html".to_owned()));
        doc.append_child("html");
        assert_eq!(
            doc.save(),
            "<?xml version=\"1.0\"?>\n<!DOCTYPE html>\n<html />\n"
        );
    }

    #[test]
    fn round_trip_keeps_unknown_nodes_drops_comments() {
        let input = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\r\n<!-- generated -->\r\n<gameList>\r\n  \
                     <provider><System>SNES</System></provider>\r\n  <game id=\"12\" source='x &amp; y'>\r\n    \
                     <path>./a.sfc</path>\r\n    <name>  spaced  </name>\r\n    <empty>   </empty>\r\n    \
                     <custom xmlns:n=\"urn:x\" n:attr=\"1\" b=\"2\"><n:k/></custom>\r\n  </game>\r\n</gameList>\r\n";
        let doc = Document::parse(input).unwrap();
        assert_eq!(
            doc.save(),
            format!(
                "{DECL}<gameList>\n\t<provider>\n\t\t<System>SNES</System>\n\t</provider>\n\
                 \t<game id=\"12\" source=\"x &amp; y\">\n\t\t<path>./a.sfc</path>\n\t\t<name>  spaced  </name>\n\
                 \t\t<empty />\n\t\t<custom xmlns:n=\"urn:x\" n:attr=\"1\" b=\"2\">\n\t\t\t<n:k />\n\t\t</custom>\n\
                 \t</game>\n</gameList>\n"
            )
        );
        let game = doc.child("gameList").unwrap().child("game").unwrap();
        assert_eq!(game.attribute("source"), Some("x & y"));
        assert_eq!(game.child_text("path"), "./a.sfc");
        assert_eq!(game.child_text("missing"), "");
    }

    #[test]
    fn lenient_parsing() {
        // pugixml keeps unknown entities and lone ampersands verbatim
        let doc = Document::parse("<a b=\"x&y\">&nbsp;R&D &amp; <![CDATA[&raw]]></a>").unwrap();
        let a = doc.child("a").unwrap();
        assert_eq!(a.attribute("b"), Some("x&y"));
        assert_eq!(a.text(), "&nbsp;R&D & &raw");
        // DOCTYPE
        let doc = Document::parse("<!DOCTYPE x><x>1</x>").unwrap();
        assert_eq!(doc.child("x").unwrap().text(), "1");
        // multi-root with declaration
        let doc = Document::parse("<?xml version=\"1.0\"?>\n<a/>\n<b/>").unwrap();
        assert_eq!(doc.children.len(), 2);
        // real errors are still errors
        assert!(Document::parse("<a><b></a>").is_err());
        assert!(
            Document::load_file("/nonexistent/misterstation.xml")
                .unwrap_err()
                .contains("not found")
        );

        let names = parse_with("<int name=\"a\"/><int name=\"b\"/>", |root| {
            root.children()
                .filter_map(|n| n.attribute("name"))
                .collect::<Vec<_>>()
                .join(",")
        });
        assert_eq!(names.unwrap(), "a,b");
    }

    #[test]
    fn tree_editing() {
        let mut root = Element::new("inputList");
        root.append_child("inputConfig")
            .append_attribute("deviceGUID", "1");
        root.append_child("inputConfig")
            .append_attribute("deviceGUID", "2");
        let i = root
            .find_child_by_attribute("inputConfig", "deviceGUID", "2")
            .unwrap();
        assert_eq!(i, 1);
        root.remove_child(i);
        assert_eq!(root.elements_named("inputConfig").count(), 1);
        root.child_mut("inputConfig")
            .unwrap()
            .set_attribute("deviceGUID", "3");
        assert_eq!(
            root.child("inputConfig").unwrap().attribute("deviceGUID"),
            Some("3")
        );
        let mut e = Element::new("e");
        e.set_text("a").set_text("b");
        assert_eq!(e.children.len(), 1);
        assert_eq!(e.text(), "b");
    }

    #[test]
    fn value_conversions() {
        assert_eq!(format_float(0.1), "0.100000001");
        assert_eq!(format_float(1.5), "1.5");
        assert_eq!(format_float(100.0), "100");
        assert_eq!(format_double(0.1), "0.10000000000000001");
        assert!(
            as_bool("true") && as_bool("1") && as_bool("Yes") && !as_bool("false") && !as_bool("")
        );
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
}
