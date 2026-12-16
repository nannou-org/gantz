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

/// Consecutive-run allocation, key stability, and width-change realloc.
#[test]
fn bus_alloc_allocates_stable_consecutive_runs() {
    let e = entities(1);
    let base = Instant::now();
    let mut alloc = BusAlloc::new(4, 12);
    let a = alloc
        .get_or_alloc((e[0], BusKey::Bus(vec![1])), 2, base)
        .expect("2 channels");
    assert_eq!(a, Run { start: 4, len: 2 });
    let b = alloc
        .get_or_alloc((e[0], BusKey::Bus(vec![2])), 3, base)
        .expect("3 channels");
    assert_eq!(b, Run { start: 6, len: 3 });
    // Same key and width gives the same run, so an unchanged region's baked
    // channel stays valid.
    assert_eq!(
        alloc.get_or_alloc((e[0], BusKey::Bus(vec![1])), 2, base),
        Some(a)
    );
    // A width change re-allocates. The old run is quarantined, not reused.
    let a2 = alloc
        .get_or_alloc((e[0], BusKey::Bus(vec![1])), 4, base)
        .expect("4 channels");
    assert_eq!(a2, Run { start: 9, len: 4 });
    assert!(alloc.graveyard.iter().any(|(run, _)| *run == a));
}

/// Quarantined runs return to the free list only after their deadline, and
/// coalesce so wide runs stay allocatable.
#[test]
fn bus_alloc_quarantines_then_coalesces() {
    let e = entities(1);
    let base = Instant::now();
    let mut alloc = BusAlloc::new(0, 4);
    let a = alloc
        .get_or_alloc((e[0], BusKey::Bus(vec![1])), 2, base)
        .expect("a");
    let b = alloc
        .get_or_alloc((e[0], BusKey::Bus(vec![2])), 2, base)
        .expect("b");
    assert_eq!((a.start, b.start), (0, 2));
    // Exhausted while both are live.
    assert_eq!(
        alloc.get_or_alloc((e[0], BusKey::Bus(vec![3])), 1, base),
        None
    );
    // Released runs stay quarantined until the deadline passes...
    alloc.release_head(e[0], base);
    alloc.sweep(base);
    assert_eq!(
        alloc.get_or_alloc((e[0], BusKey::Bus(vec![3])), 1, base),
        None
    );
    // ...then coalesce back into one allocatable 4-wide run.
    alloc.sweep(base + FADE_GRACE * 2);
    assert_eq!(
        alloc.get_or_alloc((e[0], BusKey::Bus(vec![3])), 4, base),
        Some(Run { start: 0, len: 4 }),
    );
}

#[test]
fn retain_head_quarantines_only_unused_runs_of_that_head() {
    let heads = entities(2);
    let now = Instant::now();
    let mut alloc = BusAlloc::new(0, 3);
    let kept = BusKey::Bus(vec![1]);
    let removed = BusKey::Bus(vec![2]);
    for key in [
        (heads[0], kept.clone()),
        (heads[0], removed.clone()),
        (heads[1], removed.clone()),
    ] {
        alloc.get_or_alloc(key, 1, now).unwrap();
    }

    alloc.retain_head(heads[0], now, |key| key == &kept);
    assert!(alloc.allocated.contains_key(&(heads[0], kept)));
    assert!(alloc.allocated.contains_key(&(heads[1], removed.clone())));
    assert_eq!(
        alloc.get_or_alloc((heads[0], removed.clone()), 1, now),
        None
    );
    alloc.sweep(now + FADE_GRACE * 2);
    assert_eq!(
        alloc.get_or_alloc((heads[0], removed), 1, now),
        Some(Run { start: 1, len: 1 })
    );
}
