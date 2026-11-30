//! The successor root's inline tail.
//!
//! The tail names the record whose page later inline appends reuse. A
//! publication that places inline records on a segment no older than the
//! current tail's moves the tail to its own; otherwise the current tail stays,
//! unless this publication stops routing the record it names. A tail record
//! that no route reaches cannot be located, so the successor then has no tail
//! (the format pairs record and segment) and the next inline append opens a
//! fresh page. Recovery's ordinary root-step check applies the same rule.

use std::collections::BTreeSet;

use worth_store_physical_format::{
    DurablePhysicalRootManifest, PersistedRecordIdentity, SegmentGenerationCell,
};

pub(super) fn successor_inline_tail(
    current: &DurablePhysicalRootManifest,
    prepared_record: Option<PersistedRecordIdentity>,
    prepared_segment: Option<SegmentGenerationCell>,
    drops: &BTreeSet<PersistedRecordIdentity>,
) -> (
    Option<PersistedRecordIdentity>,
    Option<SegmentGenerationCell>,
) {
    transition(
        (current.last_inline_record(), current.last_inline_segment()),
        (prepared_record, prepared_segment),
        |record| drops.contains(&record),
    )
}

fn transition(
    current: (
        Option<PersistedRecordIdentity>,
        Option<SegmentGenerationCell>,
    ),
    prepared: (
        Option<PersistedRecordIdentity>,
        Option<SegmentGenerationCell>,
    ),
    dropped: impl Fn(PersistedRecordIdentity) -> bool,
) -> (
    Option<PersistedRecordIdentity>,
    Option<SegmentGenerationCell>,
) {
    let prepared_wins = match (prepared.1, current.1) {
        (Some(prepared), Some(current)) => {
            (prepared.segment_id().get(), prepared.generation().get())
                >= (current.segment_id().get(), current.generation().get())
        }
        (Some(_), None) => true,
        _ => false,
    };
    if prepared_wins {
        prepared
    } else if current.0.is_some_and(dropped) {
        (None, None)
    } else {
        current
    }
}

#[cfg(test)]
mod tests {
    use super::transition;
    use worth_store_physical_format::{
        PersistedRecordIdentity, PhysicalGeneration, PhysicalGenerationAuthority,
        PhysicalSegmentId, SegmentGenerationCell,
    };

    fn record(ordinal: u64) -> PersistedRecordIdentity {
        PersistedRecordIdentity::new([3; 16], ordinal).unwrap()
    }

    fn segment(id: u64) -> SegmentGenerationCell {
        PhysicalGenerationAuthority::for_canonical_physical_format()
            .segment_cell(PhysicalSegmentId::from_raw(id).unwrap())
            .with_segment_generation(PhysicalGeneration::from_raw(1).unwrap())
    }

    #[test]
    fn a_released_tail_record_without_an_inline_successor_leaves_no_tail() {
        let current = (Some(record(1)), Some(segment(4)));
        // An extent-backed replacement places nothing inline.
        assert_eq!(
            transition(current, (None, None), |r| r == record(1)),
            (None, None)
        );
        assert_eq!(transition(current, (None, None), |_| false), current);
    }

    #[test]
    fn an_inline_successor_tail_wins_over_a_released_current_tail() {
        let current = (Some(record(1)), Some(segment(4)));
        let prepared = (Some(record(2)), Some(segment(4)));
        assert_eq!(transition(current, prepared, |r| r == record(1)), prepared);
    }

    #[test]
    fn an_older_prepared_segment_keeps_a_live_current_tail_and_drops_a_released_one() {
        let current = (Some(record(5)), Some(segment(6)));
        let older = (Some(record(2)), Some(segment(4)));
        assert_eq!(transition(current, older, |_| false), current);
        assert_eq!(
            transition(current, older, |r| r == record(5)),
            (None, None)
        );
    }
}
