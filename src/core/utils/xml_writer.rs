//! XML document tree and writer producing exactly what pugixml's
//! `xml_document::save_file(path)` / `save(stream)` write with ES's
//! (default) options. Not an ES file: it is the modifiable `xml_document`
//! ES uses to *write* XML (`es_settings.cfg`, `es_input.cfg`,
//! `gamelist.xml`, ...). Documents are read with the pugixml parser port
//! ([`pugixml`](super::pugixml)) and copied into this tree, so
//! `load_file` + edits + `save_file` give the bytes ES gives.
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
//! [`Document::load_file`], [`Document::load_string`] and
//! [`Document::load_buffer`] are pugixml's, with its `parse_default`
//! options: the tree keeps elements, attributes (in source order, duplicates
//! included), PCDATA and CDATA, but not comments, processing instructions,
//! the declaration, the DOCTYPE or whitespace-only text; a failed load
//! keeps what was parsed before the error. So `load` + `save` produces the
//! same bytes as ES's `doc.load_file(...)` + `doc.save_file(...)`.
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

use super::pugixml::{XmlDocument, XmlNode, XmlNodeType, XmlParseResult, c_str};

pub use super::pugixml::{
    as_bool, as_double, as_float, as_int, as_uint, format_bool, format_double, format_float,
    format_int,
};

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
    #[cfg(test)]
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
    #[cfg(test)]
    pub fn child_mut(&mut self, name: &str) -> Option<&mut Element> {
        self.elements_mut().find(|e| e.name == name)
    }

    /// The child elements.
    pub fn elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(Node::as_element)
    }

    /// The child elements, mutable.
    #[cfg(test)]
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

    /// Copies an element of a parsed document.
    pub fn from_dom(node: XmlNode<'_>) -> Self {
        let mut element = Element::new(node.name());
        element.attributes = node.attributes().map(Attribute::from_dom).collect();
        element.children = node.children().map(Node::from_dom).collect();
        element
    }
}

impl Attribute {
    fn from_dom(a: super::pugixml::XmlAttribute<'_>) -> Self {
        Attribute {
            name: a.name().to_owned(),
            value: a.value().to_owned(),
        }
    }
}

impl Node {
    /// Copies a node of a parsed document.
    fn from_dom(node: XmlNode<'_>) -> Self {
        match node.node_type() {
            XmlNodeType::Pcdata => Node::Pcdata(node.value().to_owned()),
            XmlNodeType::Cdata => Node::Cdata(node.value().to_owned()),
            XmlNodeType::Comment => Node::Comment(node.value().to_owned()),
            XmlNodeType::Pi => Node::Pi {
                target: node.name().to_owned(),
                value: (!node.value().is_empty()).then(|| node.value().to_owned()),
            },
            XmlNodeType::Declaration => {
                Node::Declaration(node.attributes().map(Attribute::from_dom).collect())
            }
            XmlNodeType::Doctype => Node::Doctype(node.value().to_owned()),
            _ => Node::Element(Element::from_dom(node)),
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

    /// `load_file(path)`: replaces the document with the file's content,
    /// parsed with `parse_default`. On error the document keeps what was
    /// parsed before it, like pugixml.
    pub fn load_file(&mut self, path: &str) -> XmlParseResult {
        let mut dom = XmlDocument::new();
        let result = dom.load_file(path);
        *self = Self::from_dom(&dom);
        result
    }

    /// `load_string(contents)`: UTF-8, up to the first NUL.
    pub fn load_string(&mut self, contents: &str) -> XmlParseResult {
        let mut dom = XmlDocument::new();
        let result = dom.load_string(contents);
        *self = Self::from_dom(&dom);
        result
    }

    /// `load_buffer(contents, size)`: encoding auto-detected.
    pub fn load_buffer(&mut self, contents: &[u8]) -> XmlParseResult {
        let mut dom = XmlDocument::new();
        let result = dom.load_buffer(contents);
        *self = Self::from_dom(&dom);
        result
    }

    /// [`load_string`](Self::load_string) into a new document; the error
    /// is pugixml's description.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut doc = Self::new();
        let result = doc.load_string(text);
        if result.ok() {
            Ok(doc)
        } else {
            Err(result.description().to_owned())
        }
    }

    /// Copies a parsed document.
    pub fn from_dom(dom: &XmlDocument) -> Self {
        Self {
            children: dom.children().map(Node::from_dom).collect(),
        }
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
        // ES bug fixed: pugixml truncates the file in place; written
        // atomically so a power cut keeps the previous file.
        crate::core::utils::file_system_util::write_file_atomic(path, self.save().as_bytes())
            .is_ok()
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

/// Writes a document as it is built, element by element, giving the bytes
/// [`Document::save`] gives for the same document, without building it:
/// no tree, no string per name and value (`es_settings.cfg`), and parsed
/// nodes are written from the parsed document ([`Writer::dom_node`])
/// instead of being copied into a [`Document`] first (`gamelist.xml`).
/// The state machine is [`node_output`]'s, run as the nodes come; tests
/// check the two agree.
///
/// ```
/// use misterstation::core::utils::xml_writer::{Document, Writer};
///
/// let mut w = Writer::new();
/// w.start_element("gameList");
/// w.start_element("game").attribute("id", "1");
/// w.start_element("name").text("A & B");
/// w.end_element();
/// w.end_element();
/// w.end_element();
///
/// let mut doc = Document::new();
/// let game = doc.append_child("gameList").append_child("game");
/// game.append_attribute("id", "1").append_child("name").set_text("A & B");
/// assert_eq!(w.finish(), doc.save());
/// ```
#[derive(Debug)]
pub struct Writer {
    out: String,
    /// `node_output`'s indentation state.
    indent_flags: u8,
    /// The names of the open elements, one after the other in `names`:
    /// where each starts.
    open: Vec<usize>,
    names: String,
    /// The start tag of the innermost open element is not closed yet
    /// (`>` once it gets a child, ` />` if it gets none).
    start_open: bool,
}

impl Default for Writer {
    fn default() -> Self {
        Self::new()
    }
}

impl Writer {
    /// A document without declaration node: `save` writes
    /// `<?xml version="1.0"?>` first.
    pub fn new() -> Self {
        Self::with_capacity(4096)
    }

    /// [`new`](Self::new), with room for `capacity` bytes.
    pub fn with_capacity(capacity: usize) -> Self {
        let mut out = String::with_capacity(capacity);
        out.push_str("<?xml version=\"1.0\"?>\n");
        Self {
            out,
            indent_flags: INDENT_INDENT,
            open: Vec::new(),
            names: String::new(),
            start_open: false,
        }
    }

    /// Closes the start tag of the innermost element, which gets a child.
    fn child(&mut self) {
        if self.start_open {
            self.out.push('>');
            self.start_open = false;
        }
    }

    /// `append_child(name)`: opens an element in the innermost one (or at
    /// the top level); [`attribute`](Self::attribute) and children follow,
    /// [`end_element`](Self::end_element) closes it.
    pub fn start_element(&mut self, name: &str) -> &mut Self {
        self.child();
        if self.indent_flags & INDENT_NEWLINE != 0 {
            self.out.push('\n');
        }
        if self.indent_flags & INDENT_INDENT != 0 {
            push_indent(&mut self.out, self.open.len());
        }
        self.indent_flags = INDENT_NEWLINE | INDENT_INDENT;

        let name = c_str(name);
        self.out.push('<');
        self.out.push_str(name);
        self.open.push(self.names.len());
        self.names.push_str(name);
        self.start_open = true;
        self
    }

    /// `append_attribute(name).set_value(value)` on the element just
    /// opened (before its children).
    pub fn attribute(&mut self, name: &str, value: &str) -> &mut Self {
        debug_assert!(self.start_open, "attribute after a child");
        self.out.push(' ');
        self.out.push_str(c_str(name));
        self.out.push_str("=\"");
        text_output_escaped(&mut self.out, value, true);
        self.out.push('"');
        self
    }

    /// A text (pcdata) child of the innermost element: `text().set(value)`
    /// on an element without text.
    pub fn text(&mut self, value: &str) -> &mut Self {
        self.child();
        text_output_escaped(&mut self.out, value, false);
        self.indent_flags = 0;
        self
    }

    /// Closes the innermost element.
    pub fn end_element(&mut self) {
        let Some(start) = self.open.pop() else {
            return;
        };
        if self.start_open {
            self.out.push_str(" />");
            self.start_open = false;
            self.names.truncate(start);
            return;
        }
        if self.indent_flags & INDENT_NEWLINE != 0 {
            self.out.push('\n');
        }
        if self.indent_flags & INDENT_INDENT != 0 {
            push_indent(&mut self.out, self.open.len());
        }
        self.out.push_str("</");
        self.out.push_str(&self.names[start..]);
        self.out.push('>');
        self.names.truncate(start);
        self.indent_flags = INDENT_NEWLINE | INDENT_INDENT;
    }

    /// Appends a node built separately (and its children).
    pub fn node(&mut self, node: &Node) {
        self.child();
        node_output(&mut self.out, node, self.open.len(), &mut self.indent_flags);
    }

    /// Appends a node of a parsed document (and its children), as
    /// [`Document::from_dom`] would copy it.
    pub fn dom_node(&mut self, node: XmlNode<'_>) {
        match node.node_type() {
            XmlNodeType::Pcdata => {
                self.text(node.value());
            }
            XmlNodeType::Element => {
                self.start_element(node.name());
                for a in node.attributes() {
                    self.attribute(a.name(), a.value());
                }
                for child in node.children() {
                    self.dom_node(child);
                }
                self.end_element();
            }
            _ => self.node(&Node::from_dom(node)),
        }
    }

    /// The document (`save`): closes the elements still open.
    pub fn finish(mut self) -> String {
        while !self.open.is_empty() {
            self.end_element();
        }
        if self.indent_flags & INDENT_NEWLINE != 0 {
            self.out.push('\n');
        }
        self.out
    }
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
        // pugixml keeps unknown entities and lone ampersands verbatim, and
        // CDATA as CDATA
        let doc = Document::parse("<a b=\"x&y\">&nbsp;R&D &amp; <![CDATA[&raw]]></a>").unwrap();
        let a = doc.child("a").unwrap();
        assert_eq!(a.attribute("b"), Some("x&y"));
        assert_eq!(a.text(), "&nbsp;R&D & ");
        assert_eq!(
            doc.save(),
            format!("{DECL}<a b=\"x&amp;y\">&amp;nbsp;R&amp;D &amp; <![CDATA[&raw]]></a>\n")
        );
        // DOCTYPE, control characters, text outside the root, ]]> in text
        let doc = Document::parse("<!DOCTYPE x>junk<x>1&#1;]]>\u{1b}</x>junk").unwrap();
        assert_eq!(doc.save(), format!("{DECL}<x>1&#01;]]&gt;&#27;</x>\n"));
        // multi-root with declaration
        let doc = Document::parse("<?xml version=\"1.0\"?>\n<a/>\n<b/>").unwrap();
        assert_eq!(doc.children.len(), 2);
        // errors: pugixml's descriptions; a document without element fails
        assert_eq!(
            Document::parse("<a><b></a>").unwrap_err(),
            "Start-end tags mismatch"
        );
        assert_eq!(
            Document::parse("<!-- c -->").unwrap_err(),
            "No document element found"
        );
        let mut doc = Document::new();
        let result = doc.load_file("/nonexistent/misterstation.xml");
        assert_eq!(result.description(), "File was not found");
        // a failed load keeps the partial tree
        let result = doc.load_string("<inputList><inputConfig type=\"k\"/><x");
        assert!(!result.ok());
        assert_eq!(
            doc.save(),
            format!("{DECL}<inputList>\n\t<inputConfig type=\"k\" />\n\t<x />\n</inputList>\n")
        );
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

    /// Writes `element` (built as a tree) through the streaming writer.
    fn write_element(w: &mut Writer, element: &Element) {
        w.start_element(&element.name);
        for a in &element.attributes {
            w.attribute(&a.name, &a.value);
        }
        for child in &element.children {
            match child {
                Node::Element(e) => write_element(w, e),
                Node::Pcdata(s) => {
                    w.text(s);
                }
                other => w.node(other),
            }
        }
        w.end_element();
    }

    /// The documents of the writer tests: settings-like, gamelist-like,
    /// empty texts, mixed content, escapes, NULs, other node types.
    fn sample_documents() -> Vec<Document> {
        let mut docs = vec![Document::new()];
        let mut doc = Document::new();
        for (kind, name, value) in [
            ("bool", "A", "true"),
            ("int", "B", "-5"),
            ("string", "C", "a\"<&>\t\n'"),
        ] {
            doc.append_child(kind)
                .append_attribute("name", name)
                .append_attribute("value", value);
        }
        let map = doc.append_child("map");
        map.append_attribute("name", "M")
            .append_attribute("type", "int");
        map.append_child("int")
            .append_attribute("name", "x")
            .append_attribute("value", "1");
        doc.append_child("map").append_attribute("name", "E");
        docs.push(doc);

        let mut doc = Document::new();
        let list = doc.append_child("gameList");
        for i in 0..3 {
            let game = list.append_child("game");
            game.append_attribute("id", i.to_string());
            game.append_child("path").set_text(format!("./g{i}.nes"));
            game.append_child("name").set_text("Mario & Luigi <3>\r\n");
            game.append_child("desc").set_text("");
            game.append_child("empty");
            game.append_child("nul\0name").set_text("a\0b");
        }
        list.append_node(Node::Cdata("x]]>y".into()));
        list.append_node(Node::Pcdata("mixed".into()));
        list.append_child("after")
            .append_node(Node::Comment("a--b-".into()));
        let deep = list
            .append_child("deep")
            .append_child("er")
            .append_child("est");
        deep.append_node(Node::Pi {
            target: "pi".into(),
            value: Some("v?>".into()),
        });
        deep.append_node(Node::Pcdata("t".into()));
        deep.append_child("x");
        doc.append_child("second").set_text("2");
        docs.push(doc);
        docs
    }

    #[test]
    fn writer_matches_document_save() {
        for doc in sample_documents() {
            let mut w = Writer::new();
            for node in &doc.children {
                match node {
                    Node::Element(e) => write_element(&mut w, e),
                    other => w.node(other),
                }
            }
            assert_eq!(w.finish(), doc.save());

            // whole elements appended as nodes
            let mut w = Writer::with_capacity(0);
            for node in &doc.children {
                w.node(node);
            }
            assert_eq!(w.finish(), doc.save());
        }
        // elements left open are closed
        let mut w = Writer::new();
        w.start_element("a").start_element("b").text("t");
        let mut doc = Document::new();
        doc.append_child("a").append_child("b").set_text("t");
        assert_eq!(w.finish(), doc.save());
    }

    #[test]
    fn writer_copies_parsed_documents() {
        let mut texts: Vec<String> = sample_documents().iter().map(Document::save).collect();
        texts.push(
            "<gameList a='1'>\n<game><path>./a</path><name>A &amp; B</name><x/>\
             <![CDATA[c]]>t<y></y></game>\n<!-- c --><folder/></gameList><other>o</other>"
                .to_owned(),
        );
        for text in texts {
            let mut dom = XmlDocument::new();
            dom.load_string(&text);
            let mut w = Writer::new();
            for node in dom.children() {
                w.dom_node(node);
            }
            assert_eq!(w.finish(), Document::from_dom(&dom).save(), "{text}");
        }
    }
}
