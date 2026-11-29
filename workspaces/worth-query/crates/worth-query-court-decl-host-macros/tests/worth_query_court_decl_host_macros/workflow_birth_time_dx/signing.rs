//! The authentication-event owner a workflow Home requires for approvals.
//! This workflow has no approval node, so its verifier accepts no factor;
//! it exists only to give `retain_workflow_spec` its signing owner.
use std::num::NonZeroUsize;
use std::sync::Arc;
use std::time::Duration;

use worth_query_host::facade::admission::authenticated_principal::WorthQueryRequestScope;
use worth_query_host::facade::admission::authentication_event::{
    install_authentication_event_owner, WorthQueryAuthenticationEventChallenge,
    WorthQueryAuthenticationEventFuture, WorthQueryAuthenticationEventPolicy,
    WorthQueryAuthenticationEventReuse, WorthQueryAuthenticationEventVerifier,
    WorthQueryAuthenticationEventVerifierFailure, WorthQueryInstalledAuthenticationEventOwner,
};
use worth_query_host::facade::domain::{
    WorthQueryClockSourceIdentity, WorthQueryInstalledApplicationSchema,
};

use super::schema::BirthSchema;

/// Accepts no credential: nothing in this workflow is signed.
pub struct NoFactor;
impl WorthQueryAuthenticationEventVerifier for NoFactor {
    type Credential = ();

    fn configuration_identity(&self) -> &str {
        "workflow-birth-time-no-factor-v1"
    }

    fn verify<'a>(
        &'a self,
        (): Self::Credential,
        _challenge: &'a WorthQueryAuthenticationEventChallenge,
        _scope: &'a WorthQueryRequestScope,
    ) -> WorthQueryAuthenticationEventFuture<'a> {
        Box::pin(async { Err(WorthQueryAuthenticationEventVerifierFailure::CredentialRejected) })
    }
}

pub type SigningOwner = Arc<WorthQueryInstalledAuthenticationEventOwner<BirthSchema, NoFactor>>;

pub fn install(schema: &WorthQueryInstalledApplicationSchema<BirthSchema>) -> SigningOwner {
    Arc::new(
        install_authentication_event_owner::<BirthSchema, _>(
            schema,
            worth_query_host::facade::primary_graph::WorthQueryRuntimeClock::system()
                .sampler()
                .clone(),
            WorthQueryClockSourceIdentity::declare("workflow-birth-time-signing").unwrap(),
            NoFactor,
            WorthQueryAuthenticationEventPolicy::new(
                Duration::from_secs(60),
                WorthQueryAuthenticationEventReuse::SingleUse,
            )
            .unwrap(),
            NonZeroUsize::new(16).unwrap(),
        )
        .expect("the signing owner installs"),
    )
}
