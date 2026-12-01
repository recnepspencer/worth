//! Host loans admission for exactly one durable original and its native delivery owner.
use super::*;
mod advance;
pub use advance::WorthQueryExpiredForkOriginalAdvance;
use worth_execution::report::{DiagnosticDetail, OperatorReport, Reportable};
use worth_foundational::facade::{ProgramSupportObligationIdentity, ValueDecodeBounds};
use worth_query_declaration::facade::{
    application_operation::ApplicationMutationSourceExpectation,
    application_query::ApplicationQueryBinding,
    application_schema::ApplicationStructuredValueBinding,
};
use worth_query_execution::facade::primary_graph::WorthQueryApplicationProjection;

/// A fresh loan for an existing original in an expired fork. Only its exact
/// native delivery owner can perform work with this authority.
pub struct WorthQueryExpiredForkOriginalSettlement<'call, S> {
    identity: ProgramSupportObligationIdentity,
    request: &'call WorthQueryApplicationRequest<'call, 'call, 'call, S>,
}

/// An exact original's native owner, without a reusable fork selector.
///
/// ```compile_fail,E0616
/// use worth_query_publication::facade::host_integration::WorthQueryExpiredForkOriginal;
/// fn extract<O>(custody: WorthQueryExpiredForkOriginal<O>) -> O {
///     custody.owner
/// }
/// ```
#[must_use = "a retained original still owns native custody"]
pub struct WorthQueryExpiredForkOriginal<Owner> {
    pub(in crate::application_entry::operation) owner: Owner,
}

/// Close preserves native evidence without exposing the expired branch selector.
pub type WorthQueryExpiredForkOriginalClose<Owner> = Result<
    WorthQueryExpiredForkOriginal<WorthQueryClosedOperation>,
    (WorthQueryExpiredForkOriginal<Owner>, OperatorReport),
>;

pub(in crate::application_entry::operation) fn settlement_report(
    cause: &impl Reportable,
) -> OperatorReport {
    cause.to_operator_report(DiagnosticDetail::Standard)
}

impl WorthQueryExpiredForkOriginal<WorthQueryClosedOperation> {
    pub fn retired_component_count(&self) -> usize {
        self.owner.retired_component_count()
    }
}

impl<Owner> WorthQueryExpiredForkOriginal<Owner> {
    pub(in crate::application_entry::operation) fn new(owner: Owner) -> Self {
        Self { owner }
    }
}

impl<S: ApplicationSchema + 'static, I: ApplicationMutationIntent<S>>
    WorthQueryExpiredForkOriginal<WorthQueryOperationDescription<S, I>>
{
    /// Retain the owner for the original's declared delivery.
    pub fn retain_operation<P, A>(self, runtime: &WorthQueryProgramApplicationRuntime<S, P>)
    -> Result<
        WorthQueryExpiredForkOriginal<<<A::Delivery as worth_query_declaration::facade::application_program::ApplicationActionDelivery<S, I::Binding>>::Mode as WorthQueryOperationModeFactory<S, I, P, A>>::Operation>,
        (Self, OperatorReport),
    >
    where
        P: ApplicationProgramDefinition<S>,
        A: ApplicationAction<S, I::Binding>,
        <A::Delivery as worth_query_declaration::facade::application_program::ApplicationActionDelivery<S, I::Binding>>::Mode:
            WorthQueryOperationModeFactory<S, I, P, A>,
{
        self.owner
            .retain_operation::<P, A>(runtime)
            .map(WorthQueryExpiredForkOriginal::new)
            .map_err(|(owner, cause)| (Self::new(owner), settlement_report(&cause)))
    }
}

/// Host calls after checking the recorded forker, elapsed reader lease and
/// whole-product disclosure under the fork's grant ceiling.
pub fn open_expired_fork_settlement<'call, S: ApplicationSchema, P>(
    identity: ProgramSupportObligationIdentity,
    request: &'call WorthQueryApplicationRequest<'call, 'call, 'call, S>,
    runtime: &WorthQueryProgramApplicationRuntime<S, P>,
) -> Result<WorthQueryExpiredForkOriginalSettlement<'call, S>, WorthQueryOriginalOperationDenial> {
    WorthQueryOriginalOperation::require_retained(identity, request, runtime)?;
    Ok(WorthQueryExpiredForkOriginalSettlement { identity, request })
}

impl<'call, S: ApplicationSchema + 'static> WorthQueryExpiredForkOriginalSettlement<'call, S> {
    pub(in crate::application_entry::operation) fn request_for(
        &self,
        actual: Option<ProgramSupportObligationIdentity>,
    ) -> Result<
        &WorthQueryApplicationRequest<'call, 'call, 'call, S>,
        WorthQueryOriginalOperationDenial,
    > {
        if actual == Some(self.identity) {
            Ok(self.request)
        } else {
            Err(WorthQueryOriginalOperationDenial::OwnershipMaterialUnavailable)
        }
    }

    pub(in crate::application_entry::operation) fn close_request_for(
        &self,
        actual: Option<ProgramSupportObligationIdentity>,
    ) -> Result<&WorthQueryApplicationRequest<'call, 'call, 'call, S>, WorthQueryOperationCloseDenial>
    {
        self.request_for(actual)
            .map_err(|cause| WorthQueryOperationCloseDenial::Original(Box::new(cause)))
    }

    /// Withdraw a journaled original with proof that it published no effect.
    /// The journal checks its position and discharges in one turn.
    pub fn withdraw_no_effect<P>(
        self,
        runtime: &WorthQueryProgramApplicationRuntime<S, P>,
    ) -> Result<bool, WorthQueryOriginalOperationDenial> {
        WorthQueryOriginalOperation::withdraw_recorded_no_effect(
            self.identity,
            self.request,
            runtime,
        )
    }

    /// Reconstruct an unpinned original. Its installed action selects the
    /// delivery owner when the description is retained.
    pub fn readmit<I, P, A>(
        &self,
        runtime: &WorthQueryProgramApplicationRuntime<S, P>,
        bounds: ValueDecodeBounds,
    ) -> Result<WorthQueryExpiredForkOriginal<WorthQueryOperationDescription<S, I>>, OperatorReport>
    where
        I: ApplicationMutationIntent<S> + serde::Serialize + serde::de::DeserializeOwned + Clone,
        I::Binding: ApplicationMutationBinding<S, Input = I>,
        <I::Binding as ApplicationMutationBinding<S>>::IdempotencyKey: serde::de::DeserializeOwned,
        P: ApplicationProgramDefinition<S>,
        A: ApplicationAction<S, I::Binding>,
    {
        WorthQueryOriginalOperation::readmit_native::<S, I, P, A>(
            self.identity,
            self.request,
            runtime,
            bounds,
        )
        .map(WorthQueryExpiredForkOriginal::new)
        .map_err(|cause| settlement_report(&cause))
    }

    /// Reconstruct an original using its exact recorded historical query source.
    pub fn readmit_with_query<I, P, A, Q>(
        &self,
        runtime: &WorthQueryProgramApplicationRuntime<S, P>,
        bounds: ValueDecodeBounds,
    ) -> Result<WorthQueryExpiredForkOriginal<WorthQueryOperationDescription<S, I>>, OperatorReport>
    where
        I: ApplicationMutationIntent<S> + serde::Serialize + serde::de::DeserializeOwned + Clone,
        I::Binding: ApplicationMutationBinding<S, Input = I>,
        <I::Binding as ApplicationMutationBinding<S>>::SourceExpectation:
            ApplicationMutationSourceExpectation<S, Query = Q::Query>,
        <I::Binding as ApplicationMutationBinding<S>>::IdempotencyKey: serde::de::DeserializeOwned,
        P: ApplicationProgramDefinition<S>,
        A: ApplicationAction<S, I::Binding>,
        Q: ApplicationQueryBinding<S>,
        <Q::ResultBinding as ApplicationStructuredValueBinding>::Value:
            WorthQueryApplicationProjection<S, Q::Query> + 'static,
    {
        WorthQueryOriginalOperation::readmit_native_with_source::<S, I, P, A, Q>(
            self.identity,
            self.request,
            runtime,
            bounds,
        )
        .map(WorthQueryExpiredForkOriginal::new)
        .map_err(|cause| settlement_report(&cause))
    }
}
