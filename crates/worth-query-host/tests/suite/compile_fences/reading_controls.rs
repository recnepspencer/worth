//! The lawful door beside the fences on recorded readings.

#[test]
fn a_tracked_reading_can_be_owned_with_its_unique_lease() {
    use worth_relational::{ReadSession, ReadingLease, RecordedRead, RecordedReads};
    fn take(lease: ReadingLease, reads: RecordedReads) -> (ReadingLease, RecordedReads) {
        (lease, reads)
    }
    let _ = take;
    let mut session = ReadSession::default();
    session.observe(RecordedRead::Relation { relation: 7 });
    assert_eq!(session.finish().units(), 1);
}
