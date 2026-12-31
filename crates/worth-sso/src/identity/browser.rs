//! Browser sign-ins: a family held by an `HttpOnly` cookie instead of a
//! refresh token, so no script sees a grant. The cookie mints short access
//! tokens until its family ends; it never rotates, so tabs never race.
use super::{
    ledger::{read_family, RecordReader},
    program::IdentityStore,
    records::{
        bytes, key, CookieGrant, Counter, Family, GovCounter, RefreshGrant, AUDIENCE, PRINCIPAL_KEY,
    },
    revocation::Login,
    sessions::{begin, draw_family_id, Terms},
    subjects::require_active,
    IdentityHome,
};
use crate::{grant::CookieSecret, Error, RefreshTokenSecret};
use std::time::Duration;
use worth_query_decl::{BoundedString, InlineBytes, Timestamp};
use worth_query_host::{Draft, Run};
use worth_query_ops::OpsDraftAdvancedExt;

/// A browser's access token, minted from its cookie.
pub(crate) struct BrowserAccess {
    pub principal_key: Box<[u8]>,
    pub access: String,
    pub expires_at: Timestamp,
}

#[worth_query_host::action(
    name = "worth.sso.sign_in_browser",
    reads(Counter, GovCounter),
    writes(Family, RefreshGrant, CookieGrant)
)]
pub(crate) fn sign_in_browser_action(
    w: &mut Draft<'_, IdentityStore, SignInBrowserAction>,
    family_id_bytes: InlineBytes<16>,
    subject: InlineBytes<PRINCIPAL_KEY>,
    audience: BoundedString<AUDIENCE>,
    ttl: u64,
    refresh_ttl: u64,
    refresh_digest: InlineBytes<48>,
    cookie_digest: InlineBytes<48>,
) -> Result<(Family, Timestamp), Error> {
    require_active(w, subject.as_bytes())?;
    let now = w.now()?;
    let id: [u8; 16] = family_id_bytes
        .as_bytes()
        .try_into()
        .map_err(|_| Error::SessionRefused)?;
    let terms = Terms {
        subject,
        purpose: None,
        audience,
        ttl,
        refresh_ttl,
    };
    let family = begin(w, &terms, id, refresh_digest, now)?;
    w.write_expiring_record(
        CookieGrant {
            digest: cookie_digest,
            family: family_id_bytes,
        },
        family.refresh_expires_at,
    )?;
    Ok((family, now))
}

impl IdentityHome {
    /// Signs the principal `principal_key` names in on a browser, for
    /// `audience`, with access and session lifetimes `ttls`: a new family
    /// and its cookie.
    pub(crate) fn sign_in_browser(
        &self,
        principal_key: &[u8],
        audience: &str,
        ttls: (Duration, Duration),
    ) -> Result<(CookieSecret, BrowserAccess), Error> {
        let terms = Terms::keyed(principal_key, None, audience, ttls)?;
        let (id, cookie) = (draw_family_id()?, CookieSecret::draw()?);
        // The family's refresh token is never handed out.
        let refresh = RefreshTokenSecret::draw()?.digest();
        let (family, now) = self
            .session()?
            .act(Run::fresh(SignInBrowserAction {
                family_id_bytes: bytes(&id)?,
                subject: terms.subject,
                audience: terms.audience,
                ttl: terms.ttl,
                refresh_ttl: terms.refresh_ttl,
                refresh_digest: bytes(&refresh.to_bytes())?,
                cookie_digest: bytes(&cookie.digest())?,
            }))?
            .executed()?
            .0;
        Ok((cookie, self.browser_access(&family, now)?))
    }

    /// A fresh access token for the family `cookie` holds, while it admits.
    pub(crate) fn cookie_access(&self, cookie: &CookieSecret) -> Result<BrowserAccess, Error> {
        let (family, now) = self.cookie_admits(cookie)?;
        self.browser_access(&family, now)
    }

    /// The principal key `cookie` signed in, while its family admits,
    /// without signing an access token.
    pub(crate) fn cookie_subject(&self, cookie: &CookieSecret) -> Result<Box<[u8]>, Error> {
        let (family, _) = self.cookie_admits(cookie)?;
        Ok(family.subject.as_bytes().into())
    }

    /// The clock is read before the family, and the family's end from the
    /// home rather than memory, so a family that ends after this read was
    /// still standing when its token's lifetime began: the revocation
    /// window keeps it long enough.
    fn cookie_admits(&self, cookie: &CookieSecret) -> Result<(Family, Timestamp), Error> {
        let now = self.now()?;
        let mut session = self.session()?;
        let grant: CookieGrant = session
            .read_rec(&key(&cookie.digest())?)?
            .ok_or(Error::UnknownGrant)?;
        let family =
            read_family(&mut session, grant.family.as_bytes())?.ok_or(Error::UnknownGrant)?;
        if !Login::Held(&family).stands(&mut session, now, |_, key| self.is_active(key))? {
            return Err(Error::FamilyRevoked);
        }
        Ok((family, now))
    }

    fn browser_access(&self, family: &Family, now: Timestamp) -> Result<BrowserAccess, Error> {
        let (access, expires_at) = self.access_token(family, now)?;
        Ok(BrowserAccess {
            principal_key: family.subject.as_bytes().into(),
            access,
            expires_at,
        })
    }
}
