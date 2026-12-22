//! The identity home's program: its [`records`](super::records) and the one
//! action that writes them. No other crate can name that action.

use worth_query_decl::{worth_program, BranchAuthorization, RebacPolicy, WorthAction};

use super::records::{
    AuthTx, Ceremony, CodeGrant, CookieGrant, Counter, Family, FederatedGroup, FederatedName,
    FederatedTx, FederatedUser, Federation, KeyRing, OidcCode, Passkey, RecoveryGrant,
    RefreshGrant, RevocationWatermark, RevocationWindow, SigningKey, StandingEntry, StandingRoster,
    TotpSeed, Watermark, Workload, WorkloadCert,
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
        RevocationWindow,
        Federation,
        FederatedTx,
        FederatedUser,
        FederatedName,
        FederatedGroup,
        StandingEntry,
        StandingRoster,
        Watermark
    )
)]
pub struct Record {}

// Open a `Home<Identity>` and hand it to
// `IdentityHome::open`.
worth_program! {
    pub struct Identity;
    name: "worth.sso.identity",
    entities: [Watermark],
    records: [
        Family, RefreshGrant, CodeGrant, SigningKey, KeyRing,
        Counter, Passkey, Ceremony, RecoveryGrant, TotpSeed,
        AuthTx, OidcCode, CookieGrant, Workload, WorkloadCert,
        RevocationWindow, Federation, FederatedTx, FederatedUser,
        FederatedName, FederatedGroup, StandingEntry, StandingRoster,
    ],
    actions: [Record],
    queries: [RevocationWatermark],
    authorization: BranchAuthorization::all_from(RebacPolicy::new())
}
