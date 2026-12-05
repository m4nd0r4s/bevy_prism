//! The Code view's data (session G6, proposal §4.4 "Show code"): the generated WESL of the last
//! good compile, with the lines of the selected nodes marked through the source map. A node that
//! the compiler merged into another one (common subexpressions: same op, same inputs) marks the
//! representative's lines (prism-c9z.35), so every node of a merged group lights the same lines.

use std::collections::{BTreeMap, BTreeSet};

use prism_nodes::{Graph, Wire};

use super::editor::Session;

/// One line of the generated module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeLine {
    /// The text.
    pub text: String,
    /// The nodes that wrote it (the statement's owner first, then the nodes inlined into it).
    pub nodes: Vec<String>,
    /// A selected node (or one merged with it) wrote this line.
    pub highlighted: bool,
}

/// The module and what is selected.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CodeView {
    /// The lines.
    pub lines: Vec<CodeLine>,
    /// The graph has errors now: this is the last version that compiled.
    pub stale: bool,
    /// The selected nodes and the nodes merged into them.
    pub marked: BTreeSet<String>,
}

impl CodeView {
    /// The first highlighted line (0-based), to scroll to.
    pub fn first_highlight(&self) -> Option<usize> {
        self.lines.iter().position(|l| l.highlighted)
    }
}

/// The classes of nodes the compiler merges: same op, same inputs (constants by value, wires by
/// the class of what they read). Returns the class of every node.
pub fn merge_classes(graph: &Graph) -> BTreeMap<String, usize> {
    fn class_of(
        graph: &Graph,
        id: &str,
        keys: &mut BTreeMap<String, usize>,
        memo: &mut BTreeMap<String, usize>,
        depth: usize,
    ) -> usize {
        if let Some(c) = memo.get(id) {
            return *c;
        }
        let Some(n) = graph.node(id) else {
            return usize::MAX;
        };
        // A cycle or a very deep chain is reported by the compiler; never recurse forever here.
        if depth > 512 {
            return usize::MAX;
        }
        let mut ports: Vec<String> = n
            .inputs
            .0
            .iter()
            .map(|p| match &p.wire {
                Wire::Const(l) => format!("{}=c{}", p.name, l.ron()),
                Wire::From(src, port) => format!(
                    "{}=n{}:{}",
                    p.name,
                    class_of(graph, src, keys, memo, depth + 1),
                    port.as_deref().unwrap_or("")
                ),
            })
            .collect();
        ports.sort();
        let key = format!("{:?}|{}", n.op, ports.join(","));
        let next = keys.len();
        let c = *keys.entry(key).or_insert(next);
        memo.insert(id.to_string(), c);
        c
    }
    let mut keys = BTreeMap::new();
    let mut memo = BTreeMap::new();
    for n in &graph.nodes {
        class_of(graph, &n.id, &mut keys, &mut memo, 0);
    }
    memo
}

/// The nodes the compiler merges with `node` (itself included): the ones that share its lines.
pub fn merged_with(graph: &Graph, node: &str) -> Vec<String> {
    let classes = merge_classes(graph);
    let Some(c) = classes.get(node) else {
        return vec![node.to_string()];
    };
    classes
        .iter()
        .filter(|(_, k)| *k == c)
        .map(|(id, _)| id.clone())
        .collect()
}

/// The Code view of `s` for the nodes in `focus` (default: its selection).
pub fn code_view(s: &Session, focus: Option<&BTreeSet<String>>) -> CodeView {
    let Some(good) = &s.good else {
        return CodeView::default();
    };
    let focus = focus.unwrap_or(&s.selection.nodes);
    let mut marked: BTreeSet<String> = BTreeSet::new();
    if !focus.is_empty() {
        let classes = merge_classes(&s.graph);
        let wanted: BTreeSet<usize> = focus
            .iter()
            .filter_map(|n| classes.get(n).copied())
            .collect();
        for (id, c) in &classes {
            if wanted.contains(c) {
                marked.insert(id.clone());
            }
        }
        marked.extend(focus.iter().cloned());
    }
    let lines = good
        .wesl
        .lines()
        .enumerate()
        .map(|(i, text)| {
            let nodes: Vec<String> = good
                .source_map
                .lines
                .get(i)
                .map(|spans| spans.iter().map(|sp| sp.node.clone()).collect())
                .unwrap_or_default();
            let highlighted = nodes.iter().any(|n| marked.contains(n));
            CodeLine {
                text: text.to_string(),
                nodes,
                highlighted,
            }
        })
        .collect();
    CodeView {
        lines,
        stale: !s.ok,
        marked,
    }
}
