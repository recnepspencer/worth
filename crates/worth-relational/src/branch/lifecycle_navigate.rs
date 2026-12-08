//! Retained-commit branch-head navigation (workspace undo and redo).
//!
//! A live branch's head moves to a commit its history already retains. No
//! commit is authored. Like archive and delete, the move is durable before it
//! is live: the recorded `Navigate` transition names the exact prior axes and
//! the target head, and recovery replays it onto the same branch.
use crate::branch::transition::BranchTransitionRecordError;
use crate::branch::{
    AdmittedRelationalBranchBasis, RelationalBranchNavigationDenial as Denial,
    RelationalBranchRoot, RelationalBranchTransition, RelationalBranchTransitionDurableStep,
    RelationalBranchTransitionStop, CANONICAL_RUNTIME_INSTANCE_ID,
};
use crate::durability::published_medium::live_transition::LiveBranchTransitionStep;
use crate::runtime::RelationalRuntime;
use std::sync::Arc;
use worth_foundational::FoundationalBranchTarget;
use worth_relational_branch::internal_port::branch::basis::AdmittedRelationalBranchBasisFieldsPort as _;
use worth_relational_contracts::internal_port::branch::target::{
    RelationalBranchTarget, RelationalBranchTargetOwnerPort as _,
};

/// The retained commit a branch head moves to: its head in this runtime's
/// frame and the exact immutable root that head selects.
pub(crate) struct RelationalNavigationTarget {
    pub(crate) head: RelationalBranchTarget,
    pub(crate) root: Arc<RelationalBranchRoot>,
}

impl RelationalRuntime {
    /// Move `expected`'s live branch head to the commit `target` retains.
    ///
    /// `expected` must still be the branch's exact current basis; `target`
    /// is any retained basis of this runtime, normally one the composing
    /// owner holds for an older commit of the same branch. Returns the
    /// admitted basis of the moved head. A refusal or an unresolved durable
    /// fate leaves the branch exactly as it was.
    pub fn navigate_branch(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        expected: &AdmittedRelationalBranchBasis,
        target: &AdmittedRelationalBranchBasis,
    ) -> Result<AdmittedRelationalBranchBasis, RelationalBranchTransitionStop<Denial>> {
        self.navigate_branch_preparing(execution, expected, target, |basis| {
            Ok::<_, std::convert::Infallible>(basis.clone())
        })
        .map(|result| result.unwrap_or_else(|never| match never {}))
    }

    /// Prepare a composing owner's successor from the exact would-be basis.
    /// A preparation refusal precedes the durable transition and its cutover.
    pub(crate) fn navigate_branch_preparing<T, E>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        expected: &AdmittedRelationalBranchBasis,
        target: &AdmittedRelationalBranchBasis,
        prepare: impl FnOnce(&AdmittedRelationalBranchBasis) -> Result<T, E>,
    ) -> Result<Result<T, E>, RelationalBranchTransitionStop<Denial>> {
        if let Some(medium) = self.durability.medium() {
            medium.admit_home_program_write(None, None).map_err(|cause| {
                RelationalBranchTransitionStop::Denied(Denial::DurablePublicationRefused(
                    crate::durability::medium::RelationalDurablePublicationRefusal::HomeProgramTransition(cause),
                ))
            })?;
        }
        let target = self
            .retained_navigation_target(target)
            .map_err(RelationalBranchTransitionStop::Denied)?;
        let step = LiveBranchTransitionStep::new(self.durability.medium(), execution);
        self.navigate_branch_with(execution, &step, expected, target, prepare)
            .map_err(Into::into)
    }

    fn retained_navigation_target(
        &self,
        target: &AdmittedRelationalBranchBasis,
    ) -> Result<RelationalNavigationTarget, Denial> {
        if target.identity().runtime_instance_id() != self.runtime_instance_id() {
            return Err(Denial::ForeignRuntime);
        }
        let FoundationalBranchTarget::Basis(head) = target.reference().target() else {
            return Err(Denial::TargetMismatch);
        };
        Ok(RelationalNavigationTarget {
            head: head.clone(),
            root: Arc::clone(&target.owner_inner().root),
        })
    }

    /// Navigate through `step`: live publication or recovery replay.
    ///
    /// The branch's coordination and publication state are held from the
    /// currentness check through the cutover, so no commit can land between
    /// them. Cost: one reservation wait, the durable step, one basis issue and
    /// O(1) state changes.
    pub(crate) fn navigate_branch_with<S: RelationalBranchTransitionDurableStep, T, E>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        step: &S,
        expected: &AdmittedRelationalBranchBasis,
        target: RelationalNavigationTarget,
        prepare: impl FnOnce(&AdmittedRelationalBranchBasis) -> Result<T, E>,
    ) -> Result<Result<T, E>, BranchTransitionRecordError<Denial, S::Stop>> {
        let denied = BranchTransitionRecordError::Denied;
        let identity = expected.identity();
        crate::branch::lifecycle::require_local_identity(self.runtime_instance_id(), identity)
            .map_err(|_| denied(Denial::ForeignRuntime))?;
        let cell = self
            .history
            .branch_cell(identity.branch_id())
            .filter(|cell| cell.identity() == identity)
            .ok_or_else(|| denied(Denial::UnknownBranch(identity.branch_id().clone())))?;
        let reserved = cell
            .reserve_head_navigation(&self.history)
            .map_err(denied)?;
        // A commit authored on this branch already has its index selection
        // here; one inherited from another branch carries the exact rows and
        // reissues scoped generations so they survive the author's retirement.
        let inherited_from = target
            .root
            .commit_receipt()
            .map(|receipt| &receipt.branch_id)
            .filter(|source| *source != identity.branch_id());
        let indexes = match inherited_from {
            Some(source) => self
                .indexes
                .catalog_binding()
                .prepare_navigation_selection(execution, source, identity.branch_id(), &target.root)
                .map_err(|_| denied(Denial::DerivedIndexPreparation))?,
            None => None,
        };
        let publication =
            crate::runtime::state::subsystems::history::history_branch_transition::begin_branch_transition(&self.history);
        let publication_cell = cell.publication_cell();
        let coordination = publication_cell.coordination().enter();
        let mut state = publication_cell.enter_state();
        if !state.matches_current_basis(expected) {
            return Err(denied(Denial::StaleExpectedHead));
        }
        // The branch's naming moves with its head, prepared before the step
        // is durable and installed in its cutover.
        let naming = self
            .prepare_naming_navigation(
                execution,
                identity.branch_id(),
                state.observation().target(),
                &target.head,
                inherited_from,
            )
            .map_err(denied)?;
        let transition = RelationalBranchTransition::Navigate {
            branch: identity.branch_id().clone(),
            prior_generation: state.observation().generation(),
            prior_truth_version: state.truth_version(),
            head: target
                .head
                .rebind_runtime_instance_id(CANONICAL_RUNTIME_INSTANCE_ID),
        };
        let schema = target.root.retained_schema_authority();
        let prepared = state
            .prepare_navigation(reserved, target.head, target.root)
            .map_err(denied)?;
        let basis = cell
            .issue_navigated_basis(&prepared)
            .map_err(|denial| denied(map_basis_denial(denial)))?;
        let successor = match prepare(&basis) {
            Ok(successor) => successor,
            Err(cause) => return Ok(Err(cause)),
        };
        let naming_source = naming.source().cloned();
        let navigated = publication.record_with_cutover(
            execution,
            step,
            schema,
            || {
                // A source can retire after preparation but before this
                // transition acquires its durable publication order.
                if naming_source
                    .as_ref()
                    .is_some_and(|source| self.history.branch_cell(source).is_none())
                {
                    return Err(Denial::NamingUnavailable);
                }
                Ok(transition)
            },
            |_, _| {
                let navigated = state.install_navigation(prepared, &self.history);
                if let Some(indexes) = indexes {
                    indexes.publish();
                }
                self.lineage
                    .naming_basis_binding()
                    .install_head_navigation(naming);
                navigated
            },
        )?;
        drop(state);
        drop(coordination);
        drop(publication);
        navigated.settle_visibility(identity.branch_id(), self.into());
        Ok(Ok(successor))
    }
}

impl RelationalRuntime {
    fn prepare_naming_navigation(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        branch: &crate::history::data::BranchId,
        current: &FoundationalBranchTarget<RelationalBranchTarget>,
        target: &RelationalBranchTarget,
        inherited_from: Option<&crate::history::data::BranchId>,
    ) -> Result<
        worth_relational_lineage::internal_port::runtime::state::subsystems::lineage::PreparedNamingNavigation,
        Denial,
    >{
        let FoundationalBranchTarget::Basis(head) = current else {
            return Err(Denial::TargetMismatch);
        };
        let commit = |head: &RelationalBranchTarget| {
            crate::history::data::CommitId(head.selected_commit_id())
        };
        let (from, to) = (commit(head), commit(target));
        let naming = self.lineage.naming_basis_binding();
        let source = if to <= from {
            if !self
                .history
                .is_first_parent_ancestor(execution, to, from)
                .map_err(|_| Denial::NamingUnavailable)?
            {
                return Err(Denial::NamingUnavailable);
            }
            None
        } else {
            let tip = naming.navigation_tip(branch);
            let redo = match tip.filter(|tip| to <= *tip) {
                Some(tip) => self
                    .history
                    .is_first_parent_ancestor(execution, to, tip)
                    .map_err(|_| Denial::NamingUnavailable)?,
                None => false,
            };
            if redo {
                None
            } else {
                match inherited_from {
                    Some(source) if self.history.branch_cell(source).is_some() => Some(source),
                    _ => return Err(Denial::NamingUnavailable),
                }
            }
        };
        naming
            .prepare_head_navigation(branch, from, to, source)
            .map_err(|_| Denial::NamingUnavailable)
    }
}

fn map_basis_denial(denial: crate::branch::RelationalBranchBasisDenial) -> Denial {
    match denial {
        crate::branch::RelationalBranchBasisDenial::RetentionCapacityExhausted
        | crate::branch::RelationalBranchBasisDenial::RetentionIdentityExhausted => {
            Denial::RetentionCapacityExhausted
        }
        crate::branch::RelationalBranchBasisDenial::UnavailableRetainedTarget
        | crate::branch::RelationalBranchBasisDenial::OwnerUnavailable => {
            Denial::RetentionOwnerUnavailable
        }
        _ => Denial::TargetMismatch,
    }
}
