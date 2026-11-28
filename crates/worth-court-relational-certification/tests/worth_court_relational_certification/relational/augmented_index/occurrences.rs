use std::collections::BTreeSet;
use worth_execution::ExecutionRequest;
use worth_relational::facade::{
    identity::{EntityId, PartitionId},
    indexes::{OccurrenceCompletenessDenial, OccurrencePostings},
};
use worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request;

#[test]
fn changed_nested_record_requires_every_shared_occurrence() {
    let serial = serial_request();
    let request = ExecutionRequest::serial(&serial);
    let mut postings = OccurrencePostings::default();
    let key = |slot| EntityId::new(PartitionId::main(), slot, 1);
    let (leaf, other, first, second) = (key(1), key(2), key(10), key(11));
    postings
        .insert_entry(first, [leaf, leaf, other], &request)
        .unwrap();
    postings.insert_entry(second, [leaf], &request).unwrap();
    assert_eq!(
        postings
            .entries_for_entity(leaf)
            .copied()
            .collect::<Vec<_>>(),
        [first, second]
    );
    let pay = |_| Ok::<_, OccurrenceCompletenessDenial>(());
    let routed = BTreeSet::from([first]);
    for changed in [&[leaf][..], &[leaf, key(20), key(99)][..]] {
        assert_eq!(
            postings.check_complete_inputs([], Some(changed), |_| false, &routed, pay),
            Err(OccurrenceCompletenessDenial::MissingOccurrence(second))
        );
    }
    let old = postings.clone();
    postings.remove_entry(second, [leaf], &request).unwrap();
    assert_eq!(
        postings.check_complete_inputs([], Some(&[leaf]), |_| false, &routed, pay),
        Ok(())
    );
    assert_eq!(old.entries_for_entity(leaf).count(), 2);
    assert_eq!(
        postings.check_complete_inputs([second], Some(&[]), |row| row == second, &routed, pay),
        Err(OccurrenceCompletenessDenial::MissingOccurrence(second))
    );
    assert_eq!(
        postings.check_complete_inputs([], None, |_| false, &routed, pay),
        Err(OccurrenceCompletenessDenial::MissingChangedRecords)
    );
}
