use worth_query_decl::facade::application_schema::ApplicationSchema;
use worth_query_host::{
    facade::admission::authenticated_principal::{
        admit_synchronous_authentication_adapter, WorthQueryAdmittedAuthenticationAdapter,
        WorthQueryAuthenticatedExternalPrincipal, WorthQueryAuthenticationAdapterAdmission,
        WorthQueryAuthenticationAdapterAdmissionDenial, WorthQueryAuthenticationAdapterFailure,
        WorthQueryAuthenticationAudience, WorthQueryAuthenticationMethod,
        WorthQueryRequestInterruption, WorthQueryRequestScope,
        WorthQuerySynchronousAuthenticationAdapter, WorthQueryValidatedExternalPrincipal,
    },
    Home, InstallableProgram,
};

use super::{HttpAuthOutcome, HttpAuthParts, HttpAuthRefusal, HttpAuthenticator};
use crate::protocol::ProblemDetails;

pub struct HttpAuthentication<Schema> {
    verifier: Box<dyn HttpAuthenticator<Schema>>,
    audience: WorthQueryAuthenticationAudience,
    method: WorthQueryAuthenticationMethod,
}

impl<Schema: ApplicationSchema> HttpAuthentication<Schema> {
    pub fn new(
        verifier: impl HttpAuthenticator<Schema>,
        audience: WorthQueryAuthenticationAudience,
        method: WorthQueryAuthenticationMethod,
    ) -> Self {
        Self {
            verifier: Box::new(verifier),
            audience,
            method,
        }
    }

    pub(crate) fn admit<P: InstallableProgram<Schema = Schema>>(
        self,
        home: &Home<P>,
    ) -> Result<AdmittedHttpAuthentication<Schema>, WorthQueryAuthenticationAdapterAdmissionDenial>
    {
        let adapter = VerifiedHttpCredential(self.verifier.configuration_identity().to_owned());
        let proof = admit_synchronous_authentication_adapter(
            home.installed_schema(),
            WorthQueryAuthenticationAdapterAdmission::new(
                self.audience.clone(),
                self.method.clone(),
                home.clock().clone(),
            ),
            adapter,
        )?;
        Ok(AdmittedHttpAuthentication {
            authentication: self,
            proof,
        })
    }
}

struct VerifiedHttpCredential(String);

impl WorthQuerySynchronousAuthenticationAdapter for VerifiedHttpCredential {
    type Credential<'a> = WorthQueryValidatedExternalPrincipal;

    fn configuration_identity(&self) -> &str {
        &self.0
    }

    fn validate(
        &self,
        credential: Self::Credential<'_>,
        _scope: &WorthQueryRequestScope,
    ) -> Result<WorthQueryValidatedExternalPrincipal, WorthQueryAuthenticationAdapterFailure> {
        Ok(credential)
    }
}

pub(crate) struct AdmittedHttpAuthentication<Schema> {
    authentication: HttpAuthentication<Schema>,
    proof: WorthQueryAdmittedAuthenticationAdapter<Schema, VerifiedHttpCredential>,
}

impl<Schema: ApplicationSchema> AdmittedHttpAuthentication<Schema> {
    pub(crate) fn authenticate(
        &self,
        parts: HttpAuthParts<'_>,
        scope: &WorthQueryRequestScope,
    ) -> Result<Option<WorthQueryAuthenticatedExternalPrincipal<Schema>>, ProblemDetails> {
        check_interruption(scope)?;
        let auth = &self.authentication;
        let outcome = auth
            .verifier
            .authenticate(parts)
            .map_err(|denial| match denial {
                HttpAuthRefusal::InvalidCredential => ProblemDetails::unauthenticated(),
                HttpAuthRefusal::Unavailable => ProblemDetails::authentication_unavailable(),
                HttpAuthRefusal::KmsUnavailable => ProblemDetails::kms_unavailable(),
            })?;
        check_interruption(scope)?;

        let HttpAuthOutcome::Principal {
            identity,
            credential_expires_at,
        } = outcome
        else {
            return Ok(None);
        };
        let now = scope
            .clock()
            .sampler()
            .system_time()
            .map_err(|_| ProblemDetails::authentication_unavailable())?;
        let candidate = WorthQueryValidatedExternalPrincipal::new(
            identity,
            auth.audience.clone(),
            auth.method.clone(),
            now,
            credential_expires_at,
            Vec::new(),
        )
        .map_err(|_| ProblemDetails::unauthenticated())?;
        self.proof
            .authenticate_synchronously(candidate, scope)
            .map(Some)
            .map_err(|_| {
                check_interruption(scope)
                    .err()
                    .unwrap_or_else(ProblemDetails::unauthenticated)
            })
    }
}

pub(crate) fn check_interruption(scope: &WorthQueryRequestScope) -> Result<(), ProblemDetails> {
    match scope.interruption() {
        Some(WorthQueryRequestInterruption::Cancelled) => Err(ProblemDetails::cancelled()),
        Some(WorthQueryRequestInterruption::DeadlineExceeded) => Err(ProblemDetails::timeout()),
        None => Ok(()),
    }
}
