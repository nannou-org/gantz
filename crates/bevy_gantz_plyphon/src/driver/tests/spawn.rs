use super::*;

/// A spawned part fades in. Its first block is near silent, and its level
/// rises over the fade lag to full. The ramp comes from the def, so it
/// holds even when the driver's fade param lands before the first block.
#[test]
fn spawn_part_fades_in() {
    use gantz_core::edge::Edge;
    use gantz_core::node::graph::Graph;
    use gantz_plyphon::flatten::{Flat, RefKind, flatten};

    let mut g = Graph::<TestN>::default();
    let s = g.add_node(sinosc());
    let o = g.add_node(TestN::Out(gantz_plyphon::Out::default()));
    g.add_edge(s, o, Edge::new(0.into(), 0.into()));
    let resolve =
        |_: &TestN| -> Option<(gantz_ca::ContentAddr, RefKind, Option<&Graph<TestN>>)> { None };
    let flat: Graph<Flat<&TestN>> = flatten(&|_| None, &g, &resolve).expect("flatten");
    let mut cache = DefCache::new();
    let template = derive_template(&flat, 1, &|_| None, &mut cache).expect("derive");
    let part = instantiate(&template, &cache).into_iter().next().unwrap();
    let wiring = wiring_hash(&part);

    let (mut controller, _nrt, mut world) = test_engine();
    let mut state = HeadSynths::default();
    let entity = entities(1)[0];
    let synth = spawn_part(
        &mut controller,
        &mut state,
        &EMPTY_BUFFERS,
        entity,
        part,
        wiring,
        48_000.0,
        None,
        false,
        None,
    )
    .expect("spawn_part");
    assert_eq!(synth.gains.len(), 1, "the out carries a fade gain");

    // The peak of each 64-frame block, over the fade and well past it.
    let fade_blocks = (gantz_plyphon::FADE_LAG * 48_000.0 / 64.0).ceil() as usize;
    let peaks: Vec<f32> = (0..fade_blocks * 3)
        .map(|_| {
            let mut block = [0.0f32; 64];
            world.fill(&mut block, 1);
            block.iter().fold(0.0f32, |peak, v| peak.max(v.abs()))
        })
        .collect();
    let full = peaks[fade_blocks * 2..]
        .iter()
        .fold(0.0f32, |peak, &v| peak.max(v));
    assert!(full > 0.15, "the tone reaches full level: {full}");
    assert!(
        peaks[0] < full * 0.1,
        "the first block is near silent: {peaks:?}"
    );
    let mid = peaks[fade_blocks / 2];
    let ramps = mid > full * 0.2 && mid < full * 0.8;
    assert!(ramps, "the level ramps over the fade: {peaks:?}");
}

/// A part spawned muted is silent until its `~out` fade ramps to unity.
#[test]
fn spawn_part_muted_is_silent_until_unmuted() {
    use gantz_core::edge::Edge;
    use gantz_core::node::graph::Graph;
    use gantz_plyphon::flatten::{Flat, RefKind, flatten};

    let mut g = Graph::<TestN>::default();
    let s = g.add_node(sinosc());
    let o = g.add_node(TestN::Out(gantz_plyphon::Out::default()));
    g.add_edge(s, o, Edge::new(0.into(), 0.into()));
    let resolve =
        |_: &TestN| -> Option<(gantz_ca::ContentAddr, RefKind, Option<&Graph<TestN>>)> { None };
    let flat: Graph<Flat<&TestN>> = flatten(&|_| None, &g, &resolve).expect("flatten");

    let mut cache = DefCache::new();
    let template = derive_template(&flat, 1, &|_| None, &mut cache).expect("derive");
    let part = instantiate(&template, &cache).into_iter().next().unwrap();
    let wiring = wiring_hash(&part);

    let (mut controller, _nrt, mut world) = plyphon::engine(plyphon::Options {
        sample_rate: 48_000.0,
        output_channels: 1,
        ..plyphon::Options::default()
    });
    let mut state = HeadSynths::default();
    let assets = BufferBlobs::default();
    let entity = entities(1)[0];
    let synth = spawn_part(
        &mut controller,
        &mut state,
        &assets,
        entity,
        part,
        wiring,
        48_000.0,
        None,
        true,
        None,
    )
    .expect("spawn_part");
    let gain = synth.gains[0];
    assert_eq!(
        gain.sink,
        FadeSink::Output,
        "the out's fade is an output gain"
    );

    let rms = render_rms(&mut world, 48_000 / 2);
    assert!(rms < 1e-3, "a muted spawn must be silent: rms={rms}");

    Embedded::new(&mut controller)
        .set_control(synth.node_id, gain.index, 1.0)
        .expect("set_control");
    let rms = render_rms(&mut world, 48_000 / 2);
    assert!(rms > 0.05, "unmuted, the part must sound: rms={rms}");
}

/// A spawn starts each bound param from its node state. The `~out` gain
/// holds a queued `0.0`, as a same-frame `load!` push leaves it. The spawn
/// applies it from the first block and drains the queue, so the part never
/// sounds at its default gain.
#[test]
fn spawn_starts_bound_params_from_node_state() {
    use gantz_core::edge::Edge;
    use gantz_core::node::graph::Graph;
    use gantz_plyphon::flatten::{Flat, RefKind, flatten};

    let mut g = Graph::<TestN>::default();
    let s = g.add_node(sinosc());
    let o = g.add_node(TestN::Out(gantz_plyphon::Out::default()));
    g.add_edge(s, o, Edge::new(0.into(), 0.into()));
    let resolve =
        |_: &TestN| -> Option<(gantz_ca::ContentAddr, RefKind, Option<&Graph<TestN>>)> { None };
    let flat: Graph<Flat<&TestN>> = flatten(&|_| None, &g, &resolve).expect("flatten");
    let mut cache = DefCache::new();
    let template = derive_template(&flat, 1, &|_| None, &mut cache).expect("derive");
    let part = instantiate(&template, &cache).into_iter().next().unwrap();
    let wiring = wiring_hash(&part);

    let mut vm = Engine::new_base();
    vm.register_value(
        gantz_core::ROOT_STATE,
        gantz_core::steel::SteelVal::empty_hashmap(),
    );
    let src = format!(
        "(set! {root} (hash-insert {root} {ix} \
            (hash 'value 0.0 'pending (list (list 0.0 0.0)))))",
        root = gantz_core::ROOT_STATE,
        ix = o.index(),
    );
    vm.run(src).expect("set the gain state");

    let (mut controller, _nrt, mut world) = test_engine();
    let mut state = HeadSynths::default();
    let entity = entities(1)[0];
    let synth = spawn_part(
        &mut controller,
        &mut state,
        &EMPTY_BUFFERS,
        entity,
        part,
        wiring,
        48_000.0,
        None,
        false,
        Some(&mut vm),
    )
    .expect("spawn_part");

    let gain = synth
        .params
        .iter()
        .find(|p| p.node_path == [o.index()])
        .expect("the out's gain slot");
    assert_eq!(gain.last, Some(0.0));
    let out_state = gantz_core::node::state::extract_value(&vm, &[o.index()])
        .expect("state read")
        .expect("state present");
    assert_eq!(
        gantz_plyphon::param::pending_len(&gantz_core::datum::of_steel(&out_state).unwrap()),
        0,
        "the spawn drains the queue",
    );

    let rms = render_rms(&mut world, 48_000 / 4);
    assert!(rms < 1e-3, "the part starts at the queued gain: rms={rms}");
}

/// End-to-end for the descriptor-table nodes. A `~saw -> ~lpf -> ~out`
/// chain spawns through `spawn_part` and sounds, and the filter's keyed
/// cutoff binding drives the running synth via `set_control`. Slamming
/// the cutoff down collapses the saw's energy. Guards the whole
/// `UnitNode` pipeline of derive, keyed `ParamSlot`s and live control with
/// an offline engine.
#[test]
fn unit_chain_sounds_and_keyed_param_controls_it() {
    use gantz_core::edge::Edge;
    use gantz_core::node::graph::Graph;
    use gantz_plyphon::flatten::{Flat, RefKind, flatten};

    let mut g = Graph::<TestN>::default();
    let s = g.add_node(unit("Saw"));
    let f = g.add_node(unit("LPF"));
    let o = g.add_node(TestN::Out(gantz_plyphon::Out::default()));
    g.add_edge(s, f, Edge::new(0.into(), 0.into()));
    g.add_edge(f, o, Edge::new(0.into(), 0.into()));
    let resolve =
        |_: &TestN| -> Option<(gantz_ca::ContentAddr, RefKind, Option<&Graph<TestN>>)> { None };
    let flat: Graph<Flat<&TestN>> = flatten(&|_| None, &g, &resolve).expect("flatten");

    let mut cache = DefCache::new();
    let template = derive_template(&flat, 1, &|_| None, &mut cache).expect("derive");
    let part = instantiate(&template, &cache).into_iter().next().unwrap();
    let wiring = wiring_hash(&part);

    let (mut controller, _nrt, mut world) = plyphon::engine(plyphon::Options {
        sample_rate: 48_000.0,
        output_channels: 1,
        ..plyphon::Options::default()
    });
    let mut state = HeadSynths::default();
    let assets = BufferBlobs::default();
    let entity = entities(1)[0];
    let synth = spawn_part(
        &mut controller,
        &mut state,
        &assets,
        entity,
        part,
        wiring,
        48_000.0,
        None,
        false,
        None,
    )
    .expect("spawn_part");

    // The filter's cutoff arrives as a keyed slot at the LPF's path.
    let cutoff = synth
        .params
        .iter()
        .find(|p| p.node_path == vec![1] && p.key.as_deref() == Some("freq"))
        .expect("the LPF's keyed freq slot");

    // Open at the 440 Hz default, the saw sounds.
    let render = |world: &mut plyphon::World| {
        let mut out = vec![0.0f32; 48_000 / 2];
        for block in out.chunks_mut(64) {
            world.fill(block, 1);
        }
        (out.iter().map(|v| v * v).sum::<f32>() / out.len() as f32).sqrt()
    };
    let open = render(&mut world);
    assert!(open > 0.05, "saw -> lpf -> out must sound: rms={open}");

    // Slam the cutoff to 20 Hz via the keyed slot. The 220 Hz saw all but
    // vanishes behind the 2nd-order low-pass.
    let mut backend = Embedded::new(&mut controller);
    backend
        .set_control(synth.node_id, cutoff.index, 20.0)
        .expect("set_control");
    let _settle = render(&mut world);
    let closed = render(&mut world);
    assert!(
        closed < open * 0.2,
        "closing the keyed cutoff must collapse the output: open={open}, closed={closed}",
    );
}

/// End-to-end. A `~sample -> ~playbuf -> ~out` graph plays an asset and
/// sounds.
#[test]
fn playbuf_sounds_through_out() {
    // An alternating +/-0.5 waveform with nonzero RMS, content-addressed and
    // placed in the store the driver reads.
    let samples = (0..64)
        .map(|i| if i % 2 == 0 { 0.5 } else { -0.5 })
        .collect();
    let audio = gantz_plyphon::AudioAsset::from_interleaved(samples, 1, 48_000.0);
    let addr = audio.addr();
    let bytes = ca::Bytes::from(audio.encode());
    let assets: BufferBlobs = std::iter::once((addr, bytes)).collect();

    let part = playbuf_part(addr);
    let wiring = wiring_hash(&part);

    let (mut controller, _nrt, mut world) = plyphon::engine(plyphon::Options {
        sample_rate: 48_000.0,
        output_channels: 1,
        ..plyphon::Options::default()
    });
    let mut state = HeadSynths::default();
    let entity = entities(1)[0];
    let synth = spawn_part(
        &mut controller,
        &mut state,
        &assets,
        entity,
        part,
        wiring,
        48_000.0,
        None,
        false,
        None,
    )
    .expect("spawn_part");
    // The asset has one refcount, held by this synth.
    let key = BufferKey::Asset(addr);
    assert_eq!(state.held.get(&key).map(|h| h.refcount), Some(1));
    assert_eq!(synth.resources.buffers, vec![key]);

    let mut out = vec![0.0f32; 48_000 / 2];
    for block in out.chunks_mut(64) {
        world.fill(block, 1);
    }
    let rms = (out.iter().map(|v| v * v).sum::<f32>() / out.len() as f32).sqrt();
    assert!(rms > 0.05, "playbuf -> out must sound: rms={rms}");

    let now = Instant::now();
    fade_out(&mut controller, &mut state, entity, synth);
    assert!(state.shared_defs.is_empty());
    sweep(&mut controller, &mut state, now);
    assert_eq!(state.held.len(), 1, "keep the asset through the fade");
    sweep(&mut controller, &mut state, Instant::now() + FADE_GRACE);
    assert!(state.held.is_empty());
}

/// End-to-end looper. A sine records into a `~buffer` through
/// `~recordbuf`, and a `~playbuf` reads the same buffer into `~out`. The
/// writer and the reader are separate parts, so this also checks that
/// both parts bind one scratch buffer.
#[test]
fn recordbuf_and_playbuf_share_a_scratch_buffer() {
    use gantz_core::edge::Edge;
    use gantz_core::node::graph::Graph;
    use gantz_plyphon::flatten::{Flat, RefKind, flatten};

    let socket = |unit: &str, name: &str| {
        let desc = gantz_plyphon::unit_desc(unit).expect("row");
        desc.sockets().position(|i| i.name() == Some(name)).unwrap() as u16
    };
    let mut g = Graph::<TestN>::default();
    let sine = g.add_node(sinosc());
    let buf = g.add_node(TestN::Buffer(gantz_plyphon::Buffer::new(4_800, 1)));
    let rec = g.add_node(unit("RecordBuf"));
    let play = g.add_node(unit("PlayBuf"));
    let out = g.add_node(TestN::Out(gantz_plyphon::Out::default()));
    g.add_edge(
        sine,
        rec,
        Edge::new(0.into(), socket("RecordBuf", "in").into()),
    );
    g.add_edge(
        buf,
        rec,
        Edge::new(0.into(), socket("RecordBuf", "buf").into()),
    );
    g.add_edge(
        buf,
        play,
        Edge::new(0.into(), socket("PlayBuf", "buf").into()),
    );
    g.add_edge(play, out, Edge::new(0.into(), 0.into()));
    let resolve =
        |_: &TestN| -> Option<(gantz_ca::ContentAddr, RefKind, Option<&Graph<TestN>>)> { None };
    let flat: Graph<Flat<&TestN>> = flatten(&|_| None, &g, &resolve).expect("flatten");
    let mut cache = DefCache::new();
    let template = derive_template(&flat, 1, &|_| None, &mut cache).expect("derive");
    let parts = instantiate(&template, &cache);
    assert_eq!(
        parts.len(),
        2,
        "the writer and the reader are separate parts"
    );

    let (mut controller, _nrt, mut world) = plyphon::engine(plyphon::Options {
        sample_rate: 48_000.0,
        output_channels: 1,
        ..plyphon::Options::default()
    });
    let mut state = HeadSynths::default();
    let entity = entities(1)[0];
    let mut synths = Vec::new();
    for part in parts {
        let wiring = wiring_hash(&part);
        let synth = spawn_part(
            &mut controller,
            &mut state,
            &EMPTY_BUFFERS,
            entity,
            part,
            wiring,
            48_000.0,
            None,
            false,
            None,
        )
        .expect("spawn_part");
        synths.push(synth);
    }
    let key = BufferKey::Scratch {
        head: entity,
        path: vec![buf.index()],
        frames: 4_800,
        channels: 1,
        wavetable: false,
    };
    assert_eq!(state.held.len(), 1, "one scratch buffer for both parts");
    assert_eq!(state.held.get(&key).map(|h| h.refcount), Some(2));

    let mut out = vec![0.0f32; 48_000 / 2];
    for block in out.chunks_mut(64) {
        world.fill(block, 1);
    }
    // Skip the first loop of the buffer, while it fills.
    let tail = &out[out.len() / 2..];
    let rms = (tail.iter().map(|v| v * v).sum::<f32>() / tail.len() as f32).sqrt();
    assert!(rms > 0.05, "the recorded sine must play back: rms={rms}");
}

/// A `~buffer` that feeds the table socket of the `reader` unit into
/// `~out`, spawned into a fresh engine. Returns the engine, the driver state, the head, the path of
/// the `~buffer` and a VM with an empty root state.
fn table_head(
    buffer: gantz_plyphon::Buffer,
    reader: &str,
) -> (
    Controller,
    Nrt,
    plyphon::World,
    HeadSynths,
    Entity,
    Vec<usize>,
    Engine,
) {
    use gantz_core::edge::Edge;
    use gantz_core::node::graph::Graph;
    use gantz_plyphon::flatten::{Flat, RefKind, flatten};

    let mut g = Graph::<TestN>::default();
    let buf = g.add_node(TestN::Buffer(buffer));
    let index = g.add_node(unit(reader));
    let out = g.add_node(TestN::Out(gantz_plyphon::Out::default()));
    g.add_edge(buf, index, Edge::new(0.into(), 0.into()));
    g.add_edge(index, out, Edge::new(0.into(), 0.into()));
    let resolve =
        |_: &TestN| -> Option<(gantz_ca::ContentAddr, RefKind, Option<&Graph<TestN>>)> { None };
    let flat: Graph<Flat<&TestN>> = flatten(&|_| None, &g, &resolve).expect("flatten");
    let mut cache = DefCache::new();
    let template = derive_template(&flat, 1, &|_| None, &mut cache).expect("derive");
    let (mut controller, nrt, world) = test_engine();
    let mut state = HeadSynths::default();
    let entity = entities(1)[0];
    for part in instantiate(&template, &cache) {
        let wiring = wiring_hash(&part);
        spawn_part(
            &mut controller,
            &mut state,
            &EMPTY_BUFFERS,
            entity,
            part,
            wiring,
            48_000.0,
            None,
            false,
            None,
        )
        .expect("spawn_part");
    }
    let mut vm = Engine::new_base();
    vm.register_value(
        gantz_core::ROOT_STATE,
        gantz_core::steel::SteelVal::empty_hashmap(),
    );
    let path = vec![buf.index()];
    (controller, nrt, world, state, entity, path, vm)
}

/// Set the table state of the node at `path` to `table`, as the `expr`
/// of a `~buffer` does.
fn set_table(vm: &mut Engine, path: &[usize], table: &str, dirty: bool) {
    let [ix] = path else {
        panic!("a root path");
    };
    let src = format!(
        "(set! {root} (hash-insert {root} {ix} (hash 'table {table} 'dirty {dirty})))",
        root = gantz_core::ROOT_STATE,
        dirty = if dirty { "#t" } else { "#f" },
    );
    vm.run(src).expect("set table state");
}

/// A quarter second of output. The `~out` gain scales it.
fn render(world: &mut plyphon::World) -> Vec<f32> {
    let mut out = vec![0.0f32; 12_032];
    for block in out.chunks_mut(64) {
        world.fill(block, 1);
    }
    out
}

/// The last sample of a quarter second of output, after the fade-in of
/// the part.
fn render_last(world: &mut plyphon::World) -> f32 {
    render(world).last().copied().unwrap_or(0.0)
}

/// A new table reaches a running `~buffer` and `~index` reads it. The
/// write happens only once per table.
#[test]
fn a_new_table_is_written_into_the_buffer() {
    let (mut controller, _nrt, mut world, mut state, entity, path, mut vm) =
        table_head(gantz_plyphon::Buffer::new(4, 1), "Index");
    write_tables(&mut controller, &mut state.held, entity, &mut vm, 48_000.0);
    assert_eq!(render_last(&mut world), 0.0, "no table, a zeroed buffer");
    assert!(state.held.values().all(|h| !h.table_pending));

    set_table(&mut vm, &path, "(list 0.5 0.25)", true);
    write_tables(&mut controller, &mut state.held, entity, &mut vm, 48_000.0);
    let v = render_last(&mut world);
    let gain = gantz_plyphon::Out::DEFAULT_GAIN;
    assert!(
        (v - 0.5 * gain).abs() < 1e-3,
        "index 0 reads the table: {v}"
    );
    assert!(
        !take_dirty(&mut vm, &path),
        "the driver took the dirty flag",
    );
}

/// A new buffer of a node, for example after a shape change, takes the
/// table that the node already holds.
#[test]
fn a_new_buffer_takes_the_existing_table() {
    let (mut controller, _nrt, mut world, mut state, entity, path, mut vm) =
        table_head(gantz_plyphon::Buffer::new(4, 1), "Index");
    set_table(&mut vm, &path, "(list 0.75)", false);
    write_tables(&mut controller, &mut state.held, entity, &mut vm, 48_000.0);
    let v = render_last(&mut world);
    let gain = gantz_plyphon::Out::DEFAULT_GAIN;
    assert!(
        (v - 0.75 * gain).abs() < 1e-3,
        "index 0 reads the table: {v}"
    );
}

/// An invalid table is logged and not written, and not retried.
#[test]
fn an_invalid_table_is_not_written() {
    let (mut controller, _nrt, mut world, mut state, entity, path, mut vm) =
        table_head(gantz_plyphon::Buffer::new(4, 1), "Index");
    set_table(&mut vm, &path, "(list 0.5 'x)", true);
    write_tables(&mut controller, &mut state.held, entity, &mut vm, 48_000.0);
    assert_eq!(render_last(&mut world), 0.0);
    assert!(state.held.values().all(|h| !h.table_pending));
}

/// A sine table in a wavetable `~buffer` makes `~osc` play a sine. Without
/// the conversion, `~osc` would read the plain samples as `(a, b)` pairs.
#[test]
fn a_wavetable_table_plays_through_osc() {
    let buffer = gantz_plyphon::Buffer::new(1_024, 1).with_wavetable(true);
    let (mut controller, _nrt, mut world, mut state, entity, path, mut vm) =
        table_head(buffer, "Osc");
    let sine: Vec<String> = (0..512)
        .map(|i| (std::f64::consts::TAU * i as f64 / 512.0).sin().to_string())
        .collect();
    let table = format!("(list {})", sine.join(" "));
    set_table(&mut vm, &path, &table, true);
    write_tables(&mut controller, &mut state.held, entity, &mut vm, 48_000.0);
    let out = render(&mut world);
    let tail = &out[out.len() / 2..];
    let rms = (tail.iter().map(|v| v * v).sum::<f32>() / tail.len() as f32).sqrt();
    let expected = std::f32::consts::FRAC_1_SQRT_2 * gantz_plyphon::Out::DEFAULT_GAIN;
    assert!(
        (rms - expected).abs() < 1e-2,
        "a full-scale sine: rms={rms}, expected={expected}",
    );
}

/// End-to-end delay tap. A sine writes a `~buffer` delay line through
/// `~deltapwr`, and `~deltaprd` reads it behind the write head into
/// `~out`.
#[test]
fn delay_tap_reads_its_writer() {
    use gantz_core::edge::Edge;
    use gantz_core::node::graph::Graph;
    use gantz_plyphon::flatten::{Flat, RefKind, flatten};

    let socket = |unit: &str, name: &str| {
        let desc = gantz_plyphon::unit_desc(unit).expect("row");
        desc.sockets().position(|i| i.name() == Some(name)).unwrap() as u16
    };
    let mut g = Graph::<TestN>::default();
    let sine = g.add_node(sinosc());
    let buf = g.add_node(TestN::Buffer(gantz_plyphon::Buffer::new(8_192, 1)));
    let wr = g.add_node(unit("DelTapWr"));
    let rd = g.add_node(unit("DelTapRd"));
    let out = g.add_node(TestN::Out(gantz_plyphon::Out::default()));
    g.add_edge(
        sine,
        wr,
        Edge::new(0.into(), socket("DelTapWr", "in").into()),
    );
    g.add_edge(
        buf,
        wr,
        Edge::new(0.into(), socket("DelTapWr", "buf").into()),
    );
    g.add_edge(
        buf,
        rd,
        Edge::new(0.into(), socket("DelTapRd", "buf").into()),
    );
    g.add_edge(
        wr,
        rd,
        Edge::new(0.into(), socket("DelTapRd", "phase").into()),
    );
    g.add_edge(rd, out, Edge::new(0.into(), 0.into()));
    let resolve =
        |_: &TestN| -> Option<(gantz_ca::ContentAddr, RefKind, Option<&Graph<TestN>>)> { None };
    let flat: Graph<Flat<&TestN>> = flatten(&|_| None, &g, &resolve).expect("flatten");
    let mut cache = DefCache::new();
    let template = derive_template(&flat, 1, &|_| None, &mut cache).expect("derive");
    let parts = instantiate(&template, &cache);
    assert_eq!(parts.len(), 1, "the tap pulls its writer into one part");

    let (mut controller, _nrt, mut world) = plyphon::engine(plyphon::Options {
        sample_rate: 48_000.0,
        output_channels: 1,
        ..plyphon::Options::default()
    });
    let mut state = HeadSynths::default();
    let entity = entities(1)[0];
    let part = parts.into_iter().next().unwrap();
    let wiring = wiring_hash(&part);
    let _synth = spawn_part(
        &mut controller,
        &mut state,
        &EMPTY_BUFFERS,
        entity,
        part,
        wiring,
        48_000.0,
        None,
        false,
        None,
    )
    .expect("spawn_part");

    let mut out = vec![0.0f32; 48_000 / 2];
    for block in out.chunks_mut(64) {
        world.fill(block, 1);
    }
    let tail = &out[out.len() / 2..];
    let rms = (tail.iter().map(|v| v * v).sum::<f32>() / tail.len() as f32).sqrt();
    assert!(rms > 0.05, "the delayed sine must sound: rms={rms}");
}

/// A `~sample -> ~playbuf -> ~out` part playing the mono asset at `addr`.
fn playbuf_part(addr: ca::ContentAddr) -> ResolvedPart {
    use gantz_core::edge::Edge;
    use gantz_core::node::graph::Graph;
    use gantz_plyphon::flatten::{Flat, RefKind, flatten};
    let mut g = Graph::<TestN>::default();
    let s = g.add_node(TestN::Sample(gantz_plyphon::Sample::new(
        addr, 1, 64, 48_000.0,
    )));
    let p = g.add_node(unit("PlayBuf"));
    let o = g.add_node(TestN::Out(gantz_plyphon::Out::default()));
    g.add_edge(s, p, Edge::new(0.into(), 0.into()));
    g.add_edge(p, o, Edge::new(0.into(), 0.into()));
    let resolve =
        |_: &TestN| -> Option<(gantz_ca::ContentAddr, RefKind, Option<&Graph<TestN>>)> { None };
    let flat: Graph<Flat<&TestN>> = flatten(&|_| None, &g, &resolve).expect("flatten");
    let mut cache = DefCache::new();
    let template = derive_template(&flat, 1, &|_| None, &mut cache).expect("derive");
    instantiate(&template, &cache).into_iter().next().unwrap()
}

/// A new asset on a `~playbuf` keeps the def, key and sig, because the
/// bufnum is a param. The wiring must differ, or the driver keeps the old
/// synth and buffer.
#[test]
fn asset_swap_changes_the_wiring() {
    let a = playbuf_part(ca::blob_addr(b"asset a"));
    let b = playbuf_part(ca::blob_addr(b"asset b"));
    assert_eq!(a.key, b.key);
    assert_eq!(a.sig, b.sig);
    assert_ne!(wiring_hash(&a), wiring_hash(&b));
    let again = playbuf_part(ca::blob_addr(b"asset a"));
    assert_eq!(wiring_hash(&a), wiring_hash(&again));
}

#[test]
fn failed_compile_releases_the_def_scope_and_buffer() {
    let (assets, addr) = one_asset();
    let mut part = playbuf_part(addr);
    part.monitors.push(ScopeOutBinding {
        node_path: vec![3],
        size: 64,
        channels: 1,
        scope_unit: 0,
        bufnum_param: 0,
    });
    std::sync::Arc::make_mut(&mut part.def).units[0].name = "UnknownUnit".into();
    let name = part.def.name.clone();
    let (mut controller, _nrt, _world) = test_engine();
    let mut state = HeadSynths {
        bufnum_alloc: BufnumAlloc::new(3),
        ..Default::default()
    };

    let result = spawn_part(
        &mut controller,
        &mut state,
        &assets,
        entities(1)[0],
        part,
        0,
        48_000.0,
        None,
        false,
        None,
    );
    assert!(matches!(result, Err(SpawnError::Permanent)));
    assert!(controller.synthdef(&name).is_none());
    assert!(state.shared_defs.is_empty());
    assert!(state.held.is_empty());
    assert_eq!(
        state.bufnum_alloc.alloc(),
        None,
        "both slots are quarantined"
    );
    state
        .bufnum_alloc
        .sweep(Instant::now() + Duration::from_secs(1));
    assert!(state.bufnum_alloc.alloc().is_some());
    assert!(state.bufnum_alloc.alloc().is_some());
}

#[test]
fn buffer_retry_releases_only_the_new_reference() {
    let (assets, addr) = one_asset();
    let mut part = playbuf_part(addr);
    part.buffers.push(gantz_plyphon::BufferBinding {
        node_path: vec![3],
        source: BufferSource::Scratch {
            frames: 64,
            wavetable: false,
        },
        channels: 1,
        bufnum_param: 0,
    });
    let (mut controller, _nrt, _world) = plyphon::engine(plyphon::Options {
        command_capacity: 1,
        ..Default::default()
    });
    let mut state = HeadSynths::default();
    let key = BufferKey::Asset(addr);
    // The first user of this asset fills the command ring. The second user
    // shares the asset but cannot install its scratch buffer.
    let mut refs = Vec::new();
    assert!(matches!(
        resolve_buffer(
            &mut controller,
            &mut state,
            &assets,
            &mut refs,
            key.clone(),
            48_000.0
        ),
        Resolved::Bound(_)
    ));
    let result = spawn_part(
        &mut controller,
        &mut state,
        &assets,
        entities(1)[0],
        part,
        0,
        48_000.0,
        None,
        false,
        None,
    );
    assert!(matches!(result, Err(SpawnError::Transient)));
    assert_eq!(state.held.len(), 1);
    assert_eq!(state.held[&key].refcount, 1);
    assert!(state.shared_defs.is_empty());
}
