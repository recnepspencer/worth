use crate::contracts::identity::data::primitives::VersionId;
use crate::validation::engine::state_view::InvariantStateView;
use crate::validation::engine::InvariantRuntimeView;
use crate::validation::engine::{InvariantObservation, InvariantObservationKind};

use super::structural_views::{StructuralAspectStateView, StructuralRelationView};
use super::traversal::{BoundedStructuralTraversal, CustomInvariantTraversalSummary};
use crate::contracts::validation::data::custom_rule::touched_scope::planned_records::{
    CustomInvariantTouchedSummary, StructuralCountView,
};
use crate::contracts::validation::data::custom_rule::touched_scope::TouchedStructuralSet;
use std::sync::Arc;

pub struct CustomInvariantExecutionContext<'runtime> {
    pub(super) managed_scope:
        std::sync::Mutex<Option<super::managed_source::ManagedSourceInvocation>>,
    execution: worth_execution::ExecutionRequest<'runtime, 'runtime>,
    performance: crate::validation::engine::metrics::InvariantMetrics<'runtime>,
    observation_kind: InvariantObservationKind,
    version_id: VersionId,
    current_version_id: VersionId,
    touched: Arc<TouchedStructuralSet>,
    aspect_states: StructuralAspectStateView<'runtime>,
    committed_aspect_states: StructuralAspectStateView<'runtime>,
    relations: StructuralRelationView<'runtime>,
    committed_relations: StructuralRelationView<'runtime>,
    counts: StructuralCountView,
    traversal: BoundedStructuralTraversal<'runtime>,
    proposal_identity:
        Option<crate::mvcc::validation::proposal_identity::RelationalMutationProposalIdentity>,
    work: super::CustomInvariantWorkMeter,
    pub(super) names: super::persistent_names::InvariantNames<'runtime>,
    admission_time: Option<worth_foundational::facade::CanonicalTimestamp>,
    commit_origin: crate::contracts::runtime::operation_control::RelationalCommitOrigin,
}

pub use crate::contracts::validation::data::non_applicability::CustomInvariantNonApplicability;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CustomInvariantProvenance {
    pub observation_kind: InvariantObservationKind,
    pub version_id: VersionId,
    pub current_version_id: VersionId,
    pub touched: CustomInvariantTouchedSummary,
    pub counts: StructuralCountView,
    pub traversal: CustomInvariantTraversalSummary,
    #[serde(skip)]
    pub proposal_identity:
        Option<crate::mvcc::validation::proposal_identity::RelationalMutationProposalIdentity>,
    pub work_units: std::num::NonZeroU64,
    /// `None` when the rule evaluated the candidate. An artifact written
    /// before this field decodes as `None`: no basis, so a not-applicable
    /// verdict stays unexplained and producer admission refuses it.
    #[serde(default)]
    pub non_applicability: Option<CustomInvariantNonApplicability>,
}

impl<'runtime> CustomInvariantExecutionContext<'runtime> {
    /// Reborrow this observation and its original request for one consumption.
    /// The higher-ranked callback cannot return borrowed Execution authority.
    pub fn consume_managed_index_source<R>(
        &self,
        prepared: &crate::validation::candidate_source::PreparedManagedIndexSourceRead,
        consume: impl for<'loan> FnOnce(
            crate::validation::candidate_source::ManagedIndexSourceRead<'loan>,
            worth_execution::ExecutionRequest<'loan, 'loan>,
        ) -> R,
    ) -> Result<R, crate::validation::candidate_source::ManagedIndexSourcePreparationDenial> {
        let source = self.read_managed_index_source(prepared)?;
        Ok(consume(source, self.execution))
    }

    pub(crate) fn new(
        runtime: &InvariantRuntimeView<'runtime>,
        execution: worth_execution::ExecutionRequest<'runtime, 'runtime>,
        observation: &'runtime InvariantObservation<'runtime>,
        version_id: VersionId,
        current_version_id: VersionId,
        prepared_scope: &super::scope_planner::PreparedCustomInvariantScope,
        retained_touched: Option<Arc<TouchedStructuralSet>>,
        work: super::CustomInvariantWorkMeter,
        access: std::sync::Arc<
            crate::contracts::validation::data::descriptor::CustomInvariantAccessContract,
        >,
    ) -> Self {
        work.try_charge(1);
        Self::from_prepared_scope(
            runtime,
            execution,
            observation,
            version_id,
            current_version_id,
            prepared_scope,
            retained_touched,
            work,
            access,
        )
    }

    fn from_prepared_scope(
        runtime: &InvariantRuntimeView<'runtime>,
        execution: worth_execution::ExecutionRequest<'runtime, 'runtime>,
        observation: &'runtime InvariantObservation<'runtime>,
        version_id: VersionId,
        current_version_id: VersionId,
        prepared_scope: &super::scope_planner::PreparedCustomInvariantScope,
        retained_touched: Option<Arc<TouchedStructuralSet>>,
        work: super::CustomInvariantWorkMeter,
        access: std::sync::Arc<
            crate::contracts::validation::data::descriptor::CustomInvariantAccessContract,
        >,
    ) -> Self {
        use crate::validation::engine::input_preparation::CandidateInputBasis;
        let inputs = runtime.shared_candidate_inputs();
        let version_id = observation.enforcement_version_id(version_id);
        let state_view = InvariantStateView::new(
            observation.custom_enforcement_partition_access(),
            observation.custom_enforcement_version_id(version_id),
        )
        .with_candidate_inputs(
            inputs.clone(),
            CandidateInputBasis::custom_enforcement(observation),
        );
        let committed_state_view = InvariantStateView::new(
            observation.custom_committed_partition_access(),
            current_version_id,
        )
        .with_candidate_inputs(inputs, CandidateInputBasis::custom_committed(observation));
        let touched = retained_touched.unwrap_or_else(|| {
            prepared_scope.retain_restricted(&state_view, &committed_state_view, &access, &work)
        });
        let aspect_states =
            StructuralAspectStateView::new(state_view.clone(), work.clone(), access.clone());
        let relations =
            StructuralRelationView::new(state_view, execution, work.clone(), access.clone())
                .with_aggregate(
                    observation.aggregate_invocation(),
                    observation.custom_uses_suspension_source(),
                )
                .with_incoming_aggregate(runtime, observation.custom_uses_suspension_source())
                .with_structural_source(runtime, observation, false);
        let committed_relations = StructuralRelationView::new(
            committed_state_view.clone(),
            execution,
            work.clone(),
            access.clone(),
        )
        .with_aggregate(observation.aggregate_invocation(), true)
        .with_incoming_aggregate(runtime, true)
        .with_structural_source(runtime, observation, true);
        let counts = StructuralCountView::from_touched_scope(&touched);
        let traversal = BoundedStructuralTraversal::new(
            runtime.performance_access(),
            relations.clone(),
            Arc::clone(&touched),
            work.clone(),
            super::traversal::neighborhood::TraversalNeighborhood::new(
                observation,
                version_id,
                current_version_id,
                prepared_scope.retained_touched(),
            ),
        );
        let proposal_identity = observation.proposal_identity().cloned();
        Self {
            execution,
            managed_scope: std::sync::Mutex::new(None),
            performance: runtime.performance_access(),
            observation_kind: observation.kind(),
            version_id,
            current_version_id,
            touched,
            aspect_states,
            committed_aspect_states: StructuralAspectStateView::new(
                committed_state_view,
                work.clone(),
                access,
            ),
            relations,
            committed_relations,
            counts,
            traversal,
            proposal_identity,
            names: super::persistent_names::InvariantNames::new(
                runtime.names(),
                execution,
                work.clone(),
            ),
            admission_time: runtime.admission_time(),
            commit_origin: runtime.commit_origin(),
            work,
        }
    }

    /// Reporting an owner-proven skip executes no rule and spends no rule units.
    pub(crate) fn not_applicable_provenance(
        runtime: &InvariantRuntimeView<'runtime>,
        execution: worth_execution::ExecutionRequest<'runtime, 'runtime>,
        observation: &'runtime InvariantObservation<'runtime>,
        version_id: VersionId,
        current_version_id: VersionId,
        prepared_scope: &super::scope_planner::PreparedCustomInvariantScope,
        retained_touched: Arc<TouchedStructuralSet>,
        work: super::CustomInvariantWorkMeter,
        access: Arc<crate::contracts::validation::data::descriptor::CustomInvariantAccessContract>,
        basis: CustomInvariantNonApplicability,
    ) -> CustomInvariantProvenance {
        let mut provenance = Self::from_prepared_scope(
            runtime,
            execution,
            observation,
            version_id,
            current_version_id,
            prepared_scope,
            Some(retained_touched),
            work,
            access,
        )
        .provenance();
        provenance.non_applicability = Some(basis);
        provenance
    }

    /// The trusted admission instant the committing caller supplied for this
    /// proposal, identical for every rule and worker; `None` when the caller
    /// supplied none. Reading it charges no work.
    pub const fn admission_time(&self) -> Option<worth_foundational::facade::CanonicalTimestamp> {
        self.admission_time
    }

    /// How the committing caller declared this proposal holds its records,
    /// identical for every rule and worker. Reading it charges no work.
    pub const fn commit_origin(
        &self,
    ) -> crate::contracts::runtime::operation_control::RelationalCommitOrigin {
        self.commit_origin
    }

    /// Checks the original request without charging work or opening a scope.
    pub fn check_live(&self) -> Result<(), super::CustomInvariantInterruption> {
        crate::contracts::validation::custom_rule::interruption::check_live(self.execution)
    }

    /// Charges encoded refusal storage to this evaluation's original meter.
    /// This remains available to serial rules with ordinary evaluation hooks.
    pub fn refusal_budget(&self) -> &dyn super::CustomInvariantLeaseBudget {
        &self.work
    }

    pub fn observation_kind(&self) -> InvariantObservationKind {
        self.observation_kind
    }

    pub(crate) fn performance_access(
        &self,
    ) -> &crate::validation::engine::metrics::InvariantMetrics<'runtime> {
        &self.performance
    }

    pub fn version_id(&self) -> VersionId {
        self.version_id
    }

    pub fn current_version_id(&self) -> VersionId {
        self.current_version_id
    }

    pub fn touched(&self) -> &TouchedStructuralSet {
        &self.touched
    }

    pub fn aspect_states(&self) -> StructuralAspectStateView<'runtime> {
        self.aspect_states.clone()
    }

    /// Read the immutable committed basis that the proposed view is checked against.
    pub fn committed_aspect_states(&self) -> StructuralAspectStateView<'runtime> {
        self.committed_aspect_states.clone()
    }

    pub fn relations(&self) -> StructuralRelationView<'runtime> {
        self.relations.clone()
    }

    /// Read relation incidence from the immutable committed before-image.
    pub fn committed_relations(&self) -> StructuralRelationView<'runtime> {
        self.committed_relations.clone()
    }

    pub fn counts(&self) -> StructuralCountView {
        self.counts
    }

    pub fn traversal(&self) -> &BoundedStructuralTraversal<'runtime> {
        &self.traversal
    }

    /// Identifies the exact candidate whose proposed and committed views are being evaluated.
    /// The branch and commit the proposal under validation would publish.
    pub fn proposal_head(
        &self,
    ) -> Option<(
        crate::contracts::history::data::coordinates::BranchId,
        crate::contracts::history::data::coordinates::CommitId,
    )> {
        self.proposal_identity.as_ref().map(|identity| {
            let branch = identity.branch_observation().branch_id().as_str();
            (
                crate::contracts::history::data::coordinates::BranchId(branch.to_owned()),
                identity.commit_id(),
            )
        })
    }

    pub fn proposal_affinity(&self) -> Option<(u64, u64)> {
        self.proposal_identity
            .as_ref()
            .map(|identity| (identity.runtime_instance_id(), identity.ordinal()))
    }

    pub fn provenance(&self) -> CustomInvariantProvenance {
        CustomInvariantProvenance {
            observation_kind: self.observation_kind,
            version_id: self.version_id,
            current_version_id: self.current_version_id,
            touched: self.touched.provenance_summary(),
            counts: self.counts,
            traversal: self.traversal.summary(),
            proposal_identity: self.proposal_identity.clone(),
            work_units: self.work.consumed(),
            non_applicability: None,
        }
    }
}
