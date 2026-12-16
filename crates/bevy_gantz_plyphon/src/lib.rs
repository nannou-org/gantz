//! Bevy + plyphon DSP runtime for gantz.
//!
//! [`PlyphonPlugin`] owns the dsp engine. At startup it opens a cpal output
//! stream on its own audio thread, running [`plyphon::World::fill_at`] so the
//! engine clock is anchored to the host. It keeps the [`plyphon::Controller`]
//! and [`plyphon::Nrt`] handles. Each update, after [`bevy_gantz::VmSet`], it
//! derives one synthdef per part of each open head's DSP subgraph, rooted at
//! its `~out` outputs and `~scopeout` monitors. The parts are the
//! `~bus`-and-stage-cut regions, plus one spawn per instanced nested-graph ref
//! of its child's shared, content-named defs. Those are installed once and
//! spawned per instance, see [`gantz_plyphon::instance`]. Parts reconcile with
//! the running synths via the [`gantz_plyphon::Backend`] seam whenever the
//! head's committed graph changes. Unchanged parts keep their synths and
//! their unit state, such as oscillator phase and delay lines. Changed parts
//! are crossfade-replaced.
//!
//! The bridge runs both ways. Control values drive dsp params via
//! `set_control`. Each `~scopeout` monitor's scope stream is drained here into
//! the node's ring-buffer state, so the control world can scope a dsp signal.
//!
//! Mixing across heads is free. Every head's `~out` synth writes to output bus
//! 0, and plyphon sums all synths on that bus. A muted tab holds its head's
//! `~out` fade gains at zero, see [`gantz_plyphon::FadeSink`].

use alloc::BusAlloc;
use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_gantz::{EntrypointSet, EvalEpoch, VmSet};
use driver::{HeadSynths, drive_synths};
use gantz_plyphon::{Config, DeriveStatus, Status};

pub use audio::on_worklet_thread;

/// Re-export of [`plyphon`] so downstream crates can implement custom units
/// against the exact version this runtime uses, without pinning it
/// separately. See [`PlyphonPlugin::with_units`].
pub use plyphon;

mod alloc;
mod audio;
mod driver;
#[cfg(test)]
mod tests;
mod ui;

/// A callback that registers custom plyphon units into the embedded engine's
/// [`plyphon::UnitRegistry`] at startup. See [`PlyphonPlugin::with_units`].
type UnitRegistrar = Box<dyn Fn(&mut plyphon::UnitRegistry) + Send + Sync>;

/// Editable DSP settings. The domain's [`Config`] as a bevy resource. It is
/// not persisted, so it resets to the defaults each session.
#[derive(Clone, Debug, Default, Resource)]
pub struct DspConfig(pub Config);

/// Read-only DSP status. The domain's [`Status`] as a bevy resource, written
/// at startup for the Settings > DSP tab to display.
#[derive(Clone, Debug, Default, Resource)]
pub struct DspStatus(pub Status);

/// A settings change emitted by the DSP settings tab. Carries the full
/// updated [`Config`], buffered for the settings-sync system to apply next
/// frame.
#[derive(Message)]
pub struct DspSettingsChanged(pub Config);

/// Per-head DSP derive status plus a readable rendering of the derived
/// program. The DSP analogue of `bevy_gantz`'s `Module` and `Diagnostics`
/// head components. Written by the synth driver on each structural sync,
/// which happens only when the head's committed graph changes. Heads the
/// driver never reaches carry no `DspHead`. Readers treat a missing component
/// as [`DeriveStatus::Pending`].
#[derive(Clone, Component, Debug, Default)]
pub struct DspHead {
    /// The most recent derivation's outcome.
    pub status: DeriveStatus,
    /// The number of `~out` sinks derived. Zero unless `status` is
    /// [`DeriveStatus::Ok`].
    pub outputs: usize,
    /// The derived program rendered as text by [`gantz_plyphon::describe_parts`], or the
    /// failure message.
    pub view: std::sync::Arc<str>,
    /// The per-port shapes recorded at derive time, merged across the head's
    /// parts. Instanced parts arrive absolutized by their instance path, see
    /// [`gantz_plyphon::instance`], so keys are node paths absolute to the
    /// head's root graph. Empty unless `status` is [`DeriveStatus::Ok`].
    pub shapes: std::sync::Arc<gantz_plyphon::PortShapes>,
}

/// Plugin wiring plyphon DSP into a gantz bevy app.
///
/// To use custom UGens, register them with [`with_units`](Self::with_units). A
/// node's [`NodeDsp::ugens`](gantz_plyphon::NodeDsp::ugens) can then name them in a
/// [`UnitSpec`](plyphon::UnitSpec).
///
/// # The domain plugin shape
///
/// This plugin is the reference for wiring a domain into a gantz app. It is a
/// plain bevy `Plugin` with no umbrella trait or plugin group. The plugin is
/// the domain's bevy-side assembly point. It can be added in any order
/// relative to the other gantz plugins:
///
/// - Cross-plugin resource reads, here the shared [`EvalEpoch`] clock, happen
///   in [`Plugin::finish`]. Bevy runs it after every plugin's `build` and
///   before the schedule first ticks.
/// - Contributions to shared collections go through `get_resource_or_init`
///   and push, never `insert_resource`. See [`bevy_gantz_egui::EntrypointFns`].
/// - GUI surfaces are provided by per-frame systems in `PreUpdate` that push
///   into the `First`-cleared collections. See [`bevy_gantz_egui::SettingsTabs`].
/// - The domain's own extension points, here [`with_units`](Self::with_units),
///   hang off the plugin itself.
pub struct PlyphonPlugin {
    unit_registrars: Vec<UnitRegistrar>,
}

impl Default for PlyphonPlugin {
    fn default() -> Self {
        Self {
            unit_registrars: Vec::new(),
        }
    }
}

impl PlyphonPlugin {
    /// A plugin with no custom units. Equivalent to [`default`](Self::default).
    pub fn new() -> Self {
        Self::default()
    }

    /// Register custom plyphon units into the embedded engine at startup, before
    /// any synth that names them is spawned. The callback gets the controller's
    /// [`plyphon::UnitRegistry`]. Call [`register`](plyphon::UnitRegistry::register)
    /// or `register_demand` once per unit. Chainable.
    ///
    /// ```ignore
    /// PlyphonPlugin::new().with_units(|reg| {
    ///     reg.register("Saw", Box::new(SawCtor));
    /// })
    /// ```
    pub fn with_units(
        mut self,
        f: impl Fn(&mut plyphon::UnitRegistry) + Send + Sync + 'static,
    ) -> Self {
        self.unit_registrars.push(Box::new(f));
        self
    }
}

impl Plugin for PlyphonPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<DspConfig>();
        ui::register(app);
        // The DSP domain's base graphs. See `bevy_gantz_egui::base`.
        app.world_mut()
            .get_resource_or_init::<bevy_gantz_egui::base::BaseSources>()
            .0
            .push(gantz_edit::base::BaseSource {
                name: "plyphon",
                bytes: gantz_plyphon::BASE_BYTES,
                renames: gantz_plyphon::BASE_RENAMES,
            });
        // Run once the `tick!` and `update!` drivers' triggered evaluations
        // have flushed, so the control values they queue are visible to the
        // param drain in the same frame.
        // An imported sample commits before the driver derives the new graph.
        app.add_systems(
            Update,
            drive_synths
                .after(VmSet)
                .after(EntrypointSet)
                .after(bevy_gantz_egui::node_import::poll_node_import),
        );
        app.world_mut()
            .get_resource_or_init::<bevy_gantz_egui::node_import::Importers>()
            .0
            .extend(gantz_plyphon::importers());
        // Keep the web audio callback's epoch anchor fresh.
        #[cfg(target_arch = "wasm32")]
        app.add_systems(Update, audio::refresh_clock_offset.before(drive_synths));
    }

    // Engine construction lives in `finish` rather than `build`. It reads the
    // shared `EvalEpoch` clock, which `GantzPlugin` inserts at build time.
    // `finish` runs after every plugin's `build` and before the schedule first
    // ticks, so plugin order does not matter and the systems registered above
    // find their resources on the first frame.
    fn finish(&self, app: &mut App) {
        // The shared monotonic epoch is the dsp clock's time base. The cpal
        // callback anchors the engine clock to it via `fill_at`, matching
        // the firing times queued into `%args`.
        let epoch = *app.world().resource::<EvalEpoch>();
        let mut head_synths = HeadSynths::default();
        let status = match audio::build_dsp_engine(epoch, &self.unit_registrars) {
            Some(engine) => {
                let status = Status {
                    present: true,
                    device: Some(engine.device.clone()),
                    sample_rate: engine.sample_rate,
                    channels: engine.out_channels,
                };
                head_synths.bus_alloc =
                    BusAlloc::new(engine.first_private_channel, engine.private_channels);
                app.insert_non_send(engine);
                status
            }
            None => {
                log::warn!("bevy_gantz_plyphon: no DSP output device; `~out` nodes will be silent");
                Status::default()
            }
        };
        app.insert_resource(DspStatus(status));
        // `HeadSynths` is a NonSend resource. It holds each `~scopeout`'s
        // scope `StreamConsumer`, which is a `!Sync` SPSC handle.
        app.insert_non_send(head_synths);
    }
}
