//! Reconcile open heads with the running synths and exchange data with the VM.

use crate::alloc::{BufnumAlloc, BusAlloc, BusLease, FADE_GRACE, NodeIds};
use crate::audio::{DspEngine, osc};
use crate::{DspConfig, DspHead};
use bevy_ecs::prelude::*;
use bevy_ecs::system::NonSendMut;
use bevy_gantz::Registry;
use bevy_gantz::head::{HeadRef, HeadVms, OpenHead};
use bevy_gantz_egui::{GraphCache, GuiState};
use gantz_ca as ca;
use gantz_core::node::graph::Graph;
use gantz_core::steel::steel_vm::engine::Engine;
use gantz_plyphon::{
    AddAction, Backend, BufferSource, DefCache, DeriveStatus, Embedded, FadeSink, GainRef,
    ParamBinding, ROOT_GROUP_ID, ResolvedPart, ScopeOutBinding, ToNodeDsp, derive_template,
    describe_parts, flatten_from_registry, flatten_instance_children, instantiate,
};
use plyphon::{Controller, Nrt, StreamConsumer};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

// `std::time::Instant` panics on `wasm32-unknown-unknown`. `web_time::Instant`
// shims it to `performance.now()` there and is plain `std::Instant` on native.
// This clock drives the crossfade fade-out deadlines and the bus-run graveyard.
use web_time::Instant;

#[cfg(test)]
mod tests;

/// The most crossfade-retired synths kept per head. A structural-weight drag
/// respawns every frame, so without a cap fades would pile up faster than they
/// expire. Freeing the oldest early is near-click-free. Its gain has already
/// been decaying for at least a frame.
const MAX_FADING_PER_HEAD: usize = 2;

/// The most times the driver spawns a head's synths again after the engine
/// fails to start one, before it stops until the graph changes. A lasting
/// failure such as a full memory pool would otherwise retry every frame.
const MAX_SPAWN_RETRIES: u32 = 2;

/// The most timestamped param updates scheduled per frame across all heads.
/// The engine's control ring holds 1024 commands and only drains at audio
/// callbacks. This flood guard keeps a burst, such as a huge pattern window
/// or an absurd tick rate, from starving spawns, fades and everything else
/// sharing the ring. Retry missed final values under the same budget.
const MAX_SCHED_PER_FRAME: usize = 256;

/// Frames per chunk in a `~scopeout`'s scope stream. One plyphon block.
const CHUNK_FRAMES: usize = 64;
/// Chunks pre-allocated per `~scopeout` scope stream. About 43 ms of slack at
/// 48 kHz before a bounded overrun drops surplus. That is harmless, as the
/// ring only keeps the last `size` frames.
const NUM_CHUNKS: usize = 32;

/// The audio-buffer blob entries, from content address to canonical encoded
/// PCM. The registry's `dsp.buffer` section entries.
type BufferBlobs = std::collections::BTreeMap<ca::ContentAddr, ca::Bytes>;

/// The empty buffer store, for registries with no `dsp.buffer` section.
static EMPTY_BUFFERS: BufferBlobs = BufferBlobs::new();

/// Per-head synth bookkeeping, plus the global allocators of buffer-table
/// indices and private buses. Records which committed graph produced the
/// installed synthdef and running synth, so a re-derive happens only on
/// change. A NonSend resource, since a `~scopeout`'s scope `StreamConsumer` is
/// `Send` but not `Sync`.
#[derive(Default)]
pub(super) struct HeadSynths {
    heads: HashMap<Entity, HeadParts>,
    pub(super) bus_alloc: BusAlloc,
    /// Allocates buffer table indices for scope streams and held buffers.
    bufnum_alloc: BufnumAlloc,
    /// Allocates the node id of each spawned synth.
    node_ids: NodeIds,
    /// The buffers in the engine's buffer table, by key. Each is installed
    /// once, refcounted per part, and freed when the last reference retires.
    held: HashMap<BufferKey, HeldBuffer>,
    /// Installed synthdef names to `(refcount, structural_sig)`. A def is
    /// installed once per name and reused while its structure is unchanged.
    /// A structural edit with the same name and a different sig re-installs.
    /// The old compiled def retires, but running synths keep it via their own
    /// `Arc`. The refcount frees the def only when its last synth is retired.
    shared_defs: HashMap<String, (usize, u64)>,
    /// Crossfade-retired synths still ramping their gains to zero, freed once
    /// their deadline passes. Entries are pushed in replacement order, oldest
    /// first. Their scope streams ride along. A stream index must not be
    /// re-cued while the old `ScopeOut`, whose bufnum is baked into its def,
    /// can still write it.
    fading: Vec<FadingSynth>,
    /// Child templates shared across heads and frames.
    def_cache: DefCache,
    /// Sweep once after all edits and closures in a frame.
    def_cache_dirty: bool,
}

/// One open head's running synths. One per resolved part, in part-DAG
/// topological order, which is bus writers before their readers and also
/// their node-tree order. Empty when the head's graph has no dsp sink.
struct HeadParts {
    graph: ca::GraphAddr,
    /// Direct child variants from the last successful derivation.
    variants: HashSet<gantz_plyphon::VariantKey>,
    /// Re-run the structural sync next frame even though `graph` is current.
    /// A spawn failed transiently on a full command ring, or the engine
    /// failed to start a synth. See [`drop_failed_synths`]. Already-spawned
    /// parts match by key, sig and wiring and are kept.
    retry: bool,
    parts: Vec<PartSynth>,
    /// The mute applied to the parts' `~out` fade gains.
    muted: bool,
    /// The number of syncs of `graph` in which the engine failed to start a
    /// synth. See [`drop_failed_synths`].
    failures: u32,
}

/// A synth retired by a crossfaded replacement. Its gains have been set to
/// zero, ramping via their own lags, and it is freed once `deadline` passes.
struct FadingSynth {
    /// The head the synth belonged to, for the per-head backlog cap.
    entity: Entity,
    /// The running synth to free at `deadline`.
    node_id: i32,
    /// When the fade has died away and the synth and scopes can be freed.
    deadline: Instant,
    resources: PartResources,
}

/// The slots a part holds from the first spawn command through the end of its fade.
#[derive(Default)]
struct PartResources {
    buses: Vec<BusLease>,
    /// One slot per `~scopeout`. The cued scope stream whose samples the driver
    /// drains into the node's ring state each frame.
    scopes: Vec<ScopeSlot>,
    /// The distinct buffers this synth uses, with one refcount on each. They
    /// are released when the synth is freed, so a crossfade respawn keeps
    /// each buffer and its contents.
    buffers: Vec<BufferKey>,
}

/// A buffer the driver holds in the engine's buffer table.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum BufferKey {
    /// A content-addressed asset, shared by every synth that reads it.
    Asset(ca::ContentAddr),
    /// A zeroed scratch buffer of one buffer source node in one open head.
    /// Paths are head-relative, so the key needs the head. The shape and the
    /// table format are part of the key, so a change gives a new buffer. A
    /// running synth never sees its buffer replaced.
    Scratch {
        head: Entity,
        path: Vec<usize>,
        frames: usize,
        channels: usize,
        wavetable: bool,
    },
}

/// A buffer in the engine's buffer table, and the number of live or fading
/// parts that use it. It is freed at refcount 0.
struct HeldBuffer {
    bufnum: usize,
    refcount: usize,
    /// True when the table of the scratch buffer source must be written into
    /// the buffer. Set for a new scratch buffer and when a new table arrives.
    /// See [`write_tables`].
    table_pending: bool,
}

/// The outcome of [`resolve_buffer`].
enum Resolved {
    /// The buffer is installed at this bufnum.
    Bound(usize),
    /// The buffer cannot be installed, for example a missing asset or a full
    /// table. The part reads `-1` and plays silence.
    Missing,
    /// The command ring was full. The spawn can retry next frame.
    Retry,
}

/// The installed synthdef and running synth for one resolved part of a head.
/// A top-level region, or one instance's spawn of a shared child region.
struct PartSynth {
    /// The part's identity across re-derives, `ResolvedPart::key`. The driver
    /// matches on it for the keep or replace decision.
    key: u64,
    def_name: String,
    node_id: i32,
    /// Structural signature of the running synth's def, excluding param values.
    /// Unchanged across a structural-graph edit means the synth need not respawn.
    sig: u64,
    /// Hash of the part's bus wiring, its keys, widths and params. A wiring
    /// change with an unchanged def, for example an inlet re-routed to another
    /// source, crossfade-respawns rather than live-switching the bus param. An
    /// abrupt bus switch clicks, while the respawn reuses the fade machinery.
    wiring: u64,
    /// One slot per control param, binding a dsp node's state value to its synth
    /// param index, with the last value pushed via `set_control`.
    params: Vec<ParamSlot>,
    resources: PartResources,
    /// The def's driver-owned fade gains, one per sink. Used to fade the synth
    /// in on spawn and out across a crossfaded replacement.
    gains: Vec<GainRef>,
}

/// Binds one synth control param to a dsp node's VM state value.
struct ParamSlot {
    /// The dsp node's path in the graph, where its value lives in VM state.
    node_path: Vec<usize>,
    /// Which of the node's params feeds this slot. `None` drains the node's bare
    /// single-param state. `Some(name)` drains the `name`d sub-map of its keyed
    /// state. See `gantz_plyphon::param`.
    key: Option<String>,
    /// The param's index within the synth.
    index: usize,
    /// The last accepted final value. `None` if the synth state is unknown.
    last: Option<f32>,
    /// Retry the current VM value at this time if no new automation arrives.
    /// An immediate retry could run before an already queued intermediate value.
    retry_at: Option<u64>,
}

/// A `~scopeout`'s live scope stream. Every sample of its dsp input arrives
/// here via plyphon `ScopeOut` and `cue_scope`, for the driver to append into
/// the node's rings.
struct ScopeSlot {
    /// The `~scopeout` node's path in the graph, where its ring state lives.
    node_path: Vec<usize>,
    /// Each per-channel ring's length in frames.
    size: usize,
    /// The number of interleaved channels the stream carries, `cue_scope`'s
    /// width. The tapped signal's width, inferred at derive time.
    channels: usize,
    /// The cued scope-stream index. A global recording-slot id, baked into the
    /// def's `ScopeOut` and freed on teardown.
    index: usize,
    /// The consumer the driver drains each frame with `pop_filled` and `recycle`.
    consumer: StreamConsumer,
}

/// Reconcile changed graphs and exchange controls and samples after `VmSet`
/// and `EntrypointSet`. A missing graph in the cache leaves its synths alone.
pub(super) fn drive_synths(
    registry: Res<Registry>,
    reified: Res<GraphCache>,
    dsp: Option<NonSendMut<DspEngine>>,
    dsp_config: Res<DspConfig>,
    gui_state: Res<GuiState>,
    mut enabled_applied: Local<Option<bool>>,
    state: NonSendMut<HeadSynths>,
    mut vms: NonSendMut<HeadVms>,
    heads: Query<(Entity, &HeadRef), With<OpenHead>>,
    mut scope_samples: Local<Vec<f32>>,
    mut cmds: Commands,
) {
    let Some(dsp) = dsp else {
        return;
    };
    let dsp = dsp.into_inner();
    let state = state.into_inner();

    // Apply the enable toggle by pausing or playing the output stream on change.
    if *enabled_applied != Some(dsp_config.0.enabled) {
        dsp.set_enabled(dsp_config.0.enabled);
        *enabled_applied = Some(dsp_config.0.enabled);
    }

    process_engine_events(dsp, state, &mut cmds);
    let lead = dsp_config.0.sched_lead.as_secs_f64();
    let mut sched_budget = MAX_SCHED_PER_FRAME;
    let mut sched_dropped = 0;

    for (entity, head_ref) in heads.iter() {
        let Some(graph_ca) = registry.head_commit(&head_ref.0).map(|c| c.graph) else {
            continue;
        };
        let Some(graph) = reified.get(&graph_ca) else {
            continue;
        };
        let muted = gui_state
            .0
            .open_heads
            .get(&head_ref.0)
            .is_some_and(|s| s.muted);

        let mut vm = vms.get_mut(&entity);
        let stale = state
            .heads
            .get(&entity)
            .is_none_or(|h| h.graph != graph_ca || h.retry);
        if stale {
            let snapshot = sync_graph(
                dsp,
                state,
                buffer_blobs(&registry),
                entity,
                graph_ca,
                graph,
                &reified,
                muted,
                vm.as_deref_mut(),
            );
            cmds.entity(entity).insert(snapshot);
        }

        let Some(head) = state.heads.get_mut(&entity) else {
            continue;
        };
        sync_mute(&mut dsp.controller, head, muted);
        let Some(vm) = vm else {
            continue;
        };
        for synth in &mut head.parts {
            sched_dropped += sync_params(&mut dsp.controller, synth, vm, lead, &mut sched_budget);
            sync_scopes(&mut synth.resources.scopes, vm, &mut scope_samples);
        }
        write_tables(
            &mut dsp.controller,
            &mut state.held,
            entity,
            vm,
            dsp.sample_rate,
        );
    }

    if sched_dropped > 0 {
        log::warn!(
            "bevy_gantz_plyphon: dropped {sched_dropped} timestamped param \
             updates (budget {MAX_SCHED_PER_FRAME}/frame)",
        );
    }

    let closed: Vec<_> = state
        .heads
        .keys()
        .copied()
        .filter(|&e| !heads.contains(e))
        .collect();
    for entity in closed {
        retire_head(&mut dsp.controller, state, entity);
    }
    sweep(&mut dsp.controller, state, Instant::now());
}

fn process_engine_events(dsp: &mut DspEngine, state: &mut HeadSynths, cmds: &mut Commands) {
    // Tick NRT cleanup off the audio thread. Drops freed synths and surfaces
    // events.
    dsp.nrt.process();
    let failed = poll_failed_synths(&mut dsp.nrt);
    for entity in drop_failed_synths(&mut dsp.controller, state, &failed) {
        let msg = format!(
            "the engine could not start a synth after {} tries. Its memory \
             pool or node tree can be full",
            MAX_SPAWN_RETRIES + 1,
        );
        log::error!("bevy_gantz_plyphon: {msg}");
        cmds.entity(entity).insert(DspHead {
            status: DeriveStatus::SpawnError(msg.clone()),
            outputs: 0,
            view: msg.into(),
            shapes: Default::default(),
        });
    }
    // Drop retired compiled defs once the audio thread is done with them.
    // Frees without a follow-up install would otherwise linger in `retiring`.
    dsp.controller.reap_retired_defs();
}

/// Flatten nested graphs on a new commit or a retry. Keep the previous
/// synths if a reference cannot be resolved.
fn sync_graph(
    dsp: &mut DspEngine,
    state: &mut HeadSynths,
    assets: &BufferBlobs,
    entity: Entity,
    graph_ca: ca::GraphAddr,
    graph: &Graph<gantz_egui::node::DynNode>,
    reified: &GraphCache,
    muted: bool,
    vm: Option<&mut Engine>,
) -> DspHead {
    let flat_children = flatten_from_registry(graph, reified).and_then(|flat| {
        let children = flatten_instance_children(&flat, reified)?;
        Ok((flat, children))
    });
    match flat_children {
        Ok((flat, children)) => structural_sync(
            &mut dsp.controller,
            state,
            assets,
            entity,
            graph_ca,
            &flat,
            &children,
            dsp.out_channels,
            dsp.sample_rate,
            muted,
            vm,
        ),
        Err(e) => {
            log::error!(
                "bevy_gantz_plyphon: flattening nested graphs failed ({e}), \
                 keeping the previous synths"
            );
            park_head(state, entity, graph_ca);
            DspHead {
                status: DeriveStatus::FlattenError(e.to_string()),
                outputs: 0,
                view: format!("{e} - keeping the previous synths").into(),
                shapes: Default::default(),
            }
        }
    }
}

/// Send inspector edits immediately. Schedule automation at its original
/// spacing with a single command budget shared by all heads.
fn sync_params(
    controller: &mut Controller,
    synth: &mut PartSynth,
    vm: &mut Engine,
    lead: f64,
    budget: &mut usize,
) -> usize {
    let node_id = synth.node_id;
    let mut backend = Embedded::new(controller);
    let mut dropped = 0;
    for slot in &mut synth.params {
        let Some((value, pending)) = drain_bound(vm, &slot.node_path, slot.key.as_deref()) else {
            continue;
        };
        let value = value as f32;
        let mut batch: Vec<_> = pending
            .into_iter()
            .map(|(t, v)| (osc(t + lead), v as f32))
            .collect();
        if batch.is_empty()
            && let Some(when) = slot.retry_at
        {
            if *budget == 0 {
                continue;
            }
            batch.push((when, value));
        }
        if let Some(&(when, final_value)) = batch.last() {
            let report = gantz_plyphon::backend::schedule_batch_report(
                &mut backend,
                node_id,
                slot.index,
                &batch,
                budget,
            );
            dropped += report.dropped;
            slot.last = report.final_accepted.then_some(final_value);
            slot.retry_at = (!report.final_accepted).then_some(when);
        } else if slot.last.map(f32::to_bits) != Some(value.to_bits()) {
            match backend.set_control(node_id, slot.index, value) {
                Ok(()) => slot.last = Some(value),
                Err(e) => log::error!("bevy_gantz_plyphon: set_control failed: {e:?}"),
            }
        }
    }
    dropped
}

/// Recycle filled chunks before appending the interleaved samples to the VM rings.
fn sync_scopes(scopes: &mut [ScopeSlot], vm: &mut Engine, samples: &mut Vec<f32>) {
    for scope in scopes {
        samples.clear();
        while let Some(chunk) = scope.consumer.pop_filled() {
            samples.extend_from_slice(chunk.filled_samples());
            scope.consumer.recycle(chunk);
        }
        if !samples.is_empty() {
            gantz_plyphon::monitor::push_ring(
                vm,
                &scope.node_path,
                samples,
                scope.size,
                scope.channels,
            );
        }
    }
}

fn retire_head(controller: &mut Controller, state: &mut HeadSynths, entity: Entity) {
    if let Some(head) = state.heads.remove(&entity) {
        state.def_cache_dirty = true;
        for synth in head.parts {
            fade_out(controller, state, entity, synth);
        }
    }
}

fn sweep(controller: &mut Controller, state: &mut HeadSynths, now: Instant) {
    for f in expire_fades(&mut state.fading, now) {
        free_synth(controller, state, f, now);
    }
    state.bus_alloc.sweep(now);
    state.bufnum_alloc.sweep(now);
    if std::mem::take(&mut state.def_cache_dirty) {
        let roots = state.heads.values().flat_map(|head| &head.variants);
        state.def_cache.retain_reachable(roots);
    }
}

/// Read a bound param's current value and drain its queued `(time, value)`
/// updates, oldest first, from the node state at `node_path`. `key` names the
/// param within keyed state. See [`gantz_plyphon::param`].
fn drain_bound(
    vm: &mut Engine,
    node_path: &[usize],
    key: Option<&str>,
) -> Option<(f64, Vec<(f64, f64)>)> {
    match key {
        None => gantz_plyphon::param::drain_param(vm, node_path),
        Some(key) => gantz_plyphon::param::drain_param_keyed(vm, node_path, key),
    }
}

/// Drain the engine's events. Returns the node ids of the synths it failed to
/// start and drops the other events.
fn poll_failed_synths(nrt: &mut Nrt) -> Vec<i32> {
    std::iter::from_fn(|| nrt.poll())
        .filter_map(|event| match event {
            plyphon::Event::SynthFailed { id } => Some(id),
            _ => None,
        })
        .collect()
}

/// Drop each synth that the engine failed to start, by node id, from its head.
/// For example, the engine's memory pool was full. No free is sent, since the
/// node never existed. Release its resources immediately. A failed synth
/// that was already replaced is left to its fade.
///
/// Each head with a dropped part respawns it next frame through a structural
/// sync, at most [`MAX_SPAWN_RETRIES`] times per graph. Returns the heads that
/// ran out of retries. They stay parked until their graph changes.
fn drop_failed_synths(
    controller: &mut Controller,
    state: &mut HeadSynths,
    failed: &[i32],
) -> Vec<Entity> {
    if failed.is_empty() {
        return Vec::new();
    }
    let mut failed_heads: Vec<Entity> = Vec::new();
    for &id in failed {
        let found = state.heads.iter_mut().find_map(|(&entity, head)| {
            let ix = head.parts.iter().position(|p| p.node_id == id)?;
            Some((entity, head.parts.remove(ix)))
        });
        let Some((entity, part)) = found else {
            continue;
        };
        release_def(controller, &mut state.shared_defs, &part.def_name);
        free_resources(controller, state, part.resources, None);
        if !failed_heads.contains(&entity) {
            failed_heads.push(entity);
        }
    }
    // Parts of one sync that fail together count as one failure.
    failed_heads.retain(|entity| {
        let head = state.heads.get_mut(entity).expect("found above");
        head.failures += 1;
        head.retry = head.failures <= MAX_SPAWN_RETRIES;
        !head.retry
    });
    failed_heads
}

/// Split the fade backlog. Drains and returns the entries due for freeing.
/// Those past their deadline, plus the oldest entries of any head whose
/// backlog exceeds [`MAX_FADING_PER_HEAD`]. Entries are pushed in replacement
/// order, so a structural-weight drag that respawns every frame retires its
/// pile-up early. Near-click-free, as their gains have already been decaying.
fn expire_fades(fading: &mut Vec<FadingSynth>, now: Instant) -> Vec<FadingSynth> {
    let mut backlog: HashMap<Entity, usize> = HashMap::new();
    for f in fading.iter() {
        *backlog.entry(f.entity).or_default() += 1;
    }
    fading
        .extract_if(.., |f| {
            let count = backlog.get_mut(&f.entity).expect("counted above");
            let due = f.deadline <= now || *count > MAX_FADING_PER_HEAD;
            if due {
                *count -= 1;
            }
            due
        })
        .collect()
}

/// Hold `head`'s `~out` fade gains at zero when `muted`, else at unity, and
/// record it. A no-op when already applied. Spawns honour the mute on their
/// own, so a re-send to them is harmless.
fn sync_mute(controller: &mut Controller, head: &mut HeadParts, muted: bool) {
    if head.muted == muted {
        return;
    }
    let level = if muted { 0.0 } else { 1.0 };
    let mut backend = Embedded::new(controller);
    for synth in &head.parts {
        for g in synth.gains.iter().filter(|g| g.sink == FadeSink::Output) {
            if let Err(e) = backend.set_control(synth.node_id, g.index, level) {
                log::error!("bevy_gantz_plyphon: mute set_control failed: {e:?}");
            }
        }
    }
    head.muted = muted;
}

/// Park `entity` at `graph_ca` without touching its running synths, so an
/// unactionable commit, such as a flatten or derive error, is not retried and
/// its error not re-logged every frame.
fn park_head(state: &mut HeadSynths, entity: Entity, graph_ca: ca::GraphAddr) {
    match state.heads.get_mut(&entity) {
        Some(head) => head.graph = graph_ca,
        None => {
            state.heads.insert(
                entity,
                HeadParts {
                    graph: graph_ca,
                    variants: HashSet::new(),
                    retry: false,
                    parts: Vec::new(),
                    muted: false,
                    failures: 0,
                },
            );
        }
    }
}

/// The registry's audio-buffer blob entries, or the empty store when the
/// `dsp.buffer` section is absent.
fn buffer_blobs(reg: &ca::Registry) -> &BufferBlobs {
    reg.blobs()
        .get(gantz_plyphon::BUFFER_SECTION)
        .map(|store| &store.entries)
        .unwrap_or(&EMPTY_BUFFERS)
}

/// Re-derive `entity`'s per-region synthdefs and reconcile them with the running
/// synths. A region whose key and structural signature both match keeps its
/// synth untouched, so its unit state such as oscillator phase and delay lines
/// survives exactly. A changed region is crossfade-replaced. A disappeared
/// region fades out. Every signature is computed on the final def. Bus
/// indices, `ScopeOut` bufnums and fade defaults are all no-lag control params
/// or baked defaults excluded from `structural_sig`. A re-derive of the same
/// graph therefore never spuriously respawns, and the driver never mutates a
/// def copy.
///
/// A replacement fades in from its first block through the `Line` in each of
/// its fade gains, while the old synth's fades ramp to zero ahead of a
/// deferred free. The overlap is the crossfade. On a bus, `Out` sums the two
/// ramps. Placement follows the region DAG. A spawned synth lands `Before` the
/// first kept synth later in topo order, else at the tail. Bus readers hear only writers
/// computed earlier in the node tree. On install or spawn failure the old
/// synth is left playing, which is better than going silent.
///
/// A spawn while `muted` stays silent. Kept synths keep the mute recorded on
/// the head until [`sync_mute`] ramps them.
///
/// Each spawn starts from the bound params' current values in `vm`. See
/// [`spawn_part`].
///
/// Returns the sync's outcome as the head's [`DspHead`], for the GUI.
fn structural_sync<N>(
    controller: &mut Controller,
    state: &mut HeadSynths,
    assets: &BufferBlobs,
    entity: Entity,
    graph_ca: ca::GraphAddr,
    graph: &Graph<gantz_plyphon::Flat<N>>,
    children: &HashMap<gantz_ca::ContentAddr, Graph<gantz_plyphon::Flat<N>>>,
    out_channels: usize,
    sample_rate: f64,
    muted: bool,
    mut vm: Option<&mut Engine>,
) -> DspHead
where
    N: ToNodeDsp,
{
    let now = Instant::now();
    let resolve = |ca: &gantz_ca::ContentAddr| children.get(ca);
    // A failed derivation may already have cached some children.
    state.def_cache_dirty = true;
    let template_result = derive_template(graph, out_channels, &resolve, &mut state.def_cache);
    log::debug!("Derived synthdef template ({:?})", now.elapsed());
    let (mut derived, variants) = match template_result {
        Ok(template) => (
            instantiate(&template, &state.def_cache),
            template.child_variants().cloned().collect(),
        ),
        // No dsp sink to root any synthdef at. Fade every region out. Freeing
        // the defs now is safe, since a fading synth holds its own compiled copy.
        Err(gantz_plyphon::DeriveError::NoSink) => {
            retire_head(controller, state, entity);
            // An empty entry parks the head at this graph address so sinkless
            // graphs do not re-derive every frame.
            state.heads.insert(
                entity,
                HeadParts {
                    graph: graph_ca,
                    variants: HashSet::new(),
                    retry: false,
                    parts: Vec::new(),
                    muted,
                    failures: 0,
                },
            );
            return DspHead {
                status: DeriveStatus::Silent,
                outputs: 0,
                view: "no dsp sink (`~out` / `~scopeout`) - silent".into(),
                shapes: Default::default(),
            };
        }
        // A part cycle or an instanced-reference failure. A part cycle means
        // `~bus` regions or instances with no runnable writer-before-reader
        // order. Keep the previous synths and park the head so the error logs
        // once per commit rather than every frame.
        Err(e) => {
            log::error!("bevy_gantz_plyphon: {e}, keeping the previous synths");
            park_head(state, entity, graph_ca);
            return DspHead {
                status: DeriveStatus::DeriveError(e.to_string()),
                outputs: 0,
                view: format!("{e} - keeping the previous synths").into(),
                shapes: Default::default(),
            };
        }
    };

    let snapshot = describe_head(&mut derived);
    let prev = state.heads.remove(&entity);
    let prev_muted = prev.as_ref().map_or(muted, |h| h.muted);
    // A retry of the same graph keeps counting failed spawns. A new graph
    // starts again from zero.
    let failures = prev
        .as_ref()
        .filter(|h| h.graph == graph_ca)
        .map_or(0, |h| h.failures);
    let mut prev = prev.map(|h| h.parts).unwrap_or_default();
    let plans = plan_parts(derived, &mut prev);
    // Parts that disappeared entirely fade out and free their defs.
    for old in prev {
        fade_out(controller, state, entity, old);
    }

    let mut parts: Vec<PartSynth> = Vec::with_capacity(plans.len());
    let mut transient_failure = false;
    for plan in plans {
        match plan {
            Plan::Keep(synth) => parts.push(synth),
            Plan::Spawn {
                part,
                wiring,
                old,
                anchor,
            } => {
                match spawn_part(
                    controller,
                    state,
                    assets,
                    entity,
                    part,
                    wiring,
                    sample_rate,
                    anchor,
                    muted,
                    vm.as_deref_mut(),
                ) {
                    Ok(synth) => {
                        if let Some(old) = old {
                            fade_out(controller, state, entity, old);
                        }
                        parts.push(synth);
                    }
                    // Keep the previous synth playing if the replacement failed.
                    Err(e) => {
                        transient_failure |= matches!(e, SpawnError::Transient);
                        parts.extend(old);
                    }
                }
            }
        }
    }
    state.heads.insert(
        entity,
        HeadParts {
            graph: graph_ca,
            variants,
            retry: transient_failure,
            parts,
            muted: prev_muted,
            failures,
        },
    );

    snapshot
}

/// Move the absolute port paths into the GUI snapshot before consuming the parts.
fn describe_head(derived: &mut [ResolvedPart]) -> DspHead {
    let view = describe_parts(derived).into();
    let shapes = derived
        .iter_mut()
        .flat_map(|part| std::mem::take(&mut part.shapes))
        .collect();
    let outputs = derived
        .iter()
        .flat_map(|r| &r.gains)
        .filter(|g| g.sink == FadeSink::Output)
        .count();
    DspHead {
        status: DeriveStatus::Ok {
            parts: derived.len(),
        },
        outputs,
        view,
        shapes: std::sync::Arc::new(shapes),
    }
}

enum Plan {
    Keep(PartSynth),
    Spawn {
        part: ResolvedPart,
        wiring: u64,
        old: Option<PartSynth>,
        anchor: Option<i32>,
    },
}

/// Match each part to its previous synth. Leave disappeared synths in `prev`
/// for retirement in their original order.
fn plan_parts(derived: Vec<ResolvedPart>, prev: &mut Vec<PartSynth>) -> Vec<Plan> {
    let mut plans = Vec::with_capacity(derived.len());
    for part in derived {
        let wiring = wiring_hash(&part);
        let old = prev
            .iter()
            .position(|p| p.key == part.key)
            .map(|i| prev.remove(i));
        match old {
            Some(mut synth) if synth.sig == part.sig && synth.wiring == wiring => {
                // A ring size edit leaves the structure unchanged. A channel count edit cannot.
                let scopes = &mut synth.resources.scopes;
                for monitor in &part.monitors {
                    if let Some(slot) = scopes.iter_mut().find(|s| s.node_path == monitor.node_path)
                    {
                        slot.size = monitor.size;
                        debug_assert_eq!(slot.channels, monitor.channels);
                    }
                }
                plans.push(Plan::Keep(synth));
            }
            old => plans.push(Plan::Spawn {
                part,
                wiring,
                old,
                anchor: None,
            }),
        }
    }

    // Spawn before the next kept synth in topological order. Consecutive
    // spawns share an anchor and retain their writer-before-reader order.
    let mut next = None;
    for plan in plans.iter_mut().rev() {
        match plan {
            Plan::Keep(synth) => next = Some(synth.node_id),
            Plan::Spawn { anchor, .. } => *anchor = next,
        }
    }
    plans
}

/// Why a part failed to spawn.
#[derive(Debug)]
enum SpawnError {
    /// The command ring was momentarily full. Retrying next frame converges.
    Transient,
    /// Anything else, such as bus exhaustion or an install or build failure.
    /// Retrying without an edit would fail identically, so the head parks.
    Permanent,
}

/// Hash of a part's bus and buffer wiring. Every bus read and write's key,
/// width and param, and every buffer binding. Combined with the def's
/// structural sig for the keep or replace decision. A re-route that keeps
/// the def, for example an instance inlet fed from a different source, still
/// respawns, crossfading onto the new buses. A new buffer also respawns.
fn wiring_hash(part: &ResolvedPart) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    for b in &part.bus_reads {
        (0u8, &b.key, b.channels, b.param).hash(&mut h);
    }
    for b in &part.bus_writes {
        (1u8, &b.key, b.channels, b.param).hash(&mut h);
    }
    for b in &part.buffers {
        (2u8, &b.node_path, &b.source, b.channels, b.bufnum_param).hash(&mut h);
    }
    h.finish()
}

/// Cue scope streams and allocate buses so their indices are known, then
/// install and spawn one part's def. It spawns `Before` the given anchor when
/// present, else at the root group's tail. The synth fades in from its first
/// block through the `Line` in each fade gain. The spawn carries the bus
/// indices, scope bufnums, bufnums and unbound fade params in one batch, so
/// all are in place before the synth's first block. While `muted`, the `~out`
/// fade params stay at their silent `0.0` default.
///
/// The batch also carries each bound param's current value from node state
/// in `vm`, so the synth's first block and its units' init see it. Updates
/// queued before the spawn are in the synth's past, so they collapse to that
/// value. Without a VM, bound params start at their def defaults until the
/// param sync sends them.
///
/// On failure, cleans up after itself and reports whether retrying next frame
/// can converge. See [`SpawnError`].
fn spawn_part(
    controller: &mut Controller,
    state: &mut HeadSynths,
    assets: &BufferBlobs,
    entity: Entity,
    part: ResolvedPart,
    wiring: u64,
    sample_rate: f64,
    anchor: Option<i32>,
    muted: bool,
    vm: Option<&mut Engine>,
) -> Result<PartSynth, SpawnError> {
    let now = Instant::now();
    let mut controls = Vec::new();
    let mut resources = PartResources::default();
    let start = || {
        for binding in part.bus_writes.into_iter().chain(part.bus_reads) {
            let Some(lease) = state
                .bus_alloc
                .acquire(entity, binding.key, binding.channels)
            else {
                log::error!("bevy_gantz_plyphon: private audio buses exhausted. Part not spawned");
                return Err(SpawnError::Permanent);
            };
            controls.push((binding.param, lease.start as f32));
            resources.buses.push(lease);
        }
        for monitor in part.monitors {
            let param = monitor.bufnum_param;
            if let Some(scope) = cue_scope(
                controller,
                &mut state.bufnum_alloc,
                monitor,
                sample_rate,
                now,
            ) {
                controls.push((param, scope.index as f32));
                resources.scopes.push(scope);
            }
        }
        for binding in part.buffers {
            let key = match binding.source {
                BufferSource::Asset(asset) => BufferKey::Asset(asset),
                BufferSource::Scratch { frames, wavetable } => BufferKey::Scratch {
                    head: entity,
                    path: binding.node_path,
                    frames,
                    channels: binding.channels,
                    wavetable,
                },
            };
            let value = match resolve_buffer(
                controller,
                state,
                assets,
                &mut resources.buffers,
                key,
                sample_rate,
            ) {
                Resolved::Bound(bufnum) => bufnum as f32,
                Resolved::Missing => -1.0,
                Resolved::Retry => return Err(SpawnError::Transient),
            };
            controls.push((binding.bufnum_param, value));
        }
        acquire_def(controller, &mut state.shared_defs, &part.def, part.sig)?;
        let params = initial_params(part.params, &part.gains, muted, vm, &mut controls);
        let node_id = state.node_ids.alloc();
        let (target, action) = match anchor {
            Some(node) => (node, AddAction::Before),
            None => (ROOT_GROUP_ID, AddAction::Tail),
        };
        if let Err(e) =
            Embedded::new(controller).spawn(node_id, &part.def.name, target, action, &controls)
        {
            log::error!("bevy_gantz_plyphon: synth spawn failed: {e:?}");
            release_def(controller, &mut state.shared_defs, &part.def.name);
            return Err(match e {
                gantz_plyphon::BackendError::QueueFull => SpawnError::Transient,
                _ => SpawnError::Permanent,
            });
        }
        Ok((node_id, params))
    };
    match start() {
        Ok((node_id, params)) => Ok(PartSynth {
            key: part.key,
            def_name: part.def.name.clone(),
            node_id,
            sig: part.sig,
            wiring,
            params,
            resources,
            gains: part.gains,
        }),
        Err(error) => {
            free_resources(controller, state, resources, None);
            Err(error)
        }
    }
}

/// A monitor without a slot keeps its bufnum at zero and writes nowhere.
fn cue_scope(
    controller: &mut Controller,
    alloc: &mut BufnumAlloc,
    monitor: ScopeOutBinding,
    sample_rate: f64,
    now: Instant,
) -> Option<ScopeSlot> {
    let index = alloc.alloc()?;
    let channels = monitor.channels.max(1);
    match controller.cue_scope(index, channels, sample_rate, CHUNK_FRAMES, NUM_CHUNKS) {
        Ok(consumer) => Some(ScopeSlot {
            node_path: monitor.node_path,
            size: monitor.size,
            channels,
            index,
            consumer,
        }),
        Err(e) => {
            log::error!("bevy_gantz_plyphon: cue_scope failed: {e:?}");
            alloc.free(index, now);
            None
        }
    }
}

/// A structural edit can change the def under a stable name. Running synths
/// keep their compiled copy while new spawns use the replacement.
fn acquire_def(
    controller: &mut Controller,
    shared_defs: &mut HashMap<String, (usize, u64)>,
    def: &plyphon::synthdef::SynthDef,
    sig: u64,
) -> Result<(), SpawnError> {
    let existing = shared_defs.get_mut(&def.name);
    if existing.as_ref().is_none_or(|entry| entry.1 != sig) {
        Embedded::new(controller)
            .install_synthdef(def.clone())
            .map_err(|e| {
                log::error!("bevy_gantz_plyphon: synthdef install failed: {e:?}");
                SpawnError::Permanent
            })?;
    }
    if let Some((count, installed)) = existing {
        *count += 1;
        *installed = sig;
    } else {
        shared_defs.insert(def.name.clone(), (1, sig));
    }
    Ok(())
}

fn initial_params(
    params: Vec<ParamBinding>,
    gains: &[GainRef],
    muted: bool,
    mut vm: Option<&mut Engine>,
    controls: &mut Vec<(usize, f32)>,
) -> Vec<ParamSlot> {
    // The bound params at their current node state values.
    let params: Vec<ParamSlot> = params
        .into_iter()
        .map(|b| {
            let last = vm
                .as_deref_mut()
                .and_then(|vm| drain_bound(vm, &b.node_path, b.key.as_deref()))
                .map(|(value, _)| value as f32);
            if let Some(value) = last {
                controls.push((b.index, value));
            }
            ParamSlot {
                node_path: b.node_path,
                key: b.key,
                index: b.index,
                last,
                retry_at: None,
            }
        })
        .collect();
    // The unbound fade params at unity. The fade lines ramp the synth in from
    // its first block.
    for g in gains {
        let held_muted = muted && g.sink == FadeSink::Output;
        if !held_muted && !params.iter().any(|p| p.index == g.index) {
            controls.push((g.index, 1.0));
        }
    }
    params
}

/// Begin fading `synth` out. Ramp every gain to zero, each through its own lag,
/// and queue the synth with its cued scope streams for a deferred free once
/// the slowest ramp has died away. A synth with no gains, for example a
/// monitor-only one, has no audible output to de-click and is freed
/// immediately.
fn fade_out(controller: &mut Controller, state: &mut HeadSynths, entity: Entity, synth: PartSynth) {
    let mut backend = Embedded::new(controller);
    let mut max_lag = 0.0f32;
    for g in &synth.gains {
        max_lag = max_lag.max(g.lag);
        if let Err(e) = backend.set_control(synth.node_id, g.index, 0.0) {
            log::error!("bevy_gantz_plyphon: fade-out set_control failed: {e:?}");
        }
    }
    let now = Instant::now();
    let mut fading = FadingSynth {
        entity,
        node_id: synth.node_id,
        deadline: now,
        resources: synth.resources,
    };
    if synth.gains.is_empty() {
        free_synth(controller, state, fading, now);
    } else {
        fading.deadline += FADE_GRACE.max(Duration::from_secs_f32(max_lag));
        state.fading.push(fading);
    }
    // A fading synth holds its own compiled def until the node is freed.
    release_def(controller, &mut state.shared_defs, &synth.def_name);
}

/// Keep all bindings until the command ring accepts the free.
fn free_synth(
    controller: &mut Controller,
    state: &mut HeadSynths,
    mut synth: FadingSynth,
    now: Instant,
) {
    if Embedded::new(controller).free_node(synth.node_id).is_err() {
        synth.deadline = now;
        state.fading.push(synth);
        return;
    }
    free_resources(controller, state, synth.resources, Some(now));
}

fn free_resources(
    controller: &mut Controller,
    state: &mut HeadSynths,
    resources: PartResources,
    retired_at: Option<Instant>,
) {
    let now = retired_at.unwrap_or_else(Instant::now);
    state.bus_alloc.release(resources.buses, retired_at);
    for scope in resources.scopes {
        let _ = controller.close_recording(scope.index);
        state.bufnum_alloc.free(scope.index, now);
    }
    free_buffers(controller, state, &resources.buffers, now);
}

/// Install the buffer at `key` if needed, take a refcount for the spawning
/// part, and return its bufnum. On first use, an asset is decoded from its
/// blob and a scratch buffer is created zeroed.
///
/// `part_buffers` holds the buffers that the part already has a refcount on.
/// Two nodes of one part that read the same buffer take only one refcount.
fn resolve_buffer(
    controller: &mut Controller,
    state: &mut HeadSynths,
    assets: &BufferBlobs,
    part_buffers: &mut Vec<BufferKey>,
    key: BufferKey,
    sample_rate: f64,
) -> Resolved {
    if let Some(held) = state.held.get_mut(&key) {
        let bufnum = held.bufnum;
        if !part_buffers.contains(&key) {
            held.refcount += 1;
            part_buffers.push(key);
        }
        return Resolved::Bound(bufnum);
    }
    let buffer = match &key {
        BufferKey::Asset(asset) => {
            let Some(blob) = assets.get(asset) else {
                log::error!(
                    "bevy_gantz_plyphon: asset {asset} not in the registry; playing silence"
                );
                return Resolved::Missing;
            };
            match gantz_plyphon::AudioAsset::decode(blob.as_ref()) {
                Ok(audio) => plyphon::Buffer::from(audio),
                Err(e) => {
                    log::error!("bevy_gantz_plyphon: asset {asset} decode failed: {e}");
                    return Resolved::Missing;
                }
            }
        }
        BufferKey::Scratch {
            frames, channels, ..
        } => plyphon::Buffer::zeroed(*frames, *channels, sample_rate),
    };
    let Some(bufnum) = state.bufnum_alloc.alloc() else {
        return Resolved::Missing;
    };
    if let Err(e) = controller.buffer_set(bufnum, Box::new(buffer)) {
        log::error!("bevy_gantz_plyphon: buffer_set failed for {key:?}: {e:?}");
        state.bufnum_alloc.free(bufnum, Instant::now());
        return Resolved::Retry;
    }
    state.held.insert(
        key.clone(),
        HeldBuffer {
            bufnum,
            refcount: 1,
            table_pending: matches!(key, BufferKey::Scratch { .. }),
        },
    );
    part_buffers.push(key);
    Resolved::Bound(bufnum)
}

/// Release the refcount of a freed synth on each buffer. A buffer with no
/// references left is freed, and its bufnum waits before reuse.
fn free_buffers(
    controller: &mut Controller,
    state: &mut HeadSynths,
    keys: &[BufferKey],
    now: Instant,
) {
    for key in keys {
        if let Some(held) = state.held.get_mut(key) {
            held.refcount -= 1;
            if held.refcount == 0 {
                let bufnum = held.bufnum;
                state.held.remove(key);
                let _ = controller.buffer_free(bufnum);
                state.bufnum_alloc.free(bufnum, now);
            }
        }
    }
}

/// Write the table of each `~buffer` in `head` into its scratch buffers. A
/// buffer takes the table when a new table arrives and when the buffer is
/// new, for example after a shape change. A node with no table keeps its
/// buffer contents. A full command ring keeps the write pending for the next
/// frame.
fn write_tables(
    controller: &mut Controller,
    held: &mut HashMap<BufferKey, HeldBuffer>,
    head: Entity,
    vm: &mut Engine,
    sample_rate: f64,
) {
    // Take the dirty flag of each node once. A node holds more than one
    // buffer while a shape change crossfades, and each buffer takes the table.
    let dirty: Vec<Vec<usize>> = held
        .keys()
        .filter_map(|key| match key {
            BufferKey::Scratch { head: h, path, .. } if *h == head => Some(path),
            _ => None,
        })
        .filter(|path| take_dirty(vm, path))
        .cloned()
        .collect();
    for (key, buffer) in held.iter_mut() {
        let BufferKey::Scratch {
            head: h,
            path,
            frames,
            channels,
            wavetable,
        } = key
        else {
            continue;
        };
        if *h != head {
            continue;
        }
        buffer.table_pending |= dirty.contains(path);
        if !buffer.table_pending {
            continue;
        }
        let table = match table(vm, path) {
            Ok(table) => table,
            Err(e) => {
                log::error!("bevy_gantz_plyphon: the table of `~buffer` {path:?} is invalid: {e}");
                buffer.table_pending = false;
                continue;
            }
        };
        if table.is_empty() {
            buffer.table_pending = false;
            continue;
        }
        let samples =
            gantz_plyphon::node::buffer::table_samples(&table, *frames, *channels, *wavetable);
        let src = plyphon::Buffer::from_interleaved(samples, *channels, sample_rate);
        match controller.buffer_write_region(buffer.bufnum, 0, Box::new(src)) {
            Ok(()) => buffer.table_pending = false,
            Err(e) => log::warn!(
                "bevy_gantz_plyphon: table write for `~buffer` {path:?} failed ({e:?}), \
                 retrying next frame"
            ),
        }
    }
}

/// Decrement the refcount of `def_name`. The def is freed, and retired on
/// the audio thread, only when the last reference drops. A shared variant
/// def is thus installed once and freed once its last instance is retired.
fn release_def(
    controller: &mut Controller,
    shared_defs: &mut HashMap<String, (usize, u64)>,
    def_name: &str,
) {
    if let Some((count, _)) = shared_defs.get_mut(def_name) {
        *count = count.saturating_sub(1);
        if *count > 0 {
            return;
        }
    }
    shared_defs.remove(def_name);
    let _ = Embedded::new(controller).free_synthdef(def_name);
}

/// Whether the `~buffer` at `path` in `vm` holds a new table. Clears the flag
/// in its state.
fn take_dirty(vm: &mut Engine, path: &[usize]) -> bool {
    let Ok(Some(state)) = gantz_core::node::state::extract_value(vm, path) else {
        return false;
    };
    let Ok(state) = gantz_core::datum::of_steel(&state) else {
        return false;
    };
    let Some(cleared) = gantz_plyphon::node::buffer::take_dirty(&state) else {
        return false;
    };
    let cleared = gantz_core::datum::to_steel(&cleared);
    let _ = gantz_core::node::state::update_value(vm, path, cleared);
    true
}

/// The latest table of the `~buffer` at `path` in `vm`.
fn table(vm: &Engine, path: &[usize]) -> Result<Vec<f32>, gantz_plyphon::node::buffer::TableError> {
    let Ok(Some(state)) = gantz_core::node::state::extract_value(vm, path) else {
        return Ok(Vec::new());
    };
    let Ok(state) = gantz_core::datum::of_steel(&state) else {
        return Ok(Vec::new());
    };
    gantz_plyphon::node::buffer::table(&state)
}
