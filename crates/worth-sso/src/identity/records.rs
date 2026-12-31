//! The identity home's keyed home records, which never fork or rewind.
//! Spend-once facts (a used grant, an ended family, a retired key, a
//! counter step) are program nonces, which a restore re-applies even when
//! it rewinds the records.
use std::collections::{BTreeMap, BTreeSet};
use worth_query_decl::{
    lowering::SecretEnvelope, BoundedString, InlineBytes, Timestamp, WorthBinaryValue, WorthEntity,
    WorthQuery, WorthRecord,
};
use worth_query_host::Error;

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
pub(crate) const USED_ASSERTION: &str = "worth.sso.assertion";
pub(crate) const REVOKED_WORKLOAD: &str = "worth.sso.workload-revoked";
pub(crate) const USED_FEDERATION: &str = "worth.sso.federation-tx";

/// An external provider's id, at most.
pub(crate) const PROVIDER: usize = 32;
/// A group's name at its provider, at most.
pub(crate) const GROUP: usize = 128;
/// The most groups a principal is claimed into, and members a group has.
pub(crate) const MEMBERS: usize = 1024;
/// A provider id, `:` and a SCIM `userName`, at most.
pub(crate) const NAME: usize = PROVIDER + 1 + PARAM;

/// A workload's name, at most.
pub(crate) const WORKLOAD_NAME: usize = 64;
/// The most delegations one workload holds at once.
pub(crate) const DELEGATIONS: usize = 64;
/// A signed revocation delta page, at most: delivered as one row of one
/// `worth-net` projection frame (well under the 16 KiB frame cap).
pub(crate) const SIGNED_DELTA_BYTES: usize = 12 * 1024;

/// An OAuth client id, at most.
pub(crate) const CLIENT: usize = 128;
/// A redirect URI, at most.
pub(crate) const URI: usize = 2048;
/// A `state`, `nonce` or `scope` parameter, at most.
pub(crate) const PARAM: usize = 512;

/// One sign-in on one device, and the refresh chain it rotates through.
#[derive(Clone, Debug, WorthRecord)]
#[worth(name = "worth.sso.family", key(family))]
pub(crate) struct Family {
    pub family: InlineBytes<16>,
    pub subject: InlineBytes<PRINCIPAL_KEY>,
    /// How many times the family rotated.
    pub generation: u64,
    /// The digest of the one refresh token that may rotate it next.
    pub refresh: InlineBytes<48>,
    pub purpose: Option<u32>,
    pub audience: BoundedString<AUDIENCE>,
    /// The subject's sign-out count when the family began.
    pub logout: u64,
    /// Each access token's lifetime, in microseconds.
    pub ttl: u64,
    pub refresh_expires_at: Timestamp,
}

/// A workload's own governance-created family (separated from action-written
/// [`Family`] so governance and action record planes stay disjoint).
#[derive(Clone, Debug, WorthRecord)]
#[worth(name = "worth.sso.workload_family", key(family), governed)]
pub(crate) struct WorkloadFamily {
    pub family: InlineBytes<16>,
    pub subject: InlineBytes<PRINCIPAL_KEY>,
    pub generation: u64,
    pub refresh: InlineBytes<48>,
    pub purpose: Option<u32>,
    pub audience: BoundedString<AUDIENCE>,
    pub logout: u64,
    pub ttl: u64,
    pub refresh_expires_at: Timestamp,
}

impl From<WorkloadFamily> for Family {
    fn from(w: WorkloadFamily) -> Self {
        Self {
            family: w.family,
            subject: w.subject,
            generation: w.generation,
            refresh: w.refresh,
            purpose: w.purpose,
            audience: w.audience,
            logout: w.logout,
            ttl: w.ttl,
            refresh_expires_at: w.refresh_expires_at,
        }
    }
}

/// Which family and generation a refresh token was minted for.
#[derive(Clone, WorthRecord)]
#[worth(name = "worth.sso.refresh_grant", key(digest))]
pub(crate) struct RefreshGrant {
    pub digest: InlineBytes<48>,
    pub family: InlineBytes<16>,
    pub generation: u64,
}

/// An authorization code: what it was issued for, and the family its
/// exchange began.
#[derive(Clone, WorthRecord)]
#[worth(name = "worth.sso.code_grant", key(digest), expiring, ttl_secs = 60)]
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
/// for it, keyed by each algorithm's explicit wire bit.
#[derive(Clone, WorthRecord)]
#[worth(name = "worth.sso.signing_key", key(key))]
pub(crate) struct SigningKey {
    pub key: InlineBytes<32>,
    pub seeds: SecretEnvelope,
    pub interop: BTreeMap<u8, InlineBytes<65>>,
}

/// The ring: its active key and every key it ever held.
#[derive(Clone, WorthRecord)]
#[worth(name = "worth.sso.key_ring", key(slot))]
pub(crate) struct KeyRing {
    pub slot: u64,
    pub active: InlineBytes<32>,
    pub keys: BTreeSet<InlineBytes<32>>,
}

/// Where a nonce-chain counter last stood for action-originated steps: a hint,
/// since a restore can rewind it while the chain's nonces stay spent.
#[derive(Clone, WorthRecord)]
#[worth(name = "worth.sso.counter", key(counter))]
pub(crate) struct Counter {
    pub counter: InlineBytes<320>,
    pub count: u64,
}

/// Where a nonce-chain counter last stood for governance-originated steps.
#[derive(Clone, WorthRecord)]
#[worth(name = "worth.sso.gov_counter", key(counter), governed)]
pub(crate) struct GovCounter {
    pub counter: InlineBytes<320>,
    pub count: u64,
}

/// A subject's passkey, keyed by the SHA-256 of its credential id.
#[derive(Clone, WorthRecord)]
#[worth(name = "worth.sso.passkey", key(credential))]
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
#[worth(name = "worth.sso.ceremony", key(challenge), expiring, ttl_secs = 300)]
pub(crate) struct Ceremony {
    pub challenge: InlineBytes<32>,
    pub kind: u8,
    /// Who must answer it; any subject's passkey may answer a sign-in.
    pub subject: Option<InlineBytes<PRINCIPAL_KEY>>,
    pub expires_at: Timestamp,
}

/// A recovery code's digest, valid while its set is the subject's latest.
#[derive(Clone, WorthRecord)]
#[worth(name = "worth.sso.recovery_code", key(digest))]
pub(crate) struct RecoveryGrant {
    pub digest: InlineBytes<48>,
    pub subject: InlineBytes<PRINCIPAL_KEY>,
    pub set: u64,
}

/// A subject's TOTP seed, sealed under the home's custody.
#[derive(Clone, WorthRecord)]
#[worth(name = "worth.sso.totp", key(subject))]
pub(crate) struct TotpSeed {
    pub subject: InlineBytes<PRINCIPAL_KEY>,
    pub seed: SecretEnvelope,
    /// 0 for HMAC-SHA1, 1 for HMAC-SHA256.
    pub algorithm: u8,
}

/// An authorization request waiting for its user to sign in.
#[derive(Clone, WorthRecord)]
#[worth(name = "worth.sso.auth_tx", key(tx), expiring, ttl_secs = 600)]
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
#[worth(name = "worth.sso.oidc_code", key(digest), expiring, ttl_secs = 60)]
pub(crate) struct OidcCode {
    pub digest: InlineBytes<48>,
    pub client: BoundedString<CLIENT>,
    pub redirect_uri: BoundedString<URI>,
    pub code_challenge: InlineBytes<32>,
    pub nonce: BoundedString<PARAM>,
}

/// A browser's cookie: the digest of its grant and the family it holds.
#[derive(Clone, WorthRecord)]
#[worth(name = "worth.sso.cookie", key(digest), expiring)]
pub(crate) struct CookieGrant {
    pub digest: InlineBytes<48>,
    pub family: InlineBytes<16>,
}

/// A registered workload: its credential, its terms, and the family its own
/// tokens belong to. Governance-written.
#[derive(Clone, WorthRecord)]
#[worth(name = "worth.sso.workload", key(name), governed)]
pub(crate) struct Workload {
    pub name: InlineBytes<WORKLOAD_NAME>,
    pub kind: u8,
    pub ml_dsa_65: Option<InlineBytes<1952>>,
    pub ed25519: Option<InlineBytes<32>>,
    pub certificate: Option<InlineBytes<32>>,
    pub purpose: u32,
    pub audience: BoundedString<AUDIENCE>,
    pub ttl: u64,
    pub family: InlineBytes<16>,
}

/// User delegations held by a workload. Action-written, separated from the
/// governance-written [`Workload`] registration.
#[derive(Clone, WorthRecord)]
#[worth(name = "worth.sso.workload_delegations", key(workload))]
pub(crate) struct WorkloadDelegations {
    pub workload: InlineBytes<WORKLOAD_NAME>,
    pub delegations: BTreeSet<InlineBytes<16>>,
}

/// Which workload presents the certificate with this SHA-256.
#[derive(Clone, WorthRecord)]
#[worth(name = "worth.sso.workload_cert", key(fingerprint), governed)]
pub(crate) struct WorkloadCert {
    pub fingerprint: InlineBytes<32>,
    pub name: InlineBytes<WORKLOAD_NAME>,
}

/// An external OpenID provider whose sign-ins this home accepts.
#[derive(Clone, WorthRecord)]
#[worth(name = "worth.sso.federation", key(id))]
pub(crate) struct Federation {
    pub id: InlineBytes<PROVIDER>,
    pub issuer: BoundedString<URI>,
    pub client_id: BoundedString<CLIENT>,
    /// The algorithms its ID tokens may use, one bit per `InteropAlg`.
    pub algs: u8,
    pub group_claim: Option<BoundedString<GROUP>>,
}

/// A sign-in sent to an external provider, until its callback returns.
#[derive(Clone, WorthRecord)]
#[worth(name = "worth.sso.federated_tx", key(state), expiring, ttl_secs = 600)]
pub(crate) struct FederatedTx {
    pub state: InlineBytes<48>,
    pub provider: BoundedString<PROVIDER>,
    pub nonce: BoundedString<64>,
    pub verifier: BoundedString<64>,
    pub expires_at: Timestamp,
}

/// A principal of an external provider: the name SCIM provisioned it
/// under, and the groups its provider's ID tokens last claimed.
#[derive(Clone, WorthRecord)]
#[worth(name = "worth.sso.federated_user", key(principal), governed)]
pub(crate) struct FederatedUser {
    pub principal: InlineBytes<PRINCIPAL_KEY>,
    pub user_name: Option<BoundedString<PARAM>>,
    pub claimed: BTreeSet<BoundedString<GROUP>>,
}

/// Which principal a provider's SCIM client named `userName`, keyed by
/// `<provider>:<userName>`.
#[derive(Clone, WorthRecord)]
#[worth(name = "worth.sso.federated_name", key(name), governed)]
pub(crate) struct FederatedName {
    pub name: InlineBytes<NAME>,
    pub principal: InlineBytes<PRINCIPAL_KEY>,
}

/// A group SCIM provisioned, and the principal keys of the members SCIM
/// gave it.
#[derive(Clone, WorthRecord)]
#[worth(name = "worth.sso.federated_group", key(principal), governed)]
pub(crate) struct FederatedGroup {
    pub principal: InlineBytes<PRINCIPAL_KEY>,
    pub members: BTreeSet<InlineBytes<PRINCIPAL_KEY>>,
}

/// A principal whose standing the identity home has set: enumerated
/// directly by native home-record prefix scan.
#[derive(Clone, WorthRecord)]
#[worth(name = "worth.sso.standing_entry", key(principal), governed)]
pub(crate) struct StandingEntry {
    pub principal: InlineBytes<PRINCIPAL_KEY>,
}

/// One active action-originated revocation whose tokens may still be live:
/// keyed by `b'f' || family_id[16]` (family end) or `b'p' || principal_key`
/// (sign-out cutoff). Expires automatically once every token it ends has expired.
#[derive(Clone, WorthRecord)]
#[worth(name = "worth.sso.revocation_entry", key(entry), expiring)]
pub(crate) struct RevocationEntry {
    pub entry: InlineBytes<{ 1 + PRINCIPAL_KEY }>,
    pub sign_outs: u64,
}

/// One active governance-originated revocation whose tokens may still be live.
#[derive(Clone, WorthRecord)]
#[worth(
    name = "worth.sso.gov_revocation_entry",
    key(entry),
    expiring,
    governed
)]
pub(crate) struct GovRevocationEntry {
    pub entry: InlineBytes<{ 1 + PRINCIPAL_KEY }>,
    pub sign_outs: u64,
}

/// Durable reconciliation effect enqueued on principal activation / SCIM
/// reactivation so bound App Homes converge via idempotent `catch_up`.
#[derive(Clone, Debug, WorthBinaryValue, worth_query_decl::WorthEffect)]
#[worth(
    name = "worth.sso.reconcile_standing",
    destination = 0x5753_534f_5354_4e44,
    operation = 1
)]
pub(crate) struct ReconcileStanding {
    pub principal: worth_value::RawBytes,
    pub revision: u64,
}

/// One page of the latest signed revocation delta, replaced on each publish.
// v2-guard: plain-data
#[derive(Clone, Debug, WorthEntity)]
#[worth(name = "worth.sso.watermark")]
pub struct Watermark {
    pub epoch: i64,
    pub page: i64,
    pub page_count: i64,
    pub delta: InlineBytes<SIGNED_DELTA_BYTES>,
}

/// One page of the identity home's revocation watermark, as App Homes
/// follow it over `worth-net`.
#[derive(WorthQuery)]
#[worth(
    name = "worth.sso.revocation_watermark",
    from = Watermark,
    public,
    order_by(epoch = desc),
    select(epoch, page, page_count, delta),
    limit = 1
)]
// v2-guard: plain-data
pub struct RevocationWatermark {
    #[worth(on = page)]
    pub page: i64,
}

/// Internal query returning all stored watermark rows so each publish
/// replaces every page of the prior epoch.
#[derive(WorthQuery)]
#[worth(name = "worth.sso.all_watermarks", from = Watermark, ability = Read, order_by(epoch = desc), select(epoch))]
pub(crate) struct AllWatermarks;

/// Typed inline-bytes key for records keyed by `InlineBytes<N>`.
pub(crate) fn key<const N: usize>(raw: &[u8]) -> Result<InlineBytes<N>, Error> {
    Ok(InlineBytes::new(raw)?)
}

pub(crate) fn bytes<const N: usize>(raw: &[u8]) -> Result<InlineBytes<N>, Error> {
    Ok(InlineBytes::new(raw)?)
}
