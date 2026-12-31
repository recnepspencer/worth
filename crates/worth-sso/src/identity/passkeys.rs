//! Passkeys: registered to an active subject, they sign it in, and a
//! ceremony's challenge is drawn by the home, answered once and refused
//! at its deadline. Each assertion advances the passkey's counter in
//! the commit that accepts it, so a clone's replayed counter is refused.
use super::{
    ledger::RecordReader,
    program::IdentityStore,
    records::{bytes, key, Ceremony, Passkey, PRINCIPAL_KEY, USED_CEREMONY},
    sessions::after,
    subjects::require_active,
    IdentityHome,
};
use crate::{
    webauthn::ceremony::{challenge_of, Demands, PasskeyAssertion, RelyingParty},
    Error,
};
use aws_lc_rs::{
    digest::{digest, SHA256},
    rand::{SecureRandom, SystemRandom},
};
use worth_query_decl::lowering::{Reads, Writes};
use worth_query_decl::{InlineBytes, Timestamp};
use worth_query_host::{Draft, Run};
use worth_query_ops::OpsDraftAdvancedExt;

/// What a ceremony's challenge was drawn for.
pub(crate) const REGISTER: u8 = 0;
pub(crate) const SIGN_IN: u8 = 1;
pub(crate) const STEP_UP: u8 = 2;

pub(crate) fn random<const N: usize>() -> Result<[u8; N], Error> {
    let mut out = [0; N];
    SystemRandom::new()
        .fill(&mut out)
        .map_err(|_| Error::RandomUnavailable)?;
    Ok(out)
}

pub(super) fn credential_key(id: &[u8]) -> Result<InlineBytes<32>, worth_query_host::Error> {
    key(digest(&SHA256, id).as_ref())
}

/// Answers the ceremony drawn as `challenge` for `kind` in this attempt,
/// returning whom it was drawn for. Refused unless it is unexpired and
/// unanswered; a refusal lands nothing, so only an accepted answer spends
/// it.
pub(super) fn answer<A>(
    w: &mut Draft<'_, IdentityStore, A>,
    kind: u8,
    challenge: &[u8],
    now: Timestamp,
) -> Result<Option<InlineBytes<PRINCIPAL_KEY>>, Error>
where
    A: Reads<Ceremony> + Writes<Ceremony>,
{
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

/// Verifies `assertion` against stored `passkey` outside the write attempt
/// so raw WebAuthn assertion bytes never enter action fields, returning the
/// verified next sign count.
pub(super) fn verify_passkey_assertion(
    rp: &RelyingParty,
    demands: Demands,
    challenge: &[u8; 32],
    passkey: &Passkey,
    assertion: &PasskeyAssertion,
) -> Result<u64, Error> {
    let cose = crate::webauthn::cose::CoseKey::stored(passkey.alg, passkey.public_key.as_bytes());
    let count = rp.assert(
        demands,
        challenge,
        &cose.ok_or(Error::CredentialRefused)?,
        passkey.sign_count,
        assertion,
    );
    Ok(u64::from(count.ok_or(Error::CredentialRefused)?))
}

#[worth_query_host::action(name = "worth.sso.begin_ceremony", writes(Ceremony))]
pub(crate) fn begin_ceremony_action(
    w: &mut Draft<'_, IdentityStore, BeginCeremonyAction>,
    challenge: InlineBytes<32>,
    kind: u8,
    subject: Option<InlineBytes<PRINCIPAL_KEY>>,
    ceremony_ttl_us: u64,
) -> Result<(), Error> {
    if let Some(subject) = &subject {
        require_active(w, subject.as_bytes())?;
    }
    let expires_at = after(w.now()?, ceremony_ttl_us)?;
    w.write_expiring_record(
        Ceremony {
            challenge,
            kind,
            subject,
            expires_at,
        },
        expires_at,
    )?;
    Ok(())
}

#[worth_query_host::action(name = "worth.sso.register_passkey", writes(Ceremony, Passkey))]
pub(crate) fn register_passkey_action(
    w: &mut Draft<'_, IdentityStore, RegisterPasskeyAction>,
    challenge: InlineBytes<32>,
    credential: InlineBytes<32>,
    subject: InlineBytes<PRINCIPAL_KEY>,
    alg: i64,
    public_key: InlineBytes<65>,
    sign_count: u64,
    backed_up: bool,
) -> Result<(), Error> {
    let drawn_for = answer(w, REGISTER, challenge.as_bytes(), w.now()?)?;
    if drawn_for.as_ref() != Some(&subject) || w.record::<Passkey>(&credential)?.is_some() {
        return Err(Error::CredentialRefused);
    }
    require_active(w, subject.as_bytes())?;
    w.put_record(Passkey {
        credential,
        subject,
        alg,
        public_key,
        sign_count,
        backed_up,
    })?;
    Ok(())
}

#[worth_query_host::action(name = "worth.sso.accept_passkey_sign_in", writes(Ceremony, Passkey))]
pub(crate) fn accept_passkey_sign_in_action(
    w: &mut Draft<'_, IdentityStore, AcceptPasskeySignInAction>,
    challenge: InlineBytes<32>,
    credential: InlineBytes<32>,
    expected_sign_count: u64,
    new_sign_count: u64,
) -> Result<Box<[u8]>, Error> {
    answer(w, SIGN_IN, challenge.as_bytes(), w.now()?)?;
    let mut passkey = w
        .record::<Passkey>(&credential)?
        .ok_or(Error::CredentialRefused)?;
    if passkey.sign_count != expected_sign_count {
        return Err(Error::CredentialRefused);
    }
    passkey.sign_count = new_sign_count;
    let subject: Box<[u8]> = passkey.subject.as_bytes().into();
    w.put_record(passkey)?;
    require_active(w, &subject)?;
    Ok(subject)
}

impl IdentityHome {
    /// Draws a challenge for one ceremony of `kind`, to be answered within
    /// the configured ceremony lifetime by `subject`'s passkey, or by any for a sign-in.
    pub(crate) fn begin_ceremony(
        &self,
        kind: u8,
        subject: Option<&[u8]>,
    ) -> Result<[u8; 32], Error> {
        let challenge = random()?;
        let subject = subject.map(bytes).transpose()?;
        self.session()?
            .act(Run::fresh(BeginCeremonyAction {
                challenge: bytes(&challenge)?,
                kind,
                subject,
                ceremony_ttl_us: self.0.lifetimes.ceremony.get(),
            }))?
            .executed()?;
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
        let credential = credential_key(&new.id)?;
        self.session()?
            .act(Run::fresh(RegisterPasskeyAction {
                challenge: bytes(&challenge)?,
                credential,
                subject: bytes(subject)?,
                alg: new.key.alg.id(),
                public_key: bytes(&new.key.public)?,
                sign_count: u64::from(new.sign_count),
                backed_up: new.backed_up,
            }))?
            .executed()?;
        Ok(())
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
        let credential = credential_key(assertion.credential_id.as_bytes())?;
        let stored: Passkey = self
            .session()?
            .read_rec(&credential)?
            .ok_or(Error::CredentialRefused)?;
        let expected_sign_count = stored.sign_count;
        let new_sign_count = verify_passkey_assertion(rp, demands, &challenge, &stored, assertion)?;
        Ok(self
            .session()?
            .act(Run::fresh(AcceptPasskeySignInAction {
                challenge: bytes(&challenge)?,
                credential,
                expected_sign_count,
                new_sign_count,
            }))?
            .executed()?
            .0)
    }
}
