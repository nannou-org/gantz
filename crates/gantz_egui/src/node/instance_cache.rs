//! A per-head cache of reified working-graph node instances.
//!
//! The working graph stores nodes as [`NodeData`]. Rendering needs the typed
//! form, so each pass reifies node weights through the app's [`NodeCodec`].
//! That costs a datum clone, a serde decode and a box allocation per node.
//! [`NodeInstances`] retains those instances between passes, so the
//! steady-state cost per node is one structural equality check.
//!
//! Correctness rests on the [`crate::NodeUi`] contract. An instance is a
//! pure function of the `NodeData` it was reified from. All non-CA state
//! lives in the VM or egui memory. Reusing a cached instance is therefore
//! indistinguishable from a fresh reify. Each entry carries the `NodeData`
//! it was reified from as its validity witness. The entry is valid exactly
//! while the stored weight equals that witness. External mutations of the
//! graph such as undo, paste, collab edits or checkout need no hooks. A
//! rewritten weight misses and reifies fresh.
//!
//! A weight from a newer gantz can hold data that this build's node type
//! drops. Each fresh entry records what its round trip loses. See
//! [`InstanceEntry::lost`]. [`NodeInstances::write_back`] never writes such
//! a node, so an edit cannot drop data that this build does not recognise.

use crate::node::{NodeCodec, NodeUiInstance};
use gantz_ca::{ContentAddr, NodeData};
use gantz_core::data::ReifyNodeError;
use std::collections::{HashMap, HashSet, hash_map::Entry};

/// A cached reified instance paired with the weight it was reified from.
pub struct InstanceEntry {
    /// The `NodeData` this instance was reified from. It is the validity
    /// witness. [`NodeInstances::write_back`] updates it after an edit.
    pub src: NodeData,
    /// The reified instance and its eraser.
    pub inst: NodeUiInstance,
    /// The address of the instance's data when it was reified or last
    /// written back. Change-tracking validation compares against it, since a
    /// weight from another build may not erase back to `src` exactly.
    pub baseline: ContentAddr,
    /// The parts of `src` that this build's node type drops. See
    /// [`NodeData::lost_in`]. A node with any is never written back.
    pub lost: Vec<String>,
}

/// A cache of reified node instances for one head's working graph, keyed by
/// node index.
///
/// An entry is valid exactly while the stored weight equals its
/// [`InstanceEntry::src`] witness. The cache is index-keyed like the other
/// per-node working-graph state such as VM state, layout and selection. It
/// must be migrated through the same [`crate::ops::Reindex`] replay on node
/// removal. See [`NodeInstances::apply_reindex`]. A missed migration is safe
/// because the witness check catches it, but it wastes a reify.
#[derive(Default)]
pub struct NodeInstances {
    entries: HashMap<usize, InstanceEntry>,
    /// Stored weights already warned about by [`NodeInstances::write_back`].
    warned: HashSet<ContentAddr>,
}

impl InstanceEntry {
    fn reify(codec: &NodeCodec, data: &NodeData) -> Result<Self, ReifyNodeError> {
        let inst = codec.reify(data)?;
        let (baseline, lost) = match inst.erase() {
            Ok(roundtrip) => (roundtrip.content_addr(), data.lost_in(&roundtrip)),
            Err(_) => (data.content_addr(), Vec::new()),
        };
        Ok(Self {
            src: data.clone(),
            inst,
            baseline,
            lost,
        })
    }
}

impl NodeInstances {
    /// Borrow the current instance. A read-only pane can populate the cache
    /// even when no graph scene is open.
    pub(crate) fn get_or_reify(
        &mut self,
        codec: &NodeCodec,
        n_ix: usize,
        data: &NodeData,
    ) -> Result<&NodeUiInstance, ReifyNodeError> {
        let entry = match self.entries.entry(n_ix) {
            Entry::Occupied(slot) if slot.get().src == *data => slot,
            slot => match InstanceEntry::reify(codec, data) {
                Ok(entry) => slot.insert_entry(entry),
                Err(err) => {
                    if let Entry::Occupied(stale) = slot {
                        stale.remove();
                    }
                    return Err(err);
                }
            },
        };
        Ok(&entry.into_mut().inst)
    }

    /// Remove and return the entry for the node at index `n_ix`. It is the
    /// cached entry when its witness equals `data`. Otherwise it is a
    /// freshly reified one with `src` cloned from `data`. Any stale entry is
    /// dropped either way.
    ///
    /// `Err` is the codec's decode failure, for example an unknown tag. That
    /// is the caller's placeholder path. No entry is retained on failure.
    pub fn take(
        &mut self,
        codec: &NodeCodec,
        n_ix: usize,
        data: &NodeData,
    ) -> Result<InstanceEntry, ReifyNodeError> {
        if let Some(entry) = self.entries.remove(&n_ix) {
            if entry.src == *data {
                return Ok(entry);
            }
        }
        InstanceEntry::reify(codec, data)
    }

    /// Write an edited entry's node into `weight`, then restore the entry.
    /// Returns whether `weight` changed.
    ///
    /// A node that holds data this build does not recognise is never written,
    /// since the write would drop that data. See [`InstanceEntry::lost`]. Its
    /// edit is dropped with a warning, once per stored weight, and the next
    /// pass reifies the unchanged weight.
    pub fn write_back(
        &mut self,
        n_ix: usize,
        mut entry: InstanceEntry,
        weight: &mut NodeData,
    ) -> bool {
        if !entry.lost.is_empty() {
            if self.warned.insert(entry.src.content_addr()) {
                log::warn!(
                    "node {n_ix} ({}) holds data this gantz does not recognise ({}). \
                     Its edit is dropped.",
                    entry.src.tag,
                    entry.lost.join(", "),
                );
            }
            return false;
        }
        match entry.inst.erase() {
            Ok(node_data) => {
                entry.baseline = node_data.content_addr();
                entry.src = node_data.clone();
                *weight = node_data;
                self.put(n_ix, entry);
                true
            }
            Err(e) => {
                log::error!("node {n_ix}: failed to erase edited node, edit dropped: {e}");
                false
            }
        }
    }

    /// Restore an entry after its pass, making it available to the next
    /// [`NodeInstances::take`].
    pub fn put(&mut self, n_ix: usize, entry: InstanceEntry) {
        self.entries.insert(n_ix, entry);
    }

    /// Return an entry to the cache after a UI pass over its node. Returns
    /// whether `weight` changed.
    ///
    /// A pass that marked a CA-affecting change writes the entry back. See
    /// [`NodeInstances::write_back`]. Any other entry is put back as it is.
    /// With `validate`, an unmarked entry whose node no longer erases to its
    /// baseline is dropped with a warning instead. Its edit is then lost
    /// exactly as it would be without the cache. See the `changed` contract
    /// on [`crate::NodeUi`].
    pub fn restore(
        &mut self,
        n_ix: usize,
        entry: InstanceEntry,
        weight: &mut NodeData,
        changed: bool,
        validate: bool,
    ) -> bool {
        if changed {
            return self.write_back(n_ix, entry, weight);
        }
        if validate && entry.lost.is_empty() {
            match entry.inst.erase() {
                Ok(node_data) if node_data.content_addr() != entry.baseline => {
                    log::warn!(
                        "node {n_ix} ({}): CA-affecting state changed without a \
                         `changed` response. The edit was dropped. See `NodeUi`.",
                        entry.src.tag,
                    );
                    return false;
                }
                Ok(_) => (),
                Err(e) => {
                    log::warn!("node {n_ix}: change-tracking validation failed to erase: {e}");
                    return false;
                }
            }
        }
        self.put(n_ix, entry);
        false
    }

    /// A read-only lookup that hits only on a valid cached entry. `None` on
    /// a miss or a stale witness. For probes that must not pay a reify. The
    /// caller decides whether to fall back to a transient one.
    pub fn peek(&self, n_ix: usize, data: &NodeData) -> Option<&NodeUiInstance> {
        let entry = self.entries.get(&n_ix)?;
        (entry.src == *data).then_some(&entry.inst)
    }

    /// Replay a [`crate::ops::remove_nodes`] reindex onto the cache keys.
    /// Removed nodes' entries are dropped. Swapped nodes' entries follow them
    /// to their new index. This mirrors
    /// [`crate::ops::Reindex::apply_to_index`].
    pub fn apply_reindex(&mut self, reindex: &crate::ops::Reindex) {
        for op in &reindex.0 {
            self.entries.remove(&op.removed);
            if let Some(from) = op.moved_from {
                if let Some(entry) = self.entries.remove(&from) {
                    self.entries.insert(op.removed, entry);
                }
            }
        }
    }

    /// Drop all entries. The next pass reifies every node fresh. Use it when
    /// the whole graph is replaced, for example on head checkout, to bound
    /// memory.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// The number of cached entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the cache holds no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::{Reindex, RemoveOp};

    fn codec() -> NodeCodec {
        crate::test_node::codec()
    }

    fn expr_data(src: &str) -> NodeData {
        gantz_core::data::erase_node_typed(&gantz_core::node::Expr::new(src).unwrap()).unwrap()
    }

    /// The cached instance's heap address. It is stable across `Box` moves,
    /// so it witnesses whether a take returned the same instance or a fresh
    /// one.
    fn inst_ptr(entry: &InstanceEntry) -> *const () {
        &*entry.inst.node as *const dyn crate::NodeUi as *const ()
    }

    #[test]
    fn read_only_probes_share_instances_with_edits_and_evict_stale_entries() {
        let codec = codec();
        let old = expr_data("(+ $l $r)");
        let new = expr_data("(* $l $r)");
        let mut cache = NodeInstances::default();
        cache.get_or_reify(&codec, 0, &old).unwrap();
        let entry = cache.take(&codec, 0, &old).unwrap();
        let ptr = inst_ptr(&entry);
        cache.put(0, entry);
        let hit = cache.get_or_reify(&codec, 0, &old).unwrap();
        assert_eq!(&*hit.node as *const dyn crate::NodeUi as *const (), ptr);
        let fresh = cache.get_or_reify(&codec, 0, &new).unwrap();
        assert_eq!(fresh.erase().unwrap(), new);
        assert!(cache.peek(0, &new).is_some());

        let mut unknown = new;
        unknown.tag = "NotInTheManifest".to_string();
        assert!(cache.get_or_reify(&codec, 0, &unknown).is_err());
        assert!(cache.is_empty());
    }

    // A take after a put with an equal witness returns the same instance.
    #[test]
    fn take_hits_on_equal_data() {
        let codec = codec();
        let data = expr_data("(+ $l $r)");
        let mut cache = NodeInstances::default();
        let entry = cache.take(&codec, 0, &data).unwrap();
        let ptr = inst_ptr(&entry);
        cache.put(0, entry);
        let entry = cache.take(&codec, 0, &data).unwrap();
        assert_eq!(inst_ptr(&entry), ptr);
        // The instance still erases back to the witness.
        assert_eq!(entry.inst.erase().unwrap(), data);
    }

    // A differing weight reifies fresh and drops the stale entry.
    #[test]
    fn take_misses_on_changed_data() {
        let codec = codec();
        let old = expr_data("(+ $l $r)");
        let new = expr_data("(* $l $r)");
        let mut cache = NodeInstances::default();
        let entry = cache.take(&codec, 0, &old).unwrap();
        cache.put(0, entry);
        // Simulates an external mutation such as undo, paste, collab or
        // checkout. The stored weight changed out-of-band with no hooks
        // involved. The fresh reify is witnessed semantically. The dropped
        // stale box's address may be reused, so pointer inequality would be
        // flaky.
        let entry = cache.take(&codec, 0, &new).unwrap();
        assert_eq!(entry.inst.erase().unwrap(), new);
        assert_eq!(entry.src, new);
        cache.put(0, entry);
        assert_eq!(cache.len(), 1);
    }

    // An unknown tag fails without retaining anything. The slot still works
    // for a later known tag. A later failure also evicts that now stale
    // entry.
    #[test]
    fn take_err_retains_nothing() {
        let codec = codec();
        let mut unknown = expr_data("(+ $l $r)");
        unknown.tag = "NotInTheManifest".to_string();
        let mut cache = NodeInstances::default();
        assert!(cache.take(&codec, 0, &unknown).is_err(), "empty slot");
        assert!(cache.is_empty(), "empty slot");
        let known = expr_data("(+ $l $r)");
        let entry = cache.take(&codec, 0, &known).unwrap();
        cache.put(0, entry);
        assert_eq!(cache.len(), 1);
        assert!(cache.take(&codec, 0, &unknown).is_err(), "stale slot");
        assert!(cache.is_empty(), "stale slot");
    }

    // The edit path is erase to new data, update the witness, put. The entry
    // then hits on the new data and misses on the old.
    #[test]
    fn edit_updates_witness() {
        let codec = codec();
        let old = expr_data("(+ $l $r)");
        let new = expr_data("(* $l $r)");
        let mut cache = NodeInstances::default();
        let mut entry = cache.take(&codec, 0, &old).unwrap();
        // Stand-in for an in-place UI edit of the instance.
        entry.inst = codec.reify(&new).unwrap();
        entry.src = entry.inst.erase().unwrap();
        let ptr = inst_ptr(&entry);
        cache.put(0, entry);
        // Hits on the new data with the same instance.
        let entry = cache.take(&codec, 0, &new).unwrap();
        assert_eq!(inst_ptr(&entry), ptr);
        cache.put(0, entry);
        // Misses on the old data. The fresh reify erases back to `old`. The
        // dropped cached instance would have erased to `new`. Pointer
        // inequality would be flaky under allocator reuse.
        let entry = cache.take(&codec, 0, &old).unwrap();
        assert_eq!(entry.inst.erase().unwrap(), old);
    }

    // `peek` hits only on a valid witness and never mutates the cache.
    #[test]
    fn peek_checks_witness() {
        let codec = codec();
        let data = expr_data("(+ $l $r)");
        let other = expr_data("(* $l $r)");
        let mut cache = NodeInstances::default();
        assert!(cache.peek(0, &data).is_none());
        let entry = cache.take(&codec, 0, &data).unwrap();
        cache.put(0, entry);
        assert!(cache.peek(0, &data).is_some());
        assert!(cache.peek(0, &other).is_none());
        assert!(cache.peek(1, &data).is_none());
        assert_eq!(cache.len(), 1);
    }

    // Reindex replay drops the removed slot's entry. The swapped node's entry
    // follows it down, consistent with `Reindex::apply_to_index`.
    #[test]
    fn apply_reindex_migrates_entries() {
        let codec = codec();
        let datas: Vec<_> = ["(+ $l $r)", "(* $l $r)", "(- $l $r)"]
            .iter()
            .map(|s| expr_data(s))
            .collect();
        let mut cache = NodeInstances::default();
        let mut ptrs = vec![];
        for (i, d) in datas.iter().enumerate() {
            let entry = cache.take(&codec, i, d).unwrap();
            ptrs.push(inst_ptr(&entry));
            cache.put(i, entry);
        }
        // Remove index 1 from a 3-node graph. Node 2 swaps down into slot 1.
        let reindex = Reindex(vec![RemoveOp {
            removed: 1,
            moved_from: Some(2),
        }]);
        cache.apply_reindex(&reindex);
        assert_eq!(cache.len(), 2);
        assert_eq!(reindex.apply_to_index(2), Some(1));
        // Slot 1 now hits on node 2's data with node 2's instance.
        let entry = cache.take(&codec, 1, &datas[2]).unwrap();
        assert_eq!(inst_ptr(&entry), ptrs[2]);
        cache.put(1, entry);
        // Slot 0 is untouched, slot 2 is gone.
        assert!(cache.peek(0, &datas[0]).is_some());
        assert!(cache.peek(2, &datas[2]).is_none());
    }

    // A weight holding data this build's node type drops is never written
    // back, so an edit cannot lose that data.
    #[test]
    fn a_node_with_unknown_data_is_never_written_back() {
        let codec = codec();
        let mut data = expr_data("(+ $l $r)");
        let gantz_ca::Datum::Map(entries) = &mut data.data else {
            panic!("a map");
        };
        let future = gantz_ca::Datum::Str("from a newer gantz".to_string());
        entries.push(("future".to_string(), future));
        data.canonicalize();
        let mut cache = NodeInstances::default();
        let mut entry = cache.take(&codec, 0, &data).unwrap();
        assert_eq!(entry.lost, vec!["future".to_string()]);
        // Stand-in for an in-place UI edit of the instance.
        entry.inst = codec.reify(&expr_data("(* $l $r)")).unwrap();
        let mut weight = data.clone();
        assert!(!cache.write_back(0, entry, &mut weight));
        assert_eq!(weight, data);
        assert!(cache.is_empty());
    }

    // An edit to a node this build reads whole is written back, and the
    // entry hits on the new weight.
    #[test]
    fn an_edit_writes_back_and_updates_the_baseline() {
        let codec = codec();
        let old = expr_data("(+ $l $r)");
        let new = expr_data("(* $l $r)");
        let mut cache = NodeInstances::default();
        let mut entry = cache.take(&codec, 0, &old).unwrap();
        assert!(entry.lost.is_empty());
        assert_eq!(entry.baseline, old.content_addr());
        entry.inst = codec.reify(&new).unwrap();
        let mut weight = old;
        assert!(cache.write_back(0, entry, &mut weight));
        assert_eq!(weight, new);
        let entry = cache.take(&codec, 0, &new).unwrap();
        assert_eq!(entry.baseline, new.content_addr());
    }

    // A restore of an unmarked pass keeps the entry and leaves the weight.
    #[test]
    fn restore_keeps_an_unchanged_entry() {
        let codec = codec();
        let data = expr_data("(+ $l $r)");
        let mut cache = NodeInstances::default();
        let entry = cache.take(&codec, 0, &data).unwrap();
        let mut weight = data.clone();
        assert!(!cache.restore(0, entry, &mut weight, false, true));
        assert_eq!(weight, data);
        assert!(cache.peek(0, &data).is_some());
    }

    // A restore of a marked pass writes the edit back.
    #[test]
    fn restore_writes_back_a_marked_edit() {
        let codec = codec();
        let old = expr_data("(+ $l $r)");
        let new = expr_data("(* $l $r)");
        let mut cache = NodeInstances::default();
        let mut entry = cache.take(&codec, 0, &old).unwrap();
        entry.inst = codec.reify(&new).unwrap();
        let mut weight = old;
        assert!(cache.restore(0, entry, &mut weight, true, true));
        assert_eq!(weight, new);
        assert!(cache.peek(0, &new).is_some());
    }

    // An unmarked edit persists in the cached instance unless validation is
    // on. Validation drops the entry, so the next take reifies the stored
    // weight.
    #[test]
    fn restore_validation_drops_an_unmarked_edit() {
        let codec = codec();
        let old = expr_data("(+ $l $r)");
        let new = expr_data("(* $l $r)");
        let mut cache = NodeInstances::default();
        for validate in [false, true] {
            let mut entry = cache.take(&codec, 0, &old).unwrap();
            entry.inst = codec.reify(&new).unwrap();
            let mut weight = old.clone();
            assert!(!cache.restore(0, entry, &mut weight, false, validate));
            assert_eq!(weight, old);
            assert_eq!(cache.peek(0, &old).is_some(), !validate);
        }
    }
}
