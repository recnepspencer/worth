//! Session families: one per sign-in, rotating through refresh tokens of
//! which only the newest may rotate it. Attempting rotation with any older
//! one ends the family. Read-only authentication refuses it without a write.
use super::{
    ledger::{end, ended, logouts, sign_out, Ledger, EPOCH},
    program::{IdentityStore, Record},
    records::{bytes, key, Family, RefreshGrant, AUDIENCE, USED_REFRESH},
    revocation::Login,
    subjects::require_active,
    IdentityHome, SubjectId,
};
use crate::{
    claims::{TokenClaims, MAX_ACCESS_TTL},
    codec::encode,
    grant::RefreshTokenDigest,
    Error, RefreshTokenSecret,
};
use aws_lc_rs::rand::{SecureRandom, SystemRandom};
use std::time::Duration;
use worth_query_decl::{BoundedString, InlineBytes, PurposeId, Timestamp};
use worth_query_host::Draft;
use worth_query_ops::OpsDraftAdvancedExt;

/// Who signs in, for what, and for how long.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug)]
pub struct SubjectAuth<'a> {
    pub subject: SubjectId,
    /// The only purpose the session acts for, when it is confined to one.
    pub purpose: Option<PurposeId>,
    /// The one service its access tokens are for.
    pub audience: &'a str,
    /// Each access token's lifetime: at least 1µs, at most
    /// [`MAX_ACCESS_TTL`].
    pub ttl: Duration,
    /// How long the family may rotate, from its sign-in: at least `ttl`.
    pub refresh_ttl: Duration,
}

/// A session's tokens, to hand to its client.
// v2-guard: plain-data
#[derive(Debug)]
pub struct IssuedSession {
    pub family_id: [u8; 16],
    /// A bearer access token for the session's audience.
    pub access: String,
    /// Presented once, to [`IdentityHome::rotate_refresh`].
    pub refresh: RefreshTokenSecret,
    pub expires_at: Timestamp,
    pub refresh_expires_at: Timestamp,
}

/// A sign-in's terms, as the identity home stores them.
pub(super) struct Terms {
    pub subject: InlineBytes<{ super::records::PRINCIPAL_KEY }>,
    pub purpose: Option<u32>,
    pub audience: BoundedString<AUDIENCE>,
    pub ttl: u64,
    pub refresh_ttl: u64,
}

impl Terms {
    pub(super) fn new(auth: &SubjectAuth<'_>) -> Result<Self, Error> {
        let key = auth.subject.principal_key();
        Self::keyed(
            &key,
            auth.purpose,
            auth.audience,
            (auth.ttl, auth.refresh_ttl),
        )
    }

    /// The terms of a sign-in by the principal `principal_key` names, its
    /// access and refresh lifetimes `ttls`.
    pub(super) fn keyed(
        principal_key: &[u8],
        purpose: Option<PurposeId>,
        audience: &str,
        ttls: (Duration, Duration),
    ) -> Result<Self, Error> {
        let micros = |d| Timestamp::whole_micros(d).map_err(|_| Error::SessionRefused);
        let (ttl, refresh_ttl) = (micros(ttls.0)?, micros(ttls.1)?);
        let longest = micros(MAX_ACCESS_TTL)?;
        if audience.is_empty() || ttl == 0 || ttl > refresh_ttl || ttl > longest {
            return Err(Error::SessionRefused);
        }
        Ok(Self {
            subject: bytes(principal_key)?,
            purpose: purpose.map(PurposeId::get),
            audience: BoundedString::new(audience).map_err(|_| Error::SessionRefused)?,
            ttl,
            refresh_ttl,
        })
    }
}

/// `micros` after `at`.
pub(super) fn after(at: Timestamp, micros: u64) -> Result<Timestamp, Error> {
    let span = Duration::from_micros(micros);
    at.checked_add_whole_micros(span)
        .map_err(|_| Error::SessionRefused)
}

pub(super) fn draw_family_id() -> Result<[u8; 16], Error> {
    let mut id = [0; 16];
    SystemRandom::new()
        .fill(&mut id)
        .map_err(|_| Error::RandomUnavailable)?;
    Ok(id)
}

/// Begins family `id` of `terms` in this attempt, rotated next by
/// `refresh`.
pub(super) fn begin(
    w: &mut Draft<'_, IdentityStore, Record>,
    terms: &Terms,
    id: [u8; 16],
    refresh: RefreshTokenDigest,
    now: Timestamp,
) -> Result<Family, Error> {
    let family = Family {
        family: bytes(&id)?,
        subject: terms.subject.clone(),
        generation: 0,
        refresh: bytes(&refresh.to_bytes())?,
        purpose: terms.purpose,
        audience: terms.audience.clone(),
        logout: logouts(terms.subject.as_bytes()).count(w)?,
        ttl: terms.ttl,
        refresh_expires_at: after(now, terms.refresh_ttl)?,
    };
    w.put_record(grant_of(&family)?)?;
    w.put_record(family.clone())?;
    Ok(family)
}

fn grant_of(family: &Family) -> Result<RefreshGrant, Error> {
    Ok(RefreshGrant {
        digest: family.refresh.clone(),
        family: family.family.clone(),
        generation: family.generation,
    })
}

enum Rotation {
    Rotated(Family),
    /// A used token came back, and its family ended in this commit.
    Reused,
}

impl IdentityHome {
    /// Signs `auth.subject` in: a new family, its first access token and
    /// the refresh token that rotates it.
    pub fn issue_session(&self, auth: SubjectAuth<'_>) -> Result<IssuedSession, Error> {
        let terms = Terms::new(&auth)?;
        let (id, refresh) = (draw_family_id()?, RefreshTokenSecret::draw()?);
        let (family, now) = self.act(|w| {
            // Read in the attempt, so a deactivation landing before its
            // commit runs it again, refused.
            require_active(w, terms.subject.as_bytes())?;
            let now = self.now()?;
            Ok((begin(w, &terms, id, refresh.digest(), now)?, now))
        })?;
        self.issued(&family, refresh, now)
    }

    /// Exchanges the family's current refresh token for a new access token
    /// and the next refresh token. Any earlier token of the family, or this
    /// one presented again, ends the family and is refused with
    /// [`Error::TokenReuseDetected`].
    pub fn rotate_refresh(
        &self,
        presented: &RefreshTokenSecret,
        audience: &str,
    ) -> Result<IssuedSession, Error> {
        let digest = presented.digest().to_bytes();
        let next = RefreshTokenSecret::draw()?;
        let (rotation, now) = self.act(|w| {
            let now = self.now()?;
            let mut family = match check_refresh(
                w,
                &digest,
                audience,
                now,
                OpsDraftAdvancedExt::spend_nonce,
                require_active,
            )? {
                Refresh::Current(family) => family,
                Refresh::Reused(family) => {
                    end(w, &family, now)?;
                    return Ok((Rotation::Reused, now));
                }
            };
            family.generation += 1;
            family.refresh = bytes(&next.digest().to_bytes())?;
            w.put_record(grant_of(&family)?)?;
            w.put_record(family.clone())?;
            Ok((Rotation::Rotated(family), now))
        })?;
        match rotation {
            Rotation::Rotated(family) => self.issued(&family, next, now),
            Rotation::Reused => Err(Error::TokenReuseDetected),
        }
    }

    /// Ends one sign-in: its tokens are refused from the next request on,
    /// and its open streams close. The subject's other sign-ins stand.
    /// Ending it again changes nothing.
    pub fn logout(&self, family_id: [u8; 16]) -> Result<(), Error> {
        self.act(|w| {
            let now = self.now()?;
            let family = w.read::<Family>(&key(&family_id)?)?;
            let family = family.ok_or(Error::UnknownGrant)?;
            if !ended(w, &family)? {
                end(w, &family, now)?;
            }
            Ok(())
        })
    }

    /// Ends every sign-in of `subject`, including any it began meanwhile.
    pub fn logout_everywhere(&self, subject: SubjectId) -> Result<(), Error> {
        self.sign_out_key(&subject.principal_key())
    }

    /// Ends every sign-in of the principal `principal_key` names.
    pub(crate) fn sign_out_key(&self, principal_key: &[u8]) -> Result<(), Error> {
        self.act(|w| sign_out(w, principal_key, self.now()?))
    }

    /// How many times a sign-in or a subject's every sign-in was ended. It
    /// only grows, through undo, reopen and restore alike.
    pub fn revocation_epoch(&self) -> Result<u64, Error> {
        Ok(EPOCH.count(&mut self.session()?)?)
    }

    /// Whether family `family_id` can still rotate and its tokens still
    /// admit: not ended, its subject active, its refresh lifetime not over.
    pub fn is_family_active(&self, family_id: [u8; 16]) -> Result<bool, Error> {
        self.0
            .revocations
            .admits(Login::Family(family_id), self.now()?)
    }

    /// The tokens of `family` after its latest rotation.
    pub(super) fn issued(
        &self,
        family: &Family,
        refresh: RefreshTokenSecret,
        now: Timestamp,
    ) -> Result<IssuedSession, Error> {
        let (access, expires_at) = self.access_token(family, now)?;
        Ok(IssuedSession {
            family_id: family_id(family),
            access,
            refresh,
            expires_at,
            refresh_expires_at: family.refresh_expires_at,
        })
    }

    /// A new access token of `family`, expiring no later than the family
    /// may rotate.
    pub(super) fn access_token(
        &self,
        family: &Family,
        now: Timestamp,
    ) -> Result<(String, Timestamp), Error> {
        let expires_at = after(now, family.ttl)?.min(family.refresh_expires_at);
        let claims = family_claims(family, expires_at);
        Ok((encode(&self.0.ring, &claims)?, expires_at))
    }
}

pub(crate) fn family_id(family: &Family) -> [u8; 16] {
    // Only this crate writes a family, always with a 16-byte id.
    family.family.as_bytes().try_into().unwrap_or_default()
}

pub(super) fn family_claims(family: &Family, expires_at: Timestamp) -> TokenClaims {
    TokenClaims {
        principal_key: family.subject.as_bytes().into(),
        purpose: family.purpose.map(PurposeId::new),
        audience: family.audience.as_str().into(),
        session_id: family_id(family),
        sign_outs: family.logout,
        expires_at,
        workload: None,
    }
}

/// Only rotation acts on reuse. Inspection must never end a family.
pub(super) enum Refresh {
    Current(Family),
    Reused(Family),
}

pub(super) fn check_refresh<L: Ledger>(
    ledger: &mut L,
    digest: &[u8],
    audience: &str,
    now: Timestamp,
    unused: impl FnOnce(&mut L, &str, &[u8]) -> Result<bool, worth_query_host::Error>,
    active: impl FnOnce(&mut L, &[u8]) -> Result<(), Error>,
) -> Result<Refresh, Error> {
    let grant = ledger
        .read::<RefreshGrant>(&key(digest)?)?
        .ok_or(Error::UnknownGrant)?;
    let family = ledger
        .read::<Family>(&key(grant.family.as_bytes())?)?
        .ok_or(Error::UnknownGrant)?;
    if family.audience.as_str() != audience {
        return Err(Error::AudienceRefused);
    }
    if ended(ledger, &family)? {
        return Err(Error::FamilyRevoked);
    }
    if grant.generation != family.generation
        || family.refresh.as_bytes() != digest
        || !unused(ledger, USED_REFRESH, digest)?
    {
        return Ok(Refresh::Reused(family));
    }
    active(ledger, family.subject.as_bytes())?;
    if now >= family.refresh_expires_at {
        return Err(Error::Expired);
    }
    Ok(Refresh::Current(family))
}
