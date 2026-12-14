use crate::key_id::KeyId;
use std::fmt;

/// Why a key, token or credential was refused.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Error {
    /// Sealing, opening or framing refused in `worth-value`.
    Custody(worth_value::Error),
    /// Key material is not a valid key of the named algorithm.
    KeyRejected { algorithm: &'static str },
    /// The cryptographic library refused to sign.
    SigningFailed,
    /// The ring already holds this key, or retired it.
    KeyAlreadyKnown(KeyId),
    /// No key in the ring has this id.
    UnknownKey(KeyId),
    /// The key was retired and verifies nothing.
    RetiredKey(KeyId),
    /// The active key still signs, so it cannot be retired.
    ActiveKeyCannotRetire,
    /// An interop key repeats the Ed25519 half of its hybrid key.
    InteropKeyReused,
    /// The request does not carry exactly one bearer token.
    MissingCredential,
    /// The token is not three canonical segments of a supported layout.
    MalformedToken,
    /// The token's algorithm is not one the policy admits.
    AlgorithmRefused,
    /// A required signature does not verify.
    SignatureInvalid,
    /// The home's clock reached the token's expiry.
    Expired,
    /// The login this token belongs to has ended.
    SessionRevoked,
    /// The claims name no principal, or one longer than a directory key.
    ClaimsRefused,
}

impl From<worth_value::Error> for Error {
    fn from(error: worth_value::Error) -> Self {
        Self::Custody(error)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Custody(error) => write!(f, "key custody refused: {error}"),
            Self::KeyRejected { algorithm } => write!(
                f,
                "the key material is not a valid {algorithm} key; supply the bytes its owner exported"
            ),
            Self::SigningFailed => f.write_str("signing failed; retry, then rotate the key"),
            Self::KeyAlreadyKnown(id) => write!(
                f,
                "signing key {id} is already in the ring or was retired; rotate to a new key"
            ),
            Self::UnknownKey(id) => write!(f, "no signing key {id} is in the ring"),
            Self::RetiredKey(id) => write!(f, "signing key {id} was retired; sign in again"),
            Self::ActiveKeyCannotRetire => {
                f.write_str("the active key still signs; rotate to another key before retiring it")
            }
            Self::InteropKeyReused => f.write_str(
                "an interop key must not repeat the hybrid key's Ed25519 half; generate a separate key",
            ),
            Self::MissingCredential => {
                f.write_str("send exactly one `Authorization: Bearer <token>` header")
            }
            Self::MalformedToken => f.write_str("the access token is not in its canonical layout"),
            Self::AlgorithmRefused => {
                f.write_str("the token policy does not admit this signature algorithm")
            }
            Self::SignatureInvalid => f.write_str("a required token signature does not verify"),
            Self::Expired => f.write_str("the access token has expired; refresh it"),
            Self::SessionRevoked => f.write_str("the session has ended; sign in again"),
            Self::ClaimsRefused => {
                f.write_str("a token names a principal by a directory key of 1 to 256 bytes")
            }
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        if let Self::Custody(error) = self {
            Some(error)
        } else {
            None
        }
    }
}
