use super::{
    require_local_identity, RelationalBranchDeleteDenial, RelationalBranchDeletionOutcome,
};
use crate::branch::transition::BranchTransitionRecordError;
use crate::branch::{
    RelationalBranchIdentity, RelationalBranchLifecyclePosture, RelationalBranchPublicationCell,
    RelationalBranchTransition, RelationalBranchTransitionDurableStep,
    RelationalBranchTransitionStop,
};
use crate::durability::published_medium::live_transition::LiveBranchTransitionStep;
use crate::history::retention::RelationalRetentionAcquisitionDenial;
use worth_relational_branch::internal_port::branch::lifecycle::outcomes::assemble_branch_deletion_pending;
use worth_relational_branch::internal_port::branch::lifecycle::outcomes::assemble_deleted_relational_branch;

use super::RelationalBranchDeletionKind;

type Failure<S> = BranchTransitionRecordError<RelationalBranchDeleteDenial, S>;

impl crate::runtime::RelationalRuntime {
    /// Delete a branch: remove it and retire its head and name, or, while
    /// operations still hold it, mark it for deletion. Either is durable
    /// before it is live; a refusal or an unresolved fate leaves the
    /// registry, retention and head index exactly as they were.
    pub fn delete_branch(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        identity: &RelationalBranchIdentity,
    ) -> Result<
        RelationalBranchDeletionOutcome,
        RelationalBranchTransitionStop<RelationalBranchDeleteDenial>,
    > {
        if let Some(medium) = self.durability.medium() {
            medium.admit_home_program_write(None, None).map_err(|cause|
                RelationalBranchTransitionStop::Denied(
                    RelationalBranchDeleteDenial::DurablePublicationRefused(
                        crate::durability::medium::RelationalDurablePublicationRefusal::HomeProgramTransition(cause))))?;
        }
        let step = LiveBranchTransitionStep::new(self.durability.medium(), execution);
        self.delete_branch_with(
            execution,
            &step,
            identity,
            RelationalBranchDeletionKind::ByActiveOperations,
        )
        .map_err(Into::into)
    }

    /// Perform the deletion transition `kind` names for `identity`, making it
    /// durable through `step`. The branch's critical section is held from
    /// the identity re-check through the cutover.
    pub(crate) fn delete_branch_with<S: RelationalBranchTransitionDurableStep>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        step: &S,
        identity: &RelationalBranchIdentity,
        kind: RelationalBranchDeletionKind,
    ) -> Result<RelationalBranchDeletionOutcome, Failure<S::Stop>> {
        let denied = BranchTransitionRecordError::Denied;
        require_local_identity(self.runtime_instance_id(), identity)
            .map_err(|_| denied(RelationalBranchDeleteDenial::ForeignRuntime))?;
        if identity.branch_id() == &self.config.history.main_branch {
            return Err(denied(RelationalBranchDeleteDenial::MainBranch));
        }
        let unknown = || {
            denied(RelationalBranchDeleteDenial::UnknownBranch(
                identity.branch_id().clone(),
            ))
        };
        let publication = crate::runtime::state::subsystems::history::history_branch_transition::begin_branch_transition(&self.history);
        let publication_cell = self
            .history
            .branch_cell(identity.branch_id())
            .filter(|cell| cell.identity() == identity)
            .map(|cell| cell.publication_cell())
            .ok_or_else(unknown)?;
        let _coordination = publication_cell.coordination().enter();
        let _cell = self
            .history
            .branch_cell(identity.branch_id())
            .filter(|cell| cell.identity() == identity)
            .ok_or_else(unknown)?;
        let mut state = publication_cell.enter_state();
        let active_operation_count = publication_cell
            .head_retention()
            .binding()
            .map_err(|_| denied(RelationalBranchDeleteDenial::OwnerFailure))?
            .active_operation_count(identity)
            .map_err(|_| denied(RelationalBranchDeleteDenial::OwnerFailure))?;
        let kind = match kind {
            RelationalBranchDeletionKind::ByActiveOperations if active_operation_count > 0 => {
                if state.lifecycle_posture() == RelationalBranchLifecyclePosture::Deleting {
                    // Already requested and durable; nothing changes.
                    return Ok(waiting(identity, active_operation_count));
                }
                RelationalBranchDeletionKind::Requested
            }
            RelationalBranchDeletionKind::ByActiveOperations => {
                RelationalBranchDeletionKind::Delete
            }
            explicit => explicit,
        };
        let prior_generation = state.observation().generation();
        let prior_truth_version = state.truth_version();
        let branch = identity.branch_id().clone();
        if kind == RelationalBranchDeletionKind::Requested {
            let transition = RelationalBranchTransition::DeletionRequested {
                branch: branch.clone(),
                prior_generation,
                prior_truth_version,
            };
            publication.record_with_cutover(
                execution,
                step,
                state
                    .selected_root()
                    .ok_or(denied(RelationalBranchDeleteDenial::OwnerFailure))?
                    .retained_schema_authority(),
                || self.admit_name_retirement(&branch, transition),
                |_, _| {
                    self.history.retire_admitted_branch_name(branch.clone());
                    state.mark_deleting();
                },
            )?;
            return Ok(waiting(identity, active_operation_count));
        }
        self.delete_now(
            execution,
            step,
            identity,
            &publication_cell,
            &publication,
            &mut state,
            prior_generation,
            prior_truth_version,
        )
    }

    fn delete_now<S: RelationalBranchTransitionDurableStep>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        step: &S,
        identity: &RelationalBranchIdentity,
        publication_cell: &RelationalBranchPublicationCell,
        publication: &crate::runtime::BranchTransitionPublication<'_>,
        state: &mut crate::branch::reference_publication_cell::RelationalBranchPublicationStateGuard<'_>,
        prior_generation: worth_foundational::FoundationalBranchReferenceGeneration,
        prior_truth_version: crate::branch::RelationalBranchVersion,
    ) -> Result<RelationalBranchDeletionOutcome, Failure<S::Stop>> {
        let denied = BranchTransitionRecordError::Denied;
        let selected_root = state
            .selected_root()
            .ok_or(denied(RelationalBranchDeleteDenial::OwnerFailure))?;
        let previous_head_version = selected_root
            .commit_receipt()
            .map(|receipt| receipt.version_id);
        let head_retirement = self
            .history
            .reserve_branch_head_retirement(
                identity,
                &selected_root,
                publication_cell.head_retention(),
            )
            .map_err(|denial| denied(head_retirement_denial(denial)))?;
        let branch = identity.branch_id().clone();
        let transition = RelationalBranchTransition::Delete {
            branch: branch.clone(),
            prior_generation,
            prior_truth_version,
            head_commit: selected_root.commit_id(),
        };
        let retired_root_identity = publication.record_with_cutover(
            execution,
            step,
            selected_root.retained_schema_authority(),
            || self.admit_name_retirement(&branch, transition),
            |_, _| {
                #[cfg(test)]
                let skip_retire = m6_skip_branch_name_retirement();
                #[cfg(not(test))]
                let skip_retire = false;
                if !skip_retire {
                    self.history.retire_admitted_branch_name(branch.clone());
                }
                state.mark_deleting();
                let removed_cell = self
                    .history
                    .remove_branch_cell(&branch)
                    .expect(/* Proof: The deletion coordinator retains the branch operation gate across validation and removal; another deletion cannot remove this cell in between. */ "coordinated branch cell remains registered until deletion cutover");
                assert_eq!(/* Proof: The deletion holds the selected publication-cell state guard and branch coordination gate from identity validation through this cutover. The registry cannot replace that branch identity while those guards are held. */ removed_cell.identity(), identity);
                // Coordination and state have been held since selection; the
                // removed cell still selects this exact prepared root.
                let retired_root_identity = head_retirement.retire_head();
                self.history
                    .move_branch_head_basis(Some(&selected_root), None);
                self.visibility_pins()
                    .move_branch_head_visibility_residency(
                        &branch,
                        previous_head_version,
                        None,
                        None,
                    );
                retired_root_identity
            },
        )?;
        Ok(RelationalBranchDeletionOutcome::Deleted(
            assemble_deleted_relational_branch(identity.clone(), retired_root_identity),
        ))
    }

    /// Inside the reservation, where only transitions retire names: refuse a
    /// deletion whose name the bounded retired set cannot hold.
    fn admit_name_retirement(
        &self,
        branch: &crate::history::data::BranchId,
        transition: RelationalBranchTransition,
    ) -> Result<RelationalBranchTransition, RelationalBranchDeleteDenial> {
        self.history
            .admits_branch_name_retirement(branch)
            .then_some(transition)
            .ok_or(RelationalBranchDeleteDenial::RetiredIdentityCapacityExhausted)
    }
}

fn waiting(
    identity: &RelationalBranchIdentity,
    active_operation_count: u64,
) -> RelationalBranchDeletionOutcome {
    RelationalBranchDeletionOutcome::WaitingForActiveOperations(assemble_branch_deletion_pending(
        identity.clone(),
        active_operation_count,
    ))
}

fn head_retirement_denial(
    denial: RelationalRetentionAcquisitionDenial,
) -> RelationalBranchDeleteDenial {
    match denial {
        RelationalRetentionAcquisitionDenial::CapacityExhausted => {
            RelationalBranchDeleteDenial::RetentionBackpressure
        }
        RelationalRetentionAcquisitionDenial::IdentityExhausted => {
            RelationalBranchDeleteDenial::RetentionIdentityExhausted
        }
        _ => RelationalBranchDeleteDenial::OwnerFailure,
    }
}

#[cfg(test)]
thread_local! {
    static M6_SKIP_NAME_RETIREMENT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub(crate) fn set_m6_skip_branch_name_retirement_for_test(skip: bool) {
    M6_SKIP_NAME_RETIREMENT.with(|c| c.set(skip));
}

#[cfg(test)]
fn m6_skip_branch_name_retirement() -> bool {
    M6_SKIP_NAME_RETIREMENT.with(std::cell::Cell::get)
}
