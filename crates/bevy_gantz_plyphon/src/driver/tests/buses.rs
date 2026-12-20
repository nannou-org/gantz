use super::*;
use gantz_core::edge::Edge;
use gantz_plyphon::BusKey;

fn bus_graph(width: usize) -> Graph<TestN> {
    let mut graph = Graph::default();
    let mut pack = gantz_plyphon::Pack::default();
    pack.set_count(width);
    let sine = graph.add_node(sinosc());
    let pack = graph.add_node(TestN::Pack(pack));
    let bus = graph.add_node(TestN::Bus(Default::default()));
    let out = graph.add_node(TestN::Out(Default::default()));
    graph.add_edge(sine, pack, Edge::new(0.into(), 0.into()));
    graph.add_edge(pack, bus, Edge::new(0.into(), 0.into()));
    graph.add_edge(bus, out, Edge::new(0.into(), 0.into()));
    graph
}

fn sync_bus(controller: &mut Controller, state: &mut HeadSynths, head: Entity, width: usize) {
    let graph = bus_graph(width);
    let map = HashMap::new();
    let (flat, children) = flatten_head(&graph, &map);
    structural_sync(
        controller,
        state,
        &EMPTY_BUFFERS,
        head,
        graph_addr(&graph),
        &flat,
        &children,
        1,
        48_000.0,
        false,
        None,
    );
}

#[test]
fn failed_widening_keeps_the_bus_until_both_fallback_synths_finish_fading() {
    let (mut controller, _nrt, mut world) = test_engine();
    let head = entities(1)[0];
    let mut state = HeadSynths {
        bus_alloc: BusAlloc::new(4, 1),
        ..Default::default()
    };
    sync_bus(&mut controller, &mut state, head, 1);
    let ids = |state: &HeadSynths| {
        state.heads[&head]
            .parts
            .iter()
            .map(|p| p.node_id)
            .collect::<Vec<_>>()
    };
    let before = ids(&state);
    assert_eq!(before.len(), 2);
    sync_bus(&mut controller, &mut state, head, 2);
    assert_eq!(ids(&state), before);
    assert!(render_rms(&mut world, 24_000) > 0.05);
    let other = BusKey::Bus(vec![99]);
    sweep(&mut controller, &mut state, later(Instant::now(), 1));
    assert!(state.bus_alloc.acquire(head, other.clone(), 1).is_none());

    // The reader outlives the writer by more than the bus grace period.
    state.heads.get_mut(&head).unwrap().parts[1].gains[0].lag = 2.0;
    retire_head(&mut controller, &mut state, head);
    let end = state.fading.iter().map(|f| f.deadline).max().unwrap();
    sweep(&mut controller, &mut state, end - Duration::from_secs(1));
    assert_eq!(state.fading.len(), 1);
    assert!(state.bus_alloc.acquire(head, other.clone(), 1).is_none());
    sweep(&mut controller, &mut state, end);
    assert!(state.fading.is_empty());
    assert!(state.bus_alloc.acquire(head, other.clone(), 1).is_none());
    sweep(&mut controller, &mut state, later(end, 1));
    assert_eq!(state.bus_alloc.acquire(head, other, 1).unwrap().start, 4);
}

#[test]
fn failures_after_reserving_a_wider_run_release_only_the_attempted_bindings() {
    let (mut controller, _nrt, _world) = test_engine();
    let head = entities(1)[0];
    let mut state = HeadSynths {
        bus_alloc: BusAlloc::new(4, 3),
        ..Default::default()
    };
    sync_bus(&mut controller, &mut state, head, 1);
    let graph = bus_graph(2);
    let map = HashMap::new();
    let (flat, _) = flatten_head(&graph, &map);
    let mut cache = DefCache::new();
    let template = derive_template(&flat, 1, &|_| None, &mut cache).unwrap();
    let writer = || instantiate(&template, &cache).remove(0);
    let mut spawn = |part: ResolvedPart| {
        let wiring = wiring_hash(&part);
        spawn_part(
            &mut controller,
            &mut state,
            &EMPTY_BUFFERS,
            head,
            part,
            wiring,
            48_000.0,
            None,
            false,
            None,
        )
    };

    let mut partial = writer();
    assert_eq!(partial.bus_writes[0].channels, 2);
    let mut extra = partial.bus_writes[0].clone();
    extra.key = BusKey::Bus(vec![98]);
    partial.bus_writes.push(extra);
    assert!(matches!(spawn(partial), Err(SpawnError::Permanent)));
    let mut invalid = writer();
    std::sync::Arc::make_mut(&mut invalid.def).units[0].name = "UnknownUnit".into();
    assert!(matches!(spawn(invalid), Err(SpawnError::Permanent)));
    let wider = spawn(writer()).expect("the wider run is still available");
    assert_eq!(wider.resources.buses[0].start, 5);
    let other = BusKey::Bus(vec![99]);
    let now = later(Instant::now(), 1);
    sweep(&mut controller, &mut state, now);
    assert!(state.bus_alloc.acquire(head, other.clone(), 1).is_none());
    fade_out(&mut controller, &mut state, head, wider);
    sweep(&mut controller, &mut state, later(now, 1));
    sweep(&mut controller, &mut state, later(now, 2));
    assert_eq!(state.bus_alloc.acquire(head, other, 2).unwrap().start, 5);
}

#[test]
fn rejected_node_free_keeps_the_bus_until_a_retry_succeeds() {
    let (mut controller, _nrt, mut world) = plyphon::engine(plyphon::Options {
        command_capacity: 1,
        output_channels: 1,
        ..Default::default()
    });
    let mut state = HeadSynths {
        bus_alloc: BusAlloc::new(4, 1),
        ..Default::default()
    };
    let head = entities(1)[0];
    let now = Instant::now();
    let mut synth = fade(head, now);
    synth.node_id = state.node_ids.alloc();
    let lease = state
        .bus_alloc
        .acquire(head, BusKey::Bus(vec![1]), 1)
        .unwrap();
    synth.resources.buses.push(lease);
    controller.set_control(synth.node_id, 0, 0.0).unwrap();
    state.fading.push(synth);
    sweep(&mut controller, &mut state, now);
    sweep(&mut controller, &mut state, later(now, 1));
    let other = BusKey::Bus(vec![2]);
    assert!(state.bus_alloc.acquire(head, other.clone(), 1).is_none());
    world.fill(&mut [0.0; 64], 1);
    sweep(&mut controller, &mut state, later(now, 2));
    assert!(state.fading.is_empty());
    sweep(&mut controller, &mut state, later(now, 3));
    assert_eq!(state.bus_alloc.acquire(head, other, 1).unwrap().start, 4);
}
