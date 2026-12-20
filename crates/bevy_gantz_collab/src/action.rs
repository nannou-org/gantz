//! Capture and broadcast of ephemeral node-interaction actions.
//!
//! Durable actions are commits and ride the tips and fetch machinery. This
//! module handles the fire-and-forget rest described in
//! [`gantz_egui::action`]. Live VM-state writes and eval triggers on session
//! heads are mirrored to peers as [`GossipMsg::Action`]s, so a dialer drag or
//! a `bang` click is seen live everywhere.
//!
//! Capture overrides two payload dispatchers. The last registration wins, and
//! `CollabPlugin` is added after `GantzEguiPlugin`.
//! [`gantz_egui::StateWritten`] is recorded by `NodeCtx::update_value`, so
//! every node is covered with no per-node work. [`gantz_egui::EvalEntry`]
//! keeps its local behaviour and also captures. Only heads that carry a
//! [`SessionRef`] are captured. Everything else stays local.
//!
//! The outbox batches writes per node path during each rate-limit window.
//! Peers replay the retained values oldest first and run any fused push-eval
//! after each write. Standalone evals bypass the rate limit.
//!
//! At `MAX_BATCHED_WRITES`, each new write evicts the oldest value. If the
//! encoded batch exceeds [`proto::MAX_ACTION_DATA`], the outbox retries with
//! just the newest value and any fused eval. It drops the action if that
//! still exceeds the limit.

use crate::{CollabIdentity, CollabRuntime, CollabSessions, LeaveSessionEvent, SessionRef};
use bevy_ecs::prelude::*;
use bevy_gantz::head;
use bevy_gantz::reg::Registry;
use bevy_gantz::vm::EvalEntryEvent;
use bevy_log as log;
use gantz_ca as ca;
use gantz_collab::{Command, GossipMsg, PeerId, SessionId, proto};
use gantz_core::compile::entrypoint::Entrypoint;
use gantz_core::datum::Datum;
use gantz_core::node;
use gantz_egui::DynResponse;
use gantz_egui::action::{Action, Source};
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Duration;
use web_time::Instant;

/// How long a received action waits for its graph anchor before it is
/// dropped. The anchor is usually a tip still in flight.
const RETRY_DEADLINE: Duration = Duration::from_secs(1);

/// The maximum number of values retained per node path in one send window.
const MAX_BATCHED_WRITES: usize = 64;

/// The received-action queue bound. A backstop, not a working limit.
const INBOX_CAP: usize = 1024;

/// The action-history ring-buffer capacity.
const LOG_CAP: usize = 256;

/// A node UI on `head` wrote VM state this frame.
#[derive(Debug, Event)]
pub struct CaptureWrite {
    pub head: Entity,
    pub write: gantz_egui::action::StateWrite,
}

/// A node UI on `head` triggered an entrypoint evaluation this frame.
#[derive(Debug, Event)]
pub struct CaptureEval {
    pub head: Entity,
    pub entrypoint: Entrypoint,
}

/// The key addressing one node's pending value within a session.
type PathKey = (SessionId, ca::Name, Vec<node::Id>);

/// The fused, not-yet-sent state writes of one node's send window.
#[derive(Default)]
struct PendingWrite {
    /// The most recent [`MAX_BATCHED_WRITES`] values, oldest first.
    values: VecDeque<Datum>,
    /// The push-eval fused with these writes, when the node triggered one.
    eval: Option<Source>,
}

/// Outbound ephemeral actions with per-path fusion, batching and rate state.
#[derive(Default, Resource)]
pub struct ActionOutbox {
    /// The unsent values per node path, oldest first.
    pending: HashMap<PathKey, PendingWrite>,
    /// When each path last shipped, for rate limiting.
    last_sent: HashMap<PathKey, Instant>,
    /// Standalone evals. All are flushed every pass.
    evals: Vec<(SessionId, ca::Name, Vec<Source>)>,
    /// Per-session action sequence counters.
    seq: HashMap<SessionId, u64>,
}

/// A received action awaiting application or its graph anchor.
#[derive(Clone, Debug)]
pub struct InboundAction {
    pub session: SessionId,
    pub origin: PeerId,
    /// Per-origin sequence number, carried for debugging. Values converge
    /// via last-write-wins and evals apply per delivery, so no seq-based
    /// stale-drop is needed. iroh-gossip dedups a broadcast, so duplicates
    /// are effectively absent.
    pub seq: u64,
    /// Sender wall-clock milliseconds since the epoch.
    pub timestamp: u64,
    pub name: ca::Name,
    /// The graph the action's node paths are meaningful for.
    pub graph: ca::GraphAddr,
    /// The still-encoded [`Action`].
    pub data: Vec<u8>,
    /// When this peer received it, for the retry deadline.
    pub received: Instant,
}

/// Inbound ephemeral actions and the value-convergence bookkeeping.
#[derive(Default, Resource)]
pub struct ActionInbox {
    queue: VecDeque<InboundAction>,
    /// The newest applied `(timestamp, origin)` per node path. Reordered or
    /// concurrent value writes converge on the newest. Ties break by origin
    /// id.
    last_applied: HashMap<PathKey, (u64, PeerId)>,
}

impl ActionInbox {
    /// An open VM can outlive membership. Keep its write stamps until both
    /// the session and the open branch are gone.
    fn retain_stamps<'a>(
        &mut self,
        open: impl Iterator<Item = &'a head::HeadRef>,
        live: impl Fn(&SessionId) -> bool,
    ) {
        if self.last_applied.is_empty() {
            return;
        }
        let names: HashSet<_> = open
            .filter_map(|hr| match &hr.0 {
                ca::Head::Branch(name) => Some(name),
                ca::Head::Commit(_) => None,
            })
            .collect();
        self.last_applied
            .retain(|(session, name, _), _| live(session) || names.contains(name));
    }

    /// Queue a received action for application. The queue is bounded.
    pub(crate) fn receive(&mut self, inbound: InboundAction) {
        if self.queue.len() >= INBOX_CAP {
            log::warn!("session action inbox full; dropping oldest");
            self.queue.pop_front();
        }
        self.queue.push_back(inbound);
    }
}

/// One entry in the session activity history.
#[derive(Clone, Debug)]
pub struct ActionLogEntry {
    /// Wall-clock milliseconds since the epoch.
    pub timestamp: u64,
    pub session: SessionId,
    /// The originating peer. `None` means this peer.
    pub peer: Option<PeerId>,
    /// The scoped name the action applied to.
    pub name: ca::Name,
    /// A compact human-readable summary.
    pub summary: String,
}

/// The session action history, oldest first. Local entries record actions
/// queued for broadcast. They do not confirm delivery.
///
/// Every entry is also emitted as a `log::debug!` line, so the Logs pane
/// shows actions.
#[derive(Resource)]
pub struct ActionLog {
    entries: VecDeque<ActionLogEntry>,
}

impl Default for ActionLog {
    fn default() -> Self {
        Self {
            entries: VecDeque::with_capacity(LOG_CAP),
        }
    }
}

impl ActionLog {
    /// Record an entry and emit it as a `log::debug!` line.
    pub fn push(&mut self, entry: ActionLogEntry) {
        let who = match &entry.peer {
            Some(peer) => format!("{peer}"),
            None => "local".to_string(),
        };
        log::debug!("session action [{}] {who}: {}", entry.name, entry.summary);
        if self.entries.len() == LOG_CAP {
            self.entries.pop_front();
        }
        self.entries.push_back(entry);
    }

    /// The recorded entries, oldest first.
    pub fn entries(&self) -> impl Iterator<Item = &ActionLogEntry> + '_ {
        self.entries.iter()
    }
}

// Dispatcher overrides

/// Dispatch a [`gantz_egui::StateWritten`] payload by forwarding it for
/// capture.
///
/// Overrides `bevy_gantz_egui`'s no-op registration. The observer filters
/// out non-session heads.
pub(crate) fn dispatch_state_written(
    entity: Option<Entity>,
    payload: DynResponse,
    cmds: &mut Commands,
) {
    let Some(head) = entity else {
        return;
    };
    let gantz_egui::StateWritten(write) = bevy_gantz_egui::downcast_payload(payload);
    cmds.trigger(CaptureWrite { head, write });
}

/// Dispatch a [`gantz_egui::EvalEntry`] payload. Trigger the evaluation
/// exactly as `bevy_gantz_egui`'s own dispatcher would, then forward it for
/// capture.
pub(crate) fn dispatch_eval_entry(
    entity: Option<Entity>,
    payload: DynResponse,
    cmds: &mut Commands,
) {
    let Some(head) = entity else {
        log::error!("EvalEntry payload has no open-head entity");
        return;
    };
    let gantz_egui::EvalEntry(entrypoint) = bevy_gantz_egui::downcast_payload(payload);
    cmds.trigger(EvalEntryEvent {
        head,
        entrypoint: entrypoint.clone(),
        // A user-driven push fires now, as in the wrapped dispatcher.
        time: None,
    });
    cmds.trigger(CaptureEval { head, entrypoint });
}

/// Drop retries and outbound actions on leave. An open VM keeps its state
/// and needs its write stamps to reject delayed batches on rejoin.
pub(crate) fn forget_session_actions(
    trigger: On<LeaveSessionEvent>,
    open: Query<&head::HeadRef, With<head::OpenHead>>,
    mut inbox: ResMut<ActionInbox>,
    mut outbox: ResMut<ActionOutbox>,
) {
    let id = trigger.event().session;
    inbox.queue.retain(|action| action.session != id);
    inbox.retain_stamps(open.iter(), |s| *s != id);
    outbox.pending.retain(|(s, ..), _| *s != id);
    outbox.last_sent.retain(|(s, ..), _| *s != id);
    outbox.evals.retain(|(s, ..)| *s != id);
    outbox.seq.remove(&id);
}

/// A tab can close or navigate away from the branch after leaving a session.
pub(crate) fn prune_write_stamps<E: Event>(
    _: On<E>,
    open: Query<&head::HeadRef, With<head::OpenHead>>,
    sessions: Res<CollabSessions>,
    mut inbox: ResMut<ActionInbox>,
) {
    inbox.retain_stamps(open.iter(), |s| sessions.sessions.contains_key(s));
}

// Capture observers

/// Resolve the session and scoped name a captured head belongs to.
///
/// `None` for non-session heads and non-branch heads. Nothing is captured
/// for them.
fn session_name(
    head: Entity,
    heads: &Query<(&head::HeadRef, &SessionRef)>,
) -> Option<(SessionId, ca::Name)> {
    let (head_ref, session_ref) = heads.get(head).ok()?;
    let ca::Head::Branch(name) = &head_ref.0 else {
        return None;
    };
    Some((session_ref.0, name.clone()))
}

/// The source of an entrypoint that is a single push source, for fusion with
/// the state write that triggered it.
fn single_push_source(ep: &Entrypoint) -> Option<Source> {
    if ep.0.len() != 1 {
        return None;
    }
    let src = ep.0.first()?;
    matches!(src.kind, gantz_core::compile::entrypoint::EvalKind::Push)
        .then(|| Source::from(src.clone()))
}

/// Record a captured state write into the outbox. A standalone eval already
/// queued for the same node this pass is fused back in, because payload
/// order within a frame is not guaranteed.
pub fn on_capture_write(
    trigger: On<CaptureWrite>,
    mut outbox: ResMut<ActionOutbox>,
    heads: Query<(&head::HeadRef, &SessionRef)>,
) {
    let ev = trigger.event();
    let Some((session, name)) = session_name(ev.head, &heads) else {
        return;
    };
    let mut rescued = None;
    if let Some(ix) = outbox.evals.iter().position(|(s, n, sources)| {
        *s == session
            && *n == name
            && matches!(&sources[..], [src] if src.path == ev.write.path
                && src.kind == gantz_egui::action::Kind::Push)
    }) {
        let (_, _, mut sources) = outbox.evals.remove(ix);
        rescued = sources.pop();
    }
    // Keep any eval already fused in this window, even if its value is evicted.
    let key = (session, name, ev.write.path.clone());
    let pending = outbox.pending.entry(key).or_default();
    if pending.values.len() == MAX_BATCHED_WRITES {
        log::debug!("session write batch full; dropping the oldest value");
        pending.values.pop_front();
    }
    pending.values.push_back(ev.write.value.clone());
    if rescued.is_some() {
        pending.eval = rescued;
    }
}

/// Record a captured evaluation into the outbox. It fuses into the pending
/// write for the same node when one exists, as in a dialer's
/// set-then-evaluate. Otherwise it is standalone, as in a bang.
pub fn on_capture_eval(
    trigger: On<CaptureEval>,
    mut outbox: ResMut<ActionOutbox>,
    heads: Query<(&head::HeadRef, &SessionRef)>,
) {
    let ev = trigger.event();
    let Some((session, name)) = session_name(ev.head, &heads) else {
        return;
    };
    if let Some(src) = single_push_source(&ev.entrypoint) {
        let key = (session, name.clone(), src.path.clone());
        if let Some(pending) = outbox.pending.get_mut(&key) {
            pending.eval = Some(src);
            return;
        }
    }
    let sources: Vec<Source> = ev.entrypoint.0.iter().cloned().map(Source::from).collect();
    outbox.evals.push((session, name, sources));
}

// Broadcast

/// Broadcast the outbox. Evals ship immediately. Pending values ship when
/// their rate-limit window allows. Runs after `VmSet` beside the tip
/// announce.
pub fn broadcast_actions(
    runtime: Res<CollabRuntime>,
    identity: Option<Res<CollabIdentity>>,
    sessions: Res<CollabSessions>,
    registry: Res<Registry>,
    gui_state: Res<bevy_gantz_egui::GuiState>,
    mut outbox: ResMut<ActionOutbox>,
    mut activity: ResMut<ActionLog>,
) {
    let (Some(handle), Some(identity)) = (runtime.0.as_ref(), identity) else {
        outbox.pending.clear();
        outbox.evals.clear();
        return;
    };
    let origin = identity.0.peer_id();

    // A capture can race the deferred removal of a SessionRef.
    let live = |s: &SessionId| sessions.sessions.contains_key(s);
    outbox.pending.retain(|(s, ..), _| live(s));
    outbox.evals.retain(|(s, ..)| live(s));

    // The anchor is the committed graph addr the action was issued against.
    let anchor = |name: &ca::Name| {
        registry
            .head_commit(&ca::Head::Branch(name.clone()))
            .map(|c| c.graph)
    };

    // Standalone evals ship immediately.
    for (session, name, sources) in std::mem::take(&mut outbox.evals) {
        let Some(graph) = anchor(&name) else {
            continue;
        };
        let action = Action::Eval { sources };
        send(
            handle,
            &mut outbox,
            &mut activity,
            origin,
            session,
            name,
            graph,
            action,
        );
    }

    // Pending value batches ship when their window allows. The window is the
    // user-configurable send rate.
    let rate = Duration::from_millis(gui_state.0.collab.action_rate_ms);
    let now = Instant::now();
    let due: Vec<PathKey> = outbox
        .pending
        .keys()
        .filter(|key| {
            outbox
                .last_sent
                .get(*key)
                .is_none_or(|&at| now.duration_since(at) >= rate)
        })
        .cloned()
        .collect();
    for key in due {
        let Some(PendingWrite { values, eval }) = outbox.pending.remove(&key) else {
            continue;
        };
        let (session, name, path) = key.clone();
        let Some(graph) = anchor(&name) else {
            continue;
        };
        let action = Action::SetState {
            path,
            values: values.into(),
            eval,
        };
        if send(
            handle,
            &mut outbox,
            &mut activity,
            origin,
            session,
            name,
            graph,
            action,
        ) {
            outbox.last_sent.insert(key, now);
        }
    }
}

/// Only an oversized batch needs a second encoding. Keep its newest value
/// and any fused eval. `send` drops it if that value alone is too large.
fn encode_action(mut action: Action) -> Option<(Vec<u8>, String)> {
    let mut data = proto::encode(&action);
    if data.len() > proto::MAX_ACTION_DATA
        && let Action::SetState { values, .. } = &mut action
        && values.len() > 1
    {
        log::debug!("session write batch oversized; coalescing to the newest value");
        values.drain(..values.len() - 1);
        data = proto::encode(&action);
    }
    let summary = match action {
        Action::SetState { path, values, eval } => {
            set_state_summary(&path, &values, eval.is_some())?
        }
        Action::Eval { sources } => format!("eval {}", sources_summary(&sources)),
        Action::Custom { .. } => return None,
    };
    Some((data, summary))
}

/// Returns whether the runtime accepted the broadcast command.
#[allow(clippy::too_many_arguments)]
fn send(
    handle: &gantz_collab::Handle,
    outbox: &mut ActionOutbox,
    activity: &mut ActionLog,
    origin: PeerId,
    session: SessionId,
    name: ca::Name,
    graph: ca::GraphAddr,
    action: Action,
) -> bool {
    let Some((data, summary)) = encode_action(action) else {
        return false;
    };
    if data.len() > proto::MAX_ACTION_DATA {
        log::warn!(
            "dropping oversized session action for '{name}' ({} bytes > {})",
            data.len(),
            proto::MAX_ACTION_DATA,
        );
        return false;
    }
    let last_seq = outbox.seq.entry(session).or_default();
    let seq = *last_seq + 1;
    let timestamp = bevy_gantz::reg::timestamp().as_millis() as u64;
    let msg = GossipMsg::Action {
        origin,
        seq,
        timestamp,
        name: name.clone(),
        graph,
        data,
    };
    if handle
        .cmds
        .try_send(Command::Broadcast { session, msg })
        .is_err()
    {
        return false;
    }
    *last_seq = seq;
    activity.push(ActionLogEntry {
        timestamp,
        session,
        peer: None,
        name,
        summary,
    });
    true
}

// Remote application

/// Apply received actions to the matching open heads' VMs.
///
/// Runs after `poll_collab_events` and before `VmSet`, so writes land before
/// evaluation systems observe the frame. The apply path uses
/// `gantz_core::node::state::update_value` and `EvalEntryEvent` directly. It
/// never uses a `NodeCtx` or the payload bus, so nothing here can
/// re-broadcast. The capture and apply channels are disjoint.
///
/// Each action applies only while the local tip holds the identical graph it
/// was issued against. Anchor equality guarantees node-index identity, which
/// makes bare index paths safe. `state::update_value` would create state at
/// any path on a diverged graph. A mismatch is usually a tip in flight, so
/// actions retry briefly before dropping. An action for a just-deleted node
/// expires the same way, because deletion moved the anchor.
pub fn apply_remote_actions(
    identity: Option<Res<CollabIdentity>>,
    registry: Res<Registry>,
    mut inbox: ResMut<ActionInbox>,
    vms: NonSend<head::HeadVms>,
    open: Query<(Entity, &head::HeadRef), With<head::OpenHead>>,
    mut activity: ResMut<ActionLog>,
    mut cmds: Commands,
) {
    if inbox.queue.is_empty() {
        return;
    }
    let self_id = identity.as_ref().map(|i| i.0.peer_id());
    let now = Instant::now();
    // Reuse the queue. Retries at the back wait until the next pass.
    for _ in 0..inbox.queue.len() {
        let Some(inbound) = inbox.queue.pop_front() else {
            break;
        };
        // Gossip broadcasts do not self-deliver. Guard anyway.
        if Some(inbound.origin) == self_id {
            continue;
        }
        let head = ca::Head::Branch(inbound.name.clone());
        let anchor = registry.head_commit(&head).map(|c| c.graph);
        if anchor != Some(inbound.graph) {
            if now.duration_since(inbound.received) < RETRY_DEADLINE {
                inbox.queue.push_back(inbound);
            } else {
                log::debug!(
                    "dropping session action for '{}': graph anchor mismatch",
                    inbound.name,
                );
            }
            continue;
        }
        // No VM runs an ephemeral action for a closed tab.
        let Some(entity) = open
            .iter()
            .find(|(_, hr)| hr.0 == head)
            .map(|(entity, _)| entity)
        else {
            continue;
        };
        let Some(vm) = vms.get(&entity) else {
            continue;
        };
        let action: Action = match proto::decode(&inbound.data) {
            Ok(action) => action,
            Err(e) => {
                log::debug!("undecodable session action from {}: {e}", inbound.origin);
                continue;
            }
        };
        let summary = match action {
            Action::SetState { path, values, eval } => {
                let node_count = registry.head_graph(&head).map(|g| g.node_count());
                if path
                    .first()
                    .zip(node_count)
                    .is_none_or(|(&ix, count)| ix >= count)
                {
                    continue;
                }
                let key = (inbound.session, inbound.name.clone(), path);
                let stamp = (inbound.timestamp, inbound.origin);
                if inbox
                    .last_applied
                    .get(&key)
                    .is_some_and(|&prev| prev >= stamp)
                {
                    continue;
                }
                let Some(summary) = apply_set_state(vm, entity, &key.2, values, eval, &mut cmds)
                else {
                    continue;
                };
                inbox.last_applied.insert(key, stamp);
                summary
            }
            Action::Eval { sources } => {
                let summary = format!("eval {}", sources_summary(&sources));
                let ep = gantz_egui::action::entrypoint(sources);
                if !trigger_guarded_eval(vm, entity, ep, &mut cmds) {
                    continue;
                }
                summary
            }
            Action::Custom { tag, .. } => {
                log::debug!("dropping custom session action '{tag}': no codec routed");
                continue;
            }
        };
        activity.push(ActionLogEntry {
            timestamp: inbound.timestamp,
            session: inbound.session,
            peer: Some(inbound.origin),
            name: inbound.name,
            summary,
        });
    }
}

fn apply_set_state(
    vm: &steel::steel_vm::engine::Engine,
    entity: Entity,
    path: &[node::Id],
    values: Vec<Datum>,
    eval: Option<Source>,
    cmds: &mut Commands,
) -> Option<String> {
    let summary = set_state_summary(path, &values, eval.is_some())?;
    let entrypoint = eval
        .map(|src| gantz_egui::action::entrypoint([src]))
        .filter(|ep| entry_fn_exists(vm, ep));
    // Queue each write immediately before its eval. Direct writes would
    // leave every deferred eval reading the final value of the batch.
    for value in values {
        let path = path.to_vec();
        cmds.queue(move |world: &mut World| {
            let mut vms = world.non_send_mut::<head::HeadVms>();
            let Some(vm) = vms.0.get_mut(&entity) else {
                return;
            };
            if let Err(e) = gantz_core::node::state::update_value(
                vm,
                &path,
                gantz_core::datum::to_steel(&value),
            ) {
                log::warn!("failed to apply remote state write: {e}");
            }
        });
        if let Some(ep) = &entrypoint {
            cmds.trigger(EvalEntryEvent {
                head: entity,
                entrypoint: ep.clone(),
                time: None,
            });
        }
    }
    Some(summary)
}

/// Whether the entrypoint's generated entry fn exists in the VM. A
/// config-divergent peer logs one debug line instead of pushing a spurious
/// runtime diagnostic through the eval error path.
fn entry_fn_exists(vm: &steel::steel_vm::engine::Engine, entrypoint: &Entrypoint) -> bool {
    let fn_name = gantz_core::compile::entry_fn_name(&entrypoint.id());
    let exists = vm.extract_value(&fn_name).is_ok();
    if !exists {
        log::debug!("remote eval skipped: entry fn {fn_name} is not compiled locally");
    }
    exists
}

/// Trigger an entrypoint evaluation only if [`entry_fn_exists`]. Returns
/// whether the eval was triggered.
fn trigger_guarded_eval(
    vm: &steel::steel_vm::engine::Engine,
    head: Entity,
    entrypoint: Entrypoint,
    cmds: &mut Commands,
) -> bool {
    if !entry_fn_exists(vm, &entrypoint) {
        return false;
    }
    // A remote push fires now on this peer's clock, like a local push.
    cmds.trigger(EvalEntryEvent {
        head,
        entrypoint,
        time: None,
    });
    true
}

fn set_state_summary(path: &[node::Id], values: &[Datum], has_eval: bool) -> Option<String> {
    let last = value_summary(values.last()?);
    let count = match values.len() {
        1 => String::new(),
        n => format!(" (x{n})"),
    };
    let eval = if has_eval { " +eval" } else { "" };
    Some(format!("set {path:?} = {last}{count}{eval}"))
}

/// A compact display form for a value in log and history lines.
pub(crate) fn value_summary(value: &Datum) -> String {
    match value {
        Datum::Null => "()".to_string(),
        Datum::Bool(b) => b.to_string(),
        Datum::I64(i) => i.to_string(),
        Datum::U64(u) => u.to_string(),
        Datum::F64(n) => format!("{n:.4}"),
        Datum::Ratio(r) => format!("{}/{}", r.numer(), r.denom()),
        Datum::Char(c) => format!("{c:?}"),
        Datum::Str(s) | Datum::Sym(s) if s.chars().count() <= 16 => format!("{s:?}"),
        Datum::Str(s) | Datum::Sym(s) => {
            format!("{:?}…", s.chars().take(16).collect::<String>())
        }
        Datum::Bytes(b) => format!("[{} bytes]", b.len()),
        Datum::Seq(l) => format!("[{} items]", l.len()),
        Datum::Map(m) => format!("{{{} entries}}", m.len()),
    }
}

/// A compact display form for eval sources in log and history lines.
pub(crate) fn sources_summary(sources: &[Source]) -> String {
    let paths: Vec<String> = sources.iter().map(|s| format!("{:?}", s.path)).collect();
    paths.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::system::RunSystemOnce;
    use gantz_core::compile::entrypoint::{Entrypoint, EvalKind, EvalSource};
    use steel::{SteelVal, steel_vm::engine::Engine};

    /// A capture world with one open session head. Returns the world, the
    /// head entity and the outbox key parts.
    fn capture_world() -> (World, Entity, SessionId, ca::Name) {
        let mut world = World::new();
        world.init_resource::<ActionOutbox>();
        world.add_observer(on_capture_write);
        world.add_observer(on_capture_eval);
        let session = SessionId::generate();
        let name: ca::Name = "jam".parse().unwrap();
        let head = world
            .spawn((
                head::HeadRef(ca::Head::Branch(name.clone())),
                SessionRef(session),
            ))
            .id();
        (world, head, session, name)
    }

    fn inbound(session: SessionId) -> InboundAction {
        InboundAction {
            session,
            origin: PeerId([1; 32]),
            seq: 1,
            timestamp: 42,
            name: "jam".parse().unwrap(),
            graph: ca::graph_addr(&ca::DataGraph::default()),
            data: vec![],
            received: Instant::now(),
        }
    }

    #[test]
    fn leave_forgets_only_the_departing_session() {
        let mut world = World::new();
        world.init_resource::<ActionInbox>();
        world.init_resource::<ActionOutbox>();
        world.add_observer(forget_session_actions);
        let leaving = SessionId::generate();
        let staying = SessionId::generate();
        let name: ca::Name = "jam".parse().unwrap();
        let key = |session| (session, name.clone(), vec![0]);
        for session in [leaving, staying] {
            let mut inbox = world.resource_mut::<ActionInbox>();
            let action = inbound(session);
            inbox
                .last_applied
                .insert(key(session), (action.timestamp, action.origin));
            inbox.receive(action);
            let mut outbox = world.resource_mut::<ActionOutbox>();
            outbox.seq.insert(session, 7);
            outbox.last_sent.insert(key(session), Instant::now());
            outbox.pending.insert(key(session), PendingWrite::default());
            outbox.evals.push((session, name.clone(), vec![]));
        }

        world.trigger(LeaveSessionEvent { session: leaving });
        let inbox = world.resource::<ActionInbox>();
        assert_eq!(inbox.queue.len(), 1);
        assert_eq!(inbox.queue[0].session, staying);
        assert_eq!(
            inbox.last_applied.keys().collect::<Vec<_>>(),
            [&key(staying)]
        );
        let outbox = world.resource::<ActionOutbox>();
        assert_eq!(outbox.seq, HashMap::from([(staying, 7)]));
        assert_eq!(outbox.last_sent.keys().collect::<Vec<_>>(), [&key(staying)]);
        assert_eq!(outbox.pending.keys().collect::<Vec<_>>(), [&key(staying)]);
        assert_eq!(outbox.evals.len(), 1);
        assert_eq!(outbox.evals[0].0, staying);
    }

    #[test]
    fn navigating_away_releases_the_departed_session_stamps() {
        let (mut world, head, session, name) = capture_world();
        world.init_resource::<CollabSessions>();
        world.init_resource::<ActionInbox>();
        world.add_observer(forget_session_actions);
        world.add_observer(prune_write_stamps::<head::ChangedEvent>);
        world.entity_mut(head).insert(head::OpenHead);
        let stamp = (42, PeerId([1; 32]));
        world
            .resource_mut::<ActionInbox>()
            .last_applied
            .insert((session, name.clone(), vec![0]), stamp);
        world.trigger(LeaveSessionEvent { session });
        assert_eq!(world.resource::<ActionInbox>().last_applied.len(), 1);
        let next = ca::Head::Branch("other".parse().unwrap());
        world.entity_mut(head).insert(head::HeadRef(next.clone()));
        world.trigger(head::ChangedEvent {
            entity: head,
            old_head: ca::Head::Branch(name),
            new_head: next,
            old_commit: None,
            new_commit: None,
            same_graph: false,
        });
        assert!(world.resource::<ActionInbox>().last_applied.is_empty());
    }

    fn push_entrypoint(path: &[node::Id]) -> Entrypoint {
        let source = EvalSource {
            path: path.to_vec(),
            kind: EvalKind::Push,
            conns: gantz_core::node::Conns::empty(),
        };
        Entrypoint([source].into_iter().collect())
    }

    fn write(path: &[node::Id], v: f64) -> gantz_egui::action::StateWrite {
        gantz_egui::action::StateWrite {
            path: path.to_vec(),
            value: Datum::F64(v),
        }
    }

    #[test]
    fn inbox_keeps_the_newest_actions_in_delivery_order() {
        let mut inbox = ActionInbox::default();
        let action = inbound(SessionId::generate());
        for seq in 0..INBOX_CAP as u64 + 2 {
            inbox.receive(InboundAction {
                seq,
                ..action.clone()
            });
        }
        assert!(
            inbox
                .queue
                .iter()
                .map(|a| a.seq)
                .eq(2..INBOX_CAP as u64 + 2)
        );
    }

    fn command_queue() -> (gantz_collab::Handle, async_channel::Receiver<Command>) {
        let (cmds, rx) = async_channel::unbounded();
        let (_, events) = async_channel::unbounded();
        (gantz_collab::Handle { cmds, events }, rx)
    }

    fn send_batch(
        handle: &gantz_collab::Handle,
        activity: &mut ActionLog,
        values: Vec<Datum>,
    ) -> bool {
        send(
            handle,
            &mut ActionOutbox::default(),
            activity,
            PeerId([1; 32]),
            SessionId::generate(),
            "jam".parse().unwrap(),
            ca::graph_addr(&replay_graph()),
            Action::SetState {
                path: vec![0],
                values,
                eval: single_push_source(&push_entrypoint(&[0])),
            },
        )
    }

    #[test]
    fn activity_matches_the_queued_batch_after_size_fallback() {
        let (handle, rx) = command_queue();
        let large = Datum::Str("x".repeat(proto::MAX_ACTION_DATA));
        for (first, expected, summary) in [
            (
                Datum::I64(1),
                vec![Datum::I64(1), Datum::I64(2)],
                "set [0] = 2 (x2) +eval",
            ),
            (large, vec![Datum::I64(2)], "set [0] = 2 +eval"),
        ] {
            let mut activity = ActionLog::default();
            assert!(send_batch(
                &handle,
                &mut activity,
                vec![first, Datum::I64(2)]
            ));
            let Command::Broadcast {
                msg: GossipMsg::Action { data, .. },
                ..
            } = rx.try_recv().unwrap()
            else {
                panic!("expected an action broadcast");
            };
            assert_eq!(
                proto::decode::<Action>(&data).unwrap(),
                Action::SetState {
                    path: vec![0],
                    values: expected,
                    eval: single_push_source(&push_entrypoint(&[0])),
                }
            );
            assert_eq!(activity.entries().next().unwrap().summary, summary);
        }
    }

    #[test]
    fn oversized_newest_value_drops_the_action() {
        let (handle, rx) = command_queue();
        let mut activity = ActionLog::default();
        let large = Datum::Str("x".repeat(proto::MAX_ACTION_DATA));
        assert!(!send_batch(
            &handle,
            &mut activity,
            vec![Datum::I64(1), large]
        ));
        assert!(rx.is_empty());
        assert!(activity.entries().next().is_none());
    }

    #[test]
    fn closed_command_queue_does_not_log_a_send() {
        let (handle, rx) = command_queue();
        drop(rx);
        let mut activity = ActionLog::default();
        assert!(!send_batch(&handle, &mut activity, vec![Datum::I64(1)]));
        assert!(activity.entries().next().is_none());
    }

    #[derive(Default, Resource)]
    struct Observed(Vec<isize>);

    fn replay_world() -> (World, Entity, SessionId, ca::Name) {
        let (mut world, head, session, name) = capture_world();
        world.entity_mut(head).insert(head::OpenHead);
        world.init_resource::<Registry>();
        world.init_resource::<ActionInbox>();
        world.init_resource::<ActionLog>();
        world.init_resource::<Observed>();
        world.add_observer(
            |event: On<EvalEntryEvent>, vms: NonSend<head::HeadVms>, mut seen: ResMut<Observed>| {
                let vm = &vms[&event.event().head];
                seen.0
                    .push(node::state::extract(vm, &[0]).unwrap().unwrap());
            },
        );
        let ep = push_entrypoint(&[0]);
        let mut vm = Engine::new_base();
        vm.register_value(gantz_core::ROOT_STATE, SteelVal::empty_hashmap());
        vm.register_value(
            &gantz_core::compile::entry_fn_name(&ep.id()),
            SteelVal::Void,
        );
        let mut vms = head::HeadVms::default();
        vms.0.insert(head, vm);
        world.insert_non_send(vms);
        (world, head, session, name)
    }

    fn replay_graph() -> ca::DataGraph {
        let mut graph = ca::DataGraph::default();
        graph.add_node(ca::NodeData::new("Num", Datum::Null));
        graph
    }

    fn batches(
        session: SessionId,
        addr: ca::GraphAddr,
    ) -> impl Fn(u64, u8, &[i64]) -> InboundAction {
        let ep = push_entrypoint(&[0]);
        move |timestamp, peer, values: &[i64]| InboundAction {
            timestamp,
            origin: PeerId([peer; 32]),
            graph: addr,
            data: proto::encode(&Action::SetState {
                path: vec![0],
                values: values.iter().copied().map(Datum::I64).collect(),
                eval: single_push_source(&ep),
            }),
            ..inbound(session)
        }
    }

    #[test]
    fn rejoining_an_open_head_rejects_delayed_writes_and_their_fused_evals() {
        let (mut world, head, session, name) = replay_world();
        world.init_resource::<CollabSessions>();
        world.init_resource::<CollabRuntime>();
        world.add_observer(crate::on_leave_session);
        world.add_observer(forget_session_actions);
        world.add_observer(prune_write_stamps::<head::ClosedEvent>);
        let graph = replay_graph();
        let addr = ca::graph_addr(&graph);
        world.resource_mut::<Registry>().commit_graph_to_name(
            Duration::ZERO,
            addr,
            || graph,
            &name,
        );
        let batch = batches(session, addr);
        world
            .resource_mut::<ActionInbox>()
            .receive(batch(42, 1, &[2]));
        world.run_system_once(apply_remote_actions).unwrap();

        world.trigger(LeaveSessionEvent { session });
        world.flush();
        assert!(world.get::<SessionRef>(head).is_none());
        world.entity_mut(head).insert(SessionRef(session));
        let mut inbox = world.resource_mut::<ActionInbox>();
        inbox.receive(batch(41, 1, &[1]));
        inbox.receive(batch(42, 1, &[2]));
        world.run_system_once(apply_remote_actions).unwrap();
        let vm = &world.non_send::<head::HeadVms>()[&head];
        assert_eq!(node::state::extract::<isize>(vm, &[0]).unwrap(), Some(2));
        assert_eq!(world.resource::<Observed>().0, [2]);

        world
            .resource_mut::<ActionInbox>()
            .receive(batch(43, 1, &[3]));
        world.run_system_once(apply_remote_actions).unwrap();
        assert_eq!(world.resource::<Observed>().0, [2, 3]);

        world.trigger(LeaveSessionEvent { session });
        world.despawn(head);
        world.trigger(head::ClosedEvent {
            entity: head,
            head: ca::Head::Branch(name),
        });
        assert!(world.resource::<ActionInbox>().last_applied.is_empty());
    }

    #[test]
    fn reordered_batches_replay_each_accepted_step_before_its_eval() {
        let (mut world, _, session, name) = replay_world();
        let graph = replay_graph();
        let addr = ca::graph_addr(&graph);
        let batch = batches(session, addr);
        let mut inbox = world.resource_mut::<ActionInbox>();
        inbox.receive(batch(42, 1, &[1, 2]));
        inbox.receive(batch(41, 2, &[3]));
        world.run_system_once(apply_remote_actions).unwrap();
        assert_eq!(world.resource::<ActionInbox>().queue.len(), 2);
        assert!(world.resource::<Observed>().0.is_empty());

        world.resource_mut::<Registry>().commit_graph_to_name(
            Duration::ZERO,
            addr,
            || graph,
            &name,
        );
        world.run_system_once(apply_remote_actions).unwrap();
        assert_eq!(world.resource::<Observed>().0, [1, 2]);

        let mut inbox = world.resource_mut::<ActionInbox>();
        inbox.receive(batch(42, 1, &[4]));
        inbox.receive(batch(42, 2, &[5]));
        inbox.receive(batch(44, 2, &[]));
        inbox.receive(batch(43, 1, &[6]));
        world.run_system_once(apply_remote_actions).unwrap();
        assert_eq!(world.resource::<Observed>().0, [1, 2, 5, 6]);
        assert!(world.resource::<ActionInbox>().queue.is_empty());
        let mut entries = world.resource::<ActionLog>().entries();
        assert_eq!(entries.next().unwrap().summary, "set [0] = 2 (x2) +eval");
        assert_eq!(entries.count(), 2);
    }

    // During a drag, rate limiting can hold an unshipped pending while the
    // next frame's payloads arrive eval-first. The eval fuses into the held
    // pending. The frame's write must keep both the fused eval and the
    // earlier values. Otherwise the flushed `SetState` ships without the
    // eval or with steps missing.
    #[test]
    fn writes_batch_and_keep_the_fused_eval_in_either_order() {
        let (mut world, head, session, name) = capture_world();
        let path = vec![0usize];
        let entrypoint = push_entrypoint(&path);

        // Frame 1. The write and eval fuse into a pending held by the rate
        // limit.
        world.trigger(CaptureWrite {
            head,
            write: write(&path, 1.0),
        });
        world.trigger(CaptureEval {
            head,
            entrypoint: entrypoint.clone(),
        });
        // Frame 2 in the hazardous order. The eval fuses into the held
        // pending before the frame's own write lands.
        world.trigger(CaptureEval {
            head,
            entrypoint: entrypoint.clone(),
        });
        world.trigger(CaptureWrite {
            head,
            write: write(&path, 2.0),
        });

        let outbox = world.resource::<ActionOutbox>();
        let key = (session, name, path);
        let pending = outbox.pending.get(&key).expect("a pending write");
        assert_eq!(
            pending.values,
            vec![Datum::F64(1.0), Datum::F64(2.0)],
            "every step of the window must ship, oldest first"
        );
        assert!(
            pending.eval.is_some(),
            "the fused eval must survive the newer write"
        );
        assert!(outbox.evals.is_empty(), "no standalone eval may leak");
    }

    #[test]
    fn batch_cap_drops_the_oldest_value() {
        let (mut world, head, session, name) = capture_world();
        let path = vec![0usize];
        for i in 0..(MAX_BATCHED_WRITES + 2) {
            world.trigger(CaptureWrite {
                head,
                write: write(&path, i as f64),
            });
        }
        let outbox = world.resource::<ActionOutbox>();
        let key = (session, name, path);
        let pending = outbox.pending.get(&key).expect("a pending write");
        assert_eq!(pending.values.len(), MAX_BATCHED_WRITES);
        assert_eq!(pending.values.front(), Some(&Datum::F64(2.0)));
        assert_eq!(
            pending.values.back(),
            Some(&Datum::F64((MAX_BATCHED_WRITES + 1) as f64))
        );
    }
}
