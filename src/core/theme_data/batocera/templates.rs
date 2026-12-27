//! `<template>` and `<import>` (upstream 7f222d39, 9566ac96): pieces of a
//! theme written once and used in several places.
//!
//! ```xml
//! <template name="badge" type="image">
//!   <size>0.05 0.05</size>
//! </template>
//! <view name="detailed">
//!   <import template="badge" name="fav" extra="true"><path>./f.png</path></import>
//! </view>
//! ```
//!
//! An import becomes one element: of the template's `type` (`container`
//! without it), with the template's attributes overridden by the
//! import's, and the template's children followed by the import's. It is
//! built as a small document, parsed like the theme's own elements, then
//! dropped. The templates themselves are references into the parsed theme
//! files, which stay loaded only when they hold one.

use std::sync::Arc;

use super::super::ThemeData;
use super::MAX_ELEMENT_DEPTH;
use crate::core::utils::pugixml::{NodeId, XmlBuilder, XmlDocument, XmlNode, XmlNodeRef};

/// The most nodes the imports of one theme load may make (not in
/// Batocera): templates each importing the next one twice would multiply
/// without end.
pub const MAX_IMPORTED_NODES: usize = 100_000;

/// The deepest nesting inside an imported element: the elements it may
/// hold, and the text of their properties.
const MAX_IMPORT_DEPTH: usize = MAX_ELEMENT_DEPTH + 8;

impl ThemeData {
    /// `parseTemplates`: the templates of a theme file are known before its
    /// views are read, wherever they are in the file; the last one of a
    /// name wins.
    pub(super) fn parse_templates(&mut self, doc: &Arc<XmlDocument>, root: XmlNode<'_>) {
        for node in root.children_named("template") {
            if !self.parse_filter_attributes(node) {
                continue;
            }
            let name = node.attribute("name").map_or("", |a| a.value());
            if name.is_empty() {
                log::warn!("Template missing \"name\" attribute!");
                continue;
            }
            let Some(template) = XmlNodeRef::new(doc, node) else {
                continue;
            };
            let templates = &mut self.bext_mut().templates;
            match templates.iter_mut().find(|(n, _)| n == name) {
                Some(entry) => entry.1 = template,
                None => templates.push((name.to_owned(), template)),
            }
        }
    }

    /// The document whose only child is the element `import` stands for;
    /// `None` when it is filtered out or cannot be made (logged).
    pub(super) fn import_template(&mut self, import: XmlNode<'_>) -> Option<XmlDocument> {
        if !self.parse_filter_attributes(import) {
            return None;
        }
        let mut builder = XmlBuilder::new();
        self.build_import(&mut builder, XmlBuilder::ROOT, import, &mut Vec::new(), 0);
        self.bext_mut().imported_nodes += builder.len();
        (!builder.is_empty()).then(|| builder.finish())
    }

    /// `buildImport`: adds the imported element to `parent`.
    ///
    /// Batocera quirk: an import inside the children given to a template
    /// may not name that template.
    fn build_import(
        &mut self,
        builder: &mut XmlBuilder,
        parent: NodeId,
        import: XmlNode<'_>,
        stack: &mut Vec<String>,
        depth: usize,
    ) {
        let name = self.resolve_b(import.attribute("template").map_or("", |a| a.value()));
        let found = self.bext().templates.iter().find(|(n, _)| *n == name);
        let Some((_, template)) = found else {
            log::warn!("Unknown template \"{name}\"");
            return;
        };
        if stack.contains(&name) {
            log::warn!("Recursive import of template \"{name}\"");
            return;
        }
        let template = template.clone();
        let source = template.node();

        let mut attributes: Vec<(&str, &str)> = source
            .attributes()
            .map(|a| (a.name(), a.value()))
            .filter(|(n, _)| !matches!(*n, "name" | "type"))
            .collect();
        for attribute in import.attributes() {
            let (key, value) = (attribute.name(), attribute.value());
            if key == "template" {
                continue;
            }
            match attributes.iter_mut().find(|(n, _)| *n == key) {
                Some(entry) => entry.1 = value,
                None => attributes.push((key, value)),
            }
        }
        if !attributes.iter().any(|(n, _)| *n == "name") {
            attributes.push(("name", &name));
        }
        let r#type = source.attribute("type").map_or("container", |a| a.value());
        let element = builder.append_element(parent, r#type, &attributes);

        stack.push(name.clone());
        self.copy_children(builder, element, source, stack, depth + 1);
        self.copy_children(builder, element, import, stack, depth + 1);
        stack.pop();
    }

    /// `append_copy` of the children of `source`, then
    /// `expandNestedImports`.
    fn copy_children(
        &mut self,
        builder: &mut XmlBuilder,
        parent: NodeId,
        source: XmlNode<'_>,
        stack: &mut Vec<String>,
        depth: usize,
    ) {
        if depth > MAX_IMPORT_DEPTH {
            log::warn!(
                "Import of template \"{}\" nested too deep: cut",
                stack.first().map_or("", String::as_str)
            );
            return;
        }
        for node in source.children() {
            if self.bext().imported_nodes + builder.len() >= MAX_IMPORTED_NODES {
                log::warn!("Too many imported elements: the next ones are left out");
                return;
            }
            if node.name() == "import" {
                if self.parse_filter_attributes(node) {
                    self.build_import(builder, parent, node, stack, depth);
                }
            } else {
                let copy = builder.append_shallow(parent, node);
                self.copy_children(builder, copy, node, stack, depth + 1);
            }
        }
    }
}
