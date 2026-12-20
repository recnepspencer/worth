//! The one refusal type of `worth-value`.

use std::fmt;

/// Why a value, codec, secret or clock operation refused.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Error {
    /// The input ended `needed` bytes before the value did.
    Truncated { needed: usize, available: usize },
    /// Bytes remained after a complete top-level value.
    TrailingBytes { extra: usize },
    /// A boolean or option tag byte other than 0 or 1.
    InvalidBool { byte: u8 },
    /// An enum tag no variant declares.
    UnknownTag { tag: u16 },
    /// Well-formed bytes that are not the one canonical encoding.
    NonCanonical { reason: &'static str },
    /// A declared element count cannot fit in the remaining input.
    CountExceedsInput { count: u64, remaining: usize },
    /// A value exceeds a declared size bound.
    TooLarge { length: usize, maximum: usize },
    /// A decode would pass its budget's `what` (`bytes`, `depth` or
    /// `items`), at most `maximum`.
    OverBudget { what: &'static str, maximum: u64 },
    /// The bytes were written for a different type.
    FingerprintMismatch { expected: u64, found: u64 },
    /// A type names an earlier layout `version` it has no decoder for.
    UnsupportedVersion { version: u16 },
    /// Text bytes are not UTF-8.
    InvalidUtf8,
    /// The allocator refused a bounded reservation.
    AllocationFailed,
    /// A decimal, date or time outside its representable range.
    OutOfRange { what: &'static str },
    /// Text that does not parse as the named scalar.
    InvalidText { what: &'static str },
    /// A row or value does not match its schema descriptor.
    SchemaMismatch { field: String, reason: &'static str },
    /// Key material that does not decode as the named key.
    InvalidKey { what: &'static str },
    /// The key provider could not serve the request.
    KeyUnavailable,
    /// The key provider refused the scope or version.
    KeyScopeDenied,
    /// The key version that sealed this secret was retired.
    KeyVersionRetired,
    /// A sealed secret failed authentication or framing.
    SecretTampered,
    /// The operating system could not supply randomness.
    RandomnessUnavailable,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated { needed, available } => write!(
                f,
                "input ends early: {needed} more bytes needed, {available} available; supply the complete encoding"
            ),
            Self::TrailingBytes { extra } => write!(
                f,
                "{extra} bytes follow a complete value; decode exactly one value per buffer"
            ),
            Self::InvalidBool { byte } => write!(
                f,
                "byte {byte:#04x} is not a canonical boolean or option tag; only 0x00 and 0x01 are accepted"
            ),
            Self::UnknownTag { tag } => write!(
                f,
                "enum tag {tag} is not declared; decode with the schema version that wrote it"
            ),
            Self::NonCanonical { reason } => {
                write!(f, "non-canonical encoding: {reason}; re-encode the value with the canonical encoder")
            }
            Self::CountExceedsInput { count, remaining } => write!(
                f,
                "a collection claims {count} elements but only {remaining} bytes remain; the length prefix is corrupt"
            ),
            Self::TooLarge { length, maximum } => write!(
                f,
                "value is {length} bytes but at most {maximum} are allowed; store it as a blob instead"
            ),
            Self::OverBudget { what, maximum } => write!(
                f,
                "decoding passes its {what} budget of {maximum}; the value is larger or deeper than a reader admits"
            ),
            Self::FingerprintMismatch { expected, found } => write!(
                f,
                "bytes carry type fingerprint {found:#018x} but {expected:#018x} was requested; decode with the type that wrote them"
            ),
            Self::UnsupportedVersion { version } => write!(
                f,
                "layout version {version} is admitted but has no decoder; implement decode_layout for it"
            ),
            Self::InvalidUtf8 => f.write_str("text is not valid UTF-8; use InlineBytes for arbitrary bytes"),
            Self::AllocationFailed => f.write_str("the allocator refused a bounded reservation; free memory and retry"),
            Self::OutOfRange { what } => write!(f, "{what} is outside its representable range"),
            Self::InvalidText { what } => write!(f, "text is not a valid {what}"),
            Self::SchemaMismatch { field, reason } => {
                write!(f, "field `{field}` does not match the schema: {reason}")
            }
            Self::InvalidKey { what } => write!(f, "the key material is not a valid {what}; supply the key its owner exported"),
            Self::KeyUnavailable => f.write_str("the key provider is unavailable; retry once it is reachable"),
            Self::KeyScopeDenied => f.write_str("the key provider refused this key scope or version"),
            Self::KeyVersionRetired => f.write_str(
                "the sealing key version is retired; rotate secrets before retiring a version",
            ),
            Self::SecretTampered => f.write_str(
                "the sealed secret failed authentication; it was altered or belongs to another field",
            ),
            Self::RandomnessUnavailable => f.write_str("operating system randomness is unavailable"),
        }
    }
}

impl std::error::Error for Error {}
