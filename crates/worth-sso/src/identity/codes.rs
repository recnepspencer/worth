//! Authorization codes: issued for a sign-in's terms and exchanged once
//! for its session. A code presented again ends the session it began.
use super::{
    ledger::{end, ended, Ledger},
    program::{IdentityStore, Record},
    records::{bytes, key, CodeGrant, Family, OidcCode, USED_CODE},
    sessions::{after, begin, draw_family_id, Terms},
    subjects::require_active,
    IdentityHome, IssuedSession, SubjectAuth,
};
use crate::{grant::AuthCode, Error, RefreshTokenSecret};
use worth_query_decl::InlineBytes;
use worth_query_host::{Draft, Timestamp};

/// How long a code may wait for its exchange, in microseconds.
const AUTH_CODE_TTL: u64 = 60_000_000;
/// How long an unexchanged code row is kept so expired presentations return
/// `Error::Expired` before Maintenance reclaims the row.
const AUTH_CODE_RETENTION: u64 = 300_000_000;

/// Issues the code digested as `digest` for `terms` in this attempt,
/// returning its record retention expiry timestamp.
pub(super) fn put_code(
    w: &mut Draft<'_, IdentityStore, Record>,
    terms: &Terms,
    digest: &InlineBytes<48>,
    now: Timestamp,
) -> Result<Timestamp, Error> {
    let expires_at = after(now, AUTH_CODE_TTL)?;
    let retain_until = after(now, AUTH_CODE_RETENTION)?;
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

enum Exchange {
    Began(Family),
    /// A used code came back; the family it began, if any, ended.
    Replayed,
}

impl IdentityHome {
    /// A code that [`exchange_code`](Self::exchange_code) turns into a
    /// session of `auth`'s terms, within a minute.
    pub fn issue_code(&self, auth: SubjectAuth<'_>) -> Result<AuthCode, Error> {
        let terms = Terms::new(&auth)?;
        let code = AuthCode::draw()?;
        let digest = bytes(&code.digest())?;
        self.act(|w| {
            require_active(w, terms.subject.as_bytes())?;
            put_code(w, &terms, &digest, self.now()?).map(drop)
        })?;
        Ok(code)
    }

    /// Begins the session `code` was issued for. A code is exchanged once:
    /// presented again, it ends that session and is refused with
    /// [`Error::TokenReuseDetected`].
    pub fn exchange_code(&self, code: &AuthCode, audience: &str) -> Result<IssuedSession, Error> {
        let digest = code.digest();
        let (id, refresh) = (draw_family_id()?, RefreshTokenSecret::draw()?);
        let (exchange, now) = self.act(|w| {
            let now = self.now()?;
            let mut grant = w
                .read::<CodeGrant>(&key(&digest)?)?
                .ok_or(Error::UnknownGrant)?;
            if grant.audience.as_str() != audience {
                return Err(Error::AudienceRefused);
            }
            if !w.spend_nonce(USED_CODE, &digest)? {
                let begun = match &grant.family {
                    Some(id) => w.read::<Family>(&key(id.as_bytes())?)?,
                    None => None,
                };
                match begun {
                    Some(family) if !ended(w, &family)? => end(w, &family, now)?,
                    _ => {}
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
            let family = begin(w, &terms, id, refresh.digest(), now)?;
            grant.family = Some(bytes(&id)?);
            w.write_expiring_record(grant, family.refresh_expires_at)?;
            if let Some(oidc) = w.read::<OidcCode>(&key(&digest)?)? {
                w.write_expiring_record(oidc, family.refresh_expires_at)?;
            }
            Ok((Exchange::Began(family), now))
        })?;
        match exchange {
            Exchange::Began(family) => self.issued(&family, refresh, now),
            Exchange::Replayed => Err(Error::TokenReuseDetected),
        }
    }
}
