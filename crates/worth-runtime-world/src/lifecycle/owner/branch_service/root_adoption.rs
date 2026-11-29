//! World selects one actual product reference as the serving root.
use super::*;
use crate::durability::{
    WorldArtifactInput, WorldDurableArtifact, WorldDurablePublicationStop,
    WorldDurableSettlementStop, WorldHeadInput,
};
use crate::lifecycle::ports::RuntimeWorldObservationService as _;
use crate::lifecycle::ProductRootAdoptionDenial as Denial;
use std::sync::atomic::{AtomicBool, Ordering};
use worth_execution::ExecutionRequest;

impl<D, I, E, Ctx, T> RuntimeWorldOwnerRoot<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    pub(super) fn adopt_product_root(
        &self,
        request: &ExecutionRequest<'_, '_>,
        expected: &ProductBranchObservation,
        candidate: &ProductBranchObservation,
    ) -> Result<(), Denial> {
        let branches = &self.state.branches;
        if branches.root_recovery_required.load(Ordering::Acquire) {
            return Err(Denial::RecoveryRequired);
        }
        let _operation = self
            .reserve_creation_operation()
            .map_err(|()| Denial::OwnerUnavailable)?;
        let _movement = branches
            .root_movement
            .try_lock()
            .map_err(|cause| match cause {
                std::sync::TryLockError::Poisoned(_) => Denial::RecoveryRequired,
                std::sync::TryLockError::WouldBlock => Denial::Busy,
            })?;
        if branches.root_recovery_required.load(Ordering::Acquire) {
            return Err(Denial::RecoveryRequired);
        }
        if branches.root_occurrence() != Some(expected.lifecycle_incarnation()) {
            return Err(Denial::RootReplaced);
        }
        let source = self
            .admit_product_branch_currentness(expected)
            .map_err(Denial::Branch)?;
        let target = self
            .admit_product_branch_currentness(candidate)
            .map_err(Denial::Branch)?;
        if !branches.is_fork_of(candidate, expected) {
            return Err(Denial::CandidateSourceMismatch);
        }
        let durable = self
            .state
            .durable
            .as_ref()
            .map(|binding| {
                WorldDurableArtifact::from_input(
                    WorldArtifactInput::RootAdopted {
                        expected: WorldHeadInput::from_observation(expected)?,
                        selected: WorldHeadInput::from_observation(candidate)?,
                        publishing_incarnation: binding.binding().incarnation(),
                    },
                    request,
                )
                .map(|subject| (binding, subject))
            })
            .transpose()
            .map_err(Denial::Durable)?;
        source
            .while_both_current(target, (), |(), _, _| {
                request.check_live().map_err(Denial::Stopped)?;
                if let Some((binding, subject)) = durable {
                    let mut publication =
                        RootPublicationFence::new(&branches.root_recovery_required);
                    match binding.publish_until_settled(&subject, request, None) {
                        Ok(_) => {
                            branches.install_root(candidate.lifecycle_incarnation(), true);
                            publication.resolve();
                            return Ok(());
                        }
                        Err(WorldDurableSettlementStop::Publication(
                            WorldDurablePublicationStop::Refused(cause),
                        )) => {
                            publication.resolve();
                            return Err(Denial::Durable(cause.into_cause()));
                        }
                        Err(WorldDurableSettlementStop::Publication(
                            WorldDurablePublicationStop::Busy
                            | WorldDurablePublicationStop::BlockedByPriorBarrier { .. },
                        )) => {
                            publication.resolve();
                            return Err(Denial::Busy);
                        }
                        Err(_) => return Err(Denial::RecoveryRequired),
                    }
                }
                branches.install_root(candidate.lifecycle_incarnation(), true);
                Ok(())
            })
            .map_err(|_| Denial::HeadMoved)?
    }
}

/// Once submission is possible an unwind is indistinguishable from an
/// unresolved journal append. Only a known fate permits serving to resume.
struct RootPublicationFence<'a>(&'a AtomicBool, bool);
impl<'a> RootPublicationFence<'a> {
    fn new(fence: &'a AtomicBool) -> Self {
        Self(fence, false)
    }

    fn resolve(&mut self) {
        self.1 = true;
    }
}

impl Drop for RootPublicationFence<'_> {
    fn drop(&mut self) {
        if !self.1 {
            self.0.store(true, Ordering::Release);
        }
    }
}
