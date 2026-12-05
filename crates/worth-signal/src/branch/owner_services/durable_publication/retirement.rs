//! A durable branch retirement writes its exact terminal reference before cutover.
use super::*;
use crate::branch::{
    SignalBranchRetirementDenial, SignalBranchRetirementReason, SignalBranchRetirementReceipt,
};
use crate::durability::{
    publication_binding::{admit_branch_record, SignalCommittedAdvanceRecord},
    SignalAuthoredBranchChange, SignalPublicationObservation,
};
use std::collections::BTreeSet;
use worth_execution::{ExecutionMemoryReservation, ExecutionRequest};
use worth_proof::{AdmittedCompositeSignalPublication, TransitionOutcome};

use crate::branch::owner_services::SignalDurableBranchHandle;

#[derive(Debug)]
pub enum SignalDurableRetirementDenial {
    Retirement(SignalBranchRetirementDenial),
    Publication(SignalDurableAdvanceDenial),
}

impl From<SignalDurableAdvanceDenial> for SignalDurableRetirementDenial {
    fn from(cause: SignalDurableAdvanceDenial) -> Self {
        Self::Publication(cause)
    }
}

impl From<SignalBranchRetirementDenial> for SignalDurableRetirementDenial {
    fn from(cause: SignalBranchRetirementDenial) -> Self {
        Self::Retirement(cause)
    }
}

impl<D, I, E, Ctx, T> SignalDurableBranchMutationPort<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    /// Retire an exact branch in a standalone durable Signal owner.
    pub fn retire_branch(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        expected: SignalDurableBranchHandle,
    ) -> Result<SignalBranchRetirementReceipt, SignalDurableRetirementDenial> {
        self.retire(execution, expected, None, || {})
    }

    /// Retire the exact branch the installed composing owner admitted.
    pub fn retire_composite_branch(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        expected: SignalDurableBranchHandle,
        grant: AdmittedCompositeSignalPublication,
        release_custody: impl FnOnce(),
    ) -> Result<SignalBranchRetirementReceipt, SignalDurableRetirementDenial> {
        self.retire(execution, expected, Some(grant), release_custody)
    }

    fn retire(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        expected: SignalDurableBranchHandle,
        grant: Option<AdmittedCompositeSignalPublication>,
        release_custody: impl FnOnce(),
    ) -> Result<SignalBranchRetirementReceipt, SignalDurableRetirementDenial> {
        use SignalDurableAdvanceDenial as Dn;
        let state = self.state.upgrade().ok_or(Dn::OwnerUnavailable)?;
        let owner = Self::admit_durable_owner(&state, &expected)?;
        let descriptor = expected.descriptor().clone();
        let branch = expected.basis().branch_id();
        let commitment = expected.retirement_commitment();
        let mut publication = RetirementPublication::reserve(
            &state,
            branch,
            grant.as_ref().map(|grant| (grant, &commitment)),
            execution,
        )?;
        release_custody();
        let admission = owner
            .admit()
            .map_err(super::super::mutation_port::map_advance_admission_denial)
            .map_err(Dn::Mutation)?;
        let plan = match owner.plan_retirement_exact(
            &admission,
            expected.into_basis(),
            SignalBranchRetirementReason::DependencyCancellation,
        ) {
            TransitionOutcome::Success(plan) => plan,
            TransitionOutcome::Denied(cause) => return Err(cause.into()),
        };
        let reservation =
            owner.reserve_batch_retirement_after(&admission, &plan, &BTreeSet::new())?;
        let definition = state
            .source
            .lock()
            .map_err(|_| Dn::PublicationStatePoisoned)?
            .definition_record(&descriptor)
            .map_err(Dn::Readmission)?;
        let location =
            SignalAdvanceLocationReservation::reserve(execution).map_err(Dn::Readmission)?;
        let artifact = SignalBranchAdvanceArtifact::capture(
            execution,
            publication.original,
            descriptor,
            None,
            SignalAuthoredBranchChange::Retired,
        )
        .map_err(Dn::Frame)?;
        let committed = publication.publish(artifact, definition, execution)?;
        let receipt = reservation.execute(
            plan,
            &super::super::SignalOwnerCancellationSource::new().token(),
        )?;
        state
            .source
            .lock()
            .expect("original source owner")
            .record_committed_advance(committed, location);
        publication.unresolved = false;
        Ok(receipt)
    }
}

struct RetirementPublication<'a, D, I, T>
where
    D: Copy + Ord + std::fmt::Debug + 'static,
    I: Copy + Ord + 'static,
    T: Copy + Ord + 'static,
{
    state: &'a SignalDurablePublicationState<D, I, T>,
    branch: SignalBranchId,
    original: SignalBranchAdvanceIdentity,
    unresolved: bool,
    _memory: Option<ExecutionMemoryReservation>,
}

impl<'a, D, I, T> RetirementPublication<'a, D, I, T>
where
    D: Copy + Ord + std::fmt::Debug + 'static,
    I: Copy + Ord + 'static,
    T: Copy + Ord + 'static,
{
    fn reserve(
        state: &'a SignalDurablePublicationState<D, I, T>,
        branch: SignalBranchId,
        grant: Option<(&AdmittedCompositeSignalPublication, &[u8; 32])>,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<Self, SignalDurableAdvanceDenial> {
        use SignalDurableAdvanceDenial as Dn;
        execution.consult().map_err(Dn::Request)?;
        let bytes = crate::data::retained_storage::btree_structure_charge::<
            SignalBranchId,
            SignalBranchAdvanceIdentity,
        >(1)
        .map_err(|_| {
            Dn::Readmission(crate::durability::SignalOwnerReadmissionDenial::MetadataCapacity)
        })?
        .bytes();
        let memory = execution
            .reserve_retained_memory(bytes)
            .map_err(Dn::Request)?;
        let _installed = state.admit_publication_grant(grant)?;
        let mut table = state
            .tasks
            .lock()
            .map_err(|_| Dn::PublicationStatePoisoned)?;
        if table.capture_active {
            return Err(Dn::CheckpointCaptureInProgress {
                owner: state.binding().owner(),
            });
        }
        if let Some(original) = *state
            .unsettled
            .lock()
            .map_err(|_| Dn::PublicationStatePoisoned)?
        {
            return Err(Dn::PublicationUnsettled { original });
        }
        if let Some(&original) = table.branches.get(&branch) {
            return Err(Dn::BranchReserved { original });
        }
        let mut turn = state
            .physical_turn
            .lock()
            .map_err(|_| Dn::PublicationStatePoisoned)?;
        if turn.is_some() {
            return Err(Dn::Medium(
                crate::durability::SignalDurableMediumDenial::PublicationBusy,
            ));
        }
        let original = state
            .source
            .lock()
            .map_err(|_| Dn::PublicationStatePoisoned)?
            .frontiers
            .issue_advance()
            .map_err(Dn::Readmission)?;
        table.branches.insert(branch, original);
        table.retirement = Some(original);
        *turn = Some(original);
        Ok(Self {
            state,
            branch,
            original,
            unresolved: false,
            _memory: memory,
        })
    }

    fn publish(
        &mut self,
        artifact: SignalBranchAdvanceArtifact,
        definition: Arc<SignalDefinitionSourceRecord>,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<SignalCommittedAdvanceRecord, SignalDurableAdvanceDenial> {
        use SignalDurableAdvanceDenial as Dn;
        self.unresolved = true;
        let completion = loop {
            match self.state.medium.advance_branch(&artifact, execution) {
                SignalPublicationObservation::Finished(completion) => break completion,
                SignalPublicationObservation::Pending => {
                    if execution.consult().is_err() {
                        return Err(Dn::PublicationUnsettled {
                            original: self.original,
                        });
                    }
                    std::thread::yield_now();
                }
            }
        };
        match admit_branch_record(artifact, definition, completion) {
            Ok(record) => Ok(record),
            Err((_, DurablePublicationFate::ProvenNoEffect { detail })) => {
                self.unresolved = false;
                Err(detail.into())
            }
            Err((_, DurablePublicationFate::Indeterminate { .. })) => {
                Err(Dn::PublicationUnsettled {
                    original: self.original,
                })
            }
            Err((_, DurablePublicationFate::Committed)) => {
                unreachable!("committed record is returned as success")
            }
        }
    }
}

impl<D, I, T> Drop for RetirementPublication<'_, D, I, T>
where
    D: Copy + Ord + std::fmt::Debug + 'static,
    I: Copy + Ord + 'static,
    T: Copy + Ord + 'static,
{
    fn drop(&mut self) {
        let mut table = self
            .state
            .tasks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.unresolved {
            *self
                .state
                .unsettled
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(self.original);
        }
        table.retirement = None;
        table.branches.remove(&self.branch);
        *self
            .state
            .physical_turn
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }
}
