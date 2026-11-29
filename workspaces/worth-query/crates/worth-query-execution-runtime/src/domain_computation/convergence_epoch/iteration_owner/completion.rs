//! Domain assessment and terminalization of a managed convergence iteration.

use std::sync::Arc;
use worth_query_installation::facade::WorthQueryInstalledGraphParticipationAuthority;

use super::super::{
    domain_assessment_transition::assess_domain_report,
    domain_work::WorthQueryConvergenceDomainAssessmentOutcome,
    terminal_outcome::{semantic_terminal_kind, terminal_outcome},
    WorthQueryConvergenceDisposition, WorthQueryConvergenceIndeterminateCause,
    WorthQueryConvergenceTerminalKind,
};
use super::core::{
    admit_assessed_domain_report, WorthQueryConvergenceEpochCore,
    WorthQueryConvergenceReportAdmissionFailure,
};
use super::epoch::{EpochAssociation, IteratingConvergenceEpoch};
use super::iteration_association::IterationAssociation;
use super::outcomes::WorthQueryConvergenceIterationOutcome;
use crate::domain_computation::managed_run::{
    graph_execution_lane::GraphExecutionLane, run::RunningRun,
};
use crate::domain_computation::{
    WorthQueryBoundGraphExecutionReceipt, WorthQueryConvergenceDomainEvidenceBinding,
    WorthQueryConvergenceDomainEvidenceBindingDenial, WorthQueryConvergenceDomainProvider,
    WorthQueryManagedRunTerminalKind,
};

pub trait CompletionLane: GraphExecutionLane {
    fn receipt(completed: &Self::Completion) -> &WorthQueryBoundGraphExecutionReceipt;
    fn bind_evidence(
        completed: &Self::Completion,
        stage: &Self::EvidenceStage,
        candidate: &str,
    ) -> Result<
        WorthQueryConvergenceDomainEvidenceBinding,
        WorthQueryConvergenceDomainEvidenceBindingDenial,
    >;
    fn into_running(completed: Self::Completion) -> RunningRun<Self>;
    fn terminal_kind(terminal: &Self::Terminal) -> WorthQueryManagedRunTerminalKind;
    fn completed_work_units(terminal: &Self::Terminal) -> u64;
}

type Iteration<Lane> = WorthQueryConvergenceIterationOutcome<IteratingConvergenceEpoch<Lane>, Lane>;

pub(super) fn admit_completion<Lane: CompletionLane>(
    mut association: IterationAssociation<Lane::Completion, Lane>,
) -> Iteration<Lane> {
    let assessment = match assess_domain_report(
        &mut association.core,
        association.provider.as_ref(),
        Lane::receipt(&association.managed),
    ) {
        Ok(assessment) => assessment,
        Err(failure) => {
            return indeterminate::<Lane>(
                association.core,
                Lane::into_running(association.managed),
                WorthQueryConvergenceIndeterminateCause::DomainInvocation(failure),
            );
        }
    };
    admit_assessment::<Lane>(association, assessment)
}

fn admit_assessment<Lane: CompletionLane>(
    mut association: IterationAssociation<Lane::Completion, Lane>,
    assessment: WorthQueryConvergenceDomainAssessmentOutcome,
) -> Iteration<Lane> {
    let evidence = match Lane::bind_evidence(
        &association.managed,
        &association.stage_identity,
        assessment.decision().candidate_selection_key(),
    ) {
        Ok(evidence) => evidence,
        Err(denial) => {
            return indeterminate::<Lane>(
                association.core,
                Lane::into_running(association.managed),
                WorthQueryConvergenceIndeterminateCause::DomainEvidenceBinding(denial),
            );
        }
    };
    let disposition = match admit_assessed_domain_report(
        &mut association.core,
        Lane::receipt(&association.managed),
        assessment,
        evidence,
    ) {
        Ok(disposition) => disposition,
        Err(WorthQueryConvergenceReportAdmissionFailure::Epoch(denial)) => {
            return indeterminate::<Lane>(
                association.core,
                Lane::into_running(association.managed),
                WorthQueryConvergenceIndeterminateCause::ReportAdmission(denial),
            );
        }
    };
    finish::<Lane>(association, disposition)
}

fn finish<Lane: CompletionLane>(
    association: IterationAssociation<Lane::Completion, Lane>,
    disposition: WorthQueryConvergenceDisposition,
) -> Iteration<Lane> {
    let IterationAssociation {
        core,
        graph,
        provider,
        managed,
        stage_identity: _,
    } = association;
    let running = Lane::into_running(managed);
    if disposition == WorthQueryConvergenceDisposition::Continue {
        return continue_or_exhaust::<Lane>(core, graph, provider, running);
    }
    let kind = semantic_terminal_kind(disposition);
    match running.completed() {
        Ok(terminal) => terminal_outcome(core, terminal, kind, None),
        Err(rejection) => {
            let denial = rejection.denial().clone();
            indeterminate::<Lane>(
                core,
                rejection.into_running(),
                WorthQueryConvergenceIndeterminateCause::ManagedCompletion(denial),
            )
        }
    }
}

fn continue_or_exhaust<Lane: CompletionLane>(
    core: WorthQueryConvergenceEpochCore,
    graph: WorthQueryInstalledGraphParticipationAuthority,
    provider: Arc<dyn WorthQueryConvergenceDomainProvider>,
    running: RunningRun<Lane>,
) -> Iteration<Lane> {
    if core.counters().iteration_count() >= core.contract().iteration_bound() {
        return terminal_outcome(
            core,
            running.terminate_for_convergence(WorthQueryManagedRunTerminalKind::Exhausted),
            WorthQueryConvergenceTerminalKind::Exhausted,
            None,
        );
    }
    Iteration::<Lane>::Continue(IteratingConvergenceEpoch {
        association: EpochAssociation {
            core,
            graph,
            provider,
            managed_run: running,
        },
    })
}

pub(super) fn admit_terminal<Lane: CompletionLane>(
    mut association: IterationAssociation<Lane::Terminal, Lane>,
) -> Iteration<Lane> {
    association
        .core
        .record_lifecycle_event(TerminalProviderWorkEvent::new(Lane::completed_work_units(
            &association.managed,
        )));
    let managed_kind = Lane::terminal_kind(&association.managed);
    let kind = match managed_kind {
        WorthQueryManagedRunTerminalKind::Cancelled => WorthQueryConvergenceTerminalKind::Cancelled,
        WorthQueryManagedRunTerminalKind::Exhausted => WorthQueryConvergenceTerminalKind::Exhausted,
        _ => WorthQueryConvergenceTerminalKind::Indeterminate,
    };
    let cause = (kind == WorthQueryConvergenceTerminalKind::Indeterminate).then_some(
        WorthQueryConvergenceIndeterminateCause::ManagedTerminal(managed_kind),
    );
    terminal_outcome(association.core, association.managed, kind, cause)
}

fn indeterminate<Lane: CompletionLane>(
    core: WorthQueryConvergenceEpochCore,
    running: RunningRun<Lane>,
    cause: WorthQueryConvergenceIndeterminateCause,
) -> Iteration<Lane> {
    terminal_outcome(
        core,
        running.terminate_for_convergence(WorthQueryManagedRunTerminalKind::Failed),
        WorthQueryConvergenceTerminalKind::Indeterminate,
        Some(cause),
    )
}

pub struct TerminalProviderWorkEvent {
    completed_work_units: u64,
}

impl TerminalProviderWorkEvent {
    fn new(completed_work_units: u64) -> Self {
        Self {
            completed_work_units,
        }
    }

    pub fn completed_work_units(self) -> u64 {
        self.completed_work_units
    }
}
