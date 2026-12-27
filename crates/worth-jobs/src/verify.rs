//! Who signed a delivery. Each verifier checks the parsed signatures over
//! the exact signed content before anything decodes the body, and each
//! holds a current and an optional previous key, so a sender rotating its
//! secret mid-stream drops no delivery: both verify until the previous is
//! retired. HMAC tags compare in constant time.
use aws_lc_rs::hmac;
use aws_lc_rs::signature::{UnparsedPublicKey, ED25519};
use http::{HeaderMap, HeaderName, HeaderValue};
use worth_query_host::Timestamp;
use worth_sso::{HybridSigningKey, HybridVerifyingKey};
use worth_value::{
    reveal_secret, seal_secret, KeyProvider, SecretBinding, SecretEnvelope, SecretInput,
};
use zeroize::Zeroizing;

use crate::wire::{
    encode_signature, signed_content, whole_seconds, SignatureVersion, Signatures, WebhookHeaders,
};
use crate::Error;

/// Separates a webhook signature from every other use of a hybrid key.
pub(crate) const WEBHOOK_DOMAIN: &[u8] = b"worth.jobs.webhook.v1\0";

/// Signs `body` as Worth webhook delivery `event_id` sent at `at` under `key`,
/// returning the Worth webhook headers (`x-worth-event-id`, `x-worth-timestamp`,
/// `x-worth-signature`).
pub fn sign_webhook_request(
    key: &HybridSigningKey,
    event_id: &str,
    at: Timestamp,
    body: &[u8],
) -> Result<HeaderMap, Error> {
    let seconds = whole_seconds(at);
    let content = signed_content(event_id, seconds, body);
    let signature = key.sign_in_domain(WEBHOOK_DOMAIN, &content)?;
    let worth = WebhookHeaders::WORTH;
    let formatted = format!(
        "v1,kid={},sig={}",
        key.key_id(),
        encode_signature(&signature)
    );
    let mut headers = HeaderMap::new();
    for (name, value) in [
        (worth.event_id, event_id.to_owned()),
        (worth.timestamp, seconds.to_string()),
        (worth.signature, formatted),
    ] {
        let value = HeaderValue::try_from(value).map_err(|_| Error::InvalidConfig)?;
        headers.insert(HeaderName::from_static(name), value);
    }
    Ok(headers)
}
/// The shortest HMAC secret a verifier accepts.
const MIN_SECRET: usize = 16;
const ED25519_KEY: usize = 32;

/// How one provider signs its deliveries.
// v2-guard: law-trait
pub trait WebhookVerifier: Send + Sync + 'static {
    /// The headers the scheme reads.
    const HEADERS: WebhookHeaders;
    /// Refuses with [`Error::WebhookRefused`] unless one of `signatures`
    /// signs `content` under a key this verifier holds.
    fn verify(&self, content: &[u8], signatures: &Signatures) -> Result<(), Error>;
}

/// A secret as its custody keeps it: the envelope and the binding it was
/// sealed to.
// v2-guard: plain-data
#[derive(Clone, Copy)]
pub struct SealedSecret<'a> {
    pub binding: SecretBinding<'a>,
    pub envelope: &'a SecretEnvelope,
}

/// Worth-to-Worth deliveries, signed by ML-DSA-65 and Ed25519 together
/// under the key the signature's `kid` names.
pub struct HybridWebhookVerifier {
    keys: Vec<HybridVerifyingKey>,
}

impl HybridWebhookVerifier {
    pub fn new(current: HybridVerifyingKey) -> Self {
        Self {
            keys: vec![current],
        }
    }

    /// Also admits deliveries signed by `previous` until the next rotation.
    pub fn with_previous(mut self, previous: HybridVerifyingKey) -> Self {
        self.keys.truncate(1);
        self.keys.push(previous);
        self
    }
}

impl WebhookVerifier for HybridWebhookVerifier {
    const HEADERS: WebhookHeaders = WebhookHeaders::WORTH;

    fn verify(&self, content: &[u8], signatures: &Signatures) -> Result<(), Error> {
        let verified = signatures.iter().any(|signature| {
            let named = |key: &&HybridVerifyingKey| {
                signature.kid() == Some(key.key_id().to_string().as_str())
            };
            signature.version() == SignatureVersion::V1
                && self.keys.iter().find(named).is_some_and(|key| {
                    key.verify_in_domain(WEBHOOK_DOMAIN, content, signature.bytes())
                        .is_ok()
                })
        });
        verified.then_some(()).ok_or(Error::WebhookRefused)
    }
}

/// The digest an HMAC verifier keys.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HmacAlg {
    Sha256,
    Sha384,
}

impl HmacAlg {
    fn algorithm(self) -> hmac::Algorithm {
        match self {
            Self::Sha256 => hmac::HMAC_SHA256,
            Self::Sha384 => hmac::HMAC_SHA384,
        }
    }
}

/// Third-party deliveries tagged by a shared secret (Standard Webhooks
/// `v1`), whose secrets exist outside this verifier only sealed.
pub struct HmacVerifier {
    keys: Vec<hmac::Key>,
}

impl HmacVerifier {
    /// Seals `secret`, at least 16 bytes, to `binding` under `provider`.
    pub fn seal(
        provider: &dyn KeyProvider,
        binding: SecretBinding<'_>,
        secret: &[u8],
    ) -> Result<SecretEnvelope, Error> {
        if secret.len() < MIN_SECRET {
            return Err(Error::InvalidConfig);
        }
        // The one plaintext copy made here is wiped when it drops.
        let raw = Zeroizing::new(secret.to_vec());
        Ok(seal_secret(provider, binding, &SecretInput::new(&*raw)?)?)
    }

    /// The verifier of `current` and, during a rotation, `previous`.
    /// Refused with [`Error::InvalidConfig`] when either opens to a secret
    /// shorter than 16 bytes, however it was sealed.
    pub fn open(
        alg: HmacAlg,
        provider: &dyn KeyProvider,
        current: SealedSecret<'_>,
        previous: Option<SealedSecret<'_>>,
    ) -> Result<Self, Error> {
        let keys = [Some(current), previous]
            .into_iter()
            .flatten()
            .map(|sealed| open_key(alg, provider, sealed))
            .collect::<Result<_, _>>()?;
        Ok(Self { keys })
    }
}

/// The HMAC key `sealed` holds, at least 16 bytes of secret.
pub(crate) fn open_key(
    alg: HmacAlg,
    provider: &dyn KeyProvider,
    sealed: SealedSecret<'_>,
) -> Result<hmac::Key, Error> {
    let secret = reveal_secret::<Vec<u8>>(provider, sealed.binding, sealed.envelope)?;
    if secret.expose().len() < MIN_SECRET {
        return Err(Error::InvalidConfig);
    }
    Ok(hmac::Key::new(alg.algorithm(), secret.expose()))
}

impl WebhookVerifier for HmacVerifier {
    const HEADERS: WebhookHeaders = WebhookHeaders::STANDARD;

    fn verify(&self, content: &[u8], signatures: &Signatures) -> Result<(), Error> {
        let verified = signatures.iter().any(|signature| {
            signature.version() == SignatureVersion::V1
                && self
                    .keys
                    .iter()
                    .any(|key| hmac::verify(key, content, signature.bytes()).is_ok())
        });
        verified.then_some(()).ok_or(Error::WebhookRefused)
    }
}

/// Third-party deliveries signed by Ed25519 (Standard Webhooks `v1a`).
pub struct Ed25519WebhookVerifier {
    keys: Vec<[u8; ED25519_KEY]>,
}

impl Ed25519WebhookVerifier {
    /// The verifier of public key `current` and, during a rotation,
    /// `previous`.
    pub fn new(current: &[u8], previous: Option<&[u8]>) -> Result<Self, Error> {
        let key =
            |bytes: &[u8]| <[u8; ED25519_KEY]>::try_from(bytes).map_err(|_| Error::InvalidConfig);
        let keys = [Some(current), previous]
            .into_iter()
            .flatten()
            .map(key)
            .collect::<Result<_, _>>()?;
        Ok(Self { keys })
    }
}

impl WebhookVerifier for Ed25519WebhookVerifier {
    const HEADERS: WebhookHeaders = WebhookHeaders::STANDARD;

    fn verify(&self, content: &[u8], signatures: &Signatures) -> Result<(), Error> {
        let verified = signatures.iter().any(|signature| {
            signature.version() == SignatureVersion::V1a
                && self.keys.iter().any(|key| {
                    UnparsedPublicKey::new(&ED25519, key)
                        .verify(content, signature.bytes())
                        .is_ok()
                })
        });
        verified.then_some(()).ok_or(Error::WebhookRefused)
    }
}
