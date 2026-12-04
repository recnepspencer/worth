//! Admit the selected snapshot and bind its authorization evaluation operands.
use crate::runtime::RelationalRuntime;
use worth_relational_branch::internal_port::snapshots::data::SnapshotHandleFieldsPort as _;
use worth_relational_mutation::internal_port::authorization::evidence::RelationalAuthorizationObservationEvidenceOwnerPort as _;

use super::admission::{self, ObservationResult};
use super::request_admission::with_request_admission;
use super::observation_identity::mint_observation_identity;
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
        super::reachability::evaluate_subject_reach(
            execution,
            self.aspect_plan_catalog(),
            &view,
            &plan,
            admission,
        )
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
        super::evaluation::evaluate(
            execution,
            self.aspect_plan_catalog(),
            &view,
            plan,
            admission,
        )
    }
}
