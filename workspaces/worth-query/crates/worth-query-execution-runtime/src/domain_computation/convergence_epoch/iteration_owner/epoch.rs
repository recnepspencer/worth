//! Admitted graph custody and the only transition into an active epoch iteration.

use std::sync::Arc;
use worth_query_installation::facade::WorthQueryInstalledGraphParticipationAuthority;

use super::super::terminal_outcome::terminal_outcome;
use super::super::{
    WorthQueryConvergenceDomainProvider, WorthQueryConvergenceEpochCounters,
    WorthQueryConvergenceEpochDenial, WorthQueryConvergenceEpochDenialKind as Kind,
    WorthQueryConvergenceIndeterminateCause, WorthQueryConvergenceIterationStartFailureKind,
    WorthQueryConvergenceTerminalKind,
};
use super::completion::CompletionLane;
use super::core::WorthQueryConvergenceEpochCore;
use super::iteration_association::IterationAssociation;
use super::outcomes::WorthQueryConvergenceIterationOutcome;
use super::step::StartedConvergenceIteration;
use crate::domain_computation::managed_run::{
    graph_execution_start::{self, StartLane},
    run::{AdmittedRun, ManagedRunLane, RunningRun},
};
use crate::domain_computation::primary_graph::application_contribution::request_execution::advancement::phase_custody::WorthQueryAdvancementPhase;
use crate::domain_computation::{
    WorthQueryManagedGraphCallRequest, WorthQueryManagedRunTerminalKind,
};

pub(super) struct EpochAssociation<Run> {
    pub(super) core: WorthQueryConvergenceEpochCore,
    pub(super) managed_run: Run,
    pub(super) graph: WorthQueryInstalledGraphParticipationAuthority,
    pub(super) provider: Arc<dyn WorthQueryConvergenceDomainProvider>,
}

impl<Run> EpochAssociation<Run> {
    pub(super) fn map<Next>(self, transfer: impl FnOnce(Run) -> Next) -> EpochAssociation<Next> {
        EpochAssociation {
            core: self.core,
            managed_run: transfer(self.managed_run),
            graph: self.graph,
            provider: self.provider,
        }
    }

    pub(super) fn map_start<Next, Rejection>(
        self,
        start: impl FnOnce(Run) -> Result<Next, Rejection>,
    ) -> Result<EpochAssociation<Next>, EpochAssociation<Rejection>> {
        let Self {
            core,
            managed_run,
            graph,
            provider,
        } = self;
        match start(managed_run) {
            Ok(managed_run) => Ok(EpochAssociation {
                core,
                managed_run,
                graph,
                provider,
            }),
            Err(managed_run) => Err(EpochAssociation {
                core,
                managed_run,
                graph,
                provider,
            }),
        }
    }
}

pub struct AdmittedConvergenceEpoch<Lane: ManagedRunLane> {
    pub(super) association: EpochAssociation<AdmittedRun<Lane>>,
}

impl<Lane: ManagedRunLane> AdmittedConvergenceEpoch<Lane> {
    pub fn identity(&self) -> &str {
        self.association.core.identity()
    }

    pub fn counters(&self) -> &WorthQueryConvergenceEpochCounters {
        self.association.core.counters()
    }
}

pub struct IteratingConvergenceEpoch<Lane: ManagedRunLane> {
    pub(super) association: EpochAssociation<RunningRun<Lane>>,
}

impl<Lane: ManagedRunLane> IteratingConvergenceEpoch<Lane> {
    pub fn identity(&self) -> &str {
        self.association.core.identity()
    }

    pub fn logical_run_identity(&self) -> &str {
        self.association.core.logical_run_identity()
    }

    pub fn counters(&self) -> &WorthQueryConvergenceEpochCounters {
        self.association.core.counters()
    }
}

pub trait EpochLane: CompletionLane + StartLane {
    fn check_stage(
        core: &WorthQueryConvergenceEpochCore,
        stage: &Self::Stage,
    ) -> Result<(), (Kind, &'static str)>;
    fn begin_stage(stage: &Self::Stage) -> Self::EvidenceStage;
    fn start_failure(kind: Self::FailureKind) -> WorthQueryConvergenceIterationStartFailureKind;
}

impl<Lane: EpochLane> IteratingConvergenceEpoch<Lane> {
    pub(super) fn begin(
        self,
        phase: &WorthQueryAdvancementPhase<'_>,
        stage: &Lane::Stage,
        request: WorthQueryManagedGraphCallRequest,
    ) -> Result<StartedConvergenceIteration<Lane>, ConvergenceIterationStartRejection<Lane>> {
        let epoch = self.association;
        if epoch.core.counters().iteration_count() >= epoch.core.contract().iteration_bound() {
            return Err(ConvergenceIterationStartRejection::new(
                epoch,
                Kind::IterationBudgetExhausted,
                "convergence iteration budget is already exhausted",
            ));
        }
        if let Err((kind, detail)) = Lane::check_stage(&epoch.core, stage) {
            return Err(ConvergenceIterationStartRejection::new(epoch, kind, detail));
        }
        let EpochAssociation {
            mut core,
            managed_run,
            graph,
            provider,
        } = epoch;
        let managed = match graph_execution_start::begin::<Lane>(
            phase,
            managed_run,
            stage,
            &graph,
            request,
        ) {
            Ok(managed) => managed,
            Err(failure) => {
                let kind = Kind::ManagedIterationStart(Lane::start_failure(failure.kind()));
                let detail = Arc::from(failure.detail());
                let epoch = EpochAssociation {
                    core,
                    managed_run: failure.into_running(),
                    graph,
                    provider,
                };
                return Err(ConvergenceIterationStartRejection::new(epoch, kind, detail));
            }
        };
        core.record_lifecycle_event(IterationBeganEvent { _permit: () });
        Ok(StartedConvergenceIteration {
            association: IterationAssociation {
                core,
                graph,
                provider,
                stage_identity: Lane::begin_stage(stage),
                managed,
            },
        })
    }
}

pub struct IterationBeganEvent {
    _permit: (),
}

pub struct ConvergenceIterationStartRejection<Lane: CompletionLane> {
    denial: WorthQueryConvergenceEpochDenial,
    epoch: EpochAssociation<RunningRun<Lane>>,
}

type Iteration<Lane> = WorthQueryConvergenceIterationOutcome<IteratingConvergenceEpoch<Lane>, Lane>;

pub struct ConvergenceIterationStartTermination<Lane: CompletionLane> {
    denial: WorthQueryConvergenceEpochDenial,
    outcome: Iteration<Lane>,
}

impl<Lane: CompletionLane> ConvergenceIterationStartRejection<Lane> {
    fn new(
        epoch: EpochAssociation<RunningRun<Lane>>,
        kind: Kind,
        detail: impl Into<Arc<str>>,
    ) -> Self {
        let denial =
            WorthQueryConvergenceEpochDenial::new(kind, detail, epoch.core.counters().clone());
        Self { denial, epoch }
    }

    pub fn denial(&self) -> &WorthQueryConvergenceEpochDenial {
        &self.denial
    }

    pub fn into_epoch(self) -> IteratingConvergenceEpoch<Lane> {
        IteratingConvergenceEpoch {
            association: self.epoch,
        }
    }

    pub fn terminate(self) -> ConvergenceIterationStartTermination<Lane> {
        use WorthQueryConvergenceTerminalKind as EpochKind;
        use WorthQueryManagedRunTerminalKind as ManagedKind;
        let (epoch_kind, managed_kind, cause) =
            if self.denial.kind() == Kind::IterationBudgetExhausted {
                (EpochKind::Exhausted, ManagedKind::Exhausted, None)
            } else {
                (
                    EpochKind::Indeterminate,
                    ManagedKind::Failed,
                    Some(WorthQueryConvergenceIndeterminateCause::EpochProgression(
                        self.denial.clone(),
                    )),
                )
            };
        ConvergenceIterationStartTermination {
            denial: self.denial,
            outcome: terminal_outcome(
                self.epoch.core,
                self.epoch
                    .managed_run
                    .terminate_for_convergence(managed_kind),
                epoch_kind,
                cause,
            ),
        }
    }
}

impl<Lane: CompletionLane> ConvergenceIterationStartTermination<Lane> {
    pub fn denial(&self) -> &WorthQueryConvergenceEpochDenial {
        &self.denial
    }

    pub fn outcome(&self) -> &Iteration<Lane> {
        &self.outcome
    }

    pub fn into_parts(self) -> (WorthQueryConvergenceEpochDenial, Iteration<Lane>) {
        (self.denial, self.outcome)
    }
}

impl<Lane: CompletionLane + 'static> std::fmt::Display
    for ConvergenceIterationStartRejection<Lane>
{
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Convergence iteration start denied.")
    }
}

impl<Lane: CompletionLane + 'static> std::fmt::Debug for ConvergenceIterationStartRejection<Lane> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ConvergenceIterationStartRejection")
            .finish_non_exhaustive()
    }
}

impl<Lane: CompletionLane + 'static> std::error::Error
    for ConvergenceIterationStartRejection<Lane>
{
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.denial)
    }
}
