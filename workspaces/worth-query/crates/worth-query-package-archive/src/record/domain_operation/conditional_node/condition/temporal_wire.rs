use crate::binary_output::BinaryOutput;

use super::*;

#[test]
fn legacy_temporal_frames_keep_their_tags_and_payloads() {
    for (tag, spec) in [
        (1_u16, TemporalConditionSpec::after(42)),
        (2, TemporalConditionSpec::AtOrAfterUnixNanoseconds(42)),
        (3, TemporalConditionSpec::debounce(42)),
        (4, TemporalConditionSpec::throttle(42)),
        (5, TemporalConditionSpec::stale_after(42)),
        (6, TemporalConditionSpec::IntervalNanoseconds(42)),
    ] {
        let mut historical = tag.to_be_bytes().to_vec();
        historical.extend_from_slice(&42_u64.to_be_bytes());
        assert_temporal_frame(&historical, spec);
    }
    assert_temporal_frame(&[0, 7], TemporalConditionSpec::SnapshotAdvance);
}

#[test]
fn extended_interval_has_a_distinct_tag_and_refuses_unknown_policies() {
    let mut absolute = vec![0, 8];
    absolute.extend_from_slice(&15_u64.to_be_bytes());
    assert_temporal_frame(&absolute, TemporalConditionSpec::at_or_after(15));

    let mut frame = vec![0, 9];
    frame.extend_from_slice(&8_u64.to_be_bytes());
    frame.extend_from_slice(&[0, 3]);
    frame.extend_from_slice(&15_u64.to_be_bytes());
    frame.extend_from_slice(&[0, 3]);
    let spec = TemporalConditionSpec::interval(
        8,
        IntervalAnchor::ExplicitTick(15),
        MissedTickPolicy::SkipToLatest,
    );
    assert_temporal_frame(&frame, spec);
    *frame.last_mut().unwrap() = 255;
    assert_eq!(
        decode_temporal(&mut BinaryInput::new(&frame))
            .unwrap_err()
            .kind(),
        Kind::UnsupportedRecordVariant,
    );
}

fn assert_temporal_frame(frame: &[u8], expected: TemporalConditionSpec) {
    let mut input = BinaryInput::new(frame);
    assert_eq!(decode_temporal(&mut input).unwrap(), expected);
    assert!(input.is_finished());
    let mut output = BinaryOutput::with_capacity(frame.len());
    write_temporal(&mut output, expected).unwrap();
    assert_eq!(output.into_bytes(), frame);
}
