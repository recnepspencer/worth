//! Select a named branch for principal-scoped live readings.
use super::decision::operate;
use super::BranchDenial;
use crate::application_home::environment_fork::SessionBranches;
use crate::program::InstallableProgram;
use crate::session::WorthQueryHostSession;
use worth_query_execution::facade::{
    primary_graph::ObservationPolicy, product::WorthQueryProductBranch,
};
use worth_runtime_world::facade::TagName;

mod reading;
mod signal_reading;
pub use reading::{BranchReadingDelivery, BranchReadingWatch, BranchReadingWatchDenial};
pub use signal_reading::{
    BranchSignalComparison, BranchSignalComparisonDenial, BranchSignalRoot, SignalReadingInputs,
    SignalReadingTopology, WorthQuerySignalReadingEvaluator,
};

/// A live view of one exact product branch occurrence.
pub struct BranchLiveGraph<'home, P: InstallableProgram> {
    session: WorthQueryHostSession<'home, P::Schema, P>,
    branch: WorthQueryProductBranch,
}

/// The delivery policy for a branch's installed readings.
pub struct BranchLiveObservation<'view, 'home, P: InstallableProgram> {
    graph: &'view BranchLiveGraph<'home, P>,
    policy: ObservationPolicy,
}

impl<'home, P: InstallableProgram> SessionBranches<'_, 'home, P> {
    /// Open a view on the branch under this session's branch disclosure grant.
    pub fn live_graph(
        &self,
        branch: &WorthQueryProductBranch,
    ) -> Result<BranchLiveGraph<'home, P>, BranchDenial> {
        admit_branch(self.session, *branch)?;
        Ok(BranchLiveGraph {
            session: self.session.clone(),
            branch: *branch,
        })
    }
}

impl<'home, P: InstallableProgram> BranchLiveGraph<'home, P> {
    pub fn observe(&self, policy: ObservationPolicy) -> BranchLiveObservation<'_, 'home, P> {
        BranchLiveObservation {
            graph: self,
            policy,
        }
    }
}

fn admit_branch<P: InstallableProgram>(
    session: &WorthQueryHostSession<'_, P::Schema, P>,
    branch: WorthQueryProductBranch,
) -> Result<(), BranchDenial> {
    operate(session, |operation| {
        operation.admit_reading()?;
        operation.refuse_fork_branch(branch)?;
        let target = operation.observe(branch)?;
        if TagName::of_reference(target.branch_identity().name()).is_some() {
            return Err(BranchDenial::NotFound);
        }
        Ok(())
    })
}
