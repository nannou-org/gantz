//! Deriving a [`plyphon::SynthDef`] from a connected subgraph of [`NodeDsp`]
//! nodes.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

use petgraph::Direction;
use petgraph::visit::EdgeRef;
use plyphon::Rate;
use plyphon::synthdef::{InputRef, Param, SynthDef, UnitSpec};

use gantz_core::compile::pull_eval_order;
use gantz_core::node::Conns;
use gantz_core::node::graph::{Graph, NodeIx};

use self::region::{
    BusUnit, Endpoint, Feed, Regions, Source, Sources, part_order, resolved_sources,
};
use crate::dsp::{
    BufferBinding, DspBuilder, Finished, GainRef, NodeDsp, ParamBinding, PortShapes,
    ScopeOutBinding, Signal, ToNodeDsp, record_port_shapes, sum_signals,
};

pub(crate) mod region;

type Outputs = HashMap<NodeIx, Vec<Signal>>;

/// An error deriving a synthdef from a graph.
#[derive(Debug, thiserror::Error)]
pub enum DeriveError {
    /// The graph has no dsp sink, neither an `~out` output nor a `~scopeout`
    /// monitor, so there is nothing to root a synthdef at.
    #[error("no dsp sink (no `~out` output and no `~scopeout` monitor)")]
    NoSink,
    /// The `~bus` or instance boundaries form a cycle between parts, so there
    /// is no writer-before-reader order to derive or run them in. See the
    /// [`instance`](crate::instance) module docs.
    #[error("`~bus`/instance boundaries form a cycle between parts")]
    BusCycle,
    /// An instanced reference's target graph could not be resolved.
    #[error("unresolved instanced reference: {0}")]
    Unresolved(gantz_ca::ContentAddr),
    /// Instanced references form a cycle, a graph transitively instancing
    /// itself, so there is no finite template to derive.
    #[error("instanced references form a cycle through {0}")]
    RefCycle(gantz_ca::ContentAddr),
}

/// One side of a `~bus` boundary within a region's def. The bus unit's input
/// 0, the bus channel index, is a no-lag control param the driver sets to a
/// driver-allocated private bus via `set_control` after spawning. No def
/// mutation is involved, so [`structural_sig`] stays stable across
/// allocations.
#[derive(Clone, Debug)]
pub struct BusBinding {
    /// The `~bus` node's path, the driver's bus-allocation key. Consecutive
    /// buses alias, so a `~bus` fed directly by another `~bus` shares the
    /// upstream bus and reads name the effective upstream node's path.
    ///
    /// For an implicit endpoint bus this is the endpoint source node's path
    /// instead. See [`output`](Self::output).
    pub node_path: Vec<usize>,
    /// The bus's channel count, the boundary signal's width.
    pub channels: usize,
    /// The index within the def's `units` of the bus `Out` on the write side
    /// or `In` on the read side. Its input 0 is the bus-index param.
    pub unit: usize,
    /// The no-lag control param the driver sets to the allocated bus channel
    /// via `set_control` after spawning.
    pub param: usize,
    /// `None` for a classic single-writer `~bus`, keyed by the effective bus
    /// node. `Some(port)` for an implicit endpoint bus. When several summands
    /// feed a boundary, the `~bus` keeps only its cut role. Each transitive
    /// endpoint gets its own single-writer bus, keyed by the endpoint source's
    /// path and output port. Readers emit one `In` per endpoint and sum them.
    pub output: Option<usize>,
}

/// One region of a boundary-cut graph. It holds the derived synthdef with its
/// bindings, plus the buses its def writes and reads. [`derive_synthdefs`]
/// produces regions in region-DAG topological order, bus writers before their
/// readers. Their synths must take the same order in the node tree.
pub struct RegionDerived {
    /// A stable identity across re-derives, hashed from the region's sink and
    /// boundary node paths. The driver matches old and new regions by key for
    /// its per-region keep/replace decision.
    pub key: u64,
    /// The region's synthdef and its bindings.
    pub derived: Derived,
    /// The buses this region's def writes through patchable `Out` units.
    pub bus_writes: Vec<BusBinding>,
    /// The buses this region's def reads through patchable `In` units.
    pub bus_reads: Vec<BusBinding>,
}

/// The output of [`derive_synthdef`]. It holds the synthdef plus the bindings
/// the audio driver uses to bridge dsp node state and the running synth. A
/// [`ParamBinding`] pushes a dsp node's live value to a synth param via
/// `set_control`. A [`ScopeOutBinding`] routes a monitor's samples back into
/// node state.
pub struct Derived {
    /// The compiled synth definition.
    pub def: SynthDef,
    /// One binding per control param, in param-index order.
    pub params: Vec<ParamBinding>,
    /// One binding per `~scopeout` monitor.
    pub monitors: Vec<ScopeOutBinding>,
    /// The fade gains that gate the def's whole output. The driver ramps them
    /// on a crossfaded replacement.
    pub gains: Vec<GainRef>,
    /// One binding per buffer source in the def.
    pub buffers: Vec<BufferBinding>,
    /// The width and rate each dsp output port carried, for diagnostics.
    pub shapes: PortShapes,
}

/// Derive a [`SynthDef`] named `name` from a graph's DSP subgraph, fanning the
/// output across `out_channels` channels.
///
/// A dsp port carries a whole channel group, a [`Signal`]. An edge delivers
/// its source port's full group to the destination input, so channel width
/// flows forward through the derivation. Nodes see their input widths and
/// size their output groups accordingly.
///
/// A graph's dsp sinks are its `~out` outputs and its `~scopeout` monitors,
/// see [`is_output`](crate::NodeDsp::is_output) and
/// [`is_monitor`](crate::NodeDsp::is_monitor). A graph may have several of
/// each. Every sink seeds a pull over its dsp inputs in gantz_core's
/// [`pull_eval_order`], the same order Steel uses. The per-sink orders merge,
/// first occurrence wins. The merge preserves a valid topological order of
/// the whole DSP subgraph. Each node then emits its UGens via
/// [`NodeDsp::ugens`] once, threading its outputs into
/// its consumers' inputs. A signal feeding both `~out` and a `~scopeout`
/// therefore compiles into one shared unit chain.
///
/// Each sink's pull is seeded with its `n_dsp_inputs`, not `n_inputs`. A
/// control edge at a higher input index, such as `~out`'s gain, falls outside
/// the traversal. It is a Steel/state concern, not part of the dsp signal
/// graph. The same rule applies at interior nodes. Only nodes that feed a
/// sink transitively through dsp inputs contribute units, so a dsp chain
/// wired into a control input emits nothing. Dead units would add params the
/// driver drives and would churn [`structural_sig`]. A hybrid dsp input, see
/// [`NodeDsp::n_dsp_inputs`], is part of the
/// traversal. A dsp chain wired into it emits units and drives the input
/// directly. Its fallback param is only baked while no dsp source is
/// connected.
///
/// Nested graphs derive through a pre-derivation pass.
/// [`flatten`](crate::flatten()) resolves graph refs and splices their nodes
/// into a single flat graph. Each node carries its original nested path via
/// [`ToNodeDsp::node_path`].
///
/// Multiple edges into one dsp input sum. The input's value is the unity-gain
/// mix of every incoming edge via [`sum_signals`]. The result is as wide as
/// the widest summand, a mono summand broadcasts across every channel and a
/// narrower one contributes silence past its own width. Summands sort by
/// source node path and output port, so the derived def is independent of
/// edge insertion order. A single edge passes through unit-free.
///
/// Feedback cycles are not supported. See the [`instance`](crate::instance)
/// module docs.
pub fn derive_synthdef<N>(
    graph: &Graph<N>,
    out_channels: usize,
    name: impl Into<String>,
) -> Result<Derived, DeriveError>
where
    N: ToNodeDsp,
{
    let sinks = dsp_sinks(graph);
    if sinks.is_empty() {
        return Err(DeriveError::NoSink);
    }
    let sources = dsp_sources(graph, &sinks);
    let order = merged_pull_order(graph, &sinks, |n| sources.contains_key(&n));

    let mut builder = DspBuilder::new(out_channels);
    let (_, shapes) = emit_nodes(
        graph,
        order,
        &sources,
        &mut builder,
        |_, outputs, summands| {
            summands
                .iter()
                .filter_map(|&(s, port)| outputs.get(&s)?.get(port).cloned())
                .collect()
        },
    );
    Ok(finish(builder, shapes, name))
}

/// Emit DSP nodes once in pull order. The fused compiler uses direct wires.
/// Region compilers can also materialize bus reads before summing an input.
fn emit_nodes<N: ToNodeDsp>(
    graph: &Graph<N>,
    order: Vec<NodeIx>,
    sources: &Sources,
    builder: &mut DspBuilder,
    mut signals: impl FnMut(&mut DspBuilder, &Outputs, &[Source]) -> Vec<Signal>,
) -> (Outputs, PortShapes) {
    let mut outputs = Outputs::new();
    let mut shapes = PortShapes::new();

    for n in order {
        let Some(dsp) = graph[n].to_node_dsp() else {
            continue;
        };
        let mut inputs: Vec<Option<Signal>> = Vec::with_capacity(sources[&n].len());
        for (input_ix, summands) in sources[&n].iter().enumerate() {
            if dsp.is_buffer_input(input_ix) {
                let feed = buffer_feed(graph, n, input_ix);
                inputs.push(
                    feed.and_then(|src| emit_local(graph, src, builder, &mut outputs, &mut shapes)),
                );
                continue;
            }
            let sigs = signals(builder, &outputs, summands);
            // `None` iff no summand materialized a signal, for example an
            // unconnected input or a dangling `~unpack` port. Hybrid inputs
            // then fall back to their param, exactly when the Steel side
            // keeps it driven.
            inputs.push((!sigs.is_empty()).then(|| sum_signals(builder, &sigs)));
        }
        let path = graph[n].node_path(n.index());
        let outs = dsp.ugens(&path, &inputs, builder);
        debug_assert_eq!(
            outs.len(),
            dsp.n_dsp_outputs(),
            "a node must return one Signal per dsp output port",
        );
        record_port_shapes(&mut shapes, builder, &path, &outs);
        outputs.insert(n, outs);
    }
    (outputs, shapes)
}

fn finish(builder: DspBuilder, shapes: PortShapes, name: impl Into<String>) -> Derived {
    let Finished {
        def,
        params,
        monitors,
        gains,
        buffers,
    } = builder.finish(name);
    Derived {
        def,
        params,
        monitors,
        gains,
        buffers,
        shapes,
    }
}

/// Whether `d` is a sink. Outputs, monitors and buffer writers are sinks.
fn is_sink(d: &dyn NodeDsp) -> bool {
    d.is_output() || d.is_monitor() || d.is_writer()
}

/// Every dsp sink of `graph`. Writers come first, so a buffer write runs
/// before the reads in the same def.
pub(crate) fn dsp_sinks<N: ToNodeDsp>(graph: &Graph<N>) -> Vec<NodeIx> {
    let (mut writers, others): (Vec<NodeIx>, Vec<NodeIx>) = graph
        .node_indices()
        .filter(|&n| graph[n].to_node_dsp().is_some_and(is_sink))
        .partition(|&n| graph[n].to_node_dsp().is_some_and(|d| d.is_writer()));
    writers.extend(others);
    writers
}

/// Whether dsp input `input` of `n` takes a bufnum wire. See
/// [`NodeDsp::is_buffer_input`].
pub(crate) fn is_buffer_input<N: ToNodeDsp>(graph: &Graph<N>, n: NodeIx, input: usize) -> bool {
    graph[n]
        .to_node_dsp()
        .is_some_and(|d| d.is_buffer_input(input))
}

/// The buffer source port that feeds buffer input `input` of `n`, directly
/// or through `~bus` nodes. `None` unless each step has exactly one edge and
/// the chain ends at a buffer source.
fn buffer_feed<N: ToNodeDsp>(graph: &Graph<N>, n: NodeIx, input: usize) -> Option<(NodeIx, usize)> {
    let mut target = (n, input);
    let mut visited = HashSet::new();
    loop {
        let mut edges = graph
            .edges_directed(target.0, Direction::Incoming)
            .filter(|e| e.weight().input.0 as usize == target.1);
        let e = edges.next()?;
        if edges.next().is_some() {
            return None;
        }
        let s = e.source();
        let dsp = graph[s].to_node_dsp()?;
        if dsp.is_buffer_source() {
            return Some((s, e.weight().output.0 as usize));
        }
        if !dsp.is_boundary() || !visited.insert(s) {
            return None;
        }
        target = (s, 0);
    }
}

/// The signal at output `port` of buffer source `s` in the current def. The
/// first use emits the source and caches its outputs in `outputs`.
fn emit_local<N: ToNodeDsp>(
    graph: &Graph<N>,
    (s, port): (NodeIx, usize),
    builder: &mut DspBuilder,
    outputs: &mut Outputs,
    shapes: &mut PortShapes,
) -> Option<Signal> {
    if !outputs.contains_key(&s) {
        let dsp = graph[s].to_node_dsp()?;
        let path = graph[s].node_path(s.index());
        let outs = dsp.ugens(&path, &[], builder);
        record_port_shapes(shapes, builder, &path, &outs);
        outputs.insert(s, outs);
    }
    outputs.get(&s).and_then(|o| o.get(port)).cloned()
}

/// `pull_eval_order` masks only the seed inputs. Intersect its order with
/// this map to exclude feeds to control inputs at interior nodes too.
fn dsp_sources<N: ToNodeDsp>(graph: &Graph<N>, sinks: &[NodeIx]) -> Sources {
    resolved_sources(
        graph,
        sinks,
        |n| graph[n].to_node_dsp().map_or(0, |d| d.n_dsp_inputs()),
        |n, i| is_buffer_input(graph, n, i),
        |n| {
            graph[n]
                .to_node_dsp()
                .is_some_and(|d| !d.is_buffer_source())
        },
    )
}

/// Merge each sink's dsp-only pull-eval order into one topological order over
/// the nodes selected by `keep`. First occurrence wins. A filtered subsequence
/// of a topological order remains topological for the kept subgraph.
fn merged_pull_order<N: ToNodeDsp>(
    graph: &Graph<N>,
    seeds: &[NodeIx],
    keep: impl Fn(NodeIx) -> bool,
) -> Vec<NodeIx> {
    let mut order: Vec<NodeIx> = Vec::new();
    let mut seen: HashSet<NodeIx> = HashSet::new();
    for &seed in seeds {
        let n_dsp_in = graph[seed].to_node_dsp().map_or(0, |d| d.n_dsp_inputs());
        let conns = Conns::connected(n_dsp_in).expect("n_dsp_inputs within Conns::MAX");
        for n in pull_eval_order(graph, seed, conns) {
            if keep(n) && seen.insert(n) {
                order.push(n);
            }
        }
    }
    order
}

/// Derive one [`SynthDef`] per boundary-cut region of the graph's DSP
/// subgraph, in region-DAG topological order, bus writers before readers.
///
/// [`derive_synthdef`] fuses the whole DSP subgraph into a single def and
/// lowers boundary nodes as plain wires. This splits it at every cutting
/// `~bus` instead, see [`is_boundary`](crate::NodeDsp::is_boundary). Regions
/// are the connected components of the dsp-reachable subgraph over
/// non-boundary edges. A boundary between two regions lowers to an `Out` to
/// a private bus in the writer's def and an `In` in each reader's. Both carry
/// a no-lag bus-index control param the driver sets via `set_control` after
/// spawning, see [`BusBinding`]. Each region carries its own
/// [`structural_sig`], so an edit respawns only its own region's synth and
/// every other region's unit state survives untouched.
///
/// A boundary whose two sides share a region lowers to a plain wire. A
/// boundary fed directly by another boundary aliases it with no relay def
/// and no extra latency. An unconnected boundary contributes no summand. A
/// boundary fed by several summands keeps only its cut role. Each transitive
/// endpoint writes its own implicit single-writer bus. See
/// [`BusBinding::output`]. Every reader emits one `In` per endpoint and sums
/// them via [`sum_signals`], so mono broadcast reconciles on materialized
/// signals. A region is derived only if it feeds a sink transitively. Bus
/// writes are lifted to audio rate via [`DspBuilder::ensure_audio`] and
/// fade-gained via [`DspBuilder::push_fade_gain`]. Widths flow forward across
/// boundaries, hence the topological derivation order. Defs are named
/// `<name_prefix>-<region key>`.
pub fn derive_synthdefs<N>(
    graph: &Graph<N>,
    out_channels: usize,
    name_prefix: &str,
) -> Result<Vec<RegionDerived>, DeriveError>
where
    N: ToNodeDsp,
{
    let sinks = dsp_sinks(graph);
    if sinks.is_empty() {
        return Err(DeriveError::NoSink);
    }
    let sources = dsp_sources(graph, &sinks);
    let boundary = |n: NodeIx| graph[n].to_node_dsp().is_some_and(|d| d.is_boundary());
    let regions = Regions::new(
        graph,
        sources,
        sinks.clone(),
        |n| (!boundary(n)).then_some(0),
        boundary,
    );
    let comp = &regions.comp;
    let mut deps: HashMap<usize, HashSet<usize>> = HashMap::new();
    let mut cross_reads: HashMap<Endpoint, HashSet<usize>> = HashMap::new();
    for (&n, &reader) in comp {
        for &src in regions.srcs[&n].iter().flatten() {
            for endpoint in regions.endpoints(src) {
                let writer = comp[&endpoint.src.0];
                if writer != reader {
                    deps.entry(reader).or_default().insert(writer);
                    cross_reads.entry(endpoint).or_default().insert(reader);
                }
            }
        }
    }
    let order = part_order(sinks.iter().map(|s| comp[s]).collect(), &deps)?;
    let needed: HashSet<_> = order.iter().copied().collect();

    // The first boundary naming a bus fixes its write position, even when
    // another boundary aliases it or demands the same endpoint.
    let mut writes: HashMap<usize, Vec<_>> = HashMap::new();
    for endpoint in regions.boundary_endpoints() {
        if cross_reads
            .remove(&endpoint)
            .is_some_and(|readers| !readers.is_disjoint(&needed))
        {
            writes
                .entry(comp[&endpoint.src.0])
                .or_default()
                .push((endpoint, endpoint.src));
        }
    }

    let path = |e: &Endpoint| {
        let n = e.bus.unwrap_or(e.src.0);
        graph[n].node_path(n.index())
    };
    let binding = |b: BusUnit<Endpoint>| BusBinding {
        node_path: path(&b.key),
        channels: b.channels,
        unit: b.unit,
        param: b.param,
        output: b.key.bus.is_none().then_some(b.key.src.1),
    };
    let mut widths = HashMap::new();
    let mut result = Vec::with_capacity(order.len());
    for c in order {
        let emitted = regions.emit(
            c,
            out_channels,
            writes.get(&c).map(Vec::as_slice).unwrap_or_default(),
            &mut widths,
            |src| {
                regions.endpoints(src).map(move |e| {
                    if comp[&e.src.0] == c {
                        Feed::Wire(e.src)
                    } else {
                        Feed::Read(e)
                    }
                })
            },
            |e| {
                let label = if e.bus.is_some() {
                    "bus".to_string()
                } else {
                    format!("bus{}", e.src.1)
                };
                (path(e), label)
            },
        );
        let key = emitted.key(|e, h| {
            path(e).hash(h);
            if e.bus.is_none() {
                e.src.1.hash(h);
            }
        });
        let mut derived = emitted.derived;
        derived.def.name = format!("{name_prefix}-{key:016x}");
        result.push(RegionDerived {
            key,
            derived,
            bus_writes: emitted.writes.into_iter().map(binding).collect(),
            bus_reads: emitted.reads.into_iter().map(binding).collect(),
        });
    }
    Ok(result)
}

/// The content-addressed name for a def with the given [`structural_sig`].
///
/// It is purely a function of the def's structure, with no head or region
/// prefix. Structurally identical defs derived from different heads, or from
/// many instances of one child graph, collide by design. The audio driver's
/// per-name install refcounting then shares one installed def between them.
/// Names change exactly when the structure does.
pub fn content_def_name(sig: u64) -> String {
    format!("gantz-def-{sig:016x}")
}

/// A hash of a synthdef's structure, everything except parameter values.
///
/// Two synthdefs that differ only in their settable [`Param`] defaults share
/// a signature. The audio driver can then `set_control` those values on the
/// running synth rather than respawn it, which preserves phase. A change to
/// the unit graph, the wiring, a baked constant, or a param's name, rate or
/// lag changes the signature and forces a respawn.
pub fn structural_sig(def: &SynthDef) -> u64 {
    let mut h = DefaultHasher::new();
    def.units.len().hash(&mut h);
    for u in &def.units {
        hash_unit(&mut h, u);
    }
    def.params.len().hash(&mut h);
    for p in &def.params {
        hash_param_struct(&mut h, p);
    }
    h.finish()
}

fn hash_unit(h: &mut DefaultHasher, u: &UnitSpec) {
    u.name.hash(h);
    rate_tag(u.rate).hash(h);
    u.num_outputs.hash(h);
    u.special_index.hash(h);
    u.inputs.len().hash(h);
    for i in &u.inputs {
        hash_input(h, i);
    }
}

fn hash_input(h: &mut DefaultHasher, i: &InputRef) {
    match i {
        InputRef::Constant(c) => {
            0u8.hash(h);
            c.to_bits().hash(h);
        }
        InputRef::Param(p) => {
            1u8.hash(h);
            p.hash(h);
        }
        InputRef::Unit { unit, output } => {
            2u8.hash(h);
            unit.hash(h);
            output.hash(h);
        }
    }
}

/// Hash a param's structure, that is its name, rate, trigger flag and lag.
/// The default value is excluded since the driver sets it live via
/// `set_control`.
fn hash_param_struct(h: &mut DefaultHasher, p: &Param) {
    p.name.hash(h);
    rate_tag(p.rate).hash(h);
    p.is_trig.hash(h);
    p.lag.map(f32::to_bits).hash(h);
}

fn rate_tag(rate: Rate) -> u8 {
    match rate {
        Rate::Scalar => 0,
        Rate::Control => 1,
        Rate::Audio => 2,
        Rate::Demand => 3,
    }
}
