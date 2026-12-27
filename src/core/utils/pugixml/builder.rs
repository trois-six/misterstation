//! Building a document from pieces of others (`append_child`,
//! `append_copy` of an `xml_document`), for the elements a theme imports.

use std::sync::Arc;

use super::{AttrData, NONE, NodeData, Str, XmlDocument, XmlNode, XmlNodeType};

/// A node of a shared document, which lives as long as the reference.
#[derive(Debug, Clone)]
pub struct XmlNodeRef {
    doc: Arc<XmlDocument>,
    id: u32,
}

impl XmlNodeRef {
    /// `None` when `node` is not a node of `doc`.
    #[must_use]
    pub fn new(doc: &Arc<XmlDocument>, node: XmlNode<'_>) -> Option<Self> {
        std::ptr::eq(Arc::as_ptr(doc), node.doc).then(|| Self {
            doc: Arc::clone(doc),
            id: node.id,
        })
    }

    #[must_use]
    pub fn node(&self) -> XmlNode<'_> {
        XmlNode {
            doc: &self.doc,
            id: self.id,
        }
    }
}

/// A node of the document being built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NodeId(u32);

/// Builds an [`XmlDocument`] node by node, each one after its siblings.
#[derive(Debug, Default)]
pub struct XmlBuilder {
    doc: XmlDocument,
    /// The last child of each node ([`NONE`]: no child).
    last_child: Vec<u32>,
}

impl XmlBuilder {
    /// The document node.
    pub const ROOT: NodeId = NodeId(0);

    #[must_use]
    pub fn new() -> Self {
        Self {
            doc: XmlDocument::new(),
            last_child: vec![NONE],
        }
    }

    /// The nodes added so far.
    #[must_use]
    pub fn len(&self) -> usize {
        self.last_child.len() - 1
    }

    /// Whether no node was added.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// `parent.append_child(name)` with its attributes.
    pub fn append_element(
        &mut self,
        parent: NodeId,
        name: &str,
        attributes: &[(&str, &str)],
    ) -> NodeId {
        let mut data = NodeData::new(XmlNodeType::Element, parent.0);
        data.name = self.string(name);
        self.push(data, attributes.iter().copied())
    }

    /// `parent.append_copy(node)`, without the children of `node`.
    pub fn append_shallow(&mut self, parent: NodeId, node: XmlNode<'_>) -> NodeId {
        let mut data = NodeData::new(node.node_type(), parent.0);
        data.name = self.string(node.name());
        data.value = self.string(node.value());
        self.push(data, node.attributes().map(|a| (a.name(), a.value())))
    }

    #[must_use]
    pub fn finish(self) -> XmlDocument {
        self.doc
    }

    fn push<'s>(
        &mut self,
        mut data: NodeData,
        attributes: impl Iterator<Item = (&'s str, &'s str)>,
    ) -> NodeId {
        data.first_attr = offset(self.doc.attrs.len());
        for (name, value) in attributes {
            let attribute = AttrData {
                name: self.string(name),
                value: self.string(value),
            };
            self.doc.attrs.push(attribute);
        }
        data.attr_count = offset(self.doc.attrs.len()) - data.first_attr;

        let id = offset(self.doc.nodes.len());
        let parent = data.parent as usize;
        match self.last_child[parent] {
            NONE => self.doc.nodes[parent].first_child = id,
            last => self.doc.nodes[last as usize].next_sibling = id,
        }
        self.last_child[parent] = id;
        self.doc.nodes.push(data);
        self.last_child.push(NONE);
        NodeId(id)
    }

    /// `text` in the string table; an empty one is pugixml's null string.
    fn string(&mut self, text: &str) -> Str {
        if text.is_empty() {
            return Str::NULL;
        }
        let start = offset(self.doc.strings.len());
        self.doc.strings.push_str(text);
        Str {
            start,
            len: offset(text.len()),
        }
    }
}

/// A place in the document's tables (pugixml documents are below 4 GiB).
fn offset(len: usize) -> u32 {
    u32::try_from(len).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_built_document_reads_like_a_parsed_one() {
        let mut source = XmlDocument::new();
        assert!(source.load_string("<a x='1'>text</a>").ok());
        let a = source.child("a").unwrap();

        let mut builder = XmlBuilder::new();
        assert!(builder.is_empty());
        let root = builder.append_element(XmlBuilder::ROOT, "root", &[("k", "v"), ("e", "")]);
        for _ in 0..2 {
            let copy = builder.append_shallow(root, a);
            for child in a.children() {
                builder.append_shallow(copy, child);
            }
        }
        let count = builder.len();
        let doc = builder.finish();
        assert_eq!(count, doc.nodes.len() - 1);

        let root = doc.child("root").unwrap();
        assert_eq!(root.attribute("k").unwrap().value(), "v");
        assert_eq!(root.attribute("e").unwrap().value(), "");
        let texts: Vec<_> = root
            .children_named("a")
            .map(|n| (n.attribute("x").unwrap().value(), n.text().get()))
            .collect();
        assert_eq!(texts, [("1", "text"), ("1", "text")]);
        assert_eq!(root.children().count(), 2);
    }

    #[test]
    fn a_reference_is_only_made_to_a_node_of_the_document() {
        let mut doc = XmlDocument::new();
        assert!(doc.load_string("<a><b/></a>").ok());
        let doc = Arc::new(doc);
        let b = doc.child("a").unwrap().child("b").unwrap();
        assert_eq!(XmlNodeRef::new(&doc, b).unwrap().node().name(), "b");
        let other = Arc::new(XmlDocument::clone(&doc));
        assert!(XmlNodeRef::new(&other, b).is_none());
    }
}
