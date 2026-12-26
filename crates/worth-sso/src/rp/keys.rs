//! What each external provider publishes, fetched once for every sign-in
//! that needs it. A single flight per issuer owns the fetch: the caller
//! whose look starts its attempt fetches, every other caller waits for
//! that attempt or is served the keys it already has. Keys age out after
//! an hour and refresh only when a caller moves the clock there, with no
//! thread of their own.
use super::{ProviderRequest, Transport};
use crate::{
    policy::{InteropAlg, JwkKeyEncoding},
    wire::json::Json,
    Error,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use std::{collections::BTreeMap, num::NonZeroU32, sync::Arc};
use worth_http::{SingleFlight, Unserved};
use worth_query_host::{
    Backoff, CancellationToken, FlightPolicy, RetryLimit, RetryPolicy, TickSpan, Timestamp,
};

/// Three tries a fetch, backing off from a second to half a minute. Keys
/// serve for an hour, and stale for one more while a refresh runs. A token
/// naming an unknown key, or a caller finding the fetches failed, may
/// begin the next fetch a minute after the last began, so forged key ids
/// cannot drive a fetch per request.
const POLICY: FlightPolicy = FlightPolicy {
    retry: RetryPolicy {
        limit: RetryLimit::Attempts(NonZeroU32::MIN.saturating_add(2)),
        backoff: Backoff::Exponential {
            initial: secs(1),
            cap: secs(30),
        },
    },
    max_age: secs(3600),
    stale: secs(3600),
    cooldown: secs(60),
};

/// `n` seconds; every span above is positive.
const fn secs(n: u64) -> TickSpan {
    match TickSpan::from_secs(n) {
        Some(span) => span,
        None => TickSpan::ONE,
    }
}

/// A provider's signing key, tagged by the algorithm whose descriptor parsed it.
#[derive(Debug, PartialEq)]
pub(crate) struct Jwk {
    pub alg: InteropAlg,
    pub public_key: Vec<u8>,
}

/// Where a provider sends users, where it redeems codes, and its keys.
#[derive(Debug, PartialEq)]
pub(crate) struct Published {
    pub authorize: Box<str>,
    pub token: Box<str>,
    pub keys: BTreeMap<String, Jwk>,
}

/// Each issuer's published keys, shared by every sign-in.
pub(crate) struct ProviderKeys {
    transport: Transport,
    flights: SingleFlight<Box<str>, Arc<Published>>,
}

impl ProviderKeys {
    pub(crate) fn new(transport: Transport) -> Self {
        Self {
            transport,
            flights: SingleFlight::new(POLICY),
        }
    }

    /// What the provider answers at `url`: a `GET`, or the `POST` of `form`.
    pub(crate) fn call(
        &self,
        url: &str,
        form: Option<&str>,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>, Error> {
        if cancel.is_cancelled() {
            return Err(Error::ProviderUnavailable);
        }
        (self.transport)(ProviderRequest { url, form, cancel })
    }

    /// What `issuer` publishes, holding key `kid` when one is named. It is
    /// fetched when nothing is, when what is has aged out, and when it
    /// lacks `kid` and the last fetch is a cooldown old.
    pub(crate) fn published(
        &self,
        issuer: &str,
        now: Timestamp,
        kid: Option<&str>,
        cancel: &CancellationToken,
    ) -> Result<Arc<Published>, Error> {
        let holds = |p: &Arc<Published>| kid.is_none_or(|kid| p.keys.contains_key(kid));
        let fetch = || self.fetch(issuer, cancel).map(Arc::new);
        let issuer = Box::from(issuer);
        let published = self.flights.get(&issuer, now, holds, cancel, fetch);
        published.map_err(|unserved| match unserved {
            Unserved::Unsatisfied => Error::FederationRefused,
            Unserved::Unavailable => Error::ProviderUnavailable,
        })
    }

    fn fetch(&self, issuer: &str, cancel: &CancellationToken) -> Result<Published, Error> {
        let config = format!(
            "{}/.well-known/openid-configuration",
            issuer.trim_end_matches('/')
        );
        let meta = Json::parse(&self.call(&config, None, cancel)?);
        let meta = meta.ok_or(Error::ProviderUnavailable)?;
        let url = |name: &str| {
            let url = meta.get(name).and_then(Json::as_str);
            url.filter(|u| u.starts_with("https://"))
                .ok_or(Error::FederationRefused)
        };
        if meta.get("issuer").and_then(Json::as_str) != Some(issuer) {
            return Err(Error::FederationRefused);
        }
        let jwks = Json::parse(&self.call(url("jwks_uri")?, None, cancel)?);
        Ok(Published {
            authorize: url("authorization_endpoint")?.into(),
            token: url("token_endpoint")?.into(),
            keys: keys(&jwks.ok_or(Error::ProviderUnavailable)?),
        })
    }
}

/// The signing keys of a JWK set, by key id. A key of another type or
/// curve, or one whose `use`, `alg` or `key_ops` (RFC 7517 §4) names
/// anything but verifying its own algorithm's signatures, is skipped, and
/// a key id named twice keeps neither key.
fn keys(set: &Json) -> BTreeMap<String, Jwk> {
    let mut keys = BTreeMap::new();
    let mut twice = Vec::new();
    let Some(Json::Array(listed)) = set.get("keys") else {
        return keys;
    };
    for jwk in listed {
        let text = |name: &str| jwk.get(name).and_then(Json::as_str);
        let bytes = |name: &str| text(name).and_then(|t| URL_SAFE_NO_PAD.decode(t).ok());
        let (Some(kty), Some(crv)) = (text("kty"), text("crv")) else {
            continue;
        };
        let Some(desc) = InteropAlg::from_jwk(kty, crv) else {
            continue;
        };
        let public_key = match desc.jwk_encoding {
            JwkKeyEncoding::EcUncompressed => {
                let coord = (desc.public_key_len - 1) / 2;
                let (Some(x), Some(y)) = (bytes("x"), bytes("y")) else {
                    continue;
                };
                if x.len() != coord || y.len() != coord {
                    continue;
                }
                [&[4][..], &x, &y].concat()
            }
            JwkKeyEncoding::OkpRaw => {
                let (Some(x), None) = (bytes("x"), jwk.get("y")) else {
                    continue;
                };
                if x.len() != desc.public_key_len {
                    continue;
                }
                x
            }
        };
        let key = Jwk {
            alg: desc.alg,
            public_key,
        };
        let alg = desc.wire_name;
        let absent_or = |name: &str, fits: &dyn Fn(&Json) -> bool| jwk.get(name).is_none_or(fits);
        let verifies = |ops: &Json| {
            let Json::Array(ops) = ops else { return false };
            ops.iter().any(|op| op.as_str() == Some("verify"))
        };
        let fits = absent_or("use", &|u| u.as_str() == Some("sig"))
            && absent_or("alg", &|a| a.as_str() == Some(alg))
            && absent_or("key_ops", &verifies);
        let (Some(kid), true) = (text("kid"), fits) else {
            continue;
        };
        if keys.insert(kid.to_owned(), key).is_some() {
            twice.push(kid.to_owned());
        }
    }
    for kid in twice {
        keys.remove(&kid);
    }
    keys
}
