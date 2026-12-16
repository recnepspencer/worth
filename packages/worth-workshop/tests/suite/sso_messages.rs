//! The `/auth` routes' binary bodies the buyer's browser exchanges,
//! declared here from their documented layout, so a test that decodes one
//! checks the wire and not the provider's own types.
use worth_query_decl::{BoundedString, WorthBinaryValue};
use worth_query_host::{InlineBytes, Timestamp};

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
#[worth(namespace = "worth.sso.recovery_redeem")]
pub struct RecoveryRedeem {
    pub code: BoundedString<64>,
}
