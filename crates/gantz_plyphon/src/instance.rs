//! Recursive synthdef template derivation for nested-graph instance
//! composition.
//!
//! A flat graph, the output of [`flatten`](crate::flatten::flatten), may
//! contain [`Flat::Instance`] markers. Each marker is an opaque reference to a
//! child graph whose DSP derives once into shared synthdefs and is wired per
//! instance via buses. The flat graph may also contain root [`Flat::Inlet`]
//! and [`Flat::Outlet`] markers that describe its own interface.
//! [`derive_template`] produces a [`GraphTemplate`], a topologically ordered
//! list of [`Part`]s plus the bus wiring between them. [`instantiate`] splices
//! a template and its child templates into a flat [`ResolvedPart`] list with
//! absolute paths. That list is the audio driver's input.
//!
//! # Def reuse
//!
//! One template is derived per [`VariantKey`]. The key combines the child's
//! content address, its connected-inlet widths, its consumed-outlet mask and
//! the engine's output channel count. Every instance of the same child at the
//! same shape, in any head, shares one [`GraphTemplate`] memoised in a
//! [`DefCache`]. Defs are named by structural content via
//! [`content_def_name`]. The driver's per-name install refcounting installs
//! each shared def once and spawns it per instance. Per-synth wiring is set
//! live via `set_control`.
//!
//! # Composition
//!
//! Defs never reference defs. Composition lives in the template's wiring
//! metadata, the [`BusKey`]s on region reads, region writes and instance
//! inlets. The driver realises them as buses. The child's body derives from
//! the committed child graph with child-local param names. That keeps
//! [`structural_sig`] and the def name stable across instances.
//! [`instantiate`] prefixes every binding path with the instance's absolute
//! path for the driver's param and scope sync.
//!
//! # Staging
//!
//! An instance's def runs as its own synth. A node that feeds an instance must
//! run before it and a node that reads it must run after it. A diamond such
//! as `src -> instance -> mix` plus `src -> mix` therefore cannot fuse `src`
//! and `mix` into one def. Each node is assigned a stage, the maximum over its
//! summand sources, bumped when crossing an instance. Regions are the
//! connected components within a stage. An edge that crosses stages or
//! regions lowers to an implicit [`BusKey::Src`] bus. It costs one bus and no
//! latency, since writers run before readers within a block. A cycle through
//! an instance has no such order and is rejected as [`DeriveError::BusCycle`].
//! Feedback across parts is not supported. See #293.
//!
//! # Summing
//!
//! Multiple edges into one dsp input sum via
//! [`sum_signals`](crate::dsp::sum_signals), as in [`derive_synthdefs`].
//! The consumer materializes the resolved signals, in-region wires and
//! bus `In`s alike, then sums them. A multi-fed instance inlet sums inside the
//! child template. The summand widths are part of the [`VariantKey`] and each
//! summand gets its own [`BusKey::IfaceIn`] bus. A multi-fed root outlet
//! exports one bus per summand in [`GraphTemplate::outlets`]. The enclosing
//! reader sums after its per-summand [`BusKey::InstOut`] `In`s.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use plyphon::synthdef::SynthDef;

use gantz_ca::ContentAddr;
use gantz_core::node::graph::{Graph, NodeIx};

use crate::compile::region::{
    BusUnit, Endpoint, Feed, Regions, Source, Sources, part_order, resolved_sources,
};
use crate::compile::{
    DeriveError, Derived, content_def_name, derive_synthdefs, dsp_sinks, is_buffer_input,
    structural_sig,
};
use crate::dsp::{
    Bindings, BufferBinding, ParamBinding, PortShapes, ScopeOutBinding, ToNodeDsp, with_bindings,
};
use crate::flatten::Flat;

/// A content-addressed shape identifying one template variant of a child
/// graph.
///
/// Every instance of the same child at the same inlet-width signature, outlet
/// consumption mask and engine width shares one [`GraphTemplate`]. An
/// unconnected inlet bakes as a constant in the child, so inlet connectivity
/// is part of the key. The outlet mask records which outlets are consumed
/// downstream.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct VariantKey {
    /// The referenced child graph's commit content address.
    pub child: ContentAddr,
    /// Per inlet, the width of each summand feeding it, in canonical order.
    /// An empty entry is an unconnected inlet. The child sums a multi-fed
    /// inlet's summands where the inlet is consumed.
    pub inlets: Vec<Vec<usize>>,
    /// Per outlet, `true` if some downstream node consumes it.
    pub outlets: Vec<bool>,
    /// The engine's output channel count. Sinks bake it in.
    pub out_channels: usize,
}

/// The identity of one bus within a template, on both its write and read
/// sides. The driver allocates exactly one bus per distinct absolute key, so
/// two sides naming the same key share a bus. [`instantiate`] makes keys
/// absolute.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum BusKey {
    /// An explicit `~bus` boundary, keyed by the effective bus node's path.
    /// Consecutive `~bus` nodes alias, as in [`derive_synthdefs`].
    Bus(Vec<usize>),
    /// An implicit endpoint bus carrying output `output` of the node at
    /// `path`. It is written where an edge crosses a region boundary, either
    /// a stage cut or an instance-inlet feed.
    Src {
        /// The source node's path.
        path: Vec<usize>,
        /// The source node's output port.
        output: usize,
    },
    /// One summand of an instance's consumed outlet. Never allocated directly.
    /// [`instantiate`] resolves it through the child template's
    /// [`outlets`](GraphTemplate::outlets) table to the bus carrying that
    /// summand's signal. A sourceless outlet falls back to an unwritten,
    /// silent bus. A reader emits one `In` per summand and sums.
    InstOut {
        /// The instance marker's path.
        path: Vec<usize>,
        /// The consumed outlet's index.
        outlet: usize,
        /// The summand's index within the outlet's exported buses.
        summand: usize,
    },
    /// One summand of the template's own `inlet`-th inlet. Resolved by
    /// [`instantiate`] to the enclosing graph's feeding bus for that summand.
    IfaceIn {
        /// The inlet's interface index.
        inlet: usize,
        /// The summand's index within the inlet's feeds, in the canonical
        /// order of [`VariantKey::inlets`].
        summand: usize,
    },
}

/// One side of a bus within a region's def. It names the `In` or `Out` unit
/// and the no-lag bus-index control param the driver sets via `set_control`
/// after spawning.
#[derive(Clone, Debug)]
pub struct TemplateBus {
    /// The bus's identity, with template-relative paths.
    pub key: BusKey,
    /// The bus's channel count, the boundary signal's width.
    pub channels: usize,
    /// The index within the def's `units` of the bus `Out` on the write side
    /// or `In` on the read side. Its input 0 is the bus-index param.
    pub unit: usize,
    /// The no-lag control param the driver sets to the allocated bus channel.
    pub param: usize,
}

with_bindings! {
    /// One region of a template. A region is a connected component of DSP nodes
    /// within a stage, derived as its own synthdef, plus the buses its def writes
    /// and reads. Binding paths are template-relative. [`instantiate`] absolutizes
    /// them.
    pub struct TemplateRegion {
        /// A stable template-relative identity across re-derives, hashed from the
        /// region's sink paths and bus keys. [`instantiate`] combines it with the
        /// instance path prefix for the driver's keep/replace decision.
        pub key: u64,
        /// The def's [`structural_sig`]. The def name is [`content_def_name`] of
        /// it.
        pub sig: u64,
        /// The region's synthdef, shared by every instance of the template.
        pub def: Arc<SynthDef>,
        /// The buses this region's def writes.
        pub bus_writes: Vec<TemplateBus>,
        /// The buses this region's def reads.
        pub bus_reads: Vec<TemplateBus>,
        /// The width and rate each dsp output port carried, keyed by
        /// template-relative node path, for diagnostics.
        pub shapes: PortShapes,
    }
}

/// One part of a [`GraphTemplate`].
pub enum Part {
    /// A derived region synthdef.
    Region(TemplateRegion),
    /// An instanced nested-graph ref, wiring a shared child variant via buses.
    Instance(InstancePart),
}

/// An instance's identity and wiring within its template. The child's own
/// `In`/`Out` units live in the child template's regions. This records which
/// enclosing bus feeds each connected inlet.
pub struct InstancePart {
    /// The instance marker's template-relative path. It is the instance's
    /// identity for keep/replace and bus resolution.
    pub path: Vec<usize>,
    /// The variant this instance instantiates. It keys the shared template.
    pub variant: VariantKey,
    /// Per inlet, the template-relative key of the bus feeding each summand,
    /// in canonical order. An empty entry is an unconnected inlet.
    pub inlet_keys: Vec<Vec<BusKey>>,
}

/// A derived template. Its parts are in topological order, bus writers before
/// readers. Its outlet table lets a parent nest it.
pub struct GraphTemplate {
    /// The parts, in bus-writer-before-reader topological order.
    pub parts: Vec<Part>,
    /// Per outlet, the template-relative key and width of the bus carrying
    /// each of the outlet's summands, in canonical order. An empty entry is an
    /// unconsumed or sourceless outlet. A parent's read of the instance's
    /// outlet resolves through this table in [`instantiate`]. An outlet fed by
    /// a nested instance or passed through from an inlet therefore aliases
    /// the underlying buses with no relay def. A multi-fed outlet exports one
    /// bus per summand and the enclosing reader sums.
    pub outlets: Vec<Vec<(BusKey, usize)>>,
}

impl GraphTemplate {
    /// The direct child variants to keep for [`instantiate`]. Pass these to
    /// [`DefCache::retain_reachable`] for each live head.
    pub fn child_variants(&self) -> impl Iterator<Item = &VariantKey> {
        self.parts.iter().filter_map(|part| match part {
            Part::Instance(instance) => Some(&instance.variant),
            Part::Region(_) => None,
        })
    }
}

/// A memoised cache of derived child templates, keyed by [`VariantKey`].
#[derive(Default)]
pub struct DefCache(HashMap<VariantKey, Arc<GraphTemplate>>);

impl DefCache {
    /// An empty cache.
    pub fn new() -> Self {
        Self::default()
    }

    /// Look up a cached template by variant key.
    pub fn get(&self, key: &VariantKey) -> Option<Arc<GraphTemplate>> {
        self.0.get(key).cloned()
    }

    /// Insert a derived template.
    pub fn insert(&mut self, key: VariantKey, t: Arc<GraphTemplate>) {
        self.0.insert(key, t);
    }

    /// Discard variants unreachable from `roots`. Include the direct children
    /// of every template that will be instantiated again with this cache.
    /// Descendants of each retained variant stay cached even on a cache hit.
    pub fn retain_reachable<'a>(&mut self, roots: impl IntoIterator<Item = &'a VariantKey>) {
        fn keep(key: &VariantKey, old: &mut DefCache, live: &mut DefCache) {
            // Moving the entry marks it visited without cloning its key.
            if let Some((key, template)) = old.0.remove_entry(key) {
                for child in template.child_variants() {
                    keep(child, old, live);
                }
                live.insert(key, template);
            }
        }

        let mut live = Self::new();
        for root in roots {
            keep(root, self, &mut live);
        }
        *self = live;
    }

    /// The number of cached variants.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether the cache holds no variants.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Resolves a child content address to its committed, flattened graph for
/// recursive [`derive_template`]. `None` surfaces as
/// [`DeriveError::Unresolved`].
pub type InstanceResolve<'g, N> = dyn Fn(&ContentAddr) -> Option<&'g Graph<Flat<N>>> + 'g;

with_bindings! {
    /// A part with its absolute path resolved. This is the driver's input.
    ///
    /// [`instantiate`] produces it. Instances dissolve into their child
    /// template's regions, spawned per instance from the shared def, so only
    /// region parts remain, in global bus-writer-before-reader order.
    pub struct ResolvedPart {
        /// The part's keep/replace identity, the template region key combined
        /// with the instance path prefix. It is stable across re-derives while
        /// the part's sinks and wiring shape stay put.
        pub key: u64,
        /// The def's [`structural_sig`].
        pub sig: u64,
        /// The shared, content-named synthdef.
        pub def: Arc<SynthDef>,
        /// The buses this part's synth writes (absolute keys).
        pub bus_writes: Vec<ResolvedBus>,
        /// The buses this part's synth reads (absolute keys).
        pub bus_reads: Vec<ResolvedBus>,
        /// The width and rate each dsp output port carried, keyed by absolute
        /// node path, for diagnostics.
        pub shapes: PortShapes,
    }
}

/// A [`TemplateBus`] with its key made absolute.
#[derive(Clone, Debug)]
pub struct ResolvedBus {
    /// The bus's absolute identity, the driver's allocation key.
    pub key: BusKey,
    /// The bus's channel count.
    pub channels: usize,
    /// The def-local index of the bus `In`/`Out` unit.
    pub unit: usize,
    /// The def-local no-lag control param carrying the bus index.
    pub param: usize,
}

/// How a flat vertex participates in derivation.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// A DSP node that joins a region.
    Plain,
    /// A `~bus` boundary.
    Boundary,
    /// A buffer source. It joins no region and feeds no summand. Each region
    /// that reads it emits it itself.
    Local,
    /// An instance marker with its inlet count.
    Instance(usize),
    Inlet(usize),
    Outlet,
}

/// Ready regions precede ready instances. Both break ties in node order.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum PartId {
    Region(usize),
    Instance(NodeIx),
}

struct TemplateCtx<'g, N> {
    regions: Regions<'g, Flat<N>>,
    kind: HashMap<NodeIx, Kind>,
    inlets: &'g [Vec<usize>],
    inlet_paths: HashMap<usize, Vec<usize>>,
    outlet_ixs: HashMap<usize, NodeIx>,
    // Filled in part order before any reader expands an instance outlet.
    out_summands: HashMap<Source, usize>,
}

struct Plan {
    order: Vec<PartId>,
    writes: HashMap<usize, Vec<(BusKey, Source)>>,
}

/// Derive a [`GraphTemplate`] for `graph`, recursing into instance children
/// per `resolve` and memoising them in `cache`.
///
/// The head graph is the degenerate case. Its root inlet and outlet markers
/// are all unconnected, so stray boundaries lower to silence. When the graph
/// contains no markers at all, this delegates to [`derive_synthdefs`] and
/// re-shapes its regions, renamed to content def names.
pub fn derive_template<N>(
    graph: &Graph<Flat<N>>,
    out_channels: usize,
    resolve: &InstanceResolve<'_, N>,
    cache: &mut DefCache,
) -> Result<GraphTemplate, DeriveError>
where
    N: ToNodeDsp,
{
    let (n_inlets, n_outlets) = iface_arity(graph);
    let inlets = vec![Vec::new(); n_inlets];
    let outlets = vec![false; n_outlets];
    let mut deriving = Vec::new();
    derive_parts(
        graph,
        out_channels,
        &inlets,
        &outlets,
        resolve,
        cache,
        &mut deriving,
    )
}

/// The number of root inlet/outlet markers in a flat graph.
fn iface_arity<N>(graph: &Graph<Flat<N>>) -> (usize, usize) {
    let mut n_in = 0;
    let mut n_out = 0;
    for n in graph.node_indices() {
        match &graph[n] {
            Flat::Inlet { .. } => n_in += 1,
            Flat::Outlet { .. } => n_out += 1,
            _ => {}
        }
    }
    (n_in, n_out)
}

/// Whether the child committed at `ca` transitively contains a DSP sink. An
/// instance of such a child is itself a sink. It produces audio through the
/// child's own `~out` or `~scopeout` with no parent wiring.
fn child_has_sink<N>(
    ca: &ContentAddr,
    resolve: &InstanceResolve<'_, N>,
    memo: &mut HashMap<ContentAddr, bool>,
    stack: &mut Vec<ContentAddr>,
) -> Result<bool, DeriveError>
where
    N: ToNodeDsp,
{
    if let Some(&known) = memo.get(ca) {
        return Ok(known);
    }
    if stack.contains(ca) {
        // A ref cycle cannot introduce a sink its members do not already
        // contain. The cycle itself errors if such an instance ever derives.
        return Ok(false);
    }
    let graph = resolve(ca).ok_or(DeriveError::Unresolved(*ca))?;
    stack.push(*ca);
    let mut has = !dsp_sinks(graph).is_empty();
    if !has {
        for n in graph.node_indices() {
            if let Flat::Instance { child_ca, .. } = &graph[n] {
                if child_has_sink(child_ca, resolve, memo, stack)? {
                    has = true;
                    break;
                }
            }
        }
    }
    stack.pop();
    memo.insert(*ca, has);
    Ok(has)
}

fn template_region(
    key: u64,
    mut derived: Derived,
    bus_writes: Vec<TemplateBus>,
    bus_reads: Vec<TemplateBus>,
) -> TemplateRegion {
    let sig = structural_sig(&derived.def);
    derived.def.name = content_def_name(sig);
    with_bindings!(TemplateRegion {
        key,
        sig,
        def: Arc::new(derived.def),
        bus_writes,
        bus_reads,
        shapes: derived.shapes,
        ..derived
    })
}

/// The template derivation. It classifies vertices, computes reach, assigns
/// stages, cuts per-stage regions, orders the part DAG and derives each part
/// with its bus wiring. `inlets` and `outlets_consumed` describe the
/// interface shape the enclosing graph observes. For the head they are all
/// unconnected and unconsumed.
fn derive_parts<N>(
    graph: &Graph<Flat<N>>,
    out_channels: usize,
    inlets: &[Vec<usize>],
    outlets_consumed: &[bool],
    resolve: &InstanceResolve<'_, N>,
    cache: &mut DefCache,
    deriving: &mut Vec<ContentAddr>,
) -> Result<GraphTemplate, DeriveError>
where
    N: ToNodeDsp,
{
    // Fast path. A graph with no markers is exactly `derive_synthdefs`,
    // re-shaped with content def names.
    let any_marker = graph
        .node_indices()
        .any(|n| !matches!(&graph[n], Flat::Node { .. }));
    if !any_marker {
        let regions = derive_synthdefs(graph, out_channels, "gantz")?;
        let parts = regions
            .into_iter()
            .map(|r| {
                let to_template = |b: crate::compile::BusBinding| TemplateBus {
                    key: match b.output {
                        None => BusKey::Bus(b.node_path),
                        Some(output) => BusKey::Src {
                            path: b.node_path,
                            output,
                        },
                    },
                    channels: b.channels,
                    unit: b.unit,
                    param: b.param,
                };
                Part::Region(template_region(
                    r.key,
                    r.derived,
                    r.bus_writes.into_iter().map(to_template).collect(),
                    r.bus_reads.into_iter().map(to_template).collect(),
                ))
            })
            .collect();
        return Ok(GraphTemplate {
            parts,
            outlets: Vec::new(),
        });
    }

    let (mut ctx, seeds) = analyse(graph, inlets, outlets_consumed, resolve)?;
    let Plan { order, writes } = plan(&ctx, &seeds)?;
    let mut widths = HashMap::new();
    for (inlet, ws) in inlets.iter().enumerate() {
        for (summand, &w) in ws.iter().enumerate() {
            widths.insert(BusKey::IfaceIn { inlet, summand }, w);
        }
    }
    let mut parts = Vec::with_capacity(order.len());
    for p in order {
        parts.push(match p {
            PartId::Region(c) => Part::Region(derive_region(
                &ctx,
                out_channels,
                c,
                writes.get(&c).map(Vec::as_slice).unwrap_or_default(),
                &mut widths,
            )),
            PartId::Instance(inst) => Part::Instance(derive_instance(
                &mut ctx,
                inst,
                out_channels,
                resolve,
                cache,
                deriving,
                &mut widths,
            )?),
        });
    }
    let outlets = outlets_consumed
        .iter()
        .enumerate()
        .map(|(j, &consumed)| {
            if !consumed {
                return Vec::new();
            }
            let Some(o) = ctx.outlet_ixs.get(&j) else {
                return Vec::new();
            };
            interface_buses(&ctx, &ctx.regions.srcs[o][0], &widths).collect()
        })
        .collect();
    Ok(GraphTemplate { parts, outlets })
}

fn analyse<'g, N: ToNodeDsp>(
    graph: &'g Graph<Flat<N>>,
    inlets: &'g [Vec<usize>],
    outlets_consumed: &[bool],
    resolve: &InstanceResolve<'_, N>,
) -> Result<(TemplateCtx<'g, N>, Vec<NodeIx>), DeriveError> {
    let sinks = dsp_sinks(graph);
    let mut seeds = sinks.clone();
    let mut memo = HashMap::new();
    let mut stack = Vec::new();
    let mut kind: HashMap<NodeIx, Kind> = HashMap::new();
    let mut inlet_paths: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut outlet_ixs: HashMap<usize, NodeIx> = HashMap::new();
    for n in graph.node_indices() {
        match &graph[n] {
            Flat::Node { node, .. } => {
                if let Some(dsp) = node.to_node_dsp() {
                    let k = if dsp.is_boundary() {
                        Kind::Boundary
                    } else if dsp.is_buffer_source() {
                        Kind::Local
                    } else {
                        Kind::Plain
                    };
                    kind.insert(n, k);
                }
            }
            Flat::Instance {
                n_inlets, child_ca, ..
            } => {
                kind.insert(n, Kind::Instance(*n_inlets));
                if child_has_sink(child_ca, resolve, &mut memo, &mut stack)? {
                    seeds.push(n);
                }
            }
            Flat::Inlet { index, path } => {
                kind.insert(n, Kind::Inlet(*index));
                inlet_paths.insert(*index, path.clone());
            }
            Flat::Outlet { index, .. } => {
                kind.insert(n, Kind::Outlet);
                outlet_ixs.insert(*index, n);
            }
        }
    }
    let n_dsp_in = |n: NodeIx| -> usize {
        match kind.get(&n) {
            Some(Kind::Plain | Kind::Boundary) => {
                graph[n].to_node_dsp().map_or(0, |d| d.n_dsp_inputs())
            }
            Some(Kind::Instance(n_in)) => *n_in,
            Some(Kind::Outlet) => 1,
            _ => 0,
        }
    };
    // Whether dsp input `ix` of `n` is a buffer input. Its feed resolves per
    // region through `buffer_feed`, never through reach or summands.
    let buffer_in = |n: NodeIx, ix: usize| -> bool {
        kind.get(&n) == Some(&Kind::Plain) && is_buffer_input(graph, n, ix)
    };
    // Whether a vertex can source a signal. Outlets never do.
    let is_source_kind = |n: NodeIx| -> bool {
        matches!(
            kind.get(&n),
            Some(Kind::Plain)
                | Some(Kind::Boundary)
                | Some(Kind::Instance(..))
                | Some(Kind::Inlet(_))
        )
    };

    for (j, &consumed) in outlets_consumed.iter().enumerate() {
        if consumed && let Some(&o) = outlet_ixs.get(&j) {
            seeds.push(o);
        }
    }
    if seeds.is_empty() {
        return Err(DeriveError::NoSink);
    }

    let srcs = resolved_sources(graph, &seeds, n_dsp_in, buffer_in, is_source_kind);
    let stage = stages(&srcs, &kind)?;
    let regions = Regions::new(
        graph,
        srcs,
        sinks,
        |n| (kind[&n] == Kind::Plain).then(|| stage[&n]),
        |n| kind[&n] == Kind::Boundary,
    );
    let ctx = TemplateCtx {
        regions,
        kind,
        inlets,
        inlet_paths,
        outlet_ixs,
        out_summands: HashMap::new(),
    };
    Ok((ctx, seeds))
}

/// Only a cycle through an instance makes staging impossible. All other
/// members of a strongly connected component share a stage.
fn stages(
    srcs: &Sources,
    kind: &HashMap<NodeIx, Kind>,
) -> Result<HashMap<NodeIx, usize>, DeriveError> {
    let mut temp = petgraph::graph::DiGraph::<NodeIx, (), usize>::default();
    let mut to_temp: HashMap<NodeIx, petgraph::graph::NodeIndex<usize>> = HashMap::new();
    let mut ordered: Vec<NodeIx> = srcs.keys().copied().collect();
    ordered.sort();
    for &n in &ordered {
        to_temp.insert(n, temp.add_node(n));
    }
    for &n in &ordered {
        for &(s, _) in srcs[&n].iter().flatten() {
            temp.add_edge(to_temp[&s], to_temp[&n], ());
        }
    }
    let sccs = petgraph::algo::tarjan_scc(&temp);
    let mut scc_of: HashMap<NodeIx, usize> = HashMap::new();
    for (i, scc) in sccs.iter().enumerate() {
        for &t in scc {
            scc_of.insert(temp[t], i);
        }
    }
    let mut stage: HashMap<NodeIx, usize> = HashMap::new();
    let mut scc_stage: HashMap<usize, usize> = HashMap::new();
    // `tarjan_scc` returns SCCs in reverse topological order.
    for (i, scc) in sccs.iter().enumerate().rev() {
        let cyclic = scc.len() > 1
            || scc
                .iter()
                .any(|&t| srcs[&temp[t]].iter().flatten().any(|&(s, _)| s == temp[t]));
        if cyclic
            && scc
                .iter()
                .any(|&t| matches!(kind.get(&temp[t]), Some(Kind::Instance(..))))
        {
            return Err(DeriveError::BusCycle);
        }
        let mut s = 0;
        for &t in scc {
            let n = temp[t];
            for &(src, _) in srcs[&n].iter().flatten() {
                let src_scc = scc_of[&src];
                if src_scc != i {
                    let bump = usize::from(matches!(kind.get(&src), Some(Kind::Instance(..))));
                    s = s.max(scc_stage[&src_scc] + bump);
                }
            }
        }
        scc_stage.insert(i, s);
        for &t in scc {
            stage.insert(temp[t], s);
        }
    }
    Ok(stage)
}

fn part_of<N>(ctx: &TemplateCtx<'_, N>, n: NodeIx) -> Option<PartId> {
    match ctx.kind[&n] {
        Kind::Plain => Some(PartId::Region(ctx.regions.comp[&n])),
        Kind::Instance(_) => Some(PartId::Instance(n)),
        _ => None,
    }
}

fn region_bus<N>(ctx: &TemplateCtx<'_, N>, endpoint: Endpoint) -> BusKey {
    let graph = ctx.regions.graph;
    match endpoint.bus {
        Some(b) => BusKey::Bus(graph[b].path().to_vec()),
        None => BusKey::Src {
            path: graph[endpoint.src.0].path().to_vec(),
            output: endpoint.src.1,
        },
    }
}

/// Each consumed outlet requires its writers directly. Other consumers add
/// dependencies to the part DAG. An instance always owns all its summands,
/// even before the child template has determined their number.
fn plan<N: ToNodeDsp>(ctx: &TemplateCtx<'_, N>, seeds: &[NodeIx]) -> Result<Plan, DeriveError> {
    let mut roots: Vec<_> = seeds.iter().filter_map(|&s| part_of(ctx, s)).collect();
    let mut deps: HashMap<PartId, HashSet<PartId>> = HashMap::new();
    let mut writes: HashMap<usize, Vec<(BusKey, Source)>> = HashMap::new();
    // The first consumer to demand a write fixes its position in the def.
    for n in ctx.regions.graph.node_indices() {
        let Some(inputs) = ctx.regions.srcs.get(&n) else {
            continue;
        };
        let reader = part_of(ctx, n);
        if reader.is_none() && ctx.kind[&n] != Kind::Outlet {
            continue;
        }
        for &src in inputs.iter().flatten() {
            for endpoint in ctx.regions.endpoints(src) {
                let Some(writer) = part_of(ctx, endpoint.src.0) else {
                    continue;
                };
                if let Some(r) = reader {
                    if r == writer {
                        continue;
                    }
                    deps.entry(r).or_default().insert(writer);
                } else {
                    roots.push(writer);
                }
                if let PartId::Region(c) = writer {
                    let key = region_bus(ctx, endpoint);
                    let list = writes.entry(c).or_default();
                    if !list.iter().any(|(k, _)| *k == key) {
                        list.push((key, endpoint.src));
                    }
                }
            }
        }
    }
    Ok(Plan {
        order: part_order(roots, &deps)?,
        writes,
    })
}

/// A boundary retains its identity only for a plain source. Instance and
/// interface buses pass through it without a relay synth.
fn feeds<N: ToNodeDsp>(
    ctx: &TemplateCtx<'_, N>,
    src: Source,
    at: Option<usize>,
) -> Vec<Feed<BusKey>> {
    let mut result = Vec::new();
    for endpoint in ctx.regions.endpoints(src) {
        let (s, port) = endpoint.src;
        match ctx.kind[&s] {
            Kind::Plain if at == Some(ctx.regions.comp[&s]) => {
                result.push(Feed::Wire(endpoint.src))
            }
            Kind::Plain => result.push(Feed::Read(region_bus(ctx, endpoint))),
            Kind::Instance(_) => {
                // An unconnected outlet still reads one silent bus.
                let count = ctx
                    .out_summands
                    .get(&endpoint.src)
                    .copied()
                    .unwrap_or(1)
                    .max(1);
                for summand in 0..count {
                    result.push(Feed::Read(BusKey::InstOut {
                        path: ctx.regions.graph[s].path().to_vec(),
                        outlet: port,
                        summand,
                    }));
                }
            }
            Kind::Inlet(inlet) => {
                for summand in 0..ctx.inlets.get(inlet).map_or(0, Vec::len) {
                    result.push(Feed::Read(BusKey::IfaceIn { inlet, summand }));
                }
            }
            Kind::Boundary | Kind::Outlet | Kind::Local => {}
        }
    }
    result
}

/// Root outlets and instance inlets have no region of their own. All their
/// feeds come from external buses.
fn interface_buses<N: ToNodeDsp>(
    ctx: &TemplateCtx<'_, N>,
    summands: &[Source],
    widths: &HashMap<BusKey, usize>,
) -> impl Iterator<Item = (BusKey, usize)> {
    summands
        .iter()
        .flat_map(|&src| feeds(ctx, src, None))
        .filter_map(|f| match f {
            Feed::Read(key) => {
                let width = widths.get(&key).copied().unwrap_or(1);
                Some((key, width))
            }
            Feed::Wire(_) => None,
        })
}

fn derive_region<N: ToNodeDsp>(
    ctx: &TemplateCtx<'_, N>,
    out_channels: usize,
    c: usize,
    writes: &[(BusKey, Source)],
    widths: &mut HashMap<BusKey, usize>,
) -> TemplateRegion {
    let emitted = ctx.regions.emit(
        c,
        out_channels,
        writes,
        widths,
        |src| feeds(ctx, src, Some(c)),
        |key| match key {
            BusKey::Bus(path) => (path.clone(), "bus".to_string()),
            BusKey::Src { path, output } => (path.clone(), format!("bus{output}")),
            BusKey::InstOut {
                path,
                outlet,
                summand,
            } => (
                path.clone(),
                summand_label(&format!("out{outlet}-bus"), *summand),
            ),
            BusKey::IfaceIn { inlet, summand } => (
                ctx.inlet_paths.get(inlet).cloned().unwrap_or_default(),
                summand_label("bus", *summand),
            ),
        },
    );
    let key = emitted.key(Hash::hash);
    let binding = |b: BusUnit<BusKey>| TemplateBus {
        key: b.key,
        channels: b.channels,
        unit: b.unit,
        param: b.param,
    };
    template_region(
        key,
        emitted.derived,
        emitted.writes.into_iter().map(binding).collect(),
        emitted.reads.into_iter().map(binding).collect(),
    )
}

/// Derive one instance's part. Build its [`VariantKey`] from the widths its
/// inlet feeds carry and the outlets its consumers demand. Recursively derive
/// the child template, cached by variant, and record the inlet wiring.
fn derive_instance<N>(
    ctx: &mut TemplateCtx<'_, N>,
    inst: NodeIx,
    out_channels: usize,
    resolve: &InstanceResolve<'_, N>,
    cache: &mut DefCache,
    deriving: &mut Vec<ContentAddr>,
    port_width: &mut HashMap<BusKey, usize>,
) -> Result<InstancePart, DeriveError>
where
    N: ToNodeDsp,
{
    let graph = ctx.regions.graph;
    let srcs = &ctx.regions.srcs;
    let Flat::Instance {
        path,
        child_ca,
        n_outlets,
        ..
    } = &graph[inst]
    else {
        unreachable!("derive_instance called on a non-instance");
    };
    let path = path.clone();
    let child_ca = *child_ca;

    let (inlet_keys, inlet_widths) = srcs[&inst]
        .iter()
        .map(|summands| interface_buses(ctx, summands, port_width).unzip::<_, _, Vec<_>, Vec<_>>())
        .unzip();

    // An outlet is consumed when a reachable consumer sources from it.
    let mut outlets = vec![false; *n_outlets];
    for inputs in srcs.values() {
        for &(s, port) in inputs.iter().flatten() {
            if s == inst {
                if let Some(o) = outlets.get_mut(port) {
                    *o = true;
                }
            }
        }
    }

    let variant = VariantKey {
        child: child_ca,
        inlets: inlet_widths,
        outlets,
        out_channels,
    };

    // Recursively derive the child template, cached by variant. Guard against
    // a graph transitively instancing itself.
    let child = if let Some(t) = cache.get(&variant) {
        t
    } else {
        if deriving.contains(&child_ca) {
            return Err(DeriveError::RefCycle(child_ca));
        }
        let child_graph = resolve(&child_ca).ok_or(DeriveError::Unresolved(child_ca))?;
        deriving.push(child_ca);
        let result = derive_parts(
            child_graph,
            out_channels,
            &variant.inlets,
            &variant.outlets,
            resolve,
            cache,
            deriving,
        );
        deriving.pop();
        let t = Arc::new(result?);
        cache.insert(variant.clone(), Arc::clone(&t));
        t
    };

    // Continue the width flow with each consumed outlet summand's width and
    // the outlet's summand count, from the child's outlet table.
    for (j, out) in child.outlets.iter().enumerate() {
        ctx.out_summands.insert((inst, j), out.len());
        for (summand, &(_, w)) in out.iter().enumerate() {
            port_width.insert(
                BusKey::InstOut {
                    path: path.clone(),
                    outlet: j,
                    summand,
                },
                w,
            );
        }
    }

    Ok(InstancePart {
        path,
        variant,
        inlet_keys,
    })
}

/// Splice `template` and, recursively, its instances' cached child templates
/// into a flat [`ResolvedPart`] list in global topological order, with
/// absolute binding paths and bus keys.
///
/// Instances dissolve. Each contributes its child template's regions at the
/// instance's path prefix, so N instances of one child yield N spawns of the
/// same shared defs with per-instance wiring. Use the cache passed to
/// [`derive_template`]. If calling [`DefCache::retain_reachable`] in between,
/// include [`GraphTemplate::child_variants`] of this template among the roots.
pub fn instantiate(template: &GraphTemplate, cache: &DefCache) -> Vec<ResolvedPart> {
    let mut out = Vec::new();
    instantiate_into(template, cache, &[], &[], &mut out);
    out
}

fn resolve_bindings(
    region: &TemplateRegion,
    absolute: impl Fn(&[usize]) -> Vec<usize>,
) -> Bindings {
    Bindings {
        params: region
            .params
            .iter()
            .map(|b| ParamBinding {
                node_path: absolute(&b.node_path),
                key: b.key.clone(),
                ..*b
            })
            .collect(),
        monitors: region
            .monitors
            .iter()
            .map(|b| ScopeOutBinding {
                node_path: absolute(&b.node_path),
                ..*b
            })
            .collect(),
        gains: region.gains.clone(),
        buffers: region
            .buffers
            .iter()
            .map(|b| BufferBinding {
                node_path: absolute(&b.node_path),
                source: b.source.clone(),
                ..*b
            })
            .collect(),
    }
}

/// The recursive splice. Returns this template's outlet table with absolute
/// keys for the parent's `InstOut` resolution.
fn instantiate_into(
    template: &GraphTemplate,
    cache: &DefCache,
    prefix: &[usize],
    inlet_keys: &[Vec<BusKey>],
    out: &mut Vec<ResolvedPart>,
) -> Vec<Vec<(BusKey, usize)>> {
    // Per template-local instance path, its child's absolutized outlet table.
    let mut inst_outlets: HashMap<Vec<usize>, Vec<Vec<(BusKey, usize)>>> = HashMap::new();

    let prefixed = |p: &[usize]| [prefix, p].concat();
    // Absolutize a template-local key. `InstOut` resolves through the named
    // instance's child outlet table. Writers precede readers in part order,
    // so the entry exists by the time a reader needs it. A sourceless outlet
    // falls back to a dedicated unwritten, silent bus key.
    let abs_key =
        |key: &BusKey, inst_outlets: &HashMap<Vec<usize>, Vec<Vec<(BusKey, usize)>>>| -> BusKey {
            match key {
                BusKey::Bus(p) => BusKey::Bus(prefixed(p)),
                BusKey::Src { path, output } => BusKey::Src {
                    path: prefixed(path),
                    output: *output,
                },
                BusKey::InstOut {
                    path,
                    outlet,
                    summand,
                } => inst_outlets
                    .get(path)
                    .and_then(|outs| outs.get(*outlet))
                    .and_then(|ss| ss.get(*summand).cloned())
                    .map(|(k, _)| k)
                    .unwrap_or_else(|| BusKey::InstOut {
                        path: prefixed(path),
                        outlet: *outlet,
                        summand: *summand,
                    }),
                BusKey::IfaceIn { inlet, summand } => inlet_keys
                    .get(*inlet)
                    .and_then(|ks| ks.get(*summand))
                    .cloned()
                    .expect("an IfaceIn read implies a connected inlet summand in the variant"),
            }
        };

    for part in &template.parts {
        match part {
            Part::Region(r) => {
                let mut h = DefaultHasher::new();
                (prefix, r.key).hash(&mut h);
                let key = h.finish();
                let abs_bus = |b: &TemplateBus| ResolvedBus {
                    key: abs_key(&b.key, &inst_outlets),
                    channels: b.channels,
                    unit: b.unit,
                    param: b.param,
                };
                let bindings = resolve_bindings(r, prefixed);
                out.push(with_bindings!(ResolvedPart {
                    key,
                    sig: r.sig,
                    def: Arc::clone(&r.def),
                    bus_writes: r.bus_writes.iter().map(abs_bus).collect(),
                    bus_reads: r.bus_reads.iter().map(abs_bus).collect(),
                    shapes: r
                        .shapes
                        .iter()
                        .map(|((path, port), shape)| ((prefixed(path), *port), *shape))
                        .collect(),
                    ..bindings
                }));
            }
            Part::Instance(ip) => {
                let child = cache
                    .get(&ip.variant)
                    .expect("derive_template populates the cache for every instance part");
                let child_prefix = prefixed(&ip.path);
                let child_inlets: Vec<Vec<BusKey>> = ip
                    .inlet_keys
                    .iter()
                    .map(|ks| ks.iter().map(|k| abs_key(k, &inst_outlets)).collect())
                    .collect();
                let outs = instantiate_into(&child, cache, &child_prefix, &child_inlets, out);
                inst_outlets.insert(ip.path.clone(), outs);
            }
        }
    }

    template
        .outlets
        .iter()
        .map(|ss| {
            ss.iter()
                .map(|(k, w)| (abs_key(k, &inst_outlets), *w))
                .collect()
        })
        .collect()
}

/// A per-summand bus param label. Summand 0 keeps the bare `base` so a
/// single-summand shape keeps a stable def sig. Later summands suffix their
/// index.
fn summand_label(base: &str, summand: usize) -> String {
    match summand {
        0 => base.to_string(),
        j => format!("{base}{j}"),
    }
}
