//! Signing owner required by workflow registration in the transfer court.
use std::num::NonZeroUsize;
use std::sync::Arc;
use std::time::Duration;

use worth_query_host::facade::admission::authenticated_principal::WorthQueryRequestScope;
use worth_query_host::facade::admission::authentication_event::{
    install_authentication_event_owner, WorthQueryAuthenticationEventChallenge,
    WorthQueryAuthenticationEventFuture, WorthQueryAuthenticationEventPolicy,
    WorthQueryAuthenticationEventReuse, WorthQueryAuthenticationEventVerifier,
    WorthQueryInstalledAuthenticationEventOwner,
};
use worth_query_host::facade::domain::{
    WorthQueryClockSourceIdentity, WorthQueryInstalledApplicationSchema,
};

use super::schema::TransferSchema;

pub struct TestSigner;
impl WorthQueryAuthenticationEventVerifier for TestSigner {
    type Credential = ();

    fn configuration_identity(&self) -> &str {
        "rooted-subject-transfer-signer-v1"
    }

    fn verify<'a>(
        &'a self,
        (): Self::Credential,
        _challenge: &'a WorthQueryAuthenticationEventChallenge,
        _scope: &'a WorthQueryRequestScope,
    ) -> WorthQueryAuthenticationEventFuture<'a> {
        Box::pin(async { Ok(()) })
    }
}

pub type SigningOwner =
    Arc<WorthQueryInstalledAuthenticationEventOwner<TransferSchema, TestSigner>>;

pub fn install(schema: &WorthQueryInstalledApplicationSchema<TransferSchema>) -> SigningOwner {
    Arc::new(
        install_authentication_event_owner::<TransferSchema, _>(
            schema,
            worth_query_host::facade::primary_graph::WorthQueryRuntimeClock::system()
                .sampler()
                .clone(),
            WorthQueryClockSourceIdentity::declare("rooted-subject-transfer-signing").unwrap(),
            TestSigner,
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
