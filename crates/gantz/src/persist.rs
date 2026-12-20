//! Off-thread, debounced persistence of app state to the [`Pkv`] store.
//!
//! [`PersistPlugin`] wires up the whole thing. On a debounced input the persist
//! systems serialize the current state into a `(key, value)` batch on the main
//! thread and hand it to a [`Persister`]. On native a background [`IoTaskPool`]
//! worker does the fsync'd writes off the render thread. On wasm they are
//! written inline. Both writers keep unfinished writes for the next batch.
//! On native exit the app drains and joins the worker.
//!
//! This is self-contained by design, so it can later lift into a reusable
//! persistence crate for downstream gantz apps.

use crate::storage::Pkv;
use crate::window;
use bevy::prelude::*;
use bevy::window::{PrimaryWindow, Window};
use bevy_egui::EguiContexts;
use bevy_gantz::{
    FocusedHead, HeadTabOrder, HeadVms, OpenHead, OpenHeadDataReadOnly, Registry,
    debounced_input::{DebouncedEvent, DebouncedInputEvent, DebouncedInputPlugin},
};
use bevy_gantz_egui::GuiState;
use gantz_store::Save;

#[cfg(not(target_arch = "wasm32"))]
use bevy::tasks::{IoTaskPool, Task, block_on};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Arc, Mutex};

/// Registers off-thread, debounced persistence of the app's state.
///
/// Expects the [`Pkv`] resource and a `DebouncedInputPlugin<DebouncedInputEvent>`
/// to be present. The latter also drives layout settling, so it lives in the
/// app.
pub struct PersistPlugin;

/// The registry content already stored or handed to the writer.
#[derive(Default, Deref, DerefMut, Resource)]
pub struct Persisted(pub gantz_store::PersistedRegistry);

impl Plugin for PersistPlugin {
    fn build(&self, app: &mut App) {
        // A vault sync changes the registry without any input, so it persists
        // too.
        #[cfg(feature = "collab")]
        let due = on_message::<DebouncedInputEvent>
            .or_eager(resource_exists_and_changed::<bevy_gantz_collab::PersistedVaultSynced>);
        #[cfg(not(feature = "collab"))]
        let due = on_message::<DebouncedInputEvent>;
        app.add_plugins(DebouncedInputPlugin::<PersistEguiMemory>::new(0.3))
            // No ordering against the load systems is needed. The worker only
            // locks the store when draining a batch, which cannot happen before
            // the first `Update`.
            .add_systems(Startup, setup_persister)
            .add_systems(
                Update,
                persist_resources
                    // After `settle_layout`, so a layout commit settled this frame
                    // and its seeded view are saved in the same pass.
                    .after(bevy_gantz_egui::settle_layout)
                    .run_if(due)
                    .run_if(store_writable),
            )
            .add_systems(
                Update,
                persist_egui_memory
                    .run_if(on_message::<PersistEguiMemory>)
                    .run_if(store_writable),
            );
        // Native only. Wasm writes inline, and the runner consumes the World, so
        // this cannot run after `run()`. The exit systems run in `Last` too, and
        // the app stops at the end of that frame, so this must follow them.
        #[cfg(not(target_arch = "wasm32"))]
        app.add_systems(Last, flush_on_exit.after(bevy::window::ExitSystems));
    }
}

type Batch = Vec<(String, String)>;

/// Hands persistence batches to a background writer on native, or writes
/// them inline on the main thread on wasm.
///
/// The platform split lives here, so the persist systems stay
/// platform-agnostic. They build a batch and call [`Self::submit`].
#[derive(Resource)]
struct Persister {
    #[cfg(not(target_arch = "wasm32"))]
    tx: async_channel::Sender<Batch>,
    #[cfg(not(target_arch = "wasm32"))]
    task: Option<Task<()>>,
    store: Pkv,
    pending: Batch,
}

impl Persister {
    /// Hand a batch of `(key, value)` writes off for persistence.
    ///
    /// Write inline on wasm or if the native worker has stopped.
    fn submit(&mut self, batch: Batch) {
        #[cfg(not(target_arch = "wasm32"))]
        let batch = match self.tx.try_send(batch) {
            Ok(()) => return,
            Err(e) => {
                error!("persist: worker unavailable, writing inline: {e}");
                e.into_inner()
            }
        };
        write_batch(&mut *self.store.0.lock().unwrap(), &mut self.pending, batch);
    }

    /// Flush the worker's queue and join it before the process exits.
    ///
    /// `close` lets the worker drain queued batches before `recv` errors, so the
    /// final batch is written. `block_on` waits for that drain.
    #[cfg(not(target_arch = "wasm32"))]
    fn shutdown(&mut self) {
        self.tx.close();
        if let Some(task) = self.task.take() {
            block_on(task);
        }
    }
}

/// Stop before writing indices or agreements that depend on a failed write.
/// Retry the unfinished suffix on the next batch, even if the batch is empty.
/// A newer value for the same key supersedes any outstanding write.
fn write_batch(store: &mut impl Save, pending: &mut Batch, batch: Batch) {
    gantz_store::coalesce_writes(pending, batch);
    for (i, (key, value)) in pending.iter().enumerate() {
        if let Err(e) = store.set_string(key, value) {
            error!("persist: {key}: {e}");
            pending.drain(..i);
            return;
        }
    }
    pending.clear();
}

#[cfg(not(target_arch = "wasm32"))]
async fn write_batches(store: Arc<Mutex<impl Save>>, rx: async_channel::Receiver<Batch>) {
    let mut pending = Batch::new();
    while let Ok(batch) = rx.recv().await {
        write_batch(&mut *store.lock().unwrap(), &mut pending, batch);
    }
    if !pending.is_empty() {
        write_batch(&mut *store.lock().unwrap(), &mut pending, Batch::new());
    }
}

fn spawn_persister(store: Pkv) -> Persister {
    #[cfg(not(target_arch = "wasm32"))]
    let (tx, rx) = async_channel::unbounded();
    Persister {
        #[cfg(not(target_arch = "wasm32"))]
        tx,
        #[cfg(not(target_arch = "wasm32"))]
        task: Some(IoTaskPool::get().spawn(write_batches(store.0.clone(), rx))),
        store,
        pending: Batch::new(),
    }
}

/// Spawn the background disk writer, sharing the populated store.
fn setup_persister(pkv: Res<Pkv>, mut cmds: Commands) {
    cmds.insert_resource(spawn_persister(pkv.clone()));
}

/// Whether the store may be written. See
/// [`bevy_gantz::storage::StoreReadOnly`].
fn store_writable(read_only: Option<Res<bevy_gantz::storage::StoreReadOnly>>) -> bool {
    read_only.is_none()
}

/// Collect the registry, heads, gui and window into a `(key, value)` batch
/// to persist. Views, demos, descriptions and node state ride the registry's
/// sections.
///
/// Registry writes dedup against `persisted`. Pass a cleared tracker, see
/// [`gantz_store::PersistedRegistry::cleared`], to force a complete
/// write. Everything else is written each call.
fn collect_batch_to_persist(
    registry: &Registry,
    persisted: &mut gantz_store::PersistedRegistry,
    gui_state: &GuiState,
    tab_order: &HeadTabOrder,
    focused: &FocusedHead,
    heads_query: &Query<OpenHeadDataReadOnly, With<OpenHead>>,
    window: Option<&Window>,
) -> Batch {
    let mut batch = gantz_store::BatchWriter::default();
    gantz_store::save_registry_incremental(&mut batch, registry, persisted);
    crate::app::save_open_heads(&mut batch, tab_order, focused, heads_query);
    bevy_gantz_egui::storage::save_gui_state(&mut batch, gui_state);
    if let Some(window) = window {
        window::save(&mut batch, window);
    }
    batch.take()
}

/// Store the node state of each open head in the registry, so that the writes
/// that follow carry it.
fn save_states(
    registry: &mut ResMut<Registry>,
    vms: &HeadVms,
    heads_query: &Query<OpenHeadDataReadOnly, With<OpenHead>>,
) {
    for data in heads_query.iter() {
        bevy_gantz::head::save_state(registry, vms, data);
    }
}

fn persist_resources(
    mut registry: ResMut<Registry>,
    vms: NonSend<HeadVms>,
    mut persisted: ResMut<Persisted>,
    gui_state: Res<GuiState>,
    mut persister: ResMut<Persister>,
    tab_order: Res<HeadTabOrder>,
    focused: Res<FocusedHead>,
    heads_query: Query<OpenHeadDataReadOnly, With<OpenHead>>,
    primary_window: Query<&Window, With<PrimaryWindow>>,
    #[cfg(feature = "collab")] vault: Res<bevy_gantz_collab::PersistedVaultSynced>,
) {
    let start = web_time::Instant::now();
    save_states(&mut registry, &vms, &heads_query);
    let window = primary_window.single().ok();
    let batch = collect_batch_to_persist(
        &registry,
        &mut persisted,
        &gui_state,
        &tab_order,
        &focused,
        &heads_query,
        window,
    );
    #[cfg(feature = "collab")]
    let batch = [batch, vault_batch(&vault)].concat();
    let writes = batch.len();
    persister.submit(batch);
    debug!(
        "submitted state ({:?}, {writes} writes, {} graphs, {} commits tracked)",
        start.elapsed(),
        persisted.graphs_len(),
        persisted.commits_len(),
    );
}

/// The vault agreement's writes. They go after the registry's in the same
/// batch, so a crash can leave the agreement behind the registry but never
/// ahead of it.
#[cfg(feature = "collab")]
fn vault_batch(vault: &bevy_gantz_collab::PersistedVaultSynced) -> Batch {
    let mut batch = gantz_store::BatchWriter::default();
    if let Some(synced) = &vault.0 {
        bevy_gantz_collab::storage::save_vault_synced(&mut batch, synced);
    }
    batch.take()
}

/// Debounced event driving egui-memory persistence. It runs on a slower
/// cadence than the registry persist, so the two do not fsync on the same
/// frame.
#[derive(Message)]
struct PersistEguiMemory;

impl DebouncedEvent for PersistEguiMemory {
    fn debounced(_triggered_by_focus_loss: bool) -> Self {
        Self
    }
}

/// Persist egui memory on the [`PersistEguiMemory`] debounce.
fn persist_egui_memory(mut persister: ResMut<Persister>, mut ctxs: EguiContexts) {
    let start = web_time::Instant::now();
    let mut batch = gantz_store::BatchWriter::default();
    if let Ok(ctx) = ctxs.ctx_mut() {
        bevy_gantz_egui::storage::save_egui_memory(&mut batch, ctx);
    }
    persister.submit(batch.take());
    debug!("submitted egui memory ({:?})", start.elapsed());
}

/// On exit, write the full current state and drain the worker before quitting.
///
/// A cleared tracker forces a complete registry write. This is a backstop
/// for any blob tracked as persisted but not yet drained by the worker. FIFO
/// order and `shutdown` guarantee it lands last. egui memory is left to the
/// worker's normal drain. A read-only store is not written.
#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::too_many_arguments)]
fn flush_on_exit(
    mut exit: MessageReader<AppExit>,
    mut registry: ResMut<Registry>,
    vms: NonSend<HeadVms>,
    persisted: Res<Persisted>,
    gui_state: Res<GuiState>,
    mut persister: ResMut<Persister>,
    tab_order: Res<HeadTabOrder>,
    focused: Res<FocusedHead>,
    heads_query: Query<OpenHeadDataReadOnly, With<OpenHead>>,
    primary_window: Query<&Window, With<PrimaryWindow>>,
    read_only: Option<Res<bevy_gantz::storage::StoreReadOnly>>,
    #[cfg(feature = "collab")] vault: Res<bevy_gantz_collab::PersistedVaultSynced>,
) {
    if exit.read().next().is_none() {
        return;
    }
    if read_only.is_none() {
        save_states(&mut registry, &vms, &heads_query);
        let mut full = persisted.cleared();
        let window = primary_window.single().ok();
        let batch = collect_batch_to_persist(
            &registry,
            &mut full,
            &gui_state,
            &tab_order,
            &focused,
            &heads_query,
            window,
        );
        #[cfg(feature = "collab")]
        let batch = [batch, vault_batch(&vault)].concat();
        persister.submit(batch);
    }
    persister.shutdown();
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use std::task::{Context, Waker};

    struct FailOnce {
        key: Option<String>,
        written: Batch,
    }

    impl Save for FailOnce {
        type Err = &'static str;

        fn set_string(&mut self, key: &str, value: &str) -> Result<(), Self::Err> {
            if self.key.as_deref() == Some(key) {
                self.key = None;
                return Err("write failed");
            }
            self.written.push((key.into(), value.into()));
            Ok(())
        }
    }

    #[test]
    fn worker_retries_content_and_index_before_shutdown() {
        let mut registry = gantz_ca::Registry::default();
        registry.add_graph(gantz_ca::DataGraph::default());
        let mut persisted = gantz_store::PersistedRegistry::default();
        let mut writer = gantz_store::BatchWriter::default();
        gantz_store::save_registry_incremental(&mut writer, &registry, &mut persisted);
        let first = writer.take();
        gantz_store::save_registry_incremental(&mut writer, &registry, &mut persisted);
        let unchanged = writer.take();
        assert!(unchanged.is_empty());
        assert_eq!(first.len(), 2);

        for (i, (key, _)) in first.iter().enumerate() {
            let store = Arc::new(Mutex::new(FailOnce {
                key: Some(key.clone()),
                written: Batch::new(),
            }));
            let (tx, rx) = async_channel::unbounded();
            let mut worker = std::pin::pin!(write_batches(store.clone(), rx));
            let mut cx = Context::from_waker(Waker::noop());
            tx.try_send(first.clone()).unwrap();
            assert!(worker.as_mut().poll(&mut cx).is_pending());
            assert_eq!(store.lock().unwrap().written, first[..i]);
            for _ in 0..2 {
                tx.try_send(unchanged.clone()).unwrap();
                assert!(worker.as_mut().poll(&mut cx).is_pending());
                assert_eq!(store.lock().unwrap().written, first);
            }
        }
    }

    #[test]
    fn an_edited_section_still_precedes_its_pending_index_and_agreement() {
        use gantz_ca::{Datum, Key, Liveness, MergePolicy, Registry, Value};
        let mut registry = Registry::default();
        let mut persisted = gantz_store::PersistedRegistry::default();
        let mut edit = |value| {
            registry.set_section_value(
                "foo",
                MergePolicy::KeepExisting,
                Liveness::Pinned,
                Key::Name("test".parse().unwrap()),
                Value::Datum(Datum::F64(value)),
            );
            let mut writer = gantz_store::BatchWriter::default();
            gantz_store::save_registry_incremental(&mut writer, &registry, &mut persisted);
            writer.take()
        };
        let mut first = edit(1.0);
        let mut expected = edit(2.0);
        assert_eq!(first.len(), 2);
        assert_eq!(expected.len(), 1);
        first.push(("vault-synced".into(), "agreement".into()));
        let mut store = FailOnce {
            key: Some(first[0].0.clone()),
            written: Batch::new(),
        };
        let mut pending = Batch::new();
        write_batch(&mut store, &mut pending, first.clone());
        store.key = Some(first[0].0.clone());
        write_batch(&mut store, &mut pending, expected.clone());
        assert!(store.written.is_empty());
        write_batch(&mut store, &mut pending, Batch::new());
        expected.extend(first.into_iter().skip(1));
        assert_eq!(store.written, expected);
    }

    #[test]
    fn newer_write_supersedes_a_pending_retry() {
        let mut store = FailOnce {
            key: Some("index".into()),
            written: Batch::new(),
        };
        let mut pending = Batch::new();
        let old = vec![("index".into(), "old".into())];
        let new = vec![
            ("content".into(), "data".into()),
            ("index".into(), "new".into()),
        ];
        write_batch(&mut store, &mut pending, old);
        write_batch(&mut store, &mut pending, new.clone());
        write_batch(&mut store, &mut pending, Batch::new());
        assert_eq!(store.written, new);
    }

    /// An exit ends the app with the frame that reports it, so the last save
    /// must run in that frame. With no window, the first frame is that frame.
    #[test]
    fn the_last_frame_flushes_the_store() {
        let dir = std::env::temp_dir().join(format!("gantz-flush-{}", std::process::id()));
        let pkv = Pkv::new(bevy_pkv::PkvStore::new_in_dir(&dir));
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            bevy::input::InputPlugin,
            bevy::window::WindowPlugin {
                primary_window: None,
                ..default()
            },
            bevy_gantz::GantzPlugin,
            DebouncedInputPlugin::<DebouncedInputEvent>::new(0.25),
            PersistPlugin,
        ))
        .insert_resource(pkv.clone())
        .init_resource::<Persisted>()
        .init_resource::<GuiState>();
        #[cfg(feature = "collab")]
        app.init_resource::<bevy_gantz_collab::PersistedVaultSynced>();
        let name: gantz_ca::Name = "g".parse().unwrap();
        let graph = gantz_ca::DataGraph::default();
        let addr = gantz_ca::graph_addr(&graph);
        let mut registry = app.world_mut().resource_mut::<Registry>();
        let commit = registry.commit_graph(std::time::Duration::ZERO, None, addr, || graph);
        registry.set_head(name.clone(), commit);

        app.update();
        assert!(app.should_exit().is_some());
        let (stored, _) = gantz_store::load_registry(&pkv);
        drop((app, pkv));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(stored.head(&name), Some(commit));
    }
}
