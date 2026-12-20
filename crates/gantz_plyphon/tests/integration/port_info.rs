//! Tests for `root_port_info`, the root-level DSP port classification
//! behind DSP edge styling.

use gantz_ca::{ContentAddr, NodeData};
use gantz_core::Edge;
use gantz_core::data::{ReifiedGraphs, ReifyNodeError, erase_node_tagged};
use gantz_core::node::graph::Graph;
use gantz_core::node::{AsRefNode, ExprCtx, ExprResult, MetaCtx, Ref, parse_expr};
use gantz_plyphon::{NodeDsp, Out, PortShape, PortShapes, ToNodeDsp, UnitNode, root_port_info};
use plyphon::Rate;

/// A minimal node standing in for the app's node set. Adjacent tagging keeps
/// each variant's serde a map, which `erase_node_tagged` requires, while
/// admitting any variant payload shape. See [`erase`] and [`reify`].
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type", content = "c")]
enum N {
    Unit(UnitNode),
    Out(Out),
    Ref(Ref),
    Inlet,
    Outlet,
    /// A non-DSP control node with one output. For example, a slider.
    Other,
}

impl ToNodeDsp for N {
    fn to_node_dsp(&self) -> Option<&dyn NodeDsp> {
        match self {
            N::Unit(u) => Some(u),
            N::Out(o) => Some(o),
            N::Ref(_) | N::Inlet | N::Outlet | N::Other => None,
        }
    }
}

impl AsRefNode for N {
    fn as_ref_node(&self) -> Option<&Ref> {
        match self {
            N::Ref(r) => Some(r),
            _ => None,
        }
    }
}

impl gantz_core::Node for N {
    fn expr(&self, _ctx: ExprCtx<'_, '_>) -> ExprResult {
        parse_expr("'()")
    }

    fn n_inputs(&self, _ctx: MetaCtx) -> usize {
        match self {
            N::Unit(u) => gantz_nodedef::NodeDef::meta(u).inputs,
            N::Outlet => 1,
            N::Out(o) => gantz_nodedef::NodeDef::meta(o).inputs,
            N::Ref(_) | N::Inlet | N::Other => 0,
        }
    }

    fn n_outputs(&self, _ctx: MetaCtx) -> usize {
        match self {
            N::Unit(u) => gantz_nodedef::NodeDef::meta(u).outputs,
            N::Inlet | N::Other => 1,
            N::Out(_) | N::Ref(_) | N::Outlet => 0,
        }
    }

    fn role(&self, _ctx: MetaCtx) -> gantz_core::node::Role {
        match self {
            N::Inlet => gantz_core::node::Role::Inlet,
            N::Outlet => gantz_core::node::Role::Outlet,
            _ => gantz_core::node::Role::Plain,
        }
    }
}

/// Erase `node` under its variant's name.
fn erase(node: &N) -> NodeData {
    let tag = match node {
        N::Unit(_) => "Unit",
        N::Out(_) => "Out",
        N::Ref(_) => "Ref",
        N::Inlet => "Inlet",
        N::Outlet => "Outlet",
        N::Other => "Other",
    };
    erase_node_tagged(tag, node).expect("erase")
}

/// Reify a stored node through the enum's tagged serde.
fn reify(node_data: &NodeData) -> Result<N, ReifyNodeError> {
    let gantz_ca::Datum::Map(fields) = node_data.data.clone() else {
        unreachable!("`erase` stores a map");
    };
    let tagged = gantz_ca::Datum::tagged(&node_data.tag, fields);
    gantz_ca::datum::from_datum(tagged).map_err(|source| ReifyNodeError {
        tag: node_data.tag.clone(),
        source,
    })
}

/// Erase and commit `graph`. Returns its graph address as a `ContentAddr`,
/// the form `Ref::content_addr` reports.
fn commit(registry: &mut gantz_ca::Registry, graph: Graph<N>) -> ContentAddr {
    let now = std::time::Duration::from_secs(1);
    let dg = graph.map(|_, n| erase(n), |_, e| *e);
    let addr = gantz_ca::graph_addr(&dg);
    registry.commit_graph(now, None, addr, || dg);
    addr.into()
}

/// Reify the whole registry column into a typed cache.
fn reify_all(registry: &gantz_ca::Registry) -> ReifiedGraphs<N> {
    let mut reified = ReifiedGraphs::new();
    let errs = reified.ensure_all_with(registry, reify);
    assert!(errs.is_empty(), "{errs:?}");
    reified
}

fn sinosc() -> N {
    N::Unit(UnitNode::from_unit("SinOsc").expect("SinOsc row"))
}

fn lag() -> N {
    N::Unit(UnitNode::from_unit("Lag").expect("Lag row"))
}

fn shape(width: usize, rate: Rate) -> PortShape {
    PortShape { width, rate }
}

fn shapes<const M: usize>(entries: [(&[usize], usize, PortShape); M]) -> PortShapes {
    entries
        .into_iter()
        .map(|(path, port, shape)| ((path.to_vec(), port), shape))
        .collect()
}

/// Concrete DSP nodes classify their leading dsp ports. Control inputs
/// beyond `n_dsp_inputs` and non-DSP nodes stay unclassified.
#[test]
fn flat_graph_classifies_dsp_ports() {
    let registry = gantz_ca::Registry::default();
    let mut g: Graph<N> = Graph::default();
    let sin = g.add_node(sinosc());
    let out = g.add_node(N::Out(Out::default()));
    let slider = g.add_node(N::Other);
    let slider2 = g.add_node(N::Other);
    g.add_edge(sin, out, Edge::new(0.into(), 0.into()));
    // Control connections into the `~out` gain input 1 and the `~sinosc`
    // hybrid freq.
    g.add_edge(slider, out, Edge::new(0.into(), 1.into()));
    g.add_edge(slider2, sin, Edge::new(0.into(), 0.into()));

    let shapes = shapes([(&[0], 0, shape(1, Rate::Audio))]);
    let info = root_port_info(&g, &reify_all(&registry), &shapes);

    // `~sinosc`'s hybrid input and `~out`'s signal input are signal inputs.
    let sins: Vec<_> = info.signal_inputs.iter().copied().collect();
    assert_eq!(sins, vec![(sin.index(), 0), (out.index(), 0)]);
    // Only the `~sinosc` output is a signal output, carrying its recorded
    // shape. `~out` has no dsp outputs. The sliders are unclassified.
    let souts: Vec<_> = info.signal_outputs.iter().collect();
    assert_eq!(
        souts,
        vec![(&(sin.index(), 0), &Some(shape(1, Rate::Audio)))],
    );
}

/// A reference's ports classify through the referenced graph's boundaries,
/// and its output shapes resolve through absolutized `PortShapes` keys.
#[test]
fn ref_ports_classify_through_child() {
    let mut registry = gantz_ca::Registry::default();

    // The child is `inlet -> ~lag -> outlet`.
    let mut child: Graph<N> = Graph::default();
    let i = child.add_node(N::Inlet);
    let l = child.add_node(lag());
    let o = child.add_node(N::Outlet);
    child.add_edge(i, l, Edge::new(0.into(), 0.into()));
    child.add_edge(l, o, Edge::new(0.into(), 0.into()));
    let ca = commit(&mut registry, child);

    // The root is `~sinosc -> ref -> ~out`.
    let mut g: Graph<N> = Graph::default();
    let sin = g.add_node(sinosc());
    let r = g.add_node(N::Ref(Ref::new(ca)));
    let out = g.add_node(N::Out(Out::default()));
    g.add_edge(sin, r, Edge::new(0.into(), 0.into()));
    g.add_edge(r, out, Edge::new(0.into(), 0.into()));

    // The lag inside the ref keys its shape by its absolute path `[1, 1]`.
    let shapes = shapes([
        (&[0], 0, shape(1, Rate::Audio)),
        (&[1, 1], 0, shape(2, Rate::Audio)),
    ]);
    let info = root_port_info(&g, &reify_all(&registry), &shapes);

    assert!(info.signal_inputs.contains(&(r.index(), 0)));
    assert!(info.signal_inputs.contains(&(out.index(), 0)));
    assert_eq!(
        info.signal_outputs.get(&(r.index(), 0)),
        Some(&Some(shape(2, Rate::Audio))),
    );
}

/// A signal-classified reference output with no recorded shape still
/// classifies, with an unknown shape. For example, when the head derived
/// silent.
#[test]
fn ref_output_without_recorded_shape_is_signal_with_none() {
    let mut registry = gantz_ca::Registry::default();
    let mut child: Graph<N> = Graph::default();
    let s = child.add_node(sinosc());
    let o = child.add_node(N::Outlet);
    child.add_edge(s, o, Edge::new(0.into(), 0.into()));
    let ca = commit(&mut registry, child);

    let mut g: Graph<N> = Graph::default();
    let r = g.add_node(N::Ref(Ref::new(ca)));

    let info = root_port_info(&g, &reify_all(&registry), &PortShapes::default());
    assert_eq!(info.signal_outputs.get(&(r.index(), 0)), Some(&None));
}

/// Reference output shapes resolve through nested references, composing the
/// relative paths into the absolutized key.
#[test]
fn nested_ref_paths_compose() {
    let mut registry = gantz_ca::Registry::default();

    // The inner graph is `~sinosc -> outlet`.
    let mut inner: Graph<N> = Graph::default();
    let s = inner.add_node(sinosc());
    let o = inner.add_node(N::Outlet);
    inner.add_edge(s, o, Edge::new(0.into(), 0.into()));
    let inner_ca = commit(&mut registry, inner);

    // The outer graph is `ref(inner) -> outlet`.
    let mut outer: Graph<N> = Graph::default();
    let ri = outer.add_node(N::Ref(Ref::new(inner_ca)));
    let oo = outer.add_node(N::Outlet);
    outer.add_edge(ri, oo, Edge::new(0.into(), 0.into()));
    let outer_ca = commit(&mut registry, outer);

    // The root holds `ref(outer)` at index 0. The sine's absolute path is
    // `[0, 0, 0]`.
    let mut g: Graph<N> = Graph::default();
    let r = g.add_node(N::Ref(Ref::new(outer_ca)));

    let shapes = shapes([(&[0, 0, 0], 0, shape(2, Rate::Audio))]);
    let info = root_port_info(&g, &reify_all(&registry), &shapes);
    assert_eq!(
        info.signal_outputs.get(&(r.index(), 0)),
        Some(&Some(shape(2, Rate::Audio))),
    );
}

/// Root-level boundary nodes forward classification, so nested views style
/// their interface edges. An inlet feeding a signal input classifies as a
/// signal source. An outlet fed by a signal output classifies as a signal
/// consumer.
#[test]
fn root_boundaries_forward_classification() {
    let registry = gantz_ca::Registry::default();
    let mut g: Graph<N> = Graph::default();
    let i = g.add_node(N::Inlet);
    let l = g.add_node(lag());
    let o = g.add_node(N::Outlet);
    g.add_edge(i, l, Edge::new(0.into(), 0.into()));
    g.add_edge(l, o, Edge::new(0.into(), 0.into()));

    let info = root_port_info(&g, &reify_all(&registry), &PortShapes::default());
    assert_eq!(info.signal_outputs.get(&(i.index(), 0)), Some(&None));
    assert!(info.signal_inputs.contains(&(l.index(), 0)));
    assert!(info.signal_inputs.contains(&(o.index(), 0)));

    // A pure `inlet -> outlet` wire carries no DSP. Neither side classifies.
    let mut wire: Graph<N> = Graph::default();
    let wi = wire.add_node(N::Inlet);
    let wo = wire.add_node(N::Outlet);
    wire.add_edge(wi, wo, Edge::new(0.into(), 0.into()));
    let info = root_port_info(&wire, &reify_all(&registry), &PortShapes::default());
    assert!(info.signal_inputs.is_empty());
    assert!(info.signal_outputs.is_empty());
}

/// A reference to a missing commit classifies as control without panicking.
#[test]
fn dangling_ref_is_control() {
    let registry = gantz_ca::Registry::default();
    let mut g: Graph<N> = Graph::default();
    let r = g.add_node(N::Ref(Ref::new(ContentAddr::from([9u8; 32]))));
    let sin = g.add_node(sinosc());
    g.add_edge(sin, r, Edge::new(0.into(), 0.into()));

    let info = root_port_info(&g, &reify_all(&registry), &PortShapes::default());
    assert!(!info.signal_inputs.contains(&(r.index(), 0)));
    assert!(!info.signal_outputs.contains_key(&(r.index(), 0)));
}

#[test]
fn multi_fed_ref_outlet_sums_shapes() {
    let mut registry = gantz_ca::Registry::default();
    let mut child: Graph<N> = Graph::default();
    let a = child.add_node(sinosc());
    let b = child.add_node(lag());
    let c = child.add_node(sinosc());
    let o = child.add_node(N::Outlet);
    for source in [a, b, c] {
        child.add_edge(source, o, Edge::new(0.into(), 0.into()));
    }
    let ca = commit(&mut registry, child);

    let mut g: Graph<N> = Graph::default();
    let r = g.add_node(N::Ref(Ref::new(ca)));
    let reified = reify_all(&registry);
    let output =
        |shapes: &PortShapes| root_port_info(&g, &reified, shapes).signal_outputs[&(r.index(), 0)];
    assert_eq!(output(&PortShapes::new()), None);

    let scalar = shape(4, Rate::Scalar);
    let control = shape(2, Rate::Control);
    for (first, second) in [(scalar, control), (control, scalar)] {
        let mut known = shapes([(&[0, 0], 0, first), (&[0, 1], 0, second)]);
        assert_eq!(output(&known), Some(shape(4, Rate::Control)));
        known.insert((vec![0, 2], 0), shape(1, Rate::Audio));
        assert_eq!(output(&known), Some(shape(4, Rate::Audio)));
    }
}

/// A reference output that its graph wires straight from an inlet carries
/// what reaches the reference's input there, through nested references too.
#[test]
fn passthrough_ref_outputs_follow_their_inputs() {
    let mut registry = gantz_ca::Registry::default();

    // The inner graph is `inlet -> outlet`.
    let mut inner: Graph<N> = Graph::default();
    let i = inner.add_node(N::Inlet);
    let o = inner.add_node(N::Outlet);
    inner.add_edge(i, o, Edge::new(0.into(), 0.into()));
    let inner_ca = commit(&mut registry, inner);

    // The outer graph is `inlet -> ref(inner) -> outlet`.
    let mut outer: Graph<N> = Graph::default();
    let oi = outer.add_node(N::Inlet);
    let ri = outer.add_node(N::Ref(Ref::new(inner_ca)));
    let oo = outer.add_node(N::Outlet);
    outer.add_edge(oi, ri, Edge::new(0.into(), 0.into()));
    outer.add_edge(ri, oo, Edge::new(0.into(), 0.into()));
    let outer_ca = commit(&mut registry, outer);

    // The root is `~sinosc -> ref(inner) -> ref(outer) -> ~out`, and a
    // control-fed `ref(inner)` beside it.
    let mut g: Graph<N> = Graph::default();
    let sin = g.add_node(sinosc());
    let a = g.add_node(N::Ref(Ref::new(inner_ca)));
    let b = g.add_node(N::Ref(Ref::new(outer_ca)));
    let out = g.add_node(N::Out(Out::default()));
    let quiet = g.add_node(N::Ref(Ref::new(inner_ca)));
    g.add_edge(sin, a, Edge::new(0.into(), 0.into()));
    g.add_edge(a, b, Edge::new(0.into(), 0.into()));
    g.add_edge(b, out, Edge::new(0.into(), 0.into()));

    let shapes = shapes([(&[0], 0, shape(1, Rate::Audio))]);
    let info = root_port_info(&g, &reify_all(&registry), &shapes);
    let sine = Some(&Some(shape(1, Rate::Audio)));
    assert_eq!(info.signal_outputs.get(&(a.index(), 0)), sine);
    assert_eq!(info.signal_outputs.get(&(b.index(), 0)), sine);
    assert_eq!(info.signal_outputs.get(&(quiet.index(), 0)), None);
}
