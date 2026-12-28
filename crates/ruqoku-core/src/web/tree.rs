//! The tree html5ever builds from a page, as a flat list of nodes. Reader
//! mode walks it into its own tree; ammonia keeps its own parser's tree
//! private, so this is the smallest sink that gives the parser what it
//! asks for.

use std::borrow::Cow;
use std::cell::{Ref, RefCell};

use html5ever::interface::{ElementFlags, NodeOrText, QuirksMode, TreeSink};
use html5ever::tendril::{StrTendril, TendrilSink};
use html5ever::{Attribute, QualName};

pub(super) enum Kind {
    /// The document, a template's contents, a comment or a doctype: read
    /// for what is under it, if anything, and never kept.
    Other,
    Element {
        name: QualName,
        attrs: Vec<Attribute>,
        template: Option<usize>,
    },
    Text(String),
}

pub(super) struct Node {
    pub kind: Kind,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
}

/// Parses `html` as a whole document. Node 0 is the document.
pub(super) fn parse(html: &str) -> Vec<Node> {
    let sink = Sink { nodes: RefCell::new(vec![Node { kind: Kind::Other, parent: None, children: Vec::new() }]) };
    html5ever::parse_document(sink, Default::default()).one(html)
}

struct Sink {
    nodes: RefCell<Vec<Node>>,
}

pub(super) fn text(nodes: &[Node], root: usize) -> String {
    let mut out = String::new();
    let mut stack = vec![root];
    while let Some(i) = stack.pop() {
        match &nodes[i].kind {
            Kind::Text(t) => out.push_str(t),
            Kind::Element { name, .. } if &*name.local == "br" => out.push('\n'),
            _ => stack.extend(nodes[i].children.iter().rev()),
        }
    }
    out
}

impl Sink {
    fn push(&self, kind: Kind) -> usize {
        let mut nodes = self.nodes.borrow_mut();
        nodes.push(Node { kind, parent: None, children: Vec::new() });
        nodes.len() - 1
    }

    fn detach(nodes: &mut [Node], child: usize) {
        if let Some(p) = nodes[child].parent.take() {
            nodes[p].children.retain(|&c| c != child);
        }
    }

    /// Puts `child` under `parent` at `at`, joining text to text just
    /// before it as a browser does.
    fn insert(&self, parent: usize, at: Option<usize>, child: NodeOrText<usize>) {
        let mut nodes = self.nodes.borrow_mut();
        let child = match child {
            NodeOrText::AppendText(t) => {
                let at = at.unwrap_or(nodes[parent].children.len());
                if let Some(&prev) = at.checked_sub(1).and_then(|i| nodes[parent].children.get(i))
                    && let Kind::Text(s) = &mut nodes[prev].kind
                {
                    s.push_str(&t);
                    return;
                }
                nodes.push(Node { kind: Kind::Text(t.to_string()), parent: None, children: Vec::new() });
                nodes.len() - 1
            }
            NodeOrText::AppendNode(n) => {
                Self::detach(&mut nodes, n);
                n
            }
        };
        let at = at.unwrap_or(nodes[parent].children.len()).min(nodes[parent].children.len());
        nodes[parent].children.insert(at, child);
        nodes[child].parent = Some(parent);
    }
}

impl TreeSink for Sink {
    type Handle = usize;
    type Output = Vec<Node>;
    type ElemName<'a> = Ref<'a, QualName>;

    fn finish(self) -> Vec<Node> {
        self.nodes.into_inner()
    }

    fn parse_error(&self, _msg: Cow<'static, str>) {}

    fn get_document(&self) -> usize {
        0
    }

    fn elem_name(&self, target: &usize) -> Self::ElemName<'_> {
        Ref::map(self.nodes.borrow(), |nodes| match &nodes[*target].kind {
            Kind::Element { name, .. } => name,
            _ => unreachable!("html5ever requested a name for a non-element"),
        })
    }

    fn create_element(&self, name: QualName, attrs: Vec<Attribute>, flags: ElementFlags) -> usize {
        let template = flags.template.then(|| self.push(Kind::Other));
        self.push(Kind::Element { name, attrs, template })
    }

    fn create_comment(&self, _text: StrTendril) -> usize {
        self.push(Kind::Other)
    }

    fn create_pi(&self, _target: StrTendril, _data: StrTendril) -> usize {
        self.push(Kind::Other)
    }

    fn append(&self, parent: &usize, child: NodeOrText<usize>) {
        self.insert(*parent, None, child);
    }

    fn append_based_on_parent_node(&self, element: &usize, prev_element: &usize, child: NodeOrText<usize>) {
        if self.nodes.borrow()[*element].parent.is_some() {
            self.append_before_sibling(element, child);
        } else {
            self.append(prev_element, child);
        }
    }

    fn append_doctype_to_document(&self, _name: StrTendril, _public_id: StrTendril, _system_id: StrTendril) {}

    fn get_template_contents(&self, target: &usize) -> usize {
        match &self.nodes.borrow()[*target].kind {
            Kind::Element { template: Some(t), .. } => *t,
            _ => *target,
        }
    }

    fn same_node(&self, x: &usize, y: &usize) -> bool {
        x == y
    }

    fn set_quirks_mode(&self, _mode: QuirksMode) {}

    fn append_before_sibling(&self, sibling: &usize, new_node: NodeOrText<usize>) {
        let Some(parent) = self.nodes.borrow()[*sibling].parent else { return };
        // A node moved from just before its sibling shifts it left.
        if let NodeOrText::AppendNode(n) = &new_node {
            Self::detach(&mut self.nodes.borrow_mut(), *n);
        }
        let at = self.nodes.borrow()[parent].children.iter().position(|c| c == sibling);
        self.insert(parent, at, new_node);
    }

    fn add_attrs_if_missing(&self, target: &usize, attrs: Vec<Attribute>) {
        if let Kind::Element { attrs: have, .. } = &mut self.nodes.borrow_mut()[*target].kind {
            for a in attrs {
                if !have.iter().any(|h| h.name == a.name) {
                    have.push(a);
                }
            }
        }
    }

    fn remove_from_parent(&self, target: &usize) {
        Self::detach(&mut self.nodes.borrow_mut(), *target);
    }

    fn reparent_children(&self, node: &usize, new_parent: &usize) {
        let mut nodes = self.nodes.borrow_mut();
        let moved = std::mem::take(&mut nodes[*node].children);
        for &c in &moved {
            nodes[c].parent = Some(*new_parent);
        }
        nodes[*new_parent].children.extend(moved);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(nodes: &[Node], i: usize, out: &mut String) {
        match &nodes[i].kind {
            Kind::Element { name, .. } => {
                out.push_str(&format!("<{}>", name.local));
                for &c in &nodes[i].children {
                    shape(nodes, c, out);
                }
                out.push_str(&format!("</{}>", name.local));
            }
            Kind::Text(t) => out.push_str(t),
            Kind::Other => {
                for &c in &nodes[i].children {
                    shape(nodes, c, out);
                }
            }
        }
    }

    fn tree(html: &str) -> String {
        let nodes = parse(html);
        for (i, n) in nodes.iter().enumerate() {
            for &c in &n.children {
                assert_eq!(nodes[c].parent, Some(i), "a child's parent is the node it is under");
            }
        }
        let mut out = String::new();
        shape(&nodes, 0, &mut out);
        out
    }

    #[test]
    fn builds_the_tree_a_browser_would() {
        assert_eq!(tree("<p>一<p>二"), "<html><head></head><body><p>一</p><p>二</p></body></html>");
        // Misnested formatting goes through the adoption agency.
        assert_eq!(tree("<b>太<i>字</b>斜</i>"), "<html><head></head><body><b>太<i>字</i></b><i>斜</i></body></html>");
        // Text inside a table is fostered out before it, joined to the text
        // already there.
        assert_eq!(
            tree("前<table>後<tr><td>セル</td></tr></table>"),
            "<html><head></head><body>前後<table><tbody><tr><td>セル</td></tr></tbody></table></body></html>"
        );
        // A template's contents are kept apart from the page.
        assert_eq!(
            tree("<template><p>隠</p></template>本"),
            "<html><head><template></template></head><body>本</body></html>"
        );
    }
}
