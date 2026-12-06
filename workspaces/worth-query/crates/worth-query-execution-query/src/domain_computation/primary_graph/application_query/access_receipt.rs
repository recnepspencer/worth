use super::WorthQueryApplicationBasisIdentity;
use crate::domain_computation::primary_graph::read_observation::WorthQueryInvariantProjectionWork;
use worth_foundational_identities::facade::CanonicalDigestId;
use worth_query_admission::facade::application_query::WorthQueryApplicationQueryLane;
use worth_query_execution_contracts::facade::WorthQueryApplicationQueryOmissionPosture;
use worth_query_installation::facade::{
    WorthQueryCanonicalWorkPhases, WorthQueryInstalledApplicationQueryIdentity,
};
use worth_relational::facade::identity::VersionId;
use worth_relational::facade::indexes::DerivedIndexGenerationId;

use super::read_execution::NonLiveKernelReceiptEvidence;

use super::{
    disclosure::WorthQueryApplicationDisclosureReceipt,
    WorthQueryApplicationAuthorizationWorkEvidence,
};
use worth_query_execution_contracts::facade::{
    WorthQueryApplicationQueryBasisPosture, WorthQueryApplicationQueryConsistency,
    WorthQueryApplicationQueryFreshness,
};

mod root_path;
mod source_terminal;
mod work_evidence;
pub use root_path::RootPathReadEvidence;
pub use root_path::WorthQueryApplicationQueryRootPathStepRead;

pub use work_evidence::WorthQueryApplicationQueryWorkEvidence;

/// Record of how one application query read was served: which query and
/// parameters, on which basis, under which consistency and freshness, what it
/// disclosed, and how much work it did.
///
/// Every query result, continuation page, and live update carries one through
/// `receipt()`. It is descriptive evidence for audit and budgeting, not
/// authority to read again.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryApplicationQueryAccessReceipt {
    row_disclosed: bool,
    query_identity: WorthQueryInstalledApplicationQueryIdentity,
    parameter_binding_identity: CanonicalDigestId,
    graph_authority_identity: std::sync::Arc<str>,
    provider_identity: std::sync::Arc<str>,
    basis_identity: WorthQueryApplicationBasisIdentity,
    basis_version: VersionId,
    basis_posture: WorthQueryApplicationQueryBasisPosture,
    lane: WorthQueryApplicationQueryLane,
    consistency: WorthQueryApplicationQueryConsistency,
    freshness: WorthQueryApplicationQueryFreshness,
    predicate_index_generation: Option<DerivedIndexGenerationId>,
    target_identity_index_generation: Option<DerivedIndexGenerationId>,
    ordered_index_generation: Option<DerivedIndexGenerationId>,
    read_completion: crate::domain_computation::provider_session::WorthQueryGraphReadCompletion,
    canonical_work: WorthQueryCanonicalWorkPhases,
    authorization_work: WorthQueryApplicationAuthorizationWorkEvidence,
    examined_candidate_count: usize,
    projected_record_count: usize,
    projected_field_count: usize,
    reads: WorthQueryInvariantProjectionWork,
    root_path_steps: Option<std::sync::Arc<RootPathReadEvidence>>,
    ordering_comparison_count: usize,
    per_result_neighbor_lookup_count: usize,
    fallback_count: usize,
    result_count: usize,
    truncation_count: usize,
    work: WorthQueryApplicationQueryWorkEvidence,
    omission_posture: WorthQueryApplicationQueryOmissionPosture,
    disclosure: WorthQueryApplicationDisclosureReceipt,

    basis_released: bool,
}

pub struct WorthQueryApplicationQueryAccessReceiptParts {
    pub query_identity: WorthQueryInstalledApplicationQueryIdentity,
    pub parameter_binding_identity: CanonicalDigestId,
    pub graph_authority_identity: std::sync::Arc<str>,
    pub provider_identity: std::sync::Arc<str>,
    pub basis_identity: WorthQueryApplicationBasisIdentity,
    pub basis_version: VersionId,
    pub basis_posture: WorthQueryApplicationQueryBasisPosture,
    pub lane: WorthQueryApplicationQueryLane,
    pub consistency: WorthQueryApplicationQueryConsistency,
    pub freshness: WorthQueryApplicationQueryFreshness,
    pub predicate_index_generation: Option<DerivedIndexGenerationId>,
    pub target_identity_index_generation: Option<DerivedIndexGenerationId>,
    pub ordered_index_generation: Option<DerivedIndexGenerationId>,
    pub read_completion: crate::domain_computation::provider_session::WorthQueryGraphReadCompletion,
    pub canonical_work: WorthQueryCanonicalWorkPhases,
    pub authorization_work: WorthQueryApplicationAuthorizationWorkEvidence,
    pub examined_candidate_count: usize,
    pub predicate_work_units: usize,
    pub projected_record_count: usize,
    pub projected_field_count: usize,
    pub reads: WorthQueryInvariantProjectionWork,
    pub root_path_steps: Option<std::sync::Arc<RootPathReadEvidence>>,
    pub ordering_comparison_count: usize,
    pub ordered_index_entry_count: usize,
    pub per_result_neighbor_lookup_count: usize,
    pub fallback_count: usize,
    pub result_count: usize,
    pub truncation_count: usize,
    pub total_work_units: usize,

    pub basis_released: bool,
    pub disclosure: WorthQueryApplicationDisclosureReceipt,
}

pub struct WorthQueryApplicationQueryReceiptIdentity {
    pub query_identity: WorthQueryInstalledApplicationQueryIdentity,
    pub parameter_binding_identity: CanonicalDigestId,
    pub graph_authority_identity: std::sync::Arc<str>,
    pub provider_identity: std::sync::Arc<str>,
}

pub struct WorthQueryApplicationQueryReceiptBasis {
    pub identity: WorthQueryApplicationBasisIdentity,
    pub version: VersionId,
    pub posture: WorthQueryApplicationQueryBasisPosture,
    pub lane: WorthQueryApplicationQueryLane,
    pub consistency: WorthQueryApplicationQueryConsistency,
    pub freshness: WorthQueryApplicationQueryFreshness,
    pub released: bool,
}

impl WorthQueryApplicationQueryAccessReceipt {
    pub(crate) fn with_row_disclosure(mut self, row_disclosed: bool) -> Self {
        self.row_disclosed = row_disclosed;
        self
    }

    pub const fn is_row_disclosed(&self) -> bool {
        self.row_disclosed
    }

    pub(crate) fn from_non_live_kernel(
        identity: WorthQueryApplicationQueryReceiptIdentity,
        basis: WorthQueryApplicationQueryReceiptBasis,
        read_completion: crate::domain_computation::provider_session::WorthQueryGraphReadCompletion,
        canonical_work: WorthQueryCanonicalWorkPhases,
        authorization_work: WorthQueryApplicationAuthorizationWorkEvidence,
        disclosure: WorthQueryApplicationDisclosureReceipt,
        kernel: NonLiveKernelReceiptEvidence,
    ) -> Self {
        let raw = kernel.read;
        Self::new(WorthQueryApplicationQueryAccessReceiptParts {
            query_identity: identity.query_identity,
            parameter_binding_identity: identity.parameter_binding_identity,
            graph_authority_identity: identity.graph_authority_identity,
            provider_identity: identity.provider_identity,
            basis_identity: basis.identity,
            basis_version: basis.version,
            basis_posture: basis.posture,
            lane: basis.lane,
            consistency: basis.consistency,
            freshness: basis.freshness,
            predicate_index_generation: raw.predicate_index_generation,
            target_identity_index_generation: raw.target_identity_index_generation,
            ordered_index_generation: raw.ordered_index_generation,
            read_completion,
            canonical_work,
            authorization_work,
            examined_candidate_count: raw.examined_candidates,
            predicate_work_units: raw.predicate_work_units,
            projected_record_count: raw.projected_records,
            projected_field_count: raw.projected_fields,
            reads: raw.reads,
            root_path_steps: raw.root_path_steps,
            ordering_comparison_count: raw.ordering_comparisons,
            ordered_index_entry_count: raw.ordered_index_entries_examined,
            per_result_neighbor_lookup_count: 0,
            fallback_count: 0,
            result_count: kernel.result_count,
            truncation_count: kernel.truncation_count,
            total_work_units: raw.actual_work,

            basis_released: basis.released,
            disclosure,
        })
    }

    pub const fn query_identity(&self) -> &WorthQueryInstalledApplicationQueryIdentity {
        &self.query_identity
    }

    pub const fn parameter_binding_identity(&self) -> &CanonicalDigestId {
        &self.parameter_binding_identity
    }

    pub fn graph_authority_identity(&self) -> &str {
        &self.graph_authority_identity
    }

    pub fn provider_identity(&self) -> &str {
        &self.provider_identity
    }

    pub const fn basis_identity(&self) -> &WorthQueryApplicationBasisIdentity {
        &self.basis_identity
    }

    pub const fn basis_version(&self) -> VersionId {
        self.basis_version
    }

    pub const fn basis_posture(&self) -> WorthQueryApplicationQueryBasisPosture {
        self.basis_posture
    }

    pub const fn lane(&self) -> WorthQueryApplicationQueryLane {
        self.lane
    }

    pub const fn consistency(&self) -> WorthQueryApplicationQueryConsistency {
        self.consistency
    }

    pub const fn freshness(&self) -> WorthQueryApplicationQueryFreshness {
        self.freshness
    }

    pub const fn predicate_index_generation(&self) -> Option<DerivedIndexGenerationId> {
        self.predicate_index_generation
    }

    pub const fn ordered_index_generation(&self) -> Option<DerivedIndexGenerationId> {
        self.ordered_index_generation
    }

    pub const fn target_identity_index_generation(&self) -> Option<DerivedIndexGenerationId> {
        self.target_identity_index_generation
    }

    pub const fn graph_read_plan(
        &self,
    ) -> &worth_query_admission::facade::graph_read_access::WorthQueryGraphReadPlanReview {
        self.read_completion.review()
    }

    pub const fn read_completion(
        &self,
    ) -> &crate::domain_computation::provider_session::WorthQueryGraphReadCompletion {
        &self.read_completion
    }

    pub const fn canonical_work(&self) -> WorthQueryCanonicalWorkPhases {
        self.canonical_work
    }

    pub const fn authorization_work(&self) -> WorthQueryApplicationAuthorizationWorkEvidence {
        self.authorization_work
    }

    /// Global registry revision used to admit the reader.
    pub const fn principal_sequence(&self) -> Option<worth_runtime_world::facade::SubstrateSeq> {
        self.authorization_work.principal_sequence()
    }

    pub const fn examined_candidate_count(&self) -> usize {
        self.examined_candidate_count
    }

    pub const fn projected_record_count(&self) -> usize {
        self.projected_record_count
    }

    pub const fn projected_field_count(&self) -> usize {
        self.projected_field_count
    }

    /// Actual reads by this query execution, excluding its authorization reads.
    /// Counts are observations and never establish access or a work allowance.
    pub const fn reads(&self) -> WorthQueryInvariantProjectionWork {
        self.reads
    }

    pub fn root_path_steps(&self) -> &[WorthQueryApplicationQueryRootPathStepRead] {
        self.root_path_steps
            .as_deref()
            .map_or(&[], RootPathReadEvidence::values)
    }

    pub const fn ordering_comparison_count(&self) -> usize {
        self.ordering_comparison_count
    }

    pub const fn per_result_neighbor_lookup_count(&self) -> usize {
        self.per_result_neighbor_lookup_count
    }

    pub const fn fallback_count(&self) -> usize {
        self.fallback_count
    }

    pub const fn result_count(&self) -> usize {
        self.result_count
    }

    pub const fn truncation_count(&self) -> usize {
        self.truncation_count
    }

    pub const fn work(&self) -> WorthQueryApplicationQueryWorkEvidence {
        self.work
    }

    pub const fn total_work_units(&self) -> usize {
        self.work
            .total_work_units()
            .saturating_add(self.authorization_work.observation_work_units())
    }

    pub const fn omission_posture(&self) -> WorthQueryApplicationQueryOmissionPosture {
        self.omission_posture
    }

    pub const fn disclosure(&self) -> &WorthQueryApplicationDisclosureReceipt {
        &self.disclosure
    }

    pub const fn basis_released(&self) -> bool {
        self.basis_released
    }

    pub(crate) fn new(parts: WorthQueryApplicationQueryAccessReceiptParts) -> Self {
        Self {
            row_disclosed: false,
            query_identity: parts.query_identity,
            parameter_binding_identity: parts.parameter_binding_identity,
            graph_authority_identity: parts.graph_authority_identity,
            provider_identity: parts.provider_identity,
            basis_identity: parts.basis_identity,
            basis_version: parts.basis_version,
            basis_posture: parts.basis_posture,
            lane: parts.lane,
            consistency: parts.consistency,
            freshness: parts.freshness,
            predicate_index_generation: parts.predicate_index_generation,
            target_identity_index_generation: parts.target_identity_index_generation,
            ordered_index_generation: parts.ordered_index_generation,
            read_completion: parts.read_completion,
            canonical_work: parts.canonical_work,
            authorization_work: parts.authorization_work,
            examined_candidate_count: parts.examined_candidate_count,
            projected_record_count: parts.projected_record_count,
            projected_field_count: parts.projected_field_count,
            reads: parts.reads,
            root_path_steps: parts.root_path_steps,
            ordering_comparison_count: parts.ordering_comparison_count,
            per_result_neighbor_lookup_count: parts.per_result_neighbor_lookup_count,
            fallback_count: parts.fallback_count,
            result_count: parts.result_count,
            truncation_count: parts.truncation_count,
            work: WorthQueryApplicationQueryWorkEvidence::new(
                parts.predicate_work_units,
                parts
                    .reads
                    .adjacency_lists_read()
                    .saturating_add(parts.reads.adjacency_edges_inspected()),
                parts.ordering_comparison_count,
                parts.ordered_index_entry_count,
                parts
                    .projected_record_count
                    .saturating_add(parts.projected_field_count),
                parts.total_work_units,
            ),
            omission_posture: if !parts.disclosure.has_omissions() {
                WorthQueryApplicationQueryOmissionPosture::NoOmission
            } else {
                WorthQueryApplicationQueryOmissionPosture::GovernedOmission
            },
            disclosure: parts.disclosure,
            basis_released: parts.basis_released,
        }
    }
}
