//! The ERP plugin's side of the integration, as it runs remotely: it
//! proves its workload identity with a client assertion its own hybrid key
//! signs, answers each PQ-signed lease with a completion, and signs every
//! event it relays. It holds no state of the desk's: the lease is the
//! whole of what it may land.
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use http::{HeaderMap, HeaderName, HeaderValue};
use worth_jobs::{InstalledPlugin, JobCompletion, SignedJobLease};
use worth_query_decl::{encode_column, WorthBinaryValue};
use worth_query_host::{InlineBytes, Timestamp};
use worth_sso::HybridSigningKey;

use crate::erp::{requires_buyer_review, ErpAck, PriceEvent};
use crate::Error;

/// The domain every webhook signature is made in.
const WEBHOOK_DOMAIN: &[u8] = b"worth.jobs.webhook.v1\0";
/// The RFC 7523 assertion type, form-encoded.
const JWT_BEARER: &str = "urn%3Aietf%3Aparams%3Aoauth%3Aclient-assertion-type%3Ajwt-bearer";

/// One installed plugin's remote half: its key and its workload's name.
pub struct ErpConnector {
    key: HybridSigningKey,
    workload: String,
    token_endpoint: String,
}

impl ErpConnector {
    /// The connector of `installed`, signing with `key`, whose tokens the
    /// identity provider at `issuer` issues.
    pub fn new(key: HybridSigningKey, installed: &InstalledPlugin, issuer: &str) -> Self {
        Self {
            key,
            workload: installed.workload().to_owned(),
            token_endpoint: format!("{issuer}/oauth/token"),
        }
    }

    pub fn key(&self) -> &HybridSigningKey {
        &self.key
    }

    /// The `client_credentials` form that asks `/oauth/token` for a
    /// workload token, its assertion unique by `jti` and good until
    /// `expires_at`.
    pub fn token_request(&self, jti: [u8; 16], expires_at: Timestamp) -> Result<String, Error> {
        let assertion =
            self.key
                .client_assertion(&self.workload, &self.token_endpoint, jti, expires_at)?;
        Ok(format!(
            "grant_type=client_credentials&client_assertion_type={JWT_BEARER}&client_assertion={assertion}"
        ))
    }

    /// The completion body that answers `lease` with `ack`.
    pub fn completion(lease: &SignedJobLease, ack: &ErpAck) -> Result<Vec<u8>, Error> {
        let completion = JobCompletion {
            lease: InlineBytes::try_new(lease.as_bytes().to_vec())?,
            output: InlineBytes::try_new(encode_column(ack)?.into_vec())?,
        };
        Ok(encode_column(&completion)?.into_vec())
    }

    /// `event` as delivery `id`, sent at `at`: its headers and body.
    pub fn signed_event<E: WorthBinaryValue>(
        &self,
        id: &str,
        at: Timestamp,
        event: &E,
    ) -> Result<(HeaderMap, Vec<u8>), Error> {
        let body = encode_column(event)?.into_vec();
        let seconds = at.unix_micros().div_euclid(1_000_000);
        let content = [format!("{id}.{seconds}.").as_bytes(), &body[..]].concat();
        let signature = self.key.sign_in_domain(WEBHOOK_DOMAIN, &content)?;
        let signature = format!(
            "v1,kid={},sig={}",
            self.key.key_id(),
            STANDARD.encode(signature)
        );
        let mut headers = HeaderMap::new();
        for (name, value) in [
            ("x-worth-event-id", id.to_owned()),
            ("x-worth-timestamp", seconds.to_string()),
            ("x-worth-signature", signature),
        ] {
            let value = HeaderValue::try_from(value).map_err(|_| Error::Wire("a header value"))?;
            headers.insert(HeaderName::from_static(name), value);
        }
        Ok((headers, body))
    }

    /// The supplier's `event`, quoted against the `approved` price, as
    /// delivery `id` sent at `at`, for [`PRICES_PATH`](crate::PRICES_PATH).
    /// A move within tolerance the supplier absorbs: there is nothing to
    /// relay, and the answer is `None`.
    pub fn price_change(
        &self,
        id: &str,
        at: Timestamp,
        approved: i64,
        event: &PriceEvent,
    ) -> Result<Option<(HeaderMap, Vec<u8>)>, Error> {
        if !requires_buyer_review(approved, event.unit_price_cents) {
            return Ok(None);
        }
        self.signed_event(id, at, event).map(Some)
    }
}

/// The `access_token` a token endpoint's JSON reply carries.
pub fn access_token(reply: &str) -> Option<&str> {
    let (_, rest) = reply.split_once("\"access_token\":\"")?;
    rest.split_once('"').map(|(token, _)| token)
}
