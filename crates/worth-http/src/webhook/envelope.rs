//! The signed envelope: six headers and the signing input they and the
//! body digest form. The input is line-separated and every free-text field
//! is a restricted token, so no two envelopes share an input.

use aws_lc_rs::digest::{digest, SHA256};
use http::HeaderMap;
use worth_query_host::Timestamp;

use super::signature::{WebhookSignature, WebhookVerifier};
use crate::message::hex;
use crate::problem::ProblemKind;

const AUDIENCE: &str = "worth-webhook-audience";
const MESSAGE_ID: &str = "worth-webhook-id";
const KEY_EPOCH: &str = "worth-webhook-key-epoch";
const ISSUED_AT: &str = "worth-webhook-issued-at";
const EXPIRES_AT: &str = "worth-webhook-expires-at";
const SIGNATURE: &str = "worth-webhook-signature";

/// The fields a sender signs, and the bytes it signs over (the wire
/// contract): headers `worth-webhook-audience`, `-id`, `-key-epoch`,
/// `-issued-at` and `-expires-at` (Unix microseconds) carry them, and
/// `worth-webhook-signature` carries a [`WebhookSignature`] over
/// [`WebhookEnvelope::signing_input`].
// v2-guard: plain-data
#[derive(Clone, Copy, Debug)]
pub struct WebhookEnvelope<'a> {
    pub audience: &'a str,
    /// The route path the delivery is sent to.
    pub endpoint: &'a str,
    pub key_epoch: u32,
    pub message_id: &'a str,
    pub issued_at: Timestamp,
    pub expires_at: Timestamp,
}

impl WebhookEnvelope<'_> {
    /// The bytes the signature covers: every signed field and the
    /// SHA-256 of `body`.
    pub fn signing_input(&self, body: &[u8]) -> Vec<u8> {
        format!(
            "worth.webhook.v1\n{}\n{}\n{}\n{}\n{}\n{}\n{}",
            self.audience,
            self.endpoint,
            self.key_epoch,
            self.message_id,
            self.issued_at.unix_micros(),
            self.expires_at.unix_micros(),
            hex(digest(&SHA256, body).as_ref()),
        )
        .into_bytes()
    }
}

/// The envelope headers of one delivery, parsed but not yet verified.
#[derive(Clone, Debug)]
pub(crate) struct ParsedEnvelope {
    pub(crate) audience: String,
    pub(crate) message_id: String,
    pub(crate) epoch: u32,
    pub(crate) issued: i64,
    pub(crate) expires: i64,
    pub(crate) signature: WebhookSignature,
}

/// Whether `text` is 1-128 of `[A-Za-z0-9-._:]`.
pub(crate) fn is_token(text: &str) -> bool {
    (1..=128).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._:".contains(&b))
}

fn one<'h>(headers: &'h HeaderMap, name: &str) -> Result<&'h str, ProblemKind> {
    let mut values = headers.get_all(name).iter();
    let value = values.next().ok_or(ProblemKind::Unauthenticated)?;
    match values.next() {
        Some(_) => Err(ProblemKind::Unauthenticated),
        None => value.to_str().map_err(|_| ProblemKind::Unauthenticated),
    }
}

fn number<T: std::str::FromStr>(text: &str) -> Result<T, ProblemKind> {
    match text.bytes().all(|b| b.is_ascii_digit()) && !text.is_empty() {
        true => text.parse().map_err(|_| ProblemKind::Unauthenticated),
        false => Err(ProblemKind::Unauthenticated),
    }
}

impl ParsedEnvelope {
    /// The envelope `headers` carry; every malformed field refuses as
    /// unauthenticated, before any key, row or receipt is read.
    pub(crate) fn parse(headers: &HeaderMap) -> Result<Self, ProblemKind> {
        let audience = one(headers, AUDIENCE)?;
        let message_id = one(headers, MESSAGE_ID)?;
        if !is_token(audience) || !is_token(message_id) {
            return Err(ProblemKind::Unauthenticated);
        }
        let signature = WebhookSignature::parse(one(headers, SIGNATURE)?)
            .ok_or(ProblemKind::Unauthenticated)?;
        Ok(Self {
            audience: audience.to_owned(),
            message_id: message_id.to_owned(),
            epoch: number(one(headers, KEY_EPOCH)?)?,
            issued: number(one(headers, ISSUED_AT)?)?,
            expires: number(one(headers, EXPIRES_AT)?)?,
            signature,
        })
    }

    /// The signing input of this envelope sent to `endpoint` with `body`.
    pub(crate) fn signing_input(&self, endpoint: &str, body: &[u8]) -> Vec<u8> {
        WebhookEnvelope {
            audience: &self.audience,
            endpoint,
            key_epoch: self.epoch,
            message_id: &self.message_id,
            issued_at: Timestamp::from_unix_micros(self.issued),
            expires_at: Timestamp::from_unix_micros(self.expires),
        }
        .signing_input(body)
    }

    /// Whether the signature verifies under `key` over `input`.
    pub(crate) fn verifies(&self, key: &WebhookVerifier, input: &[u8]) -> bool {
        key.verifies(&self.signature, input)
    }
}
