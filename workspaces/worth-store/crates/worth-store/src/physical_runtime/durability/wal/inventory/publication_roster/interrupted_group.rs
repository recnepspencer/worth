use super::{PhysicalWalOpenFailure, PublicationRoster};
use worth_store_physical_format::wal::{LogSequenceNumber, WalSegmentInspection};

pub(in super::super) struct InterruptedPublicationGroup {
    pub(in super::super) start: LogSequenceNumber,
    pub(in super::super) bytes: u64,
    pub(in super::super) members: usize,
}

impl PublicationRoster {
    /// Only the physically contiguous suffix of the active segment can be
    /// abandoned. Every earlier group still goes through `finish`.
    pub(in super::super) fn discard_interrupted_group(
        &mut self,
        active: WalSegmentInspection,
        base_generation: u64,
        cutoff: Option<u64>,
    ) -> Result<Option<InterruptedPublicationGroup>, PhysicalWalOpenFailure> {
        let Some(last) = self.members.last() else {
            return Ok(None);
        };
        if last.ordinal >= last.count
            || last.segment != active.identity().segment().get()
            || last.range.end_exclusive() != active.lsn_range().end_exclusive()
        {
            return Ok(None);
        }
        let count = last.ordinal as usize;
        let start_index = self
            .members
            .len()
            .checked_sub(count)
            .ok_or(PhysicalWalOpenFailure::IncompletePublicationGroup)?;
        let (earlier, prefix) = self.members.split_at(start_index);
        let start = prefix[0].range.start();
        let mut end = start;
        let mut bytes = 0_u64;
        for (index, member) in prefix.iter().enumerate() {
            if member.ordinal as usize != index + 1
                || member.group != last.group
                || member.membership != last.membership
                || member.count != last.count
                || member.segment != last.segment
                || member.generation != last.generation
                || member.range.start() != end
                || member.metadata.source_root_generation()
                    != last.metadata.source_root_generation()
                || member.metadata.source_root_generation() < base_generation
            {
                return Err(PhysicalWalOpenFailure::IncompletePublicationGroup);
            }
            end = member.range.end_exclusive();
            bytes = bytes
                .checked_add(member.encoded_bytes)
                .ok_or(PhysicalWalOpenFailure::CounterOverflow)?;
        }
        if cutoff.is_some_and(|cutoff| start.get() < cutoff)
            || earlier.iter().any(|member| member.group == last.group)
        {
            return Err(PhysicalWalOpenFailure::IncompletePublicationGroup);
        }
        self.members.truncate(start_index);
        Ok(Some(InterruptedPublicationGroup {
            start,
            bytes,
            members: count,
        }))
    }
}
