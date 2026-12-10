//! Authentication: which principal a request acts as. A verified mTLS
//! peer is named by its SPIFFE id; a bearer token by the verifier the
//! application supplies. The principal is never read from a header the
//! caller chose: a peer or token this server does not map is refused
//! before any route, and a peer and token that name two principals are
//! refused rather than one being picked.

use std::collections::BTreeMap;
use std::sync::Arc;

use http::header::AUTHORIZATION;
use http::HeaderMap;
use worth_query_host::EntityId;

use crate::error::Error;
use crate::problem::ProblemKind;

type BearerVerifier = dyn Fn(&str) -> Option<EntityId> + Send + Sync;

/// Maps verified credentials to principals.
#[derive(Clone, Default)]
pub struct Authenticator {
    spiffe: BTreeMap<String, EntityId>,
    bearer: Option<Arc<BearerVerifier>>,
}

/// Whether `id` is `spiffe://<trust-domain>/<path>`: a lowercase trust
/// domain and a non-empty path of plain segments, no query or fragment.
fn is_spiffe_id(id: &str) -> bool {
    let Some(rest) = id.strip_prefix("spiffe://") else {
        return false;
    };
    let mut parts = rest.split('/');
    let domain = parts.next().unwrap_or_default();
    let domain_ok = !domain.is_empty()
        && domain
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-._".contains(&b));
    let segment_ok = |s: &str| {
        !s.is_empty()
            && s != "."
            && s != ".."
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b))
    };
    let mut path = parts.peekable();
    domain_ok && id.len() <= 2048 && path.peek().is_some() && path.all(segment_ok)
}

impl Authenticator {
    /// Refuses every request until a credential mapping is added.
    pub fn new() -> Self {
        Self::default()
    }

    /// Authenticates an mTLS peer whose verified SVID carries `id` as
    /// `principal`.
    pub fn spiffe(mut self, id: &str, principal: EntityId) -> Result<Self, Error> {
        if !is_spiffe_id(id) {
            return Err(Error::Spiffe { id: id.to_owned() });
        }
        self.spiffe.insert(id.to_owned(), principal);
        Ok(self)
    }

    /// Authenticates `Authorization: Bearer <token>` with `verify`, which
    /// answers the token's principal once it has checked its signature,
    /// issuer, audience and expiry against local key material. It runs
    /// on the request's task, so it must not block.
    pub fn bearer(
        mut self,
        verify: impl Fn(&str) -> Option<EntityId> + Send + Sync + 'static,
    ) -> Self {
        self.bearer = Some(Arc::new(verify));
        self
    }

    /// The principal of a request from `peer` (its verified SPIFFE id)
    /// carrying `headers`.
    pub(crate) fn authenticate(
        &self,
        peer: Option<&str>,
        headers: &HeaderMap,
    ) -> Result<EntityId, ProblemKind> {
        let by_peer = match peer {
            Some(id) => Some(*self.spiffe.get(id).ok_or(ProblemKind::Unauthenticated)?),
            None => None,
        };
        let by_token = match bearer_token(headers)? {
            Some(token) => {
                let verify = self.bearer.as_ref().ok_or(ProblemKind::Unauthenticated)?;
                Some(verify(token).ok_or(ProblemKind::Unauthenticated)?)
            }
            None => None,
        };
        match (by_peer, by_token) {
            (Some(peer), Some(token)) if peer != token => Err(ProblemKind::Unauthenticated),
            (Some(principal), _) | (None, Some(principal)) => Ok(principal),
            (None, None) => Err(ProblemKind::Unauthenticated),
        }
    }
}

/// The bearer token of `headers`: at most one `Authorization` header, of
/// scheme `Bearer`, with a token68 credential.
fn bearer_token(headers: &HeaderMap) -> Result<Option<&str>, ProblemKind> {
    let mut values = headers.get_all(AUTHORIZATION).iter();
    let Some(value) = values.next() else {
        return Ok(None);
    };
    if values.next().is_some() {
        return Err(ProblemKind::Unauthenticated);
    }
    let value = value.to_str().map_err(|_| ProblemKind::Unauthenticated)?;
    let (scheme, token) = value.split_once(' ').ok_or(ProblemKind::Unauthenticated)?;
    let token68 = |b: u8| b.is_ascii_alphanumeric() || b"-._~+/=".contains(&b);
    match scheme.eq_ignore_ascii_case("bearer") && !token.is_empty() && token.bytes().all(token68) {
        true => Ok(Some(token)),
        false => Err(ProblemKind::Unauthenticated),
    }
}
