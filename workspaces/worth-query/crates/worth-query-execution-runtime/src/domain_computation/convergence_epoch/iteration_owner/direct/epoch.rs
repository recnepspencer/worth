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
use crate::domain_computation::managed_run::execution_lane::Direct;
use crate::domain_computation::primary_graph::TestHostRequest;
use crate::domain_computation::primary_graph::application_contribution::request_execution::advancement::phase_custody::WorthQueryAdvancementPhase;
use crate::domain_computation::{
    WorthQueryDirectGraphExecutionStartFailureKind, WorthQueryManagedGraphCallRequest,
};

pub type WorthQueryAdmittedDirectConvergenceEpoch = AdmittedConvergenceEpoch<Direct>;
pub type WorthQueryIteratingDirectConvergenceEpoch = IteratingConvergenceEpoch<Direct>;
pub type WorthQueryStartedDirectConvergenceIteration = StartedConvergenceIteration<Direct>;
pub type WorthQueryPausedDirectConvergenceIteration = PausedConvergenceIteration<Direct>;
pub type WorthQueryPendingDirectConvergenceChunk = PendingConvergenceChunk<Direct>;
pub type WorthQueryDirectConvergenceStepOutcome = ConvergenceStep<Direct>;
pub type WorthQueryDirectConvergenceIterationStartRejection =
    ConvergenceIterationStartRejection<Direct>;
pub type WorthQueryDirectConvergenceIterationStartTermination =
    ConvergenceIterationStartTermination<Direct>;

impl WorthQueryIteratingDirectConvergenceEpoch {
    pub fn fixture_phase<'scope>(
        &self,
        host: &TestHostRequest<'scope>,
    ) -> WorthQueryAdvancementPhase<'scope> {
        self.association.fixture_phase(host)
    }

    pub fn begin_iteration(
        self,
        phase: &WorthQueryAdvancementPhase<'_>,

        request: WorthQueryManagedGraphCallRequest,
    ) -> Result<
        WorthQueryStartedDirectConvergenceIteration,
        WorthQueryDirectConvergenceIterationStartRejection,
    > {
        self.begin(phase, &(), request)
    }
}

impl EpochLane for Direct {
    fn check_stage(
        _core: &WorthQueryConvergenceEpochCore,
        _stage: &Self::Stage,
    ) -> Result<(), (Kind, &'static str)> {
        Ok(())
    }

    fn begin_stage(_stage: &Self::Stage) -> Self::EvidenceStage {
        ()
    }

    fn start_failure(
        kind: WorthQueryDirectGraphExecutionStartFailureKind,
    ) -> WorthQueryConvergenceIterationStartFailureKind {
        WorthQueryConvergenceIterationStartFailureKind::Direct(kind)
    }
}

mod court_doors_for_test;
mod test_phase_custody;

impl WorthQueryAdmittedDirectConvergenceEpoch {
    pub fn start(self) -> WorthQueryIteratingDirectConvergenceEpoch {
        WorthQueryIteratingDirectConvergenceEpoch {
            association: self.association.map(|run| run.start()),
        }
    }
}
