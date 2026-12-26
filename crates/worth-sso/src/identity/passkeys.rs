//! Passkeys: registered to an active subject, they sign it in, and a
//! ceremony's challenge is drawn by the home, answered once and refused
//! after five minutes. Each assertion advances the passkey's counter in
//! the commit that accepts it, so a clone's replayed counter is refused.
use super::{
    program::{IdentityStore, Record},
    records::{bytes, key, Ceremony, Passkey, PRINCIPAL_KEY, USED_CEREMONY},
    sessions::after,
    subjects::require_active,
    IdentityHome,
};
use crate::{
    webauthn::ceremony::{challenge_of, Demands, RelyingParty},
    Error,
};
use aws_lc_rs::{
    digest::{digest, SHA256},
    rand::{SecureRandom, SystemRandom},
};
use worth_query_decl::{InlineBytes, WorthBinaryValue};
use worth_query_host::{Draft, Timestamp};
use worth_value::InlineBytes as Bytes;

/// What a ceremony's challenge was drawn for.
pub(crate) const REGISTER: u8 = 0;
pub(crate) const SIGN_IN: u8 = 1;
pub(crate) const STEP_UP: u8 = 2;

/// How long a challenge may wait for its answer, in microseconds.
const CEREMONY_TTL: u64 = 300_000_000;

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

pub(crate) fn random<const N: usize>() -> Result<[u8; N], Error> {
    let mut out = [0; N];
    SystemRandom::new()
        .fill(&mut out)
        .map_err(|_| Error::RandomUnavailable)?;
    Ok(out)
}

fn credential_key(id: &[u8]) -> Result<[worth_query_host::Value; 1], worth_query_host::Error> {
    key(digest(&SHA256, id).as_ref())
}

/// Answers the ceremony drawn as `challenge` for `kind` in this attempt,
/// returning whom it was drawn for. Refused unless it is unexpired and
/// unanswered; a refusal lands nothing, so only an accepted answer spends
/// it.
pub(super) fn answer(
    w: &mut Draft<'_, IdentityStore, Record>,
    kind: u8,
    challenge: &[u8],
    now: Timestamp,
) -> Result<Option<InlineBytes<PRINCIPAL_KEY>>, Error> {
    let ceremony = w.record::<Ceremony>(&key(challenge)?)?;
    let ceremony = ceremony.ok_or(Error::CredentialRefused)?;
    if ceremony.kind != kind
        || now >= ceremony.expires_at
        || !w.spend_nonce(USED_CEREMONY, challenge)?
    {
        return Err(Error::CredentialRefused);
    }
    w.delete_record::<Ceremony>(&key(challenge)?)?;
    Ok(ceremony.subject)
}

/// Verifies `assertion` of `challenge` by the passkey it names and
/// advances that passkey's counter in this attempt; returns its subject.
pub(super) fn assert_passkey(
    w: &mut Draft<'_, IdentityStore, Record>,
    rp: &RelyingParty,
    demands: Demands,
    challenge: &[u8; 32],
    assertion: &PasskeyAssertion,
) -> Result<InlineBytes<PRINCIPAL_KEY>, Error> {
    let stored = w.record::<Passkey>(&credential_key(assertion.credential_id.as_bytes())?)?;
    let mut passkey = stored.ok_or(Error::CredentialRefused)?;
    let key = crate::webauthn::cose::CoseKey::stored(passkey.alg, passkey.public_key.as_bytes());
    let count = rp.assert(
        demands,
        challenge,
        &key.ok_or(Error::CredentialRefused)?,
        passkey.sign_count,
        assertion.authenticator_data.as_bytes(),
        assertion.client_data_json.as_bytes(),
        assertion.signature.as_bytes(),
    );
    passkey.sign_count = u64::from(count.ok_or(Error::CredentialRefused)?);
    let subject = passkey.subject.clone();
    w.put_record(passkey)?;
    Ok(subject)
}

impl IdentityHome {
    /// Draws a challenge for one ceremony of `kind`, to be answered within
    /// five minutes by `subject`'s passkey, or by any for a sign-in.
    pub(crate) fn begin_ceremony(
        &self,
        kind: u8,
        subject: Option<&[u8]>,
    ) -> Result<[u8; 32], Error> {
        let challenge = random()?;
        let subject = subject.map(bytes).transpose()?;
        self.act(|w| {
            if let Some(subject) = &subject {
                require_active(w, subject.as_bytes())?;
            }
            let expires_at = after(self.now()?, CEREMONY_TTL)?;
            Ok(w.write_expiring_record(
                Ceremony {
                    challenge: bytes(&challenge)?,
                    kind,
                    subject: subject.clone(),
                    expires_at,
                },
                expires_at,
            )?)
        })?;
        Ok(challenge)
    }

    /// Registers the passkey a `navigator.credentials.create` ceremony
    /// returned to `subject`, who drew its challenge.
    pub(crate) fn register_passkey(
        &self,
        rp: &RelyingParty,
        demands: Demands,
        subject: &[u8],
        attestation_object: &[u8],
        client_data_json: &[u8],
    ) -> Result<(), Error> {
        let challenge = challenge_of(client_data_json).ok_or(Error::CredentialRefused)?;
        let new = rp.register(demands, &challenge, attestation_object, client_data_json);
        let new = new.ok_or(Error::CredentialRefused)?;
        let stored_at = credential_key(&new.id)?;
        self.act(|w| {
            let drawn_for = answer(w, REGISTER, &challenge, self.now()?)?;
            if drawn_for.as_ref().map(InlineBytes::as_bytes) != Some(subject)
                || w.record::<Passkey>(&stored_at)?.is_some()
            {
                return Err(Error::CredentialRefused);
            }
            require_active(w, subject)?;
            Ok(w.put_record(Passkey {
                credential: bytes(digest(&SHA256, &new.id).as_ref())?,
                subject: bytes(subject)?,
                alg: new.key.alg.id(),
                public_key: bytes(&new.key.public)?,
                sign_count: u64::from(new.sign_count),
                backed_up: new.backed_up,
            })?)
        })
    }

    /// The active subject whose passkey answered a sign-in ceremony.
    pub(crate) fn sign_in_with_passkey(
        &self,
        rp: &RelyingParty,
        demands: Demands,
        assertion: &PasskeyAssertion,
    ) -> Result<Box<[u8]>, Error> {
        let challenge = challenge_of(assertion.client_data_json.as_bytes());
        let challenge = challenge.ok_or(Error::CredentialRefused)?;
        self.act(|w| {
            answer(w, SIGN_IN, &challenge, self.now()?)?;
            let subject = assert_passkey(w, rp, demands, &challenge, assertion)?;
            require_active(w, subject.as_bytes())?;
            Ok(subject.as_bytes().into())
        })
    }
}
