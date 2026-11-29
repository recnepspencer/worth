pub use std::num::NonZeroUsize;
pub use std::sync::Arc;
pub use std::time::Duration;
use worth_execution::time::{ControlledTime, TimeSampler};

pub use worth_query_host::facade::admission::authenticated_principal::WorthQueryRequestScope;
pub use worth_query_host::facade::admission::authentication_event::{
    install_authentication_event_owner, WorthQueryAuthenticationEventChallenge,
    WorthQueryAuthenticationEventFuture, WorthQueryAuthenticationEventPolicy,
    WorthQueryAuthenticationEventReuse, WorthQueryAuthenticationEventVerifier,
    WorthQueryAuthenticationEventVerifierFailure, WorthQueryInstalledAuthenticationEventOwner,
};
pub use worth_query_host::facade::domain::{
    WorthQueryClockSourceIdentity, WorthQueryInstalledApplicationSchema,
};

pub use super::super::operator_identity::{operator_identity, secondary_signer_identity};
pub use super::super::schema::DocumentRetentionSchema;

pub type CertificationAuthenticationClockSource = Arc<ControlledTime>;

pub struct CertificationAuthenticationVerifier;
impl WorthQueryAuthenticationEventVerifier for CertificationAuthenticationVerifier {
    type Credential = ();

    fn configuration_identity(&self) -> &str {
        "certification-workflow-approval-factor-v1"
    }

    fn verify<'a>(
        &'a self,
        (): Self::Credential,
        challenge: &'a WorthQueryAuthenticationEventChallenge,
        _scope: &'a WorthQueryRequestScope,
    ) -> WorthQueryAuthenticationEventFuture<'a> {
        Box::pin(async move {
            if ![
                operator_identity(),
                secondary_signer_identity(),
                super::super::operator_identity::reviewer_identity(),
            ]
            .contains(challenge.principal())
                || !matches!(
                    challenge.intent().purpose(),
                    "workflow-approval-signature" | "certification-account-login"
                )
                || *challenge.nonce() == [0; 32]
            {
                return Err(WorthQueryAuthenticationEventVerifierFailure::CredentialRejected);
            }
            Ok(())
        })
    }
}

pub type CertificationAuthenticationOwner = Arc<
    WorthQueryInstalledAuthenticationEventOwner<
        DocumentRetentionSchema,
        CertificationAuthenticationVerifier,
    >,
>;

pub fn install_certification_authentication(
    schema: &WorthQueryInstalledApplicationSchema<DocumentRetentionSchema>,
) -> CertificationAuthenticationOwner {
    install_certification_authentication_with_clock(schema).0
}

pub fn install_certification_authentication_with_clock<
    S: worth_query_host::facade::declaration::application_schema::ApplicationSchema,
>(
    schema: &WorthQueryInstalledApplicationSchema<S>,
) -> (
    Arc<WorthQueryInstalledAuthenticationEventOwner<S, CertificationAuthenticationVerifier>>,
    CertificationAuthenticationClockSource,
) {
    let clock = Arc::new(ControlledTime::at_unix_secs(0));
    let owner = Arc::new(
        install_authentication_event_owner::<S, _>(
            schema,
            Arc::new(TimeSampler::new(clock.clone())),
            WorthQueryClockSourceIdentity::declare("certification-workflow-authentication")
                .unwrap(),
            CertificationAuthenticationVerifier,
            WorthQueryAuthenticationEventPolicy::new(
                Duration::from_secs(60),
                WorthQueryAuthenticationEventReuse::SingleUse,
            )
            .unwrap(),
            NonZeroUsize::new(128).unwrap(),
        )
        .unwrap(),
    );
    (owner, clock)
}
