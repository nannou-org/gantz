use super::*;

#[test]
fn oversized_callback_keeps_scheduled_audio_in_time_with_one_block_of_scratch() {
    use plyphon::{AddAction, CommandTime, InputRef, ROOT_GROUP_ID, Rate, SynthDef, UnitSpec};

    let options = Options {
        output_channels: 2,
        ..Options::default()
    };
    let (mut controller, _nrt, world) = engine(options);
    let mut output = Output::new(world, &options);
    let scratch = output.scratch.as_ptr();
    controller.add_synthdef(SynthDef {
        name: "step".into(),
        params: vec![],
        units: vec![
            UnitSpec::new("DC", Rate::Audio, vec![InputRef::Constant(0.5)], 1),
            UnitSpec::new(
                "OffsetOut",
                Rate::Audio,
                vec![
                    InputRef::Constant(0.0),
                    InputRef::Unit { unit: 0, output: 0 },
                ],
                0,
            ),
        ],
    });
    let start = osc(1.0);
    let onset = 16_387;
    let delay = osc(onset as f64 / options.sample_rate);
    controller.begin_scheduled(CommandTime::At(start + delay));
    controller
        .synth_new("step", ROOT_GROUP_ID, AddAction::Tail)
        .unwrap();
    controller.end_scheduled();

    // End on a short block followed by one sample of an incomplete frame.
    let mut samples = vec![0u16; 32_769 * 2 + 1];
    fill_output(&mut output, &mut samples, start);
    let (frames, tail) = samples.as_chunks::<2>();
    for (i, &frame) in frames.iter().enumerate() {
        let left = if i < onset { 32_768 } else { 49_152 };
        assert_eq!(frame, [left, 32_768], "frame {i}");
    }
    assert_eq!(tail, [32_768]);
    let peaks = &output.monitor.peaks;
    assert_eq!(f32::from_bits(peaks[0].load(Ordering::Relaxed)), 0.5);
    assert_eq!(f32::from_bits(peaks[1].load(Ordering::Relaxed)), 0.0);
    assert_eq!(output.scratch.len(), 2 * options.block_size);
    assert_eq!(output.scratch.as_ptr(), scratch);
}

#[test]
fn meter_levels_span_the_floor_to_full_scale() {
    assert_eq!(meter_level(1.0), 1.0);
    assert_eq!(meter_level(0.0), 0.0);
    assert!(meter_level(0.001).abs() < 1e-5, "-60 dB is the floor");
    assert!((meter_level(0.1) - 2.0 / 3.0).abs() < 1e-5, "-20 dB");
    assert_eq!(meter_level(2.0), 1.0);
}

#[test]
fn meter_rises_at_once_falls_back_and_holds_a_clip() {
    let peaks: Vec<AtomicU32> = (0..2).map(|_| AtomicU32::new(0)).collect();
    let mut state = MeterState::default();
    let start = Instant::now();
    record_peaks(&peaks, &[0.5, -1.0, 0.25, 0.5], 2);
    let first = meter(&mut state, &peaks, start);
    assert_eq!(first.len(), 2);
    assert!((first[0].level - meter_level(0.5)).abs() < 1e-5);
    assert_eq!((first[0].clipped, first[1].clipped), (false, true));
    // Silence: the levels fall at `METER_FALL`, and the clip holds.
    let later = start + Duration::from_millis(100);
    let second = meter(&mut state, &peaks, later);
    let fallen = first[0].level - METER_FALL * 0.1;
    assert!((second[0].level - fallen).abs() < 1e-4);
    assert!(second[1].clipped);
    let after = start + CLIP_HOLD + Duration::from_millis(1);
    assert!(!meter(&mut state, &peaks, after)[1].clipped);
}
