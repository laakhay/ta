use ta_engine::indicators::pattern::{fib_structure, FibSide};

fn sample_bars() -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    (
        vec![10.0, 12.0, 11.0, 14.0, 13.0, 16.0, 15.0, 15.0, 14.0, 6.0],
        vec![9.0, 10.0, 8.0, 13.0, 12.0, 13.0, 7.0, 12.0, 11.0, 4.0],
        vec![9.0, 11.0, 10.0, 13.0, 12.0, 15.0, 14.0, 14.0, 13.0, 4.0],
    )
}

fn sample_structure(
    break_buffer_atr: f64,
    anchor_break_atr: f64,
    rejection_atr: f64,
) -> Vec<ta_engine::indicators::pattern::FibStructureLevel> {
    let (high, low, close) = sample_bars();
    fib_structure(
        &high,
        &low,
        &close,
        1,
        1,
        0.618,
        14,
        0.0,
        anchor_break_atr,
        0.0,
        break_buffer_atr,
        rejection_atr,
        8,
        0.0,
        false,
    )
    .expect("sample structure should be valid")
}

#[test]
fn builds_both_directions_and_resets_the_short_anchor() {
    let levels = sample_structure(100.0, 1.0, 100.0);
    let longs: Vec<_> = levels
        .iter()
        .filter(|level| level.side == FibSide::Long)
        .collect();
    let shorts: Vec<_> = levels
        .iter()
        .filter(|level| level.side == FibSide::Short)
        .collect();

    assert_eq!(longs.len(), 2);
    assert_eq!(shorts.len(), 2);
    assert_eq!(longs[0].anchor_price, 8.0);
    assert_eq!(longs[0].extension_price, 14.0);
    assert_eq!(longs[0].available_index, 4);
    assert_eq!(longs[0].first_touch_index, Some(6));
    assert_eq!(longs[0].retired_index, Some(9));
    assert_eq!(shorts[0].retired_index, Some(5));
    assert!(shorts[1].epoch > shorts[0].epoch);
    assert_eq!(shorts[1].anchor_price, 16.0);
}

#[test]
fn records_rejection_and_level_break_events() {
    let levels = sample_structure(0.0, 100.0, 0.0);
    let level = levels
        .iter()
        .find(|level| level.side == FibSide::Long)
        .expect("sample includes a long level");

    assert_eq!(level.first_touch_index, Some(6));
    assert_eq!(level.rejected_index, Some(6));
    assert_eq!(level.broken_index, Some(9));
}

#[test]
fn rejects_misaligned_and_invalid_inputs() {
    let (high, low, close) = sample_bars();
    assert!(fib_structure(
        &high,
        &low[..low.len() - 1],
        &close,
        1,
        1,
        0.618,
        14,
        0.5,
        1.0,
        0.1,
        0.25,
        0.5,
        8,
        0.25,
        false,
    )
    .is_err());
}
