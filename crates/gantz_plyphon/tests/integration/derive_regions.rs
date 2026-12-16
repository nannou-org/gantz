//! Tests for `derive_synthdefs`. It cuts a DSP graph into per-region synthdefs
//! at `~bus` boundaries. The split defs also run through the real engine.

use gantz_core::edge::Edge;
use gantz_core::node::graph::Graph;
use gantz_plyphon::{
    Bus, DeriveError, FadeSink, NodeDsp, Out, Pack, ScopeOut, ToNodeDsp, UnitNode, derive_synthdef,
    derive_synthdefs,
};
use plyphon::synthdef::InputRef;
use plyphon::{AddAction, Options, ROOT_GROUP_ID, Rate, World, engine};

const SR: f32 = 48_000.0;

/// A minimal erased node enum, standing in for the app's `Box<dyn Node>`.
enum N {
    Unit(UnitNode),
    Out(Out),
    ScopeOut(ScopeOut),
    Pack(Pack),
    Bus(Bus),
    Other,
}

impl ToNodeDsp for N {
    fn to_node_dsp(&self) -> Option<&dyn NodeDsp> {
        match self {
            N::Unit(u) => Some(u),
            N::Out(o) => Some(o),
            N::ScopeOut(t) => Some(t),
            N::Pack(p) => Some(p),
            N::Bus(b) => Some(b),
            N::Other => None,
        }
    }
}

fn sinosc() -> N {
    N::Unit(UnitNode::from_unit("SinOsc").expect("SinOsc row"))
}

fn lag() -> N {
    N::Unit(UnitNode::from_unit("Lag").expect("Lag row"))
}

#[test]
fn sine_bus_out_splits_two_regions() {
    // `~sinosc -> ~bus -> ~out` derives two regions in writer-first order. The
    // writer ends in a fade-gained `Out` to a placeholder bus. The reader
    // begins with an `In` of the inferred width.
    let mut g = Graph::<N>::default();
    let s = g.add_node(sinosc());
    let b = g.add_node(N::Bus(Bus::default()));
    let o = g.add_node(N::Out(Out::default()));
    g.add_edge(s, b, Edge::new(0.into(), 0.into()));
    g.add_edge(b, o, Edge::new(0.into(), 0.into()));

    let regions = derive_synthdefs(&g, 1, "head").expect("derive");
    assert_eq!(regions.len(), 2);
    let (writer, reader) = (&regions[0], &regions[1]);
    assert!(writer.derived.def.name.starts_with("head-"));
    assert_ne!(writer.key, reader.key);

    // The writer is `SinOsc(0)`, the fade gain `Line(1) * param(2)`, the
    // channel fade mul(3) and `Out(4, bus placeholder)`.
    let wdef = &writer.derived.def;
    let names: Vec<&str> = wdef.units.iter().map(|u| u.name.as_str()).collect();
    let expected = ["SinOsc", "Line", "BinaryOpUGen", "BinaryOpUGen", "Out"];
    assert_eq!(
        names, expected,
        "SinOsc, the fade gain, the fade mul and the bus Out"
    );
    assert_eq!(writer.bus_writes.len(), 1);
    assert!(writer.bus_reads.is_empty());
    let w = &writer.bus_writes[0];
    assert_eq!(w.node_path, vec![b.index()]);
    assert_eq!(w.channels, 1);
    assert_eq!(wdef.units[w.unit].name, "Out");
    assert!(matches!(wdef.units[w.unit].inputs[0], InputRef::Param(p) if p == w.param as u32));
    // The bus index is a no-lag control param, since a lagged bus index would
    // glide through wrong buses. It is baked at `0.0` and the driver alone
    // sets it per spawn via `set_control`.
    let bus_param = &wdef.params[w.param];
    assert_eq!(bus_param.default, 0.0, "bus-index defaults to 0.0");
    assert_eq!(bus_param.lag, None, "bus-index must be unlagged");
    assert!(
        !writer.derived.params.iter().any(|p| p.index == w.param),
        "the bus-index param has no node binding",
    );
    assert_eq!(
        writer.derived.gains.len(),
        1,
        "the bus write carries a fade gain",
    );
    assert!(
        !writer
            .derived
            .params
            .iter()
            .any(|p| p.index == writer.derived.gains[0].index),
        "the fade has no node binding",
    );
    assert_eq!(
        writer.derived.gains[0].sink,
        FadeSink::Bus,
        "a bus write gain is never muted",
    );

    // The reader is `In(0)`, the fade gain `Line(1) * param(2)`, the level
    // mul(3), the channel mul(4) and `Out(5)`.
    let rdef = &reader.derived.def;
    assert_eq!(
        rdef.units.len(),
        6,
        "In + fade gain + level/channel muls + Out"
    );
    assert_eq!(reader.bus_reads.len(), 1);
    assert!(reader.bus_writes.is_empty());
    let r = &reader.bus_reads[0];
    assert_eq!(r.node_path, vec![b.index()]);
    assert_eq!(r.channels, 1);
    assert_eq!(rdef.units[r.unit].name, "In");
    assert_eq!(rdef.units[r.unit].num_outputs, 1);
    assert!(matches!(rdef.units[r.unit].inputs[0], InputRef::Param(p) if p == r.param as u32));
    assert_eq!(
        reader
            .derived
            .gains
            .iter()
            .map(|g| g.sink)
            .collect::<Vec<_>>(),
        vec![FadeSink::Output],
        "the `~out` gain is the one a head mute holds at zero",
    );
}

#[test]
fn width_flows_across_the_boundary() {
    // `2 sines -> ~pack(2) -> ~bus -> ~out`. The writer's bus `Out` carries
    // both channels, each fade-gained. The reader's `In` is 2 wide.
    let mut g = Graph::<N>::default();
    let s0 = g.add_node(sinosc());
    let s1 = g.add_node(sinosc());
    let pk = g.add_node(N::Pack(Pack::default()));
    let b = g.add_node(N::Bus(Bus::default()));
    let o = g.add_node(N::Out(Out::default()));
    g.add_edge(s0, pk, Edge::new(0.into(), 0.into()));
    g.add_edge(s1, pk, Edge::new(0.into(), 1.into()));
    g.add_edge(pk, b, Edge::new(0.into(), 0.into()));
    g.add_edge(b, o, Edge::new(0.into(), 0.into()));

    let regions = derive_synthdefs(&g, 2, "head").expect("derive");
    assert_eq!(regions.len(), 2);
    let (writer, reader) = (&regions[0], &regions[1]);
    let w = &writer.bus_writes[0];
    assert_eq!(w.channels, 2);
    assert_eq!(
        writer.derived.def.units[w.unit].inputs.len(),
        1 + 2,
        "bus + one signal per channel",
    );
    let r = &reader.bus_reads[0];
    assert_eq!(r.channels, 2);
    assert_eq!(reader.derived.def.units[r.unit].num_outputs, 2);
}

#[test]
fn same_region_bus_is_a_wire() {
    // A `~bus` whose two sides share a region, since an uncut path also
    // connects them. One region and no bus units. The def equals the bus-less
    // graph's.
    let mut g = Graph::<N>::default();
    let s = g.add_node(sinosc());
    let b = g.add_node(N::Bus(Bus::default()));
    let pk = g.add_node(N::Pack(Pack::default()));
    let o = g.add_node(N::Out(Out::default()));
    g.add_edge(s, b, Edge::new(0.into(), 0.into())); // sine -> bus -> pack ch 0
    g.add_edge(b, pk, Edge::new(0.into(), 0.into()));
    g.add_edge(s, pk, Edge::new(0.into(), 1.into())); // sine -> pack ch 1 (uncut)
    g.add_edge(pk, o, Edge::new(0.into(), 0.into()));

    let regions = derive_synthdefs(&g, 1, "head").expect("derive");
    assert_eq!(regions.len(), 1);
    let region = &regions[0];
    assert!(region.bus_writes.is_empty() && region.bus_reads.is_empty());

    // The same graph without the bus derives the identical unit list.
    let mut g2 = Graph::<N>::default();
    let s2 = g2.add_node(sinosc());
    let pk2 = g2.add_node(N::Pack(Pack::default()));
    let o2 = g2.add_node(N::Out(Out::default()));
    g2.add_edge(s2, pk2, Edge::new(0.into(), 0.into()));
    g2.add_edge(s2, pk2, Edge::new(0.into(), 1.into()));
    g2.add_edge(pk2, o2, Edge::new(0.into(), 0.into()));
    let plain = derive_synthdef(&g2, 1, "t").expect("derive");
    let names = |def: &plyphon::synthdef::SynthDef| {
        def.units.iter().map(|u| u.name.clone()).collect::<Vec<_>>()
    };
    assert_eq!(names(&region.derived.def), names(&plain.def));
}

#[test]
fn bus_chain_aliases_upstream() {
    // `~bus -> ~bus` aliases rather than relaying. Still two regions, and the
    // reader reads the upstream bus's path.
    let mut g = Graph::<N>::default();
    let s = g.add_node(sinosc());
    let b1 = g.add_node(N::Bus(Bus::default()));
    let b2 = g.add_node(N::Bus(Bus::default()));
    let o = g.add_node(N::Out(Out::default()));
    g.add_edge(s, b1, Edge::new(0.into(), 0.into()));
    g.add_edge(b1, b2, Edge::new(0.into(), 0.into()));
    g.add_edge(b2, o, Edge::new(0.into(), 0.into()));

    let regions = derive_synthdefs(&g, 1, "head").expect("derive");
    assert_eq!(regions.len(), 2);
    assert_eq!(regions[0].bus_writes[0].node_path, vec![b1.index()]);
    assert_eq!(regions[1].bus_reads[0].node_path, vec![b1.index()]);
}

#[test]
fn unconnected_bus_reads_silence() {
    // A `~bus` with nothing upstream. One region and no bus units. The
    // consumer's channel resolves to silence.
    let mut g = Graph::<N>::default();
    let b = g.add_node(N::Bus(Bus::default()));
    let o = g.add_node(N::Out(Out::default()));
    g.add_edge(b, o, Edge::new(0.into(), 0.into()));

    let regions = derive_synthdefs(&g, 1, "head").expect("derive");
    assert_eq!(regions.len(), 1);
    let region = &regions[0];
    assert!(region.bus_writes.is_empty() && region.bus_reads.is_empty());
    assert!(!region.derived.def.units.iter().any(|u| u.name == "In"));
    let mul = region
        .derived
        .def
        .units
        .iter()
        .find(|u| u.name == "BinaryOpUGen" && matches!(u.rate, Rate::Audio))
        .expect("channel mul");
    assert!(matches!(mul.inputs[0], InputRef::Constant(c) if c == 0.0));
}

#[test]
fn bus_into_scopeout_only() {
    // `~sinosc -> ~bus -> ~scopeout`. The monitor roots the reader region. Its
    // binding lands in the reader's `Derived`.
    let mut g = Graph::<N>::default();
    let s = g.add_node(sinosc());
    let b = g.add_node(N::Bus(Bus::default()));
    let t = g.add_node(N::ScopeOut(ScopeOut::default()));
    g.add_edge(s, b, Edge::new(0.into(), 0.into()));
    g.add_edge(b, t, Edge::new(0.into(), 0.into()));

    let regions = derive_synthdefs(&g, 1, "head").expect("derive");
    assert_eq!(regions.len(), 2);
    let reader = &regions[1];
    assert_eq!(reader.derived.monitors.len(), 1);
    assert_eq!(reader.derived.monitors[0].node_path, vec![t.index()]);
    let names: Vec<&str> = reader
        .derived
        .def
        .units
        .iter()
        .map(|u| u.name.as_str())
        .collect();
    assert_eq!(names, vec!["In", "ScopeOut"]);
}

#[test]
fn two_buses_between_the_same_regions() {
    // Two `~bus`es from one writer region into one reader region. Still two
    // regions, with two write and read pairs.
    let mut g = Graph::<N>::default();
    let s = g.add_node(sinosc());
    let b0 = g.add_node(N::Bus(Bus::default()));
    let b1 = g.add_node(N::Bus(Bus::default()));
    let pk = g.add_node(N::Pack(Pack::default()));
    let o = g.add_node(N::Out(Out::default()));
    g.add_edge(s, b0, Edge::new(0.into(), 0.into()));
    g.add_edge(s, b1, Edge::new(0.into(), 0.into()));
    g.add_edge(b0, pk, Edge::new(0.into(), 0.into()));
    g.add_edge(b1, pk, Edge::new(0.into(), 1.into()));
    g.add_edge(pk, o, Edge::new(0.into(), 0.into()));

    let regions = derive_synthdefs(&g, 1, "head").expect("derive");
    assert_eq!(regions.len(), 2);
    assert_eq!(regions[0].bus_writes.len(), 2);
    assert_eq!(regions[1].bus_reads.len(), 2);
}

#[test]
fn region_order_and_bus_identity_survive_a_marker_cut() {
    use gantz_plyphon::{BusKey, DefCache, Flat, Part, derive_template, structural_sig};
    use std::hash::{DefaultHasher, Hash, Hasher};

    let mut g = Graph::default();
    let node = |ix, node| Flat::Node {
        path: vec![8, ix],
        node,
    };
    let out = g.add_node(node(0, N::Out(Out::default())));
    let sine = g.add_node(node(1, sinosc()));
    g.add_node(node(2, N::ScopeOut(ScopeOut::default())));
    let a = g.add_node(node(9, N::Bus(Bus::default())));
    let b = g.add_node(node(3, N::Bus(Bus::default())));
    for bus in [a, b] {
        g.add_edge(sine, bus, Edge::new(0.into(), 0.into()));
        g.add_edge(bus, out, Edge::new(0.into(), 0.into()));
    }
    g.add_edge(b, out, Edge::new(0.into(), 0.into()));

    // The newly ready reader precedes the independent monitor. Writes follow
    // boundary indices and reads follow source paths, including repeats.
    let plain = derive_synthdefs(&g, 1, "head").unwrap();
    let [writer, reader, monitor] = plain.as_slice() else {
        panic!("expected three regions")
    };
    assert_eq!(monitor.derived.monitors[0].node_path, [8, 2]);
    assert_eq!(writer.bus_writes[0].node_path, [8, 9]);
    assert_eq!(writer.bus_writes[1].node_path, [8, 3]);
    assert_eq!(reader.bus_reads.len(), 2);
    assert_eq!(reader.bus_reads[0].node_path, [8, 3]);
    assert_eq!(reader.bus_reads[1].node_path, [8, 9]);
    let sum = reader
        .derived
        .def
        .units
        .iter()
        .find(|u| u.name == "Sum3")
        .unwrap();
    assert!(matches!(
        sum.inputs.as_slice(),
        [
            InputRef::Unit { unit: 0, .. },
            InputRef::Unit { unit: 0, .. },
            InputRef::Unit { unit: 1, .. }
        ]
    ));

    // A root marker selects template lowering. A single consumer demands
    // both writes in read order. Its def stays identical but its bus keys
    // include the BusKey discriminant.
    g.add_node(Flat::Inlet {
        index: 0,
        path: vec![7],
    });
    let template = derive_template(&g, 1, &|_| None, &mut DefCache::new()).unwrap();
    let [Part::Region(tw), Part::Region(tr), Part::Region(tm)] = template.parts.as_slice() else {
        panic!("expected three template regions")
    };
    assert_eq!(tm.key, monitor.key);
    assert_eq!(tw.bus_writes[0].key, BusKey::Bus(vec![8, 3]));
    assert_eq!(tw.bus_writes[1].key, BusKey::Bus(vec![8, 9]));
    assert_eq!(tr.sig, structural_sig(&reader.derived.def));
    let mut plain_key = DefaultHasher::new();
    let mut template_key = DefaultHasher::new();
    (0u8, vec![8usize, 0]).hash(&mut plain_key);
    (0u8, vec![8usize, 0]).hash(&mut template_key);
    for ix in [3, 9] {
        (2u8, vec![8, ix]).hash(&mut plain_key);
        (2u8, BusKey::Bus(vec![8, ix])).hash(&mut template_key);
    }
    assert_eq!(reader.key, plain_key.finish());
    assert_eq!(tr.key, template_key.finish());
}

#[test]
fn nested_mixes_write_at_the_first_alias_and_read_in_source_order() {
    let mut g = Graph::default();
    let first = g.add_node(sinosc());
    let middle = g.add_node(lag());
    let last = g.add_node(lag());
    let alias = g.add_node(N::Bus(Bus::default()));
    let explicit = g.add_node(N::Bus(Bus::default()));
    let inner = g.add_node(N::Bus(Bus::default()));
    let outer = g.add_node(N::Bus(Bus::default()));
    let out = g.add_node(N::Out(Out::default()));
    for (src, dst) in [
        (first, middle),
        (middle, last),
        (last, explicit),
        (explicit, inner),
        (middle, inner),
        (inner, alias),
        (alias, outer),
        (first, outer),
        (outer, out),
        (explicit, out),
    ] {
        g.add_edge(src, dst, Edge::new(0.into(), 0.into()));
    }

    // Only the outer mix has a reader. The earlier alias still fixes the
    // positions of both inner writes before the explicit bus from `last`.
    let regions = derive_synthdefs(&g, 1, "head").unwrap();
    let [writer, reader] = regions.as_slice() else {
        panic!("expected one writer and one reader")
    };
    let paths = |buses: &[gantz_plyphon::BusBinding]| {
        buses.iter().map(|b| b.node_path[0]).collect::<Vec<_>>()
    };
    assert_eq!(
        paths(&writer.bus_writes),
        [middle, last, explicit, first].map(|n| n.index())
    );
    assert_eq!(
        paths(&reader.bus_reads),
        [explicit, first, middle, last].map(|n| n.index())
    );
}

#[test]
fn fm_across_a_bus_boundary() {
    // `~sinosc -> ~bus -> ~sinosc.freq -> ~out`. The modulator crosses the
    // boundary, so the reader region's carrier reads its freq from the bus `In`
    // wire and bakes no freq fallback param. The writer's own freq param is
    // unaffected.
    let mut g = Graph::<N>::default();
    let m = g.add_node(sinosc());
    let b = g.add_node(N::Bus(Bus::default()));
    let c = g.add_node(sinosc());
    let o = g.add_node(N::Out(Out::default()));
    g.add_edge(m, b, Edge::new(0.into(), 0.into()));
    g.add_edge(b, c, Edge::new(0.into(), 0.into()));
    g.add_edge(c, o, Edge::new(0.into(), 0.into()));

    let regions = derive_synthdefs(&g, 1, "head").expect("derive");
    assert_eq!(regions.len(), 2, "modulator region + carrier region");
    let (writer, reader) = (&regions[0], &regions[1]);
    assert!(
        writer
            .derived
            .def
            .params
            .iter()
            .any(|p| p.name.ends_with("/freq")),
        "the modulator keeps its own freq param",
    );
    let rdef = &reader.derived.def;
    assert_eq!(reader.bus_reads.len(), 1);
    let in_unit = reader.bus_reads[0].unit;
    assert_eq!(rdef.units[in_unit].name, "In");
    let osc = rdef
        .units
        .iter()
        .find(|u| u.name == "SinOsc")
        .expect("carrier SinOsc");
    assert!(
        matches!(osc.inputs[0], InputRef::Unit { unit, .. } if unit as usize == in_unit),
        "the carrier's freq reads the bus In wire",
    );
    assert!(
        !rdef.params.iter().any(|p| p.name.ends_with("/freq")),
        "the wired carrier bakes no freq param",
    );
}

#[test]
fn pure_bus_cycle_has_no_endpoints() {
    let mut g = Graph::default();
    let a = g.add_node(N::Bus(Bus::default()));
    let b = g.add_node(N::Bus(Bus::default()));
    let out = g.add_node(N::Out(Out::default()));
    for (src, dst) in [(a, b), (b, a), (b, out)] {
        g.add_edge(src, dst, Edge::new(0.into(), 0.into()));
    }

    let regions = derive_synthdefs(&g, 1, "head").unwrap();
    assert_eq!(regions.len(), 1);
    assert!(regions[0].bus_writes.is_empty());
    assert!(regions[0].bus_reads.is_empty());
}

#[test]
fn bus_cycle_is_rejected() {
    // Two regions read each other's buses, so no writer-before-reader order
    // exists and derivation reports the cycle. The `instance` module doc
    // covers the feedback limitation.
    let mut g = Graph::<N>::default();
    let l0 = g.add_node(lag());
    let l1 = g.add_node(lag());
    let b0 = g.add_node(N::Bus(Bus::default()));
    let b1 = g.add_node(N::Bus(Bus::default()));
    let o = g.add_node(N::Out(Out::default()));
    g.add_edge(l0, b0, Edge::new(0.into(), 0.into()));
    g.add_edge(b0, l1, Edge::new(0.into(), 0.into()));
    g.add_edge(l1, b1, Edge::new(0.into(), 0.into()));
    g.add_edge(b1, l0, Edge::new(0.into(), 0.into()));
    g.add_edge(l1, o, Edge::new(0.into(), 0.into()));

    assert!(matches!(
        derive_synthdefs(&g, 1, "head"),
        Err(DeriveError::BusCycle),
    ));
}

#[test]
fn no_boundary_graph_matches_single_def() {
    // Without a `~bus`, `derive_synthdefs` yields one region. Its def matches
    // the `derive_synthdef` def apart from the key-suffixed name. The key is
    // stable across unrelated non-dsp additions.
    let mut g = Graph::<N>::default();
    let s = g.add_node(sinosc());
    let l = g.add_node(lag());
    let o = g.add_node(N::Out(Out::default()));
    g.add_edge(s, l, Edge::new(0.into(), 0.into()));
    g.add_edge(l, o, Edge::new(0.into(), 0.into()));

    let regions = derive_synthdefs(&g, 1, "head").expect("derive");
    assert_eq!(regions.len(), 1);
    let single = derive_synthdef(&g, 1, "t").expect("derive");
    assert_eq!(
        format!("{:?}", regions[0].derived.def.units),
        format!("{:?}", single.def.units),
    );
    assert_eq!(
        format!("{:?}", regions[0].derived.def.params),
        format!("{:?}", single.def.params),
    );

    let key = regions[0].key;
    g.add_node(N::Other);
    let regions = derive_synthdefs(&g, 1, "head").expect("derive");
    assert_eq!(regions[0].key, key, "unrelated additions keep the key");
}

#[test]
fn split_regions_play_through_the_engine() {
    // `~sinosc -> ~bus -> ~out` end to end offline. Set each region's bus-index
    // param to a real private channel via `set_control` and spawn the writer
    // before the reader. The tone then crosses the boundary. Reversed spawn
    // order renders silence, since `In` reads only channels written earlier in
    // the node tree this block. The driver's topo placement exists for this
    // ordering requirement.
    let mut g = Graph::<N>::default();
    let s = g.add_node(sinosc());
    let b = g.add_node(N::Bus(Bus::default()));
    let o = g.add_node(N::Out(Out::default()));
    g.add_edge(s, b, Edge::new(0.into(), 0.into()));
    g.add_edge(b, o, Edge::new(0.into(), 0.into()));

    let opts = || Options {
        sample_rate: SR as f64,
        output_channels: 1,
        ..Options::default()
    };
    // The first private channel sits after the hardware output + input banks.
    let bus = (opts().output_channels + opts().input_channels) as f32;

    let regions = derive_synthdefs(&g, 1, "head").expect("derive");
    let (writer, reader) = (&regions[0], &regions[1]);

    let rms = |s: &[f32]| (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32).sqrt();
    let render = |world: &mut World, frames: usize| {
        let mut out = vec![0.0f32; frames];
        for block in out.chunks_mut(64) {
            world.fill(block, 1);
        }
        out
    };
    // Wire a region's bus-index param and ramp its fade gains to unity after
    // spawning. The synth spawns silent behind its baked fade 0.0 default.
    let wire = |controller: &mut plyphon::Controller,
                node: i32,
                bus: &gantz_plyphon::BusBinding,
                gains: &[gantz_plyphon::GainRef],
                channel: f32| {
        controller
            .set_control(node, bus.param, channel)
            .expect("set bus");
        for g in gains {
            controller.set_control(node, g.index, 1.0).expect("fade in");
        }
    };

    // Writer before reader. The tone crosses the bus.
    let (mut controller, _nrt, mut world) = engine(opts());
    controller.add_synthdef(writer.derived.def.clone());
    controller.add_synthdef(reader.derived.def.clone());
    let w = controller
        .synth_new(&writer.derived.def.name, ROOT_GROUP_ID, AddAction::Tail)
        .expect("writer");
    let r = controller
        .synth_new(&reader.derived.def.name, ROOT_GROUP_ID, AddAction::Tail)
        .expect("reader");
    wire(
        &mut controller,
        w,
        &writer.bus_writes[0],
        &writer.derived.gains,
        bus,
    );
    wire(
        &mut controller,
        r,
        &reader.bus_reads[0],
        &reader.derived.gains,
        bus,
    );
    let out = render(&mut world, SR as usize / 4);
    assert!(
        rms(&out) > 0.05,
        "tone must cross the bus: rms={}",
        rms(&out)
    );
    let (m220, m440) = (goertzel(&out, 220.0), goertzel(&out, 440.0));
    assert!(m220 > 5.0 * m440, "220 Hz dominant: {m220} vs {m440}");

    // Reader before writer. Silence, which documents the ordering requirement.
    let (mut controller, _nrt, mut world) = engine(opts());
    controller.add_synthdef(writer.derived.def.clone());
    controller.add_synthdef(reader.derived.def.clone());
    let r = controller
        .synth_new(&reader.derived.def.name, ROOT_GROUP_ID, AddAction::Tail)
        .expect("reader");
    let w = controller
        .synth_new(&writer.derived.def.name, ROOT_GROUP_ID, AddAction::Tail)
        .expect("writer");
    wire(
        &mut controller,
        w,
        &writer.bus_writes[0],
        &writer.derived.gains,
        bus,
    );
    wire(
        &mut controller,
        r,
        &reader.bus_reads[0],
        &reader.derived.gains,
        bus,
    );
    let out = render(&mut world, SR as usize / 4);
    assert!(
        rms(&out) < 1e-4,
        "a reader ordered before its writer hears silence: rms={}",
        rms(&out),
    );
}

/// Goertzel magnitude estimate at `freq` in Hz over mono `samples` sampled at [`SR`].
fn goertzel(samples: &[f32], freq: f32) -> f32 {
    let n = samples.len();
    let k = (0.5 + n as f32 * freq / SR).floor();
    let w = 2.0 * std::f32::consts::PI * k / n as f32;
    let coeff = 2.0 * w.cos();
    let (mut s1, mut s2) = (0.0f32, 0.0f32);
    for &x in samples {
        let s = x + coeff * s1 - s2;
        s2 = s1;
        s1 = s;
    }
    let power = s1 * s1 + s2 * s2 - coeff * s1 * s2;
    power.max(0.0).sqrt() / n as f32
}

#[test]
fn multi_fed_bus_sums_at_the_reader() {
    // Two `~sinosc` feed one `~bus`, read by `~out`. Each sine is its own
    // region, since they meet only at the boundary. The bus keeps only its cut
    // role. Each sine writes its own implicit endpoint bus. The reader emits
    // one `In` per endpoint and sums them after the reads.
    let mut g = Graph::<N>::default();
    let s0 = g.add_node(sinosc());
    let s1 = g.add_node(sinosc());
    let b = g.add_node(N::Bus(Bus::default()));
    let o = g.add_node(N::Out(Out::default()));
    g.add_edge(s0, b, Edge::new(0.into(), 0.into()));
    g.add_edge(s1, b, Edge::new(0.into(), 0.into()));
    g.add_edge(b, o, Edge::new(0.into(), 0.into()));

    let regions = derive_synthdefs(&g, 1, "head").expect("derive");
    assert_eq!(regions.len(), 3, "two writers + one reader");

    // Each writer emits one bus write keyed by the sine's own path and output
    // port, not by the `~bus`.
    for (region, s) in regions[..2].iter().zip([s0, s1]) {
        assert_eq!(region.bus_writes.len(), 1);
        let w = &region.bus_writes[0];
        assert_eq!(w.node_path, vec![s.index()]);
        assert_eq!(w.output, Some(0));
        assert_eq!(w.channels, 1);
        assert!(region.bus_reads.is_empty());
    }

    // The reader holds two `In`s in canonical endpoint order and one add.
    let reader = &regions[2];
    assert_eq!(reader.bus_reads.len(), 2);
    assert_eq!(reader.bus_reads[0].node_path, vec![s0.index()]);
    assert_eq!(reader.bus_reads[1].node_path, vec![s1.index()]);
    assert!(reader.bus_reads.iter().all(|r| r.output == Some(0)));
    let rdef = &reader.derived.def;
    assert_eq!(rdef.units.iter().filter(|u| u.name == "In").count(), 2);
    let adds: Vec<_> = rdef
        .units
        .iter()
        .filter(|u| u.name == "BinaryOpUGen" && u.special_index == 0)
        .collect();
    assert_eq!(adds.len(), 1, "the two bus reads sum after the `In`s");
    assert!(matches!(adds[0].rate, Rate::Audio));
}

#[test]
fn single_fed_bus_keeps_its_classic_shape_and_key() {
    // A single-summand `~bus` chain keeps the classic lowering. Its bindings
    // are bus-keyed with no endpoint port and its region keys are unchanged.
    // Existing patches then neither respawn nor sound different.
    let build = |extra_edge: bool| {
        let mut g = Graph::<N>::default();
        let s = g.add_node(sinosc());
        let b = g.add_node(N::Bus(Bus::default()));
        let o = g.add_node(N::Out(Out::default()));
        g.add_edge(s, b, Edge::new(0.into(), 0.into()));
        g.add_edge(b, o, Edge::new(0.into(), 0.into()));
        if extra_edge {
            // A second summand flips the boundary out of the classic case.
            let s1 = g.add_node(sinosc());
            g.add_edge(s1, b, Edge::new(0.into(), 0.into()));
        }
        (g, b)
    };
    let (g, b) = build(false);
    let regions = derive_synthdefs(&g, 1, "head").expect("derive");
    assert_eq!(regions.len(), 2);
    let (writer, reader) = (&regions[0], &regions[1]);
    assert_eq!(writer.bus_writes[0].node_path, vec![b.index()]);
    assert_eq!(writer.bus_writes[0].output, None, "classic bus identity");
    assert_eq!(reader.bus_reads[0].node_path, vec![b.index()]);
    assert_eq!(reader.bus_reads[0].output, None);

    // Adding a second summand re-keys the boundary's buses by endpoint.
    // Removing it again restores the classic keys.
    let (g2, _) = build(true);
    let regions2 = derive_synthdefs(&g2, 1, "head").expect("derive");
    assert_eq!(regions2.len(), 3);
    let reader2 = &regions2[2];
    assert!(reader2.bus_reads.iter().all(|r| r.output.is_some()));
    let (g3, _) = build(false);
    let regions3 = derive_synthdefs(&g3, 1, "head").expect("derive");
    assert_eq!(regions3[0].key, regions[0].key, "writer key is stable");
    assert_eq!(regions3[1].key, regions[1].key, "reader key is stable");
}
