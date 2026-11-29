use super::super::super::admission::{AdmissionLifecycleEvent, AdmissionLifecycleEventKind};
use super::super::super::completion::TerminalProviderWorkEvent;
use super::super::super::epoch::IterationBeganEvent;
use super::super::super::readmission::ReadmittedLifecycleEvent;
use super::super::super::readmission_cleanup::{
    ReadmissionCleanupLifecycleEvent, ReadmissionCleanupLifecycleEventKind,
};
use super::super::super::yield_cleanup::YieldCleanupLifecycleEvent;
use super::super::super::yield_iteration::YieldedLifecycleEvent;
use super::super::super::yield_recovery::RecoveryCleanupLifecycleEvent;
use super::super::report_history::{ReportHistoryLifecycleEvent, ReportHistoryLifecycleEventKind};
use super::WorthQueryConvergenceEpochCounters;
use crate::domain_computation::convergence_epoch::domain_assessment_transition::{
    DomainAssessmentLifecycleEvent, DomainAssessmentLifecycleEventKind,
};
use crate::domain_computation::convergence_epoch::{
    direct_cleanup::{
        DirectTerminalCleanupLifecycleEvent, DirectTerminalCleanupLifecycleEventKind,
    },
    workflow_cleanup::{
        WorkflowTerminalCleanupLifecycleEvent, WorkflowTerminalCleanupLifecycleEventKind,
    },
};

mod sealed {
    pub trait Sealed {}
}

pub trait WorthQueryConvergenceLifecycleEvent: sealed::Sealed {
    fn apply(self, counters: &mut WorthQueryConvergenceEpochCounters);
}

pub trait WorthQueryConvergenceAdmissionStartEvent: WorthQueryConvergenceLifecycleEvent {}

impl sealed::Sealed for AdmissionLifecycleEvent {}

impl WorthQueryConvergenceLifecycleEvent for AdmissionLifecycleEvent {
    fn apply(self, counters: &mut WorthQueryConvergenceEpochCounters) {
        match self.into_kind() {
            AdmissionLifecycleEventKind::OperationChecked => {
                counters.checked_operation_authority();
            }
            AdmissionLifecycleEventKind::ContractChecked => {
                counters.checked_contract_authority();
            }
            AdmissionLifecycleEventKind::ManagedRunChecked => {
                counters.checked_managed_run_authority();
            }
            AdmissionLifecycleEventKind::GraphChecked => counters.checked_graph_authority(),
        }
    }
}

impl WorthQueryConvergenceAdmissionStartEvent for AdmissionLifecycleEvent {}

impl sealed::Sealed for TerminalProviderWorkEvent {}

impl WorthQueryConvergenceLifecycleEvent for TerminalProviderWorkEvent {
    fn apply(self, counters: &mut WorthQueryConvergenceEpochCounters) {
        counters.reconciled_provider_work_total(self.completed_work_units());
    }
}

macro_rules! impl_simple_lifecycle_event {
    ($event:ty, $counter_method:ident) => {
        impl sealed::Sealed for $event {}

        impl WorthQueryConvergenceLifecycleEvent for $event {
            fn apply(self, counters: &mut WorthQueryConvergenceEpochCounters) {
                counters.$counter_method();
            }
        }
    };
}

impl_simple_lifecycle_event!(YieldedLifecycleEvent, yielded);

impl sealed::Sealed for DirectTerminalCleanupLifecycleEvent {}

impl WorthQueryConvergenceLifecycleEvent for DirectTerminalCleanupLifecycleEvent {
    fn apply(self, counters: &mut WorthQueryConvergenceEpochCounters) {
        match self.into_kind() {
            DirectTerminalCleanupLifecycleEventKind::Attempted => counters.attempted_cleanup(),
            DirectTerminalCleanupLifecycleEventKind::Completed => counters.completed_cleanup(),
        }
    }
}

impl sealed::Sealed for WorkflowTerminalCleanupLifecycleEvent {}

impl WorthQueryConvergenceLifecycleEvent for WorkflowTerminalCleanupLifecycleEvent {
    fn apply(self, counters: &mut WorthQueryConvergenceEpochCounters) {
        match self.into_kind() {
            WorkflowTerminalCleanupLifecycleEventKind::Attempted => counters.attempted_cleanup(),
            WorkflowTerminalCleanupLifecycleEventKind::Completed => counters.completed_cleanup(),
        }
    }
}

impl sealed::Sealed for ReadmissionCleanupLifecycleEvent {}

impl WorthQueryConvergenceLifecycleEvent for ReadmissionCleanupLifecycleEvent {
    fn apply(self, counters: &mut WorthQueryConvergenceEpochCounters) {
        match self.into_kind() {
            ReadmissionCleanupLifecycleEventKind::Attempted => counters.attempted_cleanup(),
            ReadmissionCleanupLifecycleEventKind::Completed => counters.completed_cleanup(),
        }
    }
}

impl sealed::Sealed for DomainAssessmentLifecycleEvent {}

impl WorthQueryConvergenceLifecycleEvent for DomainAssessmentLifecycleEvent {
    fn apply(self, counters: &mut WorthQueryConvergenceEpochCounters) {
        match self.into_kind() {
            DomainAssessmentLifecycleEventKind::ProviderWork(completed_work_units) => {
                counters.recorded_provider_work(completed_work_units);
            }
            DomainAssessmentLifecycleEventKind::DomainWork(work) => {
                counters.recorded_domain_work(&work);
            }
        }
    }
}

impl sealed::Sealed for ReportHistoryLifecycleEvent {}

impl WorthQueryConvergenceLifecycleEvent for ReportHistoryLifecycleEvent {
    fn apply(self, counters: &mut WorthQueryConvergenceEpochCounters) {
        match self.into_kind() {
            ReportHistoryLifecycleEventKind::Retained => counters.retained_incumbent(),
            ReportHistoryLifecycleEventKind::IncumbentSetReplaced => {
                counters.replaced_incumbent_set();
            }
        }
    }
}

impl_simple_lifecycle_event!(ReadmittedLifecycleEvent, readmitted);

impl_simple_lifecycle_event!(IterationBeganEvent, began_iteration);

macro_rules! count_cleanup {
    ($event:ident) => {
        impl sealed::Sealed for $event {}

        impl WorthQueryConvergenceLifecycleEvent for $event {
            fn apply(self, counters: &mut WorthQueryConvergenceEpochCounters) {
                match self {
                    Self::Attempted => counters.attempted_cleanup(),
                    Self::Completed => counters.completed_cleanup(),
                }
            }
        }
    };
}

count_cleanup!(YieldCleanupLifecycleEvent);
count_cleanup!(RecoveryCleanupLifecycleEvent);
