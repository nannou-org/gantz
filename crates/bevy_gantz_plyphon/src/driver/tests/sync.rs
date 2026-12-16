use super::*;

/// Multi-frame `structural_sync`. A `~sinosc -> ~out` head graph sounds,
/// and adding unconnected `inlet` and `outlet` nodes, which dissolve in
/// the flattener, keeps the tone audible. The region is kept or respawned
/// with the fade ramped in. Mimics the GUI. Flatten, then sync.
#[test]
fn structural_sync_keeps_sound_with_inlets() {
    use gantz_core::edge::Edge;
    use gantz_core::node::graph::Graph;
    use gantz_plyphon::flatten::{Flat, RefKind, flatten};

    fn flatten_no_refs(g: &Graph<TestN>) -> Graph<Flat<&TestN>> {
        let resolve =
            |_: &TestN| -> Option<(gantz_ca::ContentAddr, RefKind, Option<&Graph<TestN>>)> { None };
        flatten(&|_| None, g, &resolve).expect("flatten")
    }

    let (mut controller, _nrt, mut world) = plyphon::engine(plyphon::Options {
        sample_rate: 48_000.0,
        output_channels: 1,
        ..plyphon::Options::default()
    });
    let mut state = HeadSynths::default();
    let entity = entities(1)[0];

    // Frame 1 is `~sinosc -> ~out`.
    let mut g1 = Graph::<TestN>::default();
    let s = g1.add_node(sinosc());
    let o = g1.add_node(TestN::Out(gantz_plyphon::Out::default()));
    g1.add_edge(s, o, Edge::new(0.into(), 0.into()));
    let ca1 = graph_addr(&g1);
    let flat1 = flatten_no_refs(&g1);
    structural_sync(
        &mut controller,
        &mut state,
        &Default::default(),
        entity,
        ca1,
        &flat1,
        &HashMap::new(),
        1,
        48_000.0,
        false,
        None,
    );
    let mut out = vec![0.0f32; 48_000 / 4];
    for block in out.chunks_mut(64) {
        world.fill(block, 1);
    }
    let rms1 = (out.iter().map(|v| v * v).sum::<f32>() / out.len() as f32).sqrt();
    assert!(rms1 > 0.05, "frame 1 must sound: rms={rms1}");

    // Frame 2 adds unconnected `inlet` and `outlet`, a different graph address.
    let mut g2 = Graph::<TestN>::default();
    let s = g2.add_node(sinosc());
    let o = g2.add_node(TestN::Out(gantz_plyphon::Out::default()));
    let _i = g2.add_node(TestN::Inlet);
    let _o2 = g2.add_node(TestN::Outlet);
    g2.add_edge(s, o, Edge::new(0.into(), 0.into()));
    let ca2 = graph_addr(&g2);
    assert_ne!(ca1, ca2, "adding nodes changes the graph address");
    let flat2 = flatten_no_refs(&g2);
    structural_sync(
        &mut controller,
        &mut state,
        &Default::default(),
        entity,
        ca2,
        &flat2,
        &HashMap::new(),
        1,
        48_000.0,
        false,
        None,
    );
    // Render past the crossfade. The respawn fades in over FADE_LAG.
    let mut out = vec![0.0f32; 48_000 / 2];
    for block in out.chunks_mut(64) {
        world.fill(block, 1);
    }
    let rms2 = (out.iter().map(|v| v * v).sum::<f32>() / out.len() as f32).sqrt();
    assert!(rms2 > 0.05, "frame 2 (with inlets) must sound: rms={rms2}");
}

/// A muted head stays silent across a respawn. A sync that lifts the mute
/// keeps the recorded mute on kept parts until `sync_mute` ramps them.
#[test]
fn structural_sync_muted_respawn_stays_silent_until_mute_sync() {
    use gantz_core::edge::Edge;
    use gantz_core::node::graph::Graph;
    use gantz_plyphon::flatten::{Flat, RefKind, flatten};

    fn flatten_no_refs(g: &Graph<TestN>) -> Graph<Flat<&TestN>> {
        let resolve =
            |_: &TestN| -> Option<(gantz_ca::ContentAddr, RefKind, Option<&Graph<TestN>>)> { None };
        flatten(&|_| None, g, &resolve).expect("flatten")
    }

    let (mut controller, _nrt, mut world) = plyphon::engine(plyphon::Options {
        sample_rate: 48_000.0,
        output_channels: 1,
        ..plyphon::Options::default()
    });
    let mut state = HeadSynths::default();
    let entity = entities(1)[0];

    // Frame 1 is `~sinosc -> ~out`, muted.
    let mut g1 = Graph::<TestN>::default();
    let s = g1.add_node(sinosc());
    let o = g1.add_node(TestN::Out(gantz_plyphon::Out::default()));
    g1.add_edge(s, o, Edge::new(0.into(), 0.into()));
    let ca1 = graph_addr(&g1);
    let flat1 = flatten_no_refs(&g1);
    let head = structural_sync(
        &mut controller,
        &mut state,
        &Default::default(),
        entity,
        ca1,
        &flat1,
        &HashMap::new(),
        1,
        48_000.0,
        true,
        None,
    );
    assert_eq!(head.outputs, 1, "one `~out`");
    assert!(
        state.heads[&entity].muted,
        "the mute is recorded as applied"
    );
    let rms1 = render_rms(&mut world, 48_000 / 4);
    assert!(rms1 < 1e-3, "muted frame 1 must be silent: rms={rms1}");

    // Frame 2 adds an `inlet`, so the part respawns. Still muted.
    let mut g2 = Graph::<TestN>::default();
    let s = g2.add_node(sinosc());
    let o = g2.add_node(TestN::Out(gantz_plyphon::Out::default()));
    let _i = g2.add_node(TestN::Inlet);
    g2.add_edge(s, o, Edge::new(0.into(), 0.into()));
    let ca2 = graph_addr(&g2);
    assert_ne!(ca1, ca2, "adding a node changes the graph address");
    let flat2 = flatten_no_refs(&g2);
    structural_sync(
        &mut controller,
        &mut state,
        &Default::default(),
        entity,
        ca2,
        &flat2,
        &HashMap::new(),
        1,
        48_000.0,
        true,
        None,
    );
    let rms2 = render_rms(&mut world, 48_000 / 2);
    assert!(rms2 < 1e-3, "muted respawn must be silent: rms={rms2}");

    // Frame 3 lifts the mute. The kept part keeps its recorded mute until
    // the mute sync ramps it.
    structural_sync(
        &mut controller,
        &mut state,
        &Default::default(),
        entity,
        ca2,
        &flat2,
        &HashMap::new(),
        1,
        48_000.0,
        false,
        None,
    );
    let head = state.heads.get_mut(&entity).expect("head parts");
    assert!(head.muted, "a kept part keeps the mute applied to it");
    sync_mute(&mut controller, head, false);
    assert!(!head.muted);
    let rms3 = render_rms(&mut world, 48_000 / 2);
    assert!(rms3 > 0.05, "unmuted, the kept part must sound: rms={rms3}");

    // And back to silence.
    let head = state.heads.get_mut(&entity).expect("head parts");
    sync_mute(&mut controller, head, true);
    // Skip the fade-out ramp before measuring.
    render_rms(&mut world, 48_000 / 4);
    let rms4 = render_rms(&mut world, 48_000 / 4);
    assert!(rms4 < 1e-3, "muted again, it must fall silent: rms={rms4}");
}

/// A synth the engine fails to start, here on a memory pool too small for
/// any synth, is dropped from its head, and the head retries with a new
/// node id. After `MAX_SPAWN_RETRIES` failed retries the head parks. A new
/// graph starts to count again from zero.
#[test]
fn failed_spawn_retries_then_parks() {
    let g = sine_out_child();
    let mut edited = sine_out_child();
    edited.add_node(sinosc());
    let map = HashMap::new();
    let (mut controller, mut nrt, mut world) = plyphon::engine(plyphon::Options {
        sample_rate: 48_000.0,
        output_channels: 1,
        pool_bytes: 16,
        ..plyphon::Options::default()
    });
    let mut state = HeadSynths::default();
    let entity = entities(1)[0];
    let mut sync_and_fail = |g: &gantz_core::node::graph::Graph<TestN>| {
        let (flat, children) = flatten_head(g, &map);
        structural_sync(
            &mut controller,
            &mut state,
            &Default::default(),
            entity,
            graph_addr(g),
            &flat,
            &children,
            1,
            48_000.0,
            false,
            None,
        );
        let node_id = state.heads[&entity].parts[0].node_id;
        world.fill(&mut [0.0; 64], 1);
        nrt.process();
        let failed = poll_failed_synths(&mut nrt);
        assert_eq!(failed, [node_id], "the engine rejects the synth");
        let parked = drop_failed_synths(&mut controller, &mut state, &failed);
        let head = &state.heads[&entity];
        assert!(head.parts.is_empty(), "the failed part is dropped");
        assert!(state.shared_defs.is_empty(), "its def is released");
        (node_id, head.failures, head.retry, parked)
    };

    let mut ids = HashSet::new();
    for attempt in 1..=MAX_SPAWN_RETRIES {
        let (id, failures, retry, parked) = sync_and_fail(&g);
        assert!(ids.insert(id), "each retry spawns with a new node id");
        assert_eq!(failures, attempt);
        assert!(retry, "the head retries");
        assert!(parked.is_empty());
    }
    let (_, failures, retry, parked) = sync_and_fail(&g);
    assert_eq!(failures, MAX_SPAWN_RETRIES + 1);
    assert!(!retry, "out of retries, the head parks");
    assert_eq!(parked, [entity]);

    let (_, failures, retry, _) = sync_and_fail(&edited);
    assert_eq!(failures, 1, "a new graph counts from zero");
    assert!(retry);
}

/// A structural edit within a stable-key region re-installs the def and
/// the synth plays the new, sounding def. Here `~sinosc` is connected into
/// an existing `~pack -> ~unpack -> ~out` chain. The refcounting must not
/// skip `install_synthdef` when the def changed with the same name and a
/// new sig.
#[test]
fn structural_edit_in_stable_region_reinstalls_def() {
    use gantz_core::edge::Edge;
    use gantz_core::node::graph::Graph;
    use gantz_plyphon::flatten::{Flat, RefKind, flatten};

    fn flatten_no_refs(g: &Graph<TestN>) -> Graph<Flat<&TestN>> {
        let resolve =
            |_: &TestN| -> Option<(gantz_ca::ContentAddr, RefKind, Option<&Graph<TestN>>)> { None };
        flatten(&|_| None, g, &resolve).expect("flatten")
    }

    let (mut controller, _nrt, mut world) = plyphon::engine(plyphon::Options {
        sample_rate: 48_000.0,
        output_channels: 1,
        ..plyphon::Options::default()
    });
    let mut state = HeadSynths::default();
    let entity = entities(1)[0];

    // Frame 1 is `~pack -> ~unpack -> ~out`. The pack input is unconnected,
    // so silence.
    let mut g1 = Graph::<TestN>::default();
    let pk = g1.add_node(TestN::Pack(gantz_plyphon::Pack::default()));
    let up = g1.add_node(TestN::Unpack(gantz_plyphon::Unpack::default()));
    let o = g1.add_node(TestN::Out(gantz_plyphon::Out::default()));
    g1.add_edge(pk, up, Edge::new(0.into(), 0.into()));
    g1.add_edge(up, o, Edge::new(0.into(), 0.into()));
    let ca1 = graph_addr(&g1);
    structural_sync(
        &mut controller,
        &mut state,
        &Default::default(),
        entity,
        ca1,
        &flatten_no_refs(&g1),
        &HashMap::new(),
        1,
        48_000.0,
        false,
        None,
    );
    let mut out = vec![0.0f32; 48_000 / 8];
    for block in out.chunks_mut(64) {
        world.fill(block, 1);
    }
    let rms1 = (out.iter().map(|v| v * v).sum::<f32>() / out.len() as f32).sqrt();
    assert!(
        rms1 < 1e-3,
        "frame 1 (unconnected pack) must be silent: rms={rms1}"
    );

    // Frame 2 connects `~sinosc -> ~pack`. Same `~out` path, so a stable key
    // and the same name, but the def changed and now carries a SinOsc. Must
    // re-install.
    let mut g2 = g1.clone();
    let s = g2.add_node(sinosc());
    g2.add_edge(s, pk, Edge::new(0.into(), 0.into()));
    let ca2 = graph_addr(&g2);
    structural_sync(
        &mut controller,
        &mut state,
        &Default::default(),
        entity,
        ca2,
        &flatten_no_refs(&g2),
        &HashMap::new(),
        1,
        48_000.0,
        false,
        None,
    );
    let mut out = vec![0.0f32; 48_000 / 2];
    for block in out.chunks_mut(64) {
        world.fill(block, 1);
    }
    let rms2 = (out.iter().map(|v| v * v).sum::<f32>() / out.len() as f32).sqrt();
    assert!(
        rms2 > 0.05,
        "frame 2 (sinosc connected) must sound: rms={rms2}"
    );
}

#[test]
fn consecutive_spawns_share_the_next_kept_node_as_anchor() {
    let graph = sine_out_child();
    let map = HashMap::new();
    let (flat, _) = flatten_head(&graph, &map);
    let mut cache = DefCache::new();
    let template = derive_template(&flat, 1, &|_| None, &mut cache).unwrap();
    let part = |key| {
        let mut part = instantiate(&template, &cache).pop().unwrap();
        part.key = key;
        part
    };
    let kept = part(3);
    let synth = PartSynth {
        key: kept.key,
        def_name: kept.def.name.clone(),
        node_id: 42,
        sig: kept.sig,
        wiring: wiring_hash(&kept),
        params: Vec::new(),
        resources: PartResources::default(),
        gains: kept.gains,
    };
    let plans = plan_parts((1..=4).map(part).collect(), &mut vec![synth]);
    assert!(matches!(
        plans.as_slice(),
        [
            Plan::Spawn {
                anchor: Some(42),
                ..
            },
            Plan::Spawn {
                anchor: Some(42),
                ..
            },
            Plan::Keep(_),
            Plan::Spawn { anchor: None, .. },
        ]
    ));
}
