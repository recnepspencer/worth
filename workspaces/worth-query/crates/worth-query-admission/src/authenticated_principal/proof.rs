use std::marker::PhantomData;
use std::time::{Instant, SystemTime};

use worth_foundational::facade::HomeIncarnationDomain;

use worth_query_declaration::facade::application_schema::ApplicationSchemaBindingIdentity;
use worth_query_declaration::facade::authentication::WorthQueryExternalPrincipalIdentity;

use super::{
    WorthQueryAuthenticationAdapterIdentity, WorthQueryAuthenticationAudience,
    WorthQueryAuthenticationMethod, WorthQueryPrincipalAttribute,
};

/// Sealed proof that one admitted adapter authenticated an external identity.
///
/// This proof identifies an external principal only. It is not an application
/// principal, authorization decision, touched-graph authority, or execution
/// authority.
///
/// Direct field construction is not a consumer authority path:
///
/// ```compile_fail
/// use worth_query_admission::facade::authenticated_principal::
///     WorthQueryAuthenticatedExternalPrincipal;
///
/// let _ = WorthQueryAuthenticatedExternalPrincipal::<()> {
///     identity: todo!(),
///     audience: todo!(),
///     method: todo!(),
///     validated_at: todo!(),
///     expires_at: todo!(),
///     valid_until: todo!(),
///     adapter_identity: String::new(),
///     binding_identity: todo!(),
///     attributes: Vec::new(),
///     _schema: std::marker::PhantomData,
/// };
/// ```
///
/// Serialized data cannot mint the proof:
///
/// ```compile_fail
/// use worth_query_admission::facade::authenticated_principal::
///     WorthQueryAuthenticatedExternalPrincipal;
///
/// let _: WorthQueryAuthenticatedExternalPrincipal<()> =
///     serde_json::from_str("{}").unwrap();
/// ```
pub struct WorthQueryAuthenticatedExternalPrincipal<Schema> {
    identity: WorthQueryExternalPrincipalIdentity,
    audience: WorthQueryAuthenticationAudience,
    method: WorthQueryAuthenticationMethod,
    validated_at: SystemTime,
    expires_at: SystemTime,
    valid_until: Instant,
    clock: super::WorthQueryAdmissionClock,
    adapter_identity: WorthQueryAuthenticationAdapterIdentity,
    binding_identity: ApplicationSchemaBindingIdentity,
    attributes: Vec<WorthQueryPrincipalAttribute>,
    confinement: Option<HomeIncarnationDomain>,
    _schema: PhantomData<fn() -> Schema>,
}

// Retention preserves the original adapter proof and expiry. It grants no
// operation authority and never refreshes authentication.
impl<Schema> Clone for WorthQueryAuthenticatedExternalPrincipal<Schema> {
    fn clone(&self) -> Self {
        Self {
            identity: self.identity.clone(),
            audience: self.audience.clone(),
            method: self.method.clone(),
            validated_at: self.validated_at,
            expires_at: self.expires_at,
            valid_until: self.valid_until,
            clock: self.clock.clone(),
            adapter_identity: self.adapter_identity.clone(),
            binding_identity: self.binding_identity.clone(),
            attributes: self.attributes.clone(),
            confinement: self.confinement,
            _schema: PhantomData,
        }
    }
}

impl<Schema> WorthQueryAuthenticatedExternalPrincipal<Schema> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn mint(
        identity: WorthQueryExternalPrincipalIdentity,
        audience: WorthQueryAuthenticationAudience,
        method: WorthQueryAuthenticationMethod,
        validated_at: SystemTime,
        expires_at: SystemTime,
        valid_until: Instant,
        clock: super::WorthQueryAdmissionClock,
        adapter_identity: WorthQueryAuthenticationAdapterIdentity,
        binding_identity: ApplicationSchemaBindingIdentity,
        attributes: Vec<WorthQueryPrincipalAttribute>,
    ) -> Self {
        Self {
            identity,
            audience,
            method,
            validated_at,
            expires_at,
            valid_until,
            clock,
            adapter_identity,
            binding_identity,
            attributes,
            confinement: None,
            _schema: PhantomData,
        }
    }

    /// The same authentication acting as `identity` in one environment only.
    pub(super) fn confined_to(
        &self,
        identity: WorthQueryExternalPrincipalIdentity,
        environment: HomeIncarnationDomain,
    ) -> Self {
        Self {
            identity,
            confinement: Some(environment),
            ..self.clone()
        }
    }

    /// The one environment this principal may act in. `None` is unconfined.
    pub const fn confinement(&self) -> Option<HomeIncarnationDomain> {
        self.confinement
    }

    pub fn identity(&self) -> &WorthQueryExternalPrincipalIdentity {
        &self.identity
    }

    pub fn audience(&self) -> &WorthQueryAuthenticationAudience {
        &self.audience
    }

    pub fn method(&self) -> &WorthQueryAuthenticationMethod {
        &self.method
    }

    pub fn validated_at(&self) -> SystemTime {
        self.validated_at
    }

    pub fn expires_at(&self) -> SystemTime {
        self.expires_at
    }

    pub fn valid_until(&self) -> Instant {
        self.valid_until
    }

    pub const fn adapter_identity(&self) -> &WorthQueryAuthenticationAdapterIdentity {
        &self.adapter_identity
    }

    pub fn binding_identity(&self) -> &ApplicationSchemaBindingIdentity {
        &self.binding_identity
    }

    pub fn attributes(&self) -> &[WorthQueryPrincipalAttribute] {
        &self.attributes
    }

    pub fn clock(&self) -> &super::WorthQueryAdmissionClock {
        &self.clock
    }

    pub fn is_expired(&self) -> bool {
        self.clock.deadline_at(self.valid_until).is_elapsed()
    }
}

impl<Schema> std::fmt::Debug for WorthQueryAuthenticatedExternalPrincipal<Schema> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WorthQueryAuthenticatedExternalPrincipal")
            .field("identity", &self.identity)
            .field("audience", &self.audience)
            .field("method", &self.method)
            .field("validated_at", &self.validated_at)
            .field("expires_at", &self.expires_at)
            .field("adapter_identity", &self.adapter_identity)
            .field("binding_identity", &self.binding_identity)
            .field("attribute_count", &self.attributes.len())
            .finish_non_exhaustive()
    }
}
