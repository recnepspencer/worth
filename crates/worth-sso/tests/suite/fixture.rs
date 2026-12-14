//! Keys sealed as a deployment seals them, and a token taken apart by an
//! independent reading of the wire layout.
use aws_lc_rs::signature::{UnparsedPublicKey, ED25519, ML_DSA_65};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use std::{error::Error as StdError, sync::Mutex};
use worth_query_decl::{BoundedString, WorthBinaryValue};
use worth_query_host::{EntityId, HomeId, KmsScope, LocalKmsProvider, TableId, Timestamp};
use worth_sso::*;
use worth_value::{
    encode_column, CipherSuite, DataKey, Error as ValueError, KeyProvider, KeyVersion, MasterKey,
    SecretBinding,
};

pub type Test<T = ()> = Result<T, Box<dyn StdError>>;

/// A little before [`EXPIRY`].
pub const NOW: Timestamp = Timestamp::from_unix_micros(100);
pub const EXPIRY: Timestamp = Timestamp::from_unix_micros(5_000_100);
pub const ML_DSA_65_SIGNATURE: usize = 3309;
pub const ED25519_SIGNATURE: usize = 64;

/// An X-Wing master key whose randomness starts with `seeds`.
pub struct Custody {
    pub kms: LocalKmsProvider,
    pub scope: KmsScope,
    seeds: Mutex<Option<[u8; 64]>>,
}

impl Custody {
    pub fn new() -> Test<Self> {
        Ok(Self {
            kms: LocalKmsProvider::from_master_key(MasterKey::hybrid([7; 32])),
            scope: KmsScope::new("worth.sso.signing")?,
            seeds: Mutex::new(None),
        })
    }

    pub fn drawing(seeds: [u8; 64]) -> Test<Self> {
        Ok(Self {
            seeds: Mutex::new(Some(seeds)),
            ..Self::new()?
        })
    }

    pub fn binding(&self) -> SecretBinding<'_> {
        SecretBinding {
            home: HomeId::from_bytes([1; 16]),
            entity: EntityId::new(TableId::new(3), 5, 1),
            aspect: "signing_key",
            field: "seeds",
            scope: &self.scope,
        }
    }
}

impl KeyProvider for Custody {
    fn active_version(&self, scope: &KmsScope) -> Result<KeyVersion, ValueError> {
        self.kms.active_version(scope)
    }
    fn payload_suite(&self, scope: &KmsScope) -> Result<CipherSuite, ValueError> {
        self.kms.payload_suite(scope)
    }
    fn wrap_key(
        &self,
        scope: &KmsScope,
        version: KeyVersion,
        key: &DataKey,
    ) -> Result<Vec<u8>, ValueError> {
        self.kms.wrap_key(scope, version, key)
    }
    fn unwrap_key(
        &self,
        scope: &KmsScope,
        version: KeyVersion,
        wrapped: &[u8],
    ) -> Result<DataKey, ValueError> {
        self.kms.unwrap_key(scope, version, wrapped)
    }
    fn fill_random(&self, out: &mut [u8]) -> Result<(), ValueError> {
        match self
            .seeds
            .lock()
            .map_err(|_| ValueError::KeyUnavailable)?
            .take()
        {
            Some(seeds) => {
                out.copy_from_slice(&seeds);
                Ok(())
            }
            None => self.kms.fill_random(out),
        }
    }
}

pub fn signing_key() -> Test<HybridSigningKey> {
    let custody = Custody::new()?;
    Ok(HybridSigningKey::create(&custody, custody.binding())?.0)
}

pub fn claims(principal: &[u8], session: u8) -> TokenClaims {
    TokenClaims {
        principal_key: principal.into(),
        purpose: None,
        session_id: [session; 16],
        expires_at: EXPIRY,
    }
}

pub fn issue(ring: &HybridKeyRing, claims: &TokenClaims) -> Test<String> {
    Ok(WorthTokenCodec::default().encode(ring, claims)?)
}

/// The header a token carries, declared here from the documented layout.
#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.sso.token_header")]
struct Header {
    alg: BoundedString<32>,
    kid: [u8; 32],
}

pub fn header(alg: &str, kid: KeyId) -> Test<Vec<u8>> {
    let header = Header {
        alg: BoundedString::new(alg)?,
        kid: kid.to_bytes(),
    };
    Ok(encode_column(&header)?.into_vec())
}

#[derive(Clone)]
pub struct Parts {
    pub header: Vec<u8>,
    pub payload: Vec<u8>,
    pub signature: Vec<u8>,
}

impl Parts {
    pub fn of(token: &str) -> Test<Self> {
        let parts = token
            .split('.')
            .map(|part| URL_SAFE_NO_PAD.decode(part))
            .collect::<Result<Vec<_>, _>>()?;
        let [header, payload, signature] =
            <[Vec<u8>; 3]>::try_from(parts).map_err(|_| "a token has three segments")?;
        Ok(Self {
            header,
            payload,
            signature,
        })
    }

    pub fn token(&self) -> String {
        [&self.header, &self.payload, &self.signature]
            .map(|part| URL_SAFE_NO_PAD.encode(part))
            .join(".")
    }

    /// The bytes both signatures cover.
    pub fn signed(&self) -> Vec<u8> {
        [
            b"worth.sso.access-token.v1\0",
            self.header.as_slice(),
            &[0],
            &self.payload,
        ]
        .concat()
    }

    pub fn halves(&self) -> (&[u8], &[u8]) {
        self.signature.split_at(ML_DSA_65_SIGNATURE)
    }

    /// Whether each half verifies on its own, asked of the library directly.
    pub fn verify_halves(&self, key: &HybridVerifyingKey) -> (bool, bool) {
        let (signed, (ml_dsa_65, ed25519)) = (self.signed(), self.halves());
        (
            UnparsedPublicKey::new(&ML_DSA_65, key.ml_dsa_65())
                .verify(&signed, ml_dsa_65)
                .is_ok(),
            UnparsedPublicKey::new(&ED25519, key.ed25519())
                .verify(&signed, ed25519)
                .is_ok(),
        )
    }
}

/// `bytes` with its lowest bit at `index` inverted.
pub fn flip(bytes: &[u8], index: usize) -> Test<Vec<u8>> {
    let mut bytes = bytes.to_vec();
    *bytes.get_mut(index).ok_or("flip past the end")? ^= 1;
    Ok(bytes)
}
