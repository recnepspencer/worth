//! Inbound federation: this home as the relying party of external OpenID
//! providers. A provider's ID token is verified once, at this edge, and
//! exchanged for a native session, so every App Home still admits only
//! [`TokenPolicy::HybridPqOnly`](crate::TokenPolicy) tokens.
mod keys;
mod token;

pub(crate) use keys::ProviderKeys;
pub(crate) use token::{header, verify_id_token, Expected};

use crate::{policy::InteropAlg, Error};
use std::sync::Arc;
use worth_query_host::CancellationToken;

/// The longest subject a provider may name, so its principal key fits a
/// directory key: `idp:` + 32-byte id + `:sub:` + 215 bytes.
const SUB: usize = 215;

/// An external OpenID provider to accept sign-ins from, registered with
/// [`IdentityHome::register_federation`](crate::IdentityHome::register_federation).
// v2-guard: plain-data
#[derive(Clone, Copy, Debug)]
pub struct OidcProviderConfig<'a> {
    /// 1 to 32 bytes of `[a-z0-9-]`: part of every principal key the
    /// provider names, so it never changes.
    pub id: &'a str,
    /// The `iss` of its ID tokens, exactly: an `https` URL.
    pub issuer: &'a str,
    /// This home's client id at the provider: the `aud` of its ID tokens.
    pub client_id: &'a str,
    /// The only algorithms its ID tokens may use.
    pub allowed_algs: &'a [InteropAlg],
    /// The claim listing the groups a user belongs to, if synced.
    pub group_claim: Option<&'a str>,
}

/// One request this home makes of an external provider, through the
/// transport given to
/// [`SsoConfig::federation_transport`](crate::SsoConfig::federation_transport).
/// The transport answers the body of a `200` response, and refuses
/// anything else with [`Error::ProviderUnavailable`]. It runs on a worker
/// thread, never on the reactor, and must stop once `cancel` does.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug)]
pub struct ProviderRequest<'a> {
    pub url: &'a str,
    /// A form to `POST`, URL-encoded; `None` for a `GET`.
    pub form: Option<&'a str>,
    pub cancel: &'a CancellationToken,
}

/// How this home reaches external providers.
pub(crate) type Transport =
    Arc<dyn Fn(ProviderRequest<'_>) -> Result<Vec<u8>, Error> + Send + Sync>;

/// A user of an external provider, named by the provider's id and the
/// immutable `sub` of a verified ID token: never by an email address,
/// which a provider may hand to someone else.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct FederatedSubject {
    provider: Box<str>,
    sub: Box<str>,
}

impl FederatedSubject {
    /// The subject `sub` of `provider`, when both fit a principal key.
    pub(crate) fn new(provider: &str, sub: &str) -> Result<Self, Error> {
        let printable = |text: &str| !text.is_empty() && !text.contains(char::is_control);
        if !provider_id_is_valid(provider) || !printable(sub) || sub.len() > SUB {
            return Err(Error::FederationRefused);
        }
        Ok(Self {
            provider: provider.into(),
            sub: sub.into(),
        })
    }

    pub fn provider(&self) -> &str {
        &self.provider
    }

    pub fn sub(&self) -> &str {
        &self.sub
    }

    /// The user a [`principal_key`](Self::principal_key) names, as a
    /// verified token's [`TokenClaims::principal_key`](crate::TokenClaims)
    /// carries it.
    pub fn from_principal_key(key: &[u8]) -> Option<Self> {
        let text = std::str::from_utf8(key).ok()?;
        let (provider, sub) = text.strip_prefix("idp:")?.split_once(":sub:")?;
        Self::new(provider, sub).ok()
    }

    /// `idp:<provider>:sub:<sub>`: the one key this user's principal has.
    /// A provider id holds no `:`, so no two subjects share a key.
    pub fn principal_key(&self) -> Box<[u8]> {
        format!("idp:{}:sub:{}", self.provider, self.sub)
            .into_bytes()
            .into()
    }
}

/// The principal key of group `name` at `provider`.
pub(crate) fn group_key(provider: &str, name: &str) -> Box<[u8]> {
    format!("idp:{provider}:group:{name}").into_bytes().into()
}

/// What one verified sign-in at an external provider says: who signed in,
/// and the groups the provider claims for them. Only a verified ID token
/// makes one, from its `sub`, so a principal is never chosen by an email
/// address the provider may hand to someone else.
#[derive(Clone, Debug)]
pub(crate) struct FederationMapping {
    subject: FederatedSubject,
    groups: Vec<Box<str>>,
}

impl FederationMapping {
    pub(crate) fn new(subject: FederatedSubject, groups: Vec<Box<str>>) -> Self {
        Self { subject, groups }
    }

    pub(crate) fn subject(&self) -> &FederatedSubject {
        &self.subject
    }

    /// The groups the provider claimed, in its order.
    pub(crate) fn groups(&self) -> &[Box<str>] {
        &self.groups
    }
}

/// 1 to 32 bytes of `[a-z0-9-]`.
pub(crate) fn provider_id_is_valid(id: &str) -> bool {
    (1..=32).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}
