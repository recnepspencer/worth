//! Preflight one physical release's complete evidence before its owner effects.
use super::{
    PhysicalResidencyAllocationBoundaryFacts as Facts,
    PhysicalResidencyAllocationEventCounters as Counters,
    PhysicalResidencyAllocationEventRecorder as Recorder, PreparedTracePage,
};
use crate::physical_runtime::cache::staging::{
    PhysicalOperationAllocationScope as Scope, PhysicalResidencyDimension as Dimension,
    PhysicalResidencyRetirementDenial as Denial,
};

pub(crate) struct PreparedReleaseEvents {
    counters: [Counters; Dimension::COUNT],
    facts: [Option<Facts>; 3],
}

impl Recorder {
    pub(crate) fn prepare_pin_release(
        &mut self,
        last_pin: bool,
        page: &mut PreparedTracePage,
    ) -> Result<PreparedReleaseEvents, Denial> {
        self.prepare_releases(
            [
                Some(Facts::release(Dimension::PinLeases, None, 1)),
                last_pin.then(|| Facts::release(Dimension::PinnedFrames, None, 1)),
                None,
            ],
            page,
        )
    }

    pub(crate) fn prepare_operation_release(
        &mut self,
        scope: Scope,
        bytes: u64,
        page: &mut PreparedTracePage,
    ) -> Result<PreparedReleaseEvents, Denial> {
        let release =
            |dimension| (bytes != 0).then(|| Facts::release(dimension, Some(scope), bytes));
        self.prepare_releases(
            [
                release(Dimension::OperationBytes),
                release(Dimension::OperationScope(scope)),
                release(Dimension::TotalBytes),
            ],
            page,
        )
    }

    fn prepare_releases(
        &mut self,
        facts: [Option<Facts>; 3],
        page: &mut PreparedTracePage,
    ) -> Result<PreparedReleaseEvents, Denial> {
        let mut counters = self.dimensions;
        for fact in facts.iter().flatten() {
            let counter = &mut counters[fact.dimension.index()];
            counter.releases = counter
                .releases
                .checked_add(1)
                .ok_or(Denial::AccountingMismatch)?;
            counter.released_units = counter
                .released_units
                .checked_add(fact.actual_units)
                .filter(|released| *released <= counter.admitted_units)
                .ok_or(Denial::AccountingMismatch)?;
        }
        #[cfg(feature = "certification-test-authority")]
        {
            let count = facts.iter().flatten().count();
            self.next_sequence
                .checked_add(count as u64)
                .ok_or(Denial::EventSequenceExhausted)?;
            if !self.events.can_extend(count) {
                return Err(Denial::EventSequenceExhausted);
            }
            self.events.prepare_capacity(count, page);
        }
        #[cfg(not(feature = "certification-test-authority"))]
        let _ = page;
        Ok(PreparedReleaseEvents { counters, facts })
    }
}

impl PreparedReleaseEvents {
    /// Called under the staging lock that preflighted these release events.
    pub(crate) fn commit(self, recorder: &mut Recorder) {
        recorder.dimensions = self.counters;
        for fact in self.facts.into_iter().flatten() {
            #[cfg(feature = "certification-test-authority")]
            {
                let sequence = recorder.next_sequence;
                recorder.next_sequence += 1;
                recorder.events.push_prepared(
                    super::PhysicalResidencyAllocationBoundaryEvent::new(sequence, fact),
                );
            }
            #[cfg(not(feature = "certification-test-authority"))]
            let _ = fact;
        }
    }
}
