use super::super::super::{
    WorthQueryConvergenceEpochDenialKind as Kind, WorthQueryConvergenceIterationStartFailureKind,
};
use super::super::core::WorthQueryConvergenceEpochCore;
use super::super::epoch::{
    AdmittedConvergenceEpoch, ConvergenceIterationStartRejection,
    ConvergenceIterationStartTermination, EpochLane, IteratingConvergenceEpoch,
};
use super::super::step::{
    ConvergenceStep, PausedConvergenceIteration, PendingConvergenceChunk,
    StartedConvergenceIteration,
};
use crate::domain_computation::managed_run::execution_lane::Workflow;
use crate::domain_computation::primary_graph::TestHostRequest;
use crate::domain_computation::primary_graph::application_contribution::request_execution::advancement::phase_custody::WorthQueryAdvancementPhase;
use crate::domain_computation::{
    WorthQueryManagedGraphCallRequest, WorthQueryWorkflowGraphExecutionStartFailureKind,
};

pub type WorthQueryAdmittedWorkflowConvergenceEpoch = AdmittedConvergenceEpoch<Workflow>;
pub type WorthQueryIteratingWorkflowConvergenceEpoch = IteratingConvergenceEpoch<Workflow>;
pub type WorthQueryStartedWorkflowConvergenceIteration = StartedConvergenceIteration<Workflow>;
pub type WorthQueryPausedWorkflowConvergenceIteration = PausedConvergenceIteration<Workflow>;
pub type WorthQueryPendingWorkflowConvergenceChunk = PendingConvergenceChunk<Workflow>;
pub type WorthQueryWorkflowConvergenceStepOutcome = ConvergenceStep<Workflow>;
pub type WorthQueryWorkflowConvergenceIterationStartRejection =
    ConvergenceIterationStartRejection<Workflow>;
pub type WorthQueryWorkflowConvergenceIterationStartTermination =
    ConvergenceIterationStartTermination<Workflow>;

impl WorthQueryIteratingWorkflowConvergenceEpoch {
    pub fn fixture_phase<'scope>(
        &self,
        host: &TestHostRequest<'scope>,
    ) -> WorthQueryAdvancementPhase<'scope> {
        self.association.fixture_phase(host)
    }

    pub fn begin_stage_iteration(
        self,
        phase: &WorthQueryAdvancementPhase<'_>,
        stage: &str,
        request: WorthQueryManagedGraphCallRequest,
    ) -> Result<
        WorthQueryStartedWorkflowConvergenceIteration,
        WorthQueryWorkflowConvergenceIterationStartRejection,
    > {
        self.begin(phase, stage, request)
    }
}

impl EpochLane for Workflow {
    fn check_stage(
        core: &WorthQueryConvergenceEpochCore,
        stage: &Self::Stage,
    ) -> Result<(), (Kind, &'static str)> {
        if core.contract().evidence_stage_identity() != Some(stage) {
            return Err((
                Kind::WorkflowEvidenceStageMismatch,
                "workflow convergence iteration must use the installed evidence stage sealed by admission",
            ));
        }
        Ok(())
    }

    fn begin_stage(stage: &Self::Stage) -> Self::EvidenceStage {
        stage.into()
    }

    fn start_failure(
        kind: WorthQueryWorkflowGraphExecutionStartFailureKind,
    ) -> WorthQueryConvergenceIterationStartFailureKind {
        WorthQueryConvergenceIterationStartFailureKind::Workflow(kind)
    }
}

mod court_doors_for_test;
mod test_phase_custody;

use super::super::epoch::EpochAssociation;
use crate::domain_computation::WorthQueryWorkflowRunStartRejection;

impl WorthQueryAdmittedWorkflowConvergenceEpoch {
    pub fn start(
        self,
    ) -> Result<
        WorthQueryIteratingWorkflowConvergenceEpoch,
        WorthQueryWorkflowConvergenceStartRejection,
    > {
        self.association
            .map_start(|run| run.start())
            .map(|association| WorthQueryIteratingWorkflowConvergenceEpoch { association })
            .map_err(|association| WorthQueryWorkflowConvergenceStartRejection { association })
    }
}

pub struct WorthQueryWorkflowConvergenceStartRejection {
    association: EpochAssociation<WorthQueryWorkflowRunStartRejection>,
}

impl WorthQueryWorkflowConvergenceStartRejection {
    pub fn managed_run_rejection(&self) -> &WorthQueryWorkflowRunStartRejection {
        &self.association.managed_run
    }

    pub fn into_admitted(self) -> WorthQueryAdmittedWorkflowConvergenceEpoch {
        WorthQueryAdmittedWorkflowConvergenceEpoch {
            association: self.association.map(|rejection| rejection.into_admitted()),
        }
    }
}

impl std::fmt::Display for WorthQueryWorkflowConvergenceStartRejection {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Workflow convergence start denied.")
    }
}

impl std::fmt::Debug for WorthQueryWorkflowConvergenceStartRejection {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WorthQueryWorkflowConvergenceStartRejection")
            .finish_non_exhaustive()
    }
}

impl std::error::Error for WorthQueryWorkflowConvergenceStartRejection {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.managed_run_rejection())
    }
}
