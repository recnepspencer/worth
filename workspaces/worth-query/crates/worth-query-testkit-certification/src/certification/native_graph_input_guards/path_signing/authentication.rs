//! The ordinary public owner authenticates each actual prepared signing intent.
pub use super::super::{operator_identity::operator_identity, schema::Schema, world::App};
pub use std::{num::NonZeroUsize, sync::Arc, time::Duration};
pub use worth_query_host::facade::{
    admission::{authenticated_principal::WorthQueryRequestScope, authentication_event::*},
    application_installation::WorthQueryProgramOwner,
    domain::*,
};
pub struct Verifier;
impl WorthQueryAuthenticationEventVerifier for Verifier {
    type Credential = &'static str;
    fn configuration_identity(&self) -> &'static str {
        "signed-path-verifier.v1"
    }
    fn verify<'a>(
        &'a self,
        credential: &'static str,
        challenge: &'a WorthQueryAuthenticationEventChallenge,
        _: &'a WorthQueryRequestScope,
    ) -> WorthQueryAuthenticationEventFuture<'a> {
        Box::pin(async move {
            if credential == "verify"
                && challenge.principal() == &operator_identity()
                && challenge.intent().purpose() == "path-verification"
            {
                Ok(())
            } else {
                Err(WorthQueryAuthenticationEventVerifierFailure::CredentialRejected)
            }
        })
    }
}
pub type Owner = WorthQueryInstalledAuthenticationEventOwner<Schema, Verifier>;
pub fn install(app: &mut App) -> Arc<Owner> {
    let owner = Arc::new(
        install_authentication_event_owner::<Schema, _>(
            app.installed_schema(),
            worth_execution::time::system_time_sampler().clone(),
            WorthQueryClockSourceIdentity::declare("signed-path-clock").unwrap(),
            Verifier,
            WorthQueryAuthenticationEventPolicy::new(
                Duration::from_secs(60),
                WorthQueryAuthenticationEventReuse::SingleUse,
            )
            .unwrap(),
            NonZeroUsize::new(16).unwrap(),
        )
        .unwrap(),
    );
    app.install_signing_owner(*app.owned_revision(), owner.signing_owner())
        .unwrap();
    owner
}
