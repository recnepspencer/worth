use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::ApplicationOutputLineageInternalPort as _;
use worth_query_execution_lineage::facade::ports::ObservedSourceInternalPort as _;

use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;
use worth_query_execution_runtime::facade::ports::RelationalSourceOwnerInternalPort as _;
mod verification_denial;

mod fact_denial;
mod source_basis;

use super::denial;

use super::WorthQueryOutputDemandDenial;
use super::WorthQueryOutputDemandDenialKind;

fn missing_verified_root() -> WorthQueryOutputDemandDenial {
    denial(
        WorthQueryOutputDemandDenialKind::RetainedBasisUnavailable,
        "checkpoint readmission publication",
    )
}

/// A restored output whose facts and output were compared in full at
/// `verified_at`, the head of its branch (absent when no marks may be
/// recorded from the comparison).
pub struct ReadmittedOutput {
    pub computation_source: crate::domain_computation::primary_graph::output_lineage::ComputationSourceEvidence,
    pub restored: crate::domain_computation::primary_graph::application_output_demand::WorthQueryRestoredAcceptedOutput,
    pub settlement: std::sync::Arc<
        crate::domain_computation::primary_graph::output_lineage::RecordedSettlementIdentity,
    >,
    pub verified_at: Option<worth_relational::facade::runtime::PositionedRelationalSnapshot>,
}

fn restoration_resource_denial(
    stop: worth_relational::facade::mvcc::CompanionPreflightStop,
) -> WorthQueryOutputDemandDenial {
    crate::domain_computation::primary_graph::output_reuse::retained_fact_denial(
        crate::domain_computation::primary_graph::output_reuse::preflight_stop(stop),
        "selected demand projection unavailable",
    )
}

mod coordination;
