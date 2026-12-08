use std::num::{NonZeroU64, NonZeroUsize};

use worth_store_buffer_pool::PhysicalResidencyPool;

use self::failure_outcome::{
    pressure_basis, project_candidate_admission_failure, project_residency_failure,
};
use super::RecordPublicationDirector;
use crate::physical_runtime::{
    durability::{
        PhysicalDataDispatchFailureCause, PhysicalDataDispatchOutcome, PhysicalDataFrameKind,
    },
    record_serving::{
        residency::candidate_frame_residency::{
            CandidateFrameCoordinate, CandidateFrameDeclaration, CandidateFrameRole,
            CandidateFrameSet,
        },
        PhysicalRecordPressureBasis,
    },
    WalDurablePhysicalMutation,
};

mod effect_progression;
mod failure_outcome;

impl RecordPublicationDirector {
    pub(super) fn dispatch_wal_durable_data(
        &self,
        durable: WalDurablePhysicalMutation,
    ) -> PhysicalDataDispatchOutcome {
        let Some(runtime) = self.roots.runtime.upgrade() else {
            return PhysicalDataDispatchOutcome::NotStarted {
                durable,
                cause: PhysicalDataDispatchFailureCause::PublicationAuthorityReleased,
            };
        };
        if let Some(cause) = self.dispatch_admission_failure(&durable) {
            return PhysicalDataDispatchOutcome::NotStarted { durable, cause };
        }
        // This lane adopts already-executed, synchronized copy receipts. The
        // typed plan owns the nonclone capability; no frame write is invented.
        if durable.source_copy().is_some() {
            return PhysicalDataDispatchOutcome::Dispatched(
                crate::physical_runtime::DataDispatchedPhysicalMutation::from_source_copy(durable),
            );
        }
        // A root-only member has no data frame to dispatch.
        if durable.root_only().is_some() {
            return PhysicalDataDispatchOutcome::Dispatched(
                crate::physical_runtime::DataDispatchedPhysicalMutation::from_root_only(durable),
            );
        }
        let declaration = match candidate_declaration(&durable, self.current_root().generation()) {
            Some(declaration) => declaration,
            None => {
                return PhysicalDataDispatchOutcome::NotStarted {
                    durable,
                    cause: PhysicalDataDispatchFailureCause::CandidateFrameContract(
                        crate::physical_runtime::CandidateFrameContractViolation::UnexpectedFrame,
                    ),
                };
            }
        };
        let count = NonZeroUsize::new(declaration.declarations().len())
            .expect("a WAL-bound data plan has nonempty frames");
        let candidate_metadata = PhysicalResidencyPool::candidate_batch_operation_bytes(count)
            .expect("bounded WAL data plan has bounded candidate metadata");
        let bytes = match declaration
            .total_frame_bytes()
            .checked_add(candidate_metadata.get())
            .and_then(NonZeroU64::new)
        {
            Some(bytes) => bytes,
            None => {
                return PhysicalDataDispatchOutcome::NotStarted {
                    durable,
                    cause: PhysicalDataDispatchFailureCause::CandidateAdmission(
                        crate::physical_runtime::RecordAppendDenial::BatchByteLimitExceeded {
                            required_bytes: declaration.total_frame_bytes(),
                            maximum_bytes: u64::MAX - candidate_metadata.get(),
                        },
                    ),
                };
            }
        };
        let store_basis =
            PhysicalRecordPressureBasis::for_store(self.roots.durability.store_identity());
        let allocation = match self.roots.residency.begin_foreground_write_operation(bytes) {
            Ok(allocation) => allocation,
            Err(denial) => {
                return PhysicalDataDispatchOutcome::NotStarted {
                    durable,
                    cause: project_residency_failure(
                        denial.into(),
                        self.roots.generation,
                        store_basis,
                    ),
                };
            }
        };
        let candidate_basis = declaration
            .declarations()
            .first()
            .copied()
            .and_then(|frame| {
                pressure_basis(
                    self.roots.durability.store_identity(),
                    frame.coordinate(),
                    frame.length(),
                )
            })
            .unwrap_or(store_basis);
        let residency = match self
            .roots
            .residency
            .begin_candidate_publication(&allocation, declaration)
        {
            Ok(residency) => residency,
            Err(denial) => {
                return PhysicalDataDispatchOutcome::NotStarted {
                    durable,
                    cause: project_candidate_admission_failure(
                        denial,
                        self.roots.generation,
                        candidate_basis,
                    ),
                };
            }
        };
        effect_progression::DurableFrameDispatch::new(
            self,
            store_basis,
            runtime.executor.record_serving_media(),
        )
        .execute(durable, residency)
    }

    fn dispatch_admission_failure(
        &self,
        durable: &WalDurablePhysicalMutation,
    ) -> Option<PhysicalDataDispatchFailureCause> {
        let identity = durable.mutation_identity();
        if identity.store_identity() != self.roots.durability.store_identity() {
            return Some(PhysicalDataDispatchFailureCause::ForeignStore);
        }
        if identity.runtime_identity() != self.roots.durability.runtime_identity() {
            return Some(PhysicalDataDispatchFailureCause::StaleRuntime);
        }
        if durable.appended().reserved().signal_profile() != self.roots.signal_profile {
            return Some(PhysicalDataDispatchFailureCause::SignalProfileMismatch);
        }
        None
    }
}

pub(super) fn candidate_declaration(
    durable: &WalDurablePhysicalMutation,
    root_generation: u64,
) -> Option<CandidateFrameSet> {
    let frames = durable
        .data_frames()?
        .iter()
        .skip(durable.completed_data_frames())
        .map(|frame| {
            let target = frame.basis().target();
            let coordinate = target.coordinate();
            CandidateFrameDeclaration::new(
                candidate_role(target.kind()),
                CandidateFrameCoordinate::new(coordinate.artifact(), coordinate.offset()),
                coordinate.length(),
            )
        })
        .collect::<Option<Vec<_>>>()?;
    CandidateFrameSet::new(root_generation, frames)
}

pub(super) const fn candidate_role(kind: PhysicalDataFrameKind) -> CandidateFrameRole {
    match kind {
        PhysicalDataFrameKind::InlinePage => CandidateFrameRole::InlinePage,
        PhysicalDataFrameKind::ExtentChunk => CandidateFrameRole::ExtentChunk,
    }
}
