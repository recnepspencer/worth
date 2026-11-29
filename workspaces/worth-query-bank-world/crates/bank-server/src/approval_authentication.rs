//! Bank workflow approval signatures use the installed factor and runtime time sampler.

use std::num::NonZeroUsize;
use std::sync::Arc;
use std::time::Duration;

use worth_query_host::facade::primary_graph::WorthQueryRuntimeClock;

use bank_domain::schema::BankSchema;
use worth_query_host::facade::admission::authenticated_principal::WorthQueryRequestScope;
use worth_query_host::facade::admission::authentication_event::{
    install_authentication_event_owner, WorthQueryAuthenticationEventChallenge,
    WorthQueryAuthenticationEventDenial, WorthQueryAuthenticationEventFuture,
    WorthQueryAuthenticationEventPolicy, WorthQueryAuthenticationEventReuse,
    WorthQueryAuthenticationEventVerifier, WorthQueryAuthenticationEventVerifierFailure,
    WorthQueryInstalledAuthenticationEventOwner,
};
use worth_query_host::facade::domain::{
    WorthQueryClockSourceIdentity, WorthQueryInstalledApplicationSchema,
};

/// Opaque input for the installed factor. Bank never interprets or records it.
pub struct BankApprovalCredential(Vec<u8>);

impl BankApprovalCredential {
    pub fn new(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl std::fmt::Debug for BankApprovalCredential {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("BankApprovalCredential([REDACTED])")
    }
}

/// A host supplied factor verifies the owner-issued challenge using the credential.
/// The default installation denies every approval until one is supplied.
pub struct BankApprovalAuthenticationConfiguration {
    verifier: Arc<dyn WorthQueryAuthenticationEventVerifier<Credential = BankApprovalCredential>>,
}

impl BankApprovalAuthenticationConfiguration {
    pub fn new(
        verifier: impl WorthQueryAuthenticationEventVerifier<Credential = BankApprovalCredential>,
    ) -> Self {
        Self {
            verifier: Arc::new(verifier),
        }
    }

    /// Install an explicit configuration that rejects every approval credential.
    pub fn denying() -> Self {
        Self::new(DenyApprovalVerifier)
    }
}

struct DenyApprovalVerifier;

impl WorthQueryAuthenticationEventVerifier for DenyApprovalVerifier {
    type Credential = BankApprovalCredential;

    fn configuration_identity(&self) -> &str {
        "bank.workflow-approval.unconfigured.v1"
    }

    fn verify<'a>(
        &'a self,
        _credential: Self::Credential,
        _challenge: &'a WorthQueryAuthenticationEventChallenge,
        _scope: &'a WorthQueryRequestScope,
    ) -> WorthQueryAuthenticationEventFuture<'a> {
        Box::pin(async { Err(WorthQueryAuthenticationEventVerifierFailure::CredentialRejected) })
    }
}

pub struct BankApprovalVerifier(
    Arc<dyn WorthQueryAuthenticationEventVerifier<Credential = BankApprovalCredential>>,
);

impl WorthQueryAuthenticationEventVerifier for BankApprovalVerifier {
    type Credential = BankApprovalCredential;

    fn configuration_identity(&self) -> &str {
        self.0.configuration_identity()
    }

    fn verify<'a>(
        &'a self,
        credential: Self::Credential,
        challenge: &'a WorthQueryAuthenticationEventChallenge,
        scope: &'a WorthQueryRequestScope,
    ) -> WorthQueryAuthenticationEventFuture<'a> {
        self.0.verify(credential, challenge, scope)
    }
}

pub type BankApprovalAuthenticationOwner =
    Arc<WorthQueryInstalledAuthenticationEventOwner<BankSchema, BankApprovalVerifier>>;

pub fn install_approval_authentication(
    schema: &WorthQueryInstalledApplicationSchema<BankSchema>,
    configuration: BankApprovalAuthenticationConfiguration,
    clock: &WorthQueryRuntimeClock,
) -> Result<BankApprovalAuthenticationOwner, WorthQueryAuthenticationEventDenial> {
    let policy = WorthQueryAuthenticationEventPolicy::new(
        Duration::from_secs(60),
        WorthQueryAuthenticationEventReuse::SingleUse,
    )
    .expect("the fixed approval event policy is valid");
    install_authentication_event_owner::<BankSchema, _>(
        schema,
        clock.sampler().clone(),
        WorthQueryClockSourceIdentity::declare("bank-workflow-approval-monotonic")
            .expect("the installed source identity is valid"),
        BankApprovalVerifier(configuration.verifier),
        policy,
        NonZeroUsize::new(128).expect("approval event capacity is nonzero"),
    )
    .map(Arc::new)
}
