//! The relying party's checks on a WebAuthn ceremony (W3C WebAuthn L3
//! §7): the client data names the expected type, challenge and origin, the
//! authenticator data names the relying party and carries the flags the
//! policy demands, and an assertion's signature and counter verify.
use super::{cbor::Cbor, cose::CoseKey};
use crate::wire::json::Json;
use aws_lc_rs::digest::{digest, SHA256};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use worth_query_decl::WorthBinaryValue;
use worth_value::InlineBytes as Bytes;

/// A passkey's assertion, as `navigator.credentials.get` returns it.
// v2-guard: plain-data
#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(namespace = "worth.sso.passkey_assertion")]
pub struct PasskeyAssertion {
    pub credential_id: Bytes,
    pub authenticator_data: Bytes,
    pub client_data_json: Bytes,
    pub signature: Bytes,
}

const USER_PRESENT: u8 = 0x01;
const USER_VERIFIED: u8 = 0x04;
const BACKUP_ELIGIBLE: u8 = 0x08;
const BACKED_UP: u8 = 0x10;
const ATTESTED: u8 = 0x40;
const EXTENSIONS: u8 = 0x80;

/// The relying party a passkey is bound to: the id whose SHA-256 opens
/// every authenticator data, and the one origin a browser may report.
#[derive(Clone, Debug)]
pub struct RelyingParty {
    pub(crate) id: Box<str>,
    pub(crate) origin: Box<str>,
}

/// What a ceremony demands of the authenticator beyond presence.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Demands {
    /// The user verified, by biometric or PIN.
    pub verified: bool,
    /// The credential cannot be synced to another device.
    pub device_bound: bool,
}

struct AuthData<'a> {
    flags: u8,
    sign_count: u32,
    attested: Option<(&'a [u8], CoseKey)>,
}

/// A passkey a registration created.
pub(crate) struct NewPasskey {
    pub id: Vec<u8>,
    pub key: CoseKey,
    pub sign_count: u32,
    pub backed_up: bool,
}

/// The challenge a client data claims to answer, to find its ceremony by.
pub(crate) fn challenge_of(client_data_json: &[u8]) -> Option<[u8; 32]> {
    let json = Json::parse(client_data_json)?;
    let text = json.get("challenge")?.as_str()?;
    let mut challenge = [0; 32];
    let decoded = URL_SAFE_NO_PAD.decode_slice(text, &mut challenge).ok();
    decoded.filter(|n| *n == 32).map(|_| challenge)
}

impl RelyingParty {
    /// Bind passkeys to one HTTPS origin and its host, without a path.
    pub fn new(issuer: &str) -> Result<Self, crate::Error> {
        use crate::Error;
        let authority = issuer
            .strip_prefix("https://")
            .ok_or(Error::InvalidConfig)?;
        let (host, port) = match authority.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        };
        let allowed = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-.".contains(&b);
        let number = |port: &str| !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit());
        if host.is_empty() || !host.bytes().all(allowed) || !port.is_none_or(number) {
            return Err(Error::InvalidConfig);
        }
        Ok(Self {
            id: host.into(),
            origin: issuer.into(),
        })
    }

    /// Checks a registration answering `challenge` and returns its passkey.
    pub(crate) fn register(
        &self,
        demands: Demands,
        challenge: &[u8; 32],
        attestation_object: &[u8],
        client_data_json: &[u8],
    ) -> Option<NewPasskey> {
        self.client_data(client_data_json, "webauthn.create", challenge)?;
        let attestation = Cbor::decode(attestation_object)?;
        attestation.text_key("fmt")?.as_text()?;
        let Cbor::Map(_) = attestation.text_key("attStmt")? else {
            return None;
        };
        let data = attestation.text_key("authData")?.as_bytes()?;
        let data = self.auth_data(data, demands)?;
        let (id, key) = data.attested?;
        Some(NewPasskey {
            id: id.to_vec(),
            key,
            sign_count: data.sign_count,
            backed_up: data.flags & BACKED_UP != 0,
        })
    }

    /// Checks `assertion` answering `challenge` by `key`, whose counter
    /// stood at `stored_count`, and returns the counter it reports. The
    /// counter must grow unless it stays zero, as a synced passkey's does;
    /// otherwise the passkey may have been cloned.
    pub(crate) fn assert(
        &self,
        demands: Demands,
        challenge: &[u8; 32],
        key: &CoseKey,
        stored_count: u64,
        assertion: &PasskeyAssertion,
    ) -> Option<u32> {
        let authenticator_data = assertion.authenticator_data.as_bytes();
        let client_data_json = assertion.client_data_json.as_bytes();
        let signature = assertion.signature.as_bytes();
        self.client_data(client_data_json, "webauthn.get", challenge)?;
        let data = self.auth_data(authenticator_data, demands)?;
        if data.attested.is_some() {
            return None;
        }
        let signed = [
            authenticator_data,
            digest(&SHA256, client_data_json).as_ref(),
        ]
        .concat();
        if !key.verifies(&signed, signature) {
            return None;
        }
        let count = u64::from(data.sign_count);
        let unchanged_zero = count == 0 && stored_count == 0;
        (unchanged_zero || count > stored_count).then_some(data.sign_count)
    }

    fn client_data(&self, json: &[u8], kind: &str, challenge: &[u8; 32]) -> Option<()> {
        let json = Json::parse(json)?;
        let field = |name| json.get(name).and_then(Json::as_str);
        let challenge = URL_SAFE_NO_PAD.encode(challenge);
        let same_origin = matches!(json.get("crossOrigin"), None | Some(Json::Bool(false)));
        (field("type")? == kind
            && field("challenge")? == challenge
            && field("origin")? == &*self.origin
            && same_origin
            && json.get("topOrigin").is_none())
        .then_some(())
    }

    fn auth_data<'a>(&self, bytes: &'a [u8], demands: Demands) -> Option<AuthData<'a>> {
        let rp_hash = bytes.get(..32)?;
        let flags = *bytes.get(32)?;
        let sign_count = u32::from_be_bytes(bytes.get(33..37)?.try_into().ok()?);
        let mut rest = bytes.get(37..)?;
        if rp_hash != digest(&SHA256, self.id.as_bytes()).as_ref()
            || flags & USER_PRESENT == 0
            || (demands.verified && flags & USER_VERIFIED == 0)
            || (flags & BACKED_UP != 0 && flags & BACKUP_ELIGIBLE == 0)
            || (demands.device_bound && flags & BACKUP_ELIGIBLE != 0)
        {
            return None;
        }
        let mut attested = None;
        if flags & ATTESTED != 0 {
            // AAGUID, then the credential id's length and the id.
            let length = u16::from_be_bytes(rest.get(16..18)?.try_into().ok()?);
            let end = 18 + usize::from(length);
            let id = rest.get(18..end)?;
            let (key, used) = Cbor::decode_prefix(rest.get(end..)?)?;
            attested = Some((id, CoseKey::from_cose(&key)?));
            rest = rest.get(end + used..)?;
        }
        if flags & EXTENSIONS != 0 {
            let (Cbor::Map(_), used) = Cbor::decode_prefix(rest)? else {
                return None;
            };
            rest = rest.get(used..)?;
        }
        rest.is_empty().then_some(AuthData {
            flags,
            sign_count,
            attested,
        })
    }
}
