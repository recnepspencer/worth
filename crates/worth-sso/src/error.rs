use crate::key_id::KeyId;
use std::fmt;

/// Why a key, token, grant or session was refused. Report the refusals
/// of a grant to a client as OAuth's `invalid_grant`, and log the reason.
#[derive(Clone, Debug)]
pub enum Error {
    /// Sealing, opening or framing refused in `worth-value`.
    Custody(worth_value::Error),
    /// The identity home refused a read or write.
    Home(worth_query_host::Error),
    /// The system's randomness failed.
    RandomUnavailable,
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
    /// A signing domain is this crate's own, or is not one NUL-terminated
    /// label holding no other NUL.
    DomainRefused,
    /// The home's clock reached the token's, code's or family's expiry.
    Expired,
    /// The token is for another audience than the one checking it.
    AudienceRefused,
    /// The sign-in this token or grant belongs to was ended.
    FamilyRevoked,
    /// A refresh token or code was presented after it was used, so its
    /// family was ended.
    TokenReuseDetected,
    /// The subject is deactivated, or was never registered.
    PrincipalSuspended,
    /// The identity home holds no grant with this digest.
    UnknownGrant,
    /// A grant is not 43 base64url characters.
    MalformedGrant,
    /// A session's lifetimes or audience are out of range.
    SessionRefused,
    /// The claims name no principal, or one longer than a directory key.
    ClaimsRefused,
    /// A passkey assertion, recovery code or one-time password does not
    /// prove the subject, or its challenge expired or was answered.
    CredentialRefused,
    /// An OAuth request names an unregistered client, redirect, scope or
    /// PKCE method.
    ClientRefused,
    /// The subject failed too many one-time passwords this hour.
    TooManyAttempts,
    /// A workload's name, audience or token lifetime is out of range, or
    /// its name or certificate is already registered.
    WorkloadRefused,
    /// The workload was revoked.
    WorkloadRevoked,
    /// A client assertion was presented after its `jti` was used.
    AssertionReplayed,
    /// A revocation delta is not signed by both halves of a pinned key
    /// the delta trusts, does not advance the epoch, or is already stale.
    DeltaRefused,
    /// The App Home's revocations are older than its policy allows.
    RevocationStale,
    /// The live revocations no longer fit the window or one delta.
    WindowFull,
    /// A [`WorthSso`](crate::WorthSso) setting is malformed, or a router
    /// already serves one of its paths.
    InvalidConfig,
    /// An external provider's registration, answer or ID token is refused:
    /// its issuer, audience, nonce, algorithm, signature, `at_hash`, time
    /// window or subject.
    FederationRefused,
    /// An external provider's metadata, keys or token endpoint could not
    /// be reached, or the request was cancelled.
    ProviderUnavailable,
    /// A SCIM request is malformed, or names a member that is not
    /// provisioned.
    ProvisioningRefused,
    /// No SCIM user or group by this id is provisioned.
    NotProvisioned,
    /// A step-up authenticator was asked to bind the identity home itself
    /// as an application.
    BindingRefused,
    /// A SCIM user or group by this id or `userName` is already
    /// provisioned.
    AlreadyProvisioned,
}

impl From<worth_value::Error> for Error {
    fn from(error: worth_value::Error) -> Self {
        Self::Custody(error)
    }
}

impl From<worth_query_host::Error> for Error {
    fn from(error: worth_query_host::Error) -> Self {
        Self::Home(error)
    }
}

impl From<worth_query_decl::Error> for Error {
    fn from(error: worth_query_decl::Error) -> Self {
        Self::Home(error.into())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Custody(error) => write!(f, "key custody refused: {error}"),
            Self::Home(error) => write!(f, "the identity home refused: {error}"),
            Self::RandomUnavailable => f.write_str("the system's randomness failed; retry"),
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
            Self::DomainRefused => f.write_str(
                "a signing domain is one label outside `worth.sso.`, with a single NUL at its end",
            ),
            Self::Expired => f.write_str("the token or grant has expired; sign in again"),
            Self::AudienceRefused => f.write_str("the token was issued for another audience"),
            Self::FamilyRevoked => f.write_str("the session has ended; sign in again"),
            Self::TokenReuseDetected => f.write_str(
                "a used refresh token or code was presented again, so its session ended; sign in again",
            ),
            Self::PrincipalSuspended => f.write_str("the subject is not active; reactivate it first"),
            Self::UnknownGrant => f.write_str("no session holds this grant; sign in again"),
            Self::MalformedGrant => f.write_str("a grant is 43 base64url characters"),
            Self::SessionRefused => f.write_str(
                "a session needs an audience of 1 to 128 bytes and an access lifetime of at least 1µs within its refresh lifetime",
            ),
            Self::ClaimsRefused => {
                f.write_str("a token names a principal by a directory key of 1 to 256 bytes")
            }
            Self::CredentialRefused => {
                f.write_str("the credential does not prove the subject; begin the ceremony again")
            }
            Self::ClientRefused => f.write_str(
                "the request names an unregistered client, redirect URI or scope, or lacks S256 PKCE",
            ),
            Self::TooManyAttempts => {
                f.write_str("too many one-time passwords failed; wait for the next hour")
            }
            Self::WorkloadRefused => f.write_str(
                "a workload needs a new name of 1 to 64 bytes of [a-z0-9._-], an unregistered certificate, an audience of 1 to 128 bytes and a token lifetime of 1µs to one hour",
            ),
            Self::WorkloadRevoked => f.write_str("the workload was revoked; register a new one"),
            Self::AssertionReplayed => {
                f.write_str("the client assertion's jti was already used; sign a new assertion")
            }
            Self::DeltaRefused => f.write_str(
                "the revocation delta is not signed by a pinned key it trusts, does not advance the epoch, or is stale",
            ),
            Self::RevocationStale => f.write_str(
                "revocations from the identity home are stale; reconnect to its watermark",
            ),
            Self::WindowFull => f.write_str(
                "too many revocations are still live to publish; wait until their tokens expire",
            ),
            Self::InvalidConfig => f.write_str(
                "the issuer must be an https origin without a path, the login page a path or URL without a query, each client registered once with a redirect URI, and no other route may hold an /auth, /oauth or /.well-known path",
            ),
            Self::FederationRefused => f.write_str(
                "the external provider or its ID token is refused: check its id ([a-z0-9-], 1 to 32 bytes), issuer, client id, algorithms and clock",
            ),
            Self::ProviderUnavailable => {
                f.write_str("the external provider could not be reached; retry")
            }
            Self::ProvisioningRefused => {
                f.write_str("the SCIM request is malformed or names a member never provisioned")
            }
            Self::NotProvisioned => f.write_str("no SCIM resource by this id is provisioned"),
            Self::BindingRefused => f.write_str(
                "the identity home cannot be its own application; bind the application's home",
            ),
            Self::AlreadyProvisioned => {
                f.write_str("a SCIM resource by this id or userName is already provisioned")
            }
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        if let Self::Custody(error) = self {
            Some(error)
        } else if let Self::Home(error) = self {
            Some(error)
        } else {
            None
        }
    }
}
