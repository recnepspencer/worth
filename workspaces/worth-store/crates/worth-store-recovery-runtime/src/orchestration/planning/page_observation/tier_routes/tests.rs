//! Exact tier authorization checks bind selected frames to known records by
//! byte comparison, without hashing any WAL frame byte.

use super::*;

/// A selected frame that carries `record` under a declared identity.
struct Frame {
    start: u64,
    end: u64,
    identity: [u8; 32],
    record: Vec<u8>,
}

impl SelectedWalFrame for Frame {
    fn lsn_start(&self) -> u64 {
        self.start
    }
    fn lsn_end(&self) -> u64 {
        self.end
    }
    fn identity_digest(&self) -> [u8; 32] {
        self.identity
    }
    fn carries_payload(&self, record: &[u8]) -> bool {
        self.record == record
    }
}

fn frame(start: u64, end: u64, identity: u8, record: &[u8]) -> Frame {
    Frame {
        start,
        end,
        identity: [identity; 32],
        record: record.to_vec(),
    }
}

fn witness(start: u64, end: u64, identity: u8, record: &[u8]) -> TierEpochWalFrameWitnessV1 {
    TierEpochWalFrameWitnessV1::new(start, end, [identity; 32], Sha256::digest(record).into())
        .unwrap()
}

#[test]
fn selected_pair_requires_exact_interval_and_record_not_an_overlapping_member() {
    let record = b"intent";
    assert_eq!(
        exact_selected_frame([frame(10, 20, 1, record)].iter(), 10, 20, record),
        Some(witness(10, 20, 1, record))
    );
    for frames in [
        vec![frame(10, 19, 1, record)],
        vec![frame(11, 20, 1, record)],
        vec![frame(10, 20, 1, b"other")],
        vec![frame(10, 20, 1, record), frame(10, 20, 1, record)],
    ] {
        assert!(exact_selected_frame(frames.iter(), 10, 20, record).is_none());
    }
}

#[test]
fn checkpoint_witness_denies_torn_or_conflicting_retained_c9_member() {
    let record = b"completed";
    let expected = witness(100, 110, 4, record);
    assert!(retained_witness_agrees(
        std::iter::empty::<&Frame>(),
        expected,
        record
    ));
    assert!(retained_witness_agrees(
        [frame(100, 110, 4, record)].iter(),
        expected,
        record
    ));
    for frames in [
        vec![frame(100, 109, 4, record)],
        vec![frame(100, 110, 9, record)],
        vec![frame(100, 110, 4, b"substituted")],
        vec![frame(100, 110, 4, record), frame(100, 110, 4, record)],
    ] {
        assert!(!retained_witness_agrees(frames.iter(), expected, record));
    }
}

#[test]
fn an_unwitnessable_frame_is_denied_even_outside_the_requested_interval() {
    let record = b"intent";
    assert!(!any_frame_unwitnessable(
        [frame(10, 20, 1, record), frame(100, 110, 4, b"x")].iter()
    ));
    for malformed in [
        frame(0, 5, 4, b"x"),
        frame(7, 7, 4, b"x"),
        frame(100, 110, 0, b"x"),
    ] {
        assert!(any_frame_unwitnessable(
            [frame(10, 20, 1, record), malformed].iter()
        ));
    }
}

#[test]
fn folded_checkpoint_denies_conflicting_selected_tail_activation() {
    let intent = TierEpochActivationV1::intent(
        [1; 16], [2; 16], 3, [4; 32], [5; 32], 7, 4, [6; 32], 4096, 8,
    )
    .unwrap();
    let intent_record = intent.encode();
    let completed_record = intent.completed().encode();
    let first = witness(10, 20, 1, &intent_record);
    let second = witness(30, 40, 2, &completed_record);
    let pair = || {
        vec![
            frame(10, 20, 1, &intent_record),
            frame(30, 40, 2, &completed_record),
        ]
    };
    let matches = |frames: &[Frame], observed_intent, intent_range, completed_range| {
        selected_pair_matches_certificate(
            frames.iter(),
            intent,
            first,
            second,
            observed_intent,
            intent_range,
            completed_range,
        )
    };
    assert!(matches(&pair(), intent, (10, 20), Some((30, 40))));
    assert!(!matches(&pair(), intent, (10, 20), None));
    assert!(!matches(&pair(), intent, (10, 20), Some((41, 50))));
    assert!(!matches(&pair(), intent, (11, 20), Some((30, 40))));
    let mut duplicated = pair();
    duplicated.push(frame(30, 40, 2, &completed_record));
    assert!(!matches(&duplicated, intent, (10, 20), Some((30, 40))));
    let substituted = vec![frame(10, 20, 1, &intent_record), frame(30, 40, 9, b"other")];
    assert!(!matches(&substituted, intent, (10, 20), Some((30, 40))));
    assert!(!matches(
        &pair(),
        intent.completed(),
        (10, 20),
        Some((30, 40)),
    ));
}
