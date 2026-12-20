//! The serve and announce plane. Local tips are mirrored into the
//! runtime-owned served store and broadcast to peers.

use crate::{SessionState, Sessions};
use gantz_ca::{self as ca, SectionEntry};
use gantz_collab::{Command, GossipMsg, Handle, PeerId, SessionId};
use std::collections::BTreeSet;
use std::time::Duration;
use web_time::Instant;

const DIGEST_INTERVAL: Duration = Duration::from_secs(15);

/// The maximum tip entries per gossip `Tips` message, keeping each message
/// well under iroh-gossip's size limit.
const TIPS_PER_MSG: usize = 16;

/// Broadcast changed tips on a local edit and periodic digests even in a
/// quiet session. Mirror the advertised heads before either broadcast.
/// Clears the dirty flag and returns the announced tips.
pub fn announce(
    sessions: &mut Sessions,
    registry: &ca::Registry,
    handle: &Handle,
    origin: PeerId,
) -> Vec<(SessionId, ca::Name, ca::CommitAddr)> {
    let mut announced = Vec::new();
    let dirty = std::mem::take(&mut sessions.dirty);
    let now = Instant::now();
    for (id, state) in sessions.sessions.iter_mut() {
        let due = now.duration_since(state.last_digest) >= DIGEST_INTERVAL;
        if state.joining || !(dirty || due) {
            continue;
        }
        let scope = gantz_edit::resync::session_scope(registry, &state.branch_name());
        let heads = scoped_heads(registry, &scope);
        // Fast-forwards do not mark sessions dirty. Mirror them here
        // without walking unchanged histories on every tick.
        if dirty
            || heads.len() != state.served_heads.len()
            || heads
                .iter()
                .any(|(n, tip)| state.served_heads.get(*n) != Some(tip))
        {
            serve_scope(handle, state, registry, &scope);
        }
        if due {
            state.last_digest = now;
            state.seq += 1;
            let msg = GossipMsg::Digest {
                origin,
                seq: state.seq,
                n_names: heads.len() as u32,
                digest: gantz_collab::heads_digest(heads.iter().copied()),
            };
            let _ = handle
                .cmds
                .try_send(Command::Broadcast { session: *id, msg });
        }
        if !dirty {
            continue;
        }
        let mut changed = Vec::new();
        for (name, tip) in heads {
            if state.last_announced.get(name) == Some(&tip) {
                continue;
            }
            let Some(commit) = registry.commits().get(&tip) else {
                continue;
            };
            state.last_announced.insert(name.clone(), tip);
            changed.push((name.clone(), tip, commit.graph));
        }
        for chunk in changed.chunks(TIPS_PER_MSG) {
            state.seq += 1;
            let msg = GossipMsg::Tips {
                origin,
                seq: state.seq,
                changed: chunk.to_vec(),
            };
            let _ = handle
                .cmds
                .try_send(Command::Broadcast { session: *id, msg });
        }
        announced.extend(changed.into_iter().map(|(n, tip, _)| (*id, n, tip)));
    }
    announced
}

/// In name order for [`gantz_collab::heads_digest`].
pub(crate) fn scoped_heads<'a>(
    registry: &ca::Registry,
    scope: &'a BTreeSet<ca::Name>,
) -> Vec<(&'a ca::Name, ca::CommitAddr)> {
    scope
        .iter()
        .filter_map(|name| Some((name, registry.head(name)?)))
        .collect()
}

/// Mirror the scoped closure of `scope` into the session's served store via
/// [`Command::Update`]. One reachability walk from the scoped tips via
/// [`ca::closure_from`] surfaces every required commit, graph and
/// content-referenced blob, nested references included. In-scope metadata
/// section entries ride along, so peers place synced nodes where their
/// author put them.
///
/// The runtime owns the store, so `state`'s served-content shadows keep the
/// update incremental without reading it back. Inserts are content-addressed
/// and idempotent, so shadow loss only costs a re-send.
pub fn serve_scope(
    handle: &Handle,
    state: &mut SessionState,
    registry: &ca::Registry,
    scope: &BTreeSet<ca::Name>,
) {
    let tips = scope.iter().filter_map(|n| registry.head(n));
    let live = ca::closure_from(registry, tips);
    let mut commits = Vec::new();
    let mut graphs = Vec::new();
    let mut blobs = Vec::new();
    for &addr in &live.commits {
        if state.served_commits.contains(&addr) {
            continue;
        }
        let Some(commit) = registry.commits().get(&addr) else {
            continue;
        };
        state.served_commits.insert(addr);
        commits.push((addr, commit.clone()));
    }
    for &ga in &live.graphs {
        if state.served_graphs.contains(&ga) {
            continue;
        }
        let Some(graph) = registry.graph(&ga) else {
            continue;
        };
        state.served_graphs.insert(ga);
        graphs.push((ga, graph.clone()));
    }
    for (section, addrs) in &live.blobs {
        let Some(store) = registry.blobs().get(section) else {
            continue;
        };
        for &addr in addrs {
            let key = (section.clone(), addr);
            if state.served_blobs.contains(&key) {
                continue;
            }
            let Some(bytes) = store.get(&addr) else {
                continue;
            };
            state.served_blobs.insert(key);
            blobs.push((section.clone(), store.liveness, addr, bytes.clone()));
        }
    }
    // In-scope metadata is the section entries keyed by scoped names or
    // content in the closure. The `heads` section travels as the head list.
    // Address-keyed entries have no scoping rule and stay local.
    let mut sections = Vec::new();
    for (id, section) in registry.sections() {
        if id.as_str() == ca::HEADS_ID {
            continue;
        }
        for (key, value) in &section.entries {
            let in_scope = match key {
                ca::Key::Commit(ca) => live.commits.contains(ca),
                ca::Key::Name(name) => scope.contains(name),
                ca::Key::Graph(ga) => live.graphs.contains(ga),
                ca::Key::Addr(_) => false,
            };
            if !in_scope {
                continue;
            }
            let entry = (id.clone(), key.clone());
            if state.served_sections.contains(&entry) {
                continue;
            }
            state.served_sections.insert(entry);
            sections.push(SectionEntry {
                id: id.clone(),
                policy: section.policy,
                liveness: section.liveness,
                key: key.clone(),
                value: value.clone(),
            });
        }
    }
    let removed: Vec<_> = state
        .served_heads
        .keys()
        .filter(|name| !scope.contains(*name) || registry.head(name).is_none())
        .cloned()
        .collect();
    for name in &removed {
        state.served_heads.remove(name);
        state.last_announced.remove(name);
    }
    if !removed.is_empty() {
        state.served_sections.retain(|(_, key)| match key {
            ca::Key::Name(n) => scope.contains(n) && registry.head(n).is_some(),
            _ => true,
        });
    }
    let mut heads = Vec::new();
    for name in scope {
        let Some(tip) = registry.head(name) else {
            continue;
        };
        if state.served_heads.insert(name.clone(), tip) != Some(tip) {
            heads.push((name.clone(), tip));
        }
    }
    if heads.is_empty()
        && removed.is_empty()
        && commits.is_empty()
        && graphs.is_empty()
        && blobs.is_empty()
        && sections.is_empty()
    {
        return;
    }
    let _ = handle.cmds.try_send(Command::Update {
        session: state.session.id,
        heads,
        removed,
        commits,
        graphs,
        sections,
        blobs,
    });
}
