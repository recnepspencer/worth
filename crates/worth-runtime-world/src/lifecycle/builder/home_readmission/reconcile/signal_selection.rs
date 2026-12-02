//! Reinstall the latest logical selection of each Signal cell before service.
//! The Signal journal owns issuance of generations and authored originals.
//! World's Navigated original owns selection of one of those originals.
use crate::durability::{WorldReadmissionDenial as Denial, WorldRecoveredJournalState};
use crate::lifecycle::RuntimeWorldAuthoredSignalAttachment;
use std::collections::BTreeMap;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::DurableSignalBranchIdentity;
use worth_signal::facade::{
    branch::AdmittedSignalBranchBasis, durability::SignalRecordedSourcePoint,
};

struct SelectedSignalPoint {
    cell_basis: AdmittedSignalBranchBasis,
    target_basis: AdmittedSignalBranchBasis,
}

#[derive(Default)]
pub(super) struct RecoveredSignalSelection(
    BTreeMap<DurableSignalBranchIdentity, SelectedSignalPoint>,
);

impl RecoveredSignalSelection {
    pub(super) fn note_publication(
        &mut self,
        position: u64,
        recovered: &WorldRecoveredJournalState,
    ) {
        if let Some(record) = recovered.occurrences.get(&position)
            && let Some(actual) = record.owners().signal()
        {
            self.0.remove(&actual.point().descriptor().branch());
        }
    }

    pub(super) fn note_navigation(
        &mut self,
        before: &SignalRecordedSourcePoint,
        point: &SignalRecordedSourcePoint,
        cell_basis: &AdmittedSignalBranchBasis,
        target_basis: &AdmittedSignalBranchBasis,
    ) -> SignalRecordedSourcePoint {
        let branch = before.descriptor().branch();
        let same_branch = branch == point.descriptor().branch();
        if before != point || !same_branch || self.0.contains_key(&branch) {
            self.0.insert(
                branch,
                SelectedSignalPoint {
                    cell_basis: cell_basis.clone(),
                    target_basis: target_basis.clone(),
                },
            );
        }
        if same_branch {
            point.clone()
        } else {
            before.clone()
        }
    }

    pub(super) fn install<D, I, E, Ctx, T>(
        mut self,
        signal: &RuntimeWorldAuthoredSignalAttachment<D, I, E, Ctx, T>,
        unpublished: &super::super::signal_effects::ReadmittedSignalEffects,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<(), Denial>
    where
        D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
        I: Copy + Ord + Send + Sync + 'static,
        T: Copy + Ord + Send + Sync + 'static,
    {
        for branch in unpublished.unpublished_branches() {
            self.0.remove(&branch);
        }
        let source = signal.source_port();
        let basis = signal.workspace_port();
        for (branch, selection) in self.0 {
            let descriptor = source.observe(branch).map_err(|_| Denial::BranchLineage)?;
            let current = source
                .readmit_descriptor(&descriptor)
                .map_err(|_| Denial::BranchLineage)?;
            if current.basis().admission_identity() != selection.cell_basis.admission_identity() {
                source
                    .retain_workspace_point(execution, &selection.cell_basis)
                    .map_err(|_| Denial::BranchLineage)?;
                basis
                    .select_workspace_point(
                        execution,
                        current.basis(),
                        &selection.cell_basis,
                        || Ok::<_, Denial>(()),
                    )
                    .map_err(|_| Denial::BranchLineage)??;
            }
            if selection.cell_basis.admission_identity()
                != selection.target_basis.admission_identity()
            {
                source
                    .retain_workspace_point_for_cell(
                        execution,
                        &selection.cell_basis,
                        &selection.target_basis,
                    )
                    .map_err(|_| Denial::BranchLineage)?;
                basis
                    .select_workspace_point(
                        execution,
                        &selection.cell_basis,
                        &selection.target_basis,
                        || Ok::<_, Denial>(()),
                    )
                    .map_err(|_| Denial::BranchLineage)??;
            }
        }
        Ok(())
    }
}
