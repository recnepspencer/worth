//! The identity home's program: keyed home records, which never fork or
//! rewind, and one action that writes them. Spend-once facts (a used
//! grant, an ended family, a retired key, a counter step) are program
//! nonces, which a restore re-applies even when it rewinds the records.
use std::collections::BTreeSet;
use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, InlineBytes, RebacPolicy, SecretEnvelope,
    WorthAction, WorthRecord,
};
use worth_query_host::{Error, Timestamp, Value};

/// The longest audience a session names.
pub(crate) const AUDIENCE: usize = 128;
/// A principal's directory key, at most.
pub(crate) const PRINCIPAL_KEY: usize = 256;

/// Nonce spaces.
pub(crate) const USED_REFRESH: &str = "worth.sso.refresh";
pub(crate) const USED_CODE: &str = "worth.sso.code";
pub(crate) const ENDED_FAMILY: &str = "worth.sso.family-ended";
pub(crate) const RETIRED_KEY: &str = "worth.sso.key-retired";
pub(crate) const USED_CEREMONY: &str = "worth.sso.ceremony";
pub(crate) const USED_RECOVERY: &str = "worth.sso.recovery";
pub(crate) const USED_TOTP_STEP: &str = "worth.sso.totp-step";
pub(crate) const USED_TX: &str = "worth.sso.tx";

/// An OAuth client id, at most.
pub(crate) const CLIENT: usize = 128;
/// A redirect URI, at most.
pub(crate) const URI: usize = 2048;
/// A `state`, `nonce` or `scope` parameter, at most.
pub(crate) const PARAM: usize = 512;

/// One sign-in on one device, and the refresh chain it rotates through.
#[derive(Clone, Debug, WorthRecord)]
#[worth(record = "worth.sso.family", key(family))]
pub(crate) struct Family {
    pub family: InlineBytes<16>,
    pub subject: InlineBytes<PRINCIPAL_KEY>,
    /// How many times the family rotated.
    pub generation: u64,
    /// The digest of the one refresh token that may rotate it next.
    pub refresh: InlineBytes<48>,
    pub revoked: bool,
    pub purpose: Option<u32>,
    pub audience: BoundedString<AUDIENCE>,
    /// The subject's sign-out count when the family began.
    pub logout: u64,
    /// Each access token's lifetime, in microseconds.
    pub ttl: u64,
    pub refresh_expires_at: Timestamp,
}

/// Which family and generation a refresh token was minted for.
#[derive(Clone, WorthRecord)]
#[worth(record = "worth.sso.refresh_grant", key(digest))]
pub(crate) struct RefreshGrant {
    pub digest: InlineBytes<48>,
    pub family: InlineBytes<16>,
    pub generation: u64,
}

/// An authorization code: what it was issued for, and the family its
/// exchange began.
#[derive(Clone, WorthRecord)]
#[worth(record = "worth.sso.code_grant", key(digest))]
pub(crate) struct CodeGrant {
    pub digest: InlineBytes<48>,
    pub subject: InlineBytes<PRINCIPAL_KEY>,
    pub purpose: Option<u32>,
    pub audience: BoundedString<AUDIENCE>,
    pub ttl: u64,
    pub refresh_ttl: u64,
    pub expires_at: Timestamp,
    pub family: Option<InlineBytes<16>>,
}

/// A signing key's sealed seeds and the classical keys allowed to sign
/// for it.
#[derive(Clone, WorthRecord)]
#[worth(record = "worth.sso.signing_key", key(key))]
pub(crate) struct SigningKey {
    pub key: InlineBytes<32>,
    pub seeds: SecretEnvelope,
    pub eddsa_interop: Option<InlineBytes<32>>,
    pub es256_interop: Option<InlineBytes<65>>,
}

/// The ring: its active key and every key it ever held.
#[derive(Clone, WorthRecord)]
#[worth(record = "worth.sso.key_ring", key(slot))]
pub(crate) struct KeyRing {
    pub slot: u64,
    pub active: InlineBytes<32>,
    pub keys: BTreeSet<InlineBytes<32>>,
}

/// Where a nonce-chain counter last stood: a hint, since a restore can
/// rewind it while the chain's nonces stay spent.
#[derive(Clone, WorthRecord)]
#[worth(record = "worth.sso.counter", key(counter))]
pub(crate) struct Counter {
    pub counter: InlineBytes<320>,
    pub count: u64,
}

/// A subject's passkey, keyed by the SHA-256 of its credential id.
#[derive(Clone, WorthRecord)]
#[worth(record = "worth.sso.passkey", key(credential))]
pub(crate) struct Passkey {
    pub credential: InlineBytes<32>,
    pub subject: InlineBytes<PRINCIPAL_KEY>,
    /// The COSE algorithm identifier.
    pub alg: i64,
    pub public_key: InlineBytes<65>,
    pub sign_count: u64,
    pub backed_up: bool,
}

/// A WebAuthn challenge the home drew, for one ceremony until it expires.
#[derive(Clone, WorthRecord)]
#[worth(record = "worth.sso.ceremony", key(challenge))]
pub(crate) struct Ceremony {
    pub challenge: InlineBytes<32>,
    pub kind: u8,
    /// Who must answer it; any subject's passkey may answer a sign-in.
    pub subject: Option<InlineBytes<PRINCIPAL_KEY>>,
    pub expires_at: Timestamp,
}

/// A recovery code's digest, valid while its set is the subject's latest.
#[derive(Clone, WorthRecord)]
#[worth(record = "worth.sso.recovery_code", key(digest))]
pub(crate) struct RecoveryGrant {
    pub digest: InlineBytes<48>,
    pub subject: InlineBytes<PRINCIPAL_KEY>,
    pub set: u64,
}

/// A subject's TOTP seed, sealed under the home's custody.
#[derive(Clone, WorthRecord)]
#[worth(record = "worth.sso.totp", key(subject))]
pub(crate) struct TotpSeed {
    pub subject: InlineBytes<PRINCIPAL_KEY>,
    pub seed: SecretEnvelope,
    /// 0 for HMAC-SHA1, 1 for HMAC-SHA256.
    pub algorithm: u8,
}

/// An authorization request waiting for its user to sign in.
#[derive(Clone, WorthRecord)]
#[worth(record = "worth.sso.auth_tx", key(tx))]
pub(crate) struct AuthTx {
    pub tx: InlineBytes<48>,
    pub client: BoundedString<CLIENT>,
    pub redirect_uri: BoundedString<URI>,
    pub code_challenge: InlineBytes<32>,
    pub state: BoundedString<PARAM>,
    pub nonce: BoundedString<PARAM>,
    pub scope: BoundedString<PARAM>,
    pub purpose: Option<u32>,
    pub expires_at: Timestamp,
}

/// What an OIDC code binds beyond its session: the client, the exact
/// redirect, the PKCE challenge and the ID token's nonce.
#[derive(Clone, WorthRecord)]
#[worth(record = "worth.sso.oidc_code", key(digest))]
pub(crate) struct OidcCode {
    pub digest: InlineBytes<48>,
    pub client: BoundedString<CLIENT>,
    pub redirect_uri: BoundedString<URI>,
    pub code_challenge: InlineBytes<32>,
    pub nonce: BoundedString<PARAM>,
}

/// A browser's cookie: the digest of its grant and the family it holds.
#[derive(Clone, WorthRecord)]
#[worth(record = "worth.sso.cookie", key(digest))]
pub(crate) struct CookieGrant {
    pub digest: InlineBytes<48>,
    pub family: InlineBytes<16>,
}

/// Writes the identity home's records. Only this crate runs it.
#[derive(WorthAction)]
#[worth(
    action = "worth.sso.record",
    writes(
        Family,
        RefreshGrant,
        CodeGrant,
        SigningKey,
        KeyRing,
        Counter,
        Passkey,
        Ceremony,
        RecoveryGrant,
        TotpSeed,
        AuthTx,
        OidcCode,
        CookieGrant
    )
)]
pub(crate) struct Record {}

// The identity home's program. Open a `Home<Identity>` and hand it to
// `IdentityHome::open`.
worth_program! {
    pub struct Identity;
    name: "worth.sso.identity",
    records: [Family, RefreshGrant, CodeGrant, SigningKey, KeyRing, Counter, Passkey, Ceremony,
        RecoveryGrant, TotpSeed, AuthTx, OidcCode, CookieGrant],
    actions: [Record],
    authorization: BranchAuthorization::all_from(RebacPolicy::new())
}

/// The key of a record keyed by one byte string.
pub(crate) fn key(bytes: &[u8]) -> Result<[Value; 1], Error> {
    Ok([Value::Bytes(worth_value::InlineBytes::try_new(bytes)?)])
}

pub(crate) fn bytes<const N: usize>(bytes: &[u8]) -> Result<InlineBytes<N>, Error> {
    Ok(InlineBytes::new(bytes)?)
}
