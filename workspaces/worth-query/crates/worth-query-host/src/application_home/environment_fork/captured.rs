//! The effects a sandbox kept, and the ones it inherited.

use worth_query_execution::facade::application_home_integration::{
    home_branch_observation, home_branch_outbound_effects, WorthQueryBranchOutboundEffect,
};

use super::typestate::Sandboxed;
use super::{Fork, ForkDenial};
use crate::program::{InstallableProgram, Session};

/// Read from the sandbox's own committed outbox, so it survives reopening and
/// holds exactly what its commits declared.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CapturedOutbound {
    captured: Vec<WorthQueryBranchOutboundEffect>,
    quarantined: Vec<WorthQueryBranchOutboundEffect>,
}

impl CapturedOutbound {
    /// The effects this fork's commits declared, in commit order.
    pub fn effects(&self) -> &[WorthQueryBranchOutboundEffect] {
        &self.captured
    }

    /// The effects committed before the fork existed. They belong to the
    /// environment that committed them and nothing in the fork sends them.
    pub fn quarantined(&self) -> &[WorthQueryBranchOutboundEffect] {
        &self.quarantined
    }
}

impl<P: InstallableProgram, Promotion> Fork<P, Sandboxed, Promotion> {
    /// What this sandbox kept. Only the forker reads the payloads.
    pub fn captured_outbound(
        &self,
        session: &Session<'_, P>,
    ) -> Result<CapturedOutbound, ForkDenial> {
        if session.branch() != self.custody.branch {
            return Err(ForkDenial::ForeignSession);
        }
        self.custody.require_forker(&session.call_principal())?;
        let scope = session.fresh_scope();
        let graph = self.graph();
        session.with_funded_advancement(&scope, |phase| {
            let execution = phase.checked_execution_request_for(graph.product_runtime())?;
            let observation = home_branch_observation(graph, self.custody.branch)
                .map_err(ForkDenial::BranchObservation)?;
            let effects = home_branch_outbound_effects(graph, &execution, &observation)
                .map_err(ForkDenial::Outbound)?;
            let own = observation
                .basis()
                .relational_basis()
                .identity()
                .branch_id()
                .clone();
            let (captured, quarantined) = effects
                .into_iter()
                .partition(|effect| *effect.committed_on() == own);
            Ok(CapturedOutbound {
                captured,
                quarantined,
            })
        })?
    }
}
