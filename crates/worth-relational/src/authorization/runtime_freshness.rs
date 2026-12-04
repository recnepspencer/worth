use crate::runtime::RelationalRuntime;
use crate::snapshots::data::SnapshotHandle;
use worth_relational_mutation::internal_port::authorization::evidence::FreshnessBasis;
use worth_relational_mutation::internal_port::authorization::evidence::RelationalAuthorizationObservationEvidenceOwnerPort as _;

use super::request_admission::with_request_admission;
use super::{
    RelationalAuthorizationBudgetedObservationStop as Stop,
    RelationalAuthorizationObservationAdmission, RelationalAuthorizationObservationEvidence,
    RelationalAuthorizationObservationFreshness, RelationalAuthorizationPlanAdmissionStop,
};

impl RelationalRuntime {
    pub fn compare_authorization_observation_budgeted<
        A: RelationalAuthorizationObservationAdmission,
    >(
        &self,
        expected: &RelationalAuthorizationObservationEvidence,
        snapshot: &SnapshotHandle,
        admission: &mut A,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<RelationalAuthorizationObservationFreshness, Stop<A::Stop>> {
        let basis = FreshnessBasis {
            snapshot: snapshot.clone(),
            runtime_instance_id: self.runtime_instance_id(),
            schema_authority_digest: self.schema_contract_runtime.schema_authority_digest,
        };
        if let Some(freshness) = expected.freshness_at(&basis) {
            admission.prepare(1, 0).map_err(Stop::Admission)?;
            execution.record_work(
                worth_execution::WorkLedgerEvent::AuthorizationVerdictReused,
                super::runtime_observation::AUTHORIZATION_WORK_IDENTITY,
            );
            return Ok(freshness);
        }
        let freshness = self.compare_unremembered(expected, snapshot, admission, execution)?;
        expected.remember_freshness(basis, freshness);
        Ok(freshness)
    }

    fn compare_unremembered<A: RelationalAuthorizationObservationAdmission>(
        &self,
        expected: &RelationalAuthorizationObservationEvidence,
        snapshot: &SnapshotHandle,
        admission: &mut A,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<RelationalAuthorizationObservationFreshness, Stop<A::Stop>> {
        let plan = match expected
            .comparison_plan_admitted(snapshot, |work, bytes| admission.prepare(work, bytes))
        {
            Ok(plan) => plan,
            Err(RelationalAuthorizationPlanAdmissionStop::Plan(_)) => {
                return Ok(RelationalAuthorizationObservationFreshness::Stale);
            }
            Err(RelationalAuthorizationPlanAdmissionStop::Admission(stop)) => {
                return Err(Stop::Admission(stop));
            }
            Err(RelationalAuthorizationPlanAdmissionStop::AccountingOverflow) => {
                return Err(Stop::AccountingOverflow);
            }
        };
        let current = match self.evaluate_authorization_admitted(&plan, admission, execution) {
            Ok(current) => current,
            Err(Stop::Native(super::RelationalAuthorizationObservationDenial::Execution(
                cause,
            ))) => {
                return Err(Stop::Native(
                    super::RelationalAuthorizationObservationDenial::Execution(cause),
                ));
            }
            Err(Stop::Native(_) | Stop::ExactBasisRequired) => {
                return Ok(RelationalAuthorizationObservationFreshness::Stale);
            }
            Err(Stop::Admission(stop)) => return Err(Stop::Admission(stop)),
            Err(Stop::Execution(cause)) => return Err(Stop::Execution(cause)),
            Err(Stop::AccountingOverflow) => return Err(Stop::AccountingOverflow),
        };
        super::freshness::compare(expected, current, admission)
    }

    pub fn compare_authorization_observation(
        &self,
        expected: &RelationalAuthorizationObservationEvidence,
        snapshot: SnapshotHandle,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> RelationalAuthorizationObservationFreshness {
        match with_request_admission(execution, |admission| {
            self.compare_authorization_observation_budgeted(expected, &snapshot, admission, execution)
        }) {
            Ok(freshness) => freshness,
            Err(super::RelationalAuthorizationObservationDenial::Execution(cause)) => {
                RelationalAuthorizationObservationFreshness::ExecutionStopped(cause)
            }
            Err(super::RelationalAuthorizationObservationDenial::PreparationAccountingOverflow) => {
                RelationalAuthorizationObservationFreshness::ExecutionStopped(
                    crate::execution::RelationalExecutionDenialCause::WorkCounterOverflow,
                )
            }
            Err(_) => RelationalAuthorizationObservationFreshness::Stale,
        }
    }
}
