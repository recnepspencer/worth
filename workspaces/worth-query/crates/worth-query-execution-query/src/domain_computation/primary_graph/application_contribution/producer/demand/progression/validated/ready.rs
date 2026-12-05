use super::*;

use crate::domain_computation::primary_graph::application_output_demand::WorthQueryOutputDemandSettlement as Settlement;
use crate::domain_computation::primary_graph::OutputDemandSettlementReusedExt;
use crate::domain_computation::primary_graph::OutputDemandSettlementRuntimeExt;
use worth_query_execution_lineage::facade::ports::CommittedProductPublicationInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;

/// What a Ready row proves on the branch as it stands.
#[derive(Clone, Copy)]
enum ReadyUnavailable {
    Superseded,
    WorkExhausted,
}

enum ReadyVerdict {
    Settled(std::sync::Arc<Settlement>),
    /// A superseded output, or an exhausted source-currentness allowance,
    /// leaves no current proof. Movable demands refresh into fresh execution;
    /// exact-publication recovery refuses that refresh.
    Unavailable(ReadyUnavailable),
}

/// Selected waves supply their own currentness proof; ordinary Ready uses a branch.
pub enum ReadyCertification {
    SelectedWave,
    OnBranch(crate::basis::WorthQueryProductBranch),
}

fn ready_unavailable(denial: &WorthQueryOutputDemandDenial) -> Option<ReadyUnavailable> {
    match denial.kind() {
        WorthQueryOutputDemandDenialKind::Superseded => {
            own_effect_observation::record(Stage::ReadySuperseded);
            Some(ReadyUnavailable::Superseded)
        }
        WorthQueryOutputDemandDenialKind::WorkBudgetExceeded => {
            own_effect_observation::record(Stage::ReadyWorkExhausted);
            Some(ReadyUnavailable::WorkExhausted)
        }
        _ => None,
    }
}

mod coordination;
