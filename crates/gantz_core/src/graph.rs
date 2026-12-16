//! Provides [`visit()`] and [`register()`] fns for generic gantz graphs.

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::{
    Edge,
    node::{self, Node},
    visit,
};
use petgraph::visit::{
    Data, EdgeRef, IntoEdgesDirected, IntoNeighborsDirected, IntoNodeReferences, NodeIndexable,
    NodeRef, Topo, Visitable,
};
use steel::steel_vm::engine::Engine;

/// Visit nodes in [`Topo`] order, then nodes on or downstream of cycles in
/// index order. Indices may be sparse on a filtered graph.
fn cycle_tolerant_topo_order<G>(g: G) -> Vec<G::NodeRef>
where
    G: IntoNodeReferences + IntoNeighborsDirected + NodeIndexable + Visitable,
{
    let mut remaining: HashMap<_, _> = g
        .node_references()
        .map(|node| (g.to_index(node.id()), node))
        .collect();
    let mut order: Vec<G::NodeRef> = Vec::with_capacity(remaining.len());
    let mut topo = Topo::new(g);
    while let Some(n) = topo.next(g) {
        order.extend(remaining.remove(&g.to_index(n)));
    }
    let topo_len = order.len();
    order.extend(remaining.into_values());
    order[topo_len..].sort_unstable_by_key(|node| g.to_index(node.id()));
    order
}

/// Visit all nodes in the graph in toposort order, and all nested nodes in
/// depth-first order. Tolerates cycles. See `cycle_tolerant_topo_order`.
/// Order is irrelevant to the visitors, which key by path and id.
pub fn visit<'a, G>(
    get_node: node::GetNode<'a>,
    g: G,
    path: &[node::Id],
    visitor: &mut dyn node::Visitor,
) where
    G: Data<EdgeWeight = Edge> + IntoEdgesDirected + IntoNodeReferences + NodeIndexable + Visitable,
    G::NodeWeight: Node,
{
    let mut path = path.to_vec();
    for nref in cycle_tolerant_topo_order(g) {
        let n = nref.id();
        path.push(g.to_index(n));
        let inputs: Vec<_> = g
            .edges_directed(n, petgraph::Direction::Incoming)
            .map(|e_ref| (g.to_index(e_ref.source()), e_ref.weight().clone()))
            .collect();
        let ctx = visit::Ctx::new(get_node, &path, &inputs);
        node::visit(ctx, nref.weight(), visitor);
        path.pop();
    }
}

/// Visit all nodes in the graph with a [`visit::TypedVisitor`].
pub fn visit_typed<'a, G, V>(get_node: node::GetNode<'a>, g: G, path: &[node::Id], visitor: &mut V)
where
    G: Data<EdgeWeight = Edge> + IntoEdgesDirected + IntoNodeReferences + NodeIndexable + Visitable,
    G::NodeWeight: Node,
    V: visit::TypedVisitor<G::NodeWeight>,
{
    visit(
        get_node,
        g,
        path,
        &mut visit::Typed::<&mut V, G::NodeWeight>::new(visitor),
    );
}

/// Register the given graph of nodes, including any nested nodes.
pub fn register<'a, G>(get_node: node::GetNode<'a>, g: G, path: &[node::Id], vm: &mut Engine)
where
    G: Data<EdgeWeight = Edge> + IntoEdgesDirected + IntoNodeReferences + NodeIndexable + Visitable,
    G::NodeWeight: Node,
{
    visit(get_node, g, path, &mut visit::Register(vm));
}

/// Collect all content addresses required by nodes in this graph.
pub fn required_addrs<'a, G>(get_node: node::GetNode<'a>, g: G) -> HashSet<gantz_ca::ContentAddr>
where
    G: Data<EdgeWeight = Edge> + IntoEdgesDirected + IntoNodeReferences + NodeIndexable + Visitable,
    G::NodeWeight: Node,
{
    let mut addrs = HashSet::new();
    visit(
        get_node,
        g,
        &[],
        &mut visit::RequiredAddrs { addrs: &mut addrs },
    );
    addrs
}

/// Collect all blob references required by nodes in this graph, as
/// `(blob section, content address)` pairs.
pub fn required_blobs<'a, G>(
    get_node: node::GetNode<'a>,
    g: G,
) -> HashSet<(gantz_ca::SectionId, gantz_ca::ContentAddr)>
where
    G: Data<EdgeWeight = Edge> + IntoEdgesDirected + IntoNodeReferences + NodeIndexable + Visitable,
    G::NodeWeight: Node,
{
    let mut blobs = HashSet::new();
    visit(
        get_node,
        g,
        &[],
        &mut visit::RequiredBlobs { blobs: &mut blobs },
    );
    blobs
}

/// The outgoing content references of this graph for reachability. Every
/// node-reported required address as a graph reference, plus every blob
/// reference.
///
/// Addresses that are not graph addresses fail to resolve during the walk
/// and are ignored there. Builtin node addresses reported by function-value
/// wrappers are one example.
pub fn out_refs<'a, G>(get_node: node::GetNode<'a>, g: G) -> gantz_ca::OutRefs
where
    G: Data<EdgeWeight = Edge> + IntoEdgesDirected + IntoNodeReferences + NodeIndexable + Visitable,
    G::NodeWeight: Node,
{
    let mut refs = visit::RequiredRefs::default();
    visit(get_node, g, &[], &mut refs);
    let mut graphs: Vec<_> = refs
        .addrs
        .into_iter()
        .map(gantz_ca::GraphAddr::from)
        .collect();
    graphs.sort();
    let mut blobs: Vec<_> = refs.blobs.into_iter().collect();
    blobs.sort();
    gantz_ca::OutRefs { graphs, blobs }
}

/// Extract a subgraph containing only the selected nodes and edges between them.
///
/// Nodes are visited in index order for determinism. Callers that need to
/// correlate old and new indices can iterate selected nodes in the same
/// sorted order alongside `subgraph.node_indices()`.
pub fn extract_subgraph<N: Clone>(
    graph: &node::graph::Graph<N>,
    selected: &HashSet<node::graph::NodeIx>,
) -> node::graph::Graph<N> {
    let mut subgraph = node::graph::Graph::default();
    let sorted: BTreeSet<_> = selected.iter().copied().collect();
    let mut ix_map = HashMap::new();
    for old_ix in &sorted {
        let weight = graph[*old_ix].clone();
        let new_ix = subgraph.add_node(weight);
        ix_map.insert(*old_ix, new_ix);
    }
    for e in graph.edge_references() {
        let src = e.source();
        let tgt = e.target();
        if let (Some(&new_src), Some(&new_tgt)) = (ix_map.get(&src), ix_map.get(&tgt)) {
            subgraph.add_edge(new_src, new_tgt, e.weight().clone());
        }
    }
    subgraph
}

/// Add all nodes and edges from `subgraph` into `target`.
///
/// Returns the new node indices in `target` in the same order as
/// `subgraph.node_indices()`, so callers can correlate them with positions.
pub fn add_subgraph<N: Clone>(
    target: &mut node::graph::Graph<N>,
    subgraph: &node::graph::Graph<N>,
) -> Vec<node::graph::NodeIx> {
    let mut ix_map = HashMap::new();
    let mut new_indices = Vec::new();
    for n in subgraph.node_indices() {
        let weight = subgraph[n].clone();
        let new_ix = target.add_node(weight);
        ix_map.insert(n, new_ix);
        new_indices.push(new_ix);
    }
    for e in subgraph.edge_references() {
        let new_src = ix_map[&e.source()];
        let new_tgt = ix_map[&e.target()];
        target.add_edge(new_src, new_tgt, e.weight().clone());
    }
    new_indices
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Edge;

    #[test]
    fn visit_indexes_sparse_graph_once_and_preserves_topo_then_cycle_order() {
        use gantz_ca::ContentAddr;
        use petgraph::visit::{NodeFiltered, Reversed};
        use std::cell::Cell;

        #[derive(Default)]
        struct Trace(Vec<usize>);

        impl visit::TypedVisitor<node::Ref> for Trace {
            fn visit_pre(&mut self, ctx: visit::Ctx, node: &node::Ref) {
                let id = ctx.id();
                assert_eq!(ctx.path(), &[7, id]);
                assert_eq!(node.content_addr(), ContentAddr([id as u8; 32]));
                if id == 2 {
                    assert_eq!(ctx.inputs(), &[(4, Edge::from((1, 0)))]);
                }
                self.0.push(id);
            }
        }

        let mut g = node::graph::Graph::default();
        let [hidden, a, sink, b, source] =
            [0, 1, 2, 3, 4].map(|i| g.add_node(node::Ref::new(ContentAddr([i; 32]))));
        g.add_edge(a, b, Edge::from((0, 0)));
        g.add_edge(b, a, Edge::from((0, 0)));
        g.add_edge(sink, source, Edge::from((1, 0)));

        // The isolated first node is checked once per full or partial scan,
        // never during an edge lookup. Reversed does not implement DataMap.
        let scans = Cell::new(0);
        let filtered = NodeFiltered::from_fn(Reversed(&g), |id| {
            if id == hidden {
                scans.set(scans.get() + 1);
            }
            id != hidden
        });
        let mut trace = Trace::default();
        visit_typed(&|_| None, &filtered, &[7], &mut trace);
        assert_eq!(trace.0, [4, 2, 1, 3]);
        // One pass over node references and one over identifiers for Topo.
        assert_eq!(scans.get(), 2);
    }

    /// Build a diamond graph with edges A to B, A to C, B to D and C to D.
    fn diamond_graph() -> (node::graph::Graph<&'static str>, [node::graph::NodeIx; 4]) {
        let mut g = node::graph::Graph::default();
        let a = g.add_node("A");
        let b = g.add_node("B");
        let c = g.add_node("C");
        let d = g.add_node("D");
        g.add_edge(a, b, Edge::new(0.into(), 0.into()));
        g.add_edge(a, c, Edge::new(0.into(), 0.into()));
        g.add_edge(b, d, Edge::new(0.into(), 0.into()));
        g.add_edge(c, d, Edge::new(0.into(), 1.into()));
        (g, [a, b, c, d])
    }

    #[test]
    fn extract_subgraph_selections() {
        let (g, [a, b, c, d]) = diamond_graph();
        // Only edges where both endpoints are selected are kept.
        for (label, selected, n_edges, weights) in [
            // B to D and C to D.
            ("B, C and D", vec![b, c, d], 2, &["B", "C", "D"][..]),
            // There is no direct edge between A and D.
            ("A and D", vec![a, d], 0, &["A", "D"][..]),
            ("empty", vec![], 0, &[][..]),
        ] {
            let selected: HashSet<_> = selected.into_iter().collect();
            let sub = extract_subgraph(&g, &selected);
            assert_eq!(sub.node_count(), weights.len(), "{label}: node count");
            assert_eq!(sub.edge_count(), n_edges, "{label}: edge count");
            // Weights preserved.
            let got: Vec<_> = sub.node_indices().map(|n| sub[n]).collect();
            assert_eq!(got, weights, "{label}: weights");
        }
    }

    #[test]
    fn add_subgraph_returns_correct_indices() {
        let mut target = node::graph::Graph::<&str>::default();
        let _existing = target.add_node("X");

        let mut sub = node::graph::Graph::default();
        let sa = sub.add_node("A");
        let sb = sub.add_node("B");
        sub.add_edge(sa, sb, Edge::new(0.into(), 0.into()));

        let new = add_subgraph(&mut target, &sub);
        assert_eq!(new.len(), 2);
        assert_eq!(target.node_count(), 3);
        assert_eq!(target.edge_count(), 1);
        // The new indices follow the existing node.
        assert_eq!(target[new[0]], "A");
        assert_eq!(target[new[1]], "B");
        // The edge connects the new nodes.
        assert!(target.find_edge(new[0], new[1]).is_some());
    }
}
