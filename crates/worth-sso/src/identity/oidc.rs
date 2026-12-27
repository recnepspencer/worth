//! The identity home's side of OpenID Connect: an authorization request
//! waits as a transaction until its user signs in, then becomes a code
//! bound to the client, its exact redirect and its PKCE challenge.
use super::{
    codes::put_code,
    ledger::Ledger,
    records::{bytes, key, AuthTx, CookieGrant, Family, OidcCode, RefreshGrant, USED_TX},
    sessions::{after, Terms},
    subjects::require_active,
    IdentityHome, IssuedSession,
};
use crate::{
    grant::{AuthCode, CookieSecret, TxId},
    Error, RefreshTokenSecret,
};
use aws_lc_rs::{
    constant_time::verify_slices_are_equal,
    digest::{digest, SHA256},
};
use std::time::Duration;
use worth_query_decl::BoundedString;
use worth_query_host::PurposeId;

/// How long a transaction waits for its user, in microseconds.
const TX_TTL: u64 = 600_000_000;

/// An authorization request, admitted against its client's registration.
// v2-guard: plain-data
#[derive(Clone, Debug)]
pub(crate) struct AuthRequest {
    pub client: String,
    pub redirect_uri: String,
    /// The SHA-256 of the client's PKCE verifier.
    pub code_challenge: [u8; 32],
    pub state: String,
    pub nonce: String,
    pub scope: String,
    pub purpose: Option<PurposeId>,
}

fn text<const N: usize>(text: &str) -> Result<BoundedString<N>, Error> {
    BoundedString::new(text).map_err(|_| Error::ClientRefused)
}

fn challenge_of(stored: &[u8]) -> [u8; 32] {
    stored.try_into().unwrap_or_default()
}

/// Whether `verifier` is RFC 7636's 43 to 128 unreserved characters whose
/// SHA-256 is `challenge`.
fn pkce_verifies(verifier: &str, challenge: &[u8]) -> bool {
    let unreserved = |b: u8| b.is_ascii_alphanumeric() || b"-._~".contains(&b);
    (43..=128).contains(&verifier.len())
        && verifier.bytes().all(unreserved)
        && verify_slices_are_equal(digest(&SHA256, verifier.as_bytes()).as_ref(), challenge).is_ok()
}

impl IdentityHome {
    /// Holds `request` for ten minutes, under an id for the login page.
    pub(crate) fn begin_authorization(&self, request: &AuthRequest) -> Result<TxId, Error> {
        let tx = TxId::draw()?;
        let expires_at = after(self.now()?, TX_TTL)?;
        let row = AuthTx {
            tx: bytes(&tx.digest())?,
            client: text(&request.client)?,
            redirect_uri: text(&request.redirect_uri)?,
            code_challenge: bytes(&request.code_challenge)?,
            state: text(&request.state)?,
            nonce: text(&request.nonce)?,
            scope: text(&request.scope)?,
            purpose: request.purpose.map(PurposeId::get),
            expires_at,
        };
        self.act(|w| Ok(w.write_expiring_record(row.clone(), expires_at)?))?;
        Ok(tx)
    }

    /// The request `tx` holds, while it waits.
    pub(crate) fn pending_authorization(&self, tx: &TxId) -> Result<AuthRequest, Error> {
        let mut session = self.session()?;
        let row = session.read::<AuthTx>(&key(&tx.digest())?)?;
        let row = row.ok_or(Error::UnknownGrant)?;
        if self.now()? >= row.expires_at || session.spent(USED_TX, &tx.digest())? {
            return Err(Error::Expired);
        }
        Ok(AuthRequest {
            client: row.client.as_str().into(),
            redirect_uri: row.redirect_uri.as_str().into(),
            code_challenge: challenge_of(row.code_challenge.as_bytes()),
            state: row.state.as_str().into(),
            nonce: row.nonce.as_str().into(),
            scope: row.scope.as_str().into(),
            purpose: row.purpose.map(PurposeId::new),
        })
    }

    /// Ends the wait of `tx` with a code for `auth`, once.
    pub(crate) fn complete_authorization(
        &self,
        tx: &TxId,
        principal_key: &[u8],
        (purpose, audience, ttls): (Option<PurposeId>, &str, (Duration, Duration)),
    ) -> Result<AuthCode, Error> {
        let terms = Terms::keyed(principal_key, purpose, audience, ttls)?;
        let (code, digest) = (AuthCode::draw()?, tx.digest());
        let code_digest = bytes(&code.digest())?;
        self.act(|w| {
            let row = w
                .record::<AuthTx>(&key(&digest)?)?
                .ok_or(Error::UnknownGrant)?;
            let now = self.now()?;
            if now >= row.expires_at || !w.spend_nonce(USED_TX, &digest)? {
                return Err(Error::Expired);
            }
            require_active(w, terms.subject.as_bytes())?;
            w.delete_record::<AuthTx>(&key(&digest)?)?;
            let code_expires = put_code(w, &terms, &code_digest, now)?;
            Ok(w.write_expiring_record(
                OidcCode {
                    digest: code_digest.clone(),
                    client: row.client,
                    redirect_uri: row.redirect_uri,
                    code_challenge: row.code_challenge,
                    nonce: row.nonce,
                },
                code_expires,
            )?)
        })?;
        Ok(code)
    }

    /// Exchanges an OIDC code presented by `client` with its exact
    /// redirect and PKCE verifier; returns its session and ID token nonce.
    /// A code presented again ends the session it began.
    pub(crate) fn redeem_oidc_code(
        &self,
        code: &AuthCode,
        client: &str,
        redirect_uri: &str,
        verifier: &str,
        audience: &str,
    ) -> Result<(IssuedSession, String), Error> {
        let stored = self.session()?.read::<OidcCode>(&key(&code.digest())?)?;
        let stored = stored.ok_or(Error::UnknownGrant)?;
        if stored.client.as_str() != client
            || stored.redirect_uri.as_str() != redirect_uri
            || !pkce_verifies(verifier, stored.code_challenge.as_bytes())
        {
            return Err(Error::ClientRefused);
        }
        Ok((
            self.exchange_code(code, audience)?,
            stored.nonce.as_str().into(),
        ))
    }

    /// The family a refresh token was issued to, if the home knows it.
    pub(crate) fn refresh_family(
        &self,
        presented: &RefreshTokenSecret,
    ) -> Result<Option<[u8; 16]>, Error> {
        let digest = presented.digest().to_bytes();
        let grant = self.session()?.read::<RefreshGrant>(&key(&digest)?)?;
        Ok(grant.and_then(|grant| grant.family.as_bytes().try_into().ok()))
    }

    /// The family a browser cookie holds.
    pub(crate) fn cookie_family(&self, cookie: &CookieSecret) -> Result<[u8; 16], Error> {
        let grant = self
            .session()?
            .read::<CookieGrant>(&key(&cookie.digest())?)?;
        let grant = grant.ok_or(Error::UnknownGrant)?;
        grant
            .family
            .as_bytes()
            .try_into()
            .map_err(|_| Error::UnknownGrant)
    }

    /// The subject and audience of family `id`.
    pub(crate) fn family_terms(&self, id: [u8; 16]) -> Result<(Box<[u8]>, String), Error> {
        let family = self.session()?.read::<Family>(&key(&id)?)?;
        let family = family.ok_or(Error::UnknownGrant)?;
        Ok((
            family.subject.as_bytes().into(),
            family.audience.as_str().into(),
        ))
    }
}
