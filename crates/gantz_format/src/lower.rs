//! Lowers a [`Document`] into a registry, plus the context an extender needs.
//!
//! The document mirrors the three registry maps. Those are graph bodies
//! keyed by a file-local id, a flat `(commits ...)` table and a `(names ...)`
//! table. Graphs are built in dependency order, so a graph that `ref`s another
//! is built after it. Commits follow in parent order. A graph whose id
//! is a label and which no commit references is a hand-authored named graph.
//! It auto-registers under that label with a root commit synthesised at `now`.

use crate::datum::Datum;
use crate::error::{ErrorKind, FormatError};
use crate::model::{
    Addr, CommitDecl, Document, Form, GraphBody, GraphDef, NameDecl, NodeDecl, NodeSpec, RefSpec,
    SectionKey,
};
use gantz_ca::{
    Commit, CommitAddr, ContentAddr, DataGraph, GraphAddr, Key, NodeData, Registry, Timestamp,
};
use gantz_core::edge::Edge;
use gantz_core::node::{Input, Output};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::Duration;

/// The node-normalization seam threaded through [`crate::from_str_normalized`].
/// It turns one parsed node's `"type"`-tagged [`Datum`] into its canonical
/// stored [`NodeData`], with fields validated and the refs and blobs columns
/// recomputed.
///
/// A node set's codec supplies it, for example a GUI's value-level codec.
pub type Normalize<'a> = dyn Fn(Datum) -> Result<NodeData, FormatError> + 'a;

/// The result of lowering a [`Document`]. It holds the registry plus the
/// resolution context and preserved extra forms an extender needs.
///
/// The registry stores graphs in their erased data form. See
/// [`gantz_core::data`]. The [`Normalize`] fn the document was lowered
/// through is only the codec, not part of the result.
pub struct Loaded {
    /// The content-addressed registry.
    pub registry: Registry,
    /// The last declared commit of each graph id, or its synthesised root.
    pub graph_head: HashMap<Addr, CommitAddr>,
    /// The node index of each node label, per graph id.
    pub index: HashMap<Addr, HashMap<String, usize>>,
    /// The head commit of each registry name.
    pub names: HashMap<String, CommitAddr>,
    /// The graph id of each registry name.
    pub name_graph: HashMap<String, Addr>,
    /// Unrecognised top-level forms, preserved for an extender.
    pub extra: Vec<Form>,
}

/// Read-only reference-resolution context, threaded through graph building.
///
/// References resolve to graph addresses, which are content identities. A
/// by-name reference resolves to the graph at the name's head. A pinned
/// address is a graph address.
struct Resolve<'a> {
    /// The file-local graph id of each name.
    name_graphs: &'a HashMap<String, Addr>,
    /// The graph of each commit id, for resolving pinned references by commit
    /// label.
    commit_graphs: &'a HashMap<Addr, Addr>,
    /// Every graph built so far, for resolving concrete-address prefixes.
    graphs: &'a HashMap<Addr, GraphAddr>,
    /// The head graph of each externally-known name, consulted as a fallback
    /// after the document's own names. See [`crate::from_str_normalized`].
    seed: &'a BTreeMap<String, GraphAddr>,
}

/// Lower a parsed [`Document`] into a [`Loaded`] registry, synthesising root
/// commits at `now` for any graph the `(commits ...)` table does not describe.
/// Names the document does not define resolve through `seed`. See
/// [`crate::from_str_normalized`] for how the seed affects content addresses.
pub fn lower(
    doc: Document,
    now: Timestamp,
    seed: &BTreeMap<String, GraphAddr>,
    normalize: &Normalize,
) -> Result<Loaded, FormatError> {
    let Document {
        graphs,
        commits,
        names: name_decls,
        sections,
        extra,
    } = doc;

    let graphs_by_id: HashMap<_, _> = graphs.iter().map(|g| (g.id.clone(), g)).collect();
    let graph_of_commit: HashMap<_, _> = commits
        .iter()
        .map(|c| (c.id.clone(), c.graph.clone()))
        .collect();
    // Layouts address graphs directly. Keep the last declared commit as the
    // head for that lookup, independent of the order needed to build history.
    let last_commit: HashMap<_, _> = commits.iter().map(|c| (&c.graph, &c.id)).collect();
    let name_graph = compute_name_to_graph_id(&graphs, &name_decls, &last_commit, &graph_of_commit);
    let order = topo_order(&graphs, |reference| {
        let id = match &reference.addr {
            Some(label @ Addr::Label(_)) => graph_of_commit.get(label),
            _ => name_graph.get(&reference.name),
        }?;
        graphs_by_id.get(id).copied()
    })?;

    let mut registry = Registry::default();
    let mut graph_addrs = HashMap::new();
    let mut index = HashMap::new();
    for def in order {
        let resolve = Resolve {
            name_graphs: &name_graph,
            commit_graphs: &graph_of_commit,
            graphs: &graph_addrs,
            seed,
        };
        let (data_graph, index_map) = build_graph(&def.body, &resolve, normalize)?;
        graph_addrs.insert(def.id.clone(), registry.add_graph(data_graph));
        index.insert(def.id.clone(), index_map);
    }

    let mut graph_head = HashMap::new();
    let mut names = HashMap::new();
    for (id, &graph) in &graph_addrs {
        if !last_commit.contains_key(id) {
            let root = registry.add_commit(Commit::new(now, None, graph));
            if let Addr::Label(label) = id {
                names.insert(label.clone(), root);
            }
            graph_head.insert(id.clone(), root);
        }
    }

    let commit_ids = build_commits(&mut registry, &commits, &graph_addrs)?;
    for (graph, commit) in last_commit {
        graph_head.insert(graph.clone(), commit_ids[commit]);
    }
    for decl in name_decls {
        if let Some(&head) = commit_ids.get(&decl.commit) {
            names.insert(decl.name, head);
        }
    }
    for (name, &head) in &names {
        registry.set_head(name.parse().expect("infallible"), head);
    }

    // Apply generic metadata sections, semantics as declared in the text.
    for section in sections {
        for (key, value) in section.entries {
            let Some(key) = lower_section_key(key) else {
                continue;
            };
            registry.set_section_value(
                section.id.clone(),
                section.policy,
                section.liveness,
                key,
                gantz_ca::Value::Datum(value),
            );
        }
    }

    Ok(Loaded {
        registry,
        graph_head,
        index,
        names,
        name_graph,
        extra,
    })
}

/// Convert a text-form section key to a registry key. Malformed hex keys are
/// dropped. Advisory metadata degrades and never fails a load.
fn lower_section_key(key: SectionKey) -> Option<Key> {
    match key {
        SectionKey::Name(name) => Some(Key::Name(name.parse().expect("infallible"))),
        SectionKey::Commit(hex) => Some(Key::Commit(hex.parse::<ContentAddr>().ok()?.into())),
        SectionKey::Graph(hex) => Some(Key::Graph(hex.parse::<ContentAddr>().ok()?.into())),
        SectionKey::Addr(hex) => Some(Key::Addr(hex.parse().ok()?)),
    }
}

fn build_graph(
    body: &GraphBody,
    resolve: &Resolve,
    normalize: &Normalize,
) -> Result<(DataGraph, HashMap<String, usize>), FormatError> {
    let mut graph = DataGraph::default();
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut node_ix = HashMap::new();

    for decl in &body.nodes {
        if index.contains_key(&decl.name) {
            return Err(FormatError::new(ErrorKind::DuplicateNode(
                decl.name.clone(),
            )));
        }
        let node = build_node(decl, resolve, normalize)?;
        let ix = graph.add_node(node);
        index.insert(decl.name.clone(), ix.index());
        node_ix.insert(decl.name.clone(), ix);
    }

    for conn in &body.conns {
        let from = *node_ix
            .get(&conn.from.node)
            .ok_or_else(|| FormatError::new(ErrorKind::UnknownNode(conn.from.node.clone())))?;
        let to = *node_ix
            .get(&conn.to.node)
            .ok_or_else(|| FormatError::new(ErrorKind::UnknownNode(conn.to.node.clone())))?;
        graph.add_edge(
            from,
            to,
            Edge::new(Output(conn.from.port), Input(conn.to.port)),
        );
    }

    Ok((graph, index))
}

fn build_node(
    decl: &NodeDecl,
    resolve: &Resolve,
    normalize: &Normalize,
) -> Result<NodeData, FormatError> {
    match &decl.spec {
        NodeSpec::Value(v) => normalize(v.clone()),
        NodeSpec::Ref(refspec) => {
            let v = resolve_ref_value(refspec, resolve)?;
            normalize(v)
        }
    }
}

fn resolve_ref_value(refspec: &RefSpec, resolve: &Resolve) -> Result<Datum, FormatError> {
    let by_name = || {
        resolve
            .name_graphs
            .get(&refspec.name)
            .and_then(|id| resolve.graphs.get(id))
            .or_else(|| resolve.seed.get(&refspec.name))
            .copied()
    };
    let graph_ca = match &refspec.addr {
        None => by_name()
            .ok_or_else(|| FormatError::new(ErrorKind::MissingDependency(refspec.name.clone())))?,
        Some(id @ Addr::Label(label)) => resolve
            .commit_graphs
            .get(id)
            .and_then(|id| resolve.graphs.get(id))
            .copied()
            .ok_or_else(|| FormatError::new(ErrorKind::MissingDependency(label.clone())))?,
        // A pinned address is advisory. If it does not resolve, fall back to
        // the reference's name. This is rare, since a graph address is
        // independent of commit re-rooting, but a document may pin a graph
        // version it does not carry.
        Some(Addr::Concrete(hex)) => resolve_prefix(hex, resolve.graphs.values().copied())
            .or_else(by_name)
            .ok_or_else(|| FormatError::new(ErrorKind::MissingDependency(hex.clone())))?,
    };
    let content: ContentAddr = graph_ca.into();
    let hex = content.to_string();
    let tag = if refspec.func {
        "FnNamedRef"
    } else {
        "NamedRef"
    };
    // Mirror `gantz_core::node::Ref`'s serde shape. A bare address when the
    // reference carries no extension data, else a map of address and ext.
    let ref_value = match &refspec.ext {
        None => Datum::Str(hex),
        Some(ext) => Datum::Map(vec![
            ("addr".to_string(), Datum::Str(hex)),
            ("ext".to_string(), ext.clone()),
        ]),
    };
    Ok(Datum::tagged(
        tag,
        vec![
            ("ref_".to_string(), ref_value),
            ("name".to_string(), Datum::Str(refspec.name.clone())),
            ("sync".to_string(), Datum::Bool(refspec.sync)),
        ],
    ))
}

/// A revert can make an old graph depend on a newer one in the commit
/// history. Build the history in parent order once every graph is available.
fn build_commits(
    registry: &mut Registry,
    commits: &[CommitDecl],
    graphs: &HashMap<Addr, GraphAddr>,
) -> Result<HashMap<Addr, CommitAddr>, FormatError> {
    let indices: HashMap<_, _> = commits
        .iter()
        .enumerate()
        .map(|(i, c)| (&c.id, i))
        .collect();
    if indices.len() != commits.len() {
        return Err(FormatError::malformed("duplicate commit id"));
    }
    // A hash prefix can refer to a labelled commit. Its hash is only known
    // after building it. Prefer declarations with known dependencies, then
    // file order, even when a child appears before both parents.
    let mut children = vec![Vec::new(); commits.len()];
    let mut pending = vec![0; commits.len()];
    let mut by_hash = vec![false; commits.len()];
    let mut ready = BTreeSet::new();
    for (i, decl) in commits.iter().enumerate() {
        for parent in decl.parent.iter().chain(&decl.merge_parents) {
            if let Some(&p) = indices.get(parent) {
                children[p].push(i);
                pending[i] += 1;
            } else if matches!(parent, Addr::Concrete(_)) {
                by_hash[i] = true;
            }
        }
        if pending[i] == 0 {
            ready.insert((by_hash[i], i));
        }
    }
    let mut ids = HashMap::new();
    while let Some((_, i)) = ready.pop_first() {
        let decl = &commits[i];
        let graph = graphs.get(&decl.graph).ok_or_else(|| {
            FormatError::malformed(format!("commit references missing graph {:?}", decl.graph))
        })?;
        // An export may omit parents outside the exported history.
        let resolve = |addr: &Addr| {
            let parent = ids.get(addr).copied().or_else(|| match addr {
                Addr::Label(_) => None,
                Addr::Concrete(hex) => resolve_prefix(hex, registry.commits().keys().copied()),
            });
            if parent.is_none() {
                log::debug!("omitting missing parent {addr:?} of commit {:?}", decl.id);
            }
            parent
        };
        let time = Duration::new(decl.secs, decl.nanos);
        let mut commit = Commit::new(time, decl.parent.as_ref().and_then(resolve), *graph);
        commit.merge_parents = decl.merge_parents.iter().filter_map(resolve).collect();
        let ca = registry.add_commit(commit);
        if let Addr::Concrete(hex) = &decl.id {
            if !ca.to_string().starts_with(hex) {
                log::debug!("commit `{hex}` no longer matches its contents, using `{ca}`");
            }
        }
        ids.insert(decl.id.clone(), ca);
        for &child in &children[i] {
            pending[child] -= 1;
            if pending[child] == 0 {
                ready.insert((by_hash[child], child));
            }
        }
    }
    if ids.len() != commits.len() {
        return Err(FormatError::malformed("cycle in commit parents"));
    }
    Ok(ids)
}

/// Map each registry name to the graph id it points at via the names and
/// commits tables. Includes auto-names for label graphs with no commit.
fn compute_name_to_graph_id(
    graphs: &[GraphDef],
    name_decls: &[NameDecl],
    last_commit: &HashMap<&Addr, &Addr>,
    graph_of_commit: &HashMap<Addr, Addr>,
) -> HashMap<String, Addr> {
    let mut out = HashMap::new();
    for decl in name_decls {
        if let Some(graph_id) = graph_of_commit.get(&decl.commit) {
            out.insert(decl.name.clone(), graph_id.clone());
        }
    }
    for def in graphs {
        if let Addr::Label(label) = &def.id {
            if !last_commit.contains_key(&def.id) {
                out.entry(label.clone()).or_insert_with(|| def.id.clone());
            }
        }
    }
    out
}

/// Build each graph after the graphs it references by name or commit label.
fn topo_order<'a>(
    graphs: &'a [GraphDef],
    dependency: impl Fn(&RefSpec) -> Option<&'a GraphDef>,
) -> Result<Vec<&'a GraphDef>, FormatError> {
    let mut order = Vec::new();
    let mut finished = HashMap::new();
    for def in graphs {
        visit(def, &dependency, &mut finished, &mut order)?;
    }
    Ok(order)
}

fn visit<'a>(
    def: &'a GraphDef,
    dependency: &impl Fn(&RefSpec) -> Option<&'a GraphDef>,
    finished: &mut HashMap<&'a Addr, bool>,
    order: &mut Vec<&'a GraphDef>,
) -> Result<(), FormatError> {
    match finished.get(&def.id) {
        Some(true) => return Ok(()),
        Some(false) => {
            return Err(FormatError::new(ErrorKind::CycleInRefs(vec![format!(
                "{:?}",
                def.id
            )])));
        }
        None => (),
    }
    finished.insert(&def.id, false);
    for node in &def.body.nodes {
        if let NodeSpec::Ref(reference) = &node.spec {
            if let Some(dep) = dependency(reference) {
                visit(dep, dependency, finished, order)?;
            }
        }
    }
    finished.insert(&def.id, true);
    order.push(def);
    Ok(())
}

/// A prefix can match multiple file ids if their content is identical.
fn resolve_prefix<A: Copy + Eq + std::fmt::Display>(
    hex: &str,
    known: impl Iterator<Item = A>,
) -> Option<A> {
    let mut matching = known.filter(|addr| addr.to_string().starts_with(hex));
    let first = matching.next()?;
    matching.all(|other| other == first).then_some(first)
}
