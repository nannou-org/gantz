//! Private audio buses, buffer table slots and synth node IDs.

use bevy_ecs::entity::Entity;
use gantz_plyphon::BusKey;
use std::collections::{HashMap, hash_map::Entry};
use std::time::Duration;
use web_time::Instant;

#[cfg(test)]
mod tests;

/// The minimum time a crossfade-retired synth keeps running before its deferred
/// free. Its fade gains ramp to zero over their own lags. A `LagControl` decays
/// to 0.1% within its lag, so this floor covers [`gantz_plyphon::FADE_LAG`]. A
/// longer gain lag extends the deadline to match.
pub(super) const FADE_GRACE: Duration = Duration::from_millis(100);
const BUS_GRACE: Duration = FADE_GRACE.saturating_mul(2);

/// The first node id the driver gives a synth. plyphon hands out automatic
/// node ids from 1000, and the two must not mix, so the driver's ids start
/// well above them.
const FIRST_NODE_ID: i32 = 1 << 20;

/// The size of the engine's buffer table. Scope streams and buffers share
/// it.
pub(super) const MAX_BUFFERS: usize = 1024;

/// How long a freed index waits before reuse. The last blocks of a retired
/// synth and its free command can still be in flight. A reuse must not put a
/// new buffer or stream under an index that a fading synth can still see.
const BUFFER_GRACE: Duration = Duration::from_millis(200);

/// A run of consecutive private audio-bus channels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Run {
    start: usize,
    len: usize,
}

/// Old and new widths can coexist during a fade or a failed replacement.
type BusId = (Entity, BusKey, usize);

/// One read or write binding. The synth holds it until the engine accepts the free.
#[must_use = "release the lease when the synth retires or fails to spawn"]
pub(super) struct BusLease {
    id: BusId,
    pub(super) start: usize,
}

struct HeldRun {
    run: Run,
    bindings: usize,
    /// A sibling may have retired before the engine rejected the last spawn.
    reuse_after: Option<Instant>,
}

/// Allocates consecutive private audio channels shared by all bindings of a bus.
#[derive(Default)]
pub(super) struct BusAlloc {
    /// Free runs, sorted by start and coalesced.
    free: Vec<Run>,
    /// Live allocations.
    allocated: HashMap<BusId, HeldRun>,
    /// Quarantined runs, returned to `free` once their deadline passes.
    graveyard: Vec<(Run, Instant)>,
}

impl BusAlloc {
    /// An allocator over the `count` private channels starting at `first`.
    pub(super) fn new(first: usize, count: usize) -> Self {
        BusAlloc {
            free: vec![Run {
                start: first,
                len: count,
            }],
            ..Default::default()
        }
    }

    /// Share an existing run or reserve a fresh one. `None` means the range is exhausted.
    pub(super) fn acquire(
        &mut self,
        head: Entity,
        key: BusKey,
        channels: usize,
    ) -> Option<BusLease> {
        let id = (head, key, channels);
        if let Some(held) = self.allocated.get_mut(&id) {
            held.bindings += 1;
            return Some(BusLease {
                id,
                start: held.run.start,
            });
        }
        let ix = self.free.iter().position(|r| r.len >= channels)?;
        let run = Run {
            start: self.free[ix].start,
            len: channels,
        };
        if self.free[ix].len == channels {
            self.free.remove(ix);
        } else {
            self.free[ix].start += channels;
            self.free[ix].len -= channels;
        }
        self.allocated.insert(
            id.clone(),
            HeldRun {
                run,
                bindings: 1,
                reuse_after: None,
            },
        );
        Some(BusLease {
            id,
            start: run.start,
        })
    }

    /// A failed spawn (`None`) needs no grace. A queued node free may still be in flight.
    pub(super) fn release(&mut self, leases: Vec<BusLease>, retired_at: Option<Instant>) {
        for lease in leases {
            let Entry::Occupied(mut entry) = self.allocated.entry(lease.id) else {
                continue;
            };
            let held = entry.get_mut();
            if let Some(now) = retired_at {
                held.reuse_after = Some(now + BUS_GRACE);
            }
            held.bindings -= 1;
            if held.bindings == 0 {
                let held = entry.remove();
                match held.reuse_after {
                    Some(deadline) => self.graveyard.push((held.run, deadline)),
                    None => self.insert_free(held.run),
                }
            }
        }
    }

    /// Return quarantined runs whose deadline has passed to the free list.
    pub(super) fn sweep(&mut self, now: Instant) {
        let mut ready = Vec::new();
        self.graveyard.retain(|(run, deadline)| {
            let due = *deadline <= now;
            if due {
                ready.push(*run);
            }
            !due
        });
        for run in ready {
            self.insert_free(run);
        }
    }

    /// Insert into the sorted free list, coalescing adjacent runs.
    fn insert_free(&mut self, run: Run) {
        let ix = self.free.partition_point(|r| r.start < run.start);
        self.free.insert(ix, run);
        if ix + 1 < self.free.len()
            && self.free[ix].start + self.free[ix].len == self.free[ix + 1].start
        {
            self.free[ix].len += self.free[ix + 1].len;
            self.free.remove(ix + 1);
        }
        if ix > 0 && self.free[ix - 1].start + self.free[ix - 1].len == self.free[ix].start {
            self.free[ix - 1].len += self.free[ix].len;
            self.free.remove(ix);
        }
    }
}

/// Allocates buffer table indices for scope streams and held buffers. Both
/// use one allocator, because plyphon keeps them in one table.
///
/// Index 0 is never used. plyphon units clamp a bufnum below 0 to 0, so `-1`
/// and an unset bufnum param both read slot 0. An empty slot 0 makes them
/// read silence. A freed index waits [`BUFFER_GRACE`] before reuse.
pub(super) struct BufnumAlloc {
    free: Vec<usize>,
    next: usize,
    /// One past the highest valid index, the engine's table size.
    cap: usize,
    /// Freed indices awaiting the end of their grace before returning to `free`.
    graveyard: Vec<(usize, Instant)>,
}

impl BufnumAlloc {
    /// An allocator over indices `1..cap`.
    pub(super) fn new(cap: usize) -> Self {
        BufnumAlloc {
            free: Vec::new(),
            next: 1,
            cap,
            graveyard: Vec::new(),
        }
    }

    /// A free index, reused if available, else a fresh one. `None` when the
    /// table is full.
    pub(super) fn alloc(&mut self) -> Option<usize> {
        if let Some(index) = self.free.pop() {
            return Some(index);
        }
        if self.next >= self.cap {
            log::error!(
                "bevy_gantz_plyphon: buffer table full ({} slots); a scope or buffer is \
                 not installed",
                self.cap
            );
            return None;
        }
        let index = self.next;
        self.next += 1;
        Some(index)
    }

    /// Quarantine `index` until `now + BUFFER_GRACE`, after which [`sweep`](Self::sweep)
    /// returns it to the free list.
    pub(super) fn free(&mut self, index: usize, now: Instant) {
        self.graveyard.push((index, now + BUFFER_GRACE));
    }

    /// Return quarantined bufnums whose grace has passed to the free list.
    pub(super) fn sweep(&mut self, now: Instant) {
        self.graveyard.retain(|(index, deadline)| {
            let due = *deadline <= now;
            if due {
                self.free.push(*index);
            }
            !due
        });
    }
}

impl Default for BufnumAlloc {
    fn default() -> Self {
        BufnumAlloc::new(MAX_BUFFERS)
    }
}

/// Allocates the node id of each synth the driver spawns. An id is never
/// reused while the driver runs, so a stale command can never reach a newer
/// synth.
pub(super) struct NodeIds {
    next: i32,
}

impl NodeIds {
    /// A fresh node id.
    pub(super) fn alloc(&mut self) -> i32 {
        let id = self.next;
        self.next = self.next.checked_add(1).unwrap_or(FIRST_NODE_ID);
        id
    }
}

impl Default for NodeIds {
    fn default() -> Self {
        NodeIds {
            next: FIRST_NODE_ID,
        }
    }
}
