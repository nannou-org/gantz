use super::*;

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
