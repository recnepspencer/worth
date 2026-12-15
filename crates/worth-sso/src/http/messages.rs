//! The binary bodies of the `/auth` routes, as `createWorthAuth` writes
//! and reads them: a type tag, then each field in order.
use worth_query_decl::{BoundedString, WorthBinaryValue};
use worth_value::{InlineBytes, Timestamp};

/// A ceremony's challenge, and the user a passkey is made for.
// v2-guard: plain-data
#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.sso.ceremony_challenge")]
pub(super) struct CeremonyChallenge {
    pub challenge: [u8; 32],
    pub rp_id: BoundedString<253>,
    /// The subject's directory key; empty for a sign-in.
    pub user: InlineBytes,
}

// v2-guard: plain-data
#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.sso.browser_session")]
pub(super) struct BrowserSession {
    pub principal_key: InlineBytes,
    pub access_token: BoundedString<8192>,
    pub expires_at: Timestamp,
}

/// `navigator.credentials.create`'s answer.
// v2-guard: plain-data
#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.sso.new_passkey")]
pub(super) struct NewPasskey {
    pub attestation_object: InlineBytes,
    pub client_data_json: InlineBytes,
}

// v2-guard: plain-data
#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.sso.totp_enroll")]
pub(super) struct TotpEnroll {
    pub sha256: bool,
}

// v2-guard: plain-data
#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.sso.totp_secret")]
pub(super) struct TotpSecret {
    pub secret: BoundedString<64>,
    pub uri: BoundedString<1024>,
}

// v2-guard: plain-data
#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.sso.totp_sign_in")]
pub(super) struct TotpSignIn {
    pub principal_key: InlineBytes,
    pub code: BoundedString<16>,
}

// v2-guard: plain-data
#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.sso.recovery_redeem")]
pub(super) struct RecoveryRedeem {
    pub code: BoundedString<64>,
}

/// What a waiting authorization asks of its user.
// v2-guard: plain-data
#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.sso.auth_tx")]
pub(super) struct AuthTxView {
    pub client: BoundedString<128>,
    pub scope: BoundedString<512>,
}

// v2-guard: plain-data
#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.sso.auth_tx_complete")]
pub(super) struct AuthTxComplete {
    pub tx: BoundedString<64>,
}

/// Where the login page sends its user next.
// v2-guard: plain-data
#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.sso.redirect")]
pub(super) struct Redirect {
    pub location: BoundedString<4096>,
}
