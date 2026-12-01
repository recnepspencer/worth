//! A batch carries one anchor request per anchor name, each naming a distinct
//! record of the batch and moving its anchor forward.
use super::*;
use worth_store_physical_format::{RecordAnchorName, MAXIMUM_BATCH_RECORD_ANCHOR_ADVANCES};

fn batch(records: usize) -> RecordAppendBatch {
    RecordAppendBatch::try_from_iter((0..records).map(|index| [index as u8])).unwrap()
}

fn request(name: &str, record_index: u16, expected: u64, next: u64) -> RecordBatchAnchorAdvance {
    RecordBatchAnchorAdvance {
        name: RecordAnchorName::new(name).unwrap(),
        expected_generation: expected,
        next_generation: next,
        record_index,
        released: std::sync::Arc::from(Vec::new()),
    }
}

#[test]
fn requests_are_kept_in_name_order_and_refuse_repeats_or_backward_moves() {
    let anchored = batch(3)
        .with_anchor_advance(request("court.c", 2, 4, 7))
        .and_then(|batch| batch.with_anchor_advance(request("court.a", 0, 0, 1)))
        .and_then(|batch| batch.with_anchor_advance(request("court.b", 1, 9, 10)))
        .expect("three anchors over three records");
    let names: Vec<_> = anchored
        .anchor_advances
        .iter()
        .map(|advance| advance.name.as_str().to_owned())
        .collect();
    assert_eq!(names, ["court.a", "court.b", "court.c"]);

    let refused = |batch: RecordAppendBatch, advance| {
        matches!(
            batch.with_anchor_advance(advance),
            Err(RecordAppendDenial::InvalidRecordAnchorAdvance)
        )
    };
    let one = || {
        batch(2)
            .with_anchor_advance(request("court.a", 0, 0, 1))
            .unwrap()
    };
    assert!(
        refused(one(), request("court.a", 1, 1, 2)),
        "a repeated name"
    );
    assert!(
        refused(one(), request("court.b", 0, 0, 1)),
        "a repeated record"
    );
    assert!(
        refused(batch(2), request("court.a", 2, 0, 1)),
        "no such record"
    );
    assert!(
        refused(batch(2), request("court.a", 0, 3, 3)),
        "no forward move"
    );
}

#[test]
fn one_batch_advances_at_most_the_per_batch_anchor_bound() {
    let bound = MAXIMUM_BATCH_RECORD_ANCHOR_ADVANCES;
    let mut anchored = batch(bound + 1);
    for index in 0..bound {
        anchored = anchored
            .with_anchor_advance(request(&format!("court.n{index}"), index as u16, 0, 1))
            .expect("within the bound");
    }
    assert!(matches!(
        anchored.with_anchor_advance(request("court.over", bound as u16, 0, 1)),
        Err(RecordAppendDenial::InvalidRecordAnchorAdvance)
    ));
}
