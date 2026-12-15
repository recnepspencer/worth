//! A software passkey answering WebAuthn ceremonies as an authenticator
//! and its browser together, written from W3C WebAuthn L3 and CTAP2
//! rather than from the provider's reader: P-256 or Ed25519 keys in
//! memory, canonical CBOR, and the client data a browser reports.
use super::fixture::Test;
use aws_lc_rs::{
    digest::{digest, SHA256},
    rand::SystemRandom,
    signature::{EcdsaKeyPair, Ed25519KeyPair, KeyPair, ECDSA_P256_SHA256_ASN1_SIGNING},
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use worth_sso::PasskeyAssertion;
use worth_value::InlineBytes;

pub const RP_ID: &str = "app.example.com";
pub const ORIGIN: &str = "https://app.example.com";
pub const PRESENT: u8 = 0x01;
pub const VERIFIED: u8 = 0x04;
pub const ELIGIBLE: u8 = 0x08;
pub const BACKED_UP: u8 = 0x10;
const ATTESTED: u8 = 0x40;

enum Key {
    P256(EcdsaKeyPair),
    Ed25519(Ed25519KeyPair),
}

/// One passkey, and what its browser reports with each answer.
pub struct Device {
    pub id: Vec<u8>,
    key: Key,
    /// The counter last reported; each answer first advances it.
    pub count: u32,
    /// How much each answer advances the counter: 0 for a synced passkey.
    pub step: u32,
    pub flags: u8,
    pub rp_id: String,
    pub origin: String,
}

/// A CBOR head of `major` with the shortest argument for `n`.
fn head(major: u8, n: usize) -> Vec<u8> {
    let major = major << 5;
    match (u8::try_from(n), u16::try_from(n)) {
        (Ok(small), _) if small < 24 => vec![major | small],
        (Ok(byte), _) => vec![major | 24, byte],
        (_, Ok(short)) => [&[major | 25][..], &short.to_be_bytes()].concat(),
        _ => [
            &[major | 26][..],
            &u32::try_from(n).unwrap_or(u32::MAX).to_be_bytes(),
        ]
        .concat(),
    }
}

pub fn cbor_bytes(bytes: &[u8]) -> Vec<u8> {
    [head(2, bytes.len()), bytes.to_vec()].concat()
}

pub fn cbor_text(text: &str) -> Vec<u8> {
    [head(3, text.len()), text.as_bytes().to_vec()].concat()
}

/// A map whose members are written in the order given.
pub fn cbor_map(members: &[(Vec<u8>, Vec<u8>)]) -> Vec<u8> {
    let body: Vec<u8> = members
        .iter()
        .flat_map(|(k, v)| [k.as_slice(), v].concat())
        .collect();
    [head(5, members.len()), body].concat()
}

/// The attestation object of a `none` attestation, members in the order
/// given; CTAP2's canonical order is `fmt`, `attStmt`, `authData`.
pub fn attestation(members: [(&str, Vec<u8>); 3]) -> Vec<u8> {
    let members = members.map(|(name, value)| (cbor_text(name), value));
    cbor_map(&members)
}

impl Device {
    fn with(key: Key, id: u8) -> Self {
        Self {
            id: vec![id; 16],
            key,
            count: 1,
            step: 1,
            flags: PRESENT | VERIFIED,
            rp_id: RP_ID.into(),
            origin: ORIGIN.into(),
        }
    }

    pub fn p256(id: u8) -> Test<Self> {
        let key = EcdsaKeyPair::generate(&ECDSA_P256_SHA256_ASN1_SIGNING)?;
        Ok(Self::with(Key::P256(key), id))
    }

    pub fn ed25519(id: u8) -> Test<Self> {
        Ok(Self::with(Key::Ed25519(Ed25519KeyPair::generate()?), id))
    }

    /// The COSE_Key, labels ascending as CTAP2 writes them.
    fn cose(&self) -> Vec<u8> {
        let int = |n: u8| vec![n];
        match &self.key {
            Key::P256(key) => {
                let point = key.public_key().as_ref();
                let (x, y) = point.get(1..).unwrap_or_default().split_at(32);
                cbor_map(&[
                    (int(0x01), int(0x02)),
                    (int(0x03), int(0x26)),
                    (int(0x20), int(0x01)),
                    (int(0x21), cbor_bytes(x)),
                    (int(0x22), cbor_bytes(y)),
                ])
            }
            Key::Ed25519(key) => cbor_map(&[
                (int(0x01), int(0x01)),
                (int(0x03), int(0x27)),
                (int(0x20), int(0x06)),
                (int(0x21), cbor_bytes(key.public_key().as_ref())),
            ]),
        }
    }

    pub fn auth_data(&self, attested: bool) -> Vec<u8> {
        let flags = self.flags | if attested { ATTESTED } else { 0 };
        let mut data = digest(&SHA256, self.rp_id.as_bytes()).as_ref().to_vec();
        data.push(flags);
        data.extend(self.count.to_be_bytes());
        if attested {
            data.extend([0; 16]);
            data.extend(
                u16::try_from(self.id.len())
                    .unwrap_or_default()
                    .to_be_bytes(),
            );
            data.extend(&self.id);
            data.extend(self.cose());
        }
        data
    }

    pub fn client_data(&self, kind: &str, challenge: &[u8; 32]) -> Vec<u8> {
        let challenge = URL_SAFE_NO_PAD.encode(challenge);
        format!(
            r#"{{"type":"webauthn.{kind}","challenge":"{challenge}","origin":"{}","crossOrigin":false}}"#,
            self.origin
        )
        .into_bytes()
    }

    /// `navigator.credentials.create`: the attestation object and client
    /// data of a new passkey.
    pub fn create(&self, challenge: &[u8; 32]) -> (Vec<u8>, Vec<u8>) {
        let object = attestation([
            ("fmt", cbor_text("none")),
            ("attStmt", cbor_map(&[])),
            ("authData", cbor_bytes(&self.auth_data(true))),
        ]);
        (object, self.client_data("create", challenge))
    }

    pub fn sign(&self, message: &[u8]) -> Test<Vec<u8>> {
        Ok(match &self.key {
            Key::P256(key) => key.sign(&SystemRandom::new(), message)?.as_ref().to_vec(),
            Key::Ed25519(key) => key.sign(message).as_ref().to_vec(),
        })
    }

    /// `navigator.credentials.get` over `client_data_json`.
    pub fn answer(&mut self, client_data_json: Vec<u8>) -> Test<PasskeyAssertion> {
        self.count += self.step;
        let data = self.auth_data(false);
        let signed = [&data[..], digest(&SHA256, &client_data_json).as_ref()].concat();
        let signature = self.sign(&signed)?;
        Ok(PasskeyAssertion {
            credential_id: InlineBytes::try_new(self.id.clone())?,
            authenticator_data: InlineBytes::try_new(data)?,
            client_data_json: InlineBytes::try_new(client_data_json)?,
            signature: InlineBytes::try_new(signature)?,
        })
    }

    pub fn get(&mut self, challenge: &[u8; 32]) -> Test<PasskeyAssertion> {
        let client_data = self.client_data("get", challenge);
        self.answer(client_data)
    }
}
