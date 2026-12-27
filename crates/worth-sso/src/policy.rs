use aws_lc_rs::digest::{Algorithm, SHA256, SHA512};
use aws_lc_rs::error::{KeyRejected, Unspecified};
use aws_lc_rs::signature::{ParsedPublicKey, UnparsedPublicKey, ECDSA_P256_SHA256_FIXED, ED25519};

/// A classical signature algorithm some external relying parties still need.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum InteropAlg {
    EdDsa,
    Es256,
}

/// How a JWK carries public-key coordinates for a [`SignatureAlgorithm`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum JwkKeyEncoding {
    /// Raw public key in `x` (with `y` absent).
    OkpRaw,
    /// Uncompressed EC point `0x04 || x || y`.
    EcUncompressed,
}

/// Single descriptor table row for a classical signature algorithm: wire name,
/// explicit stable bit id, key metadata, JWK coordinates, verification and
/// `at_hash` digest. Adding an algorithm touches one row here.
pub(crate) struct SignatureAlgorithm {
    pub alg: InteropAlg,
    pub wire_name: &'static str,
    pub key_label: &'static str,
    pub jwk_kty: &'static str,
    pub jwk_crv: &'static str,
    pub jwk_encoding: JwkKeyEncoding,
    /// Explicit stable bit for persisted algorithm sets and interop key maps
    /// (never derived from array order).
    pub wire_bit: u8,
    pub public_key_len: usize,
    pub aliases_hybrid_ed25519: bool,
    pub parse_public: fn(&[u8]) -> Result<ParsedPublicKey, KeyRejected>,
    pub verify_unparsed: fn(&[u8], &[u8], &[u8]) -> Result<(), Unspecified>,
    pub hash_alg: &'static Algorithm,
}

fn parse_ed25519(bytes: &[u8]) -> Result<ParsedPublicKey, KeyRejected> {
    ParsedPublicKey::new(&ED25519, bytes)
}

fn parse_es256(bytes: &[u8]) -> Result<ParsedPublicKey, KeyRejected> {
    ParsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, bytes)
}

fn verify_ed25519(key: &[u8], msg: &[u8], sig: &[u8]) -> Result<(), Unspecified> {
    UnparsedPublicKey::new(&ED25519, key).verify(msg, sig)
}

fn verify_es256(key: &[u8], msg: &[u8], sig: &[u8]) -> Result<(), Unspecified> {
    UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, key).verify(msg, sig)
}

const ED_DSA_DESCRIPTOR: SignatureAlgorithm = SignatureAlgorithm {
    alg: InteropAlg::EdDsa,
    wire_name: "EdDSA",
    key_label: "Ed25519",
    jwk_kty: "OKP",
    jwk_crv: "Ed25519",
    jwk_encoding: JwkKeyEncoding::OkpRaw,
    wire_bit: 1 << 0,
    public_key_len: 32,
    aliases_hybrid_ed25519: true,
    parse_public: parse_ed25519,
    verify_unparsed: verify_ed25519,
    hash_alg: &SHA512,
};

const ES_256_DESCRIPTOR: SignatureAlgorithm = SignatureAlgorithm {
    alg: InteropAlg::Es256,
    wire_name: "ES256",
    key_label: "ECDSA P-256",
    jwk_kty: "EC",
    jwk_crv: "P-256",
    jwk_encoding: JwkKeyEncoding::EcUncompressed,
    wire_bit: 1 << 1,
    public_key_len: 65,
    aliases_hybrid_ed25519: false,
    parse_public: parse_es256,
    verify_unparsed: verify_es256,
    hash_alg: &SHA256,
};

/// The one registry of supported classical interop signature algorithms.
pub(crate) const SIGNATURE_ALGORITHMS: [&SignatureAlgorithm; 2] =
    [&ED_DSA_DESCRIPTOR, &ES_256_DESCRIPTOR];

impl InteropAlg {
    pub(crate) const fn descriptor(self) -> &'static SignatureAlgorithm {
        match self {
            Self::EdDsa => &ED_DSA_DESCRIPTOR,
            Self::Es256 => &ES_256_DESCRIPTOR,
        }
    }

    pub(crate) fn from_wire_name(name: &str) -> Option<Self> {
        SIGNATURE_ALGORITHMS
            .into_iter()
            .find(|row| row.wire_name == name)
            .map(|row| row.alg)
    }

    pub(crate) fn from_wire_bit(bit: u8) -> Option<Self> {
        SIGNATURE_ALGORITHMS
            .into_iter()
            .find(|row| row.wire_bit == bit)
            .map(|row| row.alg)
    }

    pub(crate) fn from_jwk(kty: &str, crv: &str) -> Option<&'static SignatureAlgorithm> {
        SIGNATURE_ALGORITHMS
            .into_iter()
            .find(|row| row.jwk_kty == kty && row.jwk_crv == crv)
    }

    pub(crate) fn encode_bits(algs: &[Self]) -> u8 {
        SIGNATURE_ALGORITHMS
            .into_iter()
            .filter(|row| algs.contains(&row.alg))
            .fold(0, |bits, row| bits | row.wire_bit)
    }

    pub(crate) fn decode_bits(bits: u8) -> Vec<Self> {
        SIGNATURE_ALGORITHMS
            .into_iter()
            .filter(|row| bits & row.wire_bit != 0)
            .map(|row| row.alg)
            .collect()
    }
}

/// Which signature algorithms a verifier admits.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TokenPolicy {
    /// Both halves of the hybrid signature, and nothing else.
    #[default]
    HybridPqOnly,
    /// Hybrid tokens, and classical tokens of the listed algorithms.
    InteropAllowed(&'static [InteropAlg]),
}

/// Every algorithm a token header can name. There is no unsigned variant,
/// so a header naming one does not parse.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TokenAlg {
    Hybrid,
    Interop(InteropAlg),
}

impl TokenAlg {
    const HYBRID_WIRE_NAME: &'static str = "MLDSA65-Ed25519";

    pub(crate) const fn wire_name(self) -> &'static str {
        match self {
            Self::Hybrid => Self::HYBRID_WIRE_NAME,
            Self::Interop(alg) => alg.descriptor().wire_name,
        }
    }

    pub(crate) fn from_wire_name(name: &str) -> Option<Self> {
        if name == Self::HYBRID_WIRE_NAME {
            return Some(Self::Hybrid);
        }
        InteropAlg::from_wire_name(name).map(Self::Interop)
    }
}
