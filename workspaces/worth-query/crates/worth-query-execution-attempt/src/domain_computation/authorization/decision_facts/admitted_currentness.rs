//! Retain the mutable conventional decisions after selected-root access is sealed.

use worth_relational::facade::mvcc::CompanionPreflightStop;
use worth_runtime_bridge::facade::BridgeAuthorizationRuntime;

use super::WorthQueryRetainedAuthorizationDecisionFacts;
use crate::domain_computation::primary_graph::authenticated_principal::GlobalPrincipalCurrentness;

pub enum AuthorizationCurrentnessStop {
    Admission(CompanionPreflightStop),
    Execution(worth_relational::facade::transactions::RelationalExecutionDenialCause),
}
impl From<CompanionPreflightStop> for AuthorizationCurrentnessStop {
    fn from(stop: CompanionPreflightStop) -> Self {
        Self::Admission(stop)
    }
}

impl WorthQueryRetainedAuthorizationDecisionFacts {
    pub fn principal_sequence(&self) -> Option<worth_runtime_world::facade::SubstrateSeq> {
        super::principal(self).principal_sequence()
    }

    pub fn global_principal(&self) -> Option<&GlobalPrincipalCurrentness> {
        super::principal(self).global_currentness()
    }

    pub fn source_query_principal_facts(
        &self,
        admit: impl FnOnce(usize) -> Result<(), CompanionPreflightStop>,
    ) -> Result<
        Vec<crate::domain_computation::primary_graph::WorthQueryApplicationObservedFact>,
        CompanionPreflightStop,
    > {
        super::principal(self).source_query_facts(admit)
    }

    /// The selected-access proof separately authenticates the principal on
    /// this issued root. This owner rechecks every mutable conventional
    /// authorization decision; capability facts require their own admitted
    /// recursive owner and cannot yield Current here.
    pub fn conventional_decisions_current_admitted(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &worth_relational::facade::runtime::RelationalRuntime,
        snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
        bridge: &BridgeAuthorizationRuntime,
    ) -> Result<bool, AuthorizationCurrentnessStop> {
        match self {
            Self::Principal(_) => Ok(true),
            Self::Abilities { decisions, .. } => {
                for decision in decisions {
                    if !decision.remains_conventional_current_admitted(
                        execution, runtime, snapshot, bridge,
                    )? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            Self::Capability(_) => Ok(false),
        }
    }
}
