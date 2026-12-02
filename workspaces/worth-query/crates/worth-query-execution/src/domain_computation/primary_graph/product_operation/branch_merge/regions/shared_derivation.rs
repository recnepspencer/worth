//! Producer attribution for records shared with the emergency review surface.
use worth_relational::facade::{publication::CommitSpanRead, transactions::RecordRef};

pub(super) fn publishes_output(read: &CommitSpanRead<'_>, record: &RecordRef) -> bool {
    if read.settlement_coupled {
        read.derived_origins.iter().any(|(id, _)| id == record)
    } else {
        read.publishes_derived_output
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use worth_foundational::CanonicalDigestId;
    use worth_relational::facade::history::CommitId;
    use worth_relational::facade::identity::{EntityId, PartitionId};

    #[test]
    fn shared_authored_touch_does_not_inherit_coupled_output_origin() {
        let partition = PartitionId::new(1);
        let authored = EntityId::new(partition, 1, 0);
        let output = EntityId::new(partition, 2, 0);
        let meaning = worth_relational::facade::mvcc::RequiredOutputPublicationMeaning {
            implementation: worth_relational::facade::mvcc::RequiredOutputProducingImplementation::from_checkpoint([1; 16], [2; 32]).unwrap(),
            family: "measure".into(),
            source_scope: authored,
            source_partition: CanonicalDigestId::new([3; 32]),
            source_epoch: CanonicalDigestId::new([4; 32]),
        };
        let output = RecordRef::Entity(output);
        let authored = RecordRef::Entity(authored);
        let mut read = CommitSpanRead {
            commit: CommitId(1),
            touches: &[],
            publishes_derived_output: true,
            settlement_coupled: true,
            produced: None,
            derived_records: &[output.clone()],
            derived_origins: &[(output.clone(), &meaning)],
        };
        assert!(!publishes_output(&read, &authored));
        assert!(publishes_output(&read, &output));

        read.settlement_coupled = false;
        assert!(publishes_output(&read, &authored));
    }
}
