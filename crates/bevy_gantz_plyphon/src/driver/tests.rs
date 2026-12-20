use super::*;
use crate::tests::entities;
use std::collections::HashSet;

mod buffers;
mod buses;
mod instances;
mod params;
mod spawn;
mod sync;

/// A fading entry with no scope streams, due at `deadline`.
fn fade(entity: Entity, deadline: Instant) -> FadingSynth {
    FadingSynth {
        entity,
        node_id: 0,
        deadline,
        resources: PartResources::default(),
    }
}

/// `secs` seconds after `base`.
fn later(base: Instant, secs: u64) -> Instant {
    base + Duration::from_secs(secs)
}

/// A one-asset store plus its address, for the resident-buffer tests.
fn one_asset() -> (BufferBlobs, ca::ContentAddr) {
    let audio = gantz_plyphon::AudioAsset::from_interleaved(vec![0.5; 8], 1, 48_000.0);
    let addr = audio.addr();
    let bytes = ca::Bytes::from(audio.encode());
    (std::iter::once((addr, bytes)).collect(), addr)
}

fn test_controller() -> Controller {
    plyphon::engine(plyphon::Options::default()).0
}

/// Entries past their deadline drain. The rest stay, in order.
#[test]
fn expire_fades_drains_past_deadline() {
    let e = entities(1);
    let base = Instant::now();
    let mut fading = vec![fade(e[0], base), fade(e[0], later(base, 1))];
    let expired = expire_fades(&mut fading, later(base, 0));
    assert_eq!(expired.len(), 1);
    assert_eq!(fading.len(), 1);
    assert!(fading[0].deadline > base);
}

/// A head's backlog over the cap retires its oldest entries early, leaving
/// at most `MAX_FADING_PER_HEAD`. Other heads' entries are untouched.
#[test]
fn expire_fades_caps_per_head_backlog() {
    let e = entities(2);
    let base = Instant::now();
    let mut fading: Vec<FadingSynth> = (0..4).map(|i| fade(e[0], later(base, 1 + i))).collect();
    fading.push(fade(e[1], later(base, 1)));
    let expired = expire_fades(&mut fading, base);
    // The two oldest of e0's four go. e1's single entry stays.
    assert_eq!(expired.len(), 4 - MAX_FADING_PER_HEAD);
    assert!(expired.iter().all(|f| f.entity == e[0]));
    assert_eq!(
        fading.iter().filter(|f| f.entity == e[0]).count(),
        MAX_FADING_PER_HEAD,
    );
    assert_eq!(fading.iter().filter(|f| f.entity == e[1]).count(), 1);
    // The kept entries are the newest, with the latest deadlines.
    assert!(
        fading
            .iter()
            .filter(|f| f.entity == e[0])
            .all(|f| f.deadline >= later(base, 3)),
    );
}

/// A minimal node enum for driver tests. DSP sinks and sources plus the
/// nesting markers `Inlet` and `Outlet`, and a graph ref carrying its child's
/// content address, arity and `inline` flag.
#[derive(Clone)]
enum TestN {
    Unit(gantz_plyphon::UnitNode),
    Out(gantz_plyphon::Out),
    Pack(gantz_plyphon::Pack),
    Unpack(gantz_plyphon::Unpack),
    Sample(gantz_plyphon::Sample),
    Buffer(gantz_plyphon::Buffer),
    Bus(gantz_plyphon::Bus),
    Inlet,
    Outlet,
    Ref(gantz_ca::ContentAddr, usize, usize, bool),
}

/// A test node wrapping the named plyphon unit, a descriptor-table row.
fn unit(name: &str) -> TestN {
    TestN::Unit(gantz_plyphon::UnitNode::from_unit(name).expect("table row"))
}

/// A `~sinosc` test node. The `UnitNode` wrapping plyphon's `SinOsc`.
fn sinosc() -> TestN {
    unit("SinOsc")
}

/// The graph's erased data-layer address. The same scheme the registry uses
/// for graph identity, so structural edits change the address and identical
/// graphs share one.
fn graph_addr(g: &gantz_core::node::graph::Graph<TestN>) -> gantz_ca::GraphAddr {
    use gantz_ca::{Datum, NodeData};
    use gantz_core::data::erase_node_typed;
    let dg: gantz_ca::DataGraph = g.map(
        |_, n| match n {
            TestN::Unit(s) => gantz_nodedef::node_data(s).unwrap(),
            TestN::Out(o) => gantz_nodedef::node_data(o).unwrap(),
            TestN::Pack(p) => gantz_nodedef::node_data(p).unwrap(),
            TestN::Unpack(u) => gantz_nodedef::node_data(u).unwrap(),
            TestN::Sample(s) => gantz_nodedef::node_data(s).unwrap(),
            TestN::Buffer(b) => gantz_nodedef::node_data(b).unwrap(),
            TestN::Bus(b) => gantz_nodedef::node_data(b).unwrap(),
            TestN::Inlet => erase_node_typed(&gantz_core::node::graph::Inlet::default()).unwrap(),
            TestN::Outlet => erase_node_typed(&gantz_core::node::graph::Outlet::default()).unwrap(),
            TestN::Ref(ca, n_in, n_out, inline) => {
                let mut nd = NodeData::new(
                    "test.ref",
                    Datum::Map(vec![
                        ("addr".to_string(), Datum::Str(ca.to_string())),
                        ("inline".to_string(), Datum::Bool(*inline)),
                        ("n_in".to_string(), Datum::from_u64(*n_in as u64)),
                        ("n_out".to_string(), Datum::from_u64(*n_out as u64)),
                    ]),
                );
                nd.refs.push(*ca);
                nd.canonicalize();
                nd
            }
        },
        |_, e| *e,
    );
    gantz_ca::graph_addr(&dg)
}

impl gantz_plyphon::ToNodeDsp for TestN {
    fn to_node_dsp(&self) -> Option<&dyn gantz_plyphon::NodeDsp> {
        match self {
            TestN::Unit(s) => Some(s),
            TestN::Out(o) => Some(o),
            TestN::Pack(p) => Some(p),
            TestN::Unpack(u) => Some(u),
            TestN::Sample(s) => Some(s),
            TestN::Buffer(b) => Some(b),
            TestN::Bus(b) => Some(b),
            TestN::Inlet | TestN::Outlet | TestN::Ref(..) => None,
        }
    }
}

impl gantz_core::Node for TestN {
    fn expr(&self, _ctx: gantz_core::node::ExprCtx<'_, '_>) -> gantz_core::node::ExprResult {
        gantz_core::node::parse_expr("'()")
    }
    fn role(&self, _ctx: gantz_core::node::MetaCtx) -> gantz_core::node::Role {
        match self {
            TestN::Inlet => gantz_core::node::Role::Inlet,
            TestN::Outlet => gantz_core::node::Role::Outlet,
            _ => gantz_core::node::Role::Plain,
        }
    }
    fn n_inputs(&self, _ctx: gantz_core::node::MetaCtx) -> usize {
        match self {
            TestN::Ref(_, n_in, _, _) => *n_in,
            _ => 0,
        }
    }
    fn n_outputs(&self, _ctx: gantz_core::node::MetaCtx) -> usize {
        match self {
            TestN::Ref(_, _, n_out, _) => *n_out,
            _ => 0,
        }
    }
}

/// Flatten a head graph over `map`'s children and pre-flatten every child
/// for the derivation resolver. Refs lower per their `inline` flag.
#[allow(clippy::type_complexity)]
fn flatten_head<'g>(
    g: &'g gantz_core::node::graph::Graph<TestN>,
    map: &'g HashMap<gantz_ca::ContentAddr, gantz_core::node::graph::Graph<TestN>>,
) -> (
    gantz_core::node::graph::Graph<gantz_plyphon::Flat<&'g TestN>>,
    HashMap<gantz_ca::ContentAddr, gantz_core::node::graph::Graph<gantz_plyphon::Flat<&'g TestN>>>,
) {
    use gantz_core::node::graph::Graph;
    use gantz_plyphon::flatten::{RefKind, flatten};
    fn resolver<'g>(
        map: &'g HashMap<gantz_ca::ContentAddr, Graph<TestN>>,
    ) -> impl Fn(&TestN) -> Option<(gantz_ca::ContentAddr, RefKind, Option<&'g Graph<TestN>>)> + 'g
    {
        move |n| match n {
            TestN::Ref(ca, _, _, inline) => {
                let kind = if *inline {
                    RefKind::Inline
                } else {
                    RefKind::Instance
                };
                Some((*ca, kind, map.get(ca)))
            }
            _ => None,
        }
    }
    let resolve = resolver(map);
    let flat = flatten(&|_| None, g, &resolve).expect("flatten head");
    let children = map
        .iter()
        .map(|(ca, child)| {
            let resolve = resolver(map);
            (
                *ca,
                flatten(&|_| None, child, &resolve).expect("flatten child"),
            )
        })
        .collect();
    (flat, children)
}

/// Render `frames` mono frames and return their RMS.
fn render_rms(world: &mut plyphon::World, frames: usize) -> f32 {
    let mut out = vec![0.0f32; frames];
    for block in out.chunks_mut(64) {
        world.fill(block, 1);
    }
    (out.iter().map(|v| v * v).sum::<f32>() / out.len() as f32).sqrt()
}

/// A self-contained child, `~sinosc -> ~out`.
fn sine_out_child() -> gantz_core::node::graph::Graph<TestN> {
    use gantz_core::edge::Edge;
    let mut g = gantz_core::node::graph::Graph::<TestN>::default();
    let s = g.add_node(sinosc());
    let o = g.add_node(TestN::Out(gantz_plyphon::Out::default()));
    g.add_edge(s, o, Edge::new(0.into(), 0.into()));
    g
}

fn test_engine() -> (Controller, Nrt, plyphon::World) {
    plyphon::engine(plyphon::Options {
        sample_rate: 48_000.0,
        output_channels: 1,
        ..plyphon::Options::default()
    })
}
