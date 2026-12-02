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

#[derive(Default)]
pub(super) struct RecoveredSignalSelection(
    BTreeMap<DurableSignalBranchIdentity, AdmittedSignalBranchBasis>,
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
        target: &AdmittedSignalBranchBasis,
    ) {
        if before != point && before.descriptor().branch() == point.descriptor().branch() {
            self.0.insert(point.descriptor().branch(), target.clone());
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
        for (branch, target) in self.0 {
            let descriptor = source.observe(branch).map_err(|_| Denial::BranchLineage)?;
            let current = source
                .readmit_descriptor(&descriptor)
                .map_err(|_| Denial::BranchLineage)?;
            if current.basis().admission_identity() != target.admission_identity() {
                source
                    .retain_workspace_point(execution, &target)
                    .map_err(|_| Denial::BranchLineage)?;
                basis
                    .select_workspace_point(execution, current.basis(), &target, || {
                        Ok::<_, Denial>(())
                    })
                    .map_err(|_| Denial::BranchLineage)??;
            }
        }
        Ok(())
    }
}
