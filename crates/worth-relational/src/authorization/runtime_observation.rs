//! Admit the selected snapshot and bind its authorization evaluation operands.
use crate::runtime::RelationalRuntime;
use worth_relational_branch::internal_port::snapshots::data::SnapshotHandleFieldsPort as _;
use worth_relational_mutation::internal_port::authorization::evidence::RelationalAuthorizationObservationEvidenceOwnerPort as _;

use super::admission::{self, ObservationResult};
use super::observation_identity::mint_observation_identity;
use super::request_admission::with_request_admission;
use super::{
    RelationalAuthorizationBudgetedObservationStop as Stop,
    RelationalAuthorizationObservationAdmission, RelationalAuthorizationObservationDenial,
    RelationalAuthorizationObservationEvidence, RelationalAuthorizationObservationPlan,
    RelationalAuthorizationSubjectReach, RelationalAuthorizationSubjectReachPlan,
};

use super::evaluation::RelationalAuthorizationEvaluation;
use crate::capabilities::AspectPlanSource;

impl RelationalRuntime {
    pub fn observe_authorization_budgeted<A: RelationalAuthorizationObservationAdmission>(
        &self,
        plan: RelationalAuthorizationObservationPlan,
        admission: &mut A,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<RelationalAuthorizationObservationEvidence, Stop<A::Stop>> {
        execution.check_live().map_err(|stop| {
            Stop::Native(RelationalAuthorizationObservationDenial::Execution(
                stop.into(),
            ))
        })?;
        let evaluation = self.evaluate_authorization_admitted(&plan, admission, execution)?;
        admission::prepare(admission, 1, 0)?;
        let identity = mint_observation_identity(&plan).ok_or(Stop::Native(
            RelationalAuthorizationObservationDenial::ObservationIdentityExhausted,
        ))?;
        Ok(RelationalAuthorizationObservationEvidence::mint(
            plan,
            identity,
            evaluation.paths,
            evaluation.counters,
        ))
    }

    pub fn observe_authorization(
        &self,
        plan: RelationalAuthorizationObservationPlan,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<RelationalAuthorizationObservationEvidence, RelationalAuthorizationObservationDenial>
    {
        with_request_admission(execution, |admission| {
            self.observe_authorization_budgeted(plan, admission, execution)
        })
    }

    pub fn observe_subject_reach_budgeted<A: RelationalAuthorizationObservationAdmission>(
        &self,
        plan: RelationalAuthorizationSubjectReachPlan,
        admission: &mut A,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<RelationalAuthorizationSubjectReach, Stop<A::Stop>> {
        execution.check_live().map_err(|stop| {
            Stop::Native(RelationalAuthorizationObservationDenial::Execution(
                stop.into(),
            ))
        })?;
        admission::prepare(admission, 1, 0)?;
        if (*plan.snapshot().owner_runtime_instance_id()) != self.runtime_instance_id() {
            return Err(Stop::Native(
                RelationalAuthorizationObservationDenial::ForeignRuntime {
                    expected_runtime_instance_id: self.runtime_instance_id(),
                    actual_runtime_instance_id: (*plan.snapshot().owner_runtime_instance_id()),
                },
            ));
        }
        let view = self
            .read_truth()
            .project_snapshot(plan.snapshot())
            .ok_or(Stop::Native(
                RelationalAuthorizationObservationDenial::SnapshotUnavailable,
            ))?;
        let closures = self.closures_for(
            plan.snapshot(),
            super::reachability_selection::reach_plan_indexes(&plan),
            execution,
        )?;
        let reach = super::reachability::evaluate_subject_reach(
            execution,
            self.aspect_plan_catalog(),
            &closures,
            &view,
            &plan,
            admission,
        )?;
        record_reachability_work(execution, reach.counters());
        Ok(reach)
    }

    pub fn observe_subject_reach(
        &self,
        plan: RelationalAuthorizationSubjectReachPlan,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<RelationalAuthorizationSubjectReach, RelationalAuthorizationObservationDenial> {
        with_request_admission(execution, |admission| {
            self.observe_subject_reach_budgeted(plan, admission, execution)
        })
    }

    pub(super) fn evaluate_authorization_admitted<
        A: RelationalAuthorizationObservationAdmission,
    >(
        &self,
        plan: &RelationalAuthorizationObservationPlan,
        admission: &mut A,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> ObservationResult<RelationalAuthorizationEvaluation, A> {
        admission::prepare(admission, 1, 0)?;
        if (*plan.snapshot().owner_runtime_instance_id()) != self.runtime_instance_id() {
            return Err(Stop::Native(
                RelationalAuthorizationObservationDenial::ForeignRuntime {
                    expected_runtime_instance_id: self.runtime_instance_id(),
                    actual_runtime_instance_id: (*plan.snapshot().owner_runtime_instance_id()),
                },
            ));
        }
        let view = self
            .read_truth()
            .project_snapshot(plan.snapshot())
            .ok_or(Stop::Native(
                RelationalAuthorizationObservationDenial::SnapshotUnavailable,
            ))?;
        let closures = self.closures_for(
            plan.snapshot(),
            super::reachability_selection::plan_indexes(plan),
            execution,
        )?;
        let evaluation = super::evaluation::evaluate(
            execution,
            self.aspect_plan_catalog(),
            &closures,
            &view,
            plan,
            admission,
        )?;
        record_authorization_work(execution, &evaluation);
        Ok(evaluation)
    }

    /// The closures a read names, selected at its snapshot. A selection the
    /// request cannot pay for stops the read like any other request stop.
    fn closures_for<S>(
        &self,
        snapshot: &crate::snapshots::data::SnapshotHandle,
        indexes: impl IntoIterator<Item = crate::indexes::data::DerivedIndexId>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<super::RelationalAuthorizationReachabilityIndexes, Stop<S>> {
        use crate::facade::runtime::RelationalPinnedReadAdmissionDenial as Pin;
        self.select_reachability_closures(snapshot, indexes, execution)
            .map_err(|denial| match denial {
                Pin::SnapshotUnavailable | Pin::IndexNotInstalled(_) => {
                    Stop::Native(RelationalAuthorizationObservationDenial::SnapshotUnavailable)
                }
                Pin::Request(cause) => {
                    Stop::Native(RelationalAuthorizationObservationDenial::Execution(cause))
                }
            })
    }
}

/// The work-ledger identity every Relational authorization evaluation files under.
pub(super) const AUTHORIZATION_WORK_IDENTITY: &str = "relational-authorization";

/// File one evaluation's graph work on the host call's ledger, if it keeps one.
fn record_authorization_work(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    evaluation: &RelationalAuthorizationEvaluation,
) {
    use worth_execution::WorkLedgerEvent as Event;
    execution.record_work_many(
        Event::AuthorizationPathEvaluated,
        AUTHORIZATION_WORK_IDENTITY,
        evaluation.counters.paths_evaluated as u64,
    );
    execution.record_work_many(
        Event::AuthorizationEdgeInspected,
        AUTHORIZATION_WORK_IDENTITY,
        evaluation.counters.adjacency_edges_inspected as u64,
    );
    record_reachability_work(execution, evaluation.counters);
}

/// File the maintained-closure entries one read looked up, and the steps
/// that fell back from an over-budget closure.
fn record_reachability_work(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    counters: super::RelationalAuthorizationObservationCounters,
) {
    execution.record_work_many(
        worth_execution::WorkLedgerEvent::AuthorizationIndexEntryRead,
        AUTHORIZATION_WORK_IDENTITY,
        (counters.reachability_entries_read + counters.reachability_pairs_probed) as u64,
    );
    execution.record_work_many(
        worth_execution::WorkLedgerEvent::AuthorizationIndexFallback,
        AUTHORIZATION_WORK_IDENTITY,
        counters.reachability_fallbacks as u64,
    );
}
