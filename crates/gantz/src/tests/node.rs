use gantz_cli::headless::{Reified, builtins_with_instances, env, head_graph};
use gantz_egui::node::DynNode;

/// The data registry, which stores graphs erased.
type DataReg = gantz_ca::Registry;

/// A ref ext payload, stored under the `test.ext` key.
#[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct TestExt {
    inline: bool,
}

fn name(s: &str) -> gantz_ca::Name {
    s.parse().expect("infallible")
}

/// The `NamedRef` within an erased app node, if it is one.
#[allow(clippy::borrowed_box)]
fn as_named_ref(node: &DynNode) -> Option<&gantz_edit::NamedRef> {
    let n: &dyn gantz_core::Node = &**node;
    (n as &dyn std::any::Any).downcast_ref()
}

/// Reify the whole registry column, asserting every graph reifies.
fn reify_all(reg: &DataReg) -> Reified {
    let (reified, errs) = gantz_cli::headless::reify_all(reg, &crate::node::codec());
    assert!(errs.is_empty(), "{errs:?}");
    reified
}

/// Load every base source as the app does, each seeded with the names the
/// others define, asserting that each parses.
fn load_base() -> gantz_cli::headless::Loaded {
    let conf = crate::conf();
    let sources = gantz_cli::headless::base_sources(&conf);
    let renames = gantz_edit::base::renames(&conf.base_sources);
    let ts = gantz_edit::base::BASE_TIMESTAMP;
    let loaded = gantz_cli::headless::load_sources(&sources, &renames, ts, &conf.codec);
    for (source, parsed) in sources.iter().zip(&loaded.parsed) {
        if let Err(e) = parsed {
            panic!("{}: parse failed: {e}", source.label);
        }
    }
    loaded
}

/// Erase a typed node to its stored data form via its own tag + serde.
fn erased<T>(node: &T) -> gantz_ca::NodeData
where
    T: gantz_nodetag::NodeTag + serde::Serialize + gantz_core::Node,
{
    gantz_core::data::erase_node_typed(node).expect("erase")
}

/// The stored form of `node`, of a `NodeDef` type.
fn erased_def<D: gantz_nodedef::NodeDef>(node: &D) -> gantz_ca::NodeData {
    gantz_nodedef::node_data(node).expect("erase")
}

/// The DSP node `node` as the app reifies it.
fn dsp<D: gantz_nodedef::NodeDef + gantz_plyphon::NodeDsp>(node: D) -> DynNode {
    let fields = gantz_nodedef::encode(&node).expect("encode");
    let node = gantz_egui::node::DefNode::new(gantz_plyphon::node_def::<D>(), &fields);
    Box::new(node.expect("decode"))
}

/// A data graph over the given stored node weights, with no edges.
fn data_graph(nodes: impl IntoIterator<Item = gantz_ca::NodeData>) -> gantz_ca::DataGraph {
    let mut g = gantz_ca::DataGraph::default();
    for nd in nodes {
        g.add_node(nd);
    }
    g
}

/// Commit `graph` under `name`. Returns the new commit and the graph's
/// address.
fn commit_to_name(
    reg: &mut DataReg,
    ts: std::time::Duration,
    graph: gantz_ca::DataGraph,
    name: &gantz_ca::Name,
) -> (gantz_ca::CommitAddr, gantz_ca::GraphAddr) {
    let ga = gantz_ca::graph_addr(&graph);
    let ca = reg.commit_graph_to_name(ts, ga, || graph, name);
    (ca, ga)
}

/// Fire the push entrypoint of the flat-graph node at `node_ix`.
fn fire_push(
    vm: &mut gantz_core::steel::steel_vm::engine::Engine,
    eps: &[gantz_core::compile::Entrypoint],
    node_ix: usize,
) {
    use gantz_core::compile::{EvalKind, entry_fn_name};
    let ep = eps
        .iter()
        .find(|ep| {
            ep.0.iter()
                .any(|s| s.kind == EvalKind::Push && s.path == [node_ix])
        })
        .expect("push entrypoint");
    vm.call_function_by_name_with_args(&entry_fn_name(&ep.id()), vec![])
        .expect("push entrypoint");
}

/// Gate test for the app's builtin palette. The set composed from the
/// per-domain `builtins()` lists must match the full expected name set.
/// A builtin dropped from or added to any domain list fails here. The `~`
/// set is the bespoke DSP nodes plus one entry per plyphon unit descriptor
/// row. The table's own gate tests cover its contents.
#[test]
fn builtins_match_expected_name_set() {
    let mut expected = vec![
        "apply",
        "await",
        "bang",
        "bind",
        "branch",
        "comment",
        "delay",
        "expr",
        "fn",
        "get",
        "gui",
        "id",
        "inlet",
        "inspect",
        "list",
        "literal",
        "load!",
        "log",
        "main!",
        "number",
        "outlet",
        "pat.get",
        "pat.key",
        "pat.lensecs",
        "pat.mini",
        "sched.gate",
        "sched.pick",
        "sched.split",
        "pat.plot",
        "pat.timeline",
        "pat.window",
        "plot",
        "set",
        "sleep",
        "state",
        "tick!",
        "update!",
        "~buffer",
        "~bus",
        "~envgen",
        "~out",
        "~pack",
        "~sample",
        "~scopeout",
        "~sum",
        "~unpack",
    ];
    expected.extend(gantz_plyphon::UNITS.iter().map(|d| d.keyword));
    expected.sort_unstable();
    let builtins = crate::node::builtins();
    let names: Vec<_> = builtins.names().collect();
    assert_eq!(names, expected);
}

/// Build the marker-lookup test registry. `child` declares body and view
/// `gui` markers. `parent` references `child`.
fn gui_marker_registry() -> DataReg {
    use std::time::Duration;
    let text = "\
(graph child
  (n number) (b gui) (v (gui view)) (t pat.timeline)
  (-> n (b 0)))

(graph parent
  (c (ref child)))";
    gantz_edit::format::from_str(text, Duration::from_secs(0), crate::node::codec().data())
        .expect("from_str")
}

/// The graph address a ref to the named graph pins.
fn named_ca(reg: &DataReg, n: &str) -> gantz_ca::ContentAddr {
    gantz_egui::reg::head_graph_addr(reg, &name(n))
        .expect("named graph")
        .into()
}

/// The `Env` and `reg` lookups over the marker registry.
#[test]
fn gui_marker_registry_lookups() {
    use gantz_egui::node::{Gui, GuiRole};
    let registry = gui_marker_registry();
    let reified = reify_all(&registry);
    let builtins = builtins_with_instances(&crate::conf());
    let codec = crate::node::codec();
    let reg = env(&registry, &reified, &builtins, &codec);
    let parent = named_ca(&registry, "parent");
    let child = named_ca(&registry, "child");

    // `Env::gui_markers` reads a referenced graph's markers and their
    // roles from its stored node data.
    assert_eq!(
        reg.gui_markers(&child),
        vec![
            (1, Gui::default()),
            (
                2,
                Gui {
                    role: GuiRole::View,
                    ..Default::default()
                }
            ),
        ],
    );
    assert!(reg.gui_markers(&parent).is_empty());

    // `Env::node_at` resolves a nested relative path through reference
    // hops, and `reg::n_outputs_at` reports the terminal node's output
    // count. The ref itself, then the number inside the referenced child.
    assert!(reg.node_at(&parent, &[0]).is_some());
    assert!(reg.node_at(&parent, &[0, 0]).is_some());
    assert!(reg.node_at(&parent, &[0, 9]).is_none());
    assert_eq!(
        gantz_egui::reg::n_inputs_at(&reg, &parent, &[0, 3]),
        Some(1)
    );
    assert_eq!(
        gantz_egui::reg::n_outputs_at(&reg, &parent, &[0, 0]),
        Some(1)
    );
    // A terminal ref segment resolves transparently. The child graph has
    // no outlets, so the ref node reports 0 outputs.
    assert_eq!(gantz_egui::reg::n_outputs_at(&reg, &parent, &[0]), Some(0));

    // `Env::ref_target` hops exactly one reference stand-in. Non-ref
    // nodes never resolve. `Fn` nodes are function values, not
    // stand-ins, so they never resolve either.
    assert_eq!(reg.ref_target(&parent, 0), Some(child));
    // The number in the child is not a ref.
    assert_eq!(reg.ref_target(&child, 0), None);
    // An `Fn`-wrapped ref erases under its own tag, which the data walk's
    // reference rule does not match by design. The ref is still carried
    // structurally for reachability.
    let named = gantz_edit::NamedRef::new(name("child"), gantz_core::node::Ref::new(child));
    let nd = erased(&gantz_core::node::Fn(named));
    assert!(gantz_egui::node::gui::ref_target_of(&nd).is_none());
    assert_eq!(nd.refs, vec![child]);

    // `reg::resolve_ref_chain` folds zero or more ref hops and finds the
    // leaf graph's body marker.
    assert_eq!(
        gantz_egui::reg::resolve_ref_chain(&reg, parent, &[0]),
        Some((child, 1)),
    );
    // An empty chain resolves the start graph's own body marker.
    assert_eq!(
        gantz_egui::reg::resolve_ref_chain(&reg, child, &[]),
        Some((child, 1)),
    );
    // A graph without a body marker resolves nothing.
    assert_eq!(gantz_egui::reg::resolve_ref_chain(&reg, parent, &[]), None);
}

/// Gate test for the builtin data to typed instance seam. Every composed
/// builtin's stored `NodeData` reifies through the app codec and
/// re-erases to the identical `NodeData` with the same content address.
#[test]
fn builtins_round_trip_through_codec() {
    let codec = crate::node::codec();
    let builtins = crate::node::builtins();
    for name in builtins.names() {
        let nd = builtins.node_data(name).expect("named builtin");
        let inst = codec
            .reify(nd)
            .unwrap_or_else(|e| panic!("builtin `{name}` failed to reify: {e}"));
        let back = inst
            .erase()
            .unwrap_or_else(|e| panic!("builtin `{name}` failed to re-erase: {e}"));
        assert_eq!(*nd, back, "builtin `{name}`: typed round-trip diverges");
        assert_eq!(nd.content_addr(), back.content_addr());
    }
}

/// A `"type"`-tagged node wire datum, as the `.gantz` format node specs
/// parse to.
fn node_datum(tag: &str, fields: Vec<(&str, gantz_format::Datum)>) -> gantz_format::Datum {
    use gantz_format::Datum;
    let mut entries = vec![("type".to_string(), Datum::Str(tag.to_string()))];
    entries.extend(fields.into_iter().map(|(k, v)| (k.to_string(), v)));
    Datum::Map(entries)
}

/// Known-valid wire datums covering the node set, shared by the
/// round-trip and erasure gate tests.
fn node_set_cases() -> Vec<gantz_format::Datum> {
    use gantz_format::Datum;
    vec![
        node_datum("Inlet", vec![]),
        node_datum("Outlet", vec![]),
        node_datum("Apply", vec![]),
        node_datum("Delay", vec![]),
        node_datum("Identity", vec![]),
        node_datum("Bang", vec![]),
        node_datum("Inspect", vec![]),
        node_datum("Bind", vec![]),
        node_datum("Bind", vec![("path", Datum::Seq(vec![Datum::U64(3)]))]),
        node_datum(
            "Pmini",
            vec![("src", Datum::Str("bd(3,8) ~ [sn sn]".into()))],
        ),
        node_datum(
            "Pplot",
            vec![
                ("start", Datum::Seq(vec![Datum::I64(1), Datum::I64(4)])),
                ("end", Datum::Seq(vec![Datum::I64(2), Datum::I64(1)])),
                (
                    "res",
                    Datum::Map(vec![("Fit".to_string(), Datum::F64(4.0))]),
                ),
                ("layout", Datum::Str("Expand".into())),
                (
                    "key_colors",
                    Datum::Seq(vec![Datum::Map(vec![
                        ("key".to_string(), Datum::Str("s".into())),
                        (
                            "color".to_string(),
                            Datum::Seq(vec![
                                Datum::U64(200),
                                Datum::U64(100),
                                Datum::U64(50),
                                Datum::U64(255),
                            ]),
                        ),
                    ])]),
                ),
                ("width", Datum::U64(160)),
                ("height", Datum::U64(90)),
                ("color", Datum::Null),
                ("show_grid", Datum::Bool(true)),
                ("show_axes", Datum::Bool(false)),
                ("interactive", Datum::Bool(false)),
                ("margin", Datum::Bool(true)),
                ("y_min", Datum::Null),
                ("y_max", Datum::F64(2.0)),
            ],
        ),
        node_datum(
            "Ptimeline",
            vec![
                ("start", Datum::Seq(vec![Datum::I64(1), Datum::I64(2)])),
                ("end", Datum::Seq(vec![Datum::I64(8), Datum::I64(1)])),
                ("beats", Datum::U64(3)),
                ("res", Datum::U64(256)),
                (
                    "key_colors",
                    Datum::Seq(vec![Datum::Map(vec![
                        ("key".to_string(), Datum::Str("note".into())),
                        (
                            "color".to_string(),
                            Datum::Seq(vec![
                                Datum::U64(50),
                                Datum::U64(100),
                                Datum::U64(200),
                                Datum::U64(255),
                            ]),
                        ),
                    ])]),
                ),
                ("color", Datum::Null),
                ("width", Datum::U64(240)),
                ("height", Datum::U64(60)),
            ],
        ),
        node_datum("Pwindow", vec![]),
        node_datum("Gui", vec![]),
        node_datum(
            "Gui",
            vec![
                ("role", Datum::Str("view".into())),
                ("display", Datum::Str("compact".into())),
            ],
        ),
        node_datum("LoadBang", vec![]),
        node_datum("UpdateBang", vec![]),
        node_datum("MainBang", vec![]),
        node_datum("Await", vec![]),
        node_datum("Sleep", vec![]),
        node_datum("Sleep", vec![("duration", Datum::F64(0.25))]),
        node_datum(
            "TickBang",
            vec![(
                "interval",
                Datum::Map(vec![("Duration".to_string(), Datum::F64(0.5))]),
            )],
        ),
        node_datum(
            "TickBang",
            vec![(
                "interval",
                Datum::Map(vec![("Rate".to_string(), Datum::F64(60.0))]),
            )],
        ),
        node_datum("Number", vec![]),
        node_datum("List", vec![]),
        node_datum("List", vec![("count", Datum::U64(3))]),
        node_datum("Expr", vec![("src", Datum::Str("(* $l $r)".into()))]),
        node_datum(
            "Comment",
            vec![
                ("text", Datum::Str("hi".into())),
                ("size", Datum::Seq(vec![Datum::U64(100), Datum::U64(40)])),
            ],
        ),
        node_datum(
            "Branch",
            vec![
                ("src", Datum::Str("(if $x (list 0 0) (list 1 0))".into())),
                (
                    "branches",
                    Datum::Seq(vec![Datum::Str("10".into()), Datum::Str("01".into())]),
                ),
            ],
        ),
        node_datum(
            "NamedRef",
            vec![
                ("ref_", Datum::Str("0".repeat(64))),
                ("name", Datum::Str("mul".into())),
            ],
        ),
        node_datum(
            "Plot",
            vec![
                ("mode", Datum::Str("Signal".into())),
                ("style", Datum::Str("Line".into())),
                ("capacity", Datum::U64(128)),
                ("width", Datum::U64(160)),
                ("height", Datum::U64(90)),
                (
                    "color",
                    Datum::Seq(vec![
                        Datum::U64(10),
                        Datum::U64(20),
                        Datum::U64(30),
                        Datum::U64(255),
                    ]),
                ),
                ("show_grid", Datum::Bool(false)),
                ("show_axes", Datum::Bool(true)),
                ("interactive", Datum::Bool(true)),
                ("margin", Datum::Bool(false)),
                ("y_min", Datum::F64(1.5)),
                ("y_max", Datum::Null),
            ],
        ),
        node_datum("Unit", vec![("unit", Datum::Str("SinOsc".into()))]),
        node_datum(
            "Unit",
            vec![
                ("unit", Datum::Str("SinOsc".into())),
                ("rate", Datum::Str("kr".into())),
            ],
        ),
        node_datum("Unit", vec![("unit", Datum::Str("Lag".into()))]),
        node_datum(
            "Unit",
            vec![
                ("unit", Datum::Str("Lag".into())),
                (
                    "lags",
                    Datum::Map(vec![("dur".to_string(), Datum::F64(0.02))]),
                ),
            ],
        ),
        node_datum(
            "Unit",
            vec![
                ("unit", Datum::Str("CombC".into())),
                (
                    "init",
                    Datum::Map(vec![("maxdelay".to_string(), Datum::F64(0.5))]),
                ),
            ],
        ),
        node_datum("Unit", vec![("unit", Datum::Str("Pan2".into()))]),
        node_datum("Out", vec![]),
        node_datum("ScopeOut", vec![]),
        node_datum("ScopeOut", vec![("size", Datum::U64(64))]),
        // Legacy: older `~scopeout` data carries a `channels` field. serde
        // ignores the unknown field, so old registries still load. The
        // count is inferred from the input signal's width.
        node_datum(
            "ScopeOut",
            vec![("channels", Datum::U64(3)), ("size", Datum::U64(64))],
        ),
        node_datum("Pack", vec![]),
        node_datum("Pack", vec![("count", Datum::U64(4))]),
        node_datum("Sum", vec![]),
        node_datum("Sum", vec![("count", Datum::U64(4))]),
        node_datum("Unpack", vec![]),
        node_datum("Unpack", vec![("count", Datum::U64(4))]),
        node_datum("Bus", vec![]),
    ]
}

/// The stored form of one hand-authored wire datum. Split the `"type"`
/// tag out and round-trip the fields through the codec's typed node. This
/// recomputes the canonical form and the refs and blobs columns, as the
/// `.gantz` parse path does.
fn node_data_of(datum: gantz_format::Datum) -> gantz_ca::NodeData {
    let gantz_format::Datum::Map(mut entries) = datum else {
        panic!("node datum is not a map");
    };
    let ix = entries
        .iter()
        .position(|(k, _)| k == "type")
        .expect("node datum has no `type` tag");
    let (_, gantz_format::Datum::Str(tag)) = entries.remove(ix) else {
        panic!("node `type` tag is not a string");
    };
    let nd = gantz_ca::NodeData::new(tag, gantz_format::Datum::Map(entries));
    crate::node::codec()
        .normalize(&nd)
        .unwrap_or_else(|e| panic!("`{}` failed to normalize: {e}", nd.tag))
}

/// A `Unit` datum naming a unit outside the descriptor table fails to
/// reify, like an unknown node type tag. It must not become a half-alive
/// node whose sockets cannot be enumerated.
#[test]
fn unknown_unit_name_fails_to_reify() {
    use gantz_format::Datum;
    let nd = gantz_ca::NodeData::new(
        "Unit".to_string(),
        Datum::Map(vec![(
            "unit".to_string(),
            Datum::Str("NoSuchUnit".to_string()),
        )]),
    );
    let err = match crate::node::codec().reify(&nd) {
        Ok(_) => panic!("an unknown unit name must fail to reify"),
        Err(err) => err,
    };
    assert!(
        err.to_string().contains("NoSuchUnit"),
        "the error names the unknown unit: {err}",
    );
}

/// The stored instances the erased-representation gate runs over. That is
/// every wire case above, plus types without hand-authored cases and an
/// ext-carrying `NamedRef`.
fn node_set_data() -> Vec<gantz_ca::NodeData> {
    let mut nodes: Vec<gantz_ca::NodeData> =
        node_set_cases().into_iter().map(node_data_of).collect();
    let mut ext_ref = gantz_edit::NamedRef::new(
        name("mul"),
        gantz_core::node::Ref::new(gantz_ca::ContentAddr([0; 32])),
    );
    ext_ref
        .set_ext("test.ext", &TestExt { inline: true })
        .unwrap();
    nodes.push(erased(&ext_ref));
    nodes.push(erased(&gantz_io::Log::default()));
    nodes.push(erased(&gantz_core::node::Fn(gantz_edit::NamedRef::new(
        name("mul"),
        gantz_core::node::Ref::new(gantz_ca::ContentAddr([1; 32])),
    ))));
    nodes.push(erased_def(&gantz_plyphon::Sample::new(
        gantz_ca::ContentAddr([3; 32]),
        2,
        48_000,
        48_000.0,
    )));
    nodes.push(erased_def(&gantz_plyphon::Buffer::new(1024, 2)));
    nodes.push(erased_def(&gantz_plyphon::Envgen::default()));
    nodes
}

/// Gate test for the registry's erased representation. Every node in the
/// set must erase to canonical `NodeData` whose typed round-trip through
/// the codec is a fixpoint with a stable content address. Structural refs
/// must match the graph-level reachability reporting. A node type with
/// order-unstable or shape-unstable serde fails here.
#[test]
fn node_set_erases_canonically() {
    fn no_node(_: &gantz_ca::ContentAddr) -> Option<&'static dyn gantz_core::Node> {
        None
    }

    let codec = crate::node::codec();
    for (i, nd) in node_set_data().into_iter().enumerate() {
        assert!(
            nd.is_canonical(),
            "case {i} (`{}`): non-canonical erasure: {nd:?}",
            nd.tag,
        );
        let inst = codec
            .reify(&nd)
            .unwrap_or_else(|e| panic!("case {i}: reify failed: {e}"));
        let nd2 = inst.erase().expect("re-erase");
        let back = inst.node;
        assert_eq!(
            nd, nd2,
            "case {i} (`{}`): typed round-trip shifts the node's data",
            nd.tag,
        );

        // Structural refs match the graph-level reachability reporting.
        let mut g: gantz_core::node::graph::Graph<DynNode> = Default::default();
        g.add_node(back);
        let out = gantz_core::graph::out_refs(&no_node, &g);
        let refs: Vec<_> = nd
            .refs
            .iter()
            .copied()
            .map(gantz_ca::GraphAddr::from)
            .collect();
        assert_eq!(out.graphs, refs, "case {i} (`{}`): refs parity", nd.tag);
        assert_eq!(out.blobs, nd.blobs, "case {i} (`{}`): blobs parity", nd.tag);
    }
}

/// Every node type keeps its content address through the store and the
/// wire, which both carry graphs as RON. RON does not record whether an
/// integer was signed, so this holds only for canonical integers.
#[test]
fn node_set_keeps_its_addresses_through_the_store_and_the_wire() {
    #[derive(Default)]
    struct Store(std::collections::HashMap<String, String>);
    impl gantz_store::Save for Store {
        type Err = std::convert::Infallible;
        fn set_string(&mut self, key: &str, value: &str) -> Result<(), Self::Err> {
            self.0.insert(key.to_string(), value.to_string());
            Ok(())
        }
    }
    impl gantz_store::Load for Store {
        type Err = std::convert::Infallible;
        fn get_string(&self, key: &str) -> Result<Option<String>, Self::Err> {
            Ok(self.0.get(key).cloned())
        }
    }

    let graph = data_graph(node_set_data());
    let ga = gantz_ca::graph_addr(&graph);
    let mut registry = gantz_ca::Registry::default();
    registry.commit_graph(std::time::Duration::ZERO, None, ga, || graph.clone());
    let mut store = Store::default();
    let mut persisted = gantz_store::PersistedRegistry::default();
    gantz_store::save_registry_incremental(&mut store, &registry, &mut persisted);
    let (loaded, _) = gantz_store::load_registry(&store);
    let stored = loaded.graph(&ga).expect("stored graph");
    assert_eq!(gantz_ca::graph_addr(stored), ga, "store");

    #[cfg(feature = "collab")]
    {
        let wire = gantz_collab::proto::encode_graph(&graph);
        let decoded = gantz_collab::proto::decode_graph(&wire).expect("decode");
        assert_eq!(gantz_ca::graph_addr(&decoded), ga, "wire");
    }
}

/// A store in a new temp dir, and the dir for the test to remove.
fn temp_store() -> (crate::storage::Pkv, std::path::PathBuf) {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("gantz-store-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = crate::storage::Pkv::new(bevy_pkv::PkvStore::new_in_dir(&dir));
    (store, dir)
}

/// A store saved before a rename follows it. The reference to the old name,
/// the open heads, the focused head and the GUI state take the new name.
#[test]
fn a_store_follows_a_rename() {
    use gantz_ca::Head;
    use gantz_core::node::{Identity, Ref};
    use gantz_edit::NamedRef;

    let ts = std::time::Duration::from_secs(1);
    let mut registry = DataReg::default();
    let row = data_graph([erased(&Identity)]);
    let (_, row_ga) = commit_to_name(&mut registry, ts, row, &name("uirow"));
    let jam = data_graph([erased(&NamedRef::with_sync(
        name("uirow"),
        Ref::new(row_ga.into()),
    ))]);
    commit_to_name(&mut registry, ts, jam, &name("jam"));

    let (mut store, dir) = temp_store();
    let mut persisted = gantz_store::PersistedRegistry::default();
    gantz_store::save_registry_incremental(&mut store, &registry, &mut persisted);
    let old_row = Head::Branch(name("uirow"));
    let jam = Head::Branch(name("jam"));
    gantz_store::save_open_heads(&mut store, &[old_row.clone(), jam.clone()]);
    gantz_store::save_focused_head(&mut store, &old_row);
    let mut gui_state = bevy_gantz_egui::GuiState::default();
    gui_state
        .0
        .open_heads
        .insert(old_row.clone(), Default::default());
    bevy_gantz_egui::storage::save_gui_state(&mut store, &gui_state);

    let (mut registry, _) = gantz_store::load_registry(&store);
    let renames = [(name("uirow"), name("ui.row"))];
    bevy_gantz_egui::storage::rename(&mut store, &mut registry, &renames, ts * 2);

    let row = Head::Branch(name("ui.row"));
    assert_eq!(registry.head(&name("uirow")), None);
    let jam_ga = registry.named_commit(&name("jam")).unwrap().graph;
    let refs: Vec<_> = gantz_edit::resync::named_refs(&registry.graphs()[&jam_ga]).collect();
    assert_eq!(refs, [(name("ui.row"), row_ga, true)]);
    let heads = gantz_store::load_open_heads(&store).unwrap();
    assert_eq!(heads, [row.clone(), jam]);
    assert_eq!(gantz_store::load_focused_head(&store), Some(row.clone()));
    let gui_state = bevy_gantz_egui::storage::load_gui_state(&store);
    assert!(gui_state.0.open_heads.contains_key(&row));
    assert!(!gui_state.0.open_heads.contains_key(&old_row));
    drop(store);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// An older build read every non-negative integer back as unsigned, and
/// stored each graph under the address of the form it was built in. The
/// upgrade moves each graph to its canonical address. Its commits, the
/// heads and the saved GUI state follow.
#[test]
fn a_format_zero_store_moves_to_canonical_addresses() {
    use gantz_ca::{Commit, Datum, Head};

    fn old_form(datum: &mut Datum) {
        match datum {
            Datum::I64(n) if *n >= 0 => *datum = Datum::U64(*n as u64),
            Datum::Seq(items) => items.iter_mut().for_each(old_form),
            Datum::Map(entries) => entries.iter_mut().for_each(|(_, d)| old_form(d)),
            _ => (),
        }
    }

    let graph = data_graph(node_set_data());
    let canonical = gantz_ca::graph_addr(&graph);
    let mut old = graph;
    for node in old.node_weights_mut() {
        old_form(&mut node.data);
    }
    let old_ga = gantz_ca::graph_addr(&old);
    assert_ne!(old_ga, canonical);
    let commit = Commit::new(std::time::Duration::from_secs(1), None, old_ga);
    let old_ca = gantz_ca::commit_addr(&commit);
    let jam = name("jam");
    let registry = gantz_ca::Registry::from_parts(
        [(old_ga, old)].into(),
        [(old_ca, commit)].into(),
        [(jam.clone(), old_ca)].into(),
    );

    let (mut store, dir) = temp_store();
    let mut persisted = gantz_store::PersistedRegistry::default();
    gantz_store::save_registry_incremental(&mut store, &registry, &mut persisted);
    let old_heads = [Head::Commit(old_ca), Head::Branch(jam.clone())];
    gantz_store::save_open_heads(&mut store, &old_heads);
    let mut gui_state = bevy_gantz_egui::GuiState::default();
    let redo = Head::Branch(jam.clone());
    gui_state.0.redo_stacks.insert(redo.clone(), vec![old_ca]);
    bevy_gantz_egui::storage::save_gui_state(&mut store, &gui_state);

    // Open the store as the app does.
    let (mut registry, unreadable) = gantz_store::load_registry(&store);
    let meta = gantz_store::writable_meta(&store, &unreadable).unwrap();
    assert_eq!(meta.format, 0);
    let mut persisted = gantz_store::PersistedRegistry::from_registry(&registry, unreadable);
    crate::upgrade_store(&mut store, meta.format, &mut registry, &mut persisted);

    let (reloaded, _) = gantz_store::load_registry(&store);
    for registry in [&registry, &reloaded] {
        let head = registry.head(&jam).unwrap();
        assert_ne!(head, old_ca);
        assert_eq!(registry.commits()[&head].graph, canonical);
        for (ga, graph) in registry.graphs() {
            gantz_ca::verify_graph(*ga, graph).unwrap();
        }
    }
    reify_all(&reloaded);
    let new_ca = reloaded.head(&jam).unwrap();
    let heads = gantz_store::load_open_heads(&store).unwrap();
    assert_eq!(heads, vec![Head::Commit(new_ca), Head::Branch(jam)]);
    let gui_state = bevy_gantz_egui::storage::load_gui_state(&store);
    assert_eq!(gui_state.0.redo_stacks[&redo], vec![new_ca]);
    let meta = gantz_store::load_store_meta(&store).unwrap();
    assert_eq!(meta.format, gantz_store::STORE_FORMAT);
    drop(store);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Pin every node type's canonical content address, taken from the first
/// `node_set_data` case per tag. Erased node addresses are
/// wire-stability-critical. Any serde change that shifts one fails here
/// and must be a deliberate decision. Examples are emitting a defaulted
/// field, renaming a field or reordering an enum.
#[test]
fn node_set_addr_pins() {
    let mut seen = std::collections::BTreeMap::new();
    for nd in node_set_data() {
        seen.entry(nd.tag.clone())
            .or_insert_with(|| nd.content_addr().to_string());
    }
    let actual: Vec<(String, String)> = seen.into_iter().collect();
    let expected: Vec<(String, String)> = [
        (
            "Apply",
            "7efc434b814bf22f86e51c95a525c335b050cefe38a37598dd45bce0f1ebfde4",
        ),
        (
            "Await",
            "ae7e6f2aa5a151e730875311da2eaddb271ccf2b21b8043e5a2dc2a36b036e08",
        ),
        (
            "Bang",
            "ac2f4e3d47c7b69a188da461568e9c9c013d1458f68a259ad3c64c3e4055c825",
        ),
        (
            "Bind",
            "0ea35386b3931e735fc8f25d3c50743bf5562218b52d3b23b079152594b36373",
        ),
        (
            "Branch",
            "dfd6ba15af40df9e11f89d8b89e895154ef8dc52249797399b326430c4f2f4e2",
        ),
        (
            "Buffer",
            "a36b996894957580c7787919492d7d88fc2b8b510c238ea2e41bbdf5a61fdb69",
        ),
        (
            "Bus",
            "10ac84d365f318b5116af46dec6c5b400ebcbd3bff1751113096e43e766d791b",
        ),
        (
            "Comment",
            "79f38aa5d65c9b89810731716826dccf21232aaa7d7b95e77389e917c221e30a",
        ),
        (
            "Delay",
            "45b031845977348820dd7e4b21fc53238355d94c9d682f604c1b77f199cc2940",
        ),
        (
            "Envgen",
            "e41e657926d5d8550f52be104fc560cd60aef20cc5e1789f08bb9c35415d50d8",
        ),
        (
            "Expr",
            "95d237d9e0f63806d770c79214c7a7a4f7bf92ad6c850401db772044627b9645",
        ),
        (
            "FnNamedRef",
            "71b52c706fd6459c6cced0cfd3a58035c5e0a10d1862881a37672bd1a8f9366b",
        ),
        (
            "Gui",
            "ea863254205bfa4a6266b6fcb8120c8531ae6fc987b89f3b1ddf4186624a0114",
        ),
        (
            "Identity",
            "01266e1286fc7d37d4f8c4c3c1e4e99ceca5837f9094e5f628a096ffb27217b1",
        ),
        (
            "Inlet",
            "e67bf1330241ba58f249f768fd63e701f90eeed94990a113cd494368bd1e2572",
        ),
        (
            "Inspect",
            "f33771875aa2d1e58ba6d0b78508d3fbefb67bb9cea450a58c661f0c1f8c94ad",
        ),
        (
            "List",
            "f20aafcedb7d1c3ceb69ac6a7cb65e614c440aa448390fd5cd64f07ca2ca17b4",
        ),
        (
            "LoadBang",
            "a0407fcc617d3a5363dd484cf41df1fde19bb1ecd95a839fa3720fa0f4720430",
        ),
        (
            "Log",
            "e342bc3f0fbb7f89223b045a6083a84de3e099074d969aec9b5a5c9f27169c09",
        ),
        (
            "MainBang",
            "8852e60a8d67d07457b145c200b7be7d0c3dc5061b1950b3980781219946af85",
        ),
        (
            "NamedRef",
            "207f946ce3dfee38b4da6616a775f7b575e4f850b4ee945c8c4d061737314cc0",
        ),
        (
            "Number",
            "d22fb1ac39321f2aefb1ab72947d22f1a1ffecaeaacab0d3b3d42bd0466837d0",
        ),
        (
            "Out",
            "5eaa263391e9171e0a7835c8bf75e64ea88f07e7b77d6ab3f8c6760d38c37be6",
        ),
        (
            "Outlet",
            "ffa3e274559c73dbc70ddf73efafb9dae72e8e3d56a84818d16e201ee543f4b6",
        ),
        (
            "Pack",
            "36a4fded818932c8bbfad7cba2748c3ea369d697398a3c1e506e46f4e10ecb42",
        ),
        (
            "Plot",
            "123657d9ed4885c8b05380ef4234bbbd69f94313f069c5cd401531cab56eb256",
        ),
        (
            "Pmini",
            "84670e8d51c15a952187697e06d022ce46e243038fc7d7cb0f2a07925a1d1d6c",
        ),
        (
            "Pplot",
            "6dfe88ae422a217b5a836ee4ac12e047b620458c9c90826ef33d0263993c6ed4",
        ),
        (
            "Ptimeline",
            "3f8b7a9dd3ded859feefbbf73a4e50357650b0877b0e031750b7bfb546a2a5b8",
        ),
        (
            "Pwindow",
            "bb71bc6e5fa46a21697a847a47193bc78cb421c4efd7cb6b504f4268b571c0da",
        ),
        (
            "Sample",
            "ca98f97638d6a61fbee18cdbad8adcf069df1fe385a32720b531edff647f82f6",
        ),
        (
            "ScopeOut",
            "f52e55d37ad94f3c6bd37c78f55282f8b8e934c8f26e075cd1afb32a5eee133c",
        ),
        (
            "Sleep",
            "c2b64d4e118478d3be0f7c5eca933105fafbd788e8ca05e0736e28d9d4e317eb",
        ),
        (
            "Sum",
            "80658975450345544a9d54870972ef3ffe60d100778adbee6113455963254389",
        ),
        (
            "TickBang",
            "5b3327a3738cae95967f9b7969d8ddf07eedf1e681e3e1a45147614fa75a1ea1",
        ),
        (
            "Unit",
            "da058fab687dc2013f75b42e1678d907fa873f5e12dc77e80b1cffe01596cf92",
        ),
        (
            "Unpack",
            "ad01b8b16a5f537d6054fd6fdbc3bc03dfa9b818ab3558178b2fcf51b96515d3",
        ),
        (
            "UpdateBang",
            "674ba08a023408bb47aadfd667ffb1bb6866ff4a5bdf0907b3c1620daf9dfd26",
        ),
    ]
    .into_iter()
    .map(|(t, a)| (t.to_string(), a.to_string()))
    .collect();
    assert_eq!(
        actual, expected,
        "node content addresses changed - if deliberate, repin",
    );
}

/// `PlyphonSugar` is composed into the app's `sugars`, so the DSP nodes
/// serialize as their `~`-prefixed keyword forms rather than the generic
/// `(node ...)` fallback. Guards that the sugar stays wired in.
#[test]
fn dsp_nodes_use_plyphon_keyword_sugar() {
    use gantz_format::Sugar;

    /// The node's wire datum with its `type` tag re-inserted, as the
    /// sugar writer receives it.
    fn tagged_datum(nd: &gantz_ca::NodeData) -> gantz_format::Datum {
        let gantz_ca::Datum::Map(fields) = nd.data.clone() else {
            panic!("node data is not a map");
        };
        gantz_ca::Datum::tagged(&nd.tag, fields)
    }

    let unit = |name: &str| gantz_plyphon::UnitNode::from_unit(name).expect("table row");
    let sugar = crate::node::sugars();
    let cases: [(gantz_ca::NodeData, &str, &str); 12] = [
        (erased_def(&unit("SinOsc")), "Unit", "~sinosc"),
        (erased_def(&unit("Lag")), "Unit", "~lag"),
        (erased_def(&unit("LPF")), "Unit", "~lpf"),
        (erased_def(&gantz_plyphon::Out::default()), "Out", "~out"),
        (
            erased_def(&gantz_plyphon::ScopeOut::default()),
            "ScopeOut",
            "~scopeout",
        ),
        (erased_def(&gantz_plyphon::Pack::default()), "Pack", "~pack"),
        (erased_def(&gantz_plyphon::Sum::default()), "Sum", "~sum"),
        (
            erased_def(&gantz_plyphon::Unpack::default()),
            "Unpack",
            "~unpack",
        ),
        (erased_def(&gantz_plyphon::Bus::default()), "Bus", "~bus"),
        (
            erased_def(&gantz_plyphon::Buffer::default()),
            "Buffer",
            "~buffer",
        ),
        (
            erased_def(&gantz_plyphon::Sample::default()),
            "Sample",
            "~sample",
        ),
        (
            erased_def(&gantz_plyphon::Envgen::default()),
            "Envgen",
            "~envgen",
        ),
    ];
    for (nd, tag, expected) in cases {
        let datum = tagged_datum(&nd);
        assert_eq!(
            sugar.write_spec(tag, &datum).as_deref(),
            Some(expected),
            "default {tag} should sugar to bare `{expected}`",
        );
    }
}

/// The DSP nodes are inert in the control-rate Steel world. They emit
/// placeholder exprs and declare no entrypoints, so a `~sinosc` to `~out`
/// graph compiles through the VM without error. The app's `ToNodeDsp`
/// impl lets a synthdef derive from the same graph. This guards the
/// two-independent-backends design end to end.
#[test]
fn dsp_nodes_are_steel_inert_and_derive() {
    use gantz_core::edge::Edge;
    use gantz_core::node::graph::Graph;
    use gantz_plyphon::derive_synthdef;
    type G = Graph<DynNode>;

    // Two sines packed into one 2-wide edge, across a `~bus`, unpacked,
    // channel 1 to the out. This covers the whole dsp node set, including
    // the routing pair and the boundary. The single-def `derive_synthdef`
    // fuses the boundary to a plain wire.
    let sinosc = || gantz_plyphon::UnitNode::from_unit("SinOsc").expect("SinOsc row");
    let mut g: G = Graph::default();
    let s0 = g.add_node(dsp(sinosc()));
    let s1 = g.add_node(dsp(sinosc()));
    let pk = g.add_node(dsp(gantz_plyphon::Pack::default()));
    let bus = g.add_node(dsp(gantz_plyphon::Bus::default()));
    let up = g.add_node(dsp(gantz_plyphon::Unpack::default()));
    let o = g.add_node(dsp(gantz_plyphon::Out::default()));
    g.add_edge(s0, pk, Edge::new(0.into(), 0.into()));
    g.add_edge(s1, pk, Edge::new(0.into(), 1.into()));
    g.add_edge(pk, bus, Edge::new(0.into(), 0.into()));
    g.add_edge(bus, up, Edge::new(0.into(), 0.into()));
    g.add_edge(up, o, Edge::new(1.into(), 0.into()));

    // A pure-dsp graph compiles through the control-rate VM with no
    // entrypoints and no error.
    let get_node = |_: &gantz_ca::ContentAddr| -> Option<&dyn gantz_core::Node> { None };
    let config = gantz_core::compile::Config::default();
    gantz_core::vm::init(&get_node, &g, &[], &config)
        .expect("DSP graph must compile in the Steel VM");

    // The `~out` sink is discoverable via `ToNodeDsp` and a synthdef
    // derives. The routing pair emits no units.
    let derived = derive_synthdef(&g, 2, "test").expect("derive");
    assert_eq!(
        derived.def.units.len(),
        7,
        "2 SinOsc + fade gain + level/channel muls + Out",
    );
}

/// A head graph with `~sinosc` to `~out` plus unconnected `inlet` and
/// `outlet` nodes flattens correctly and derives a sounding synthdef.
/// Root-level boundaries stay as inert non-DSP markers. Guards the GUI's
/// `flatten_from_registry` path with `DynNode`.
#[test]
fn head_graph_with_unconnected_inlets_derives_sound() {
    use std::time::Duration;

    let text = "\
(graph head
  (s ~sinosc) (out ~out) (i inlet) (o outlet)
  (-> s (out 0)))";
    let registry: DataReg =
        gantz_edit::format::from_str(text, Duration::from_secs(0), crate::node::codec().data())
            .expect("from_str");
    let reified = reify_all(&registry);
    let head = gantz_ca::Head::Branch(name("head"));
    let graph = head_graph(&reified, &registry, &head).expect("head graph");

    let flat = gantz_plyphon::flatten_from_registry(graph, &reified).expect("flatten");
    // The root inlet and outlet survive as markers of the head graph's
    // interface. They are non-DSP, so derivation ignores them.
    assert_eq!(
        flat.node_count(),
        4,
        "sin + out + the two root boundary markers"
    );
    assert_eq!(flat.edge_count(), 1, "the sin -> out edge survives");
    let markers = flat
        .node_indices()
        .filter(|&n| {
            matches!(
                flat[n],
                gantz_plyphon::Flat::Inlet { .. } | gantz_plyphon::Flat::Outlet { .. }
            )
        })
        .count();
    assert_eq!(markers, 2, "the boundaries are kept as markers");

    let regions = gantz_plyphon::derive_synthdefs(&flat, 1, "head").expect("derive");
    assert_eq!(regions.len(), 1, "one region");
    let names: Vec<&str> = regions[0]
        .derived
        .def
        .units
        .iter()
        .map(|u| u.name.as_str())
        .collect();
    let expected = [
        "SinOsc",
        "Line",
        "BinaryOpUGen",
        "BinaryOpUGen",
        "BinaryOpUGen",
        "Out",
    ];
    assert_eq!(names, expected);
    assert_eq!(
        regions[0].derived.gains.len(),
        1,
        "the out carries a fade gain"
    );
}

/// A nested graph of DSP nodes lowers through the instancing pass. The
/// ref stays an instance marker. The child's `~lag` derives into the
/// shared child def. The resolved part's binding carries the lag's
/// absolute nested path, which reaches the node's live param state in the
/// VM. The audio driver's param sync relies on that contract. Guards the
/// whole nested-DSP pipeline end to end with the app's real node type.
#[test]
fn nested_dsp_graph_flattens_derives_and_bridges_state() {
    use gantz_plyphon::ToNodeDsp;
    use std::time::Duration;

    // The child `env:1` chains inlet, ~lag and outlet. The parent `env`
    // chains ~sinosc, ref and ~out.
    let text = "\
(graph env:1
  (i inlet) (l ~lag) (o outlet)
  (-> i (l 0)) (-> l o))

(graph env
  (s ~sinosc) (sub (ref env:1)) (out ~out)
  (-> s (sub 0)) (-> sub (out 0)))";
    let registry: DataReg =
        gantz_edit::format::from_str(text, Duration::from_secs(0), crate::node::codec().data())
            .expect("from_str");
    let reified = reify_all(&registry);
    let parent_head = gantz_ca::Head::Branch(name("env"));
    let child_head = gantz_ca::Head::Branch(name("env:1"));
    let parent = head_graph(&reified, &registry, &parent_head).expect("env graph");
    let child = head_graph(&reified, &registry, &child_head).expect("env:1 graph");

    // The flattened path must carry the ref index within the parent and
    // the lag index within the child.
    let ref_ix = parent
        .node_indices()
        .find(|&n| as_named_ref(&parent[n]).is_some())
        .expect("ref node")
        .index();
    let lag_ix = child
        .node_indices()
        .find(|&n| child[n].to_node_dsp().is_some())
        .expect("lag node")
        .index();

    let flat = gantz_plyphon::flatten_from_registry(parent, &reified).expect("flatten");
    // The DSP-bearing child lowers as an instance marker by default.
    let markers = flat
        .node_indices()
        .filter(|&n| matches!(flat[n], gantz_plyphon::Flat::Instance { .. }))
        .count();
    assert_eq!(markers, 1, "the ref stays an instance marker");
    let children = gantz_plyphon::flatten_instance_children(&flat, &reified).expect("children");
    let resolve = |ca: &gantz_ca::ContentAddr| children.get(ca);
    let mut cache = gantz_plyphon::DefCache::new();
    let template = gantz_plyphon::derive_template(&flat, 1, &resolve, &mut cache).expect("derive");
    let parts = gantz_plyphon::instantiate(&template, &cache);
    let binding = parts
        .iter()
        .flat_map(|p| p.params.iter())
        .find(|b| b.node_path == [ref_ix, lag_ix])
        .expect("a param binding keyed by the lag's nested path");

    // The binding's path reaches the nested lag's live param state in a VM
    // compiled from the same un-flattened graph.
    let builtins = builtins_with_instances(&crate::conf());
    let codec = crate::node::codec();
    let reg_env = env(&registry, &reified, &builtins, &codec);
    let get_node = |ca: &gantz_ca::ContentAddr| reg_env.node(ca);
    let config = gantz_core::compile::Config::default();
    let (mut vm, _compiled) =
        gantz_core::vm::init(&get_node, parent, &[], &config).expect("vm init");
    let key = binding
        .key
        .as_deref()
        .expect("the lag's dur binding is keyed");
    assert_eq!(key, "dur");
    let (value, pending) =
        gantz_plyphon::param::drain_param_keyed(&mut vm, &binding.node_path, key)
            .expect("nested lag param state");
    assert_eq!(
        value,
        f64::from(0.1f32),
        "the descriptor's dur default (widened from its f32)",
    );
    assert!(pending.is_empty());
}

/// Two references to one DSP child share a single derived variant. There
/// is one `DefCache` entry. Both resolved parts name the same
/// content-hashed def, with per-instance absolute binding paths. Guards
/// the install-once spawn-many contract end to end with the app's real
/// node type.
#[test]
fn instanced_refs_share_one_variant() {
    use std::time::Duration;

    let text = "\
(graph voice
  (s ~sinosc) (out ~out)
  (-> s (out 0)))

(graph env
  (a (ref voice)) (b (ref voice)))";
    let registry: DataReg =
        gantz_edit::format::from_str(text, Duration::from_secs(0), crate::node::codec().data())
            .expect("from_str");
    let reified = reify_all(&registry);
    let head = gantz_ca::Head::Branch(name("env"));
    let parent = head_graph(&reified, &registry, &head).expect("env graph");

    let flat = gantz_plyphon::flatten_from_registry(parent, &reified).expect("flatten");
    let children = gantz_plyphon::flatten_instance_children(&flat, &reified).expect("children");
    let resolve = |ca: &gantz_ca::ContentAddr| children.get(ca);
    let mut cache = gantz_plyphon::DefCache::new();
    let template = gantz_plyphon::derive_template(&flat, 1, &resolve, &mut cache).expect("derive");
    assert_eq!(cache.len(), 1, "both refs share one variant");
    let parts = gantz_plyphon::instantiate(&template, &cache);
    assert_eq!(parts.len(), 2, "one spawn per instance");
    assert_eq!(parts[0].def.name, parts[1].def.name, "one shared def");
    assert_ne!(parts[0].key, parts[1].key, "distinct identities");
    let mut prefixes: Vec<usize> = parts.iter().map(|p| p.params[0].node_path[0]).collect();
    prefixes.sort_unstable();
    prefixes.dedup();
    assert_eq!(prefixes.len(), 2, "bindings carry per-instance prefixes");
}

/// `~unpack`'s placeholder expr honours the multi-output contract for any
/// `count`. It is a single value for one output and a list of values
/// otherwise. A wrong shape fails `vm::init`'s compile.
#[test]
fn unpack_expr_is_steel_inert_for_any_count() {
    use gantz_core::edge::Edge;
    use gantz_core::node::graph::Graph;
    type G = Graph<DynNode>;

    for count in [1usize, 2, 3] {
        let mut unpack = gantz_plyphon::Unpack::default();
        unpack.set_count(count);
        let mut g: G = Graph::default();
        let sinosc = gantz_plyphon::UnitNode::from_unit("SinOsc").expect("SinOsc row");
        let s = g.add_node(dsp(sinosc));
        let up = g.add_node(dsp(unpack));
        let insp = g.add_node(Box::new(gantz_egui::node::Inspect::default()) as DynNode);
        g.add_edge(s, up, Edge::new(0.into(), 0.into()));
        // An edge off the last output forces the expr's output shape through
        // the lowerer.
        g.add_edge(up, insp, Edge::new(((count - 1) as u16).into(), 0.into()));

        let get_node = |_: &gantz_ca::ContentAddr| -> Option<&dyn gantz_core::Node> { None };
        let config = gantz_core::compile::Config::default();
        let eps = gantz_core::compile::push_pull_entrypoints(&get_node, &g);
        gantz_core::vm::init(&get_node, &g, &eps, &config)
            .unwrap_or_else(|e| panic!("~unpack count {count} must compile: {e:?}"));
    }
}

/// A control input on a DSP node. Connecting a `number` to `~sinosc`'s
/// freq socket and pushing the number writes the number's value into
/// `~sinosc`'s VM state. The dsp driver then applies it via
/// `set_control`. Guards the control to dsp bridge end to end on the
/// Steel side.
#[test]
fn control_input_writes_dsp_node_state() {
    use gantz_core::compile::{EvalKind, entry_fn_name, push_pull_entrypoints};
    use gantz_core::edge::Edge;
    use gantz_core::node::graph::Graph;
    use gantz_core::steel::SteelVal;
    type G = Graph<DynNode>;

    // The number is a push source. It feeds ~sinosc.freq, the control
    // input at index 0.
    let mut g: G = Graph::default();
    let sinosc = gantz_plyphon::UnitNode::from_unit("SinOsc").expect("SinOsc row");
    let num = g.add_node(Box::new(gantz_egui::node::Number::default()) as DynNode);
    let sine = g.add_node(dsp(sinosc));
    g.add_edge(num, sine, Edge::new(0.into(), 0.into()));

    let get_node = |_: &gantz_ca::ContentAddr| -> Option<&dyn gantz_core::Node> { None };
    let config = gantz_core::compile::Config::default();
    let eps = push_pull_entrypoints(&get_node, &g);
    let (mut vm, _compiled) =
        gantz_core::vm::init(&get_node, &g, &eps, &config).expect("compile number -> ~sinosc");

    // Stamp the firing time the queued control update should carry, set the
    // number's value, then fire its push entrypoint.
    vm.update_value(gantz_core::ARGS, gantz_core::args::time(1.25));
    gantz_core::node::state::update_value(&mut vm, &[num.index()], SteelVal::NumV(440.0))
        .expect("set number state");
    let ep = eps
        .iter()
        .find(|ep| {
            ep.0.iter()
                .any(|s| s.kind == EvalKind::Push && s.path == [num.index()])
        })
        .expect("number push entrypoint");
    vm.call_function_by_name_with_args(&entry_fn_name(&ep.id()), vec![])
        .expect("push number");

    // A non-draining peek reports the queued-update count the inspector
    // shows. It must not drain the queue.
    let queued = gantz_core::node::state::extract_value(&vm, &[sine.index()])
        .expect("extract ~sinosc state")
        .expect("~sinosc state present");
    assert_eq!(
        gantz_plyphon::param::pending_len_total(&gantz_core::datum::of_steel(&queued).unwrap()),
        1,
        "pending_len_total must count the queued update without draining",
    );

    // The control value landed in ~sinosc's freq param. The current value
    // is updated, and the timestamped update is queued for the dsp driver.
    let (value, pending) =
        gantz_plyphon::param::drain_param_keyed(&mut vm, &[sine.index()], "freq")
            .expect("~sinosc param state present");
    assert_eq!(value, 440.0, "control input must update the param value");
    assert_eq!(
        pending,
        vec![(1.25, 440.0)],
        "control input must queue (time, value) for sample-accurate scheduling",
    );
}

/// The hybrid side of `~sinosc`'s freq input. A dsp source pushed through
/// it must not touch the param state. Dsp placeholder outputs are
/// non-numeric by contract, so the `number?` guard skips the write. The
/// derived def reads the wire instead, so a queued update would have no
/// param to drain into and `pending` would grow without bound.
#[test]
fn dsp_wire_into_freq_leaves_param_state_untouched() {
    use gantz_core::compile::push_pull_entrypoints;
    use gantz_core::edge::Edge;
    use gantz_core::node::graph::Graph;
    use gantz_core::steel::SteelVal;
    type G = Graph<DynNode>;

    // The number feeds ~lag's dsp input, which feeds ~sinosc.freq. Pushing
    // the number fires the whole chain, so the lag's placeholder reaches
    // the freq input.
    let unit = |name: &str| gantz_plyphon::UnitNode::from_unit(name).expect("table row");
    let mut g: G = Graph::default();
    let num = g.add_node(Box::new(gantz_egui::node::Number::default()) as DynNode);
    let lag = g.add_node(dsp(unit("Lag")));
    let sine = g.add_node(dsp(unit("SinOsc")));
    g.add_edge(num, lag, Edge::new(0.into(), 0.into()));
    g.add_edge(lag, sine, Edge::new(0.into(), 0.into()));

    let get_node = |_: &gantz_ca::ContentAddr| -> Option<&dyn gantz_core::Node> { None };
    let config = gantz_core::compile::Config::default();
    let eps = push_pull_entrypoints(&get_node, &g);
    let (mut vm, _compiled) = gantz_core::vm::init(&get_node, &g, &eps, &config)
        .expect("compile number -> ~lag -> ~sinosc");

    vm.update_value(gantz_core::ARGS, gantz_core::args::time(1.25));
    gantz_core::node::state::update_value(&mut vm, &[num.index()], SteelVal::NumV(440.0))
        .expect("set number state");
    fire_push(&mut vm, &eps, num.index());

    let (value, pending) =
        gantz_plyphon::param::drain_param_keyed(&mut vm, &[sine.index()], "freq")
            .expect("~sinosc param state present");
    assert_eq!(
        value, 220.0,
        "a dsp wire must not overwrite the param value (the descriptor default)",
    );
    assert!(
        pending.is_empty(),
        "a dsp wire must not queue param updates",
    );
}

/// `~scopeout`'s control side. Firing its trigger input outputs the
/// per-channel ring-buffer state the dsp driver fills as a list of rings
/// on output 0, and the channel count on output 1. Here the rings are
/// seeded directly in place of the driver's `push_ring`. A `number`
/// pushes the trigger, and the outputs land downstream in `inspect`
/// nodes. Guards the dsp to control read-out path and the two-output
/// `branches` contract on the Steel side.
#[test]
fn scopeout_trigger_outputs_rings_and_channels() {
    use gantz_core::compile::push_pull_entrypoints;
    use gantz_core::edge::Edge;
    use gantz_core::node::graph::Graph;
    use gantz_core::steel::SteelVal;
    type G = Graph<DynNode>;

    // The number feeds ~scopeout's trigger, input 1 after the dsp input.
    // Output 0 feeds `samples` and output 1 feeds `chans`.
    let mut g: G = Graph::default();
    let num = g.add_node(Box::new(gantz_egui::node::Number::default()) as DynNode);
    let tap = g.add_node(dsp(gantz_plyphon::ScopeOut::default()));
    let samples = g.add_node(Box::new(gantz_egui::node::Inspect::default()) as DynNode);
    let chans = g.add_node(Box::new(gantz_egui::node::Inspect::default()) as DynNode);
    g.add_edge(num, tap, Edge::new(0.into(), 1.into()));
    g.add_edge(tap, samples, Edge::new(0.into(), 0.into()));
    g.add_edge(tap, chans, Edge::new(1.into(), 0.into()));

    let get_node = |_: &gantz_ca::ContentAddr| -> Option<&dyn gantz_core::Node> { None };
    let config = gantz_core::compile::Config::default();
    let eps = push_pull_entrypoints(&get_node, &g);
    let (mut vm, _compiled) =
        gantz_core::vm::init(&get_node, &g, &eps, &config).expect("compile number -> ~scopeout");

    let ring = |vals: &[f64]| -> SteelVal {
        SteelVal::ListV(vals.iter().map(|&v| SteelVal::NumV(v)).collect())
    };
    let channel_count = |vm: &gantz_core::steel::steel_vm::engine::Engine| -> f64 {
        let ch = gantz_core::node::state::extract_value(vm, &[chans.index()])
            .expect("extract channel inspect")
            .expect("channel inspect present");
        match ch {
            SteelVal::IntV(i) => i as f64,
            SteelVal::NumV(f) => f,
            other => panic!("output 1 must be a number, got {other:?}"),
        }
    };

    // Seed the tap with one ring of known samples, as the dsp driver
    // would. Then fire the number's push entrypoint. It triggers the tap,
    // which fires both outputs into the inspect nodes.
    let rings = SteelVal::ListV(vec![ring(&[1.0, 2.0, 3.0])].into_iter().collect());
    gantz_core::node::state::update_value(&mut vm, &[tap.index()], rings.clone())
        .expect("seed rings");
    fire_push(&mut vm, &eps, num.index());

    // Output 0: the list of rings, unchanged.
    let got = gantz_core::node::state::extract_value(&vm, &[samples.index()])
        .expect("extract samples inspect")
        .expect("samples inspect present");
    assert_eq!(got, rings, "output 0 must be the per-channel rings");

    // Output 1: the channel count is the number of rings.
    assert_eq!(channel_count(&vm), 1.0, "one ring -> channel count 1");

    // A second, wider write, as for a stereo tap after a rewire. The count
    // follows.
    let rings = SteelVal::ListV(
        vec![ring(&[1.0, 2.0]), ring(&[-1.0, -2.0])]
            .into_iter()
            .collect(),
    );
    gantz_core::node::state::update_value(&mut vm, &[tap.index()], rings)
        .expect("seed stereo rings");
    fire_push(&mut vm, &eps, num.index());
    assert_eq!(channel_count(&vm), 2.0, "two rings -> channel count 2");
}

/// A push arriving through `~scopeout`'s dsp input rather than the control
/// trigger must not surface the buffer. The node's `branches` gates the
/// outlets on the trigger, so a plot downstream does not update on an
/// inert dsp-edge push.
#[test]
fn scopeout_suppresses_output_without_trigger() {
    use gantz_core::edge::Edge;
    use gantz_core::node::graph::Graph;
    use gantz_core::steel::SteelVal;
    type G = Graph<DynNode>;

    // The number feeds ~scopeout's dsp input 0. Output 0 feeds the
    // inspect. Firing the number pushes the dsp input and leaves trigger
    // input 1 inactive.
    let mut g: G = Graph::default();
    let num = g.add_node(Box::new(gantz_egui::node::Number::default()) as DynNode);
    let tap = g.add_node(dsp(gantz_plyphon::ScopeOut::default()));
    let inspect = g.add_node(Box::new(gantz_egui::node::Inspect::default()) as DynNode);
    g.add_edge(num, tap, Edge::new(0.into(), 0.into()));
    g.add_edge(tap, inspect, Edge::new(0.into(), 0.into()));

    let get_node = |_: &gantz_ca::ContentAddr| -> Option<&dyn gantz_core::Node> { None };
    let config = gantz_core::compile::Config::default();
    let eps = gantz_core::compile::push_pull_entrypoints(&get_node, &g);
    let (mut vm, _compiled) = gantz_core::vm::init(&get_node, &g, &eps, &config)
        .expect("compile number -> ~scopeout dsp");

    let ring: SteelVal = SteelVal::ListV(
        vec![SteelVal::NumV(1.0), SteelVal::NumV(2.0)]
            .into_iter()
            .collect(),
    );
    let rings: SteelVal = SteelVal::ListV(vec![ring].into_iter().collect());
    gantz_core::node::state::update_value(&mut vm, &[tap.index()], rings).expect("seed rings");

    fire_push(&mut vm, &eps, num.index());

    // The output was suppressed, so the inspect node's state stays the
    // initial `Void`.
    let got = gantz_core::node::state::extract_value(&vm, &[inspect.index()])
        .expect("extract inspect state")
        .expect("inspect state present");
    assert!(
        matches!(got, SteelVal::Void),
        "a dsp-only push must not surface the buffer, got {got:?}",
    );
}

/// Lowering a hand-authored `mul` declared in base.gantz's index order
/// must reproduce base.gantz's `mul` `GraphAddr`. This proves verbatim
/// `src` capture, declaration-order indexing and the load path all agree
/// with the content-addressed registry. The expected address is
/// recomputed from base.gantz's own graph rather than its stored key.
#[test]
fn lower_mul_matches_base_graph_addr() {
    use std::time::Duration;

    let base: DataReg =
        gantz_edit::export::parse_export(gantz_base::BYTES, crate::node::codec().data())
            .expect("parse base");
    let base_head = gantz_ca::Head::Branch(name("mul"));
    let base_graph = base.head_graph(&base_head).expect("base mul graph");
    let base_addr = gantz_ca::ContentAddr::from(gantz_ca::graph_addr(base_graph)).to_string();

    let text = "\
(graph mul
  (m (expr (* $l $r)))
  (l (inlet \"number\" \"left operand\")) (r (inlet \"number\" \"right operand\")) (out (outlet \"number\" \"product\"))
  (-> l (m 0)) (-> r (m 1)) (-> m out))";
    let mine: DataReg =
        gantz_edit::format::from_str(text, Duration::from_secs(0), crate::node::codec().data())
            .expect("lower");
    let head = gantz_ca::Head::Branch(name("mul"));
    let graph = mine.head_graph(&head).expect("mul graph");
    let my_addr = gantz_ca::ContentAddr::from(gantz_ca::graph_addr(graph)).to_string();

    assert_eq!(my_addr, base_addr, "lowered mul graph addr must match base");
}

/// base.gantz loads, re-serializes and reloads. Its names and head commit
/// addresses are preserved exactly, because it is internally consistent
/// and needs no healing.
#[test]
fn base_gantz_loads_and_reserializes() {
    use std::collections::BTreeSet;
    use std::time::Duration;

    let base: DataReg =
        gantz_edit::export::parse_export(gantz_base::BYTES, crate::node::codec().data())
            .expect("parse base");
    let text =
        gantz_edit::format::to_string(&base, crate::node::codec().data()).expect("to_string");
    let back: DataReg =
        gantz_edit::format::from_str(&text, Duration::from_secs(0), crate::node::codec().data())
            .expect("from_str");

    let base_names: BTreeSet<_> = base.heads().map(|(n, _)| n.clone()).collect();
    let back_names: BTreeSet<_> = back.heads().map(|(n, _)| n.clone()).collect();
    assert_eq!(
        base_names, back_names,
        "names preserved\n--- text ---\n{text}"
    );

    for (name, head) in base.heads() {
        assert_eq!(
            Some(head),
            back.head(name),
            "commit addr for `{name}` preserved",
        );
    }
}

/// Nested graphs are ordinary named graphs referenced by `(ref ...)`, so
/// a parent referencing a `<parent>:<n>` child round-trips. Both graph
/// addresses are preserved through two text round-trips.
#[test]
fn nested_graph_roundtrips() {
    use std::time::Duration;

    let now = Duration::from_secs(42);
    let text1 = "\
(graph env:1
  (i inlet) (o outlet)
  (e (expr (+ $x 1)))
  (-> i (e 0)) (-> e o))

(graph env
  (in inlet) (out outlet)
  (sub (ref env:1))
  (-> in (sub 0)) (-> sub out))";
    let e1: DataReg =
        gantz_edit::format::from_str(text1, now, crate::node::codec().data()).expect("from_str 1");
    let text2 = gantz_edit::format::to_string(&e1, crate::node::codec().data()).expect("to_string");
    let e2: DataReg =
        gantz_edit::format::from_str(&text2, now, crate::node::codec().data()).expect("from_str 2");

    for n in ["env", "env:1"] {
        let head = gantz_ca::Head::Branch(name(n));
        let g1 = e1.head_graph(&head).expect("g1");
        let g2 = e2.head_graph(&head).expect("g2");
        assert_eq!(
            gantz_ca::graph_addr(g1),
            gantz_ca::graph_addr(g2),
            "graph addr for `{n}` must survive round-trip\n--- text2 ---\n{text2}",
        );
    }
}

/// The serializer's output is reader-valid Steel. Steel's own parser
/// accepts every form. The whole format design rests on this property.
#[test]
fn output_is_valid_steel() {
    use std::time::Duration;

    let text1 = "\
(graph g
  (n (number))
  (s (expr (values $x (* $x 2)) #:out 2))
  (b (branch (if $v (list 0 0) (list 1 0)) \"10\" \"01\"))
  (c (comment \"hello world\" 16 2))
  (l (log warn))
  (-> n (s 0)) (-> (s 1) (b 0)))";
    let registry: DataReg =
        gantz_edit::format::from_str(text1, Duration::from_secs(0), crate::node::codec().data())
            .expect("from_str");
    let out =
        gantz_edit::format::to_string(&registry, crate::node::codec().data()).expect("to_string");
    steel::parser::parser::Parser::parse(&out)
        .unwrap_or_else(|e| panic!("output is not valid Steel: {e}\n--- output ---\n{out}"));
}

/// A `tick!` node compiles to valid, runnable Steel. `base.gantz` does not
/// use `tick!`, so this is the only coverage of its constant-duration expr
/// and the push entrypoint that its `Node::push_eval` declares.
#[test]
fn tick_node_compiles() {
    use std::time::Duration;

    let text = "\
(graph g
  (t (tick-bang #:rate 2))
  (l (log warn))
  (-> t (l 0)))";
    let registry: DataReg =
        gantz_edit::format::from_str(text, Duration::from_secs(0), crate::node::codec().data())
            .expect("from_str");
    let reified = reify_all(&registry);
    let head = gantz_ca::Head::Branch(name("g"));
    let graph = head_graph(&reified, &registry, &head).expect("g graph");

    let builtins = builtins_with_instances(&crate::conf());
    let codec = crate::node::codec();
    let reg_env = env(&registry, &reified, &builtins, &codec);
    let get_node = |ca: &gantz_ca::ContentAddr| reg_env.node(ca);

    let entrypoints = gantz_core::compile::push_pull_entrypoints(&get_node, graph);
    assert_eq!(
        entrypoints.len(),
        1,
        "tick! must register exactly one push entrypoint",
    );

    for config in [
        gantz_core::compile::Config::default(),
        gantz_core::compile::Config {
            validate_ir: true,
            emit_all_node_fns: true,
        },
    ] {
        gantz_core::vm::init(&get_node, graph, &entrypoints, &config).unwrap_or_else(|e| {
            panic!(
                "tick! graph failed to compile:\n{}",
                gantz_core::vm::error_chain(&e),
            )
        });
    }
}

/// A graph with two `load!` nodes compiles with every app entrypoint, and
/// its one load entrypoint covers both nodes and evaluates. Each `load!` also
/// declares a push entrypoint for its double-click. The load entrypoint must
/// compile beside them.
#[test]
fn load_node_compiles_and_evaluates() {
    use std::time::Duration;

    let text = "\
(graph g
  (a load-bang)
  (b load-bang)
  (l (log warn))
  (-> a (l 0))
  (-> b (l 0)))";
    let registry: DataReg =
        gantz_edit::format::from_str(text, Duration::from_secs(0), crate::node::codec().data())
            .expect("from_str");
    let reified = reify_all(&registry);
    let head = gantz_ca::Head::Branch(name("g"));
    let graph = head_graph(&reified, &registry, &head).expect("g graph");

    let builtins = builtins_with_instances(&crate::conf());
    let codec = crate::node::codec();
    let reg_env = env(&registry, &reified, &builtins, &codec);
    let get_node = |ca: &gantz_ca::ContentAddr| reg_env.node(ca);

    let load =
        bevy_gantz_egui::node::load_bang::entrypoint(&get_node, graph).expect("load! entrypoint");
    assert_eq!(load.0.len(), 2, "one source per load! node");
    let entrypoints = bevy_gantz_egui::entrypoints(&get_node, graph);

    for config in [
        gantz_core::compile::Config::default(),
        gantz_core::compile::Config {
            validate_ir: true,
            emit_all_node_fns: true,
        },
    ] {
        let (mut vm, _) = gantz_core::vm::init(&get_node, graph, &entrypoints, &config)
            .unwrap_or_else(|e| {
                panic!(
                    "load! graph failed to compile:\n{}",
                    gantz_core::vm::error_chain(&e),
                )
            });
        let fn_name = gantz_core::compile::entry_fn_name(&load.id());
        vm.call_function_by_name_with_args(&fn_name, vec![])
            .expect("load! entry fn evaluates");
    }
}

/// Importing a commit whose parent is not present in the file records that
/// commit as a root. The parent is cleared with a warning.
#[test]
fn import_clears_absent_parent() {
    use std::time::Duration;

    let text = "\
(graph g (e (expr 1)))
(commits (\"abcd1234\" (time 5 0) (parent \"deadbeef\") (graph g)))
(names (gname \"abcd1234\"))";
    let registry: DataReg =
        gantz_edit::format::from_str(text, Duration::from_secs(0), crate::node::codec().data())
            .expect("import");
    let commit = registry.named_commit(&name("gname")).expect("commit");
    assert_eq!(commit.parent, None, "absent parent must be cleared to None");
}

/// The Export-level format round-trips `(layout ...)` view state. Node
/// positions and the camera survive two text round-trips.
#[test]
fn layout_roundtrips() {
    use std::time::Duration;

    let now = Duration::from_secs(5);
    let text1 = "\
(graph mul
  (m (expr (* $l $r)))
  (l inlet) (r inlet) (out outlet)
  (-> l (m 0)) (-> r (m 1)) (-> m out))

(layout mul
  (m -10 20) (l 3.5 -4.5)
  (camera 25 -15 1.5))";

    let e1: DataReg =
        gantz_edit::format::from_str(text1, now, crate::node::codec().data()).expect("from_str 1");
    let head = e1.head(&name("mul")).expect("mul name");
    let view = gantz_edit::section::view(&e1, &head).expect("view");
    // `m` is node index 0, `l` is 1.
    assert_eq!(
        view.layout.get(&gantz_edit::NodeId(0)).map(|p| (p.x, p.y)),
        Some((-10.0, 20.0))
    );
    assert_eq!(
        view.layout.get(&gantz_edit::NodeId(1)).map(|p| (p.x, p.y)),
        Some((3.5, -4.5))
    );
    assert_eq!((view.camera.center.x, view.camera.center.y), (25.0, -15.0));
    assert_eq!(view.camera.zoom, 1.5);

    let text2 = gantz_edit::format::to_string(&e1, crate::node::codec().data()).expect("to_string");
    let e2: DataReg =
        gantz_edit::format::from_str(&text2, now, crate::node::codec().data()).expect("from_str 2");
    let head2 = e2.head(&name("mul")).expect("mul name 2");
    let view2 = gantz_edit::section::view(&e2, &head2).expect("view 2");
    assert_eq!(view.layout.len(), view2.layout.len());
    assert_eq!(
        view2.layout.get(&gantz_edit::NodeId(0)).map(|p| (p.x, p.y)),
        Some((-10.0, 20.0))
    );
    assert_eq!(view2.camera, view.camera);
}

/// The legacy `(scene min-x min-y max-x max-y)` view form still parses.
/// It maps to a camera centred on the rect at the default zoom.
#[test]
fn legacy_scene_form_parses_to_camera() {
    use std::time::Duration;

    let now = Duration::from_secs(5);
    let text = "\
(graph mul
  (m (expr (* $l $r)))
  (l inlet) (r inlet) (out outlet)
  (-> l (m 0)) (-> r (m 1)) (-> m out))

(layout mul
  (m -10 20)
  (scene -50 -50 100 100))";

    let e: DataReg =
        gantz_edit::format::from_str(text, now, crate::node::codec().data()).expect("from_str");
    let head = e.head(&name("mul")).expect("mul name");
    let view = gantz_edit::section::view(&e, &head).expect("view");
    // Centre of (-50,-50)..(100,100), default zoom.
    assert_eq!((view.camera.center.x, view.camera.center.y), (25.0, 25.0));
    assert_eq!(view.camera.zoom, 1.0);
}

/// A clipboard payload round-trips through the `.gantz` text format. The
/// copied subgraph, its node positions and edges survive copy, text and
/// paste. The serialized payload is reader-valid Steel.
#[test]
fn clipboard_round_trips_through_gantz_text() {
    use bevy_egui::egui;
    use gantz_edit::export;
    use std::collections::HashSet;

    // The clipboard operates on the working graph's data form.
    let mut graph = data_graph([
        erased(&gantz_core::node::Identity),
        erased(&gantz_core::node::Identity),
    ]);
    let (a, b) = (0.into(), 1.into());
    graph.add_edge(a, b, gantz_core::Edge::new(0.into(), 0.into()));

    let registry = DataReg::default();
    let mut layout = gantz_edit::Layout::default();
    layout.insert(gantz_edit::NodeId(0), egui::pos2(1.0, 2.0));
    layout.insert(gantz_edit::NodeId(1), egui::pos2(3.0, 4.0));
    let selected: HashSet<gantz_core::node::graph::NodeIx> = [a, b].into_iter().collect();

    let copied = export::copy(&registry, &graph, &selected, &layout, &[]);
    let text =
        export::copied_to_string(&copied, crate::node::codec().data()).expect("copied to text");
    // The clipboard payload is itself reader-valid `.gantz` text.
    steel::parser::parser::Parser::parse(&text)
        .unwrap_or_else(|e| panic!("clipboard text is not valid Steel: {e}\n{text}"));

    let back: export::Copied =
        export::copied_from_str(&text, crate::node::codec().data()).expect("copied from text");
    assert_eq!(back.graph.node_count(), 2);
    assert_eq!(back.graph.edge_count(), 1);
    assert_eq!(
        back.positions
            .get(&gantz_edit::NodeId(0))
            .map(|p| (p.x, p.y)),
        Some((1.0, 2.0)),
    );
    assert_eq!(
        back.positions
            .get(&gantz_edit::NodeId(1))
            .map(|p| (p.x, p.y)),
        Some((3.0, 4.0)),
    );
}

/// A duplicate gives the new nodes the state of the nodes they copy, by their
/// new paths, with the state of a nested graph by its nested paths. An
/// unrelated node stays out.
#[test]
fn duplicate_carries_node_state_to_the_new_nodes() {
    use gantz_ca::Datum;
    use std::collections::HashSet;

    let mut graph = data_graph([
        erased(&gantz_core::node::Identity),
        erased(&gantz_core::node::Identity),
    ]);
    let mut registry = DataReg::default();
    let mut view = gantz_edit::SceneView::default();
    let mut head_state = gantz_egui::widget::gantz::OpenHeadState::default();
    let state = [
        (vec![0], Datum::I64(1)),
        (vec![1], Datum::I64(2)),
        (vec![1, 3], Datum::I64(3)),
    ];
    let pasted = gantz_egui::ops::duplicate_nodes(
        &mut registry,
        None,
        &mut graph,
        &mut view,
        &mut head_state,
        &HashSet::from([1.into()]),
        &state,
        &crate::node::codec(),
    );
    let expected = vec![(vec![2], Datum::I64(2)), (vec![2, 3], Datum::I64(3))];
    assert_eq!(pasted, Some(expected));
    assert_eq!(graph.node_count(), 3);
}

/// Editing a nested child commits it to a new address. `resync::resync` must
/// then propagate that up to its parent and recommit the parent, so its
/// `NamedRef` references the child's new graph.
#[test]
fn resync_propagates_child_edit_to_parent() {
    use gantz_core::node::{Identity, Ref};
    use gantz_edit::NamedRef;
    use std::time::Duration;

    let ts = Duration::from_secs(0);
    let mut registry = DataReg::default();

    // Child "p:1": a single node.
    let child = data_graph([erased(&Identity)]);
    let (child_old, child_addr) = commit_to_name(&mut registry, ts, child, &name("p:1"));

    // Parent "p": a sync-enabled NamedRef to "p:1"'s head graph.
    let parent = data_graph([erased(&NamedRef::with_sync(
        name("p:1"),
        Ref::new(child_addr.into()),
    ))]);
    let (parent_old, _) = commit_to_name(&mut registry, ts, parent, &name("p"));

    // Edit the child: commit a different graph under "p:1".
    let child2 = data_graph([erased(&Identity), erased(&Identity)]);
    let (child_new, child2_addr) = commit_to_name(&mut registry, ts, child2, &name("p:1"));
    assert_ne!(child_old, child_new);

    // Resync: the parent must follow the child's new head graph.
    let moves = gantz_edit::resync::resync(&mut registry, ts);
    assert!(
        moves.iter().any(|m| m.name == name("p")),
        "parent should have recommitted: {moves:?}"
    );

    let parent_new = registry.head(&name("p")).unwrap();
    assert_ne!(parent_old, parent_new, "parent commit must change");
    let reified = reify_all(&registry);
    let p_graph = reified.get(&registry.commits()[&parent_new].graph).unwrap();
    let points_at_new_child = p_graph.node_weights().any(|n| {
        as_named_ref(n)
            .map(|nr| nr.content_addr() == child2_addr.into())
            .unwrap_or(false)
    });
    assert!(
        points_at_new_child,
        "parent's NamedRef must reference the child's new graph"
    );
}

/// Forking a graph with a nested child gives the fork its own child.
/// `resync::fork_nested` copies the `parent:*` subtree to the fork and
/// rewrites its references. The original's children are untouched.
#[test]
fn fork_nested_gives_independent_children() {
    use gantz_core::node::{Identity, Ref};
    use gantz_edit::NamedRef;
    use std::time::Duration;

    let ts = Duration::from_secs(0);
    let mut registry = DataReg::default();

    // Child "A:1" and parent "A" referencing it.
    let child = data_graph([erased(&Identity)]);
    let (_, child_addr) = commit_to_name(&mut registry, ts, child, &name("A:1"));
    let parent = data_graph([erased(&NamedRef::with_sync(
        name("A:1"),
        Ref::new(child_addr.into()),
    ))]);
    commit_to_name(&mut registry, ts, parent, &name("A"));

    // Fork A to B with a fresh commit over A's graph, as `on_branch_head`
    // does. B initially references A's child A:1.
    let a_commit = registry.head(&name("A")).unwrap();
    let a_graph = registry.commits()[&a_commit].graph;
    let b_commit = registry.commit_graph(ts, Some(a_commit), a_graph, || unreachable!());
    registry.set_head(name("B"), b_commit);

    // Cascade to give B its own nested child B:1.
    let moves = gantz_edit::resync::fork_nested(&mut registry, ts, &name("A"), &name("B"));
    assert!(
        moves.iter().any(|m| m.name == name("B:1")),
        "B:1 should be created: {moves:?}"
    );
    assert!(
        moves.iter().any(|m| m.name == name("B")),
        "B's root should be rewritten: {moves:?}"
    );

    // B references its own child B:1's graph. A:1 is untouched.
    let b1: gantz_ca::ContentAddr = registry.named_commit(&name("B:1")).unwrap().graph.into();
    let b_new = registry.head(&name("B")).unwrap();
    let reified = reify_all(&registry);
    let b_graph = reified.get(&registry.commits()[&b_new].graph).unwrap();
    let refs_b1 = b_graph.node_weights().any(|n| {
        as_named_ref(n)
            .map(|nr| nr.name() == &name("B:1") && nr.content_addr() == b1)
            .unwrap_or(false)
    });
    assert!(refs_b1, "the fork's root must reference its own child B:1");
    assert!(
        registry.head(&name("A:1")).is_some(),
        "the original child A:1 must remain"
    );
}

/// Copying a node that references a nested graph and pasting it must keep
/// the reference. The reference pins the nested graph's address. The
/// clipboard payload carries it along with the naming head, so the pasted
/// `NamedRef` must still resolve.
#[test]
fn clipboard_round_trips_nested_ref() {
    use gantz_core::node::{Identity, Ref};
    use gantz_edit::NamedRef;
    use gantz_edit::export;
    use std::collections::HashSet;
    use std::time::Duration;

    let mut registry = DataReg::default();

    // Nested graph A:1, committed twice so its head commit has a parent.
    // The format does not preserve the parent chain.
    let v1 = data_graph([erased(&Identity)]);
    commit_to_name(&mut registry, Duration::from_secs(1), v1, &name("A:1"));
    let v2 = data_graph([erased(&Identity), erased(&Identity)]);
    let (_, v2_addr) = commit_to_name(&mut registry, Duration::from_secs(2), v2, &name("A:1"));

    // A data graph holding a synced NamedRef to A:1's head graph.
    let mut graph = gantz_ca::DataGraph::default();
    let named = NamedRef::with_sync(name("A:1"), Ref::new(v2_addr.into()));
    let nref = graph.add_node(gantz_core::data::erase_node_typed(&named).expect("erase"));
    let selected: HashSet<_> = [nref].into_iter().collect();

    // Copy, then clipboard text, then paste.
    let copied = export::copy(
        &registry,
        &graph,
        &selected,
        &gantz_edit::Layout::default(),
        &[],
    );
    let text =
        export::copied_to_string(&copied, crate::node::codec().data()).expect("copied to text");
    let back: export::Copied =
        export::copied_from_str(&text, crate::node::codec().data()).expect("copied from text");

    assert_eq!(back.graph.node_count(), 1, "the nested-ref node must paste");
    let kept = back.graph.node_weights().any(|n| {
        gantz_core::data::reify_node_concrete::<NamedRef>(n)
            .map(|nr| nr.name() == &name("A:1"))
            .unwrap_or(false)
    });
    assert!(kept, "the pasted node must still be a NamedRef to A:1");
}

/// Renaming a nested graph to a root name promotes it. Every reference in
/// the parent is repointed to the new name, and the orphaned nested name
/// is dropped. There may be several instances, each with its own state.
#[test]
fn promote_nested_repoints_all_parent_instances() {
    use gantz_core::node::{Identity, Ref};
    use gantz_edit::NamedRef;
    use std::time::Duration;

    let ts = Duration::from_secs(0);
    let mut registry = DataReg::default();

    // Nested child "A:1".
    let child = data_graph([erased(&Identity)]);
    let (a1, child_addr) = commit_to_name(&mut registry, ts, child, &name("A:1"));

    // Parent A with three instances of the nested graph.
    let named = NamedRef::with_sync(name("A:1"), Ref::new(child_addr.into()));
    let parent = data_graph(std::iter::repeat_n(erased(&named), 3));
    commit_to_name(&mut registry, ts, parent, &name("A"));

    // Simulate renaming A:1 to B. Make a root B copy of A:1's graph, as
    // the fork does, then promote.
    let a1_graph = registry.commits()[&a1].graph;
    let b = registry.commit_graph(ts, Some(a1), a1_graph, || unreachable!());
    registry.set_head(name("B"), b);
    let moves = gantz_edit::resync::promote_nested(&mut registry, ts, &name("A:1"), &name("B"));

    assert!(
        moves.iter().any(|m| m.name == name("A")),
        "parent A must recommit"
    );
    assert!(
        registry.head(&name("A:1")).is_none(),
        "the orphaned nested name must be dropped"
    );

    // All three parent references now point at "B".
    let a_commit = registry.head(&name("A")).unwrap();
    let reified = reify_all(&registry);
    let a_graph = reified.get(&registry.commits()[&a_commit].graph).unwrap();
    let to_b = a_graph
        .node_weights()
        .filter(|n| {
            as_named_ref(n)
                .map(|nr| nr.name() == &name("B"))
                .unwrap_or(false)
        })
        .count();
    assert_eq!(to_b, 3, "all instances must be repointed to B");
}

/// Every named graph shipped in `base.gantz` must compile to a valid Steel
/// module with `emit_all_node_fns` and IR validation on. That includes all
/// primitives, the `demo.` graphs and the unconnected `demo.all` catalog.
/// `emit_all_node_fns` is the app's toggle to inspect every node's code.
/// It emits each node's all-connected variant, which exercises the
/// `demo.all` catalog's otherwise-unconnected `ref` nodes.
///
/// `cli::tests::check_passes_on_base_sources` compiles every base graph
/// under the default config.
#[test]
fn base_graphs_all_compile() {
    let base: DataReg =
        gantz_edit::export::parse_export(gantz_base::BYTES, crate::node::codec().data())
            .expect("parse base");
    let reified = reify_all(&base);
    let builtins = builtins_with_instances(&crate::conf());
    let codec = crate::node::codec();
    let reg_env = env(&base, &reified, &builtins, &codec);
    let get_node = |ca: &gantz_ca::ContentAddr| reg_env.node(ca);
    let config = gantz_core::compile::Config {
        validate_ir: true,
        emit_all_node_fns: true,
    };

    assert!(
        base.heads().next().is_some(),
        "base.gantz registered no named graphs",
    );
    for (name, _) in base.heads() {
        let head = gantz_ca::Head::Branch(name.clone());
        let graph = head_graph(&reified, &base, &head)
            .unwrap_or_else(|| panic!("`{name}` has no head graph"));
        let entrypoints = gantz_core::compile::push_pull_entrypoints(&get_node, graph);
        gantz_core::vm::init_with_modules(
            &get_node,
            graph,
            &entrypoints,
            &config,
            &crate::node::steel_modules(),
        )
        .unwrap_or_else(|e| {
            panic!(
                "base graph `{name}` failed to compile:\n{}",
                gantz_core::vm::error_chain(&e),
            )
        });
    }
}

/// The full app pipeline for `#:require`. A `.gantz` snippet declaring a
/// steel module dep on an expr parses through the app codec, compiles via
/// `vm::init`, emits the `(require ...)` and evaluates the module's
/// bindings. `vm::init` registers `gantz/option`.
#[test]
fn expr_require_sugar_compiles_and_evaluates() {
    use std::time::Duration;

    let text = "\
(graph opt-demo
  (b bang)
  (u (expr (begin $push (unwrap-or (None) 42)) #:require \"gantz/option\"))
  (c (expr (assert! (equal? $x 42))))
  (-> b u)
  (-> u c))";
    let registry: DataReg =
        gantz_edit::format::from_str(text, Duration::from_secs(0), crate::node::codec().data())
            .expect("from_str");
    let reified = reify_all(&registry);
    let builtins = builtins_with_instances(&crate::conf());
    let codec = crate::node::codec();
    let reg_env = env(&registry, &reified, &builtins, &codec);
    let get_node = |ca: &gantz_ca::ContentAddr| reg_env.node(ca);

    let head = gantz_ca::Head::Branch(name("opt-demo"));
    let graph = head_graph(&reified, &registry, &head).expect("head graph");
    let entrypoints = gantz_core::compile::push_pull_entrypoints(&get_node, graph);
    assert_eq!(entrypoints.len(), 1, "the bang provides one entrypoint");

    let (mut vm, compiled) =
        gantz_core::vm::init(&get_node, graph, &entrypoints, &Default::default()).expect("init");
    assert!(
        compiled.src.starts_with("(require"),
        "the declared module leads the emitted module:\n{}",
        compiled.src,
    );
    let fn_name = gantz_core::compile::entry_fn_name(&entrypoints[0].id());
    vm.call_function_by_name_with_args(&fn_name, vec![])
        .expect("the required binding evaluates");
}

/// Every `ref` in `base.gantz` is auto-syncing, so the demos track the
/// latest primitive commits. Verified through a load and re-serialize
/// round-trip, the `update-base` export path. A loaded `NamedRef` whose
/// `sync` was set re-emits `#:sync`, so the re-serialized text carries
/// one `#:sync` per `ref`.
#[test]
fn base_refs_are_synced() {
    let base: DataReg =
        gantz_edit::export::parse_export(gantz_base::BYTES, crate::node::codec().data())
            .expect("parse base");
    let text =
        gantz_edit::format::to_string(&base, crate::node::codec().data()).expect("to_string");
    let refs = text.matches("(ref ").count() + text.matches("(fn-ref ").count();
    let synced = text.matches("#:sync").count();
    assert!(refs > 0, "expected base to contain refs");
    assert_eq!(
        refs, synced,
        "every base ref must auto-sync (#:sync); got {synced}/{refs}\n--- text ---\n{text}",
    );
}

/// A `NamedRef`'s `sync` flag is part of its content address. This lets
/// `base_refs_are_synced` hold in practice. Toggling `sync` in the
/// inspector must change the node's address, so the edit rides the normal
/// commit and export pipeline rather than being dropped by the registry's
/// content-addressed dedup. Guards against adding `#[serde(skip)]` to
/// `NamedRef::sync`.
#[test]
fn named_ref_sync_affects_content_addr() {
    use gantz_edit::NamedRef;
    let ca = gantz_ca::ContentAddr::from([0u8; 32]);
    let ref_ = gantz_core::node::Ref::new(ca);
    let off = NamedRef::new(name("x"), ref_.clone());
    let on = NamedRef::with_sync(name("x"), ref_);
    assert_ne!(
        erased_addr(&off),
        erased_addr(&on),
        "toggling `sync` must change the content address, otherwise the \
             toggle can't trigger a commit and won't persist",
    );
}

/// A node's erased content address.
fn erased_addr(named: &gantz_edit::NamedRef) -> gantz_ca::ContentAddr {
    gantz_core::data::erase_node_typed(named)
        .unwrap()
        .content_addr()
}

/// The ext-free `NamedRef` erased address must never change. It is the
/// address every existing graph's references already hash to.
#[test]
fn named_ref_ext_free_content_addr_is_pinned() {
    use gantz_edit::NamedRef;
    let ca = gantz_ca::ContentAddr::from([0u8; 32]);
    let named = NamedRef::new(name("mul"), gantz_core::node::Ref::new(ca));
    assert_eq!(
        erased_addr(&named).to_string(),
        "207f946ce3dfee38b4da6616a775f7b575e4f850b4ee945c8c4d061737314cc0",
        "ext-free NamedRef CA changed - this breaks every existing graph address",
    );
}

/// Ref ext data participates in the `NamedRef` address and survives every
/// repointing operation. Those are rename cascades, resync and node
/// forking. Forking still resets `sync` by design.
#[test]
fn named_ref_ext_survives_repointing_and_fork() {
    use gantz_edit::NamedRef;

    let ext = TestExt { inline: true };
    let key = "test.ext";

    let ca = gantz_ca::ContentAddr::from([0u8; 32]);
    let mut named = NamedRef::new(name("mul"), gantz_core::node::Ref::new(ca));
    let plain_ca = erased_addr(&named);
    named.set_ext(key, &ext).unwrap();
    assert_ne!(erased_addr(&named), plain_ca);

    // A rename cascade repoints. Ext rides.
    named.rename(name("mul2"), gantz_ca::ContentAddr::from([1u8; 32]));
    assert_eq!(named.ext_as::<TestExt>(key), Some(TestExt { inline: true }));

    // Resync repoints. Ext rides.
    let mut synced = NamedRef::with_sync(name("mul"), gantz_core::node::Ref::new(ca));
    synced.set_ext(key, &ext).unwrap();
    let latest = gantz_ca::ContentAddr::from([2u8; 32]);
    assert!(synced.resync(|_| Some(latest)));
    assert_eq!(synced.content_addr(), latest);
    assert_eq!(
        synced.ext_as::<TestExt>(key),
        Some(TestExt { inline: true })
    );

    // Forking via branch_node replaces the node but carries ext over.
    let mut registry = DataReg::default();
    let now = std::time::Duration::from_secs(1);
    let child = gantz_ca::DataGraph::default();
    let (_, child_addr) = commit_to_name(&mut registry, now, child, &name("child"));

    // The working graph is data, so the ext-carrying `NamedRef` erases in.
    let mut graph = gantz_ca::DataGraph::default();
    let mut named =
        NamedRef::with_sync(name("child"), gantz_core::node::Ref::new(child_addr.into()));
    named.set_ext(key, &ext).unwrap();
    let ix = graph.add_node(gantz_core::data::erase_node_typed(&named).unwrap());

    gantz_egui::ops::branch_node(
        &mut registry,
        now,
        &mut graph,
        "fork".to_string(),
        child_addr.into(),
        &[ix.index()],
    );
    let forked: NamedRef = gantz_core::data::reify_node_concrete(&graph[ix]).expect("named ref");
    assert_eq!(forked.name(), &name("fork"));
    assert_eq!(
        forked.ext_as::<TestExt>(key),
        Some(TestExt { inline: true }),
        "fork must carry ext over - the forked content is identical",
    );
    // Whole-node identity. The name, the sync reset and the ext all land
    // as an ext-carrying `NamedRef::new` of the fork's graph. A fork pins.
    assert!(registry.head(&name("fork")).is_some(), "fork name");
    let mut expected = NamedRef::new(name("fork"), gantz_core::node::Ref::new(child_addr.into()));
    expected.set_ext(key, &ext).unwrap();
    assert_eq!(
        graph[ix],
        gantz_core::data::erase_node_typed(&expected).unwrap(),
    );
}

/// An ext-carrying reference round-trips through the `.gantz` text format.
/// The `#:ext` tail survives, and so does the graph's commit address. Ext
/// is CA-relevant, so a lossy round-trip would heal to a different
/// address.
#[test]
fn ext_text_roundtrip_preserves_addr_and_ext() {
    use std::time::Duration;

    let now = Duration::from_secs(1_000_000);
    let text1 = "\
(graph mul
  (m (expr (* $l $r)))
  (l inlet) (r inlet) (out outlet)
  (-> l (m 0)) (-> r (m 1)) (-> m out))

(graph use-mul
  (a inlet) (b inlet) (out outlet)
  (mref (ref mul #:ext ((\"test.ext\" ((inline #t))))))
  (-> a (mref 0)) (-> b (mref 1)) (-> mref out))";

    let export1: DataReg =
        gantz_edit::format::from_str(text1, now, crate::node::codec().data()).expect("from_str 1");
    let text2 =
        gantz_edit::format::to_string(&export1, crate::node::codec().data()).expect("to_string");
    assert!(text2.contains("#:ext"), "ext tail must survive\n{text2}");
    let export2: DataReg =
        gantz_edit::format::from_str(&text2, Duration::from_secs(7), crate::node::codec().data())
            .expect("from_str 2");

    for (name, head1) in export1.heads() {
        let head2 = export2.head(name).expect("name present");
        assert_eq!(
            head1, head2,
            "commit addr for `{name}` (ext is CA-relevant)\n--- text2 ---\n{text2}"
        );
    }

    // The ext data itself survives on the re-parsed node.
    let head = export2.head(&name("use-mul")).expect("use-mul");
    let reified = reify_all(&export2);
    let g = reified.get(&export2.commits()[&head].graph).expect("graph");
    let named = g
        .node_indices()
        .find_map(|ix| as_named_ref(&g[ix]))
        .expect("a named ref in use-mul");
    assert_eq!(
        named.ext_as::<TestExt>("test.ext"),
        Some(TestExt { inline: true })
    );
}

/// Every base-primitive socket carries a hover doc with a type and a
/// description. Those docs resolve through a `ref` to the referenced
/// graph's inlet and outlet markers. This is the path the GUI uses for a
/// `NamedRef`'s socket tooltip.
#[test]
fn base_socket_docs() {
    use gantz_egui::SocketKind;
    let base: DataReg =
        gantz_edit::export::parse_export(gantz_base::BYTES, crate::node::codec().data())
            .expect("parse base");

    // No primitive socket serializes as a bare `inlet` or `outlet`.
    let text =
        gantz_edit::format::to_string(&base, crate::node::codec().data()).expect("to_string");
    let bare = text.matches(" inlet)").count() + text.matches(" outlet)").count();
    assert_eq!(
        bare, 0,
        "every base socket must be documented\n--- text ---\n{text}"
    );

    // A `ref add` exposes `add`'s socket docs.
    let builtins = builtins_with_instances(&crate::conf());
    let reified = reify_all(&base);
    let codec = crate::node::codec();
    let reg_env = env(&base, &reified, &builtins, &codec);
    let add: gantz_ca::ContentAddr = gantz_egui::reg::head_graph_addr(&base, &name("add"))
        .expect("add")
        .into();
    let doc = |kind, ix| reg_env.socket_doc(&add, kind, ix);

    let l = doc(SocketKind::Input, 0).expect("add input 0 doc");
    assert_eq!(
        (l.ty.as_ref(), l.description.as_deref()),
        ("number", Some("left operand"))
    );
    let out = doc(SocketKind::Output, 0).expect("add output doc");
    assert_eq!(
        (out.ty.as_ref(), out.description.as_deref()),
        ("number", Some("sum"))
    );
}

/// End-to-end check of every bang-driven `demo.` graph. Firing its first
/// `bang` must evaluate all ops with default inputs without a runtime
/// error or panic. The bang feeds every interactive input, so all of an
/// op's inputs are active in one push. This guards the single-input-active
/// failure. Demos driven only by a `gui` pull, e.g. `demo.gui-compose`,
/// are covered by `base_gui_markers_decode_clean`.
///
/// It also guards two integer-op gotchas. `number` outputs floats, so
/// `list-ref` and `mod` coerce via `(exact (round ...))`. `mod` must stay
/// total. Steel's `modulo` aborts the process on a zero divisor. `mod`
/// avoids that by returning the dividend, so firing `demo.arithmetic`
/// with its default `0` inputs must not crash.
#[test]
fn demos_evaluate() {
    use gantz_core::compile::{EvalKind, entry_fn_name, push_pull_entrypoints};

    let base: DataReg =
        gantz_edit::export::parse_export(gantz_base::BYTES, crate::node::codec().data())
            .expect("parse base");
    let reified = reify_all(&base);
    let builtins = builtins_with_instances(&crate::conf());
    let codec = crate::node::codec();
    let reg_env = env(&base, &reified, &builtins, &codec);
    let get_node = |ca: &gantz_ca::ContentAddr| reg_env.node(ca);
    let config = gantz_core::compile::Config::default();

    let demos = [
        "demo.arithmetic",
        "demo.comparison",
        "demo.gui",
        "demo.logic",
        "demo.list",
        "demo.list-fn",
        "demo.predicate",
    ];
    for demo in demos {
        let head = gantz_ca::Head::Branch(name(demo));
        let graph = head_graph(&reified, &base, &head).unwrap_or_else(|| panic!("{demo} graph"));

        // The first `bang` node drives every pipeline in the demo.
        let go = graph
            .node_indices()
            .find(|&ix| {
                (&*graph[ix] as &dyn std::any::Any)
                    .downcast_ref::<gantz_egui::node::Bang>()
                    .is_some()
            })
            .map(|ix| ix.index())
            .unwrap_or_else(|| panic!("{demo} has a bang"));

        let eps = push_pull_entrypoints(&get_node, graph);
        let (mut vm, _compiled) = gantz_core::vm::init_with_modules(
            &get_node,
            graph,
            &eps,
            &config,
            &crate::node::steel_modules(),
        )
        .unwrap_or_else(|e| panic!("init {demo}: {}", gantz_core::vm::error_chain(&e)));

        let go_ep = eps
            .iter()
            .find(|ep| {
                ep.0.iter()
                    .any(|s| s.kind == EvalKind::Push && s.path == [go])
            })
            .unwrap_or_else(|| panic!("{demo} bang entrypoint"));
        vm.call_function_by_name_with_args(&entry_fn_name(&go_ep.id()), vec![])
            .unwrap_or_else(|e| panic!("firing {demo} bang errored: {e}"));
    }
}

/// The `gantz/list` base nodes give the expected results through `ref`s.
/// Counts and bounds are floats, as a `number` node emits them. The
/// function inputs are both `fn-ref` lambdas over base graphs and `expr`
/// lambdas. `fold` over `sub` pins the `(f acc item)` argument order.
/// Each `assert!` expr checks one output, so a wrong result errors the
/// push.
#[test]
fn base_list_nodes_evaluate() {
    use std::time::Duration;

    const TEST_GRAPH: &str = "
(graph list-nodes-test
  (b bang)
  (start (expr 2.0))
  (end (expr 5.0))
  (n (expr 1.0))
  (rng (ref range))
  (tk (ref take))
  (dr (ref drop))
  (lst (ref last))
  (zp (ref zip))
  (cc (ref concat))
  (rng-ok (expr (assert! (equal? $x '(2 3 4)))))
  (tk-ok (expr (assert! (equal? $x '(2)))))
  (dr-ok (expr (assert! (equal? $x '(3 4)))))
  (lst-ok (expr (assert! (equal? $x 4))))
  (zp-ok (expr (assert! (equal? $x '((2 2) (3 3) (4 4))))))
  (cc-ok (expr (assert! (equal? $x '(2 3 4 2)))))
  (xs (expr (list 3 1 2)))
  (fneg (fn-ref neg))
  (fsub (fn-ref sub))
  (flt (fn-ref lt))
  (odd (expr (lambda (v) (odd? v))))
  (dup (expr (lambda (v) (list v v))))
  (zero (expr 0))
  (mp (ref map))
  (fl (ref filter))
  (fd (ref fold))
  (fm (ref flat-map))
  (an (ref any))
  (al (ref all))
  (fi (ref find))
  (st (ref sort))
  (mp-ok (expr (assert! (equal? $x '(-3 -1 -2)))))
  (fl-ok (expr (assert! (equal? $x '(3 1)))))
  (fd-ok (expr (assert! (equal? $x -6))))
  (fm-ok (expr (assert! (equal? $x '(3 3 1 1 2 2)))))
  (an-ok (expr (assert! (equal? $x #t))))
  (al-ok (expr (assert! (equal? $x #f))))
  (fi-ok (expr (assert! (equal? $x 3))))
  (st-ok (expr (assert! (equal? $x '(1 2 3)))))
  (-> b start) (-> b end) (-> b n)
  (-> b xs) (-> b fneg) (-> b fsub) (-> b flt) (-> b odd) (-> b dup) (-> b zero)
  (-> fneg mp) (-> xs (mp 1)) (-> mp mp-ok)
  (-> odd fl) (-> xs (fl 1)) (-> fl fl-ok)
  (-> fsub fd) (-> zero (fd 1)) (-> xs (fd 2)) (-> fd fd-ok)
  (-> dup fm) (-> xs (fm 1)) (-> fm fm-ok)
  (-> odd an) (-> xs (an 1)) (-> an an-ok)
  (-> odd al) (-> xs (al 1)) (-> al al-ok)
  (-> odd fi) (-> xs (fi 1)) (-> fi fi-ok)
  (-> flt st) (-> xs (st 1)) (-> st st-ok)
  (-> start rng) (-> end (rng 1)) (-> rng rng-ok)
  (-> rng tk) (-> n (tk 1)) (-> tk tk-ok)
  (-> rng dr) (-> n (dr 1)) (-> dr dr-ok)
  (-> rng lst) (-> lst lst-ok)
  (-> rng zp) (-> rng (zp 1)) (-> zp zp-ok)
  (-> rng cc) (-> tk cc) (-> cc cc-ok))";

    let base = std::str::from_utf8(gantz_base::BYTES).expect("utf8");
    let text = format!("{base}\n{TEST_GRAPH}");
    let registry: DataReg =
        gantz_edit::format::from_str(&text, Duration::from_secs(0), crate::node::codec().data())
            .expect("from_str");
    let reified = reify_all(&registry);
    let builtins = builtins_with_instances(&crate::conf());
    let codec = crate::node::codec();
    let reg_env = env(&registry, &reified, &builtins, &codec);
    let get_node = |ca: &gantz_ca::ContentAddr| reg_env.node(ca);

    let head = gantz_ca::Head::Branch(name("list-nodes-test"));
    let graph = head_graph(&reified, &registry, &head).expect("head graph");
    let eps = gantz_core::compile::push_pull_entrypoints(&get_node, graph);
    let (mut vm, _compiled) = gantz_core::vm::init_with_modules(
        &get_node,
        graph,
        &eps,
        &Default::default(),
        &crate::node::steel_modules(),
    )
    .unwrap_or_else(|e| panic!("init: {}", gantz_core::vm::error_chain(&e)));
    let bang = graph
        .node_indices()
        .find(|&ix| {
            (&*graph[ix] as &dyn std::any::Any)
                .downcast_ref::<gantz_egui::node::Bang>()
                .is_some()
        })
        .expect("a bang");
    fire_push(&mut vm, &eps, bang.index());
}

/// The base `hold` node keeps the value from its right inlet and outputs it
/// only when its left inlet fires. It outputs nothing while it is empty. It
/// keeps `'()` like any other value. A value and a bang in one eval output
/// that value.
#[test]
fn base_hold_node_evaluates() {
    use std::time::Duration;

    const TEST_GRAPH: &str = "
(graph hold-test
  (hot bang)
  (cold bang)
  (both bang)
  (count (expr (begin $b (set! state (if (number? state) (+ state 1) 1)) state)))
  (count-both (expr (begin $b (set! state (if (number? state) (+ state 1) 1)) state)))
  (unit (expr (begin $b '())))
  (h (ref hold))
  (h-unit (ref hold))
  (h-both (ref hold))
  (seen (expr (begin (set! state (cons $x (if (list? state) state '()))) state)))
  (seen-unit (expr (begin (set! state (cons $x (if (list? state) state '()))) state)))
  (seen-both (expr (begin (set! state (cons $x (if (list? state) state '()))) state)))
  (-> cold count) (-> count (h 1)) (-> hot h) (-> h seen)
  (-> cold unit) (-> unit (h-unit 1)) (-> hot h-unit) (-> h-unit seen-unit)
  (-> both count-both) (-> count-both (h-both 1)) (-> both h-both) (-> h-both seen-both))";
    const HOT: usize = 0;
    const COLD: usize = 1;
    const BOTH: usize = 2;
    const SEEN: usize = 9;
    const SEEN_UNIT: usize = 10;
    const SEEN_BOTH: usize = 11;

    let base = std::str::from_utf8(gantz_base::BYTES).expect("utf8");
    let text = format!("{base}\n{TEST_GRAPH}");
    let registry: DataReg =
        gantz_edit::format::from_str(&text, Duration::from_secs(0), crate::node::codec().data())
            .expect("from_str");
    let reified = reify_all(&registry);
    let builtins = builtins_with_instances(&crate::conf());
    let codec = crate::node::codec();
    let reg_env = env(&registry, &reified, &builtins, &codec);
    let get_node = |ca: &gantz_ca::ContentAddr| reg_env.node(ca);

    let head = gantz_ca::Head::Branch(name("hold-test"));
    let graph = head_graph(&reified, &registry, &head).expect("head graph");
    let eps = gantz_core::compile::push_pull_entrypoints(&get_node, graph);
    let (mut vm, _compiled) = gantz_core::vm::init_with_modules(
        &get_node,
        graph,
        &eps,
        &Default::default(),
        &crate::node::steel_modules(),
    )
    .unwrap_or_else(|e| panic!("init: {}", gantz_core::vm::error_chain(&e)));
    let seen = |vm: &gantz_core::steel::steel_vm::engine::Engine, ix: usize| {
        let val = gantz_core::node::state::extract_value(vm, &[ix])
            .expect("extract")
            .expect("state present");
        val.to_string()
    };

    fire_push(&mut vm, &eps, HOT);
    assert_eq!(seen(&vm, SEEN), "#<void>");
    assert_eq!(seen(&vm, SEEN_UNIT), "#<void>");
    for _ in 0..2 {
        fire_push(&mut vm, &eps, COLD);
        fire_push(&mut vm, &eps, HOT);
    }
    fire_push(&mut vm, &eps, BOTH);
    assert_eq!(seen(&vm, SEEN), "(2 1)");
    assert_eq!(seen(&vm, SEEN_UNIT), "(() ())");
    assert_eq!(seen(&vm, SEEN_BOTH), "(1)");
}

/// The `pat.join`, `pat.mergewith` and `pat.timecat` base nodes give the expected
/// patterns through `ref`s. `pat.mergewith` takes an `fn-ref` over the base
/// `add` graph. `pat.timecat` takes float weights, as `number` nodes emit
/// them, and several connections per inlet. Each `assert!` expr checks
/// one output, so a wrong result errors the push.
#[test]
fn base_pattern_combinator_nodes_evaluate() {
    const TEST_GRAPH: &str = r#"
(graph pattern-nodes-test
  (b bang)
  (inner (expr (pat/pure (pat/fast 2 (pat/pure 'x))) #:require "gantz/pattern"))
  (jn (ref pat.join))
  (jn-ok (expr (assert! (equal? (list/map pat/event-value (pat/query $p (pat/span 0 1))) '(x x))) #:require "gantz/list" #:require "gantz/pattern"))
  (fadd (fn-ref add))
  (ones (expr (pat/fast 2 (pat/pure 1)) #:require "gantz/pattern"))
  (tens (expr (pat/pure 10) #:require "gantz/pattern"))
  (mw (ref pat.mergewith))
  (mw-ok (expr (assert! (equal? (list/map pat/event-value (pat/query $p (pat/span 0 1))) '(11 11))) #:require "gantz/list" #:require "gantz/pattern"))
  (w1 (expr 1.0))
  (w2 (expr 2.0))
  (pa (expr (pat/pure 'a) #:require "gantz/pattern"))
  (pb (expr (pat/pure 'b) #:require "gantz/pattern"))
  (tc (ref pat.timecat))
  (tc-vals-ok (expr (assert! (equal? (list/map pat/event-value (pat/query $p (pat/span 0 1))) '(a b))) #:require "gantz/list" #:require "gantz/pattern"))
  (tc-span-ok (expr (assert! (= (cdr (pat/event-whole (car (pat/query $p (pat/span 0 1))))) 1/3)) #:require "gantz/pattern"))
  (-> b inner) (-> b fadd) (-> b ones) (-> b tens)
  (-> b w1) (-> b w2) (-> b pa) (-> b pb)
  (-> inner jn) (-> jn jn-ok)
  (-> fadd mw) (-> ones (mw 1)) (-> tens (mw 2)) (-> mw mw-ok)
  (-> w1 tc) (-> w2 tc) (-> pa (tc 1)) (-> pb (tc 1))
  (-> tc tc-vals-ok) (-> tc tc-span-ok))"#;

    let mut sources = gantz_cli::headless::base_sources(&crate::conf());
    sources.push(gantz_cli::headless::Source {
        label: "<test>".to_string(),
        bytes: std::borrow::Cow::Borrowed(TEST_GRAPH.as_bytes()),
    });
    let loaded = gantz_cli::headless::load_sources(
        &sources,
        &[],
        gantz_edit::base::BASE_TIMESTAMP,
        &crate::node::codec(),
    );
    for (source, parsed) in sources.iter().zip(&loaded.parsed) {
        assert!(
            parsed.is_ok(),
            "{}: {:?}",
            source.label,
            parsed.as_ref().err()
        );
    }
    let registry = loaded.registry;
    let reified = reify_all(&registry);
    let builtins = builtins_with_instances(&crate::conf());
    let codec = crate::node::codec();
    let reg_env = env(&registry, &reified, &builtins, &codec);
    let get_node = |ca: &gantz_ca::ContentAddr| reg_env.node(ca);

    let head = gantz_ca::Head::Branch(name("pattern-nodes-test"));
    let graph = head_graph(&reified, &registry, &head).expect("head graph");
    let eps = gantz_core::compile::push_pull_entrypoints(&get_node, graph);
    let (mut vm, _compiled) = gantz_core::vm::init_with_modules(
        &get_node,
        graph,
        &eps,
        &Default::default(),
        &crate::node::steel_modules(),
    )
    .unwrap_or_else(|e| panic!("init: {}", gantz_core::vm::error_chain(&e)));
    let bang = graph
        .node_indices()
        .find(|&ix| {
            (&*graph[ix] as &dyn std::any::Any)
                .downcast_ref::<gantz_egui::node::Bang>()
                .is_some()
        })
        .expect("a bang");
    fire_push(&mut vm, &eps, bang.index());
}

/// Every `gui` marker reachable from a `base.gantz` graph stores a tree
/// that decodes with no error element and no warning. Markers are
/// collected through instance hops, so an instance of a graph with a GUI
/// is checked at its nested path. The first `bang` fires before the
/// pulls, so a computed tree sees pushed inputs.
#[test]
fn base_gui_markers_decode_clean() {
    use gantz_core::compile::{EvalKind, entry_fn_name, entrypoint, push_pull_entrypoints};

    fn has_error(elem: &gantz_ui::Element) -> bool {
        matches!(elem, gantz_ui::Element::Error(_)) || elem.children().iter().any(has_error)
    }

    let base: DataReg =
        gantz_edit::export::parse_export(gantz_base::BYTES, crate::node::codec().data())
            .expect("parse base");
    let reified = reify_all(&base);
    let builtins = builtins_with_instances(&crate::conf());
    let codec = crate::node::codec();
    let reg_env = env(&base, &reified, &builtins, &codec);
    let get_node = |ca: &gantz_ca::ContentAddr| reg_env.node(ca);
    let config = gantz_core::compile::Config::default();

    let mut checked = 0;
    for (name, _) in base.heads() {
        let head = gantz_ca::Head::Branch(name.clone());
        let data_graph = base
            .head_commit(&head)
            .and_then(|commit| base.graph(&commit.graph))
            .unwrap_or_else(|| panic!("{name} has no stored graph"));
        let markers = gantz_egui::node::gui::marker_paths(&base, data_graph);
        if markers.is_empty() {
            continue;
        }
        let graph = head_graph(&reified, &base, &head).unwrap_or_else(|| panic!("{name} graph"));
        let eps = push_pull_entrypoints(&get_node, graph);
        let (mut vm, _compiled) = gantz_core::vm::init_with_modules(
            &get_node,
            graph,
            &eps,
            &config,
            &crate::node::steel_modules(),
        )
        .unwrap_or_else(|e| panic!("init {name}: {}", gantz_core::vm::error_chain(&e)));

        let go = graph.node_indices().find(|&ix| {
            (&*graph[ix] as &dyn std::any::Any)
                .downcast_ref::<gantz_egui::node::Bang>()
                .is_some()
        });
        if let Some(go) = go.map(|ix| ix.index()) {
            let go_ep = eps
                .iter()
                .find(|ep| {
                    ep.0.iter()
                        .any(|s| s.kind == EvalKind::Push && s.path == [go])
                })
                .unwrap_or_else(|| panic!("{name} bang entrypoint"));
            vm.call_function_by_name_with_args(&entry_fn_name(&go_ep.id()), vec![])
                .unwrap_or_else(|e| panic!("firing {name} bang errored: {e}"));
        }

        for (path, n_inputs) in markers {
            let n = n_inputs.min(u8::MAX as usize) as u8;
            let ep = entrypoint::pull(path.clone(), n);
            vm.call_function_by_name_with_args(&entry_fn_name(&ep.id()), vec![])
                .unwrap_or_else(|e| panic!("pulling {name} marker {path:?} errored: {e}"));
            let val = gantz_core::node::state::extract_value(&vm, &path)
                .expect("marker state")
                .unwrap_or_else(|| panic!("{name} marker {path:?} has no state"));
            let decoded = gantz_ui::codec::steel::decode(&val, &gantz_ui::Limits::default());
            assert!(
                decoded.warnings.is_empty(),
                "{name} marker {path:?} decoded with warnings: {:?}",
                decoded.warnings,
            );
            assert!(
                !has_error(&decoded.root),
                "{name} marker {path:?} decoded with an error element: {:?}",
                decoded.root,
            );
            // The node-built demo tree pins the element base nodes'
            // output. Both markers of `demo.gui` receive the same tree.
            if name.to_string() == "demo.gui" {
                let flat = gantz_ui::sexpr::flat(&gantz_ui::encode(&decoded.root));
                assert_eq!(
                    flat,
                    "(col (row (dialer (@ (bind (1)) (label \"a\"))) \
                         (dialer (@ (bind (2)) (label \"b\")))) \
                         (button (@ (bind (0)) (label \"add\"))) \
                         (row (label \"a + b =\") (value (@ (bind (4))))))",
                );
            }
            checked += 1;
        }
    }
    assert!(checked > 0, "base.gantz declares no gui markers");
}

/// The load pass over demo.pat.plot leaves every pplot holding plot data with
/// events or signal samples, so each value kind reaches its plot.
#[test]
fn demo_pplot_plots_every_source() {
    use gantz_core::compile::entry_fn_name;
    use gantz_core::steel::SteelVal;

    let merged = load_base().registry;
    let reified = reify_all(&merged);
    let builtins = builtins_with_instances(&crate::conf());
    let codec = crate::node::codec();
    let reg_env = env(&merged, &reified, &builtins, &codec);
    let get_node = |ca: &gantz_ca::ContentAddr| reg_env.node(ca);
    let head = gantz_ca::Head::Branch(name("demo.pat.plot"));
    let graph = head_graph(&reified, &merged, &head).expect("demo.pat.plot graph");

    let eps = bevy_gantz_egui::entrypoints(&get_node, graph);
    let (mut vm, _c) = gantz_core::vm::init_with_modules(
        &get_node,
        graph,
        &eps,
        &gantz_core::compile::Config::default(),
        &crate::node::steel_modules(),
    )
    .unwrap_or_else(|e| panic!("init: {}", gantz_core::vm::error_chain(&e)));

    // Each source has its own `load!`. The load pass fires them all at once.
    let load = bevy_gantz_egui::node::load_bang::entrypoint(&get_node, graph)
        .expect("demo.pat.plot has no load!");
    vm.call_function_by_name_with_args(&entry_fn_name(&load.id()), vec![])
        .unwrap_or_else(|e| panic!("load pass errored: {e}"));

    let plots: Vec<_> = graph
        .node_indices()
        .filter(|&ix| {
            let node = &*graph[ix] as &dyn gantz_core::Node as &dyn std::any::Any;
            node.downcast_ref::<gantz_egui::node::DefNode>()
                .and_then(|n| n.node::<gantz_pattern::Pplot>())
                .is_some()
        })
        .collect();
    assert!(!plots.is_empty(), "demo.pat.plot has no pplot");
    for ix in plots {
        let state = gantz_core::node::state::extract_value(&vm, &[ix.index()])
            .unwrap()
            .unwrap_or_else(|| panic!("pplot {} has no state", ix.index()));
        let SteelVal::HashMapV(map) = state else {
            panic!("pplot {} state is not figures", ix.index());
        };
        let figures = map.get(&SteelVal::SymbolV("figures".into()));
        let Some(SteelVal::ListV(panels)) = figures else {
            panic!("pplot {} has no figures", ix.index());
        };
        // A panel is `(panel (@ ...) figure ...)`.
        let plotted = panels
            .iter()
            .any(|p| matches!(p, SteelVal::ListV(items) if items.len() > 2));
        assert!(plotted, "pplot {} plotted nothing", ix.index());
    }
}

/// The state of each demo after its load pass survives a snapshot and a
/// restore into a fresh VM, through the stored form of the section. A node
/// with no data form for its state is not in the snapshot, and starts from its
/// initial state.
#[test]
fn demo_state_round_trips_through_a_snapshot() {
    use gantz_core::compile::entry_fn_name;
    use gantz_core::node::state;

    let merged = load_base().registry;
    let reified = reify_all(&merged);
    let builtins = builtins_with_instances(&crate::conf());
    let codec = crate::node::codec();
    let reg_env = env(&merged, &reified, &builtins, &codec);
    let get_node = |ca: &gantz_ca::ContentAddr| reg_env.node(ca);

    let names: Vec<_> = merged.heads().map(|(name, _)| name.clone()).collect();
    let demos = names.iter().filter(|n| n.to_string().starts_with("demo."));
    let mut with_state = 0;
    for name in demos {
        let head = gantz_ca::Head::Branch(name.clone());
        let graph = head_graph(&reified, &merged, &head).expect("demo graph");
        let eps = bevy_gantz_egui::entrypoints(&get_node, graph);
        let init = || {
            gantz_core::vm::init_with_modules(
                &get_node,
                graph,
                &eps,
                &gantz_core::compile::Config::default(),
                &crate::node::steel_modules(),
            )
            .unwrap_or_else(|e| panic!("init: {}", gantz_core::vm::error_chain(&e)))
            .0
        };
        let mut vm = init();
        if let Some(load) = bevy_gantz_egui::node::load_bang::entrypoint(&get_node, graph) {
            vm.call_function_by_name_with_args(&entry_fn_name(&load.id()), vec![])
                .unwrap_or_else(|e| panic!("{name}: load pass errored: {e}"));
        }
        let nodes = state::snapshot(&vm);
        if nodes.is_empty() {
            continue;
        }
        with_state += 1;
        let datum = gantz_ca::datum::to_datum(&nodes).expect("encode");
        let stored: state::Snapshot = gantz_ca::datum::from_datum(datum).expect("decode");
        assert_eq!(stored, nodes, "{name}: the stored form");
        let mut fresh = init();
        state::restore(&mut fresh, &stored).unwrap();
        let restored = state::snapshot(&fresh);
        for node in &nodes {
            assert!(restored.contains(node), "{name}: state at {:?}", node.0);
        }
    }
    assert!(with_state > 0, "a demo has state");
}

/// Tick the named pattern demo at 60 Hz, returning the `(seconds, freq)`
/// pairs that its `~sinosc` queued, oldest first.
///
/// `dial_every` interleaves the push entrypoint of the demo's number. That
/// push's cone reaches the pattern nodes without their pattern inputs, and
/// no eval may error for it.
fn play_pattern_demo(demo: &str, ticks: usize, dial_every: Option<usize>) -> Vec<(f64, f64)> {
    play_pattern_session(demo, "freq", None, ticks, dial_every).0
}

/// [`play_pattern_demo`] as one session, with eval time from zero, that reads
/// the queue of `param`. The session starts from `restored` when given and
/// also returns its final node state, with the queued pairs drained.
fn play_pattern_session(
    demo: &str,
    param: &str,
    restored: Option<&gantz_core::node::state::Snapshot>,
    ticks: usize,
    dial_every: Option<usize>,
) -> (Vec<(f64, f64)>, gantz_core::node::state::Snapshot) {
    watch_pattern_session(demo, param, restored, ticks, dial_every, |_| ())
}

/// [`play_pattern_session`] that shows the node state to `watch` after each
/// tick.
fn watch_pattern_session(
    demo: &str,
    param: &str,
    restored: Option<&gantz_core::node::state::Snapshot>,
    ticks: usize,
    dial_every: Option<usize>,
    mut watch: impl FnMut(&gantz_core::node::state::Snapshot),
) -> (Vec<(f64, f64)>, gantz_core::node::state::Snapshot) {
    use gantz_core::compile::{EvalKind, entry_fn_name, push_pull_entrypoints};
    use gantz_core::node::state;

    let merged = load_base().registry;
    let reified = reify_all(&merged);
    let builtins = builtins_with_instances(&crate::conf());
    let codec = crate::node::codec();
    let reg_env = env(&merged, &reified, &builtins, &codec);
    let get_node = |ca: &gantz_ca::ContentAddr| reg_env.node(ca);
    let config = gantz_core::compile::Config::default();
    let head = gantz_ca::Head::Branch(name(demo));
    let graph = head_graph(&reified, &merged, &head).expect("demo graph");

    let eps = push_pull_entrypoints(&get_node, graph);

    let (mut vm, _c) = gantz_core::vm::init_with_modules(
        &get_node,
        graph,
        &eps,
        &config,
        &crate::node::steel_modules(),
    )
    .unwrap_or_else(|e| panic!("init: {}", gantz_core::vm::error_chain(&e)));
    if let Some(nodes) = restored {
        state::restore(&mut vm, nodes).expect("restore the snapshot");
    }

    let push_fn = |ix: usize| {
        eps.iter()
            .find(|ep| {
                ep.0.iter()
                    .any(|s| s.kind == EvalKind::Push && s.path == [ix])
            })
            .map(|ep| entry_fn_name(&ep.id()))
    };
    let tick_ix = graph
        .node_indices()
        .find(|&ix| {
            (&*graph[ix] as &dyn std::any::Any)
                .downcast_ref::<bevy_gantz_egui::node::tick_bang::TickBang>()
                .is_some()
        })
        .expect("tick node")
        .index();
    let tick_fn = push_fn(tick_ix).expect("tick ep");
    let dial_fn = graph
        .node_indices()
        .find(|&ix| {
            (&*graph[ix] as &dyn std::any::Any)
                .downcast_ref::<gantz_egui::node::Number>()
                .is_some()
        })
        .and_then(|ix| push_fn(ix.index()));

    let mut t = 0.0f64;
    for i in 0..ticks {
        t += 1.0 / 60.0;
        vm.update_value(gantz_core::ARGS, gantz_core::args::time(t));
        vm.call_function_by_name_with_args(&tick_fn, vec![])
            .unwrap_or_else(|e| panic!("tick {i} t={t}: {e}"));
        watch(&state::snapshot(&vm));
        if dial_every.is_some_and(|n| i % n == 7) {
            let dial_fn = dial_fn.as_ref().expect("dial ep");
            vm.call_function_by_name_with_args(dial_fn, vec![])
                .unwrap_or_else(|e| panic!("dial {i} t={t}: {e}"));
        }
    }

    let mut onsets = graph
        .node_indices()
        .filter_map(|ix| gantz_plyphon::param::drain_param_keyed(&mut vm, &[ix.index()], param))
        .map(|(_, pending)| pending)
        .find(|pending| !pending.is_empty())
        .unwrap_or_default();
    onsets.sort_by(|a, b| a.0.total_cmp(&b.0));
    (onsets, state::snapshot(&vm))
}

/// Assert that `got` starts with the `want` pairs, within 1 ns.
fn assert_onsets(got: &[(f64, f64)], want: &[(f64, f64)]) {
    assert!(got.len() >= want.len(), "too few onsets: {got:?}");
    for (i, ((t, v), (want_t, want_v))) in got.iter().zip(want).enumerate() {
        assert!(
            (t - want_t).abs() < 1e-9 && v == want_v,
            "onset {i}: got ({t}, {v}), want ({want_t}, {want_v})",
        );
    }
}

/// `demo.pat` plays through the tick-driven clock. The first tick starts
/// cycle 0 and a cycle at the 1/2 cps dial takes two seconds.
#[test]
fn demo_pattern_plays_onsets() {
    let start = 1.0 / 60.0;
    let onsets = play_pattern_demo("demo.pat", 300, None);
    let want = [
        (start, 220.0),
        (start + 2.0 / 3.0, 330.0),
        (start + 1.0, 440.0),
        (start + 4.0 / 3.0, 550.0),
        (start + 2.0, 220.0),
        (start + 2.0 + 2.0 / 3.0, 330.0),
        (start + 3.0, 440.0),
        (start + 3.0 + 1.0 / 3.0, 660.0),
    ];
    assert_onsets(&onsets, &want);
}

/// Partial evals over demo.pat stay silent. The tick entrypoint is
/// interleaved with the cps number node's push entrypoint. The pattern
/// module guards its invocation sites against not-a-procedure application
/// errors, and the clock holds so that no window is lost to the push.
#[test]
fn demo_pattern_partial_evals_are_silent() {
    let quiet = play_pattern_demo("demo.pat", 3600, None);
    let dialed = play_pattern_demo("demo.pat", 3600, Some(30));
    assert!(!quiet.is_empty(), "the demo must play");
    assert_eq!(dialed, quiet, "a dial push must not change the onsets");
}

/// Clock state restored from an older session resumes the pattern where it
/// was, at once, although eval time starts again from zero. The first
/// session ends on cycle 5/4 at 1/2 cps.
#[test]
fn demo_pattern_resumes_from_a_snapshot() {
    use gantz_core::node::state;

    let (_, nodes) = play_pattern_session("demo.pat", "freq", None, 150, None);
    let datum = gantz_ca::datum::to_datum(&nodes).expect("encode");
    let stored: state::Snapshot = gantz_ca::datum::from_datum(datum).expect("decode");
    let (onsets, _) = play_pattern_session("demo.pat", "freq", Some(&stored), 60, None);
    let start = 1.0 / 60.0;
    let want = [
        (start + 1.0 / 6.0, 330.0),
        (start + 0.5, 440.0),
        (start + 5.0 / 6.0, 660.0),
    ];
    assert_onsets(&onsets, &want);
}

/// `demo.pat.maps` reads its cps from its events, so its cycles take 2 and 1
/// seconds. `sched.pick` routes each key to its control at the same times.
#[test]
fn demo_pattern_maps_route_keys() {
    let start = 1.0 / 60.0;
    let onsets = |param| play_pattern_session("demo.pat.maps", param, None, 180, None).0;
    let times = [
        start,
        start + 2.0 / 3.0,
        start + 1.0,
        start + 4.0 / 3.0,
        start + 2.0,
        start + 2.0 + 1.0 / 3.0,
        start + 2.5,
        start + 2.0 + 2.0 / 3.0,
    ];
    let freqs = [220.0, 330.0, 440.0, 550.0, 220.0, 330.0, 440.0, 660.0];
    let amps = [1.0, 0.25, 0.25, 0.5, 1.0, 0.25, 0.25, 0.5];
    let pairs = |values: [f64; 8]| -> Vec<(f64, f64)> { times.into_iter().zip(values).collect() };
    assert_onsets(&onsets("freq"), &pairs(freqs));
    assert_onsets(&onsets("b"), &pairs(amps));
}

/// `demo.pat.cps` steps its cps each cycle, from `<1/2 1 2>`. So its
/// cycles take 2, 1 and 1/2 seconds, with no jump between them.
#[test]
fn demo_pattern_cps_steps_each_cycle() {
    let start = 1.0 / 60.0;
    let onsets = play_pattern_demo("demo.pat.cps", 240, None);
    let want = [
        (start, 220.0),
        (start + 2.0 / 3.0, 330.0),
        (start + 1.0, 440.0),
        (start + 4.0 / 3.0, 550.0),
        (start + 2.0, 220.0),
        (start + 2.0 + 1.0 / 3.0, 330.0),
        (start + 2.5, 440.0),
        (start + 2.0 + 2.0 / 3.0, 660.0),
        (start + 3.0, 220.0),
        (start + 3.0 + 1.0 / 6.0, 330.0),
        (start + 3.25, 440.0),
        (start + 3.0 + 1.0 / 3.0, 550.0),
    ];
    assert_onsets(&onsets, &want);
}

/// `demo.pat.targets` plays and draws a pattern at 1/2 cps. `pat.sched` gives
/// the sound each start. `pat.at` gives the canvas one bar on every tick, and
/// the bar falls over the phase of its event. `pat.nudge` holds the picture
/// back by 50 ms, which is three ticks.
#[test]
fn demo_pattern_targets_share_a_pattern() {
    use gantz_ca::Datum;

    // The path of the node that stores the panels of the canvas.
    const PANELS: [usize; 2] = [23, 1];
    let bars = |nodes: &gantz_core::node::state::Snapshot| -> Vec<f64> {
        let (_, panels) = nodes
            .iter()
            .find(|(path, _)| path == &PANELS)
            .expect("panels in the state");
        let Datum::Seq(panels) = panels else {
            panic!("panels: {panels:?}");
        };
        let Datum::Seq(panel) = &panels[0] else {
            panic!("panel: {:?}", panels[0]);
        };
        panel[2..]
            .iter()
            .map(|bar| match bar {
                Datum::Seq(bar) => match bar[4] {
                    Datum::F64(height) => height,
                    ref other => panic!("height: {other:?}"),
                },
                other => panic!("bar: {other:?}"),
            })
            .collect()
    };
    let mut frames = Vec::new();
    let watch = |nodes: &gantz_core::node::state::Snapshot| frames.push(bars(nodes));
    let (freqs, _) = watch_pattern_session("demo.pat.targets", "freq", None, 240, None, watch);

    let start = 1.0 / 60.0;
    let freq = |note: f64| 440.0 * 2f64.powf((note - 69.0) / 12.0);
    let want = [
        (start, freq(60.0)),
        (start + 2.0 / 3.0, freq(63.0)),
        (start + 1.0, freq(65.0)),
        (start + 4.0 / 3.0, freq(67.0)),
        (start + 2.0, freq(60.0)),
    ];
    assert_onsets(&freqs, &want);

    assert!(frames.iter().all(|bars| bars.len() == 1), "{frames:?}");
    let first = &frames[3..43];
    assert!(
        frames[0][0] < 0.1,
        "the tail of the event before: {frames:?}"
    );
    assert_eq!(first[0], [1.0], "a new event starts at full height");
    // The clock starts at 1 cps, so a tick can hold while it settles.
    assert!(first.windows(2).all(|w| w[1][0] <= w[0][0]), "{first:?}");
    assert!(first[39][0] < 0.05, "{first:?}");
}

/// `demo.pat.voices` plays three patterns at 1/2 cps, each through its own
/// bell, and the bells share one def. A bell queues the pitch of each note on
/// its `~dc` and a 10 ms pulse on the gate of its envelope.
#[test]
fn demo_pattern_voices_sum_three_bells() {
    use bevy_gantz_plyphon::plyphon;

    // The paths of the `~dc` and the `~envgen` of the first bell.
    const PITCH: [usize; 2] = [6, 4];
    const GATE: [usize; 2] = [6, 6];

    let registry: DataReg = load_base().registry;
    let reified = reify_all(&registry);
    let demo = "demo.pat.voices";
    let head = gantz_ca::Head::Branch(name(demo));
    let graph = head_graph(&reified, &registry, &head).expect(demo);
    let flat = gantz_plyphon::flatten_from_registry(graph, &reified).expect(demo);
    let children = gantz_plyphon::flatten_instance_children(&flat, &reified).expect(demo);
    let resolve = |ca: &gantz_ca::ContentAddr| children.get(ca);
    let mut cache = gantz_plyphon::DefCache::new();
    let template = gantz_plyphon::derive_template(&flat, 2, &resolve, &mut cache)
        .unwrap_or_else(|e| panic!("derive failed: {e}"));
    let parts = gantz_plyphon::instantiate(&template, &cache);
    let (mut controller, _nrt, _world) = plyphon::engine(plyphon::Options::default());
    for part in &parts {
        controller.add_synthdef((*part.def).clone());
        controller
            .ensure_compiled(&part.def.name)
            .unwrap_or_else(|e| panic!("def failed to build: {e:?}"));
    }
    let bells: Vec<_> = parts
        .iter()
        .filter(|p| p.def.units.iter().any(|u| u.name == "EnvGen"))
        .collect();
    assert_eq!(bells.len(), 3, "one part per bell");
    assert!(
        bells.windows(2).all(|w| w[0].def.name == w[1].def.name),
        "the bells share one def"
    );

    let (_, nodes) = play_pattern_session(demo, "freq", None, 240, None);
    let queue = |path: &[usize], key: &str| -> Vec<(f64, f64)> {
        let (_, state) = nodes
            .iter()
            .find(|(p, _)| p == path)
            .unwrap_or_else(|| panic!("no state at {path:?}"));
        let (_, pending, _) = gantz_plyphon::param::drain(state, Some(key))
            .unwrap_or_else(|| panic!("no {key} at {path:?}"));
        pending
    };
    let start = 1.0 / 60.0;
    let freq = |note: f64| 440.0 * 2f64.powf((note - 69.0) / 12.0);
    let pitch = [
        (start, freq(48.0)),
        (start + 1.0, freq(43.0)),
        (start + 2.0, freq(48.0)),
    ];
    assert_onsets(&queue(&PITCH, "value"), &pitch);
    let gate = [
        (start, 1.0),
        (start + 0.01, 0.0),
        (start + 1.0, 1.0),
        (start + 1.01, 0.0),
    ];
    assert_onsets(&queue(&GATE, "gate"), &gate);
}

/// `demo.sched` splits one pattern into a bass and a bell at 1/2 cps, and
/// the two voices share one def. The bass holds its gate for the length of
/// each note. The bell drops the notes up to 64 and gives the rest a 10 ms
/// pulse.
#[test]
fn demo_sched_plays_bass_and_bell() {
    use bevy_gantz_plyphon::plyphon;

    // The `ref`s of the two voices, and the `~dc` and `~envgen` of a voice.
    const BASS: usize = 14;
    const BELL: usize = 21;
    const PITCH: usize = 4;
    const GATE: usize = 6;

    let registry: DataReg = load_base().registry;
    let reified = reify_all(&registry);
    let demo = "demo.sched";
    let head = gantz_ca::Head::Branch(name(demo));
    let graph = head_graph(&reified, &registry, &head).expect(demo);
    let flat = gantz_plyphon::flatten_from_registry(graph, &reified).expect(demo);
    let children = gantz_plyphon::flatten_instance_children(&flat, &reified).expect(demo);
    let resolve = |ca: &gantz_ca::ContentAddr| children.get(ca);
    let mut cache = gantz_plyphon::DefCache::new();
    let template = gantz_plyphon::derive_template(&flat, 2, &resolve, &mut cache)
        .unwrap_or_else(|e| panic!("derive failed: {e}"));
    let parts = gantz_plyphon::instantiate(&template, &cache);
    let (mut controller, _nrt, _world) = plyphon::engine(plyphon::Options::default());
    for part in &parts {
        controller.add_synthdef((*part.def).clone());
        controller
            .ensure_compiled(&part.def.name)
            .unwrap_or_else(|e| panic!("def failed to build: {e:?}"));
    }
    let voices: Vec<_> = parts
        .iter()
        .filter(|p| p.def.units.iter().any(|u| u.name == "EnvGen"))
        .collect();
    assert_eq!(voices.len(), 2, "one part per voice");
    assert_eq!(voices[0].def.name, voices[1].def.name, "one def");

    let (_, nodes) = play_pattern_session(demo, "freq", None, 240, None);
    let queue = |path: &[usize], key: &str| -> Vec<(f64, f64)> {
        let (_, state) = nodes
            .iter()
            .find(|(p, _)| p == path)
            .unwrap_or_else(|| panic!("no state at {path:?}"));
        let (_, pending, _) = gantz_plyphon::param::drain(state, Some(key))
            .unwrap_or_else(|| panic!("no {key} at {path:?}"));
        pending
    };
    // A close and the next open can share a time, so check each on its own.
    let gate = |voice: usize, level: f64| -> Vec<(f64, f64)> {
        queue(&[voice, GATE], "gate")
            .into_iter()
            .filter(|&(_, v)| v == level)
            .collect()
    };
    let s = 1.0 / 60.0;
    let freq = |note: f64| 440.0 * 2f64.powf((note - 69.0) / 12.0);

    let pitch = [
        (s, freq(48.0)),
        (s + 0.5, freq(43.0)),
        (s + 0.75, freq(45.0)),
        (s + 2.0, freq(48.0)),
    ];
    assert_onsets(&queue(&[BASS, PITCH], "value"), &pitch);
    let opens = [(s, 1.0), (s + 0.5, 1.0), (s + 0.75, 1.0), (s + 2.0, 1.0)];
    assert_onsets(&gate(BASS, 1.0), &opens);
    let closes = [(s + 0.5, 0.0), (s + 0.75, 0.0), (s + 1.0, 0.0)];
    assert_onsets(&gate(BASS, 0.0), &closes);

    let pitch = [
        (s + 1.0, freq(67.0)),
        (s + 1.75, freq(69.0)),
        (s + 3.0, freq(72.0)),
        (s + 3.75, freq(69.0)),
    ];
    assert_onsets(&queue(&[BELL, PITCH], "value"), &pitch);
    let opens = [(s + 1.0, 1.0), (s + 1.75, 1.0), (s + 3.0, 1.0)];
    assert_onsets(&gate(BELL, 1.0), &opens);
    let closes = [(s + 1.01, 0.0), (s + 1.76, 0.0), (s + 3.01, 0.0)];
    assert_onsets(&gate(BELL, 0.0), &closes);
}

/// Resetting a demo re-parses the base and merges the demo's commit subset
/// back in. The base's hand-authored graphs are stamped at the fixed
/// `gantz_edit::base::BASE_TIMESTAMP`, so the re-parse reproduces
/// the primitive commit addresses loaded at startup. The reset demo's
/// `ref`s still resolve and it recompiles. With a wall-clock timestamp
/// the re-parsed demo would reference fresh primitive commits absent from
/// the registry.
#[test]
fn reset_then_reopen_demo_recompiles() {
    use gantz_core::compile::{Config, push_pull_entrypoints};

    let ts = gantz_edit::base::BASE_TIMESTAMP;
    let parse = || -> DataReg {
        gantz_edit::export::parse_export_at(gantz_base::BYTES, ts, crate::node::codec().data())
            .expect("parse base")
    };
    let startup = parse();
    let reparse = parse();

    // Simulate `on_reset_base_graph`. Re-export the demo's reachable
    // subset from a fresh parse and merge it into the startup registry.
    let mut registry = startup;
    let demo = name("demo.arithmetic");
    let demo_commit = reparse.head(&demo).expect("demo name");
    let live = gantz_ca::closure_from(&reparse, [demo_commit]);
    let mut subset = gantz_ca::export(&reparse, &live);
    subset.set_head(demo.clone(), demo_commit);
    registry.merge(subset);

    // The reset demo must still compile, so every `ref` resolves.
    let builtins = builtins_with_instances(&crate::conf());
    let reified = reify_all(&registry);
    let codec = crate::node::codec();
    let reg_env = env(&registry, &reified, &builtins, &codec);
    let get_node = |ca: &gantz_ca::ContentAddr| reg_env.node(ca);
    let head = gantz_ca::Head::Branch(demo);
    let graph = head_graph(&reified, &registry, &head).expect("demo graph");
    let eps = push_pull_entrypoints(&get_node, graph);
    gantz_core::vm::init_with_modules(
        &get_node,
        graph,
        &eps,
        &Config::default(),
        &crate::node::steel_modules(),
    )
    .unwrap_or_else(|e| {
        panic!(
            "recompile after reset failed: {}",
            gantz_core::vm::error_chain(&e)
        )
    });
}

/// A `~sample`'s asset reference wires audio blobs into reachability.
/// Prune and export keep exactly the buffers live graphs reference and
/// drop the rest.
#[test]
fn sample_buffers_ride_reachability() {
    use std::time::Duration;

    let mut registry = DataReg::default();
    let used = gantz_plyphon::AudioAsset::from_interleaved(vec![0.5; 8], 1, 48_000.0);
    let unused = gantz_plyphon::AudioAsset::from_interleaved(vec![-0.5; 8], 1, 48_000.0);
    let used_addr = gantz_plyphon::add_audio_asset(&mut registry, &used);
    let unused_addr = gantz_plyphon::add_audio_asset(&mut registry, &unused);

    let dg = data_graph([erased_def(&gantz_plyphon::Sample::from_asset(&used))]);
    let g_addr = gantz_ca::graph_addr(&dg);
    registry.add_graph(dg);
    let commit = registry.commit_graph(Duration::from_secs(1), None, g_addr, || {
        unreachable!("graph already added")
    });
    registry.set_head(name("sampler"), commit);

    // Heads are a Root-liveness section, so the closure seeds from them.
    let live = gantz_ca::closure(&registry, [] as [gantz_ca::CommitAddr; 0]);
    assert!(live.blob_live(gantz_plyphon::BUFFER_SECTION, &used_addr));
    assert!(!live.blob_live(gantz_plyphon::BUFFER_SECTION, &unused_addr));

    // Export carries only the referenced buffer.
    let exported = gantz_ca::export(&registry, &live);
    assert!(gantz_plyphon::audio_asset(&exported, &used_addr).is_some());
    assert!(gantz_plyphon::audio_asset(&exported, &unused_addr).is_none());

    // Prune drops the unreferenced one in place.
    registry.prune(&live);
    assert_eq!(
        gantz_plyphon::audio_asset(&registry, &used_addr),
        Some(used)
    );
    assert!(gantz_plyphon::audio_asset(&registry, &unused_addr).is_none());
}

/// No base graph shares a name with a builtin. `Env::create_node` resolves
/// registry names before builtins, so such a graph hides the builtin.
#[test]
fn base_names_do_not_shadow_builtins() {
    let sources = gantz_cli::headless::base_sources(&crate::conf());
    let loaded = gantz_cli::headless::load_sources(
        &sources,
        &[],
        gantz_edit::base::BASE_TIMESTAMP,
        &crate::node::codec(),
    );
    for (source, parsed) in sources.iter().zip(&loaded.parsed) {
        assert!(
            parsed.is_ok(),
            "{}: {:?}",
            source.label,
            parsed.as_ref().err()
        );
    }
    let builtins = crate::node::builtins();
    let shadowing: Vec<String> = loaded
        .registry
        .heads()
        .map(|(n, _)| n.to_string())
        .filter(|n| builtins.node_data(n).is_some())
        .collect();
    assert!(
        shadowing.is_empty(),
        "base graphs shadow builtins: {shadowing:?}"
    );
}

/// Every base source parses reproducibly at `BASE_TIMESTAMP`. Startup and
/// demo-reset parses agree on every name's commit address. Demo reset
/// relies on this invariant per source.
#[test]
fn base_sources_parse_reproducibly() {
    use std::collections::BTreeMap;
    let heads = || -> Vec<BTreeMap<_, _>> {
        let loaded = load_base();
        let own = loaded.parsed.into_iter().flatten();
        own.map(|p| p.registry.heads().map(|(n, ca)| (n.clone(), ca)).collect())
            .collect()
    };
    assert_eq!(
        heads(),
        heads(),
        "reset must resolve the startup commit addresses"
    );
}

/// The demos in the plyphon base source.
const PLYPHON_DEMOS: [&str; 10] = [
    "demo.sine",
    "demo.ringmod",
    "demo.waveshape",
    "demo.freeverb",
    "demo.pluck",
    "demo.samplehold",
    "demo.looper",
    "demo.sampler",
    "demo.wavetable",
    "demo.kick",
];

/// Every plyphon base demo derives synthdefs that build in the real
/// engine. This catches a demo wired to a wrong socket index. The
/// buffer units of the looper and the wavetable demo must also bind
/// their buffers. The sampler starts with no sample, so its reader feeds
/// `-1`.
#[test]
fn plyphon_base_demos_derive_and_build() {
    use bevy_gantz_plyphon::plyphon;

    let registry: DataReg = load_base().registry;
    let reified = reify_all(&registry);
    let (mut controller, _nrt, _world) = plyphon::engine(plyphon::Options::default());
    for demo in PLYPHON_DEMOS {
        let head = gantz_ca::Head::Branch(name(demo));
        let graph = head_graph(&reified, &registry, &head).expect(demo);
        let flat = gantz_plyphon::flatten_from_registry(graph, &reified).expect(demo);
        let mut cache = gantz_plyphon::DefCache::new();
        let children = gantz_plyphon::flatten_instance_children(&flat, &reified).expect(demo);
        let resolve = |ca: &gantz_ca::ContentAddr| children.get(ca);
        let template = gantz_plyphon::derive_template(&flat, 2, &resolve, &mut cache)
            .unwrap_or_else(|e| panic!("{demo}: derive failed: {e}"));
        let parts = gantz_plyphon::instantiate(&template, &cache);
        for part in &parts {
            controller.add_synthdef((*part.def).clone());
            controller
                .ensure_compiled(&part.def.name)
                .unwrap_or_else(|e| panic!("{demo}: def failed to build: {e:?}"));
        }
        if demo == "demo.kick" {
            let envs: Vec<_> = parts
                .iter()
                .flat_map(|p| p.def.units.iter())
                .filter(|u| u.name == "EnvGen")
                .collect();
            assert_eq!(envs.len(), 2, "a pitch and an amp envelope");
            for env in envs {
                assert!(
                    matches!(env.inputs[0], plyphon::synthdef::InputRef::Unit { .. }),
                    "the impulse gates each envelope",
                );
            }
        }
        if demo == "demo.sampler" {
            let spec = parts
                .iter()
                .flat_map(|p| p.def.units.iter())
                .find(|u| u.name == "PlayBuf")
                .expect("the sampler emits `PlayBuf`");
            assert!(
                matches!(spec.inputs[0], plyphon::synthdef::InputRef::Constant(v) if v == -1.0),
                "the sampler's `PlayBuf` reads an empty slot",
            );
            assert!(parts.iter().all(|p| p.buffers.is_empty()));
        }
        let units: &[&str] = match demo {
            "demo.looper" => &["RecordBuf", "PlayBuf"],
            "demo.wavetable" => &["Osc"],
            _ => &[],
        };
        for &unit in units {
            let part = parts
                .iter()
                .find(|p| p.def.units.iter().any(|u| u.name == unit))
                .unwrap_or_else(|| panic!("{demo} emits `{unit}`"));
            let spec = part.def.units.iter().find(|u| u.name == unit).unwrap();
            assert!(
                matches!(spec.inputs[0], plyphon::synthdef::InputRef::Param(_)),
                "the `{unit}` of {demo} binds its buffer",
            );
            assert_eq!(part.buffers.len(), 1, "one binding per part");
        }
    }
}

/// A domain base source can reference another source's graphs. The parse
/// fails unseeded and resolves when seeded with the other source's names.
/// The merged registry compiles. The source's own export keeps the
/// foreign ref by name without embedding the foreign graph.
#[test]
fn cross_source_base_refs_resolve_via_seed() {
    use std::collections::BTreeMap;
    let ts = gantz_edit::base::BASE_TIMESTAMP;

    let core: DataReg =
        gantz_edit::export::parse_export_at(gantz_base::BYTES, ts, crate::node::codec().data())
            .expect("parse core");
    // The name to head graph associations the seeded parse resolves
    // foreign refs through.
    let seed: BTreeMap<String, gantz_ca::GraphAddr> = core
        .heads()
        .filter_map(|(n, ca)| Some((n.to_string(), core.commits().get(&ca)?.graph)))
        .collect();

    // A synthetic domain source wrapping the core `add` graph.
    let text = "\
(graph wrap-add
  (a inlet) (b inlet) (out outlet)
  (add0 (ref add #:sync))
  (-> a (add0 0)) (-> b (add0 1)) (-> add0 out))";

    // Unseeded, the foreign name cannot resolve.
    match gantz_edit::export::parse_export_at(text.as_bytes(), ts, crate::node::codec().data()) {
        Err(gantz_edit::export::ParseExportError::Format(e)) => assert!(
            matches!(&e.kind, gantz_format::ErrorKind::MissingDependency(n) if n == "add"),
            "unexpected error kind: {e:?}",
        ),
        Err(other) => panic!("unexpected error: {other:?}"),
        Ok(_) => panic!("must not resolve unseeded"),
    }

    // Seeded with the core source's names, it resolves to the core content.
    let domain: DataReg = gantz_edit::export::parse_export_seeded_at(
        text.as_bytes(),
        ts,
        &seed,
        crate::node::codec().data(),
    )
    .expect("seeded parse");
    let mut merged = core;
    merged.merge(domain);

    // The merged registry compiles the wrapper.
    let builtins = builtins_with_instances(&crate::conf());
    let reified = reify_all(&merged);
    let codec = crate::node::codec();
    let reg_env = env(&merged, &reified, &builtins, &codec);
    let get_node = |ca: &gantz_ca::ContentAddr| reg_env.node(ca);
    let head = gantz_ca::Head::Branch(name("wrap-add"));
    let graph = head_graph(&reified, &merged, &head).expect("wrap-add graph");
    gantz_cli::headless::init(&crate::conf(), &get_node, graph).unwrap_or_else(|e| {
        panic!(
            "wrap-add failed to compile:\n{}",
            gantz_core::vm::error_chain(&e),
        )
    });

    // The domain source's own export keeps `add` by name only.
    let out = gantz_edit::export::export_names_sexpr_named(
        &merged,
        ["wrap-add"],
        crate::node::codec().data(),
    )
    .expect("per-source export");
    assert!(out.contains("(graph wrap-add"), "own graph present:\n{out}");
    assert!(out.contains("(ref add"), "foreign ref by name:\n{out}");
    assert!(
        !out.contains("(graph add"),
        "foreign graph must not be embedded:\n{out}",
    );
}
