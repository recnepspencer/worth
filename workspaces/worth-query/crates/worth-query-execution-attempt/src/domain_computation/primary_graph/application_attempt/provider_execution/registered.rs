use crate::domain_computation::authorization::WorthQueryAdmittedOperation;
use crate::domain_computation::primary_graph::application_attempt::provider_binding::WorthQueryProviderRegistrationInspectionPermit;
use crate::domain_computation::primary_graph::application_attempt::provider_binding::WorthQueryRegisteredProviderAttemptSeal;
use crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationIdempotencyBinding;
use crate::domain_computation::primary_graph::provider::WorthQueryPrimaryGraphProvider;
use crate::domain_computation::primary_graph::CommitAuthorityBindingExt;

pub struct WorthQueryRegisteredProviderAttempt<'run> {
    staged: crate::domain_computation::WorthQuerySessionBoundReadsAndEffects<'run>,

    steps: std::sync::Arc<[crate::domain_computation::WorthQueryProvisionalEffectStep]>,
    dispatch_outbox:
        Option<crate::domain_computation::application_aftermath::WorthQueryDispatchOutboxRecord>,
}

pub struct WorthQueryProviderAttemptRegistrationContext<'a, Schema, Operation, Input, Scope> {
    admission: &'a crate::domain_computation::primary_graph::WorthQueryAdmittedApplicationOperation<
        Schema,
        Operation,
        Input,
        Scope,
    >,
    core: ProviderAttemptRegistrationContextCore<'a>,
}

pub(crate) struct ProviderAttemptRegistrationContextCore<'a> {
    pub(crate) provider: &'a std::sync::Arc<WorthQueryPrimaryGraphProvider>,
    pub(crate) admission: &'a WorthQueryAdmittedOperation,
    pub(crate) idempotency: WorthQueryApplicationIdempotencyBinding,
    original_authority: std::sync::Arc<
        crate::domain_computation::primary_graph::WorthQueryApplicationCommitAuthorityBinding,
    >,
    pub(crate) outcome_identity: crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationCommitOutcomeIdentity,
    pub(crate) aftermath_causality: Option<
        &'a crate::domain_computation::application_aftermath::WorthQueryPendingAftermathCausality,
    >,
}

impl ProviderAttemptRegistrationContextCore<'_> {
    pub(crate) fn retain_original_authority(
        &self,
    ) -> std::sync::Arc<
        crate::domain_computation::primary_graph::WorthQueryApplicationCommitAuthorityBinding,
    > {
        std::sync::Arc::clone(&self.original_authority)
    }
}

impl<'a, Schema, Operation, Input, Scope>
    WorthQueryProviderAttemptRegistrationContext<'a, Schema, Operation, Input, Scope>
{
    pub fn new(
        provider: &'a std::sync::Arc<WorthQueryPrimaryGraphProvider>,
        admission: &'a crate::domain_computation::primary_graph::WorthQueryAdmittedApplicationOperation<
            Schema,
            Operation,
            Input,
            Scope,
        >,
        idempotency: WorthQueryApplicationIdempotencyBinding,
        outcome_identity: crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationCommitOutcomeIdentity,
        aftermath_causality: Option<
            &'a crate::domain_computation::application_aftermath::WorthQueryPendingAftermathCausality,
        >,
    ) -> Self
    where
        Input: Clone + Send + Sync + 'static,
    {
        Self {
            admission,
            core: ProviderAttemptRegistrationContextCore {
            provider,
            admission: admission.reentry_parts().0,
            idempotency,
            original_authority: std::sync::Arc::new(
                crate::domain_computation::primary_graph::WorthQueryApplicationCommitAuthorityBinding::from_admission(
                    admission, idempotency,
                ),
            ),
            outcome_identity,
            aftermath_causality,
            },
        }
    }

    pub(crate) fn into_registration_core(self) -> ProviderAttemptRegistrationContextCore<'a> {
        self.core
    }

    pub const fn provider(
        &self,
        _permit: &WorthQueryProviderRegistrationInspectionPermit,
    ) -> &std::sync::Arc<WorthQueryPrimaryGraphProvider> {
        self.core.provider
    }

    pub const fn admission(
        &self,
        _permit: &WorthQueryProviderRegistrationInspectionPermit,
    ) -> &crate::domain_computation::primary_graph::WorthQueryAdmittedApplicationOperation<
        Schema,
        Operation,
        Input,
        Scope,
    > {
        self.admission
    }

    pub const fn idempotency(
        &self,
        _permit: &WorthQueryProviderRegistrationInspectionPermit,
    ) -> WorthQueryApplicationIdempotencyBinding {
        self.core.idempotency
    }

    pub const fn outcome_identity(
        &self,
        _permit: &WorthQueryProviderRegistrationInspectionPermit,
    ) -> crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationCommitOutcomeIdentity{
        self.core.outcome_identity
    }

    pub fn original_authority(
        &self,
        _permit: &WorthQueryProviderRegistrationInspectionPermit,
    ) -> std::sync::Arc<
        crate::domain_computation::primary_graph::WorthQueryApplicationCommitAuthorityBinding,
    > {
        self.core.retain_original_authority()
    }

    pub const fn aftermath_causality(
        &self,
        _permit: &WorthQueryProviderRegistrationInspectionPermit,
    ) -> Option<
        &crate::domain_computation::application_aftermath::WorthQueryPendingAftermathCausality,
    > {
        self.core.aftermath_causality
    }
}

impl<'run> WorthQueryRegisteredProviderAttempt<'run> {
    pub fn from_registration(
        _seal: WorthQueryRegisteredProviderAttemptSeal,
        staged: crate::domain_computation::WorthQuerySessionBoundReadsAndEffects<'run>,

        steps: std::sync::Arc<[crate::domain_computation::WorthQueryProvisionalEffectStep]>,
        dispatch_outbox: Option<
            crate::domain_computation::application_aftermath::WorthQueryDispatchOutboxRecord,
        >,
    ) -> Self {
        Self {
            staged,

            steps,
            dispatch_outbox,
        }
    }
    pub fn into_parts(
        self,
    ) -> (
        crate::domain_computation::WorthQuerySessionBoundReadsAndEffects<'run>,
        std::sync::Arc<[crate::domain_computation::WorthQueryProvisionalEffectStep]>,
        Option<crate::domain_computation::application_aftermath::WorthQueryDispatchOutboxRecord>,
    ) {
        (self.staged, self.steps, self.dispatch_outbox)
    }

    pub fn staged_ref(
        &self,
    ) -> &crate::domain_computation::WorthQuerySessionBoundReadsAndEffects<'run> {
        &self.staged
    }

    pub fn steps_ref(
        &self,
    ) -> &std::sync::Arc<[crate::domain_computation::WorthQueryProvisionalEffectStep]> {
        &self.steps
    }

    pub fn dispatch_outbox_ref(
        &self,
    ) -> Option<&crate::domain_computation::application_aftermath::WorthQueryDispatchOutboxRecord>
    {
        self.dispatch_outbox.as_ref()
    }
}

mod court_doors_for_test;
