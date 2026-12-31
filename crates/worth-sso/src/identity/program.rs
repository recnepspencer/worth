//! The identity home's program: its [`records`](super::records), its crisp
//! installed actions (separated from governance-written records), and the
//! public face applications open the home by.

use worth_query_decl::{worth_program, BranchAuthorization, RebacPolicy};

use super::browser::SignInBrowserAction;
use super::codes::{ExchangeCodeAction, IssueCodeAction};
use super::federation::{BeginFederationAction, RegisterFederationAction, TakeFederationAction};
use super::keys::{
    AllowInteropAction, InitKeyRing, KeyCustody, RetireSigningKeyAction, RotateSigningKeyAction,
};
use super::oidc::{BeginAuthorizationAction, CompleteAuthorizationAction};
use super::passkeys::{AcceptPasskeySignInAction, BeginCeremonyAction, RegisterPasskeyAction};
use super::records::{
    AllWatermarks, AuthTx, Ceremony, CodeGrant, CookieGrant, Counter, Family, FederatedGroup,
    FederatedName, FederatedTx, FederatedUser, Federation, GovCounter, GovRevocationEntry, KeyRing,
    OidcCode, Passkey, ReconcileStanding, RecoveryGrant, RefreshGrant, RevocationEntry,
    RevocationWatermark, SigningKey, StandingEntry, TotpSeed, Watermark, Workload, WorkloadCert,
    WorkloadDelegations, WorkloadFamily,
};
use super::recovery::{IssueRecoveryCodesAction, RedeemRecoveryCodeAction};
use super::sessions::{
    IssueSessionAction, LogoutFamilyAction, RotateRefreshAction, SignOutPrincipalAction,
};
use super::stepup::AcceptStepUpAction;
use super::totp::{EnrollTotpAction, RecordTotpAttemptAction};
use super::watermark::PublishWatermark;
use super::workloads::{DelegateWorkloadAction, IssueWorkloadTokenAction};

// Everything the identity home keeps.
worth_program! {
    pub(crate) struct IdentityStore;
    name: "worth.sso.identity",
    resources: [KeyCustody],
    declare: [
        Watermark,
        Family, WorkloadFamily, RefreshGrant, CodeGrant, SigningKey, KeyRing,
        Counter, GovCounter, Passkey, Ceremony, RecoveryGrant, TotpSeed,
        AuthTx, OidcCode, CookieGrant, Workload, WorkloadDelegations, WorkloadCert,
        RevocationEntry, GovRevocationEntry, Federation, FederatedTx, FederatedUser,
        FederatedName, FederatedGroup, StandingEntry,
        InitKeyRing, RotateSigningKeyAction, RetireSigningKeyAction, AllowInteropAction,
        IssueSessionAction, RotateRefreshAction, LogoutFamilyAction, SignOutPrincipalAction,
        IssueCodeAction, ExchangeCodeAction,
        SignInBrowserAction,
        BeginAuthorizationAction, CompleteAuthorizationAction,
        RegisterFederationAction, BeginFederationAction, TakeFederationAction,
        BeginCeremonyAction, RegisterPasskeyAction, AcceptPasskeySignInAction,
        AcceptStepUpAction,
        IssueRecoveryCodesAction, RedeemRecoveryCodeAction,
        EnrollTotpAction, RecordTotpAttemptAction,
        DelegateWorkloadAction, IssueWorkloadTokenAction,
        PublishWatermark,
        ReconcileStanding,
        RevocationWatermark, AllWatermarks,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new())
}

// Open a `Home<Identity>` and hand it to `IdentityHome::open`.
worth_program! {
    pub struct Identity;
    face_of: IdentityStore,
    resources: [KeyCustody],
    declare: [Watermark, RevocationWatermark],
}
