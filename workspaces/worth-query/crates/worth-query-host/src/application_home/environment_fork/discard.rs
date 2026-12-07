//! Discarding a fork: fenced, settled, then released.
//!
//! A fork whose own effects still await their external owners keeps them: a
//! discard refuses, names each one and changes nothing, so no unsettled effect
//! is dropped with the branch or left for production to inherit.

use worth_execution::ExecutionAllocationPolicy;
use worth_query_execution::facade::{
    application_home_integration::{
        home_branch_observation, home_branch_unsettled_effects, lock_branch_obligation_fence,
        with_home_fork_commit_fence,
    },
    product::WorthQueryApplicationProductBranchCloseDenial,
};
use worth_runtime_world::facade::LeaseState;

use super::maintenance::ForkSettlement;
use super::{AuthContext, Fork, ForkDenial};
use crate::program::InstallableProgram;

impl<P: InstallableProgram, Posture, Promotion> Fork<P, Posture, Promotion> {
    /// Release the fork, or return it with the refusal. A fork another reader
    /// or a child still holds is fenced now and released when they end.
    ///
    /// While an effect the fork committed awaits its external owner's answer
    /// the fork stays, refused with `UnsettledBranchEffects`.
    pub fn discard(self, auth: &AuthContext<P::Schema>) -> Result<(), (Self, ForkDenial)> {
        match self.release(auth) {
            Ok(()) => Ok(()),
            Err(denial) => Err((self, denial)),
        }
    }

    fn release(&self, auth: &AuthContext<P::Schema>) -> Result<(), ForkDenial> {
        self.custody.require_forker(auth.principal())?;
        let pin = self.custody.entry.pin.ok_or(ForkDenial::ForkExpired)?;
        let graph = self.graph();
        graph.with_funded_application_completion(
            auth.scope(),
            ExecutionAllocationPolicy::SystemAllocation,
            |phase| {
                let execution = phase.checked_execution_request_for(graph.product_runtime())?;
                let settlement =
                    ForkSettlement::enter(&self.custody.environments, graph, &phase, &execution);
                let expired = with_home_fork_commit_fence(graph, self.custody.branch, || {
                    let observed = home_branch_observation(graph, self.custody.branch)
                        .map_err(ForkDenial::BranchObservation)?;
                    let custody = lock_branch_obligation_fence(graph, &observed, &execution)
                        .map_err(|_| {
                            ForkDenial::BranchClose(
                                WorthQueryApplicationProductBranchCloseDenial::ObligationUnsettled,
                            )
                        })?;
                    let unsettled = home_branch_unsettled_effects(graph, &observed);
                    if !unsettled.is_empty() {
                        return Err(ForkDenial::UnsettledBranchEffects(unsettled));
                    }
                    drop(observed);
                    let expired = self.custody.retention.expire(pin)?;
                    if expired == LeaseState::Expired {
                        self.custody
                            .environments
                            .catalog()
                            .begin_retirement(&execution, self.custody.id())?;
                        custody.record_retirement();
                    }
                    Ok(expired)
                })?;
                if expired == LeaseState::Expired {
                    settlement.retire(self.custody.id())?;
                }
                Ok(())
            },
        )?
    }
}
