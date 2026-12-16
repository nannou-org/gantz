use super::*;

/// Resolve `key` for a part that holds `refs`, at 48 kHz. `None` if the
/// buffer is missing or must retry.
fn resolve(
    controller: &mut Controller,
    state: &mut HeadSynths,
    assets: &BufferBlobs,
    refs: &mut Vec<BufferKey>,
    key: &BufferKey,
) -> Option<usize> {
    match resolve_buffer(controller, state, assets, refs, key.clone(), 48_000.0) {
        Resolved::Bound(bufnum) => Some(bufnum),
        Resolved::Missing | Resolved::Retry => None,
    }
}

/// A scratch buffer key for the node at `path` in `head`.
fn scratch(head: Entity, path: &[usize], frames: usize, channels: usize) -> BufferKey {
    BufferKey::Scratch {
        head,
        path: path.to_vec(),
        frames,
        channels,
        wavetable: false,
    }
}

/// The refcount held on `key`, if it is installed.
fn refcount(state: &HeadSynths, key: &BufferKey) -> Option<usize> {
    state.held.get(key).map(|h| h.refcount)
}

/// A scope stream and a resident asset get distinct indices, and neither
/// takes the empty slot 0.
#[test]
fn scope_and_resident_do_not_share_an_index() {
    let mut controller = test_controller();
    let mut state = HeadSynths::default();
    let (assets, addr) = one_asset();
    let scope = state.bufnum_alloc.alloc().unwrap();
    let mut refs = Vec::new();
    let key = BufferKey::Asset(addr);
    let bufnum = resolve(&mut controller, &mut state, &assets, &mut refs, &key).unwrap();
    assert_ne!(scope, 0);
    assert_ne!(bufnum, 0);
    assert_ne!(scope, bufnum);
}

/// A resident asset or a scratch buffer shared by two synths is installed
/// once, refcounted, and freed only when the last reference drops. A
/// respawn takes its reference before the old synth releases its own, so
/// the buffer and its contents survive.
#[test]
fn shared_buffer_refcounts_until_the_last_reference_drops() {
    let (assets, addr) = one_asset();
    let head = entities(1)[0];
    for (label, key, store) in [
        ("asset", BufferKey::Asset(addr), &assets),
        ("scratch", scratch(head, &[4], 64, 1), &EMPTY_BUFFERS),
    ] {
        let mut controller = test_controller();
        let mut state = HeadSynths::default();

        let mut a_refs = Vec::new();
        let bufnum = resolve(&mut controller, &mut state, store, &mut a_refs, &key).expect(label);
        assert_eq!(a_refs, vec![key.clone()], "{label}");
        assert_eq!(refcount(&state, &key), Some(1), "{label}");

        // A second synth shares the same bufnum and bumps the refcount.
        let mut b_refs = Vec::new();
        let bufnum2 = resolve(&mut controller, &mut state, store, &mut b_refs, &key).expect(label);
        assert_eq!(bufnum2, bufnum, "{label}");
        assert_eq!(refcount(&state, &key), Some(2), "{label}");

        // Freeing the first keeps the buffer resident for the second.
        free_buffers(&mut controller, &mut state, &a_refs, Instant::now());
        assert_eq!(refcount(&state, &key), Some(1), "{label}");

        // Freeing the last drops it and quarantines the bufnum.
        free_buffers(&mut controller, &mut state, &b_refs, Instant::now());
        assert_eq!(refcount(&state, &key), None, "{label}");
    }
}

/// Two references to the same asset within one part take a single refcount.
#[test]
fn resolve_buffer_dedups_within_a_part() {
    let mut controller = test_controller();
    let mut state = HeadSynths::default();
    let (assets, addr) = one_asset();
    let key = BufferKey::Asset(addr);
    let mut refs = Vec::new();
    resolve(&mut controller, &mut state, &assets, &mut refs, &key).unwrap();
    resolve(&mut controller, &mut state, &assets, &mut refs, &key).unwrap();
    assert_eq!(refs, vec![key.clone()]);
    assert_eq!(refcount(&state, &key), Some(1));
}

/// An asset absent from the store is missing. The node plays silence.
#[test]
fn resolve_buffer_missing_asset_is_missing() {
    let mut controller = test_controller();
    let mut state = HeadSynths::default();
    let (assets, _addr) = one_asset();
    let mut refs = Vec::new();
    let missing = BufferKey::Asset(ca::blob_addr(b"absent"));
    assert!(resolve(&mut controller, &mut state, &assets, &mut refs, &missing).is_none());
    assert!(refs.is_empty());
}

/// Scratch buffers are per head and per node path. A new shape is a new
/// buffer, so a running synth never sees its buffer replaced.
#[test]
fn scratch_buffers_are_unique_per_head_path_and_shape() {
    let mut controller = test_controller();
    let mut state = HeadSynths::default();
    let heads = entities(2);
    let keys = [
        scratch(heads[0], &[4], 64, 1),
        scratch(heads[1], &[4], 64, 1),
        scratch(heads[0], &[5], 64, 1),
        scratch(heads[0], &[4], 128, 1),
        scratch(heads[0], &[4], 64, 2),
    ];
    let mut refs = Vec::new();
    let bufnums: HashSet<usize> = keys
        .iter()
        .map(|k| resolve(&mut controller, &mut state, &EMPTY_BUFFERS, &mut refs, k).unwrap())
        .collect();
    assert_eq!(bufnums.len(), keys.len());
}

/// A full buffer table reads as missing, so the node plays silence.
#[test]
fn full_buffer_table_is_missing() {
    let mut controller = test_controller();
    let mut state = HeadSynths {
        bufnum_alloc: BufnumAlloc::new(2),
        ..HeadSynths::default()
    };
    let head = entities(1)[0];
    let mut refs = Vec::new();
    let first = scratch(head, &[0], 64, 1);
    let second = scratch(head, &[1], 64, 1);
    assert_eq!(
        resolve(
            &mut controller,
            &mut state,
            &EMPTY_BUFFERS,
            &mut refs,
            &first
        ),
        Some(1)
    );
    assert!(
        matches!(
            resolve_buffer(
                &mut controller,
                &mut state,
                &EMPTY_BUFFERS,
                &mut refs,
                second,
                48_000.0
            ),
            Resolved::Missing
        ),
        "a full table is missing, not a retry",
    );
}
