use std::{
    collections::BTreeMap,
    marker::PhantomData,
    time::{Duration, SystemTime},
};

use worth_http::facade::{
    HttpAuthOutcome, HttpAuthParts, HttpAuthRefusal, HttpAuthenticator, MtlsSpiffe,
};
use worth_query_decl::facade::{
    application_schema::ApplicationSchema, authentication::WorthQueryExternalPrincipalIdentity,
};
use x509_parser::parse_x509_certificate;

/// Resolves an explicitly configured SPIFFE SAN to a Query external identity.
/// The HTTP authentication adapter admits that identity for its installed schema.
pub struct MtlsPrincipalMapper<Schema> {
    configuration_identity: String,
    principals: BTreeMap<String, WorthQueryExternalPrincipalIdentity>,
    schema: PhantomData<fn() -> Schema>,
}

impl<Schema> MtlsPrincipalMapper<Schema> {
    pub fn new(
        configuration_identity: String,
        principals: BTreeMap<String, WorthQueryExternalPrincipalIdentity>,
    ) -> Self {
        Self {
            configuration_identity,
            principals,
            schema: PhantomData,
        }
    }
}

impl<Schema: ApplicationSchema> HttpAuthenticator<Schema> for MtlsPrincipalMapper<Schema> {
    fn configuration_identity(&self) -> &str {
        &self.configuration_identity
    }

    fn authenticate(&self, parts: HttpAuthParts<'_>) -> Result<HttpAuthOutcome, HttpAuthRefusal> {
        let invalid = HttpAuthRefusal::InvalidCredential;
        let uri = MtlsSpiffe::extract(&parts)?.ok_or(invalid)?;
        let identity = self.principals.get(uri).ok_or(invalid)?.clone();
        let leaf = parts
            .peer_tls_cert_chain
            .and_then(|chain| chain.first())
            .ok_or(invalid)?;
        let (_, certificate) = parse_x509_certificate(leaf.as_ref()).map_err(|_| invalid)?;
        let expiry =
            u64::try_from(certificate.validity().not_after.timestamp()).map_err(|_| invalid)?;
        let credential_expires_at = SystemTime::UNIX_EPOCH
            .checked_add(Duration::from_secs(expiry))
            .ok_or(invalid)?;
        Ok(HttpAuthOutcome::Principal {
            identity,
            credential_expires_at,
        })
    }
}
