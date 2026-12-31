//! An identity home on a RAM disk and a clock the test moves, keys sealed
//! as a deployment seals them, and a token taken apart by an independent
//! reading of the wire layout.
use aws_lc_rs::signature::{UnparsedPublicKey, ED25519, ML_DSA_65};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use std::{
    error::Error as StdError,
    sync::{Arc, Mutex},
    time::Duration,
};
use worth_query_decl::lowering::TableId;
use worth_query_decl::{BoundedString, EntityId, Timestamp, WorthBinaryValue};
use worth_query_host::{Home, HomeId, KmsScope};
use worth_query_open::{CursorKey, HomeConfig, LocalKmsProvider, ManualClock, RamDisk, RamMedia};
use worth_sso::*;
use worth_value::{
    encode_column, CipherSuite, DataKey, Error as ValueError, KeyProvider, KeyVersion, MasterKey,
    SecretBinding,
};

pub type Test<T = ()> = Result<T, Box<dyn StdError>>;

/// When every identity home's clock starts.
pub const NOW: Timestamp = Timestamp::from_unix_micros(1_000_000);
/// When an access token issued at [`NOW`] expires.
pub const EXPIRY: Timestamp = Timestamp::from_unix_micros(6_000_000);
pub const TTL: Duration = Duration::from_secs(5);
pub const REFRESH_TTL: Duration = Duration::from_secs(60);
pub const AUDIENCE: &str = "home-a";
pub const HOME: HomeId = HomeId::from_bytes([9; 16]);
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

    /// The custody an identity home seals its keys under.
    pub fn key_custody(self: &Arc<Self>) -> KeyCustody {
        KeyCustody {
            provider: self.clone(),
            scope: self.scope.clone(),
            home: HOME,
        }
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

/// The public key a [`Custody::drawing`] `seeds` creates first.
pub fn public_key(seeds: [u8; 64]) -> Test<HybridVerifyingKey> {
    let custody = Custody::drawing(seeds)?;
    let (key, _) = HybridSigningKey::create(&custody, custody.binding())?;
    Ok(key.verifying_key().clone())
}

pub fn subject(n: u8) -> SubjectId {
    SubjectId::new([1; 16], [n; 16])
}

pub fn auth(subject: SubjectId) -> SubjectAuth<'static> {
    SubjectAuth {
        subject,
        purpose: None,
        audience: AUDIENCE,
        ttl: TTL,
        refresh_ttl: REFRESH_TTL,
    }
}

/// The claims of a session [`Idp::sign_in`] issued at [`NOW`].
pub fn claims(subject: SubjectId, issued: &IssuedSession) -> TokenClaims {
    TokenClaims {
        principal_key: subject.principal_key(),
        purpose: None,
        audience: AUDIENCE.into(),
        session_id: issued.family_id,
        sign_outs: 0,
        expires_at: EXPIRY,
        workload: None,
    }
}

/// An identity home on a RAM disk, reopened on the same disk at will.
pub struct Idp {
    pub idp: IdentityHome,
    pub home: Home<Identity>,
    pub clock: Arc<ManualClock>,
    pub custody: Arc<Custody>,
    disk: RamDisk,
}

impl Idp {
    pub fn new() -> Test<Self> {
        Self::with(Custody::new()?)
    }

    /// An identity home whose first key comes from `seeds`.
    pub fn drawing(seeds: [u8; 64]) -> Test<Self> {
        Self::with(Custody::drawing(seeds)?)
    }

    fn with(custody: Custody) -> Test<Self> {
        let clock = Arc::new(ManualClock::new(NOW));
        Self::open(RamDisk::new(), clock, Arc::new(custody))
    }

    fn open(disk: RamDisk, clock: Arc<ManualClock>, custody: Arc<Custody>) -> Test<Self> {
        let config = HomeConfig::new(HOME, clock.clone(), CursorKey::new([3; 32]));
        let (home, _) =
            worth_query_open::HomeBuilder::<Identity>::new(RamMedia::new(&disk), config)
                .provide(custody.key_custody())
                .open()?;
        let idp = IdentityHome::open(home.clone(), custody.key_custody())?;
        Ok(Self {
            idp,
            home,
            clock,
            custody,
            disk,
        })
    }

    /// The same identity home, closed and opened again from its disk.
    pub fn reopen(self) -> Test<Self> {
        let Self {
            idp,
            home,
            disk,
            clock,
            custody,
        } = self;
        drop((idp, home));
        Self::open(disk, clock, custody)
    }

    pub fn tokens(&self) -> TokenVerifier {
        self.idp.verifier(TokenPolicy::HybridPqOnly, AUDIENCE)
    }

    /// Registers subject `n` and signs it in.
    pub fn sign_in(&self, n: u8) -> Test<IssuedSession> {
        self.idp.register_subject(subject(n))?;
        Ok(self.idp.issue_session(auth(subject(n)))?)
    }
}

/// The header a token carries, declared here from the documented layout.
#[derive(WorthBinaryValue)]
#[worth(name = "worth.sso.token_header")]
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
