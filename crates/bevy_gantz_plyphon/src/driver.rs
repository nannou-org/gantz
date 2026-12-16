//! Reconcile open heads with the running synths and exchange data with the VM.

use crate::alloc::{BufnumAlloc, BusAlloc, FADE_GRACE, NodeIds};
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
    AddAction, Backend, BufferSource, BusKey, DefCache, DeriveStatus, Embedded, FadeSink, GainRef,
    ROOT_GROUP_ID, ResolvedPart, ToNodeDsp, derive_template, describe_parts, flatten_from_registry,
    flatten_instance_children, instantiate,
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
/// sharing the ring. Surplus updates are dropped with each param still
/// landing on its final value. See [`gantz_plyphon::backend::schedule_batch`].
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
    /// Memoised child templates, shared across heads and frames. Content
    /// addressed, so entries stay valid for as long as their variant recurs.
    def_cache: DefCache,
}

/// One open head's running synths. One per resolved part, in part-DAG
/// topological order, which is bus writers before their readers and also
/// their node-tree order. Empty when the head's graph has no dsp sink.
struct HeadParts {
    graph: ca::GraphAddr,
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
    /// The synth's cued scope streams, closed and freed only at `deadline`.
    scopes: Vec<ScopeSlot>,
    /// The buffers this synth still holds a refcount on. They are released
    /// at `deadline`, so each buffer stays installed through the crossfade.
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
    /// One slot per `~scopeout`. The cued scope stream whose samples the driver
    /// drains into the node's ring state each frame.
    scopes: Vec<ScopeSlot>,
    /// The def's driver-owned fade gains, one per sink. Used to fade the synth
    /// in on spawn and out across a crossfaded replacement.
    gains: Vec<GainRef>,
    /// The distinct buffers this synth uses, with one refcount on each. They
    /// are released when the synth is freed, so a crossfade respawn keeps
    /// each buffer and its contents.
    buffers: Vec<BufferKey>,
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
    /// The last value pushed via `set_control`. `None` until first applied.
    last: Option<f32>,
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

/// Keep each open head's synth in sync, `.after(VmSet)` and `.after(EntrypointSet)`.
/// Three passes per head:
///
/// - Structural sync, only when the head's committed graph changed. Re-derive
///   the synthdef and respawn the synth if its structure changed, else keep it.
///   A spawned synth starts from its bound params' current values.
/// - Param sync, every frame. Drain each dsp param's queued `(time, value)`
///   control updates from VM state and schedule them on the running synth at
///   `time + sched_lead` via [`Backend::set_control_at`], so automation plays
///   sample-accurately. A direct inspector edit with no queue is applied
///   immediately. Either way the synth is not respawned, which preserves
///   phase. Value and automation edits do not change the graph address.
/// - Mute sync, every frame. See [`sync_mute`].
/// - Scope sync, every frame. Drain each `~scopeout`'s scope stream and append
///   its samples into the node's ring state, capped at the tap's `size`.
///
/// Also tears down synths for closed heads, and drops the synths the engine
/// failed to start so their heads retry. See [`drop_failed_synths`].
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

    let out_channels = dsp.out_channels;
    let sample_rate = dsp.sample_rate;
    let mut live: HashSet<Entity> = HashSet::new();
    let mut sched_budget = MAX_SCHED_PER_FRAME;
    let mut sched_dropped = 0;

    for (entity, head_ref) in heads.iter() {
        live.insert(entity);
        let Some(graph_ca) = registry.head_commit(&head_ref.0).map(|c| c.graph) else {
            continue;
        };
        // The head's committed graph, read from the reified cache. See
        // `bevy_gantz::head::WorkingGraph`. A cache miss, for example an
        // unknown-tag reify failure, keeps the previous synths.
        let Some(graph) = reified.get(&graph_ca) else {
            continue;
        };
        let muted = gui_state
            .0
            .open_heads
            .get(&head_ref.0)
            .is_some_and(|s| s.muted);

        // Structural sync, only when the committed graph changed. Flattening
        // first splices any nested graphs, resolved through the registry, into
        // one flat graph whose nodes carry their original nested paths. A
        // flatten error is a ref cycle or an unresolvable ref, both forbidden
        // upstream. Then keep the previous synths and park the head at this
        // graph address so the error logs once per commit, not every frame.
        // Either way the outcome lands on the head as a `DspHead` for the GUI.
        let stale = state
            .heads
            .get(&entity)
            .is_none_or(|h| h.graph != graph_ca || h.retry);
        if stale {
            let flat_children = flatten_from_registry(graph, &reified).and_then(|flat| {
                let children = flatten_instance_children(&flat, &reified)?;
                Ok((flat, children))
            });
            let dsp_head = match flat_children {
                Ok((flat, children)) => structural_sync(
                    &mut dsp.controller,
                    state,
                    buffer_blobs(&registry),
                    entity,
                    graph_ca,
                    &flat,
                    &children,
                    out_channels,
                    sample_rate,
                    muted,
                    vms.get_mut(&entity),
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
            };
            cmds.entity(entity).insert(dsp_head);
        }

        if let Some(head) = state.heads.get_mut(&entity) {
            sync_mute(&mut dsp.controller, head, muted);
        }

        // Param sync. Drain each param's queued control updates and schedule
        // them ahead of the dsp clock. Direct untimestamped value edits apply
        // immediately.
        let (Some(head), Some(vm)) = (state.heads.get_mut(&entity), vms.get_mut(&entity)) else {
            continue;
        };
        for synth in &mut head.parts {
            let node_id = synth.node_id;
            let mut backend = Embedded::new(&mut dsp.controller);
            for slot in &mut synth.params {
                let Some((value, pending)) = drain_bound(vm, &slot.node_path, slot.key.as_deref())
                else {
                    continue;
                };
                let value = value as f32;
                if pending.is_empty() {
                    // No automation this frame. Apply a direct inspector edit
                    // immediately, only when the value changed.
                    if slot.last.map(f32::to_bits) != Some(value.to_bits()) {
                        if let Err(e) = backend.set_control(node_id, slot.index, value) {
                            log::error!("bevy_gantz_plyphon: set_control failed: {e:?}");
                        }
                        slot.last = Some(value);
                    }
                } else {
                    // Timestamped automation. Schedule each update at its own time
                    // plus the lead, preserving the inter-tick spacing, within the
                    // frame's shared budget.
                    let lead = dsp_config.0.sched_lead.as_secs_f64();
                    let batch: Vec<(u64, f32)> = pending
                        .into_iter()
                        .map(|(t, v)| (osc(t + lead), v as f32))
                        .collect();
                    sched_dropped += gantz_plyphon::backend::schedule_batch(
                        &mut backend,
                        node_id,
                        slot.index,
                        &batch,
                        &mut sched_budget,
                    );
                    // The latest queued value is now current. Record it so a later
                    // immediate pass does not resend it.
                    slot.last = Some(value);
                }
            }

            // Scope sync. Drain each `~scopeout`'s scope stream and append every
            // streamed sample into its per-channel ring state. That is the
            // list-of-rings its control `expr` surfaces on a trigger push.
            // `push_ring` deinterleaves and keeps the last `size` frames per
            // channel.
            for scope in &mut synth.scopes {
                let mut samples = Vec::new();
                while let Some(chunk) = scope.consumer.pop_filled() {
                    samples.extend_from_slice(chunk.filled_samples());
                    scope.consumer.recycle(chunk);
                }
                if !samples.is_empty() {
                    gantz_plyphon::monitor::push_ring(
                        vm,
                        &scope.node_path,
                        &samples,
                        scope.size,
                        scope.channels,
                    );
                }
            }
        }

        // Table sync. Write each new table of a `~buffer` into its buffers.
        write_tables(
            &mut dsp.controller,
            &mut state.held,
            entity,
            vm,
            sample_rate,
        );
    }

    if sched_dropped > 0 {
        log::warn!(
            "bevy_gantz_plyphon: dropped {sched_dropped} timestamped param \
             updates (budget {MAX_SCHED_PER_FRAME}/frame); each param still \
             lands on its final value",
        );
    }

    // Fade out synths whose heads are closed. Their defs are freed now. That
    // is safe, since a running synth holds its own compiled def until freed.
    let stale: Vec<Entity> = state
        .heads
        .keys()
        .copied()
        .filter(|e| !live.contains(e))
        .collect();
    for e in stale {
        if let Some(head) = state.heads.remove(&e) {
            for synth in head.parts {
                let def_name = synth.def_name.clone();
                fade_out(&mut dsp.controller, state, e, synth);
                release_def(&mut dsp.controller, &mut state.shared_defs, &def_name);
            }
        }
        state.bus_alloc.release_head(e, Instant::now());
    }

    // Sweep crossfade-retired synths, freeing those whose fade has died away,
    // and return quarantined bus runs whose grace has passed.
    for f in expire_fades(&mut state.fading, Instant::now()) {
        let _ = Embedded::new(&mut dsp.controller).free_node(f.node_id);
        free_scopes(
            &mut dsp.controller,
            &mut state.bufnum_alloc,
            f.scopes,
            Instant::now(),
        );
        free_buffers(&mut dsp.controller, state, &f.buffers, Instant::now());
    }
    state.bus_alloc.sweep(Instant::now());
    state.bufnum_alloc.sweep(Instant::now());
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
/// node never existed. The part's def, buffer and scope references are
/// released. Its bus runs stay allocated, as the respawn reuses them by key.
/// A failed synth that was already replaced is left to its fade.
///
/// Each head with a dropped part respawns it next frame through a structural
/// sync, at most [`MAX_SPAWN_RETRIES`] times per graph. Returns the heads that
/// ran out of retries. They stay parked until their graph changes.
fn drop_failed_synths(
    controller: &mut Controller,
    state: &mut HeadSynths,
    failed: &[i32],
) -> Vec<Entity> {
    let now = Instant::now();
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
        free_scopes(controller, &mut state.bufnum_alloc, part.scopes, now);
        free_buffers(controller, state, &part.buffers, now);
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
    let mut expired = Vec::new();
    for f in std::mem::take(fading) {
        let count = backlog.get_mut(&f.entity).expect("counted above");
        if f.deadline <= now || *count > MAX_FADING_PER_HEAD {
            *count -= 1;
            expired.push(f);
        } else {
            fading.push(f);
        }
    }
    expired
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
    let derive_start = Instant::now();
    let resolve = |ca: &gantz_ca::ContentAddr| children.get(ca);
    let template_result = derive_template(graph, out_channels, &resolve, &mut state.def_cache);
    log::debug!("Derived synthdef template ({:?})", derive_start.elapsed());
    let derived: Vec<ResolvedPart> = match template_result {
        Ok(template) => instantiate(&template, &state.def_cache),
        // No dsp sink to root any synthdef at. Fade every region out. Freeing
        // the defs now is safe, since a fading synth holds its own compiled copy.
        Err(gantz_plyphon::DeriveError::NoSink) => {
            if let Some(head) = state.heads.remove(&entity) {
                for synth in head.parts {
                    let def_name = synth.def_name.clone();
                    fade_out(controller, state, entity, synth);
                    release_def(controller, &mut state.shared_defs, &def_name);
                }
            }
            state.bus_alloc.release_head(entity, now);
            // An empty entry parks the head at this graph address so sinkless
            // graphs do not re-derive every frame.
            state.heads.insert(
                entity,
                HeadParts {
                    graph: graph_ca,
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

    // The GUI's readable rendering and the merged per-port shapes, taken
    // before the planning loop below consumes `derived`.
    let view: std::sync::Arc<str> = describe_parts(&derived).into();
    let shapes: std::sync::Arc<gantz_plyphon::PortShapes> = std::sync::Arc::new(
        derived
            .iter()
            .flat_map(|r| r.shapes.iter().map(|(k, v)| (k.clone(), *v)))
            .collect(),
    );
    let n_parts = derived.len();
    let outputs = derived
        .iter()
        .flat_map(|r| &r.gains)
        .filter(|g| g.sink == FadeSink::Output)
        .count();

    // Release bus runs whose keys are gone from the derivation.
    let live_buses: HashSet<&BusKey> = derived
        .iter()
        .flat_map(|r| r.bus_writes.iter().chain(&r.bus_reads))
        .map(|b| &b.key)
        .collect();
    state
        .bus_alloc
        .retain_head(entity, now, |key| live_buses.contains(key));

    // Plan each part. Keep the running synth when key, sig and wiring match.
    // Else spawn a replacement and fade any predecessor once the replacement
    // is up.
    enum Plan {
        Keep(PartSynth),
        Spawn(ResolvedPart, u64, Option<PartSynth>),
    }
    let prev = state.heads.remove(&entity);
    let prev_muted = prev.as_ref().map_or(muted, |h| h.muted);
    // A retry of the same graph keeps counting failed spawns. A new graph
    // starts again from zero.
    let failures = prev
        .as_ref()
        .filter(|h| h.graph == graph_ca)
        .map_or(0, |h| h.failures);
    let mut prev = prev.map(|h| h.parts).unwrap_or_default();
    let mut plans: Vec<Plan> = Vec::with_capacity(derived.len());
    for r in derived {
        let wiring = wiring_hash(&r);
        match prev.iter().position(|p| p.key == r.key) {
            Some(ix) => {
                let mut p = prev.remove(ix);
                if p.sig == r.sig && p.wiring == wiring {
                    // Structure and wiring unchanged, for example a non-dsp
                    // edit or a ring-size edit that is not in the def. Keep the
                    // synth, its param slots and its cued scope streams.
                    // Refresh each tap's ring `size` in case a size edit
                    // changed it.
                    for m in &r.monitors {
                        if let Some(slot) = p.scopes.iter_mut().find(|s| s.node_path == m.node_path)
                        {
                            slot.size = m.size;
                            // A width change always changes the `ScopeOut` unit's
                            // input count and thus the sig, so it cannot reach here.
                            debug_assert_eq!(
                                slot.channels, m.channels,
                                "sig-unchanged sync must not change a scope's width",
                            );
                        }
                    }
                    plans.push(Plan::Keep(p));
                } else {
                    plans.push(Plan::Spawn(r, wiring, Some(p)));
                }
            }
            None => plans.push(Plan::Spawn(r, wiring, None)),
        }
    }
    // Parts that disappeared entirely fade out and free their defs.
    for old in prev {
        let def_name = old.def_name.clone();
        fade_out(controller, state, entity, old);
        release_def(controller, &mut state.shared_defs, &def_name);
    }

    // Each spawn's node-tree anchor is the first kept synth later in topo
    // order, else the tail. Spawning `Before` it keeps writers ahead of
    // readers. Successive spawns before the same anchor preserve their
    // relative order.
    let anchors: Vec<Option<i32>> = (0..plans.len())
        .map(|i| {
            plans[i + 1..].iter().find_map(|p| match p {
                Plan::Keep(k) => Some(k.node_id),
                Plan::Spawn(..) => None,
            })
        })
        .collect();

    let mut parts: Vec<PartSynth> = Vec::with_capacity(plans.len());
    let mut transient_failure = false;
    for (plan, anchor) in plans.into_iter().zip(anchors) {
        match plan {
            Plan::Keep(k) => parts.push(k),
            Plan::Spawn(r, wiring, old) => {
                match spawn_part(
                    controller,
                    state,
                    assets,
                    entity,
                    r,
                    wiring,
                    sample_rate,
                    anchor,
                    muted,
                    vm.as_deref_mut(),
                ) {
                    Ok(synth) => {
                        // The replacement is live. Fade the old out, so the
                        // gain overlap is the crossfade, and release its def
                        // refcount. If the new synth shares the name via a
                        // stable key, `spawn_part` bumped the refcount, so this
                        // just drops the old's reference and the def stays
                        // installed for the new synth. If the name differs,
                        // the old def frees now. The old synth keeps its own
                        // `Arc` while it fades out.
                        if let Some(old) = old {
                            let old_def_name = old.def_name.clone();
                            fade_out(controller, state, entity, old);
                            release_def(controller, &mut state.shared_defs, &old_def_name);
                        }
                        parts.push(synth);
                    }
                    // Keep the old synth playing untouched on failure. That is
                    // better than the silence a teardown would leave. A
                    // transient failure on a full command ring marks the head
                    // for a convergent re-sync next frame.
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
            retry: transient_failure,
            parts,
            muted: prev_muted,
            failures,
        },
    );

    DspHead {
        status: DeriveStatus::Ok { parts: n_parts },
        outputs,
        view,
        shapes,
    }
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
    mut vm: Option<&mut Engine>,
) -> Result<PartSynth, SpawnError> {
    let now = Instant::now();
    let ResolvedPart {
        key,
        sig,
        def,
        params,
        monitors,
        gains,
        buffers,
        bus_writes,
        bus_reads,
        shapes: _,
    } = part;

    // Allocate buses and cue scope streams up front so their indices are known
    // for the spawn's controls below. No def mutation is needed.
    // The bus indices and bufnums are no-lag control params, set live per
    // block. Whichever side of a bus spawns first allocates. The counterpart,
    // spawned later in topo order or kept from a previous sync, looks the run
    // up by the same key.
    let mut controls: Vec<(usize, f32)> = Vec::new();
    for binding in bus_writes.iter().chain(&bus_reads) {
        let bus_key = (entity, binding.key.clone());
        let Some(run) = state.bus_alloc.get_or_alloc(bus_key, binding.channels, now) else {
            log::error!("bevy_gantz_plyphon: private audio buses exhausted; part not spawned");
            return Err(SpawnError::Permanent);
        };
        controls.push((binding.param, run.start as f32));
    }

    // A monitor that gets no index keeps its bufnum param at 0, the empty
    // slot, so its `ScopeOut` writes nowhere.
    let mut scopes = Vec::new();
    for m in &monitors {
        let Some(index) = state.bufnum_alloc.alloc() else {
            continue;
        };
        let channels = m.channels.max(1);
        match controller.cue_scope(index, channels, sample_rate, CHUNK_FRAMES, NUM_CHUNKS) {
            Ok(consumer) => {
                controls.push((m.bufnum_param, index as f32));
                scopes.push(ScopeSlot {
                    node_path: m.node_path.clone(),
                    size: m.size,
                    channels,
                    index,
                    consumer,
                })
            }
            Err(e) => {
                log::error!("bevy_gantz_plyphon: cue_scope failed: {e:?}");
                state.bufnum_alloc.free(index, now);
            }
        }
    }

    // Install each buffer and set the bufnum param of its source. The install
    // is sent before the spawn, so unit init already sees the buffer. A buffer
    // that cannot be installed gets `-1`, so the node plays silence.
    let mut part_buffers: Vec<BufferKey> = Vec::new();
    for binding in &buffers {
        let key = match &binding.source {
            BufferSource::Asset(asset) => BufferKey::Asset(*asset),
            BufferSource::Scratch { frames, wavetable } => BufferKey::Scratch {
                head: entity,
                path: binding.node_path.clone(),
                frames: *frames,
                channels: binding.channels,
                wavetable: *wavetable,
            },
        };
        let value = match resolve_buffer(
            controller,
            state,
            assets,
            &mut part_buffers,
            key,
            sample_rate,
        ) {
            Resolved::Bound(bufnum) => bufnum as f32,
            Resolved::Missing => -1.0,
            Resolved::Retry => {
                free_scopes(controller, &mut state.bufnum_alloc, scopes, now);
                free_buffers(controller, state, &part_buffers, now);
                return Err(SpawnError::Transient);
            }
        };
        controls.push((binding.bufnum_param, value));
    }

    let def_name = def.name.clone();
    let mut backend = Embedded::new(controller);
    // Install the def unless one with the same name and structural sig is
    // already installed. A structural edit to a stable-key region changes the
    // def while keeping the name, so the sig differs and the def re-installs.
    // The old compiled def retires. Running synths keep their own `Arc`.
    let sig_matches = state
        .shared_defs
        .get(&def_name)
        .is_some_and(|&(_, s)| s == sig);
    if !sig_matches {
        if let Err(e) = backend.install_synthdef((*def).clone()) {
            log::error!("bevy_gantz_plyphon: synthdef install failed: {e:?}");
            drop(backend);
            free_scopes(controller, &mut state.bufnum_alloc, scopes, now);
            free_buffers(controller, state, &part_buffers, now);
            return Err(SpawnError::Permanent);
        }
    }
    state
        .shared_defs
        .entry(def_name.clone())
        .and_modify(|(rc, s)| {
            *rc += 1;
            *s = sig;
        })
        .or_insert((1, sig));
    let (target, action) = match anchor {
        Some(node) => (node, AddAction::Before),
        None => (ROOT_GROUP_ID, AddAction::Tail),
    };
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
            }
        })
        .collect();
    // The unbound fade params at unity. The fade lines ramp the synth in from
    // its first block.
    for g in &gains {
        let held_muted = muted && g.sink == FadeSink::Output;
        if !held_muted && !params.iter().any(|p| p.index == g.index) {
            controls.push((g.index, 1.0));
        }
    }
    let node_id = state.node_ids.alloc();
    match backend.spawn(node_id, &def_name, target, action, &controls) {
        Ok(()) => Ok(PartSynth {
            key,
            def_name,
            node_id,
            sig,
            wiring,
            params,
            scopes,
            gains,
            buffers: part_buffers,
        }),
        Err(e) => {
            log::error!("bevy_gantz_plyphon: synth spawn failed: {e:?}");
            let spawn_err = match e {
                gantz_plyphon::BackendError::QueueFull => SpawnError::Transient,
                _ => SpawnError::Permanent,
            };
            drop(backend);
            release_def(controller, &mut state.shared_defs, &def_name);
            free_scopes(controller, &mut state.bufnum_alloc, scopes, now);
            free_buffers(controller, state, &part_buffers, now);
            Err(spawn_err)
        }
    }
}

/// Begin fading `synth` out. Ramp every gain to zero, each through its own lag,
/// and queue the synth with its cued scope streams for a deferred free once
/// the slowest ramp has died away. A synth with no gains, for example a
/// monitor-only one, has no audible output to de-click and is freed
/// immediately.
fn fade_out(controller: &mut Controller, state: &mut HeadSynths, entity: Entity, synth: PartSynth) {
    if synth.gains.is_empty() {
        let _ = Embedded::new(controller).free_node(synth.node_id);
        free_scopes(
            controller,
            &mut state.bufnum_alloc,
            synth.scopes,
            Instant::now(),
        );
        // No fade to ride through. Release the buffer refcounts now.
        free_buffers(controller, state, &synth.buffers, Instant::now());
        return;
    }
    let mut backend = Embedded::new(controller);
    let mut max_lag = 0.0f32;
    for g in &synth.gains {
        max_lag = max_lag.max(g.lag);
        if let Err(e) = backend.set_control(synth.node_id, g.index, 0.0) {
            log::error!("bevy_gantz_plyphon: fade-out set_control failed: {e:?}");
        }
    }
    // The buffers ride into the fading entry. Their refcounts drop only at
    // the deadline, keeping the buffer resident through the crossfade so a
    // respawn on the same asset never reloads.
    state.fading.push(FadingSynth {
        entity,
        node_id: synth.node_id,
        deadline: Instant::now() + FADE_GRACE.max(Duration::from_secs_f32(max_lag)),
        scopes: synth.scopes,
        buffers: synth.buffers,
    });
}

/// Close each scope stream's cued recording slot and return its index to the
/// allocator, quarantined until `now + BUFFER_GRACE`. The `StreamConsumer`s
/// drop with the vec.
fn free_scopes(
    controller: &mut Controller,
    bufnum_alloc: &mut BufnumAlloc,
    scopes: Vec<ScopeSlot>,
    now: Instant,
) {
    for scope in scopes {
        let _ = controller.close_recording(scope.index);
        bufnum_alloc.free(scope.index, now);
    }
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
    let entry = shared_defs.entry(def_name.to_string()).or_insert((0, 0));
    entry.0 = entry.0.saturating_sub(1);
    if entry.0 == 0 {
        shared_defs.remove(def_name);
        let _ = Embedded::new(controller).free_synthdef(def_name);
    }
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
