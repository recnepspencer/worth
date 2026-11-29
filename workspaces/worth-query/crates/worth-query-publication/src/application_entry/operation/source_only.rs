//! A no-output operation owns original meaning and every native publication obligation.
use super::*;
use worth_query_declaration::facade::application_program::ApplicationAction;
use worth_query_execution::facade::primary_graph::{
    WorthQueryApplicationCommitReceipt, WorthQueryApplicationUncommitted,
    WorthQueryManagedApplicationRecoveryPerformed,
};

mod advancement;
mod authorization;
mod binding;
mod original;
pub(super) use advancement::Step as SourceStep;
pub(in crate::application_entry) use binding::sealed::Driver as SourceAssessmentDriver;
pub use binding::WorthQuerySourceOperationBinding;
mod submission;
pub use submission::{
    WorthQuerySourceCompletionAction, WorthQuerySourceMutation, WorthQuerySourceMutationBinding,
    WorthQuerySourcelessMutation,
};
mod completion;
#[doc(hidden)]
mod entrance;
mod native_posture;
mod retained_delivery;
pub use completion::{
    WorthQueryCompletedSourceOperation, WorthQueryTerminalSourceEvidence,
    WorthQueryTerminalSourceOperation,
};

type NativeOutcome<S, I> = WorthQueryApplicationMutationOutcome<
    <Binding<S, I> as ApplicationMutationBinding<S>>::Denial,
    <Binding<S, I> as ApplicationMutationBinding<S>>::Result,
>;

/// Move-only custody with an owning keepalive to the exact installed runtime.
/// Every advancement borrows fresh request authority; no request or actor grant is retained.
/// Construction can leave the initiating runtime borrow's frame.
/// ```
/// use worth_query_publication::facade::application_entry::*;
/// use worth_query_declaration::facade::{application_schema::ApplicationSchema, application_operation::ApplicationMutationIntent, application_program::*};
/// use worth_query_execution::facade::application_installation::WorthQueryProgramApplicationRuntime;
/// fn transfer<S, I, P, A>(description: WorthQueryOperationDescription<S, I>, runtime: &WorthQueryProgramApplicationRuntime<S, P>) -> Result<WorthQuerySourceOnlyOperation<S, I, P, A, ApplicationSourceCompletion>, (WorthQueryOperationDescription<S, I>, WorthQueryOperationConstructionDenial)>
/// where S: ApplicationSchema + 'static, I: ApplicationMutationIntent<S>, I::Binding: 'static, P: ApplicationProgramDefinition<S>, A: ApplicationAction<S, I::Binding>, A::Delivery: ApplicationActionDelivery<S, I::Binding, Mode = ApplicationSourceCompletion> {
///     description.retain_operation::<P, A>(runtime)
/// }
/// ```
#[must_use = "retain publication custody until completion or lawful close"]
pub struct WorthQuerySourceOnlyOperation<S, I, P, A, Mode>
where
    S: ApplicationSchema,
    I: ApplicationMutationIntent<S>,
    P: ApplicationProgramDefinition<S>,
{
    cleanup: Box<WorthQueryOperationCleanup>,
    state: Box<SourceState<S, I>>,
    guarded_abort: Option<Box<WorthQueryApplicationUncommitted>>,
    keyed_terminal: Option<
        Box<worth_query_execution::facade::primary_graph::WorthQueryApplicationIdempotencyResolution>,
    >,
    // Keep the authentic runtime alive while every bounded native carrier drops.
    pub(in crate::application_entry) admission:
        Box<WorthQuerySourceOperationAdmission<S, I, P, A, Mode>>,
}

type SourceState<S, I> = super::native_publication::NativePublicationState<
    NativeOutcome<S, I>,
    WorthQuerySourceCompletion<<Binding<S, I> as ApplicationMutationBinding<S>>::Result>,
    WorthQueryApplicationRequestMutationDenial,
>;

/// Fresh results and recovered receipt evidence never imply the same result provenance.
pub enum WorthQuerySourceCompletion<Result> {
    Fresh {
        receipt: WorthQueryApplicationCommitReceipt,
        result: Result,
        retained: Option<WorthQueryApplicationReadObservation>,
    },
    Recovered {
        retained: Option<WorthQueryApplicationReadObservation>,
        receipt: WorthQueryApplicationCommitReceipt,
        publication: Option<WorthQueryManagedApplicationRecoveryPerformed>,
        initial_posture: Option<WorthQueryApplicationUncommitted>,
        initial_advancement_failure: Option<
            worth_query_execution::facade::application_contribution::WorthQueryAdvancementDenial,
        >,
    },
    Recorded {
        retained: Option<WorthQueryApplicationReadObservation>,
        receipt: worth_query_execution::facade::primary_graph::WorthQueryRecoveredApplicationCommitReceipt,
        publication: Option<WorthQueryManagedApplicationRecoveryPerformed>,
        initial_posture: Option<WorthQueryApplicationUncommitted>,
        initial_advancement_failure: Option<
            worth_query_execution::facade::application_contribution::WorthQueryAdvancementDenial,
        >,
    },
}

impl<Result> WorthQuerySourceCompletion<Result> {
    /// Only already owned live evidence can supply its original capability.
    pub fn live_receipt(&self) -> Option<&WorthQueryApplicationCommitReceipt> {
        match self {
            Self::Fresh { receipt, .. } | Self::Recovered { receipt, .. } => Some(receipt),
            Self::Recorded { .. } => None,
        }
    }
    pub fn recorded_receipt(
        &self,
    ) -> Option<
        &worth_query_execution::facade::primary_graph::WorthQueryRecoveredApplicationCommitReceipt,
    > {
        match self {
            Self::Recorded { receipt, .. } => Some(receipt),
            Self::Fresh { .. } | Self::Recovered { .. } => None,
        }
    }
}

/// Native progress returns custody, completion owns close, and terminal custody cannot advance.
pub enum WorthQuerySourceOnlyAdvance<Operation, Completed, Terminal> {
    Progress(Operation),
    Refused {
        operation: Operation,
        denial: WorthQuerySourceOnlyDenial,
    },
    Completed(Completed),
    Terminal(Terminal),
}

/// Native refusal returned alongside the retained operation for a fresh-authorized retry.
#[derive(Debug)]
pub enum WorthQuerySourceOnlyDenial {
    Original(worth_query_execution::publication_boundary::original_operation::WorthQueryOriginalOperationDenial),
    Execution(worth_query_execution::facade::application_contribution::WorthQueryAdvancementDenial),
    Mutation(WorthQueryApplicationRequestMutationDenial),
    Recovery(WorthQueryApplicationRecoveryRequestDenial),
    Cleanup(WorthQueryOperationCloseDenial),
    History(WorthQueryApplicationHistorySelectionDenial),
}

/// A descriptive native posture; it grants neither admission nor recovery authority.
#[derive(Debug, Eq, PartialEq)]
pub enum WorthQuerySourceOnlyPosture {
    Initial,
    ProductUnpublished,
    RecoveryPerformed,
    RetainedDeliveryPending,
    ProvedAborted,
    RetryableNoEffect,
    Indeterminate,
    Terminal,
}
impl<
        S: ApplicationSchema,
        I: ApplicationMutationIntent<S>,
        P: ApplicationProgramDefinition<S>,
        A,
        M,
    > WorthQuerySourceOnlyOperation<S, I, P, A, M>
{
    /// Abandons ordinary retry meaning while keeping the exact native cleanup authority alive.
    ///
    /// This performs no release, settlement, publication, or request admission. Native recovery
    /// records remain discoverable on the returned runtime; the returned cleanup collection
    /// retains actual failed managed-run custody that has no publication recovery record.
    /// The original ordinary operation cannot be resumed after this explicit handoff. Refused
    /// native cleanup retains its own recovery/cleanup handle. Final runtime destruction and
    /// crash durability are not guaranteed by this handoff.
    pub fn into_runtime_for_cleanup(
        self,
    ) -> (
        WorthQueryProgramApplicationRuntime<S, P>,
        WorthQueryOperationCleanup,
    ) {
        (self.admission.runtime, *self.cleanup)
    }

    /// Exact managed-run cleanup custody retained independently of business evidence.
    pub fn managed_cleanup_failures(
        &self,
    ) -> impl ExactSizeIterator<
        Item = &worth_query_execution::facade::primary_graph::WorthQueryMutationCleanupFailure,
    > {
        self.cleanup.managed_failures()
    }
    /// Exact completed native no-effect evidence retained for a fresh admitted attempt.
    pub fn native_retry_outcome(&self) -> Option<&NativeOutcome<S, I>> {
        match &*self.state {
            SourceState::<S, I>::RetryableNoEffect(outcome) => Some(outcome),
            _ => None,
        }
    }
    pub fn posture(&self) -> WorthQuerySourceOnlyPosture {
        match &*self.state {
            SourceState::<S, I>::Initial => WorthQuerySourceOnlyPosture::Initial,
            SourceState::<S, I>::RetryableNoEffect(_) => {
                WorthQuerySourceOnlyPosture::RetryableNoEffect
            }
            SourceState::<S, I>::Unpublished(_) => WorthQuerySourceOnlyPosture::ProductUnpublished,
            SourceState::<S, I>::Performed(_) => WorthQuerySourceOnlyPosture::RecoveryPerformed,
            SourceState::<S, I>::Keyed(WorthQueryApplicationUncommitted::Aborted) => {
                WorthQuerySourceOnlyPosture::ProvedAborted
            }
            SourceState::<S, I>::Keyed(_) => WorthQuerySourceOnlyPosture::Indeterminate,
            SourceState::<S, I>::UnresolvedAdvancement(_) => {
                WorthQuerySourceOnlyPosture::Indeterminate
            }
            SourceState::<S, I>::RetainedPending(_) => {
                WorthQuerySourceOnlyPosture::RetainedDeliveryPending
            }
            SourceState::<S, I>::Stopped(_) | SourceState::<S, I>::AdmissionStopped(_) => {
                WorthQuerySourceOnlyPosture::Terminal
            }
        }
    }
}

impl<S, I, P, A, Mode> WorthQuerySourceOnlyOperation<S, I, P, A, Mode>
where
    S: ApplicationSchema + 'static,
    I: ApplicationMutationIntent<S>,
    P: ApplicationProgramDefinition<S>,
    A: ApplicationAction<S, I::Binding>,
    Mode: WorthQuerySourceDeliveryMode,
{
    pub(super) fn construct(
        description: WorthQueryOperationDescription<S, I>,
        runtime: &WorthQueryProgramApplicationRuntime<S, P>,
    ) -> Result<
        Self,
        (
            WorthQueryOperationDescription<S, I>,
            WorthQueryOperationConstructionDenial,
        ),
    > {
        WorthQuerySourceOperationAdmission::construct(description, runtime)
            .map(Self::from_admission)
    }

    pub(super) fn from_admission(
        admission: WorthQuerySourceOperationAdmission<S, I, P, A, Mode>,
    ) -> Self {
        Self {
            admission: Box::new(admission),
            cleanup: Box::default(),
            state: Box::new(SourceState::<S, I>::Initial),
            keyed_terminal: None,
            guarded_abort: None,
        }
    }
}

impl<
        S: ApplicationSchema,
        I: ApplicationMutationIntent<S>,
        P: ApplicationProgramDefinition<S>,
        A,
        M,
    > WorthQuerySourceOnlyOperation<S, I, P, A, M>
{
    // The native state's completion slot remains the sole evidence owner through
    // delivery and completed wrappers; phase tags never duplicate its payload.
    pub(super) fn completion(
        &self,
    ) -> &WorthQuerySourceCompletion<<I::Binding as ApplicationMutationBinding<S>>::Result> {
        let SourceState::<S, I>::RetainedPending(evidence) = &*self.state else {
            unreachable!("completed source owns its native evidence")
        };
        evidence
    }

    fn complete(
        &mut self,
        evidence: WorthQuerySourceCompletion<<I::Binding as ApplicationMutationBinding<S>>::Result>,
    ) -> SourceStep {
        *self.state = SourceState::<S, I>::RetainedPending(evidence);
        SourceStep::Completed
    }

    pub(super) fn guarded_abort(&self) -> Option<&WorthQueryApplicationUncommitted> {
        self.guarded_abort.as_deref()
    }
    pub(super) fn record_unresolved_advancement(
        &mut self,
        denial:worth_query_execution::facade::application_contribution::WorthQueryAdvancementDenial,
    ) {
        self.state.record_unresolved_advancement(denial);
    }
}
#[cfg(test)]
#[path = "source_only_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;

worth_query_admission::query_denial_report!(
    WorthQuerySourceOnlyDenial, "query.operation.source_only", "The source-only operation was refused.",
    match {
        Self::Original(cause) => (from cause),
        Self::Execution(cause) => (from cause),
        Self::Mutation(cause) => (from cause),
        Self::Recovery(cause) => (from cause),
        Self::Cleanup(cause) => (from cause),
        Self::History(cause) => (from cause),
    }
);
