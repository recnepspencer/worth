use super::revocation::{Login, RevocationView};
use crate::{codec::TokenVerifier, policy::TokenPolicy, Error, FederatedRevocationCache, KeyId};
use http::{header::AUTHORIZATION, HeaderMap};
use worth_http::{AuthenticatedCaller, CredentialStanding, HttpAuthenticator};
use worth_query_host::Timestamp;

/// Admits requests and streams that carry one bearer access token of a
/// session still active. Made by
/// [`IdentityHome::authenticator`](crate::IdentityHome::authenticator) in
/// the identity home's process, or by
/// [`federated_to_identity_home`](Self::federated_to_identity_home) in an
/// App Home that follows its revocation watermark.
#[derive(Clone, Debug)]
pub struct SsoAuthenticator(Admission);

#[derive(Clone, Debug)]
enum Admission {
    Local {
        tokens: TokenVerifier,
        revocations: RevocationView,
    },
    Federated {
        cache: FederatedRevocationCache,
        policy: TokenPolicy,
        audience: Box<str>,
    },
}

impl SsoAuthenticator {
    pub(crate) fn new(tokens: TokenVerifier, revocations: RevocationView) -> Self {
        Self(Admission::Local {
            tokens,
            revocations,
        })
    }

    /// Admits tokens for `audience` under `policy` that the keys `cache`
    /// pins sign and its revocations do not end. Nothing is admitted, and
    /// every stream closes, from the instant `cache` grows staler than its
    /// policy allows until a fresh delta reaches it.
    pub fn federated_to_identity_home(
        cache: FederatedRevocationCache,
        policy: TokenPolicy,
        audience: &str,
    ) -> Self {
        Self(Admission::Federated {
            cache,
            policy,
            audience: audience.into(),
        })
    }

    /// What [`HttpAuthenticator::authenticate`] decides, with the reason for
    /// a refusal. Log the reason; a remote caller learns only `401`.
    pub fn verify(
        &self,
        headers: &HeaderMap,
        now: Timestamp,
    ) -> Result<AuthenticatedCaller, Error> {
        let token = bearer(headers)?;
        let (claims, key) = match &self.0 {
            Admission::Local {
                tokens,
                revocations,
            } => {
                let claims = tokens.verify(token, now)?;
                if !revocations.admits(Login::Bearer(&claims), now)? {
                    return Err(Error::FamilyRevoked);
                }
                (claims, None)
            }
            Admission::Federated {
                cache,
                policy,
                audience,
            } => {
                let (claims, key) = cache.admit(token, *policy, audience, now)?;
                (claims, Some(key))
            }
        };
        let standing = key.map(|key: KeyId| CredentialStanding {
            key_id: key.to_bytes(),
            signed_out_by: claims.signed_out_by().into(),
            sign_outs: claims.sign_outs,
        });
        Ok(AuthenticatedCaller {
            principal_key: claims.principal_key,
            purpose: claims.purpose,
            session_id: Some(claims.session_id),
            expires_at: Some(claims.expires_at),
            standing,
        })
    }
}

impl HttpAuthenticator for SsoAuthenticator {
    fn authenticate(&self, headers: &HeaderMap, now: Timestamp) -> Option<AuthenticatedCaller> {
        self.verify(headers, now).ok()
    }

    /// Every caller this type admits has a session and an expiry, so one
    /// without either is not active. A session ended since admission, or
    /// a federated cache gone stale, closes the caller's streams.
    fn is_session_active(&self, caller: &AuthenticatedCaller, now: Timestamp) -> bool {
        match &self.0 {
            Admission::Local { revocations, .. } => {
                caller.expires_at.is_some_and(|at| now < at)
                    && caller
                        .session_id
                        .is_some_and(|session| revocations.is_active(&session, now))
            }
            Admission::Federated { cache, .. } => cache.stands(caller, now),
        }
    }

    /// A federated caller's standing lapses when the cache would go stale
    /// with no fresh delta: its streams close at that exact instant.
    fn standing_deadline(&self, _: &AuthenticatedCaller, _: Timestamp) -> Option<Timestamp> {
        match &self.0 {
            Admission::Local { .. } => None,
            Admission::Federated { cache, .. } => cache.fresh_until(),
        }
    }
}

/// The token of the only `Authorization` header. A second header is refused
/// rather than chosen between.
pub(crate) fn bearer(headers: &HeaderMap) -> Result<&str, Error> {
    let mut values = headers.get_all(AUTHORIZATION).iter();
    let (Some(value), None) = (values.next(), values.next()) else {
        return Err(Error::MissingCredential);
    };
    match value.to_str().ok().and_then(|text| text.split_once(' ')) {
        Some((scheme, token)) if scheme.eq_ignore_ascii_case("bearer") => Ok(token),
        _ => Err(Error::MissingCredential),
    }
}
