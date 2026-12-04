//! A fully funded, single-use batch bound to its actual prepared canonical root.
use super::super::prepared_generation;
use super::{publication::PreparedRefresh, work::MaintenanceWork};
use crate::contracts::history::data::coordinates::BranchId;
use crate::contracts::indexes::data::maintenance::DerivedIndexMaintenanceDenialKind as Denial;
use std::sync::Arc;
use worth_relational_branch::internal_port::branch::root::RelationalBranchRoot;
use worth_relational_branch::internal_port::indexes::data::DerivedIndexGeneration;
/// Fully derived payload owned by one single-use Relational candidate. Only
/// catalog installation remains after its canonical branch movement.
pub struct PreparedCandidateIndexPublication {
    pub(super) prepared: CandidateIndexPreparation,
    pub(super) funding: worth_execution::ExecutionMemoryReservation,
    pub(super) metadata: Option<worth_execution::ExecutionMemoryReservation>,
    pub(super) work: crate::contracts::indexes::data::maintenance::DerivedIndexMaintenanceWork,
}

pub(super) struct CandidateIndexPreparation {
    root_id: u64,
    branch_id: BranchId,
    commit_id: crate::contracts::history::data::coordinates::CommitId,
    version_id: crate::contracts::identity::data::primitives::VersionId,
    schema_version: crate::contracts::schema::data::SchemaVersionId,
    publication: crate::runtime::state::subsystems::indexing::PreparedGenerationBatch,
    aggregate_touches: Option<Vec<
        worth_relational_branch::internal_port::history::data::canonical_commit_envelope::RelationalDescriptiveTouch
    >>,
}

impl PreparedCandidateIndexPublication {
    pub fn take_aggregate_touches(&mut self) -> Option<Vec<
        worth_relational_branch::internal_port::history::data::canonical_commit_envelope::RelationalDescriptiveTouch
    >>{
        self.prepared.aggregate_touches.take()
    }

    pub fn work(
        &self,
    ) -> crate::contracts::indexes::data::maintenance::DerivedIndexMaintenanceWork {
        self.work
    }

    pub fn matches_root(&self, root: &Arc<RelationalBranchRoot>) -> bool {
        root.id() == self.prepared.root_id
            && root.commit_id() == Some(self.prepared.commit_id)
            && root.canonical_envelope().is_some_and(|envelope| {
                envelope.branch_context == self.prepared.branch_id
                    && envelope.commit.version_id == self.prepared.version_id
            })
            && root.schema_authority().schema_version() == self.prepared.schema_version
    }

    pub fn covers_home_definitions(
        &self,
        definitions: &crate::runtime::state::subsystems::indexing::PreparedRelationalIndexDefinitions,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<bool, worth_execution::WorkCeilingDenial> {
        self.prepared
            .publication
            .covers_home_definitions(definitions, execution)
    }

    pub fn admit_catalog(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<(), worth_execution::WorkCeilingDenial> {
        use crate::contracts::indexes::data::maintenance::SelectedIndexGenerationAdmissionStop as Stop;
        let mut metadata = execution.reserve_retained_memory(0)?;
        let mut total = 0u64;
        let admission = self
            .prepared
            .publication
            .admit_actual_geometry(|units, bytes| {
                execution.consult()?;
                pay_catalog_work(execution, units)?;
                total = total.checked_add(bytes).ok_or(
                    worth_execution::WorkCeilingDenial::Admission(
                        worth_execution::LeaseDenial::ChargedBytesOverflow,
                    ),
                )?;
                if let Some(memory) = metadata.as_mut() {
                    memory.resize(total).map_err(|denial| {
                        worth_execution::WorkCeilingDenial::Admission(
                            worth_execution::LeaseDenial::MemoryExhausted(denial),
                        )
                    })?;
                }
                Ok(())
            });
        match admission {
            Ok(()) => {
                self.metadata = metadata;
                Ok(())
            }
            Err(Stop::Admission(outcome)) => Err(outcome),
            Err(Stop::AccountingOverflow) => Err(worth_execution::WorkCeilingDenial::Admission(
                worth_execution::LeaseDenial::ChargedBytesOverflow,
            )),
        }
    }

    pub fn install_admitted(&mut self) {
        self.prepared.publication.install_admitted();
    }

    pub fn publish(mut self) {
        self.prepared.publication.settle_artifacts();
        // Native payload was installed at cutover. Retire the retained backing
        // and keys before releasing either original-request reservation.
        let Self {
            prepared,
            funding,
            metadata,
            work: _,
        } = self;
        drop(prepared);
        drop(metadata);
        drop(funding);
    }
}

impl CandidateIndexPreparation {
    pub(super) fn selection_state(
        &self,
    ) -> Option<Arc<crate::runtime::state::subsystems::indexing::IndexSelectionState>> {
        self.publication.selection_state()
    }

    pub(super) fn prepare(
        indexes: &crate::runtime::state::subsystems::indexing::IndexingSubsystem,
        prepared_root: &Arc<RelationalBranchRoot>,
        mut prepared: PreparedRefresh,
        work: &mut MaintenanceWork,
    ) -> Result<Self, Denial> {
        work.charge(prepared.entries.len())?;
        work.reserve_generation_publications(prepared.entries.len());
        work.array::<DerivedIndexGeneration>(prepared.entries.len())?;
        work.array::<crate::contracts::indexes::data::definition::DerivedIndexGenerationId>(
            prepared.entries.len(),
        )?;
        work.prepare(
            0,
            (prepared.publication.branch_id.0.len() * 2 * prepared.entries.len()) as u64,
        )?;
        let generation_ids = indexes
            .reserve_generation_ids(prepared.entries.len())
            .ok_or(Denial::GenerationIdentityExhausted)?;
        let generations: Vec<DerivedIndexGeneration> = prepared
            .entries
            .into_iter()
            .zip(generation_ids)
            .map(|((index_id, entries), generation_id)| {
                prepared_generation(&prepared.publication, generation_id, index_id, entries)
            })
            .collect();
        if let Some(basis) = &mut prepared.basis {
            for generation in &generations {
                let width = generation.source_branch_id.0.len()
                    + generation.applicability.branch_id.0.len();
                work.prepare(
                    width as u64 + 1,
                    (width
                        + std::mem::size_of::<DerivedIndexGeneration>()
                        + 2 * std::mem::size_of::<usize>()) as u64,
                )?;
                basis.replace_admitted(Arc::new(generation.clone()), &mut |units, bytes| {
                    work.prepare(units, bytes)
                })?;
            }
        }
        let publication = indexes
            .prepare_generation_batch(generations, prepared.basis, |units, bytes| {
                work.prepare(units, bytes)
            })
            .map_err(|stop| match stop {
                crate::contracts::indexes::data::maintenance::SelectedIndexGenerationAdmissionStop::Admission(stop) => stop,
                crate::contracts::indexes::data::maintenance::SelectedIndexGenerationAdmissionStop::AccountingOverflow => {
                    Denial::WorkBudgetExceeded
                }
            })?;
        if let Some(touches) = &mut prepared.aggregate_touches {
            let count = touches.len();
            work.prepare(
                (count as u64).saturating_mul(u64::from(usize::BITS - count.leading_zeros()) + 1),
                0,
            )?;
            touches.sort_unstable();
            touches.dedup();
        }
        Ok(CandidateIndexPreparation {
            root_id: prepared_root.id(),
            branch_id: prepared_root
                .canonical_envelope()
                .ok_or(Denial::CommitMismatch)?
                .branch_context
                .clone(),
            commit_id: prepared_root.commit_id().ok_or(Denial::CommitMismatch)?,
            version_id: prepared_root
                .axes()
                .map(|axes| {
                    crate::contracts::identity::data::primitives::VersionId(axes.storage_version)
                })
                .ok_or(Denial::CommitMismatch)?,
            schema_version: prepared_root.schema_authority().schema_version(),
            publication,
            aggregate_touches: prepared.aggregate_touches,
        })
    }
}

// This native metadata preparation shares the original request and preserves
// its actual first stop instead of replacing it with a nested-stop wrapper.
fn pay_catalog_work(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    units: u64,
) -> Result<(), worth_execution::WorkCeilingDenial> {
    let mut answer = None;
    let scope = execution.run_native_with_checkpoint(|context| {
        answer = Some(crate::contracts::execution::request_stage::checkpoint(
            context, units,
        ));
    });
    match (scope, answer) {
        (_, Some(Err(stop))) => Err(worth_execution::WorkCeilingDenial::Stopped(stop)),
        (Err(stop), _) => Err(stop),
        (Ok(_), Some(Ok(()))) => Ok(()),
        (Ok(_), None) => unreachable!("completed metadata admission executes its checkpoint"),
    }
}
