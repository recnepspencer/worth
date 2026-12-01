//! Completed and terminal source custody have close, never another execution entrance.
use super::*;

#[must_use = "source completion does not discharge cleanup"]
/// Completed source evidence with retained native cleanup custody; close may refuse and return this owner.
pub struct WorthQueryCompletedSourceOperation<S, I, P, A, M>
where
    S: ApplicationSchema,
    I: ApplicationMutationIntent<S>,
    P: ApplicationProgramDefinition<S>,
{
    // The operation's one evidence slot releases before its retained runtime.
    pub(in crate::application_entry) operation: WorthQuerySourceOnlyOperation<S, I, P, A, M>,
}
#[must_use = "retain terminal evidence and close its remaining cleanup"]
/// Native terminal custody cannot be advanced.
/// ```compile_fail,E0599
/// use worth_query_publication::facade::application_entry::*;
/// use worth_query_declaration::facade::{application_schema::ApplicationSchema, application_operation::ApplicationMutationIntent, application_program::ApplicationProgramDefinition};
/// fn cannot_advance<S: ApplicationSchema + 'static, I: ApplicationMutationIntent<S>, P: ApplicationProgramDefinition<S>, A, M>(terminal: WorthQueryTerminalSourceOperation<S, I, P, A, M>, request: &WorthQueryApplicationRequest<'_, '_, '_, S>) {
///     terminal.advance(request);
/// }
/// ```
/// Terminal observation remains a lawful counterpart.
/// ```
/// use worth_query_publication::facade::application_entry::*;
/// use worth_query_declaration::facade::{application_schema::ApplicationSchema, application_operation::ApplicationMutationIntent, application_program::ApplicationProgramDefinition};
/// fn observe<S: ApplicationSchema + 'static, I: ApplicationMutationIntent<S>, P: ApplicationProgramDefinition<S>, A, M>(terminal: WorthQueryTerminalSourceOperation<S, I, P, A, M>) {
///     let _ = terminal.native_outcome();
/// }
/// ```
pub struct WorthQueryTerminalSourceOperation<S, I, P, A, M>
where
    S: ApplicationSchema,
    I: ApplicationMutationIntent<S>,
    P: ApplicationProgramDefinition<S>,
{
    pub(in crate::application_entry) operation: WorthQuerySourceOnlyOperation<S, I, P, A, M>,
}
/// The exact native evidence a closed terminal source operation stopped with.
pub enum WorthQueryTerminalSourceEvidence<S: ApplicationSchema, I: ApplicationMutationIntent<S>> {
    /// The native mutation outcome, including a business `DomainDenied`.
    Outcome(NativeOutcome<S, I>),
    /// The pinned source moved before admission; no business effect occurred.
    AdmissionStopped(WorthQueryApplicationRequestMutationDenial),
    /// Keyed resolution settled the original without a live outcome.
    Keyed(worth_query_execution::facade::primary_graph::WorthQueryApplicationIdempotencyResolution),
}
/// Formats whenever the binding's `Denial` and `Result` do; the schema and
/// intent types themselves need not implement `Debug`.
impl<S, I> std::fmt::Debug for WorthQueryTerminalSourceEvidence<S, I>
where
    S: ApplicationSchema,
    I: ApplicationMutationIntent<S>,
    NativeOutcome<S, I>: std::fmt::Debug,
{
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Outcome(outcome) => f.debug_tuple("Outcome").field(outcome).finish(),
            Self::AdmissionStopped(denial) => {
                f.debug_tuple("AdmissionStopped").field(denial).finish()
            }
            Self::Keyed(resolution) => f.debug_tuple("Keyed").field(resolution).finish(),
        }
    }
}
impl<S, I, P, A, M> WorthQueryCompletedSourceOperation<S, I, P, A, M>
where
    S: ApplicationSchema + 'static,
    I: ApplicationMutationIntent<S>,
    P: ApplicationProgramDefinition<S>,
{
    pub fn evidence(
        &self,
    ) -> &WorthQuerySourceCompletion<<I::Binding as ApplicationMutationBinding<S>>::Result> {
        self.operation.completion()
    }

    /// Descriptive identity of the retained durable original, if one has been recorded.
    /// Grants no admission or discharge authority.
    pub fn original_identity(
        &self,
    ) -> Option<worth_foundational::facade::ProgramSupportObligationIdentity> {
        self.operation.original_identity()
    }

    /// Descriptive check for whether this completed owner holds an undischarged durable original.
    pub fn has_durable_original(&self) -> bool {
        self.original_identity().is_some()
    }

    /// Borrows the exact immutable input encoded for this completed operation.
    /// This is data correspondence, not current read permission or authority to
    /// publish again. A transport must authorize disclosure separately. Recovered
    /// completion retains the same original input; it does not reconstruct it.
    pub fn original_input(&self) -> &<I::Binding as ApplicationMutationBinding<S>>::Input {
        self.operation
            .admission
            .description
            .encoded_input
            .as_ref()
            .expect("completed native operation admitted its frozen input")
            .input()
    }
    /// Close this original by its native owner after its fork's reader lease has ended.
    pub fn close_expired_fork_original(
        operation: WorthQueryExpiredForkOriginal<Self>,
        settlement: &WorthQueryExpiredForkOriginalSettlement<'_, S>,
    ) -> WorthQueryExpiredForkOriginalClose<Self> {
        match settlement.close_request_for(operation.owner.original_identity()) {
            Ok(request) => operation
                .owner
                .close(request)
                .map(WorthQueryExpiredForkOriginal::new)
                .map_err(|(owner, cause)| {
                    (
                        WorthQueryExpiredForkOriginal::new(owner),
                        settlement_report(&cause),
                    )
                }),
            Err(cause) => Err((operation, settlement_report(&cause))),
        }
    }

    pub fn close(
        mut self,
        request: &WorthQueryApplicationRequest<'_, '_, '_, S>,
    ) -> Result<WorthQueryClosedOperation, (Self, WorthQueryOperationCloseDenial)> {
        match self.operation.close_cleanup(request) {
            Ok(closed) => Ok(closed),
            Err(denial) => Err((self, denial)),
        }
    }

    /// Releases native cleanup before transferring the original completion evidence.
    /// Refusal returns this owner with its receipt and performed-change witness intact.
    /// The borrowed evidence accessor cannot transfer a performed witness.
    /// ```compile_fail,E0596
    /// use worth_query_publication::facade::application_entry::*;
    /// use worth_query_declaration::facade::{application_schema::ApplicationSchema,application_operation::ApplicationMutationIntent,application_program::ApplicationProgramDefinition};
    /// fn borrowed<S:ApplicationSchema+'static,I:ApplicationMutationIntent<S>,P:ApplicationProgramDefinition<S>,A,M>(done:WorthQueryCompletedSourceOperation<S,I,P,A,M>) {
    ///     if let WorthQuerySourceCompletion::Fresh { receipt, .. }=done.evidence() { let _=receipt.take_performed_relational_product_change(); }
    /// }
    /// ```
    /// Lawful close supplies the actual owned counterpart.
    /// ```
    /// use worth_query_publication::facade::application_entry::*;
    /// use worth_query_declaration::facade::{application_schema::ApplicationSchema,application_operation::ApplicationMutationIntent,application_program::ApplicationProgramDefinition};
    /// fn transfer<S:ApplicationSchema+'static,I:ApplicationMutationIntent<S>,P:ApplicationProgramDefinition<S>,A,M>(done:WorthQueryCompletedSourceOperation<S,I,P,A,M>,request:&WorthQueryApplicationRequest<'_,'_,'_,S>) {
    ///     if let Ok((_closed,WorthQuerySourceCompletion::Fresh { mut receipt, .. }))=done.close_with_evidence(request) { let _=receipt.take_performed_relational_product_change(); }
    /// }
    /// ```
    pub fn close_with_evidence(
        mut self,
        request: &WorthQueryApplicationRequest<'_, '_, '_, S>,
    ) -> Result<
        (
            WorthQueryClosedOperation,
            WorthQuerySourceCompletion<<I::Binding as ApplicationMutationBinding<S>>::Result>,
        ),
        (Self, WorthQueryOperationCloseDenial),
    > {
        match self.operation.close_cleanup(request) {
            Ok(closed) => {
                let SourceState::<S, I>::RetainedPending(evidence) = *self.operation.state else {
                    unreachable!("completed source owns its native evidence")
                };
                Ok((closed, evidence))
            }
            Err(denial) => Err((self, denial)),
        }
    }
}
impl<S, I, P, A, M> WorthQueryTerminalSourceOperation<S, I, P, A, M>
where
    S: ApplicationSchema + 'static,
    I: ApplicationMutationIntent<S>,
    P: ApplicationProgramDefinition<S>,
{
    /// Exact managed-run cleanup custody retained independently of business evidence.
    pub fn managed_cleanup_failures(
        &self,
    ) -> impl ExactSizeIterator<
        Item = &worth_query_execution::facade::primary_graph::WorthQueryMutationCleanupFailure,
    > {
        self.operation.cleanup.managed_failures()
    }
    /// Cleanup discharge retains this terminal and does not settle its business outcome.
    pub fn release_cleanup(
        &mut self,
        request: &WorthQueryApplicationRequest<'_, '_, '_, S>,
    ) -> Result<WorthQueryOperationCleanupReceipt, WorthQueryOperationCloseDenial> {
        self.operation.release_cleanup(request)
    }
    pub fn native_outcome(&self) -> Option<&NativeOutcome<S, I>> {
        match &*self.operation.state {
            SourceState::<S, I>::Stopped(outcome) => Some(outcome),
            _ => None,
        }
    }
    /// Exact native preparation refusal retained without a manufactured commit outcome.
    pub fn native_admission_denial(&self) -> Option<&WorthQueryApplicationRequestMutationDenial> {
        match &*self.operation.state {
            SourceState::<S, I>::AdmissionStopped(denial) => Some(denial),
            _ => None,
        }
    }
    pub fn native_keyed_resolution(
        &self,
    ) -> Option<
        &worth_query_execution::facade::primary_graph::WorthQueryApplicationIdempotencyResolution,
    > {
        self.operation.keyed_terminal.as_deref()
    }
    /// Descriptive identity of the retained durable original, if one has been recorded.
    /// Grants no admission or discharge authority.
    pub fn original_identity(
        &self,
    ) -> Option<worth_foundational::facade::ProgramSupportObligationIdentity> {
        self.operation.original_identity()
    }

    /// Descriptive check for whether this terminal owner holds an undischarged durable original.
    pub fn has_durable_original(&self) -> bool {
        self.original_identity().is_some()
    }

    /// Close this original by its native owner after its fork's reader lease has ended.
    pub fn close_expired_fork_original(
        operation: WorthQueryExpiredForkOriginal<Self>,
        settlement: &WorthQueryExpiredForkOriginalSettlement<'_, S>,
    ) -> WorthQueryExpiredForkOriginalClose<Self> {
        match settlement.close_request_for(operation.owner.original_identity()) {
            Ok(request) => operation
                .owner
                .close(request)
                .map(WorthQueryExpiredForkOriginal::new)
                .map_err(|(owner, cause)| {
                    (
                        WorthQueryExpiredForkOriginal::new(owner),
                        settlement_report(&cause),
                    )
                }),
            Err(cause) => Err((operation, settlement_report(&cause))),
        }
    }

    pub fn close(
        mut self,
        request: &WorthQueryApplicationRequest<'_, '_, '_, S>,
    ) -> Result<WorthQueryClosedOperation, (Self, WorthQueryOperationCloseDenial)> {
        self.close_in_place(request)
            .map_err(|denial| (self, denial))
    }

    /// Closes like [`Self::close`], then transfers the exact evidence that
    /// stopped this operation. Refusal returns this owner with that evidence.
    pub fn close_with_evidence(
        mut self,
        request: &WorthQueryApplicationRequest<'_, '_, '_, S>,
    ) -> Result<
        (
            WorthQueryClosedOperation,
            WorthQueryTerminalSourceEvidence<S, I>,
        ),
        (Self, WorthQueryOperationCloseDenial),
    > {
        let closed = match self.close_in_place(request) {
            Ok(closed) => closed,
            Err(denial) => return Err((self, denial)),
        };
        let evidence = match (self.operation.keyed_terminal.take(), *self.operation.state) {
            (Some(resolution), SourceState::<S, I>::Initial) => {
                WorthQueryTerminalSourceEvidence::Keyed(*resolution)
            }
            (None, SourceState::<S, I>::Stopped(outcome)) => {
                WorthQueryTerminalSourceEvidence::Outcome(outcome)
            }
            (None, SourceState::<S, I>::AdmissionStopped(denial)) => {
                WorthQueryTerminalSourceEvidence::AdmissionStopped(denial)
            }
            _ => unreachable!("closable terminal custody owns its stopping evidence"),
        };
        Ok((closed, evidence))
    }

    pub(in crate::application_entry::operation) fn close_in_place(
        &mut self,
        request: &WorthQueryApplicationRequest<'_, '_, '_, S>,
    ) -> Result<WorthQueryClosedOperation, WorthQueryOperationCloseDenial> {
        if !native_posture::can_close::<S, I>(&self.operation.state) {
            return Err(WorthQueryOperationCloseDenial::NativeObligationRetained);
        }
        self.operation.close_cleanup(request)
    }
}
impl<S, I, P, A, M> WorthQuerySourceOnlyOperation<S, I, P, A, M>
where
    S: ApplicationSchema + 'static,
    I: ApplicationMutationIntent<S>,
    P: ApplicationProgramDefinition<S>,
{
    /// Closes unexecuted or proven retryable no-effect custody; native recovery obligations remain owned.
    pub fn close(
        mut self,
        request: &WorthQueryApplicationRequest<'_, '_, '_, S>,
    ) -> Result<WorthQueryClosedOperation, (Self, WorthQueryOperationCloseDenial)> {
        self.close_in_place(request)
            .map_err(|denial| (self, denial))
    }

    /// Closes strictly unexecuted (`Initial`) custody without running the handler.
    ///
    /// Post-handler states (including `RetryableNoEffect`) and native recovery obligations refuse
    /// with [`WorthQueryOperationCloseDenial::NativeObligationRetained`] and return `self` intact;
    /// callers holding a proven no-effect attempt can still close it explicitly via [`Self::close`].
    pub fn close_unexecuted(
        mut self,
        request: &WorthQueryApplicationRequest<'_, '_, '_, S>,
    ) -> Result<WorthQueryClosedOperation, (Self, WorthQueryOperationCloseDenial)> {
        if !matches!(&*self.state, SourceState::<S, I>::Initial)
            || !native_posture::can_close::<S, I>(&self.state)
        {
            return Err((
                self,
                WorthQueryOperationCloseDenial::NativeObligationRetained,
            ));
        }
        match self.close_cleanup(request) {
            Ok(closed) => Ok(closed),
            Err(denial) => Err((self, denial)),
        }
    }

    pub(in crate::application_entry::operation) fn close_in_place(
        &mut self,
        request: &WorthQueryApplicationRequest<'_, '_, '_, S>,
    ) -> Result<WorthQueryClosedOperation, WorthQueryOperationCloseDenial> {
        if !matches!(
            &*self.state,
            SourceState::<S, I>::Initial | SourceState::<S, I>::RetryableNoEffect(_)
        ) || !native_posture::can_close::<S, I>(&self.state)
        {
            return Err(WorthQueryOperationCloseDenial::NativeObligationRetained);
        }
        self.close_cleanup(request)
    }

    pub(in crate::application_entry::operation) fn close_cleanup(
        &mut self,
        request: &WorthQueryApplicationRequest<'_, '_, '_, S>,
    ) -> Result<WorthQueryClosedOperation, WorthQueryOperationCloseDenial> {
        let cleanup = self.release_cleanup(request)?;
        if let Err(cause) = self.admission.description.discharge_original(request) {
            self.cleanup.retain_release_receipt(cleanup);
            return Err(cause);
        }
        Ok(WorthQueryClosedOperation::from_cleanup(cleanup))
    }

    /// Discharges this cleanup collection only; original business evidence stays owned.
    pub fn release_cleanup(
        &mut self,
        request: &WorthQueryApplicationRequest<'_, '_, '_, S>,
    ) -> Result<WorthQueryOperationCleanupReceipt, WorthQueryOperationCloseDenial> {
        let runtime = self.admission.runtime.runtime();
        if !std::ptr::eq(runtime, request.application)
            || self.admission.description.branch != request.branch
        {
            return Err(WorthQueryOperationCloseDenial::FreshRequestMismatch);
        }
        runtime
            .with_application_advancement(request.scope, |phase| {
                self.cleanup.close_in_advancement(&phase, runtime)
            })
            .map_err(WorthQueryOperationCloseDenial::Execution)?
    }
}
