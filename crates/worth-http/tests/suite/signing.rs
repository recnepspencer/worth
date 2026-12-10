//! A webhook sender: real keys per algorithm, envelopes signed over the
//! wire contract, and the header set a delivery carries.

use aws_lc_rs::hmac;
use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair, PqdsaKeyPair, ML_DSA_65_SIGNING};
use worth_http::{WebhookEnvelope, WebhookSignature, WebhookVerifier};
use worth_query_host::Timestamp;

use http::Method;

use super::fixture::NOW;
use super::wire::{Client, Reply};

/// One sender key of one algorithm.
pub enum Signer {
    HmacSha256(Vec<u8>),
    MlDsa65(PqdsaKeyPair),
    Hybrid(Ed25519KeyPair, PqdsaKeyPair),
    Ed25519Legacy(Ed25519KeyPair),
}

fn ml_dsa() -> PqdsaKeyPair {
    PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap()
}

fn ml_dsa_sign(key: &PqdsaKeyPair, input: &[u8]) -> Vec<u8> {
    let mut signature = vec![0; 3309];
    let len = key.sign(input, &mut signature).unwrap();
    signature.truncate(len);
    signature
}

impl Signer {
    pub fn hmac(secret: &[u8]) -> Self {
        Self::HmacSha256(secret.to_vec())
    }

    pub fn ml_dsa_65() -> Self {
        Self::MlDsa65(ml_dsa())
    }

    pub fn hybrid() -> Self {
        Self::Hybrid(Ed25519KeyPair::generate().unwrap(), ml_dsa())
    }

    pub fn ed25519_legacy() -> Self {
        Self::Ed25519Legacy(Ed25519KeyPair::generate().unwrap())
    }

    /// The verifier a receiving tenant registers for this key.
    pub fn verifier(&self) -> WebhookVerifier {
        match self {
            Self::HmacSha256(secret) => WebhookVerifier::hmac_sha256(secret),
            Self::MlDsa65(key) => WebhookVerifier::ml_dsa_65(key.public_key().as_ref()),
            Self::Hybrid(ed, ml) => WebhookVerifier::hybrid_ed25519_ml_dsa_65(
                ed.public_key().as_ref(),
                ml.public_key().as_ref(),
            ),
            Self::Ed25519Legacy(key) => WebhookVerifier::ed25519_legacy(key.public_key().as_ref()),
        }
        .unwrap()
    }

    pub fn sign(&self, input: &[u8]) -> WebhookSignature {
        match self {
            Self::HmacSha256(secret) => {
                let tag = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, secret), input);
                WebhookSignature::HmacSha256(tag.as_ref().try_into().unwrap())
            }
            Self::MlDsa65(key) => WebhookSignature::MlDsa65(ml_dsa_sign(key, input)),
            Self::Hybrid(ed, ml) => WebhookSignature::HybridEd25519MlDsa65 {
                ed25519: ed.sign(input).as_ref().to_vec(),
                ml_dsa_65: ml_dsa_sign(ml, input),
            },
            Self::Ed25519Legacy(key) => {
                WebhookSignature::Ed25519Legacy(key.sign(input).as_ref().to_vec())
            }
        }
    }
}

/// One delivery as a sender builds it: the signed fields, the body and
/// the signature it carries.
pub struct Delivery {
    pub audience: String,
    pub message_id: String,
    pub key_epoch: u32,
    pub issued_at: i64,
    pub expires_at: i64,
    pub body: Vec<u8>,
    pub signature: WebhookSignature,
}

pub const ENDPOINT: &str = "/hooks/ledger";

impl Delivery {
    /// Delivery `message_id` to `audience`, valid for the minute from the
    /// home clock's instant, signed by `signer` under epoch 1.
    pub fn signed(signer: &Signer, audience: &str, message_id: &str, body: &str) -> Self {
        Self::window(signer, (audience, message_id, body), NOW, NOW + 60_000_000)
    }

    /// As [`Delivery::signed`], valid from `issued_at` to `expires_at`.
    pub fn window(
        signer: &Signer,
        (audience, message_id, body): (&str, &str, &str),
        issued_at: i64,
        expires_at: i64,
    ) -> Self {
        let mut delivery = Self {
            audience: audience.to_owned(),
            message_id: message_id.to_owned(),
            key_epoch: 1,
            issued_at,
            expires_at,
            body: body.as_bytes().to_vec(),
            signature: WebhookSignature::HmacSha256([0; 32]),
        };
        delivery.signature = signer.sign(&delivery.input());
        delivery
    }

    /// The bytes the signature covers.
    pub fn input(&self) -> Vec<u8> {
        WebhookEnvelope {
            audience: &self.audience,
            endpoint: ENDPOINT,
            key_epoch: self.key_epoch,
            message_id: &self.message_id,
            issued_at: Timestamp::from_unix_micros(self.issued_at),
            expires_at: Timestamp::from_unix_micros(self.expires_at),
        }
        .signing_input(&self.body)
    }

    /// The envelope headers this delivery carries.
    pub fn headers(&self) -> Vec<(&'static str, String)> {
        vec![
            ("worth-webhook-audience", self.audience.clone()),
            ("worth-webhook-id", self.message_id.clone()),
            ("worth-webhook-key-epoch", self.key_epoch.to_string()),
            ("worth-webhook-issued-at", self.issued_at.to_string()),
            ("worth-webhook-expires-at", self.expires_at.to_string()),
            ("worth-webhook-signature", self.signature.header_value()),
        ]
    }
}

/// Posts `delivery` to the ledger hook.
pub async fn post(client: &mut Client, delivery: &Delivery) -> Reply {
    let headers = delivery.headers();
    let headers: Vec<(&str, &str)> = headers.iter().map(|(n, v)| (*n, v.as_str())).collect();
    client
        .send(Method::POST, ENDPOINT, &headers, &delivery.body)
        .await
}
