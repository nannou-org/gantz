use super::*;
use gantz_core::datum::{Datum, to_steel};
use plyphon::synthdef::{InputRef, Param, SynthDef, UnitSpec};
use plyphon::{Options, Rate, World};

struct Control {
    controller: Controller,
    _nrt: Nrt,
    world: World,
    synth: PartSynth,
    vm: Engine,
}

/// Play a single control as the output level. The install and spawn fill the
/// two-command ring until the first render.
fn control(value: f64, pending: &[(f64, f64)]) -> Control {
    let (mut controller, nrt, world) = plyphon::engine(Options {
        output_channels: 1,
        command_capacity: 2,
        ..Options::default()
    });
    let out = vec![
        InputRef::Constant(0.0),
        InputRef::Unit { unit: 0, output: 0 },
    ];
    controller.add_synthdef(SynthDef {
        name: "level".into(),
        params: vec![Param::control("level", 0.0)],
        units: vec![
            UnitSpec::new("K2A", Rate::Audio, vec![InputRef::Param(0)], 1),
            UnitSpec::new("Out", Rate::Audio, out, 0),
        ],
    });
    let node_id = controller
        .synth_new("level", ROOT_GROUP_ID, AddAction::Tail)
        .unwrap();
    let synth = PartSynth {
        node_id,
        key: 0,
        def_name: "level".into(),
        sig: 0,
        wiring: 0,
        params: vec![ParamSlot {
            node_path: vec![0],
            key: None,
            index: 0,
            last: Some(0.0),
            retry_at: None,
        }],
        resources: PartResources::default(),
        gains: vec![],
    };
    let mut vm = Engine::new_base();
    vm.register_value(
        gantz_core::ROOT_STATE,
        gantz_core::steel::SteelVal::empty_hashmap(),
    );
    let queue = pending
        .iter()
        .rev()
        .map(|&(t, v)| Datum::Seq(vec![Datum::F64(t), Datum::F64(v)]))
        .collect();
    let state = Datum::Map(vec![
        ("pending".into(), Datum::Seq(queue)),
        ("value".into(), Datum::F64(value)),
    ]);
    gantz_core::node::state::update_value(&mut vm, &[0], to_steel(&state)).unwrap();
    Control {
        controller,
        _nrt: nrt,
        world,
        synth,
        vm,
    }
}

impl Control {
    /// Return the counts of dropped updates and spent sends.
    fn sync(&mut self, budget: usize) -> (usize, usize) {
        let mut left = budget;
        let dropped = sync_params(
            &mut self.controller,
            &mut self.synth,
            &mut self.vm,
            0.0,
            &mut left,
        );
        (dropped, budget - left)
    }

    fn level(&mut self, secs: f64) -> f32 {
        // K2A ramps to the new level over the first block.
        let mut output = [0.0; 128];
        self.world.fill_at(&mut output, 1, osc(secs));
        output[127]
    }
}

#[test]
fn rejected_immediate_edit_retries_without_new_input() {
    let mut c = control(0.5, &[]);
    c.sync(0);
    assert_eq!(c.level(0.0), 0.0);
    c.sync(0);
    assert_eq!(c.level(0.1), 0.5);
}

#[test]
fn rejected_final_retries_after_queued_values_even_when_it_matches_the_start() {
    let mut c = control(0.0, &[(1.0, 0.25), (2.0, 0.5), (3.0, 0.0)]);
    c.level(0.0);
    assert_eq!(c.sync(3), (1, 3));
    assert_eq!(c.level(0.1), 0.0);
    assert_eq!(c.sync(3), (0, 1));
    assert_eq!(c.level(1.0), 0.25);
    assert_eq!(c.level(2.0), 0.5);
    assert_eq!(c.level(3.0), 0.0);
    assert_eq!(c.sync(3), (0, 0));
}

#[test]
fn exhausted_budget_defers_only_the_final_value() {
    let mut c = control(0.5, &[(1.0, 0.25), (2.0, 0.5)]);
    c.level(0.0);
    assert_eq!(c.sync(0), (2, 0));
    c.sync(0);
    assert_eq!(c.level(2.1), 0.0);
    assert_eq!(c.sync(2), (0, 1));
    assert_eq!(c.level(2.2), 0.5);
}

#[test]
fn retry_reads_the_latest_value_after_repeated_rejection() {
    let mut c = control(0.5, &[(1.0, 0.5)]);
    assert_eq!(c.sync(1), (1, 1));
    assert_eq!(c.sync(1), (1, 1));
    c.level(0.0);
    let edited = gantz_plyphon::param::param_state(0.75);
    gantz_core::node::state::update_value(&mut c.vm, &[0], to_steel(&edited)).unwrap();
    assert_eq!(c.sync(1), (0, 1));
    assert_eq!(c.level(1.0), 0.75);
}

#[test]
fn dropped_middle_does_not_send_the_accepted_final_early() {
    let mut c = control(0.5, &[(1.0, 0.25), (2.0, 0.75), (3.0, 0.5)]);
    c.level(0.0);
    assert_eq!(c.sync(2), (1, 2));
    assert_eq!(c.level(1.0), 0.25);
    assert_eq!(c.sync(2), (0, 0));
    assert_eq!(c.level(2.0), 0.25);
    assert_eq!(c.level(3.0), 0.5);
}
