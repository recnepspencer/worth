use super::*;

fn journal() -> OrderedJournalName {
    OrderedJournalName::new("court.growth").unwrap()
}

#[test]
fn contiguous_settlements_report_exact_payload_bytes_since_an_earlier_observation() {
    let mut tally = GrowthSnapshot::default();
    let empty = tally.observe(journal(), 7).unwrap();
    tally.record(journal(), 8, 100);
    tally.record(journal(), 9, 23);
    let grown = tally.observe(journal(), 9).unwrap();
    assert_eq!(grown.head(), 9);
    assert_eq!(grown.payload_bytes_since(&empty), Some(123));
    tally.record(journal(), 10, 5);
    let later = tally.observe(journal(), 10).unwrap();
    assert_eq!(later.payload_bytes_since(&grown), Some(5));
    assert_eq!(grown.payload_bytes_since(&later), None);
}

#[test]
fn a_root_head_the_tally_has_not_settled_issues_no_observation() {
    let mut tally = GrowthSnapshot::default();
    tally.record(journal(), 3, 10);
    assert!(tally.observe(journal(), 4).is_none());
    assert!(tally.observe(journal(), 2).is_none());
}

#[test]
fn an_entry_that_became_durable_without_settling_breaks_every_earlier_observation() {
    let mut tally = GrowthSnapshot::default();
    let empty = tally.observe(journal(), 7).unwrap();
    // Position 8 became durable elsewhere; 9 is the first settled entry.
    tally.record(journal(), 9, 40);
    let after = tally.observe(journal(), 9).unwrap();
    assert_eq!(after.payload_bytes_since(&empty), None);
    let counted = tally.observe(journal(), 9).unwrap();
    tally.record(journal(), 11, 1);
    let restarted = tally.observe(journal(), 11).unwrap();
    assert_eq!(restarted.payload_bytes_since(&counted), None);
}

#[test]
fn a_repeated_or_regressed_position_disables_the_journal_until_reset() {
    let mut tally = GrowthSnapshot::default();
    tally.record(journal(), 5, 1);
    tally.record(journal(), 5, 1);
    assert!(tally.observe(journal(), 5).is_none());
    tally.record(journal(), 6, 1);
    assert!(tally.observe(journal(), 6).is_none());
}

#[test]
fn payload_overflow_disables_the_journal_instead_of_saturating() {
    let mut tally = GrowthSnapshot::default();
    tally.record(journal(), 1, u64::MAX);
    tally.record(journal(), 2, 1);
    assert!(tally.observe(journal(), 2).is_none());
}

#[test]
fn zero_position_and_repeated_maximum_position_disable_the_journal() {
    let mut zero = GrowthSnapshot::default();
    zero.record(journal(), 0, 1);
    assert!(zero.observe(journal(), 0).is_none());

    let mut max = GrowthSnapshot::default();
    max.record(journal(), u64::MAX, 1);
    assert!(max.observe(journal(), u64::MAX).is_some());
    max.record(journal(), u64::MAX, 1);
    assert!(max.observe(journal(), u64::MAX).is_none());
}

#[test]
fn checkpoint_reset_reenables_growth_and_ignores_late_covered_receipts() {
    use worth_store_physical_format::{PersistedRecordIdentity, RecordAnchorAdvance};

    let owner = std::sync::Mutex::new(OrderedJournalState::default());
    let mut journal_writer = owner.lock().unwrap();
    let tally = journal_writer.growth.clone();
    let record = PersistedRecordIdentity::new([4; 16], 1).unwrap();
    let receipt = |position, payload_bytes| {
        (
            journal(),
            OrderedJournalPublished::Committed(super::super::OrderedJournalEntry {
                position,
                payload_bytes,
                record: crate::physical_runtime::PhysicalRecordId::from_persisted(record),
                payload_sha256: [7; 32],
            }),
        )
    };

    let previous_snapshot = tally.snapshot();
    journal_writer.record_committed(&[receipt(6, u64::MAX), receipt(7, 1)]);
    assert!(tally.snapshot().observe(journal(), 7).is_none());
    let anchors = RecordAnchorTable::EMPTY
        .advanced(RecordAnchorAdvance::spanning(journal().anchor(), 0, 7, record, [7; 32]).unwrap())
        .unwrap();
    journal_writer.reset_growth(Arc::new(anchors));

    // The writer's mutex is still held. Both immutable snapshots can be read.
    let checkpoint = tally.snapshot().observe(journal(), 7).unwrap();
    let prior = previous_snapshot.observe(journal(), 7).unwrap();
    assert_eq!(checkpoint.payload_bytes_since(&prior), None);
    journal_writer.record_committed(&[receipt(8, 23), receipt(7, 42)]);
    let resumed = tally.snapshot().observe(journal(), 8).unwrap();
    assert_eq!(resumed.payload_bytes_since(&checkpoint), Some(23));
    assert_eq!(resumed.payload_bytes_since(&prior), None);
}
