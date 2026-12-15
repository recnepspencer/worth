//! The `/auth` routes' binary bodies, declared here from their documented
//! layout as `createWorthAuth` reads them, so a test that decodes one
//! checks the wire and not the crate's own types.
use worth_query_decl::{BoundedString, WorthBinaryValue};
use worth_value::{InlineBytes, Timestamp};

// v2-guard: plain-data
#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.sso.ceremony_challenge")]
pub struct CeremonyChallenge {
    pub challenge: [u8; 32],
    pub rp_id: BoundedString<253>,
    pub user: InlineBytes,
}

// v2-guard: plain-data
#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.sso.browser_session")]
pub struct BrowserSession {
    pub principal_key: InlineBytes,
    pub access_token: BoundedString<8192>,
    pub expires_at: Timestamp,
}

// v2-guard: plain-data
#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.sso.new_passkey")]
pub struct NewPasskey {
    pub attestation_object: InlineBytes,
    pub client_data_json: InlineBytes,
}

// v2-guard: plain-data
#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.sso.totp_enroll")]
pub struct TotpEnroll {
    pub sha256: bool,
}

// v2-guard: plain-data
#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.sso.totp_secret")]
pub struct TotpSecret {
    pub secret: BoundedString<64>,
    pub uri: BoundedString<1024>,
}

// v2-guard: plain-data
#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.sso.totp_sign_in")]
pub struct TotpSignIn {
    pub principal_key: InlineBytes,
    pub code: BoundedString<16>,
}

// v2-guard: plain-data
#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.sso.recovery_redeem")]
pub struct RecoveryRedeem {
    pub code: BoundedString<64>,
}

// v2-guard: plain-data
#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.sso.auth_tx")]
pub struct AuthTxView {
    pub client: BoundedString<128>,
    pub scope: BoundedString<512>,
}

// v2-guard: plain-data
#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.sso.auth_tx_complete")]
pub struct AuthTxComplete {
    pub tx: BoundedString<64>,
}

// v2-guard: plain-data
#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.sso.redirect")]
pub struct Redirect {
    pub location: BoundedString<4096>,
}
