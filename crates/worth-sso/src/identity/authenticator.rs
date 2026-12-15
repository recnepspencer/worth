use super::revocation::RevocationView;
use crate::{codec::TokenVerifier, Error};
use http::{header::AUTHORIZATION, HeaderMap};
use worth_http::{AuthenticatedCaller, HttpAuthenticator};
use worth_query_host::Timestamp;

/// Admits requests and streams that carry one bearer access token of a
/// session family still active. Made by
/// [`IdentityHome::authenticator`](crate::IdentityHome::authenticator).
#[derive(Clone, Debug)]
pub struct SsoAuthenticator {
    tokens: TokenVerifier,
    revocations: RevocationView,
}

impl SsoAuthenticator {
    pub(crate) fn new(tokens: TokenVerifier, revocations: RevocationView) -> Self {
        Self {
            tokens,
            revocations,
        }
    }

    /// What [`HttpAuthenticator::authenticate`] decides, with the reason for
    /// a refusal. Log the reason; a remote caller learns only `401`.
    pub fn verify(
        &self,
        headers: &HeaderMap,
        now: Timestamp,
    ) -> Result<AuthenticatedCaller, Error> {
        let claims = self.tokens.verify(bearer(headers)?, now)?;
        if !self.revocations.admits(claims.session_id, now)? {
            return Err(Error::FamilyRevoked);
        }
        Ok(AuthenticatedCaller {
            principal_key: claims.principal_key,
            purpose: claims.purpose,
            session_id: Some(claims.session_id),
            expires_at: Some(claims.expires_at),
        })
    }
}

impl HttpAuthenticator for SsoAuthenticator {
    fn authenticate(&self, headers: &HeaderMap, now: Timestamp) -> Option<AuthenticatedCaller> {
        self.verify(headers, now).ok()
    }

    /// Every caller this type admits has a session and an expiry, so one
    /// without either is not active. A family ended since admission closes
    /// the caller's streams.
    fn is_session_active(&self, caller: &AuthenticatedCaller, now: Timestamp) -> bool {
        caller.expires_at.is_some_and(|at| now < at)
            && caller
                .session_id
                .is_some_and(|session| self.revocations.is_active(&session, now))
    }
}

/// The token of the only `Authorization` header. A second header is refused
/// rather than chosen between.
fn bearer(headers: &HeaderMap) -> Result<&str, Error> {
    let mut values = headers.get_all(AUTHORIZATION).iter();
    let (Some(value), None) = (values.next(), values.next()) else {
        return Err(Error::MissingCredential);
    };
    match value.to_str().ok().and_then(|text| text.split_once(' ')) {
        Some((scheme, token)) if scheme.eq_ignore_ascii_case("bearer") => Ok(token),
        _ => Err(Error::MissingCredential),
    }
}
