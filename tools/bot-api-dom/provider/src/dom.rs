//! Tag-only DOM adapter. HTML5 tokenization and tree construction stay in html5ever.
use ego_tree::{NodeMut, NodeRef, Tree};
use html5ever::{tendril::TendrilSink, Attribute};
use markup5ever_rcdom::{Handle, NodeData, RcDom};
use std::ops::Deref;

pub mod node {
    use super::Attribute;

    #[derive(Debug)]
    pub struct Element {
        pub(super) tag: String,
        pub(super) attrs: Vec<Attribute>,
    }
    impl Element {
        pub fn name(&self) -> &str {
            &self.tag
        }
        pub fn attr(&self, name: &str) -> Option<&str> {
            self.attrs
                .iter()
                .find(|a| a.name.ns.is_empty() && a.name.local.as_ref() == name)
                .map(|a| a.value.as_ref())
        }
    }

    #[derive(Debug)]
    pub struct Text {
        pub text: String,
    }
    impl std::ops::Deref for Text {
        type Target = str;
        fn deref(&self) -> &str {
            &self.text
        }
    }
}

use node::{Element, Text};

#[derive(Debug)]
pub enum Node {
    Document,
    Element(Element),
    Text(Text),
    Other,
}
impl Node {
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }
}

#[derive(Debug)]
pub struct Html(Tree<Node>);
impl Html {
    pub fn parse_document(input: &str) -> Self {
        let dom = html5ever::parse_document(RcDom::default(), Default::default()).one(input);
        let mut tree = Tree::new(Node::Document);
        append_children(&dom.document, &mut tree.root_mut());
        Self(tree)
    }
    pub fn select<'a, 's>(
        &'a self,
        selector: &'s Selector,
    ) -> impl Iterator<Item = ElementRef<'a>> + 's
    where
        'a: 's,
    {
        self.0
            .root()
            .descendants()
            .filter_map(ElementRef::wrap)
            .filter(move |e| selector.matches(e))
    }
}

fn append_children(handle: &Handle, dest: &mut NodeMut<'_, Node>) {
    append_children_depth(handle, dest, 0);
}

fn append_children_depth(handle: &Handle, dest: &mut NodeMut<'_, Node>, depth: usize) {
    // Bounded recursion: crafted deeply-nested HTML truncates
    // instead of overflowing the stack (I1).
    if depth >= 256 {
        return;
    }
    // Text nodes separated only by non-element nodes (comments, PIs,
    // doctype) are one logical text run: HTML comments do not change
    // textContent, so they must not split words for downstream parsers.
    // Other nodes carry no text and no consumer distinguishes them, so
    // they are not materialized in this tree at all.
    let mut last_was_text = false;
    for child in handle.children.borrow().iter() {
        match &child.data {
            NodeData::Element { name, attrs, .. } => {
                let node = Node::Element(Element {
                    tag: name.local.to_string(),
                    attrs: attrs.borrow().clone(),
                });
                let mut dest_child = dest.append(node);
                append_children_depth(child, &mut dest_child, depth + 1);
                last_was_text = false;
            }
            NodeData::Text { contents } => {
                if last_was_text {
                    if let Some(mut prev) = dest.last_child() {
                        if let Node::Text(text) = prev.value() {
                            text.text.push_str(&contents.borrow());
                        }
                    }
                } else {
                    dest.append(Node::Text(Text {
                        text: contents.borrow().to_string(),
                    }));
                }
                last_was_text = true;
            }
            _ => {}
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ElementRef<'a>(NodeRef<'a, Node>);
impl<'a> ElementRef<'a> {
    pub(crate) fn wrap(node: NodeRef<'a, Node>) -> Option<Self> {
        matches!(node.value(), Node::Element(_)).then_some(Self(node))
    }
    fn element(&self) -> &'a Element {
        let Node::Element(element) = self.0.value() else {
            unreachable!()
        };
        element
    }
    pub fn select<'s>(&self, selector: &'s Selector) -> impl Iterator<Item = ElementRef<'a>> + 's
    where
        'a: 's,
    {
        self.0
            .descendants()
            .skip(1)
            .filter_map(Self::wrap)
            .filter(move |e| selector.matches(e))
    }
}
impl<'a> Deref for ElementRef<'a> {
    type Target = NodeRef<'a, Node>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// Supports only the comma-separated tag names used by this extractor.
pub struct Selector(Vec<String>);
impl Selector {
    pub fn parse(input: &str) -> Result<Self, &'static str> {
        input
            .split(',')
            .map(str::trim)
            .map(|name| {
                if !name.is_empty()
                    && name
                        .bytes()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
                {
                    Ok(name.to_owned())
                } else {
                    Err("invalid tag selector")
                }
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Self)
    }
    pub fn matches(&self, element: &ElementRef<'_>) -> bool {
        self.0.iter().any(|tag| tag == element.element().name())
    }
}
