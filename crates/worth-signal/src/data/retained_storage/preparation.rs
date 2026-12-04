#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RetainedStoragePreparationDenial {
    ExecutionStopped(crate::data::error::SignalCheckpointDenial),
    WorkExhausted { maximum_visits: usize },
    ChargeOverflow,
    ChargeUnderflow,
    RetainedExtentHistoryUnavailable,
}

/// One traversal with optional caller work bound. No charge becomes usable from a partial
/// result, and a failed traversal cannot replenish its own work allowance.
pub(crate) struct RetainedStoragePreparation<'observer> {
    maximum_visits: Option<usize>,
    visits: usize,
    checkpoint:
        Option<&'observer mut dyn FnMut(usize) -> Result<(), RetainedStoragePreparationDenial>>,
}

impl RetainedStoragePreparation<'static> {
    pub(crate) const fn new(maximum_visits: Option<usize>) -> Self {
        Self {
            maximum_visits,
            visits: 0,
            checkpoint: None,
        }
    }
}

impl<'observer> RetainedStoragePreparation<'observer> {
    /// Temporarily cap additional work without creating or resetting a counter.
    pub(crate) fn limit_additional_visits(
        &mut self,
        maximum_additional: usize,
    ) -> Result<RetainedStoragePreparationLimit<'_, 'observer>, RetainedStoragePreparationDenial>
    {
        RetainedStoragePreparationLimit::new(self, maximum_additional)
    }

    /// Lend this same monotonic counter to one request-checkpoint scope.
    /// The guard returns every consumed visit on drop, including unwind.
    pub(crate) fn reborrow_with_checkpoint<'work, 'checkpoint>(
        &'work mut self,
        checkpoint: &'checkpoint mut dyn FnMut(
            usize,
        )
            -> Result<(), RetainedStoragePreparationDenial>,
    ) -> RetainedStoragePreparationCheckpoint<'work, 'checkpoint, 'observer> {
        let maximum_visits = self.maximum_visits;
        let visits = self.visits;
        RetainedStoragePreparationCheckpoint {
            owner: self,
            scoped: RetainedStoragePreparation {
                maximum_visits,
                visits,
                checkpoint: Some(checkpoint),
            },
        }
    }

    pub(crate) const fn visits(&self) -> usize {
        self.visits
    }

    pub(crate) const fn maximum_visits(&self) -> Option<usize> {
        self.maximum_visits
    }

    pub(crate) fn visit(&mut self) -> Result<(), RetainedStoragePreparationDenial> {
        self.reserve_visits(1)
    }

    /// Admit a conservative traversal bound before entering an opaque storage
    /// iterator. Failure preserves consumed work and exposes no partial charge.
    pub(crate) fn reserve_visits(
        &mut self,
        count: usize,
    ) -> Result<(), RetainedStoragePreparationDenial> {
        let visits = match visit_budget::advance(self.visits, count, self.maximum_visits) {
            visit_budget::VisitAdmission::Next(visits) => visits,
            visit_budget::VisitAdmission::Overflow => {
                return Err(RetainedStoragePreparationDenial::ChargeOverflow);
            }
            visit_budget::VisitAdmission::Exhausted(maximum_visits) => {
                return Err(RetainedStoragePreparationDenial::WorkExhausted { maximum_visits });
            }
        };
        self.checkpoint_request_only(count)?;
        self.visits = visits;
        Ok(())
    }

    /// Check request-owned work that is outside the retained policy's visit
    /// axis (for example bounded semantic projection bytes). This never
    /// changes the local visit counter or creates independent authority.
    pub(crate) fn checkpoint_request_only(
        &mut self,
        units: usize,
    ) -> Result<(), RetainedStoragePreparationDenial> {
        if let Some(checkpoint) = self.checkpoint.as_deref_mut() {
            let result = checkpoint(units);
            request_charge_observation::record(units, &result);
            result?;
        }
        Ok(())
    }
}
mod limit;
mod visit_budget;
pub(crate) use limit::{RetainedStoragePreparationCheckpoint, RetainedStoragePreparationLimit};

mod request_charge_observation;
pub use request_charge_observation::{
    observed_signal_request_work_on_this_thread_for_test,
    signal_request_charges_on_this_thread_for_test,
    signal_request_refusals_on_this_thread_for_test, SignalRequestWorkObservation,
};
