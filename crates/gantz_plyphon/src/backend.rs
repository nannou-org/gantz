//! The [`Backend`] seam between derived synthdefs and a running synth engine.
//!
//! [`Embedded`] drives an in-process [`plyphon::Controller`] directly, with
//! no OSC and no sockets. A `Remote` backend could serialise the same
//! operations to OSC for a networked engine. The compiler and nodes would be
//! unaffected.

use plyphon::synthdef::SynthDef;
use plyphon::{CommandTime, Controller, ControllerBatchCommand};

pub use plyphon::{AddAction, ROOT_GROUP_ID};

/// A sink for installing synthdefs and controlling synths. It abstracts over
/// an in-process engine such as [`Embedded`] or a networked one.
pub trait Backend {
    /// Install or replace a synth definition by name.
    fn install_synthdef(&mut self, def: SynthDef) -> Result<(), BackendError>;
    /// Free a previously installed synth definition by name.
    fn free_synthdef(&mut self, name: &str) -> Result<(), BackendError>;
    /// Spawn a synth with the node id `id` from the named def, at `action`
    /// relative to the node or group `target`. Each `(param, value)` in
    /// `controls` is in place before the synth's first block, so unit init
    /// sees it. The caller owns the node ids and must not reuse the id of a
    /// running synth. Placement matters across synthdef boundaries. A bus
    /// reader hears only writers computed earlier in the node tree this block,
    /// so writers must precede their readers.
    fn spawn(
        &mut self,
        id: i32,
        def_name: &str,
        target: i32,
        action: AddAction,
        controls: &[(usize, f32)],
    ) -> Result<(), BackendError>;
    /// Free a running synth or group by node id.
    fn free_node(&mut self, node: i32) -> Result<(), BackendError>;
    /// Set control parameter `param`, by index, of `node` to `value`
    /// immediately.
    fn set_control(&mut self, node: i32, param: usize, value: f32) -> Result<(), BackendError>;

    /// Set control parameter `param` of `node` to `value`, scheduled to take
    /// effect at the absolute OSC/NTP time `time_osc` on the engine's clock
    /// timeline.
    ///
    /// This is how timestamped control automation such as a `tick!`-driven
    /// chain lands sample-accurately. The default applies it immediately. A
    /// backend with a scheduling clock such as [`Embedded`] overrides it.
    fn set_control_at(
        &mut self,
        node: i32,
        param: usize,
        value: f32,
        time_osc: u64,
    ) -> Result<(), BackendError> {
        let _ = time_osc;
        self.set_control(node, param, value)
    }
}

/// An error issuing a command to a [`Backend`].
#[derive(Debug)]
pub enum BackendError {
    /// The backend's command queue is full.
    QueueFull,
    /// A synth could not be spawned, for example from an unknown or invalid
    /// def.
    Spawn(String),
}

/// The outcome of scheduling one batch of control updates.
#[derive(Debug)]
pub struct BatchReport {
    /// Pairs skipped for lack of budget or rejected by the backend.
    pub dropped: usize,
    /// Whether the backend accepted the last pair. False for an empty batch.
    pub final_accepted: bool,
}

/// A [`Backend`] that drives an in-process [`plyphon::Controller`] directly.
pub struct Embedded<'a> {
    /// The plyphon control handle.
    pub controller: &'a mut Controller,
}

impl<'a> Embedded<'a> {
    /// Wrap a mutable controller reference as an embedded backend.
    pub fn new(controller: &'a mut Controller) -> Self {
        Embedded { controller }
    }
}

impl Backend for Embedded<'_> {
    fn install_synthdef(&mut self, def: SynthDef) -> Result<(), BackendError> {
        // `add_synthdef` defers compilation to the first `spawn`, so it cannot
        // fail here. A `BuildError` surfaces from `spawn` instead.
        self.controller.add_synthdef(def);
        Ok(())
    }

    fn free_synthdef(&mut self, name: &str) -> Result<(), BackendError> {
        self.controller
            .free_def(name)
            .map(|_| ())
            .map_err(|_| BackendError::QueueFull)
    }

    fn spawn(
        &mut self,
        id: i32,
        def_name: &str,
        target: i32,
        action: AddAction,
        controls: &[(usize, f32)],
    ) -> Result<(), BackendError> {
        // Compiling sends the def install ahead of the batch. The batch then
        // lands the create and its controls in one block, all or none.
        let def_id = self
            .controller
            .ensure_compiled(def_name)
            .map_err(|e| match e {
                // Transient. The ring drains within a block, so the caller can
                // retry next frame rather than treat the spawn as broken.
                plyphon::SynthNewError::QueueFull => BackendError::QueueFull,
                e => BackendError::Spawn(format!("{e:?}")),
            })?;
        let create = ControllerBatchCommand::AddSynth {
            id,
            def_id,
            target,
            action,
        };
        let sets = controls
            .iter()
            .map(|&(param, value)| ControllerBatchCommand::SetControl {
                node: id,
                param,
                value,
            });
        let batch: Vec<ControllerBatchCommand> = std::iter::once(create).chain(sets).collect();
        self.controller
            .try_send_batch(&batch)
            .map_err(|_| BackendError::QueueFull)
    }

    fn free_node(&mut self, node: i32) -> Result<(), BackendError> {
        self.controller
            .free(node)
            .map_err(|_| BackendError::QueueFull)
    }

    fn set_control(&mut self, node: i32, param: usize, value: f32) -> Result<(), BackendError> {
        self.controller
            .set_control(node, param, value)
            .map_err(|_| BackendError::QueueFull)
    }

    fn set_control_at(
        &mut self,
        node: i32,
        param: usize,
        value: f32,
        time_osc: u64,
    ) -> Result<(), BackendError> {
        // Open a scheduling window for this one command, then restore immediate
        // mode. `set_control` pushes to the RT ring tagged with the window's time.
        // The World holds it until `time_osc` arrives, resolving it to a sample.
        self.controller.begin_scheduled(CommandTime::At(time_osc));
        let res = self
            .controller
            .set_control(node, param, value)
            .map_err(|_| BackendError::QueueFull);
        self.controller.end_scheduled();
        res
    }
}

/// Schedule a batch of `(time_osc, value)` control updates for one param,
/// spending at most `budget` sends.
///
/// Reserve the last available send for the final pair at its original time.
/// Return the number of skipped or rejected pairs. Use [`schedule_batch_report`]
/// to check whether the backend accepted the final pair.
pub fn schedule_batch<B: Backend>(
    backend: &mut B,
    node: i32,
    param: usize,
    batch: &[(u64, f32)],
    budget: &mut usize,
) -> usize {
    schedule_batch_report(backend, node, param, batch, budget).dropped
}

/// Like [`schedule_batch`], with the outcome of the final send.
pub fn schedule_batch_report<B: Backend>(
    backend: &mut B,
    node: i32,
    param: usize,
    batch: &[(u64, f32)],
    budget: &mut usize,
) -> BatchReport {
    let mut report = BatchReport {
        dropped: batch.len(),
        final_accepted: false,
    };
    if *budget > 0
        && let Some((last, rest)) = batch.split_last()
    {
        for &(when, value) in rest.iter().take(*budget - 1).chain([last]) {
            *budget -= 1;
            report.final_accepted = backend.set_control_at(node, param, value, when).is_ok();
            if report.final_accepted {
                report.dropped -= 1;
            }
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake {
        calls: Vec<(usize, f32, u64)>,
        reject: std::ops::Range<usize>,
    }

    impl Backend for Fake {
        fn install_synthdef(&mut self, _def: SynthDef) -> Result<(), BackendError> {
            unreachable!()
        }
        fn free_synthdef(&mut self, _name: &str) -> Result<(), BackendError> {
            unreachable!()
        }
        fn spawn(
            &mut self,
            _id: i32,
            _def_name: &str,
            _target: i32,
            _action: AddAction,
            _controls: &[(usize, f32)],
        ) -> Result<(), BackendError> {
            unreachable!()
        }
        fn free_node(&mut self, _node: i32) -> Result<(), BackendError> {
            unreachable!()
        }
        fn set_control(
            &mut self,
            _node: i32,
            _param: usize,
            _value: f32,
        ) -> Result<(), BackendError> {
            unreachable!()
        }
        fn set_control_at(
            &mut self,
            _node: i32,
            param: usize,
            value: f32,
            time_osc: u64,
        ) -> Result<(), BackendError> {
            let attempt = self.calls.len();
            self.calls.push((param, value, time_osc));
            if self.reject.contains(&attempt) {
                Err(BackendError::QueueFull)
            } else {
                Ok(())
            }
        }
    }

    fn batch(n: usize) -> Vec<(u64, f32)> {
        (0..n).map(|i| (i as u64, i as f32)).collect()
    }

    /// A batch within budget schedules every pair in order.
    #[test]
    fn schedules_all_within_budget() {
        let mut fake = Fake::default();
        let mut budget = 10;
        let dropped = schedule_batch(&mut fake, 1, 0, &batch(4), &mut budget);
        assert_eq!(dropped, 0);
        assert_eq!(budget, 6);
        assert_eq!(fake.calls.len(), 4);
        assert_eq!(fake.calls[3], (0, 3.0, 3));
    }

    /// A batch beyond the budget drops the middle, keeping the head and
    /// scheduling the final pair at its own time.
    #[test]
    fn over_budget_drops_middle_keeps_final() {
        let mut fake = Fake::default();
        let mut budget = 3;
        let report = schedule_batch_report(&mut fake, 1, 0, &batch(10), &mut budget);
        assert_eq!(report.dropped, 7);
        assert!(report.final_accepted);
        assert_eq!(budget, 0);
        assert_eq!(fake.calls.len(), 3);
        assert_eq!(fake.calls[0], (0, 0.0, 0));
        assert_eq!(fake.calls[1], (0, 1.0, 1));
        assert_eq!(fake.calls[2], (0, 9.0, 9));
    }

    /// An exhausted budget drops the whole batch without sending.
    #[test]
    fn exhausted_budget_drops_all() {
        let mut fake = Fake::default();
        let mut budget = 0;
        let report = schedule_batch_report(&mut fake, 1, 0, &batch(5), &mut budget);
        assert_eq!(report.dropped, 5);
        assert!(!report.final_accepted);
        assert!(fake.calls.is_empty());
    }

    /// A spawn's controls are in place before the synth's first block. The
    /// def plays its control param, so the first sample is the spawn value,
    /// not the def default.
    #[test]
    fn spawn_sets_controls_before_the_first_block() {
        use plyphon::synthdef::{InputRef, Param, UnitSpec};
        use plyphon::{Options, Rate, engine};

        let (mut controller, _nrt, mut world) = engine(Options {
            sample_rate: 48_000.0,
            output_channels: 1,
            ..Options::default()
        });
        let k2a = UnitSpec::new("K2A", Rate::Audio, vec![InputRef::Param(0)], 1);
        let out_inputs = vec![
            InputRef::Constant(0.0),
            InputRef::Unit { unit: 0, output: 0 },
        ];
        let out = UnitSpec::new("Out", Rate::Audio, out_inputs, 0);
        let def = SynthDef {
            name: "level".to_string(),
            params: vec![Param::control("level", 0.0)],
            units: vec![k2a, out],
        };
        let mut backend = Embedded::new(&mut controller);
        backend.install_synthdef(def).unwrap();
        backend
            .spawn(7_000, "level", ROOT_GROUP_ID, AddAction::Tail, &[(0, 0.5)])
            .expect("spawn");
        let mut block = [0.0f32; 64];
        world.fill(&mut block, 1);
        assert_eq!(block[0], 0.5, "the first sample plays the spawn control");
    }

    /// Rejected sends count as dropped without panicking.
    #[test]
    fn rejected_sends_count_as_dropped() {
        let mut fake = Fake {
            reject: 2..5,
            ..Fake::default()
        };
        let mut budget = 10;
        let report = schedule_batch_report(&mut fake, 1, 0, &batch(5), &mut budget);
        assert_eq!(report.dropped, 3);
        assert!(!report.final_accepted);
        assert_eq!(budget, 5);
        assert_eq!(fake.calls.len(), 5);
    }

    #[test]
    fn rejected_middle_send_does_not_mask_accepted_final() {
        let mut fake = Fake {
            reject: 1..2,
            ..Fake::default()
        };
        let mut budget = 3;
        let report = schedule_batch_report(&mut fake, 1, 0, &batch(3), &mut budget);
        assert_eq!(report.dropped, 1);
        assert!(report.final_accepted);
        assert_eq!(budget, 0);
    }
}
