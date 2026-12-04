//! Nominal admission callbacks for Publication's authored edit stages.

use std::sync::Arc;
use worth_query_admission::facade::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal;
use worth_query_declaration::facade::application_operation::{
    ApplicationEditEnvelopeKey, ApplicationEncodedInput,
    ApplicationMutationBinding,
};
use worth_query_execution_query::facade::domain_computation::primary_graph::application_contribution::authored_edit as inner;
use worth_query_installation::facade::ApplicationSchema;

use {
    crate::domain_computation::primary_graph::{
        WorthQueryOutputDemandDenial, WorthQueryOutputDemandDenialKind,
        WorthQueryPrimaryGraphApplicationRuntime,
    },
    worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase,
};

pub use inner::AuthoredEditStageContext as AuthoredStageDiscoveryContext;
pub use inner::{
    order_authored_stages, stage_admission_refusal, with_resolved_edit_envelope,
    AuthoredEditStageAdmission, AuthoredEnvelopeResolution, AuthoredEnvelopeResolutionDenial,
    AuthoredStageDiscovery, AuthoredStageExecutionCause, AuthoredStageExecutionDenial,
    AuthoredStageImage, AuthoredStageRun, AuthoredStageRunSlot, CapturedAuthoredEditStage,
    DeclaredEditDependency, DeclaredEditOrderRefusal, DeclaredEditParticipant,
    DeclaredEditReadScope, DeclaredEditScopeCycle, DeclaredEditStage, DeclaredQueryRead,
    RetainedAuthoredStageResult, UnseenAuthoredEnvelope,
};

pub struct AuthoredEditStageContext<'a, 'run, 'phase, S> {
    phase: &'run WorthQueryAdvancementPhase<'phase>,
    application: &'a WorthQueryPrimaryGraphApplicationRuntime<S>,
}

impl<'a, S> AuthoredEditStageContext<'a, '_, '_, S> {
    pub fn phase(&self) -> &WorthQueryAdvancementPhase<'_> {
        self.phase
    }

    pub fn application(&self) -> &'a WorthQueryPrimaryGraphApplicationRuntime<S> {
        self.application
    }
}

fn adapt_admit<S, B>(
    admit: impl Fn(
            &AuthoredEditStageContext<'_, '_, '_, S>,
        ) -> Result<AuthoredEditStageAdmission<S, B>, WorthQueryOutputDemandDenial>
        + Send
        + Sync
        + 'static,
) -> impl Fn(
    &inner::AuthoredEditStageContext<'_, '_, '_, S>,
) -> Result<AuthoredEditStageAdmission<S, B>, WorthQueryOutputDemandDenial>
       + Send
       + Sync
       + 'static
where
    S: ApplicationSchema,
    B: ApplicationMutationBinding<S>,
{
    move |context| {
        let application = context
            .outer_application()
            .and_then(|any| any.downcast_ref::<WorthQueryPrimaryGraphApplicationRuntime<S>>())
            .ok_or_else(|| {
                WorthQueryOutputDemandDenial::new(
                    WorthQueryOutputDemandDenialKind::ForeignSource,
                    "missing outer application runtime for authored edit stage",
                )
            })?;
        admit(&AuthoredEditStageContext {
            phase: context.phase(),
            application,
        })
    }
}

/// Adapts the publication callback to Query's stage executor. The resulting
/// stage and the envelope's stage storage are both owned by Query.
pub trait AuthoredEditStageCapture<S: ApplicationSchema>: Sized {
    #[allow(clippy::too_many_arguments)]
    fn capture<B>(
        access: &crate::publication_boundary::WorthQueryProgramPublicationAccess,
        phase: &WorthQueryAdvancementPhase<'_>,
        application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
        key: Arc<ApplicationEditEnvelopeKey<B::IdempotencyKey>>,
        input: ApplicationEncodedInput<B::InputBinding>,
        ordinal: usize,
        principal: WorthQueryAuthenticatedExternalPrincipal<S>,
        admit: impl Fn(
                &AuthoredEditStageContext<'_, '_, '_, S>,
            )
                -> Result<AuthoredEditStageAdmission<S, B>, WorthQueryOutputDemandDenial>
            + Send
            + Sync
            + 'static,
        result: AuthoredStageRunSlot<B::Result, B::Denial>,
    ) -> Result<Self, WorthQueryOutputDemandDenial>
    where
        B: ApplicationMutationBinding<S>,
        B::Input: Clone + Send + Sync,
        B::IdempotencyKey: Send + Sync,
        B::Result: Send,
        B::Denial: Send;

    #[allow(clippy::too_many_arguments)]
    fn capture_admitted<B>(
        access: &crate::publication_boundary::WorthQueryProgramPublicationAccess,
        application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
        key: Arc<ApplicationEditEnvelopeKey<B::IdempotencyKey>>,
        input: ApplicationEncodedInput<B::InputBinding>,
        ordinal: usize,
        principal: WorthQueryAuthenticatedExternalPrincipal<S>,
        admitted: AuthoredEditStageAdmission<S, B>,
        admit: impl Fn(
                &AuthoredEditStageContext<'_, '_, '_, S>,
            )
                -> Result<AuthoredEditStageAdmission<S, B>, WorthQueryOutputDemandDenial>
            + Send
            + Sync
            + 'static,
        result: AuthoredStageRunSlot<B::Result, B::Denial>,
    ) -> Result<Self, WorthQueryOutputDemandDenial>
    where
        B: ApplicationMutationBinding<S>,
        B::Input: Clone + Send + Sync,
        B::IdempotencyKey: Send + Sync,
        B::Result: Send,
        B::Denial: Send;
}

impl<S: ApplicationSchema> AuthoredEditStageCapture<S> for CapturedAuthoredEditStage<S> {
    #[allow(clippy::too_many_arguments)]
    fn capture<B>(
        access: &crate::publication_boundary::WorthQueryProgramPublicationAccess,
        phase: &WorthQueryAdvancementPhase<'_>,
        application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
        key: Arc<ApplicationEditEnvelopeKey<B::IdempotencyKey>>,
        input: ApplicationEncodedInput<B::InputBinding>,
        ordinal: usize,
        principal: WorthQueryAuthenticatedExternalPrincipal<S>,
        admit: impl Fn(
                &AuthoredEditStageContext<'_, '_, '_, S>,
            )
                -> Result<AuthoredEditStageAdmission<S, B>, WorthQueryOutputDemandDenial>
            + Send
            + Sync
            + 'static,
        result: AuthoredStageRunSlot<B::Result, B::Denial>,
    ) -> Result<Self, WorthQueryOutputDemandDenial>
    where
        B: ApplicationMutationBinding<S>,
        B::Input: Clone + Send + Sync,
        B::IdempotencyKey: Send + Sync,
        B::Result: Send,
        B::Denial: Send,
    {
        inner::CapturedAuthoredEditStage::capture_with::<B>(
            access,
            phase,
            application,
            key,
            input,
            ordinal,
            principal,
            adapt_admit(admit),
            result,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn capture_admitted<B>(
        access: &crate::publication_boundary::WorthQueryProgramPublicationAccess,
        application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
        key: Arc<ApplicationEditEnvelopeKey<B::IdempotencyKey>>,
        input: ApplicationEncodedInput<B::InputBinding>,
        ordinal: usize,
        principal: WorthQueryAuthenticatedExternalPrincipal<S>,
        admitted: AuthoredEditStageAdmission<S, B>,
        admit: impl Fn(
                &AuthoredEditStageContext<'_, '_, '_, S>,
            )
                -> Result<AuthoredEditStageAdmission<S, B>, WorthQueryOutputDemandDenial>
            + Send
            + Sync
            + 'static,
        result: AuthoredStageRunSlot<B::Result, B::Denial>,
    ) -> Result<Self, WorthQueryOutputDemandDenial>
    where
        B: ApplicationMutationBinding<S>,
        B::Input: Clone + Send + Sync,
        B::IdempotencyKey: Send + Sync,
        B::Result: Send,
        B::Denial: Send,
    {
        inner::CapturedAuthoredEditStage::capture_admitted_with::<B>(
            access,
            application,
            key,
            input,
            ordinal,
            principal,
            admitted,
            adapt_admit(admit),
            result,
        )
    }
}
