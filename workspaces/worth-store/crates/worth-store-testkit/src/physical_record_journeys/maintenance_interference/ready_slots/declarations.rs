pub use worth_proof::TransitionOutcome;
pub use worth_store_physical_backend::MediaOperationRole;
pub use {
    crate::physical_record_journeys::physical_work::fixture::runtime::serving_from_initialization_with_work_profile,
    crate::physical_record_journeys::physical_work::fixture::semantic_work::work_fixture,
};
pub use {
    worth_store::physical_runtime::PhysicalReadWorkRequest,
    worth_store::physical_runtime::PhysicalWorkCapacity,
    worth_store::physical_runtime::PhysicalWorkCapacityDimension,
    worth_store::physical_runtime::ServingPhysicalRuntime,
};

pub struct HeldReadySlots<'a> {
    pub serving: &'a ServingPhysicalRuntime,
    pub receipts: Vec<worth_store::physical_runtime::PhysicalWorkSubmissionReceipt>,
}

impl HeldReadySlots<'_> {
    pub fn release_one(&mut self) {
        let Some(receipt) = self.receipts.pop() else {
            return;
        };
        let admitted = self
            .serving
            .admit_physical_work(receipt)
            .expect("an admitted ready read can be cancelled");
        {
            let ready = self.serving.request_physical_work(admitted).unwrap();
            self.serving
                .cancel_physical_work(ready.consumer_handle())
                .expect("cancelling a ready read releases its slot");
            drop(ready);
        }
    }
}

impl Drop for HeldReadySlots<'_> {
    fn drop(&mut self) {
        for receipt in self.receipts.drain(..) {
            let admitted = self
                .serving
                .admit_physical_work(receipt)
                .expect("an admitted ready read can be cancelled");
            {
                let ready = self.serving.request_physical_work(admitted).unwrap();
                self.serving
                    .cancel_physical_work(ready.consumer_handle())
                    .expect("cancelling a ready read releases its slot");
                drop(ready);
            }
        }
    }
}

/// Holds every ready slot left beside `in_flight` commands already occupying
/// the queue, and proves the next submission is deferred at capacity eight.
pub fn hold_ready_slots(
    serving: &ServingPhysicalRuntime,
    request: PhysicalReadWorkRequest,
    in_flight: usize,
) -> HeldReadySlots<'_> {
    let mut held = HeldReadySlots {
        serving,
        receipts: Vec::new(),
    };
    for _ in in_flight..8 {
        held.admit(request.clone());
    }
    held.assert_full(request);
    held
}

impl HeldReadySlots<'_> {
    pub fn admit(&mut self, request: PhysicalReadWorkRequest) {
        match self
            .serving
            .physical_read_submission()
            .submit(request)
            .into_raw()
        {
            worth_proof::TransitionOutcome::Success(receipt) => self.receipts.push(receipt),
            other => panic!("a free ready slot must admit, saw {other:?}"),
        }
    }

    pub fn assert_full(&self, request: PhysicalReadWorkRequest) {
        let before = self.serving.media_counters();
        assert!(matches!(
            self.serving.physical_read_submission().submit(request).into_raw(),
            worth_proof::TransitionOutcome::Deferred(deferred)
                if deferred.capacity() == 8
                    && deferred.dimension() == worth_store::physical_runtime::PhysicalWorkCapacityDimension::Commands
        ));
        assert_eq!(self.serving.media_counters(), before);
    }
}
