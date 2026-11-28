//! Compare an async observation against the current native branch and touch stream.
use worth_execution::ExecutionRequest;
use worth_foundational::facade::FoundationalBranchTarget;
use worth_relational::facade::{
    branch::RelationalBranchLifecyclePosture,
    history::CommitId,
    publication::{
        CommitTouchEntities, CommitTouchInterest, CommitTouchWindow, PatchStreamPosition,
    },
};

use crate::facade::{
    BridgeAsyncCompletionRejection as Rejection, BridgeAsyncCompletionRejectionKind as Kind,
    BridgeAsyncRequestTruthViewBasis as Basis, BridgeAsyncRequestTruthViewBasisKind, RuntimeBridge,
};

use super::RuntimeBridgeRelationalSource;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BridgeAsyncBasisCurrencyOutcome {
    Current,
    SupersededByRelationalCommit {
        request_commit: Option<CommitId>,
        current_commit: CommitId,
        current_position: PatchStreamPosition,
    },
}

/// Carries the exact admitted observation through retry and completion even
/// after the temporary snapshot registration used for admission is released.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct AdmittedRelationalAsyncBasis {
    runtime_instance_id: u64,
    commit: Option<CommitId>,
}

use BridgeAsyncBasisCurrencyOutcome::{Current, SupersededByRelationalCommit};

impl RuntimeBridge {
    pub(crate) fn retain_owned_async_basis(&self, mut basis: Basis) -> Result<Basis, Rejection> {
        if is_live(&basis)
            && let Some(source) = self.relational_source()
        {
            basis.retain_native_basis(source.admit_async_basis(&basis)?);
        }
        Ok(basis)
    }

    pub fn observe_async_basis_currency(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        basis: &Basis,
    ) -> Result<BridgeAsyncBasisCurrencyOutcome, Rejection> {
        self.with_async_basis_currency(execution, basis, Ok)
    }

    pub(crate) fn with_async_basis_currency<T>(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        basis: &Basis,
        accept: impl FnOnce(BridgeAsyncBasisCurrencyOutcome) -> Result<T, Rejection>,
    ) -> Result<T, Rejection> {
        if !is_live(basis) {
            return accept(Current);
        }
        let Some(source) = self.relational_source() else {
            return accept(Current);
        };
        source.with_async_basis_currency(execution, basis, accept)
    }
}

impl RuntimeBridgeRelationalSource {
    fn admit_async_basis(&self, basis: &Basis) -> Result<AdmittedRelationalAsyncBasis, Rejection> {
        let snapshot = basis
            .truth_snapshot_identity()
            .ok_or_else(|| unavailable("async basis has no retained observation"))?;
        let observed = self
            .observation_bindings
            .resolve(snapshot)
            .map_err(|cause| unavailable(cause.to_string()))?;
        let request_commit = observed.observation().commit_id();
        if Some(observed.branch_id())
            != basis
                .truth_branch_identity()
                .and_then(|branch| branch.branch_id())
            || basis
                .truth_commit_identity()
                .is_some_and(|commit| commit.commit_id() != request_commit)
        {
            return Err(unavailable(
                "async observation does not match its branch or commit",
            ));
        }
        Ok(AdmittedRelationalAsyncBasis {
            runtime_instance_id: self.runtime.runtime_instance_id(),
            commit: request_commit,
        })
    }

    fn with_async_basis_currency<T>(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        basis: &Basis,
        accept: impl FnOnce(BridgeAsyncBasisCurrencyOutcome) -> Result<T, Rejection>,
    ) -> Result<T, Rejection> {
        let branch = basis
            .truth_branch_identity()
            .and_then(|branch| branch.branch_id())
            .ok_or_else(|| unavailable("async basis has no native branch"))?;
        let anchor = match basis.native_basis() {
            Some(anchor) if anchor.runtime_instance_id == self.runtime.runtime_instance_id() => {
                anchor
            }
            Some(_) => {
                return Err(unavailable(
                    "async basis belongs to another relational runtime",
                ))
            }
            None => self.admit_async_basis(basis)?,
        };
        let request_commit = anchor.commit;
        // Keep the native head stable through the receiver's Signal commit.
        self.runtime.with_runtime(|runtime| {
            let head = runtime
                .branch_reference_state(branch)
                .filter(|state| state.lifecycle_posture() == RelationalBranchLifecyclePosture::Live)
                .ok_or_else(|| unavailable("async basis branch is no longer live"))?;
            let current_commit = match head.observation().target() {
                FoundationalBranchTarget::Empty => None,
                FoundationalBranchTarget::Basis(target) => {
                    Some(CommitId(target.selected_commit_id()))
                }
            };
            if current_commit == request_commit {
                return accept(Current);
            }
            let current_commit = current_commit
                .ok_or_else(|| unavailable("live branch no longer selects a committed head"))?;
            let feed = runtime.publication().commit_touches();
            let current_position = feed
                .position_of(current_commit)
                .ok_or_else(|| unavailable("live head has no publication position"))?;
            let after = request_commit.and_then(|commit| feed.position_of(commit));
            let superseded = SupersededByRelationalCommit {
                request_commit,
                current_commit,
                current_position,
            };
            let Some(entities) = basis.dependency_entities() else {
                return accept(superseded);
            };
            // A discontinuous head or an unavailable live suffix cannot prove currency.
            let start = after.map_or(0, |position| position.0);
            if (request_commit.is_some() && after.is_none())
                || current_position.0 <= start
                || current_position.0 - start
                    > crate::facade::BRIDGE_LIVE_TOUCH_WINDOW_CAPACITY as u64
                || runtime
                    .history()
                    .immutable_commit_receipt(current_commit)
                    .is_none_or(|receipt| receipt.branch_id != *branch)
            {
                return accept(superseded);
            }
            let matched = feed
                .touched_commits_after(
                    execution,
                    CommitTouchWindow {
                        branch: Some(branch),
                        after,
                        through: Some(current_position),
                        maximum_commits: 0,
                        interest: CommitTouchInterest::Entities(CommitTouchEntities::Slice(
                            entities,
                        )),
                    },
                )
                .map_err(|cause| {
                    unavailable(format!("async touch selection refused: {cause:?}"))
                })?;
            accept(if !matched.work_remaining && matched.caught_up_to_latest {
                Current
            } else {
                superseded
            })
        })
    }
}

fn is_live(basis: &Basis) -> bool {
    matches!(
        basis.kind(),
        BridgeAsyncRequestTruthViewBasisKind::Authoritative
            | BridgeAsyncRequestTruthViewBasisKind::BranchHead
    )
}

fn unavailable(detail: impl Into<std::sync::Arc<str>>) -> Rejection {
    Rejection::new(Kind::RelationalBasisUnavailable, detail)
}
