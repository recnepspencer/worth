//! Records a merge creates under the identity another branch was issued.
use super::super::record_ref::{record_generation, record_partition, record_slot};
use super::{PendingRecordAllocations, ReservedRecordAllocation};
use crate::history::data::canonical_record_allocation::{
    CanonicalRecordAllocation, RecordAllocationClass, RecordAllocationOrigin,
};
use crate::identity::data::PartitionId;
use crate::transactions::data::outcomes::conflict_class::record_allocation_denial::RecordAllocationDenial;
use crate::transactions::data::primitives::RecordRef;

impl PendingRecordAllocations {
    /// The identity the next allocation carries, once this owner is known to
    /// have issued it. A carried identity stays issued, so nothing is reserved.
    pub(super) fn reserve_carried(
        &mut self,
        class: RecordAllocationClass,
        partition_id: PartitionId,
    ) -> Result<Option<ReservedRecordAllocation>, RecordAllocationDenial> {
        let record = match &mut self.expected {
            None => match self
                .next_sources
                .front()
                .and_then(|source| source.carried())
            {
                Some(record) => record,
                None => return Ok(None),
            },
            Some(expected) => {
                let carried = expected
                    .front()
                    .filter(|next| next.origin() == RecordAllocationOrigin::Carried);
                let Some(carried) = carried else {
                    return Ok(None);
                };
                if carried.ordinal() != self.canonical.len() as u64 {
                    return Err(RecordAllocationDenial::ReplayEvidenceUnexpected {
                        expected_ordinal: self.canonical.len() as u64,
                        observed_ordinal: carried.ordinal(),
                    });
                }
                carried.record().clone()
            }
        };
        let entry = CanonicalRecordAllocation::with_origin(
            self.canonical.len() as u64,
            record.clone(),
            RecordAllocationOrigin::Carried,
        );
        if entry.class() != class
            || record_partition(&record) != partition_id
            || !self.authority.has_issued(class, &record)?
        {
            return Err(RecordAllocationDenial::LiveAllocationUnknown { record });
        }
        match &mut self.expected {
            None => self
                .pending_origins
                .push_back(RecordAllocationOrigin::Carried),
            Some(expected) => {
                expected.pop_front();
                self.canonical.push(entry);
            }
        }
        Ok(Some(ReservedRecordAllocation {
            slot: record_slot(&record),
            generation: record_generation(&record),
            reissued: true,
        }))
    }
}

impl super::RecordIdentitySubsystem {
    /// Whether this owner issued exactly this identity, and no newer one in
    /// its slot, to a record that is past its own reservation.
    fn has_issued(
        &self,
        class: RecordAllocationClass,
        record: &RecordRef,
    ) -> Result<bool, RecordAllocationDenial> {
        let partition_id = record_partition(record);
        let mut state = self.lock();
        state.fault(class, partition_id).map_err(|cause| {
            RecordAllocationDenial::IdentityPageUnavailable {
                class,
                partition_id,
                cause,
            }
        })?;
        let key = (class, partition_id, record_slot(record));
        Ok(
            state.generation_high_water.get(&key) == Some(&record_generation(record))
                && !state.pending.contains_key(&key)
                && !state.reusable.contains_key(&key),
        )
    }
}
