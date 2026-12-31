//! Authorization codes: issued for a sign-in's terms and exchanged once
//! for its session. A code presented again ends the session it began.
use super::{
    ledger::{end_action, ended, read_family},
    program::IdentityStore,
    records::{
        bytes, key, CodeGrant, Counter, Family, GovCounter, OidcCode, RefreshGrant,
        RevocationEntry, WorkloadFamily, AUDIENCE, PRINCIPAL_KEY, USED_CODE,
    },
    sessions::{after, begin, draw_family_id, Terms},
    subjects::require_active,
    IdentityHome, IssuedSession, SubjectAuth,
};
use crate::{grant::AuthCode, Error, RefreshTokenSecret};
use worth_query_decl::lowering::Writes;
use worth_query_decl::{BoundedString, InlineBytes, Timestamp};
use worth_query_host::{Draft, Run};
use worth_query_ops::OpsDraftAdvancedExt;

/// Issues the code digested as `digest` for `terms` in this attempt,
/// returning its record retention expiry timestamp.
pub(super) fn put_code<A>(
    w: &mut Draft<'_, IdentityStore, A>,
    terms: &Terms,
    digest: &InlineBytes<48>,
    now: Timestamp,
    (code_exchange_us, code_retention_us): (u64, u64),
) -> Result<Timestamp, Error>
where
    A: Writes<CodeGrant>,
{
    let expires_at = after(now, code_exchange_us)?;
    let retain_until = after(now, code_retention_us)?;
    w.write_expiring_record(
        CodeGrant {
            digest: digest.clone(),
            subject: terms.subject.clone(),
            purpose: terms.purpose,
            audience: terms.audience.clone(),
            ttl: terms.ttl,
            refresh_ttl: terms.refresh_ttl,
            expires_at,
            family: None,
        },
        retain_until,
    )?;
    Ok(retain_until)
}

pub(crate) enum Exchange {
    Began(Family),
    /// A used code came back; the family it began, if any, ended.
    Replayed,
}

#[worth_query_host::action(name = "worth.sso.issue_code", writes(CodeGrant))]
pub(crate) fn issue_code_action(
    w: &mut Draft<'_, IdentityStore, IssueCodeAction>,
    digest: InlineBytes<48>,
    subject: InlineBytes<PRINCIPAL_KEY>,
    purpose: Option<u32>,
    audience: BoundedString<AUDIENCE>,
    ttl: u64,
    refresh_ttl: u64,
    code_exchange_us: u64,
    code_retention_us: u64,
) -> Result<(), Error> {
    require_active(w, subject.as_bytes())?;
    let now = w.now()?;
    let terms = Terms {
        subject,
        purpose,
        audience,
        ttl,
        refresh_ttl,
    };
    put_code(
        w,
        &terms,
        &digest,
        now,
        (code_exchange_us, code_retention_us),
    )
    .map(drop)
}

#[worth_query_host::action(
    name = "worth.sso.exchange_code",
    reads(WorkloadFamily, GovCounter),
    writes(CodeGrant, OidcCode, Family, RefreshGrant, Counter, RevocationEntry)
)]
pub(crate) fn exchange_code_action(
    w: &mut Draft<'_, IdentityStore, ExchangeCodeAction>,
    code_digest: InlineBytes<48>,
    audience: BoundedString<AUDIENCE>,
    family_id_bytes: InlineBytes<16>,
    refresh_digest: InlineBytes<48>,
) -> Result<(Exchange, Timestamp), Error> {
    let now = w.now()?;
    let mut grant = w
        .record::<CodeGrant>(&code_digest)?
        .ok_or(Error::UnknownGrant)?;
    if grant.audience != audience {
        return Err(Error::AudienceRefused);
    }
    if !w.spend_nonce(USED_CODE, code_digest.as_bytes())? {
        let begun = match &grant.family {
            Some(id) => read_family(w, id.as_bytes())?,
            None => None,
        };
        if let Some(family) = begun
            && !ended(w, &family)?
        {
            end_action(w, &family, now)?;
        }
        return Ok((Exchange::Replayed, now));
    }
    if now >= grant.expires_at {
        return Err(Error::Expired);
    }
    require_active(w, grant.subject.as_bytes())?;
    let terms = Terms {
        subject: grant.subject.clone(),
        purpose: grant.purpose,
        audience: grant.audience.clone(),
        ttl: grant.ttl,
        refresh_ttl: grant.refresh_ttl,
    };
    let id: [u8; 16] = family_id_bytes
        .as_bytes()
        .try_into()
        .map_err(|_| Error::SessionRefused)?;
    let family = begin(w, &terms, id, refresh_digest, now)?;
    grant.family = Some(family_id_bytes);
    w.write_expiring_record(grant, family.refresh_expires_at)?;
    if let Some(oidc) = w.record::<OidcCode>(&key(code_digest.as_bytes())?)? {
        w.write_expiring_record(oidc, family.refresh_expires_at)?;
    }
    Ok((Exchange::Began(family), now))
}

impl IdentityHome {
    /// A code that [`exchange_code`](Self::exchange_code) turns into a
    /// session of `auth`'s terms, within the configured exchange window.
    pub fn issue_code(&self, auth: SubjectAuth<'_>) -> Result<AuthCode, Error> {
        let terms = Terms::new(&auth)?;
        let code = AuthCode::draw()?;
        self.session()?
            .act(Run::fresh(IssueCodeAction {
                digest: bytes(&code.digest())?,
                subject: terms.subject,
                purpose: terms.purpose,
                audience: terms.audience,
                ttl: terms.ttl,
                refresh_ttl: terms.refresh_ttl,
                code_exchange_us: self.0.lifetimes.code_exchange.get(),
                code_retention_us: self.0.lifetimes.code_retention.get(),
            }))?
            .executed()?;
        Ok(code)
    }

    /// Begins the session `code` was issued for. A code is exchanged once:
    /// presented again, it ends that session and is refused with
    /// [`Error::TokenReuseDetected`].
    pub fn exchange_code(&self, code: &AuthCode, audience: &str) -> Result<IssuedSession, Error> {
        let digest = code.digest();
        let (id, refresh) = (draw_family_id()?, RefreshTokenSecret::draw()?);
        let (exchange, now) = self
            .session()?
            .act(Run::fresh(ExchangeCodeAction {
                code_digest: bytes(&digest)?,
                audience: BoundedString::new(audience).map_err(|_| Error::AudienceRefused)?,
                family_id_bytes: bytes(&id)?,
                refresh_digest: bytes(&refresh.digest().to_bytes())?,
            }))?
            .executed()?
            .0;
        match exchange {
            Exchange::Began(family) => self.issued(&family, refresh, now),
            Exchange::Replayed => Err(Error::TokenReuseDetected),
        }
    }
}
