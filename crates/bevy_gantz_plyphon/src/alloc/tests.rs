use super::*;
use crate::tests::entities;

/// A freed bufnum is quarantined, not reused immediately, and only returns
/// to the pool once its grace has passed.
#[test]
fn bufnum_alloc_quarantines_then_reuses() {
    let mut a = BufnumAlloc::default();
    let b0 = a.alloc().unwrap();
    let _b1 = a.alloc().unwrap();
    let base = Instant::now();
    a.free(b0, base);
    // Immediately, a fresh index is handed out, not the quarantined one.
    assert_ne!(a.alloc(), Some(b0));
    // A sweep before the grace expires keeps it quarantined.
    a.sweep(base);
    assert_ne!(a.alloc(), Some(b0));
    // After the grace, the freed index returns to the pool.
    a.sweep(base + BUFFER_GRACE + Duration::from_millis(1));
    assert_eq!(a.alloc(), Some(b0));
}

/// Index 0 is never handed out, so a `-1` or unset bufnum reads an empty
/// slot. The allocator stops at its cap.
#[test]
fn bufnum_alloc_starts_at_one_and_caps() {
    let mut a = BufnumAlloc::new(3);
    assert_eq!(a.alloc(), Some(1));
    assert_eq!(a.alloc(), Some(2));
    assert_eq!(a.alloc(), None);
}

/// Node ids start above plyphon's automatic ids and never repeat, and the
/// counter wraps back to the start rather than overflow.
#[test]
fn node_ids_start_high_and_do_not_repeat() {
    let mut ids = NodeIds::default();
    assert_eq!(ids.alloc(), FIRST_NODE_ID);
    assert_eq!(ids.alloc(), FIRST_NODE_ID + 1);
    let mut last = NodeIds { next: i32::MAX };
    assert_eq!(last.alloc(), i32::MAX);
    assert_eq!(last.alloc(), FIRST_NODE_ID);
}

#[test]
fn bus_alloc_shares_runs_by_head_key_and_width() {
    let e = entities(2);
    let mut alloc = BusAlloc::new(4, 8);
    let a = BusKey::Bus(vec![1]);
    let b = BusKey::Bus(vec![2]);
    let reader = alloc.acquire(e[0], a.clone(), 2).unwrap();
    let other_bus = alloc.acquire(e[0], b, 1).unwrap();
    let other_head = alloc.acquire(e[1], a.clone(), 2).unwrap();
    let wider = alloc.acquire(e[0], a.clone(), 3).unwrap();
    assert_eq!(
        (reader.start, other_bus.start, other_head.start, wider.start),
        (4, 6, 7, 9)
    );
    let writer = alloc.acquire(e[0], a, 2).unwrap();
    assert_eq!(reader.start, writer.start);
}

#[test]
fn bus_alloc_quarantines_then_coalesces() {
    let head = entities(1)[0];
    let now = Instant::now();
    let mut alloc = BusAlloc::new(0, 4);
    let a = alloc.acquire(head, BusKey::Bus(vec![1]), 2).unwrap();
    let b = alloc.acquire(head, BusKey::Bus(vec![2]), 2).unwrap();
    let other = BusKey::Bus(vec![3]);
    assert!(alloc.acquire(head, other.clone(), 1).is_none());
    alloc.release(vec![a, b], Some(now));
    alloc.sweep(now);
    assert!(alloc.acquire(head, other.clone(), 1).is_none());
    alloc.sweep(now + BUS_GRACE);
    assert_eq!(alloc.acquire(head, other, 4).unwrap().start, 0);
}

#[test]
fn rejected_spawn_preserves_the_grace_of_a_retired_sibling() {
    let head = entities(1)[0];
    let now = Instant::now();
    let mut alloc = BusAlloc::new(0, 1);
    let key = BusKey::Bus(vec![1]);
    let live = alloc.acquire(head, key.clone(), 1).unwrap();
    let pending = alloc.acquire(head, key, 1).unwrap();
    alloc.release(vec![live], Some(now));
    alloc.release(vec![pending], None);
    let other = BusKey::Bus(vec![2]);
    assert!(alloc.acquire(head, other.clone(), 1).is_none());
    alloc.sweep(now + BUS_GRACE);
    assert_eq!(alloc.acquire(head, other, 1).unwrap().start, 0);
}
