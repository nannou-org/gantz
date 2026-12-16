//! Shared DSP graph analysis and region emission. Templates supply stage cuts
//! and expand instance feeds once the child outlet widths are known.

use std::cell::OnceCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

use gantz_core::node::graph::{Graph, NodeIx};
use petgraph::Direction;
use petgraph::unionfind::UnionFind;
use petgraph::visit::EdgeRef;
use plyphon::Rate;
use plyphon::synthdef::{InputRef, UnitSpec};

use super::{DeriveError, Derived, emit_nodes, finish, merged_pull_order};
use crate::dsp::{DspBuilder, FadeSink, Signal, ToNodeDsp};

pub(crate) type Source = (NodeIx, usize);
pub(crate) type Sources = HashMap<NodeIx, Vec<Vec<Source>>>;

/// Only a single-source chain has an explicit bus identity. All other
/// crossings use the output port of the source as their identity.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Endpoint {
    pub bus: Option<NodeIx>,
    pub src: Source,
}

pub(crate) struct Regions<'g, N> {
    pub graph: &'g Graph<N>,
    pub srcs: Sources,
    pub comp: HashMap<NodeIx, usize>,
    sinks: Vec<NodeIx>,
    aliases: HashMap<NodeIx, NodeIx>,
    boundaries: HashMap<NodeIx, OnceCell<Vec<Endpoint>>>,
}

pub(crate) enum Feed<K> {
    Wire(Source),
    Read(K),
}

pub(crate) struct BusUnit<K> {
    pub key: K,
    pub channels: usize,
    pub unit: usize,
    pub param: usize,
}

pub(crate) struct Emitted<K> {
    pub derived: Derived,
    pub writes: Vec<BusUnit<K>>,
    pub reads: Vec<BusUnit<K>>,
    sinks: Vec<Vec<usize>>,
}

impl<'g, N: ToNodeDsp> Regions<'g, N> {
    /// Join plain nodes connected by a DSP edge within one stage. Number
    /// components in node order regardless of the union representatives.
    pub fn new(
        graph: &'g Graph<N>,
        srcs: Sources,
        sinks: Vec<NodeIx>,
        stage: impl Fn(NodeIx) -> Option<usize>,
        boundary: impl Fn(NodeIx) -> bool,
    ) -> Self {
        let mut sets = UnionFind::new(graph.node_count());
        for (&n, inputs) in &srcs {
            let Some(level) = stage(n) else { continue };
            for &(s, _) in inputs.iter().flatten() {
                if stage(s) == Some(level) {
                    sets.union(n.index(), s.index());
                }
            }
        }
        let mut ids = HashMap::new();
        let mut comp = HashMap::new();
        let mut aliases = HashMap::new();
        let mut boundaries = HashMap::new();
        for n in graph.node_indices().filter(|n| srcs.contains_key(n)) {
            if boundary(n) {
                let bus = effective_bus(&srcs, &boundary, &mut aliases, n);
                boundaries.entry(bus).or_insert_with(OnceCell::new);
            } else if stage(n).is_some() {
                let next = ids.len();
                comp.insert(n, *ids.entry(sets.find(n.index())).or_insert(next));
            }
        }
        Self {
            graph,
            srcs,
            comp,
            sinks,
            aliases,
            boundaries,
        }
    }

    /// Visit buses in first-alias order. Once a mix has contributed its
    /// implicit writes, no later boundary can give them an earlier position.
    /// Share the walk to avoid expanding every prefix of a chain of mixes.
    pub fn write_candidates(&self) -> impl Iterator<Item = Endpoint> {
        let mut seen = HashSet::new();
        let mut expanded = HashSet::new();
        self.graph
            .node_indices()
            .filter_map(|n| self.aliases.get(&n).copied())
            .filter(move |&bus| seen.insert(bus))
            .flat_map(move |bus| self.expand(bus, &mut expanded))
    }

    /// Cache full expansions only for buses read by a consumer.
    pub fn endpoints(&self, src: Source) -> impl Iterator<Item = Endpoint> {
        let ends = self.aliases.get(&src.0).map(|&bus| {
            self.boundaries[&bus].get_or_init(|| self.expand(bus, &mut HashSet::new()))
        });
        ends.into_iter()
            .flatten()
            .copied()
            .chain(ends.is_none().then_some(Endpoint { bus: None, src }))
    }

    fn expand(&self, bus: NodeIx, visited: &mut HashSet<NodeIx>) -> Vec<Endpoint> {
        // A single-source bus can also feed a mix. Its explicit write is
        // distinct from the implicit write of its source through the mix.
        if let Some(&[src]) = self.srcs[&bus].first().map(Vec::as_slice)
            && !self.aliases.contains_key(&src.0)
        {
            return vec![Endpoint {
                bus: Some(bus),
                src,
            }];
        }
        let mut endpoints = Vec::new();
        let mut stack = vec![bus];
        while let Some(n) = stack.pop() {
            if !visited.insert(n) {
                continue;
            }
            for &src in self.srcs[&n].iter().flatten() {
                if let Some(&bus) = self.aliases.get(&src.0) {
                    stack.push(bus);
                } else {
                    endpoints.push(Endpoint { bus: None, src });
                }
            }
        }
        endpoints.sort_by_cached_key(|e| (self.graph[e.src.0].node_path(e.src.0.index()), e.src.1));
        endpoints
    }

    /// Emit sinks first in pull order, then any additional bus sources in
    /// write order. Each bus read materializes once, even in a repeated sum.
    pub fn emit<K: Clone + Eq + Hash, I: IntoIterator<Item = Feed<K>>>(
        &self,
        c: usize,
        out_channels: usize,
        writes: &[(K, Source)],
        widths: &mut HashMap<K, usize>,
        feeds: impl Fn(Source) -> I,
        param_at: impl Fn(&K) -> (Vec<usize>, String),
    ) -> Emitted<K> {
        let graph = self.graph;
        let mut seeds: Vec<_> = self
            .sinks
            .iter()
            .copied()
            .filter(|s| self.comp.get(s) == Some(&c))
            .collect();
        let sinks = seeds
            .iter()
            .map(|&s| graph[s].node_path(s.index()))
            .collect();
        seeds.extend(writes.iter().map(|&(_, (s, _))| s));
        let order = merged_pull_order(graph, &seeds, |n| self.comp.get(&n) == Some(&c));
        let mut builder = DspBuilder::new(out_channels);
        let mut reads = Vec::new();
        let mut in_signals: HashMap<K, Signal> = HashMap::new();
        let (outputs, shapes) = emit_nodes(
            graph,
            order,
            &self.srcs,
            &mut builder,
            |builder, outputs, summands| {
                summands
                    .iter()
                    .copied()
                    .flat_map(&feeds)
                    .filter_map(|feed| match feed {
                        Feed::Wire((s, port)) => outputs.get(&s)?.get(port).cloned(),
                        Feed::Read(key) => {
                            let signal = in_signals.entry(key).or_insert_with_key(|key| {
                                let channels = widths.get(key).copied().unwrap_or(1);
                                let (bus, signal) =
                                    read_bus(builder, key.clone(), param_at(key), channels);
                                reads.push(bus);
                                signal
                            });
                            Some(signal.clone())
                        }
                    })
                    .collect()
            },
        );

        let mut fades = HashMap::new();
        let mut bus_writes = Vec::with_capacity(writes.len());
        for (key, (src, port)) in writes {
            let sig = outputs
                .get(src)
                .and_then(|o| o.get(*port))
                .cloned()
                .unwrap_or_else(|| Signal::silent(1));
            let (path, label) = param_at(key);
            let fade = *fades
                .entry(path.clone())
                .or_insert_with(|| builder.push_fade_gain(&path, FadeSink::Bus));
            bus_writes.push(write_bus(
                &mut builder,
                key.clone(),
                &path,
                &label,
                fade,
                &sig,
            ));
            widths.insert(key.clone(), sig.width());
        }
        Emitted {
            derived: finish(builder, shapes, String::new()),
            writes: bus_writes,
            reads,
            sinks,
        }
    }
}

impl<K> Emitted<K> {
    /// Plain graphs hash paths and optional ports. Templates hash the full bus key.
    pub fn key(&self, hash_bus: impl Fn(&K, &mut DefaultHasher)) -> u64 {
        let mut h = DefaultHasher::new();
        for path in &self.sinks {
            (0u8, path).hash(&mut h);
        }
        for (role, buses) in [(1u8, &self.writes), (2u8, &self.reads)] {
            for bus in buses {
                role.hash(&mut h);
                hash_bus(&bus.key, &mut h);
            }
        }
        h.finish()
    }
}

fn read_bus<K>(
    builder: &mut DspBuilder,
    key: K,
    (path, label): (Vec<usize>, String),
    channels: usize,
) -> (BusUnit<K>, Signal) {
    let param = builder.push_control_param(&path, &label);
    let unit = builder.push_unit(UnitSpec::new(
        "In",
        Rate::Audio,
        vec![InputRef::Param(param)],
        channels,
    ));
    let bus = BusUnit {
        key,
        channels,
        unit: unit as usize,
        param: param as usize,
    };
    let signal = (0..channels as u32)
        .map(|output| InputRef::Unit { unit, output })
        .collect();
    (bus, signal)
}

fn write_bus<K>(
    builder: &mut DspBuilder,
    key: K,
    path: &[usize],
    label: &str,
    fade: InputRef,
    sig: &Signal,
) -> BusUnit<K> {
    let param = builder.push_control_param(path, label);
    let mut out_inputs = vec![InputRef::Param(param)];
    for ch in sig.channels() {
        let ch = builder.ensure_audio(ch);
        let mul = builder.push_unit(UnitSpec {
            name: "BinaryOpUGen".to_string(),
            rate: Rate::Audio,
            inputs: vec![ch, fade],
            num_outputs: 1,
            special_index: 2,
        });
        out_inputs.push(InputRef::Unit {
            unit: mul,
            output: 0,
        });
    }
    let unit = builder.push_unit(UnitSpec::new("Out", Rate::Audio, out_inputs, 0));
    BusUnit {
        key,
        channels: sig.width(),
        unit: unit as usize,
        param: param as usize,
    }
}

/// Follow only signal inputs from the seeds. Every accepted edge makes its
/// source reachable and contributes one summand, including duplicate edges.
pub(crate) fn resolved_sources<N: ToNodeDsp>(
    graph: &Graph<N>,
    seeds: &[NodeIx],
    n_inputs: impl Fn(NodeIx) -> usize,
    buffer_input: impl Fn(NodeIx, usize) -> bool,
    is_source: impl Fn(NodeIx) -> bool,
) -> Sources {
    let mut srcs = Sources::new();
    let mut stack = seeds.to_vec();
    while let Some(n) = stack.pop() {
        if srcs.contains_key(&n) {
            continue;
        }
        let mut inputs = vec![Vec::new(); n_inputs(n)];
        for edge in graph.edges_directed(n, Direction::Incoming) {
            let input = edge.weight().input.0 as usize;
            let s = edge.source();
            if input < inputs.len() && !buffer_input(n, input) && is_source(s) {
                inputs[input].push((s, edge.weight().output.0 as usize));
                stack.push(s);
            }
        }
        for summands in &mut inputs {
            summands.sort_by_cached_key(|&(s, port)| (graph[s].node_path(s.index()), port));
        }
        srcs.insert(n, inputs);
    }
    srcs
}

/// Cache every hop of a single-source chain. Each boundary is traversed at
/// most once, independent of the order in which its aliases are encountered.
fn effective_bus(
    srcs: &Sources,
    boundary: &impl Fn(NodeIx) -> bool,
    aliases: &mut HashMap<NodeIx, NodeIx>,
    mut bus: NodeIx,
) -> NodeIx {
    let mut path = Vec::new();
    loop {
        if let Some(&known) = aliases.get(&bus) {
            bus = known;
            break;
        }
        // A temporary self-alias terminates a pure boundary cycle.
        aliases.insert(bus, bus);
        let Some(&[(s, _)]) = srcs[&bus].first().map(Vec::as_slice) else {
            break;
        };
        if !boundary(s) {
            break;
        }
        path.push(bus);
        bus = s;
    }
    for alias in path {
        aliases.insert(alias, bus);
    }
    bus
}

/// Pull in the writers needed by the roots. Kahn's algorithm always takes
/// the lowest ready part, including when a newly ready reader sorts first.
pub(crate) fn part_order<P: Copy + Hash + Ord>(
    mut roots: Vec<P>,
    deps: &HashMap<P, HashSet<P>>,
) -> Result<Vec<P>, DeriveError> {
    let mut readers: HashMap<P, Vec<P>> = HashMap::new();
    let mut pending = HashMap::new();
    let mut ready = BTreeSet::new();
    while let Some(p) = roots.pop() {
        if pending.contains_key(&p) {
            continue;
        }
        let writers = deps.get(&p);
        let count = writers.map_or(0, HashSet::len);
        for &w in writers.into_iter().flatten() {
            readers.entry(w).or_default().push(p);
            roots.push(w);
        }
        pending.insert(p, count);
        if count == 0 {
            ready.insert(p);
        }
    }
    let mut order = Vec::with_capacity(pending.len());
    while let Some(p) = ready.pop_first() {
        order.push(p);
        for r in readers.get(&p).into_iter().flatten() {
            let count = pending.get_mut(r).expect("reachable reader");
            *count -= 1;
            if *count == 0 {
                ready.insert(*r);
            }
        }
    }
    if order.len() != pending.len() {
        return Err(DeriveError::BusCycle);
    }
    Ok(order)
}

#[cfg(test)]
mod tests {
    use gantz_core::edge::Edge;

    use super::{Graph, NodeIx, Regions, ToNodeDsp};
    use crate::compile::dsp_sources;
    use crate::{Bus, Out, UnitNode};

    #[test]
    fn write_order_visits_each_source_once_along_a_chain_of_mixes() {
        let sine = UnitNode::from_unit("SinOsc").unwrap();
        let bus = Bus::default();
        let out = Out::default();
        let mut g = Graph::<&dyn ToNodeDsp>::default();
        let mut mix = g.add_node(&sine);
        for _ in 0..128 {
            let next = g.add_node(&bus);
            let src = g.add_node(&sine);
            g.add_edge(mix, next, Edge::new(0.into(), 0.into()));
            g.add_edge(src, next, Edge::new(0.into(), 0.into()));
            mix = next;
        }
        let sink = g.add_node(&out);
        g.add_edge(mix, sink, Edge::new(0.into(), 0.into()));
        let boundary = |n: NodeIx| g[n].to_node_dsp().unwrap().is_boundary();
        let regions = Regions::new(
            &g,
            dsp_sources(&g, &[sink]),
            vec![sink],
            |n| (!boundary(n)).then_some(0),
            boundary,
        );

        assert_eq!(regions.endpoints((mix, 0)).count(), 129);
        assert_eq!(regions.write_candidates().count(), 129);
    }
}
