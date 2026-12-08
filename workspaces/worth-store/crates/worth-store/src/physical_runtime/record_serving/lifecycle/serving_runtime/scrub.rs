use super::ServingPhysicalRuntime;
use crate::physical_runtime::integrity::{validate_budget, LiveScrubMedia};
use crate::physical_runtime::{
    ManagedPhysicalIntegrityScrubHandle, ManagedPhysicalIntegrityScrubRequest,
    PhysicalIntegrityScrubRequestDenial, PhysicalIntegrityScrubSource,
};
use crate::physical_runtime::{ScrubBudget, ScrubCursor, ScrubStepDenial, ScrubStepReport};

impl ServingPhysicalRuntime {
    /// Reads a bounded slice of a materialized root and the WAL. Retains the
    /// selected root in the returned cursor so publication can continue.
    pub fn scrub_step(
        &self,
        cursor: Option<ScrubCursor>,
        budget: ScrubBudget,
    ) -> Result<ScrubStepReport, ScrubStepDenial> {
        let clock = self.monotonic_clock().clone();
        let started = clock.now();
        validate_budget(budget)?;
        let parts = self.read_parts().map_err(ScrubStepDenial::RootProtection)?;
        let cursor = match cursor {
            Some(cursor) => cursor,
            None => {
                let (generation, lease) = parts
                    .publication
                    .capture_scrub_root()
                    .map_err(ScrubStepDenial::RootProtection)?;
                let owner = self
                    .scrub
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let owner = owner.as_ref().ok_or(ScrubStepDenial::Admission(
                    PhysicalIntegrityScrubRequestDenial::RuntimeClosed,
                ))?;
                ScrubCursor::new_live(
                    self.runtime_identity(),
                    lease,
                    self.store_identity(),
                    parts.format.declaration(),
                    generation,
                    parts.publication.scrub_wal_port().scrub_wal_span(),
                    owner,
                )?
            }
        };
        let read = crate::physical_runtime::record_serving::CanonicalRecordReadPort::new(
            &parts.work_runtime,
            parts.core.lifecycle_generation(),
            parts.work_admission,
            parts.dispatch_admission.clone(),
            parts.record_work.clone(),
        );
        let media = LiveScrubMedia {
            media: &self.media,
            read,
            frames: parts.residency.ports(),
            wal: parts.publication.scrub_wal_port(),
        };
        cursor.step_live(self.runtime_identity(), &media, budget, clock, started)
    }

    /// Starts a bounded diagnostic session over explicit expected targets.
    /// Windows use Store-owned C6 memory and C5 diagnostic-background pacing.
    /// Selected records additionally retain a protected C5 root and route.
    /// Completion grants no repair authority.
    pub fn start_physical_integrity_scrub(
        &self,
        request: ManagedPhysicalIntegrityScrubRequest,
    ) -> Result<ManagedPhysicalIntegrityScrubHandle, PhysicalIntegrityScrubRequestDenial> {
        let parts = self
            .read_parts()
            .map_err(PhysicalIntegrityScrubRequestDenial::RootProtection)?;
        if request.store != self.store_identity()
            || request
                .targets()
                .iter()
                .any(|target| target.scope().store_identity() != self.store_identity())
        {
            return Err(PhysicalIntegrityScrubRequestDenial::RuntimeScopeMismatch);
        }
        let selected_reader = if request.targets().iter().any(|target| {
            matches!(
                target.source(),
                PhysicalIntegrityScrubSource::SelectedRecord(_)
            )
        }) {
            let reader = self
                .records()
                .map_err(PhysicalIntegrityScrubRequestDenial::RootProtection)?;
            if request.targets().iter().any(|target| {
                target
                    .issued_under()
                    .is_some_and(|root| root != reader.protected_root())
            }) {
                return Err(PhysicalIntegrityScrubRequestDenial::SelectedRootChanged);
            }
            Some(reader.for_diagnostic_scrub())
        } else {
            None
        };
        let read = crate::physical_runtime::record_serving::CanonicalRecordReadPort::new(
            &parts.work_runtime,
            parts.core.lifecycle_generation(),
            parts.work_admission,
            parts.dispatch_admission.clone(),
            parts.record_work.clone(),
        );
        let scrub = self
            .scrub
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let scrub = scrub.as_ref().expect("admitted scrub precedes shutdown");
        ManagedPhysicalIntegrityScrubHandle::start(
            self.monotonic_clock().clone(),
            request,
            scrub,
            read,
            selected_reader,
            parts.residency.ports().clone(),
            parts.core.lifecycle_state(),
            self.runtime_identity(),
        )
    }
}
