use super::super::IndexGenerationPublicationBasis;
use super::work::MaintenanceWork;
use crate::contracts::indexes::data::definition::DerivedIndexId;
use crate::contracts::indexes::data::maintenance::{
    DerivedIndexMaintenanceDenialKind as Denial, SelectedIndexGenerationAdmissionStop,
};
use worth_relational_branch::internal_port::indexes::data::{
    DerivedIndexEntries, DerivedIndexGeneration,
};
pub struct PreparedRefresh {
    pub(super) publication: IndexGenerationPublicationBasis,
    pub(super) index_row_touches: Option<Vec<
        worth_relational_branch::internal_port::history::data::canonical_commit_envelope::RelationalDescriptiveTouch
    >>,
    pub(super) entries: Vec<(DerivedIndexId, DerivedIndexEntries)>,
    pub(super) reused: Vec<DerivedIndexGeneration>,
    pub(super) basis:
        Option<crate::runtime::state::subsystems::indexing::PreparedIndexBasisSelection>,
}

impl PreparedRefresh {
    pub fn publish_admitted(
        mut self,
        indexes: &crate::runtime::state::subsystems::indexing::IndexingSubsystem,
        work: &mut MaintenanceWork,
    ) -> Result<Vec<DerivedIndexGeneration>, Denial> {
        let count = self
            .entries
            .len()
            .checked_add(self.reused.len())
            .ok_or(Denial::WorkBudgetExceeded)?;
        work.array::<DerivedIndexGeneration>(count)?;
        work.array::<crate::contracts::indexes::data::definition::DerivedIndexGenerationId>(
            self.entries.len(),
        )?;
        let initialized = self
            .entries
            .len()
            .checked_add(count)
            .ok_or(Denial::WorkBudgetExceeded)?;
        work.prepare(initialized as u64, 0)?;
        let identities = indexes
            .reserve_generation_ids(self.entries.len())
            .ok_or(Denial::GenerationIdentityExhausted)?;
        let mut generations = Vec::with_capacity(count);
        for ((index, entries), identity) in self.entries.into_iter().zip(identities) {
            let width = self.publication.branch_id.0.len();
            work.prepare(
                (width as u64)
                    .checked_mul(2)
                    .ok_or(Denial::WorkBudgetExceeded)?,
                (width as u64)
                    .checked_mul(2)
                    .ok_or(Denial::WorkBudgetExceeded)?,
            )?;
            generations.push(super::super::prepared_generation(
                &self.publication,
                identity,
                index,
                entries,
            ));
        }
        let comparisons = count
            .checked_mul((usize::BITS - count.leading_zeros()) as usize + 1)
            .and_then(|n| n.checked_mul(4))
            .ok_or(Denial::WorkBudgetExceeded)?;
        work.prepare(comparisons as u64, 0)?;
        work.array::<DerivedIndexGeneration>(generations.len())?;
        for generation in &generations {
            let width =
                generation.source_branch_id.0.len() + generation.applicability.branch_id.0.len();
            work.prepare(width as u64 + 1, width as u64)?;
        }
        let mut publication = indexes
            .prepare_generation_batch(generations.clone(), self.basis.take(), |units, bytes| {
                work.prepare(units, bytes)
            })
            .map_err(|stop| match stop {
                SelectedIndexGenerationAdmissionStop::Admission(stop) => stop,
                SelectedIndexGenerationAdmissionStop::AccountingOverflow => {
                    Denial::WorkBudgetExceeded
                }
            })?;
        // All work, allocation, generation issuance and binding quotes precede effects.
        publication
            .admit_actual_geometry(|units, bytes| work.prepare(units, bytes))
            .map_err(|stop| match stop {
                SelectedIndexGenerationAdmissionStop::Admission(stop) => stop,
                SelectedIndexGenerationAdmissionStop::AccountingOverflow => {
                    Denial::WorkBudgetExceeded
                }
            })?;
        publication.publish_admitted();
        generations.extend(self.reused);
        generations.sort_unstable_by_key(|generation| generation.index_id);
        Ok(generations)
    }
}
