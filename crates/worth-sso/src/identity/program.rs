//! The identity home's program: its [`records`](super::records) and the one
//! action that writes them, which only this crate can name, and the public
//! face applications open the home by.

use worth_query_decl::{worth_program, BranchAuthorization, RebacPolicy, WorthAction};

use super::records::{
    AllWatermarks, AuthTx, Ceremony, CodeGrant, CookieGrant, Counter, Family, FederatedGroup,
    FederatedName, FederatedTx, FederatedUser, Federation, KeyRing, OidcCode, Passkey,
    ReconcileStanding, RecoveryGrant, RefreshGrant, RevocationEntry, RevocationWatermark,
    SigningKey, StandingEntry, TotpSeed, Watermark, Workload, WorkloadCert,
};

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
        CookieGrant,
        Workload,
        WorkloadCert,
        RevocationEntry,
        Federation,
        FederatedTx,
        FederatedUser,
        FederatedName,
        FederatedGroup,
        StandingEntry,
        Watermark
    )
)]
pub(crate) struct Record {}

/// Scheduled action publishing the identity home's signed revocation watermark.
#[derive(WorthAction)]
#[worth(action = "worth.sso.publish_watermark", writes(Counter, Watermark))]
pub(crate) struct PublishWatermark {}

// Everything the identity home keeps.
worth_program! {
    pub(crate) struct IdentityStore;
    name: "worth.sso.identity",
    entities: [Watermark],
    records: [
        Family, RefreshGrant, CodeGrant, SigningKey, KeyRing,
        Counter, Passkey, Ceremony, RecoveryGrant, TotpSeed,
        AuthTx, OidcCode, CookieGrant, Workload, WorkloadCert,
        RevocationEntry, Federation, FederatedTx, FederatedUser,
        FederatedName, FederatedGroup, StandingEntry,
    ],
    actions: [Record, PublishWatermark],
    effects: [ReconcileStanding],
    queries: [RevocationWatermark, AllWatermarks],
    authorization: BranchAuthorization::all_from(RebacPolicy::new())
}

// Open a `Home<Identity>` and hand it to `IdentityHome::open`.
worth_program! {
    pub struct Identity;
    face_of: IdentityStore,
    entities: [Watermark],
    queries: [RevocationWatermark],
}
