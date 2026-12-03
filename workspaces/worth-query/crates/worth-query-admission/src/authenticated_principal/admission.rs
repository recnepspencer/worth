use std::marker::PhantomData;

use worth_query_declaration::facade::application_schema::{
    ApplicationSchema, ApplicationSchemaBindingIdentity,
};
use worth_query_installation::facade::WorthQueryInstalledApplicationSchema;

use super::{
    adapter_identity::adapter_identity, WorthQueryAuthenticatedExternalPrincipal,
    WorthQueryAuthenticationAdapter, WorthQueryAuthenticationAdapterIdentity,
    WorthQueryAuthenticationAudience, WorthQueryAuthenticationDenial,
    WorthQueryAuthenticationDenialKind, WorthQueryAuthenticationMethod, WorthQueryRequestScope,
    WorthQuerySynchronousAuthenticationAdapter,
};

const MAX_CONFIGURATION_IDENTITY_BYTES: usize = 512;

pub struct WorthQueryAuthenticationAdapterAdmission {
    audience: WorthQueryAuthenticationAudience,
    method: WorthQueryAuthenticationMethod,
    clock: super::WorthQueryAdmissionClock,
}

impl WorthQueryAuthenticationAdapterAdmission {
    pub fn new(
        audience: WorthQueryAuthenticationAudience,
        method: WorthQueryAuthenticationMethod,
        clock: super::WorthQueryAdmissionClock,
    ) -> Self {
        Self {
            audience,
            method,
            clock,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryAuthenticationAdapterAdmissionDenial {
    InvalidConfigurationIdentity,
    CanonicalEntryBudgetExceeded,
    CanonicalEncodedByteBudgetExceeded,
    CanonicalDigestSlotRejected,
}

pub fn admit_authentication_adapter<Schema, Adapter>(
    schema: &WorthQueryInstalledApplicationSchema<Schema>,
    admission: WorthQueryAuthenticationAdapterAdmission,
    adapter: Adapter,
) -> Result<
    WorthQueryAdmittedAuthenticationAdapter<Schema, Adapter>,
    WorthQueryAuthenticationAdapterAdmissionDenial,
>
where
    Schema: ApplicationSchema,
    Adapter: WorthQueryAuthenticationAdapter,
{
    admit_adapter(schema, admission, adapter, Adapter::configuration_identity)
}

pub fn admit_synchronous_authentication_adapter<Schema, Adapter>(
    schema: &WorthQueryInstalledApplicationSchema<Schema>,
    admission: WorthQueryAuthenticationAdapterAdmission,
    adapter: Adapter,
) -> Result<
    WorthQueryAdmittedAuthenticationAdapter<Schema, Adapter>,
    WorthQueryAuthenticationAdapterAdmissionDenial,
>
where
    Schema: ApplicationSchema,
    Adapter: WorthQuerySynchronousAuthenticationAdapter,
{
    admit_adapter(schema, admission, adapter, Adapter::configuration_identity)
}

fn admit_adapter<Schema: ApplicationSchema, Adapter>(
    schema: &WorthQueryInstalledApplicationSchema<Schema>,
    admission: WorthQueryAuthenticationAdapterAdmission,
    adapter: Adapter,
    configuration: impl FnOnce(&Adapter) -> &str,
) -> Result<
    WorthQueryAdmittedAuthenticationAdapter<Schema, Adapter>,
    WorthQueryAuthenticationAdapterAdmissionDenial,
> {
    let configuration_identity = configuration(&adapter);
    if configuration_identity.is_empty()
        || configuration_identity.trim() != configuration_identity
        || configuration_identity.len() > MAX_CONFIGURATION_IDENTITY_BYTES
        || configuration_identity.chars().any(char::is_control)
    {
        return Err(WorthQueryAuthenticationAdapterAdmissionDenial::InvalidConfigurationIdentity);
    }
    let binding_identity = schema.binding_identity();
    let (digest, work) = schema
        .cached_authentication_adapter_identity(
            configuration_identity,
            admission.audience.as_str(),
            admission.method.as_str(),
            || {
                adapter_identity(
                    &binding_identity,
                    configuration_identity,
                    &admission.audience,
                    &admission.method,
                )
                .map(|id| (*id.digest(), id.canonical_work()))
            },
        )
        .map_err(|denial| match denial {
            worth_foundational::facade::CanonicalDigestDerivationDenial::EntryLimitExceeded {
                ..
            } => WorthQueryAuthenticationAdapterAdmissionDenial::CanonicalEntryBudgetExceeded,
            worth_foundational::facade::CanonicalDigestDerivationDenial::EncodedByteLimitExceeded {
                ..
            } => WorthQueryAuthenticationAdapterAdmissionDenial::CanonicalEncodedByteBudgetExceeded,
            _ => WorthQueryAuthenticationAdapterAdmissionDenial::CanonicalDigestSlotRejected,
        })?;
    let adapter_identity =
        WorthQueryAuthenticationAdapterIdentity::from_parts(digest, work);
    Ok(WorthQueryAdmittedAuthenticationAdapter {
        adapter,
        clock: admission.clock,
        audience: admission.audience,
        method: admission.method,
        adapter_identity,
        binding_identity,
        _schema: PhantomData,
    })
}

pub struct WorthQueryAdmittedAuthenticationAdapter<Schema, Adapter> {
    adapter: Adapter,
    audience: WorthQueryAuthenticationAudience,
    method: WorthQueryAuthenticationMethod,
    clock: super::WorthQueryAdmissionClock,
    adapter_identity: WorthQueryAuthenticationAdapterIdentity,
    binding_identity: ApplicationSchemaBindingIdentity,
    _schema: PhantomData<fn() -> Schema>,
}

impl<Schema, Adapter> WorthQueryAdmittedAuthenticationAdapter<Schema, Adapter>
where
    Adapter: WorthQueryAuthenticationAdapter,
{
    pub async fn authenticate(
        &self,
        credential: Adapter::Credential,
        scope: &WorthQueryRequestScope,
    ) -> Result<WorthQueryAuthenticatedExternalPrincipal<Schema>, WorthQueryAuthenticationDenial>
    {
        self.admit_scope(scope)?;
        let candidate = self
            .adapter
            .validate(credential, scope)
            .await
            .map_err(WorthQueryAuthenticationDenial::adapter_failed)?;
        if let Some(interruption) = scope.interruption() {
            return Err(WorthQueryAuthenticationDenial::interrupted(interruption));
        }
        self.admit_candidate(candidate)
    }
}

impl<Schema, Adapter: WorthQuerySynchronousAuthenticationAdapter>
    WorthQueryAdmittedAuthenticationAdapter<Schema, Adapter>
{
    pub fn authenticate_synchronously(
        &self,
        credential: Adapter::Credential<'_>,
        scope: &WorthQueryRequestScope,
    ) -> Result<WorthQueryAuthenticatedExternalPrincipal<Schema>, WorthQueryAuthenticationDenial>
    {
        self.admit_scope(scope)?;
        let candidate = self
            .adapter
            .validate(credential, scope)
            .map_err(WorthQueryAuthenticationDenial::adapter_failed)?;
        if let Some(interruption) = scope.interruption() {
            return Err(WorthQueryAuthenticationDenial::interrupted(interruption));
        }
        self.admit_candidate(candidate)
    }
}

impl<Schema, Adapter> WorthQueryAdmittedAuthenticationAdapter<Schema, Adapter> {
    /// Returns the admitted protocol adapter without exposing proof-minting authority.
    pub fn adapter(&self) -> &Adapter {
        &self.adapter
    }

    /// Refuses a scope on another clock, or one already cancelled or past its deadline.
    pub(super) fn admit_scope(
        &self,
        scope: &WorthQueryRequestScope,
    ) -> Result<(), WorthQueryAuthenticationDenial> {
        if !self.clock.same_clock(scope.clock()) {
            return Err(WorthQueryAuthenticationDenial::new(
                WorthQueryAuthenticationDenialKind::ForeignClock,
            ));
        }
        match scope.interruption() {
            Some(interruption) => Err(WorthQueryAuthenticationDenial::interrupted(interruption)),
            None => Ok(()),
        }
    }

    pub(super) fn clock(&self) -> &super::WorthQueryAdmissionClock {
        &self.clock
    }

    pub(super) fn admit_candidate(
        &self,
        candidate: super::WorthQueryValidatedExternalPrincipal,
    ) -> Result<WorthQueryAuthenticatedExternalPrincipal<Schema>, WorthQueryAuthenticationDenial>
    {
        if candidate.audience() != &self.audience {
            return Err(WorthQueryAuthenticationDenial::new(
                WorthQueryAuthenticationDenialKind::AudienceMismatch,
            ));
        }
        if candidate.method() != &self.method {
            return Err(WorthQueryAuthenticationDenial::new(
                WorthQueryAuthenticationDenialKind::MethodMismatch,
            ));
        }
        let monotonic_now = self.clock.now();
        let wall_now = self.clock.sampler().system_time().map_err(|cause| {
            WorthQueryAuthenticationDenial::new(
                WorthQueryAuthenticationDenialKind::ClockUnavailable(cause),
            )
        })?;
        if candidate.validated_at() > wall_now {
            return Err(WorthQueryAuthenticationDenial::new(
                WorthQueryAuthenticationDenialKind::ValidationTimeInFuture,
            ));
        }
        let remaining = candidate
            .expires_at()
            .duration_since(wall_now)
            .map_err(|_| {
                WorthQueryAuthenticationDenial::new(WorthQueryAuthenticationDenialKind::Expired)
            })?;
        if remaining.is_zero() {
            return Err(WorthQueryAuthenticationDenial::new(
                WorthQueryAuthenticationDenialKind::Expired,
            ));
        }
        let valid_until = monotonic_now.checked_add(remaining).ok_or_else(|| {
            WorthQueryAuthenticationDenial::new(WorthQueryAuthenticationDenialKind::Expired)
        })?;
        if self.clock.deadline_at(valid_until).is_elapsed() {
            return Err(WorthQueryAuthenticationDenial::new(
                WorthQueryAuthenticationDenialKind::Expired,
            ));
        }
        let (identity, audience, method, validated_at, expires_at, attributes) =
            candidate.into_parts();
        Ok(WorthQueryAuthenticatedExternalPrincipal::mint(
            identity,
            audience,
            method,
            validated_at,
            expires_at,
            valid_until,
            self.clock.clone(),
            self.adapter_identity.clone(),
            self.binding_identity.clone(),
            attributes,
        ))
    }

    pub const fn adapter_identity(&self) -> &WorthQueryAuthenticationAdapterIdentity {
        &self.adapter_identity
    }
}

impl<Schema, Adapter> std::fmt::Debug for WorthQueryAdmittedAuthenticationAdapter<Schema, Adapter> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WorthQueryAdmittedAuthenticationAdapter")
            .field("audience", &self.audience)
            .field("method", &self.method)
            .field("adapter_identity", &self.adapter_identity)
            .field("binding_identity", &self.binding_identity)
            .finish_non_exhaustive()
    }
}

crate::query_denial_report!(WorthQueryAuthenticationAdapterAdmissionDenial, denial => {
    use crate::query_denial_description as description;
    match denial {
        Self::InvalidConfigurationIdentity => description!(
            "query.admission.authentication_adapter_admission.invalid_configuration_identity",
            InvalidInput,
            "Authentication adapter admission: invalid configuration identity.",
        ),
        Self::CanonicalEntryBudgetExceeded => description!(
            "query.admission.authentication_adapter_admission.canonical_entry_budget_exceeded",
            Exhausted,
            "Authentication adapter admission: canonical entry budget exceeded.",
        ),
        Self::CanonicalEncodedByteBudgetExceeded => description!(
            "query.admission.authentication_adapter_admission.canonical_encoded_byte_budget_exceeded",
            Exhausted,
            "Authentication adapter admission: canonical encoded byte budget exceeded.",
        ),
        Self::CanonicalDigestSlotRejected => description!(
            "query.admission.authentication_adapter_admission.canonical_digest_slot_rejected",
            Authorization,
            "Authentication adapter admission: canonical digest slot rejected.",
        ),
    }
});

impl std::error::Error for WorthQueryAuthenticationAdapterAdmissionDenial {}
